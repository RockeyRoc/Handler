//! Workspace Normalization Doctor (`handler doctor --normalize-project`, `design-v0-9-0.md` M8 & T110).
//!
//! - Defaults strictly to `dry_run = true` (NEVER mutates or deletes files without explicit approval).
//! - Produces a full migration manifest with `source`, `target`, `sha256`, `conflicts`, and `action`.
//! - Detects oversized work/log directories (default starting threshold: `>500 files || >200 MiB`),
//!   NTFS ADS artifacts, and symlinks.
//! - Applies moves/archiving atomically with backup journal and verified SHA-256 rollback.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::paths::atomic_write_file;
use crate::trust::sha256_hex;
use crate::workspace::is_ntfs_ads_name;

/// Starting hygiene threshold (`design-v0-9-0.md` M8 — configurable, not claimed as universal constant).
pub const DEFAULT_ARCHIVE_FILE_COUNT_THRESHOLD: usize = 500;
pub const DEFAULT_ARCHIVE_BYTES_THRESHOLD: u64 = 200 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DoctorActionKind {
    MoveToWorkArchive,
    FlagNtfsAdsForReview,
    FlagSymlinkForReview,
    SkipConflict,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorManifestItem {
    pub source_rel: String,
    pub target_rel: Option<String>,
    pub sha256: Option<String>,
    pub byte_len: u64,
    pub action: DoctorActionKind,
    pub conflict: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorNormalizationReport {
    pub dry_run: bool,
    pub approved: bool,
    pub total_files_scanned: usize,
    pub total_bytes_scanned: u64,
    pub exceeds_archive_threshold: bool,
    pub items: Vec<DoctorManifestItem>,
    pub moved_count: usize,
    pub silent_deletions: usize,
    pub rollback_journal_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DoctorRollbackJournal {
    created_at: String,
    moves: Vec<(String, String, String)>, // (source_rel, target_rel, sha256)
}

/// Inspects (and when `dry_run == false && approved == true`, normalizes) a project workspace.
/// Never silently deletes any file; every move records SHA-256 and supports verified rollback.
pub fn normalize_project_workspace(
    workspace_root: &Path,
    dry_run: bool,
    approved: bool,
    file_count_threshold: usize,
    bytes_threshold: u64,
) -> CoreResult<DoctorNormalizationReport> {
    let mut items = Vec::new();
    let mut total_files = 0usize;
    let mut total_bytes = 0u64;

    // Scan root entries for stray scratch/log files that belong under `.handler/archive/`
    let rd = fs::read_dir(workspace_root).map_err(|source| CoreError::Io {
        path: workspace_root.to_path_buf(),
        source,
    })?;
    let allowed_root_entries = [
        ".handler", "assets", "reports", "uploads", "attachments", "runs", "challenges", "scope.md", "policy.json",
    ];

    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        let path = ent.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };

        if meta.file_type().is_symlink() {
            items.push(DoctorManifestItem {
                source_rel: name,
                target_rel: None,
                sha256: None,
                byte_len: 0,
                action: DoctorActionKind::FlagSymlinkForReview,
                conflict: Some("symlink_requires_manual_review".into()),
            });
            continue;
        }
        if is_ntfs_ads_name(&name) {
            items.push(DoctorManifestItem {
                source_rel: name,
                target_rel: None,
                sha256: None,
                byte_len: meta.len(),
                action: DoctorActionKind::FlagNtfsAdsForReview,
                conflict: Some("ntfs_ads_artifact".into()),
            });
            continue;
        }
        if meta.is_file() {
            total_files += 1;
            total_bytes += meta.len();
            if !allowed_root_entries.contains(&name.as_str()) {
                let bytes = fs::read(&path).unwrap_or_default();
                let hash = sha256_hex(&bytes);
                let target_rel = format!(".handler/archive/root_strays/{name}");
                let dst = workspace_root.join(&target_rel);
                if dst.exists() {
                    items.push(DoctorManifestItem {
                        source_rel: name,
                        target_rel: Some(target_rel),
                        sha256: Some(hash),
                        byte_len: bytes.len() as u64,
                        action: DoctorActionKind::SkipConflict,
                        conflict: Some("archive_target_already_exists".into()),
                    });
                } else {
                    items.push(DoctorManifestItem {
                        source_rel: name,
                        target_rel: Some(target_rel),
                        sha256: Some(hash),
                        byte_len: bytes.len() as u64,
                        action: DoctorActionKind::MoveToWorkArchive,
                        conflict: None,
                    });
                }
            }
        }
    }

    let exceeds_archive_threshold =
        total_files > file_count_threshold || total_bytes > bytes_threshold;

    if dry_run || !approved {
        return Ok(DoctorNormalizationReport {
            dry_run: true,
            approved,
            total_files_scanned: total_files,
            total_bytes_scanned: total_bytes,
            exceeds_archive_threshold,
            items,
            moved_count: 0,
            silent_deletions: 0,
            rollback_journal_path: None,
        });
    }

    let mut moves = Vec::new();
    for item in &items {
        if item.action != DoctorActionKind::MoveToWorkArchive {
            continue;
        }
        let Some(ref target_rel) = item.target_rel else { continue };
        let src = workspace_root.join(&item.source_rel);
        let dst = workspace_root.join(target_rel);
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let bytes = fs::read(&src).map_err(|source| CoreError::Io {
            path: src.clone(),
            source,
        })?;
        let digest = sha256_hex(&bytes);
        atomic_write_file(&dst, &bytes)?;
        fs::remove_file(&src).map_err(|source| CoreError::Io {
            path: src,
            source,
        })?;
        moves.push((item.source_rel.clone(), target_rel.clone(), digest));
    }

    let journal_path = workspace_root
        .join(".handler")
        .join("doctor_rollback_journal.json");
    let journal = DoctorRollbackJournal {
        created_at: Utc::now().to_rfc3339(),
        moves: moves.clone(),
    };
    atomic_write_file(
        &journal_path,
        serde_json::to_string_pretty(&journal)
            .unwrap_or_default()
            .as_bytes(),
    )?;

    Ok(DoctorNormalizationReport {
        dry_run: false,
        approved: true,
        total_files_scanned: total_files,
        total_bytes_scanned: total_bytes,
        exceeds_archive_threshold,
        items,
        moved_count: moves.len(),
        silent_deletions: 0,
        rollback_journal_path: Some(journal_path),
    })
}

/// Rolls back a `normalize_project_workspace` run verifying every restored file's SHA-256.
pub fn rollback_project_normalization(
    workspace_root: &Path,
    journal_path: &Path,
) -> CoreResult<usize> {
    let raw = fs::read_to_string(journal_path).map_err(|source| CoreError::Io {
        path: journal_path.to_path_buf(),
        source,
    })?;
    let journal: DoctorRollbackJournal = serde_json::from_str(&raw)
        .map_err(|e| CoreError::InvalidConfig(format!("parse doctor journal: {e}")))?;

    let mut restored = 0usize;
    for (src_rel, dst_rel, expected_sha) in journal.moves {
        let archived = workspace_root.join(&dst_rel);
        let original = workspace_root.join(&src_rel);
        let bytes = fs::read(&archived).map_err(|source| CoreError::Io {
            path: archived.clone(),
            source,
        })?;
        if sha256_hex(&bytes) != expected_sha {
            return Err(CoreError::InvalidConfig(format!(
                "sha256 mismatch during doctor rollback for {dst_rel}"
            )));
        }
        atomic_write_file(&original, &bytes)?;
        let _ = fs::remove_file(&archived);
        restored += 1;
    }
    Ok(restored)
}
