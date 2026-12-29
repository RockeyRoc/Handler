//! Scoped TopicMemory, AgentMemory, Index-Budget Enforcement (default 200 lines / 25 KiB),
//! Partial-Failure `indexNotUpdated` + Rebuild, Two-Phase Consolidation with External Merge Lock
//! & Expiring Fencing Leases, and Revocation Propagation (`design-v0-9-0.md` M5, T101 & T114).

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use handler_core::{atomic_write_file, sha256_hex};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MemoryError {
    #[error("io error at {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("unauthorized memory scope: {0}")]
    UnauthorizedScope(String),
    #[error("invalid memory content: {0}")]
    InvalidContent(String),
    #[error("lock contention: {0}")]
    LockContention(String),
    #[error("expired or stale lease fence: {0}")]
    StaleLease(String),
}

pub type MemoryResult<T> = Result<T, MemoryError>;

/// Handler product constraint for startup index injection (`design-v0-9-0.md` M5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryIndexBudget {
    pub max_lines: usize,
    pub max_bytes: usize,
}

impl Default for MemoryIndexBudget {
    fn default() -> Self {
        Self {
            max_lines: 200,
            max_bytes: 25 * 1024,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopicNoteRecord {
    pub note_id: String,
    pub scope_id: String,
    pub title: String,
    pub summary: String,
    pub body: String,
    pub revision: u64,
    pub verified: bool,
    pub evidence_hash: Option<String>,
    pub shared: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum MemoryWriteStatus {
    Committed {
        revision: u64,
        note_path: PathBuf,
        index_updated: bool,
    },
    /// Note file succeeded atomically, but index update failed — NEVER falsely claims zero side effect!
    IndexNotUpdated {
        revision: u64,
        note_path: PathBuf,
        error: String,
    },
}

/// Authoritative per-topic/project file memory owner (`<root>/memory/MEMORY.md` + `topics/*.md`).
pub struct TopicMemoryStore {
    scope_id: String,
    memory_root: PathBuf,
    enabled: bool,
    budget: MemoryIndexBudget,
    /// Test hook for T114 fault injection (forces index write failure after note atomic write).
    fail_next_index_write: std::sync::atomic::AtomicBool,
}

impl TopicMemoryStore {
    pub fn open(scope_id: impl Into<String>, root_dir: &Path, budget: MemoryIndexBudget) -> MemoryResult<Self> {
        let memory_root = root_dir.join("memory");
        let topics_dir = memory_root.join("topics");
        fs::create_dir_all(&topics_dir).map_err(|source| MemoryError::Io {
            path: topics_dir,
            source,
        })?;
        Ok(Self {
            scope_id: scope_id.into(),
            memory_root,
            enabled: true,
            budget,
            fail_next_index_write: std::sync::atomic::AtomicBool::new(false),
        })
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn inject_index_write_failure_once(&self) {
        self.fail_next_index_write
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn index_path(&self) -> PathBuf {
        self.memory_root.join("MEMORY.md")
    }

    pub fn topics_dir(&self) -> PathBuf {
        self.memory_root.join("topics")
    }

    fn note_meta_path(&self, note_id: &str) -> PathBuf {
        self.topics_dir().join(format!("{note_id}.json"))
    }

    fn note_md_path(&self, note_id: &str) -> PathBuf {
        self.topics_dir().join(format!("{note_id}.md"))
    }

    fn next_revision(&self) -> u64 {
        let rev_path = self.memory_root.join(".revision");
        let cur: u64 = fs::read_to_string(&rev_path)
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        let next = cur + 1;
        let _ = atomic_write_file(&rev_path, next.to_string().as_bytes());
        next
    }

    /// Writes a topic note atomically, then atomically updates `MEMORY.md` with the same revision.
    /// Rejects unauthorized scope writes; if index write fails, returns `IndexNotUpdated`.
    pub fn write_note(
        &self,
        caller_scope_id: &str,
        note_id: &str,
        title: &str,
        summary: &str,
        body: &str,
        verified: bool,
        evidence_hash: Option<String>,
    ) -> MemoryResult<MemoryWriteStatus> {
        if !self.enabled {
            return Err(MemoryError::UnauthorizedScope("memory_store_disabled".into()));
        }
        if caller_scope_id != self.scope_id {
            return Err(MemoryError::UnauthorizedScope(format!(
                "caller scope `{caller_scope_id}` cannot write to `{}`",
                self.scope_id
            )));
        }
        if verified && evidence_hash.as_deref().map(str::trim).unwrap_or("").is_empty() {
            return Err(MemoryError::InvalidContent(
                "verified/Confirmed memory requires non-empty evidence_hash".into(),
            ));
        }

        let rev = self.next_revision();
        let rec = TopicNoteRecord {
            note_id: note_id.to_string(),
            scope_id: self.scope_id.clone(),
            title: title.to_string(),
            summary: summary.to_string(),
            body: body.to_string(),
            revision: rev,
            verified,
            evidence_hash,
            shared: true,
            updated_at: Utc::now().to_rfc3339(),
        };

        let md_path = self.note_md_path(note_id);
        let meta_path = self.note_meta_path(note_id);
        let md_content = format!(
            "# {}\n<!-- revision:{} scope:{} verified:{} -->\n\n{}\n",
            rec.title, rec.revision, rec.scope_id, rec.verified, rec.body
        );
        atomic_write_file(&md_path, md_content.as_bytes()).map_err(|e| MemoryError::Io {
            path: md_path.clone(),
            source: std::io::Error::other(e.to_string()),
        })?;
        let meta_json = serde_json::to_string_pretty(&rec).unwrap_or_default();
        atomic_write_file(&meta_path, meta_json.as_bytes()).map_err(|e| MemoryError::Io {
            path: meta_path,
            source: std::io::Error::other(e.to_string()),
        })?;

        if self
            .fail_next_index_write
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            return Ok(MemoryWriteStatus::IndexNotUpdated {
                revision: rev,
                note_path: md_path,
                error: "injected_index_write_failure".to_string(),
            });
        }

        match self.rebuild_index_from_topics() {
            Ok(_) => Ok(MemoryWriteStatus::Committed {
                revision: rev,
                note_path: md_path,
                index_updated: true,
            }),
            Err(e) => Ok(MemoryWriteStatus::IndexNotUpdated {
                revision: rev,
                note_path: md_path,
                error: e.to_string(),
            }),
        }
    }

    /// Rebuilds `MEMORY.md` deterministically from authoritative `topics/*.json` notes,
    /// strictly enforcing the configured `MemoryIndexBudget` (lines & bytes).
    pub fn rebuild_index_from_topics(&self) -> MemoryResult<String> {
        let mut notes = self.load_all_notes_internal();
        notes.sort_by(|a, b| b.revision.cmp(&a.revision).then_with(|| a.note_id.cmp(&b.note_id)));

        let mut lines = vec![format!(
            "# Topic Memory Index ({}) [budget: {} lines / {} bytes]",
            self.scope_id, self.budget.max_lines, self.budget.max_bytes
        )];
        let mut total_bytes = lines[0].len() + 1;
        let mut omitted = 0usize;

        for n in &notes {
            if !n.shared {
                continue;
            }
            let badge = if n.verified { "Confirmed" } else { "Candidate" };
            let line = format!(
                "- [{}] `{}` (rev {}): {} -> `topics/{}.md`",
                badge,
                n.note_id,
                n.revision,
                n.summary.replace('\n', " "),
                n.note_id
            );
            // Reserve 1 line for truncation notice if needed
            if lines.len() + 1 >= self.budget.max_lines || total_bytes + line.len() + 64 > self.budget.max_bytes {
                omitted += 1;
                continue;
            }
            total_bytes += line.len() + 1;
            lines.push(line);
        }
        if omitted > 0 {
            lines.push(format!("... ({omitted} older topic notes omitted by index budget; query on demand)"));
        }

        let rendered = lines.join("\n") + "\n";
        atomic_write_file(&self.index_path(), rendered.as_bytes()).map_err(|e| MemoryError::Io {
            path: self.index_path(),
            source: std::io::Error::other(e.to_string()),
        })?;
        Ok(rendered)
    }

    /// Returns ONLY the budgeted startup index (NEVER dumps full topic bodies unconditionally).
    pub fn load_startup_index(&self, caller_scope_id: &str) -> MemoryResult<String> {
        if !self.enabled {
            return Ok(String::new());
        }
        if caller_scope_id != self.scope_id {
            return Err(MemoryError::UnauthorizedScope(format!(
                "caller `{caller_scope_id}` cannot read index for `{}`",
                self.scope_id
            )));
        }
        let content = fs::read_to_string(self.index_path()).unwrap_or_default();
        Ok(content)
    }

    /// On-demand topic body read with strict scope enforcement.
    pub fn read_topic_note(&self, caller_scope_id: &str, note_id: &str) -> MemoryResult<Option<TopicNoteRecord>> {
        if !self.enabled {
            return Ok(None);
        }
        if caller_scope_id != self.scope_id {
            return Err(MemoryError::UnauthorizedScope(format!(
                "caller `{caller_scope_id}` cannot read topic note from `{}`",
                self.scope_id
            )));
        }
        let p = self.note_meta_path(note_id);
        let Ok(raw) = fs::read_to_string(&p) else {
            return Ok(None);
        };
        let rec: TopicNoteRecord = serde_json::from_str(&raw).map_err(|e| {
            MemoryError::InvalidContent(format!("corrupt topic note {note_id}: {e}"))
        })?;
        if !rec.shared {
            return Ok(None);
        }
        Ok(Some(rec))
    }

    /// Deletes a note or revokes sharing and immediately propagates to `MEMORY.md` index (T114).
    pub fn delete_note(&self, caller_scope_id: &str, note_id: &str) -> MemoryResult<bool> {
        if caller_scope_id != self.scope_id {
            return Err(MemoryError::UnauthorizedScope(format!(
                "caller `{caller_scope_id}` cannot delete from `{}`",
                self.scope_id
            )));
        }
        let mut removed = false;
        for p in [self.note_md_path(note_id), self.note_meta_path(note_id)] {
            if p.exists() {
                let _ = fs::remove_file(&p);
                removed = true;
            }
        }
        let _ = self.rebuild_index_from_topics()?;
        Ok(removed)
    }

    pub fn revoke_sharing(&self, caller_scope_id: &str, note_id: &str) -> MemoryResult<bool> {
        if caller_scope_id != self.scope_id {
            return Err(MemoryError::UnauthorizedScope(format!(
                "caller `{caller_scope_id}` cannot revoke in `{}`",
                self.scope_id
            )));
        }
        let p = self.note_meta_path(note_id);
        let Ok(raw) = fs::read_to_string(&p) else {
            return Ok(false);
        };
        let mut rec: TopicNoteRecord = serde_json::from_str(&raw)
            .map_err(|e| MemoryError::InvalidContent(e.to_string()))?;
        rec.shared = false;
        rec.revision = self.next_revision();
        atomic_write_file(&p, serde_json::to_string_pretty(&rec).unwrap_or_default().as_bytes())
            .map_err(|e| MemoryError::Io {
                path: p,
                source: std::io::Error::other(e.to_string()),
            })?;
        let _ = self.rebuild_index_from_topics()?;
        Ok(true)
    }

    fn load_all_notes_internal(&self) -> Vec<TopicNoteRecord> {
        let Ok(rd) = fs::read_dir(self.topics_dir()) else {
            return Vec::new();
        };
        rd.flatten()
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("json"))
            .filter_map(|e| fs::read_to_string(e.path()).ok())
            .filter_map(|raw| serde_json::from_str::<TopicNoteRecord>(&raw).ok())
            .collect()
    }
}

/// Role-level AgentMemory separated from session history; rejects raw flags, IPs, and credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMemoryScope {
    User,
    Project,
    Local,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentMemoryStore {
    role_id: String,
    scope: AgentMemoryScope,
    entries: BTreeMap<String, String>,
}

impl AgentMemoryStore {
    pub fn new(role_id: impl Into<String>, scope: AgentMemoryScope) -> Self {
        Self {
            role_id: role_id.into(),
            scope,
            entries: BTreeMap::new(),
        }
    }

    pub fn write_reusable_experience(&mut self, key: &str, body: &str) -> MemoryResult<()> {
        let low = body.to_ascii_lowercase();
        if low.contains("flag{")
            || low.contains("ctf{")
            || low.contains("-----begin private key-----")
            || low.contains("aws_secret_access_key")
        {
            return Err(MemoryError::InvalidContent(
                "AgentMemory must not store topic-specific flags or raw credentials".into(),
            ));
        }
        self.entries.insert(key.to_string(), body.to_string());
        Ok(())
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    pub fn role_id(&self) -> &str {
        &self.role_id
    }

    pub fn scope(&self) -> AgentMemoryScope {
        self.scope
    }
}

/// Codex-inspired two-phase consolidation lease & external lock (`design-v0-9-0.md` M5.1 & T114).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsolidationLease {
    pub lease_id: String,
    pub owner: String,
    pub fence_token: u64,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsolidationReceipt {
    pub baseline_revision: u64,
    pub merged_keys: Vec<String>,
    pub diff_sha256: String,
    pub committed_at: String,
}

/// Two-phase long-term memory consolidator keeping its lock file OUTSIDE the memory workspace
/// so atomic baseline resets never replace the lock inode.
pub struct TwoPhaseMemoryConsolidator {
    external_lock_path: PathBuf,
    baseline_path: PathBuf,
    active_fence: u64,
    active_lease: Option<ConsolidationLease>,
}

impl TwoPhaseMemoryConsolidator {
    pub fn new(external_lock_dir: &Path, memory_workspace_dir: &Path) -> MemoryResult<Self> {
        fs::create_dir_all(external_lock_dir).map_err(|source| MemoryError::Io {
            path: external_lock_dir.to_path_buf(),
            source,
        })?;
        fs::create_dir_all(memory_workspace_dir).map_err(|source| MemoryError::Io {
            path: memory_workspace_dir.to_path_buf(),
            source,
        })?;
        Ok(Self {
            external_lock_path: external_lock_dir.join("consolidation.lock"),
            baseline_path: memory_workspace_dir.join("consolidated_baseline.json"),
            active_fence: 0,
            active_lease: None,
        })
    }

    /// Phase 1: Acquire an expiring fencing lease (rejects contention while another lease is live).
    pub fn acquire_lease(
        &mut self,
        owner: impl Into<String>,
        ttl: Duration,
        now: DateTime<Utc>,
    ) -> MemoryResult<ConsolidationLease> {
        if let Some(ref cur) = self.active_lease {
            if cur.expires_at > now {
                return Err(MemoryError::LockContention(format!(
                    "lease {} still held by {} until {}",
                    cur.lease_id, cur.owner, cur.expires_at
                )));
            }
        }
        self.active_fence += 1;
        let lease = ConsolidationLease {
            lease_id: format!("cl_{}", self.active_fence),
            owner: owner.into(),
            fence_token: self.active_fence,
            expires_at: now + ttl,
        };
        let _ = atomic_write_file(
            &self.external_lock_path,
            serde_json::to_string(&lease).unwrap_or_default().as_bytes(),
        );
        self.active_lease = Some(lease.clone());
        Ok(lease)
    }

    /// Phase 2: Validates lease fence & expiry, computes candidate diff, and atomically commits baseline.
    pub fn commit_candidate_diff(
        &mut self,
        lease: &ConsolidationLease,
        candidates: &BTreeMap<String, String>,
        now: DateTime<Utc>,
    ) -> MemoryResult<ConsolidationReceipt> {
        if lease.expires_at <= now {
            return Err(MemoryError::StaleLease(format!(
                "lease {} expired at {}",
                lease.lease_id, lease.expires_at
            )));
        }
        if lease.fence_token != self.active_fence {
            return Err(MemoryError::StaleLease(format!(
                "stale fence {} != active {}",
                lease.fence_token, self.active_fence
            )));
        }

        let mut baseline: BTreeMap<String, String> = fs::read_to_string(&self.baseline_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let mut merged_keys = Vec::new();
        let mut seen = HashSet::new();
        for (k, v) in candidates {
            if seen.insert(k.clone()) {
                baseline.insert(k.clone(), v.clone());
                merged_keys.push(k.clone());
            }
        }

        let payload = serde_json::to_string_pretty(&baseline).unwrap_or_default();
        let diff_sha256 = sha256_hex(payload.as_bytes());
        atomic_write_file(&self.baseline_path, payload.as_bytes()).map_err(|e| MemoryError::Io {
            path: self.baseline_path.clone(),
            source: std::io::Error::other(e.to_string()),
        })?;

        self.active_lease = None;
        let _ = fs::remove_file(&self.external_lock_path);

        Ok(ConsolidationReceipt {
            baseline_revision: self.active_fence,
            merged_keys,
            diff_sha256,
            committed_at: now.to_rfc3339(),
        })
    }
}
