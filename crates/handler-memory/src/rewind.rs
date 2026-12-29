//! Tracked File Checkpoints & Honest Rewind Boundaries (`design-v0-9-0.md` M5 & T116).
//!
//! File rewind restores ONLY explicitly tracked files to their checkpoint content;
//! it NEVER claims to roll back external network/API side effects, and explicitly reports
//! untracked files and subagent lane artifacts.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use handler_core::{atomic_write_file, sha256_hex};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileCheckpoint {
    pub checkpoint_id: String,
    pub created_at: String,
    /// Relative path -> (existed_before, original_bytes_base64_or_utf8, sha256).
    pub tracked_files: BTreeMap<String, Option<(Vec<u8>, String)>>,
    pub recorded_external_side_effects: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RewindReport {
    pub checkpoint_id: String,
    pub restored_tracked_files: Vec<String>,
    pub removed_newly_created_tracked_files: Vec<String>,
    pub untouched_untracked_files: Vec<String>,
    pub subagent_lane_artifacts_preserved: Vec<String>,
    pub external_side_effects_not_rolled_back: Vec<String>,
}

pub struct FileCheckpointStore {
    workspace_root: PathBuf,
    checkpoints: BTreeMap<String, FileCheckpoint>,
}

impl FileCheckpointStore {
    pub fn new(workspace_root: PathBuf) -> Self {
        Self {
            workspace_root,
            checkpoints: BTreeMap::new(),
        }
    }

    /// Captures a checkpoint for a set of tracked relative paths and any known external API actions.
    pub fn capture(
        &mut self,
        checkpoint_id: impl Into<String>,
        tracked_rel_paths: &[&str],
        external_side_effects: Vec<String>,
    ) -> std::io::Result<FileCheckpoint> {
        let cid = checkpoint_id.into();
        let mut tracked_files = BTreeMap::new();
        for &rel in tracked_rel_paths {
            let full = self.workspace_root.join(rel);
            if full.is_file() {
                let bytes = fs::read(&full)?;
                let hash = sha256_hex(&bytes);
                tracked_files.insert(rel.to_string(), Some((bytes, hash)));
            } else {
                tracked_files.insert(rel.to_string(), None);
            }
        }
        let cp = FileCheckpoint {
            checkpoint_id: cid.clone(),
            created_at: Utc::now().to_rfc3339(),
            tracked_files,
            recorded_external_side_effects: external_side_effects,
        };
        self.checkpoints.insert(cid, cp.clone());
        Ok(cp)
    }

    /// Rewinds tracked files to `checkpoint_id` while honestly reporting untracked files,
    /// subagent lane artifacts, and external API side effects that CANNOT be rolled back.
    pub fn rewind(
        &self,
        checkpoint_id: &str,
        observed_untracked_files: &[&str],
        observed_subagent_artifacts: &[&str],
    ) -> std::io::Result<RewindReport> {
        let cp = self.checkpoints.get(checkpoint_id).ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("checkpoint not found: {checkpoint_id}"),
            )
        })?;

        let mut restored = Vec::new();
        let mut removed = Vec::new();
        for (rel, orig) in &cp.tracked_files {
            let full = self.workspace_root.join(rel);
            match orig {
                Some((bytes, _)) => {
                    if let Some(p) = full.parent() {
                        fs::create_dir_all(p)?;
                    }
                    atomic_write_file(&full, bytes)
                        .map_err(|e| std::io::Error::other(e.to_string()))?;
                    restored.push(rel.clone());
                }
                None => {
                    if full.exists() {
                        let _ = fs::remove_file(&full);
                        removed.push(rel.clone());
                    }
                }
            }
        }

        let untouched_untracked_files = observed_untracked_files
            .iter()
            .filter(|p| !cp.tracked_files.contains_key(**p))
            .map(|s| (*s).to_string())
            .collect();
        let subagent_lane_artifacts_preserved = observed_subagent_artifacts
            .iter()
            .map(|s| (*s).to_string())
            .collect();

        Ok(RewindReport {
            checkpoint_id: checkpoint_id.to_string(),
            restored_tracked_files: restored,
            removed_newly_created_tracked_files: removed,
            untouched_untracked_files,
            subagent_lane_artifacts_preserved,
            external_side_effects_not_rolled_back: cp.recorded_external_side_effects.clone(),
        })
    }

    pub fn workspace_root(&self) -> &Path {
        &self.workspace_root
    }
}
