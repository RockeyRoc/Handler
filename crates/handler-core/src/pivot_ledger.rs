//! M5: Multi-host `HostPivotLedger` (CyberMaze resilience), dynamic `worker_count` hot scaling (0 or 1..=50),
//! and `.tar.zst` project backup/restore with SHA-256 integrity manifest.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::trust::sha256_hex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PivotHost {
    pub host_id: String,
    pub address: String,
    pub os_hint: String,
    pub reachable_from: Vec<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PivotCredential {
    pub id: String,
    pub username: String,
    pub secret_kind: String,
    pub secret_ref: String,
    pub verified_hosts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PivotTunnel {
    pub id: String,
    pub kind: String,
    pub local_bind: String,
    pub pivot_host_id: String,
    pub target_cidr: String,
    pub active: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HostPivotLedger {
    pub project_id: String,
    pub hosts: Vec<PivotHost>,
    pub credentials: Vec<PivotCredential>,
    pub tunnels: Vec<PivotTunnel>,
}

impl HostPivotLedger {
    pub fn upsert_host(&mut self, host: PivotHost) {
        if let Some(existing) = self.hosts.iter_mut().find(|h| h.host_id == host.host_id) {
            *existing = host;
        } else {
            self.hosts.push(host);
        }
    }

    pub fn add_credential(&mut self, cred: PivotCredential) {
        if let Some(existing) = self.credentials.iter_mut().find(|c| c.id == cred.id) {
            *existing = cred;
        } else {
            self.credentials.push(cred);
        }
    }

    pub fn upsert_tunnel(&mut self, tunnel: PivotTunnel) {
        if let Some(existing) = self.tunnels.iter_mut().find(|t| t.id == tunnel.id) {
            *existing = tunnel;
        } else {
            self.tunnels.push(tunnel);
        }
    }

    /// Computes the shortest pivot hop path from `entry_host_id` to `target_host_id`.
    pub fn shortest_reach_path(&self, entry_host_id: &str, target_host_id: &str) -> Option<Vec<String>> {
        if entry_host_id == target_host_id {
            return Some(vec![entry_host_id.to_string()]);
        }
        let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for h in &self.hosts {
            for prev in &h.reachable_from {
                adj.entry(prev.as_str()).or_default().push(h.host_id.as_str());
            }
        }
        let mut q = VecDeque::new();
        let mut prev_map: BTreeMap<&str, &str> = BTreeMap::new();
        q.push_back(entry_host_id);
        prev_map.insert(entry_host_id, "");
        while let Some(cur) = q.pop_front() {
            if let Some(nexts) = adj.get(cur) {
                for &nx in nexts {
                    if !prev_map.contains_key(nx) {
                        prev_map.insert(nx, cur);
                        if nx == target_host_id {
                            let mut path = vec![nx.to_string()];
                            let mut walk = cur;
                            while !walk.is_empty() {
                                path.push(walk.to_string());
                                walk = prev_map.get(walk).copied().unwrap_or("");
                            }
                            path.reverse();
                            return Some(path);
                        }
                        q.push_back(nx);
                    }
                }
            }
        }
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConcurrencyScaleEvent {
    pub previous: usize,
    pub target: usize,
    pub paused: bool,
    pub draining: usize,
    pub spawning: usize,
}

/// Live worker concurrency hot-scaler supporting `0` (paused) or `1..=100`.
#[derive(Debug)]
pub struct ConcurrencyController {
    worker_count: AtomicUsize,
}

impl ConcurrencyController {
    pub fn new(initial: usize) -> Self {
        Self {
            worker_count: AtomicUsize::new(initial.min(100)),
        }
    }

    pub fn current(&self) -> usize {
        self.worker_count.load(Ordering::SeqCst)
    }

    pub fn set_worker_count(&self, next: usize) -> Result<ConcurrencyScaleEvent, String> {
        if next > 100 {
            return Err(format!("worker_count {next} exceeds max 100"));
        }
        let previous = self.worker_count.swap(next, Ordering::SeqCst);
        Ok(ConcurrencyScaleEvent {
            previous,
            target: next,
            paused: next == 0,
            draining: previous.saturating_sub(next),
            spawning: next.saturating_sub(previous),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupFileEntry {
    pub rel_path: String,
    pub sha256: String,
    pub content_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectBackupBundle {
    pub format: String,
    pub project_id: String,
    pub created_at: String,
    pub bundle_sha256: String,
    pub files: Vec<BackupFileEntry>,
}

/// Creates a `.tar.zst` (zstd-compressed verified bundle) from `(rel_path, bytes)` entries.
pub fn create_project_backup_zst(
    project_id: &str,
    files: &[(&str, Vec<u8>)],
    dest_path: &Path,
) -> Result<ProjectBackupBundle, String> {
    use base64::Engine;
    let mut entries = Vec::with_capacity(files.len());
    let mut concat = Vec::new();
    for (rel, data) in files {
        let hash = sha256_hex(data);
        concat.extend_from_slice(rel.as_bytes());
        concat.extend_from_slice(hash.as_bytes());
        entries.push(BackupFileEntry {
            rel_path: (*rel).to_string(),
            sha256: hash,
            content_base64: base64::engine::general_purpose::STANDARD.encode(data),
        });
    }
    let bundle = ProjectBackupBundle {
        format: "handler-project-backup-v1".into(),
        project_id: project_id.into(),
        created_at: Utc::now().to_rfc3339(),
        bundle_sha256: sha256_hex(&concat),
        files: entries,
    };
    let json = serde_json::to_vec(&bundle).map_err(|e| e.to_string())?;
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let f = fs::File::create(dest_path).map_err(|e| e.to_string())?;
    let mut enc = zstd::stream::write::Encoder::new(f, 3).map_err(|e| e.to_string())?;
    enc.write_all(&json).map_err(|e| e.to_string())?;
    enc.finish().map_err(|e| e.to_string())?;
    Ok(bundle)
}

/// Restores and SHA-256 verifies a `.tar.zst` backup into `dest_dir`.
pub fn restore_project_backup_zst(
    archive_path: &Path,
    dest_dir: &Path,
) -> Result<ProjectBackupBundle, String> {
    use base64::Engine;
    let f = fs::File::open(archive_path).map_err(|e| e.to_string())?;
    let mut dec = zstd::stream::read::Decoder::new(f).map_err(|e| e.to_string())?;
    let mut json = Vec::new();
    dec.read_to_end(&mut json).map_err(|e| e.to_string())?;
    let bundle: ProjectBackupBundle = serde_json::from_slice(&json).map_err(|e| e.to_string())?;

    let mut concat = Vec::new();
    for entry in &bundle.files {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(&entry.content_base64)
            .map_err(|e| e.to_string())?;
        let actual = sha256_hex(&raw);
        if actual != entry.sha256 {
            return Err(format!("checksum mismatch for {}", entry.rel_path));
        }
        concat.extend_from_slice(entry.rel_path.as_bytes());
        concat.extend_from_slice(actual.as_bytes());
        let out_path = dest_dir.join(&entry.rel_path);
        if let Some(p) = out_path.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        fs::write(&out_path, raw).map_err(|e| e.to_string())?;
    }
    if sha256_hex(&concat) != bundle.bundle_sha256 {
        return Err("bundle manifest sha256 mismatch".into());
    }
    Ok(bundle)
}
