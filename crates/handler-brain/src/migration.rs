//! Non-destructive memory inventory, dry-run migration planning, idempotent execution,
//! verified rollback, and Desktop/CLI dual-read compatibility (`design-v0-9-0.md` M5.2 & T96).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use handler_core::{atomic_write_file, sha256_hex};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::error::{BrainError, BrainResult};
use crate::shared_memory::{MemoryKind, MemoryScope, SharedMemoryEngine};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemorySourceKind {
    DesktopSharedDb,
    CliWorkspaceDb,
    BrainDb,
    KbIndexDb,
    NotesMarkdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemorySourceSpec {
    pub source_kind: MemorySourceKind,
    pub path: PathBuf,
    pub owner: String,
    pub default_scope: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryInventoryEntry {
    pub source_kind: MemorySourceKind,
    pub path: String,
    pub exists: bool,
    pub sha256: Option<String>,
    pub byte_size: u64,
    pub record_count: usize,
    pub schema_summary: String,
    pub owner: String,
    pub scope: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MigrationItemStatus {
    Ready,
    Duplicate,
    Conflict,
    Unscoped,
    Sensitive,
    RequiresReview,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationItemMapping {
    pub canonical_id: String,
    pub idempotency_key: String,
    pub kind: String,
    pub scope: String,
    pub owner: String,
    pub original_source: MemorySourceKind,
    pub original_source_path: String,
    pub original_id: String,
    pub title: String,
    pub body: String,
    pub evidence_hash: String,
    pub status: MigrationItemStatus,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryMigrationPlan {
    pub plan_id: String,
    pub created_at: String,
    pub dry_run: bool,
    pub inventory: Vec<MemoryInventoryEntry>,
    pub mappings: Vec<MigrationItemMapping>,
    pub ready_count: usize,
    pub duplicate_count: usize,
    pub conflict_count: usize,
    pub unscoped_count: usize,
    pub sensitive_count: usize,
    pub requires_review_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthoritativeMemoryRecord {
    pub canonical_id: String,
    pub idempotency_key: String,
    pub revision: u64,
    pub kind: String,
    pub scope: String,
    pub owner: String,
    pub original_source: MemorySourceKind,
    pub original_source_path: String,
    pub original_id: String,
    pub title: String,
    pub body: String,
    pub evidence_hash: String,
    pub migrated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuthoritativeLogicalMemoryStore {
    pub revision: u64,
    pub records: BTreeMap<String, AuthoritativeMemoryRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationJournal {
    pub plan_id: String,
    pub pre_revision: u64,
    pub post_revision: u64,
    pub inserted_keys: Vec<String>,
    pub skipped_existing: usize,
    pub cancelled: bool,
    pub rolled_back: bool,
    pub backup_snapshot: AuthoritativeLogicalMemoryStore,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryMigrationReceipt {
    pub plan_id: String,
    pub revision: u64,
    pub inserted: usize,
    pub skipped_existing: usize,
    pub skipped_non_ready: usize,
    pub cancelled: bool,
    pub journal_path: PathBuf,
    pub store_path: PathBuf,
}

fn contains_sensitive_secret(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    low.contains("-----begin private key-----")
        || low.contains("-----begin rsa private key-----")
        || low.contains("sk-live-")
        || low.contains("ghp_")
        || low.contains("aws_secret_access_key")
}

fn read_sqlite_shared_memory_rows(
    path: &Path,
) -> BrainResult<(usize, String, Vec<(String, String, String, String, String, Option<String>)>)> {
    let conn = Connection::open(path)?;
    let has_table: bool = conn
        .query_row(
            "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name='shared_memories'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_table {
        return Ok((0, "sqlite:no_shared_memories_table".to_string(), Vec::new()));
    }
    let mut stmt = conn.prepare(
        "SELECT m.slug, m.scope, m.kind, m.title, m.file_path, m.project_id, COALESCE(f.body, '')
         FROM shared_memories m
         LEFT JOIN shared_memories_fts f ON f.slug = m.slug
         ORDER BY m.slug ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            let slug: String = r.get(0)?;
            let scope: String = r.get(1)?;
            let kind: String = r.get(2)?;
            let title: String = r.get(3)?;
            let file_path: String = r.get(4)?;
            let project_id: Option<String> = r.get(5)?;
            let fts_body: String = r.get(6)?;
            let body = if !fts_body.trim().is_empty() {
                fts_body
            } else {
                fs::read_to_string(&file_path).unwrap_or_default()
            };
            Ok((slug, scope, kind, title, body, project_id))
        })?
        .filter_map(Result::ok)
        .collect::<Vec<_>>();
    let count = rows.len();
    Ok((count, "sqlite:shared_memories".to_string(), rows))
}

fn read_sqlite_brain_cards(path: &Path) -> BrainResult<(usize, String, Vec<(String, String, String)>)> {
    let conn = Connection::open(path)?;
    let has_table: bool = conn
        .query_row(
            "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name='experience_cards'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(false);
    if !has_table {
        return Ok((0, "sqlite:no_experience_cards_table".to_string(), Vec::new()));
    }
    let mut stmt = conn.prepare(
        "SELECT id, title, causal_chain_summary FROM experience_cards ORDER BY id ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .filter_map(Result::ok)
        .collect::<Vec<_>>();
    let count = rows.len();
    Ok((count, "sqlite:experience_cards".to_string(), rows))
}

/// Performs a strictly read-only dry-run inventory & migration plan across legacy memory stores.
pub fn plan_memory_migration_dry_run(sources: &[MemorySourceSpec]) -> BrainResult<MemoryMigrationPlan> {
    let mut inventory = Vec::new();
    let mut mappings = Vec::new();
    let mut seen_by_key: HashMap<String, String> = HashMap::new();

    for src in sources {
        let path_str = src.path.display().to_string();
        if !src.path.exists() {
            inventory.push(MemoryInventoryEntry {
                source_kind: src.source_kind,
                path: path_str,
                exists: false,
                sha256: None,
                byte_size: 0,
                record_count: 0,
                schema_summary: "missing".to_string(),
                owner: src.owner.clone(),
                scope: src.default_scope.clone(),
            });
            continue;
        }

        let raw_bytes = fs::read(&src.path).map_err(|source| BrainError::Io {
            path: src.path.clone(),
            source,
        })?;
        let file_sha = sha256_hex(&raw_bytes);
        let byte_size = raw_bytes.len() as u64;

        match src.source_kind {
            MemorySourceKind::DesktopSharedDb | MemorySourceKind::CliWorkspaceDb => {
                let (count, schema_summary, rows) = read_sqlite_shared_memory_rows(&src.path)?;
                inventory.push(MemoryInventoryEntry {
                    source_kind: src.source_kind,
                    path: path_str.clone(),
                    exists: true,
                    sha256: Some(file_sha),
                    byte_size,
                    record_count: count,
                    schema_summary,
                    owner: src.owner.clone(),
                    scope: src.default_scope.clone(),
                });

                for (slug, scope, kind, title, body, project_id) in rows {
                    let eff_scope = if scope.trim().is_empty() {
                        src.default_scope.clone()
                    } else if let Some(pid) = project_id.filter(|p| !p.trim().is_empty()) {
                        format!("{scope}:{pid}")
                    } else {
                        scope.clone()
                    };
                    let evidence_hash = sha256_hex(format!("{title}\n{body}").as_bytes());
                    let idempotency_key = sha256_hex(
                        format!(
                            "{}|{}|{}|{}",
                            kind.to_ascii_lowercase(),
                            eff_scope.to_ascii_lowercase(),
                            slug.to_ascii_lowercase(),
                            title.trim().to_ascii_lowercase()
                        )
                        .as_bytes(),
                    );
                    let canonical_id = format!("mem_{}", &idempotency_key[..16]);

                    let (status, reason) = if eff_scope.trim().is_empty() {
                        (MigrationItemStatus::Unscoped, Some("missing_scope".to_string()))
                    } else if contains_sensitive_secret(&body) {
                        (
                            MigrationItemStatus::Sensitive,
                            Some("contains_sensitive_secret_requires_redaction".to_string()),
                        )
                    } else if let Some(prev_hash) = seen_by_key.get(&idempotency_key) {
                        if prev_hash == &evidence_hash {
                            (
                                MigrationItemStatus::Duplicate,
                                Some("identical_record_already_mapped".to_string()),
                            )
                        } else {
                            (
                                MigrationItemStatus::Conflict,
                                Some("same_key_different_content_body".to_string()),
                            )
                        }
                    } else {
                        seen_by_key.insert(idempotency_key.clone(), evidence_hash.clone());
                        (MigrationItemStatus::Ready, None)
                    };

                    mappings.push(MigrationItemMapping {
                        canonical_id,
                        idempotency_key,
                        kind,
                        scope: eff_scope,
                        owner: src.owner.clone(),
                        original_source: src.source_kind,
                        original_source_path: path_str.clone(),
                        original_id: slug,
                        title,
                        body,
                        evidence_hash,
                        status,
                        reason,
                    });
                }
            }
            MemorySourceKind::BrainDb => {
                let (count, schema_summary, rows) = read_sqlite_brain_cards(&src.path)?;
                inventory.push(MemoryInventoryEntry {
                    source_kind: src.source_kind,
                    path: path_str.clone(),
                    exists: true,
                    sha256: Some(file_sha),
                    byte_size,
                    record_count: count,
                    schema_summary,
                    owner: src.owner.clone(),
                    scope: src.default_scope.clone(),
                });
                // Design redline M5.2: NEVER auto-promote `brain.db` cards into unreviewed global lessons.
                for (id, title, summary) in rows {
                    let evidence_hash = sha256_hex(format!("{title}\n{summary}").as_bytes());
                    let idempotency_key = sha256_hex(format!("brain|{id}").as_bytes());
                    mappings.push(MigrationItemMapping {
                        canonical_id: format!("brain_{}", &idempotency_key[..16]),
                        idempotency_key,
                        kind: "brain_experience_card".to_string(),
                        scope: src.default_scope.clone(),
                        owner: src.owner.clone(),
                        original_source: src.source_kind,
                        original_source_path: path_str.clone(),
                        original_id: id,
                        title,
                        body: summary,
                        evidence_hash,
                        status: MigrationItemStatus::RequiresReview,
                        reason: Some("brain_db_requires_manual_review_before_global_promotion".to_string()),
                    });
                }
            }
            MemorySourceKind::KbIndexDb => {
                inventory.push(MemoryInventoryEntry {
                    source_kind: src.source_kind,
                    path: path_str,
                    exists: true,
                    sha256: Some(file_sha),
                    byte_size,
                    record_count: 0,
                    schema_summary: "sqlite:kb_index_derived_cache".to_string(),
                    owner: src.owner.clone(),
                    scope: "kb_index".to_string(),
                });
            }
            MemorySourceKind::NotesMarkdown => {
                let content = String::from_utf8_lossy(&raw_bytes).to_string();
                let line_count = content.lines().count();
                inventory.push(MemoryInventoryEntry {
                    source_kind: src.source_kind,
                    path: path_str.clone(),
                    exists: true,
                    sha256: Some(file_sha),
                    byte_size,
                    record_count: usize::from(!content.trim().is_empty()),
                    schema_summary: format!("markdown:lines={line_count}"),
                    owner: src.owner.clone(),
                    scope: src.default_scope.clone(),
                });
                if !content.trim().is_empty() {
                    let evidence_hash = sha256_hex(content.as_bytes());
                    let idempotency_key = sha256_hex(format!("notes|{}|{}", src.default_scope, evidence_hash).as_bytes());
                    let status = if contains_sensitive_secret(&content) {
                        MigrationItemStatus::Sensitive
                    } else if seen_by_key.contains_key(&idempotency_key) {
                        MigrationItemStatus::Duplicate
                    } else {
                        seen_by_key.insert(idempotency_key.clone(), evidence_hash.clone());
                        MigrationItemStatus::Ready
                    };
                    mappings.push(MigrationItemMapping {
                        canonical_id: format!("note_{}", &idempotency_key[..16]),
                        idempotency_key,
                        kind: "notes_markdown".to_string(),
                        scope: src.default_scope.clone(),
                        owner: src.owner.clone(),
                        original_source: src.source_kind,
                        original_source_path: path_str,
                        original_id: src
                            .path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("notes.md")
                            .to_string(),
                        title: "Legacy Notes".to_string(),
                        body: content,
                        evidence_hash,
                        status,
                        reason: (status == MigrationItemStatus::Sensitive)
                            .then(|| "contains_sensitive_secret".to_string()),
                    });
                }
            }
        }
    }

    let count_of = |st: MigrationItemStatus| mappings.iter().filter(|m| m.status == st).count();
    Ok(MemoryMigrationPlan {
        plan_id: format!("mig_{}", &sha256_hex(Utc::now().to_rfc3339().as_bytes())[..12]),
        created_at: Utc::now().to_rfc3339(),
        dry_run: true,
        inventory,
        ready_count: count_of(MigrationItemStatus::Ready),
        duplicate_count: count_of(MigrationItemStatus::Duplicate),
        conflict_count: count_of(MigrationItemStatus::Conflict),
        unscoped_count: count_of(MigrationItemStatus::Unscoped),
        sensitive_count: count_of(MigrationItemStatus::Sensitive),
        requires_review_count: count_of(MigrationItemStatus::RequiresReview),
        mappings,
    })
}

pub fn load_authoritative_store(target_dir: &Path) -> AuthoritativeLogicalMemoryStore {
    let path = target_dir.join("authoritative_memory.json");
    fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Executes a dry-run plan idempotently into `target_dir/authoritative_memory.json`.
/// Never modifies or deletes legacy source files. Supports mid-run cancellation (`cancel_after`)
/// and writes a complete backup journal for verified rollback.
pub fn execute_memory_migration(
    plan: &MemoryMigrationPlan,
    target_dir: &Path,
    cancel_after: Option<usize>,
) -> BrainResult<MemoryMigrationReceipt> {
    fs::create_dir_all(target_dir).map_err(|source| BrainError::Io {
        path: target_dir.to_path_buf(),
        source,
    })?;
    let store_path = target_dir.join("authoritative_memory.json");
    let journal_path = target_dir.join(format!("migration_journal_{}.json", plan.plan_id));

    let mut store = load_authoritative_store(target_dir);
    let backup_snapshot = store.clone();
    let pre_revision = store.revision;

    let mut inserted_keys = Vec::new();
    let mut skipped_existing = 0usize;
    let mut skipped_non_ready = 0usize;
    let mut cancelled = false;

    for item in &plan.mappings {
        if item.status != MigrationItemStatus::Ready {
            skipped_non_ready += 1;
            continue;
        }
        if store.records.contains_key(&item.idempotency_key) {
            skipped_existing += 1;
            continue;
        }
        if let Some(limit) = cancel_after {
            if inserted_keys.len() >= limit {
                cancelled = true;
                break;
            }
        }
        let next_rev = pre_revision + 1;
        store.records.insert(
            item.idempotency_key.clone(),
            AuthoritativeMemoryRecord {
                canonical_id: item.canonical_id.clone(),
                idempotency_key: item.idempotency_key.clone(),
                revision: next_rev,
                kind: item.kind.clone(),
                scope: item.scope.clone(),
                owner: item.owner.clone(),
                original_source: item.original_source,
                original_source_path: item.original_source_path.clone(),
                original_id: item.original_id.clone(),
                title: item.title.clone(),
                body: item.body.clone(),
                evidence_hash: item.evidence_hash.clone(),
                migrated_at: Utc::now().to_rfc3339(),
            },
        );
        inserted_keys.push(item.idempotency_key.clone());
    }

    if !inserted_keys.is_empty() {
        store.revision = pre_revision + 1;
    }

    let journal = MigrationJournal {
        plan_id: plan.plan_id.clone(),
        pre_revision,
        post_revision: store.revision,
        inserted_keys: inserted_keys.clone(),
        skipped_existing,
        cancelled,
        rolled_back: false,
        backup_snapshot,
        created_at: Utc::now().to_rfc3339(),
    };

    let journal_json = serde_json::to_string_pretty(&journal)
        .map_err(|e| BrainError::InvalidInput(format!("serialize migration journal: {e}")))?;
    atomic_write_file(&journal_path, journal_json.as_bytes())
        .map_err(|e| BrainError::InvalidInput(e.to_string()))?;

    let store_json = serde_json::to_string_pretty(&store)
        .map_err(|e| BrainError::InvalidInput(format!("serialize authoritative store: {e}")))?;
    atomic_write_file(&store_path, store_json.as_bytes())
        .map_err(|e| BrainError::InvalidInput(e.to_string()))?;

    Ok(MemoryMigrationReceipt {
        plan_id: plan.plan_id.clone(),
        revision: store.revision,
        inserted: inserted_keys.len(),
        skipped_existing,
        skipped_non_ready,
        cancelled,
        journal_path,
        store_path,
    })
}

/// Rolls back a completed or cancelled migration to its exact pre-migration revision snapshot.
pub fn rollback_memory_migration(target_dir: &Path, journal_path: &Path) -> BrainResult<u64> {
    let raw = fs::read_to_string(journal_path).map_err(|source| BrainError::Io {
        path: journal_path.to_path_buf(),
        source,
    })?;
    let mut journal: MigrationJournal = serde_json::from_str(&raw)
        .map_err(|e| BrainError::InvalidInput(format!("parse migration journal: {e}")))?;
    let store_path = target_dir.join("authoritative_memory.json");
    let restored_json = serde_json::to_string_pretty(&journal.backup_snapshot)
        .map_err(|e| BrainError::InvalidInput(format!("serialize backup snapshot: {e}")))?;
    atomic_write_file(&store_path, restored_json.as_bytes())
        .map_err(|e| BrainError::InvalidInput(e.to_string()))?;

    journal.rolled_back = true;
    let updated_journal = serde_json::to_string_pretty(&journal)
        .map_err(|e| BrainError::InvalidInput(format!("serialize updated journal: {e}")))?;
    atomic_write_file(journal_path, updated_journal.as_bytes())
        .map_err(|e| BrainError::InvalidInput(e.to_string()))?;

    Ok(journal.pre_revision)
}

/// Logical dual-read adapter ensuring Desktop and CLI observe identical deduplicated memories
/// across the authoritative logical store and any unmigrated legacy `SharedMemoryEngine` stores.
pub struct DualReadMemoryAdapter {
    authoritative_dir: PathBuf,
    legacy_sources: Vec<MemorySourceSpec>,
}

impl DualReadMemoryAdapter {
    pub fn new(authoritative_dir: PathBuf, legacy_sources: Vec<MemorySourceSpec>) -> Self {
        Self {
            authoritative_dir,
            legacy_sources,
        }
    }

    /// Lists all accessible memories for `scope_filter` (optional) deduplicated by `idempotency_key`.
    pub fn list_unified(&self, scope_filter: Option<&str>) -> BrainResult<Vec<AuthoritativeMemoryRecord>> {
        let auth = load_authoritative_store(&self.authoritative_dir);
        let mut by_key: BTreeMap<String, AuthoritativeMemoryRecord> = auth.records;
        let mut seen_ids: HashSet<String> = by_key.keys().cloned().collect();

        // Fallback read from legacy stores for any unmigrated records
        let dry_plan = plan_memory_migration_dry_run(&self.legacy_sources)?;
        for item in dry_plan.mappings {
            if !matches!(item.status, MigrationItemStatus::Ready | MigrationItemStatus::Duplicate) {
                continue;
            }
            if seen_ids.insert(item.idempotency_key.clone()) {
                by_key.insert(
                    item.idempotency_key.clone(),
                    AuthoritativeMemoryRecord {
                        canonical_id: item.canonical_id,
                        idempotency_key: item.idempotency_key,
                        revision: 0,
                        kind: item.kind,
                        scope: item.scope,
                        owner: item.owner,
                        original_source: item.original_source,
                        original_source_path: item.original_source_path,
                        original_id: item.original_id,
                        title: item.title,
                        body: item.body,
                        evidence_hash: item.evidence_hash,
                        migrated_at: "legacy_dual_read".to_string(),
                    },
                );
            }
        }

        let mut out: Vec<AuthoritativeMemoryRecord> = by_key
            .into_values()
            .filter(|rec| {
                scope_filter.map_or(true, |sf| {
                    rec.scope.eq_ignore_ascii_case(sf)
                        || rec.scope.to_ascii_lowercase().starts_with(&sf.to_ascii_lowercase())
                })
            })
            .collect();
        out.sort_by(|a, b| a.canonical_id.cmp(&b.canonical_id));
        Ok(out)
    }

    /// Helper to verify a legacy `SharedMemoryEngine` remains readable after migration/rollback.
    pub fn legacy_engine_count(engine: &SharedMemoryEngine) -> usize {
        engine.total_records()
    }

    /// Re-exports scope/kind helpers for callers constructing dual-read filters.
    pub fn normalize_scope_kind(scope: MemoryScope, kind: MemoryKind) -> (String, String) {
        (scope.as_str().to_string(), kind.as_str().to_string())
    }
}
