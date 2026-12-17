use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::error::{BrainError, BrainResult};
use crate::model::{ExperienceCard, RecalledExperience};
use crate::schema::INIT_BRAIN_SQL;

/// Global cross-workspace SQLite + FTS5 knowledge store (`~/.handler/brain.db`).
pub struct BrainStore {
    conn: Mutex<Connection>,
    path: PathBuf,
}

impl BrainStore {
    pub fn open(path: &Path) -> BrainResult<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|source| BrainError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA mmap_size = 67108864;
             PRAGMA temp_store = MEMORY;
             PRAGMA busy_timeout = 5000;",
        )?;
        conn.execute_batch(INIT_BRAIN_SQL)?;
        migrate_brain_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
        })
    }

    pub fn open_in_memory() -> BrainResult<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(INIT_BRAIN_SQL)?;
        migrate_brain_schema(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: PathBuf::from(":memory:"),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn lock_conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Inserts or updates an experience card keyed by `(source_run_id, source_node_id)`
    /// and synchronizes its FTS5 index row atomically.
    pub fn upsert_card(&self, card: &ExperienceCard) -> BrainResult<ExperienceCard> {
        if card.title.trim().is_empty() {
            return Err(BrainError::Validation(
                "experience card title cannot be empty".to_string(),
            ));
        }
        if card.evidence_path.trim().is_empty() {
            return Err(BrainError::Validation(
                "Zero-Schrodinger guard: experience card requires non-empty evidence_path"
                    .to_string(),
            ));
        }

        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;

        let existing: Option<(String, String, u64, Option<String>)> = tx
            .query_row(
                "SELECT id, created_at, recall_count, exported_skill_name
                 FROM experience_cards
                 WHERE source_run_id = ?1 AND source_node_id = ?2",
                params![card.source_run_id, card.source_node_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, i64>(2)? as u64, row.get(3)?)),
            )
            .optional()?;

        let now = Utc::now().to_rfc3339();
        let mut stored = card.clone();
        if stored.description.trim().is_empty() {
            stored.description = crate::shared_memory::generate_memory_description(
                &stored.title,
                &stored.trigger_condition,
            );
        } else {
            stored.description =
                crate::shared_memory::truncate_single_line_description(&stored.description);
        }
        if let Some((existing_id, created_at, recall_count, existing_skill)) = existing {
            stored.id = existing_id;
            stored.created_at = created_at;
            stored.recall_count = stored.recall_count.max(recall_count);
            if stored.exported_skill_name.is_none() {
                stored.exported_skill_name = existing_skill;
            }
            stored.updated_at = now;
        } else {
            if stored.id.trim().is_empty() {
                stored.id = format!("exp_{}", Uuid::new_v4().simple());
            }
            if stored.created_at.trim().is_empty() {
                stored.created_at = now.clone();
            }
            stored.updated_at = now;
        }

        let pitfalls_json = serde_json::to_string(&stored.pitfalls)?;
        let tags_json = serde_json::to_string(&stored.tags)?;

        tx.execute(
            "INSERT INTO experience_cards (
                id, title, description, category, target_fingerprint, trigger_condition, payload_template,
                pitfalls_json, tags_json, confidence, severity, pinned, source_workspace,
                source_run_id, source_node_id, evidence_path, causal_chain_summary,
                exported_skill_name, recall_count, retracted, retracted_reason, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)
             ON CONFLICT(source_run_id, source_node_id) DO UPDATE SET
                title = excluded.title,
                description = excluded.description,
                category = excluded.category,
                target_fingerprint = excluded.target_fingerprint,
                trigger_condition = excluded.trigger_condition,
                payload_template = excluded.payload_template,
                pitfalls_json = excluded.pitfalls_json,
                tags_json = excluded.tags_json,
                confidence = excluded.confidence,
                severity = excluded.severity,
                pinned = excluded.pinned,
                source_workspace = excluded.source_workspace,
                evidence_path = excluded.evidence_path,
                causal_chain_summary = excluded.causal_chain_summary,
                exported_skill_name = COALESCE(excluded.exported_skill_name, experience_cards.exported_skill_name),
                retracted = excluded.retracted,
                retracted_reason = excluded.retracted_reason,
                updated_at = excluded.updated_at",
            params![
                stored.id,
                stored.title,
                stored.description,
                stored.category,
                stored.target_fingerprint,
                stored.trigger_condition,
                stored.payload_template,
                pitfalls_json,
                tags_json,
                stored.confidence,
                stored.severity,
                if stored.pinned { 1i64 } else { 0i64 },
                stored.source_workspace,
                stored.source_run_id,
                stored.source_node_id,
                stored.evidence_path,
                stored.causal_chain_summary,
                stored.exported_skill_name,
                stored.recall_count as i64,
                if stored.retracted { 1i64 } else { 0i64 },
                stored.retracted_reason,
                stored.created_at,
                stored.updated_at,
            ],
        )?;

        tx.execute(
            "DELETE FROM experience_cards_fts WHERE card_id = ?1",
            params![stored.id],
        )?;
        if !stored.retracted {
            tx.execute(
                "INSERT INTO experience_cards_fts (
                    card_id, title, category, target_fingerprint, trigger_condition,
                    payload_template, pitfalls, tags, causal_chain_summary
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    stored.id,
                    stored.title,
                    stored.category,
                    stored.target_fingerprint,
                    stored.trigger_condition,
                    stored.payload_template,
                    stored.pitfalls.join("\n"),
                    stored.tags.join(" "),
                    stored.causal_chain_summary,
                ],
            )?;
        }

        tx.commit()?;
        Ok(stored)
    }

    pub fn get_card(&self, id: &str) -> BrainResult<ExperienceCard> {
        let conn = self.lock_conn();
        let mut stmt = conn.prepare(
            "SELECT id, title, category, target_fingerprint, trigger_condition, payload_template,
                    pitfalls_json, tags_json, confidence, severity, source_workspace,
                    source_run_id, source_node_id, evidence_path, causal_chain_summary,
                    exported_skill_name, recall_count, retracted, retracted_reason, created_at, updated_at,
                    description, pinned
             FROM experience_cards
             WHERE id = ?1",
        )?;
        stmt.query_row(params![id], row_to_card)
            .optional()?
            .ok_or_else(|| BrainError::NotFound(id.to_string()))
    }

    pub fn list_cards(
        &self,
        category: Option<&str>,
        limit: usize,
    ) -> BrainResult<Vec<ExperienceCard>> {
        self.list_cards_filtered(category, false, limit)
    }

    pub fn list_all_cards(
        &self,
        include_retracted: bool,
        limit: usize,
    ) -> BrainResult<Vec<ExperienceCard>> {
        self.list_cards_filtered(None, include_retracted, limit)
    }

    fn list_cards_filtered(
        &self,
        category: Option<&str>,
        include_retracted: bool,
        limit: usize,
    ) -> BrainResult<Vec<ExperienceCard>> {
        let conn = self.lock_conn();
        let cap = limit.max(1) as i64;
        let retracted_clause = if include_retracted {
            "1=1"
        } else {
            "retracted = 0"
        };
        let mut out = Vec::new();
        if let Some(cat) = category.filter(|c| !c.trim().is_empty()) {
            let sql = format!(
                "SELECT id, title, category, target_fingerprint, trigger_condition, payload_template,
                        pitfalls_json, tags_json, confidence, severity, source_workspace,
                        source_run_id, source_node_id, evidence_path, causal_chain_summary,
                        exported_skill_name, recall_count, retracted, retracted_reason, created_at, updated_at,
                        description, pinned
                 FROM experience_cards
                 WHERE category = ?1 AND {retracted_clause}
                 ORDER BY pinned DESC, updated_at DESC, confidence DESC
                 LIMIT ?2"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![cat, cap], row_to_card)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let sql = format!(
                "SELECT id, title, category, target_fingerprint, trigger_condition, payload_template,
                        pitfalls_json, tags_json, confidence, severity, source_workspace,
                        source_run_id, source_node_id, evidence_path, causal_chain_summary,
                        exported_skill_name, recall_count, retracted, retracted_reason, created_at, updated_at,
                        description, pinned
                 FROM experience_cards
                 WHERE {retracted_clause}
                 ORDER BY pinned DESC, updated_at DESC, confidence DESC
                 LIMIT ?1"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![cap], row_to_card)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    /// Retracts a stale/misleading experience card and removes it from FTS5 recall index.
    pub fn retract_card(&self, id: &str, reason: &str) -> BrainResult<ExperienceCard> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        let now = Utc::now().to_rfc3339();
        let clean_reason = if reason.trim().is_empty() {
            "手动撤回失效经验".to_string()
        } else {
            reason.trim().to_string()
        };
        let affected = tx.execute(
            "UPDATE experience_cards
             SET retracted = 1, retracted_reason = ?1, updated_at = ?2
             WHERE id = ?3",
            params![clean_reason, now, id],
        )?;
        if affected == 0 {
            return Err(BrainError::NotFound(id.to_string()));
        }
        tx.execute(
            "DELETE FROM experience_cards_fts WHERE card_id = ?1",
            params![id],
        )?;
        tx.commit()?;
        drop(conn);
        self.get_card(id)
    }

    /// Demotes an experience card's confidence score (clamped to `[0.05, 1.0]`).
    pub fn demote_card(&self, id: &str, penalty: f32) -> BrainResult<ExperienceCard> {
        let card = self.get_card(id)?;
        let next_conf = (card.confidence - penalty.abs()).clamp(0.05, 1.0);
        let conn = self.lock_conn();
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE experience_cards SET confidence = ?1, updated_at = ?2 WHERE id = ?3",
            params![next_conf, now, id],
        )?;
        drop(conn);
        self.get_card(id)
    }

    /// Restores a previously retracted experience card and re-indexes it in FTS5.
    pub fn restore_card(&self, id: &str) -> BrainResult<ExperienceCard> {
        let mut card = self.get_card(id)?;
        card.retracted = false;
        card.retracted_reason = None;
        self.upsert_card(&card)
    }

    pub fn delete_card(&self, id: &str) -> BrainResult<bool> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM experience_cards_fts WHERE card_id = ?1",
            params![id],
        )?;
        let affected = tx.execute("DELETE FROM experience_cards WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(affected > 0)
    }

    pub fn mark_exported_skill(&self, card_id: &str, skill_name: &str) -> BrainResult<()> {
        let conn = self.lock_conn();
        let now = Utc::now().to_rfc3339();
        let affected = conn.execute(
            "UPDATE experience_cards SET exported_skill_name = ?1, updated_at = ?2 WHERE id = ?3",
            params![skill_name, now, card_id],
        )?;
        if affected == 0 {
            return Err(BrainError::NotFound(card_id.to_string()));
        }
        Ok(())
    }

    /// Searches experiences via SQLite FTS5 (`bm25`) with sanitized tokenization and substring fallback
    /// so URLs, SQL quotes, hyphens, and CJK substrings never fail syntax parsing.
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        bump_recall: bool,
    ) -> BrainResult<Vec<RecalledExperience>> {
        let cap = limit.max(1);
        let tokens = tokenize_search_query(query);
        if tokens.is_empty() {
            return Ok(Vec::new());
        }

        let conn = self.lock_conn();
        let mut results: Vec<RecalledExperience> = Vec::new();
        let mut seen_ids: HashSet<String> = HashSet::new();

        if let Some(match_expr) = build_safe_fts5_match(&tokens) {
            let mut stmt = conn.prepare(
                "SELECT c.id, c.title, c.category, c.target_fingerprint, c.trigger_condition,
                        c.payload_template, c.pitfalls_json, c.tags_json, c.confidence, c.severity,
                        c.source_workspace, c.source_run_id, c.source_node_id, c.evidence_path,
                        c.causal_chain_summary, c.exported_skill_name, c.recall_count,
                        c.retracted, c.retracted_reason, c.created_at, c.updated_at,
                        c.description, c.pinned,
                        bm25(experience_cards_fts) AS rank_score
                 FROM experience_cards_fts
                 JOIN experience_cards c ON c.id = experience_cards_fts.card_id
                 WHERE experience_cards_fts MATCH ?1 AND c.retracted = 0
                 ORDER BY rank_score ASC, c.confidence DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![match_expr, cap as i64], |row| {
                let card = row_to_card(row)?;
                let bm25: f64 = row.get(23)?;
                Ok((card, bm25))
            })?;
            for r in rows {
                let (card, bm25) = r?;
                if seen_ids.insert(card.id.clone()) {
                    results.push(RecalledExperience {
                        score: (-bm25).max(0.01) + f64::from(card.confidence),
                        matched_via: "fts5_bm25".to_string(),
                        card,
                    });
                }
            }
        }

        // Substring fallback handles CJK phrases and URL path fragments (`LIKE` over indexed cards).
        if results.len() < cap {
            let mut stmt = conn.prepare(
                "SELECT id, title, category, target_fingerprint, trigger_condition, payload_template,
                        pitfalls_json, tags_json, confidence, severity, source_workspace,
                        source_run_id, source_node_id, evidence_path, causal_chain_summary,
                        exported_skill_name, recall_count, retracted, retracted_reason, created_at, updated_at,
                        description, pinned
                 FROM experience_cards
                 WHERE retracted = 0
                 ORDER BY pinned DESC, confidence DESC, updated_at DESC
                 LIMIT 250",
            )?;
            let rows = stmt.query_map([], row_to_card)?;
            for r in rows {
                if results.len() >= cap {
                    break;
                }
                let card = r?;
                if seen_ids.contains(&card.id) {
                    continue;
                }
                let haystack = format!(
                    "{}\n{}\n{}\n{}\n{}\n{}\n{}",
                    card.title,
                    card.category,
                    card.target_fingerprint,
                    card.trigger_condition,
                    card.payload_template,
                    card.tags.join(" "),
                    card.causal_chain_summary
                )
                .to_lowercase();
                let hit_count = tokens
                    .iter()
                    .filter(|tok| haystack.contains(&tok.to_lowercase()))
                    .count();
                if hit_count > 0 {
                    seen_ids.insert(card.id.clone());
                    results.push(RecalledExperience {
                        score: hit_count as f64 + f64::from(card.confidence),
                        matched_via: "substring_fallback".to_string(),
                        card,
                    });
                }
            }
        }

        if bump_recall && !results.is_empty() {
            for item in &mut results {
                conn.execute(
                    "UPDATE experience_cards SET recall_count = recall_count + 1 WHERE id = ?1",
                    params![item.card.id],
                )?;
                item.card.recall_count += 1;
            }
        }

        Ok(results)
    }

    /// Recalls relevant historical experiences for Planner injection from target, goal, and context hints.
    pub fn recall_planner_hints(
        &self,
        target: &str,
        goal: &str,
        extra_context: &[String],
        top_k: usize,
    ) -> BrainResult<Vec<RecalledExperience>> {
        if top_k == 0 {
            return Ok(Vec::new());
        }
        let mut combined = format!("{target} {goal}");
        for item in extra_context {
            combined.push(' ');
            combined.push_str(item);
        }
        self.search(&combined, top_k, true)
    }
}

fn row_to_card(row: &rusqlite::Row<'_>) -> rusqlite::Result<ExperienceCard> {
    let pitfalls_json: String = row.get(6)?;
    let tags_json: String = row.get(7)?;
    let pitfalls: Vec<String> = serde_json::from_str(&pitfalls_json).unwrap_or_default();
    let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
    let retracted_int: i64 = row.get(17)?;
    let description: String = row.get::<_, Option<String>>(21).unwrap_or(None).unwrap_or_default();
    let pinned_int: i64 = row.get::<_, i64>(22).unwrap_or(0);
    Ok(ExperienceCard {
        id: row.get(0)?,
        title: row.get(1)?,
        description,
        category: row.get(2)?,
        target_fingerprint: row.get(3)?,
        trigger_condition: row.get(4)?,
        payload_template: row.get(5)?,
        pitfalls,
        tags,
        confidence: row.get(8)?,
        severity: row.get(9)?,
        pinned: pinned_int != 0,
        source_workspace: row.get(10)?,
        source_run_id: row.get(11)?,
        source_node_id: row.get(12)?,
        evidence_path: row.get(13)?,
        causal_chain_summary: row.get(14)?,
        exported_skill_name: row.get(15)?,
        recall_count: row.get::<_, i64>(16)?.max(0) as u64,
        retracted: retracted_int != 0,
        retracted_reason: row.get(18)?,
        created_at: row.get(19)?,
        updated_at: row.get(20)?,
    })
}

fn migrate_brain_schema(conn: &Connection) -> BrainResult<()> {
    let mut stmt = conn.prepare("PRAGMA table_info(experience_cards)")?;
    let cols: HashSet<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .filter_map(Result::ok)
        .collect();
    if !cols.contains("retracted") {
        conn.execute(
            "ALTER TABLE experience_cards ADD COLUMN retracted INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    if !cols.contains("retracted_reason") {
        conn.execute(
            "ALTER TABLE experience_cards ADD COLUMN retracted_reason TEXT",
            [],
        )?;
    }
    if !cols.contains("description") {
        conn.execute(
            "ALTER TABLE experience_cards ADD COLUMN description TEXT NOT NULL DEFAULT ''",
            [],
        )?;
    }
    if !cols.contains("pinned") {
        conn.execute(
            "ALTER TABLE experience_cards ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS skill_opt_proposals (
            id TEXT PRIMARY KEY,
            skill_name TEXT NOT NULL,
            skill_md_path TEXT NOT NULL,
            source_run_id TEXT NOT NULL,
            rationale TEXT NOT NULL,
            ops_json TEXT NOT NULL,
            staged_diff TEXT NOT NULL,
            proposed_markdown TEXT NOT NULL,
            token_estimate INTEGER NOT NULL,
            status TEXT NOT NULL DEFAULT 'staged',
            rejection_reason TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_skill_opt_status
            ON skill_opt_proposals(status, updated_at DESC);
        CREATE TABLE IF NOT EXISTS rejected_edit_buffer (
            id TEXT PRIMARY KEY,
            skill_name TEXT NOT NULL,
            fingerprint TEXT NOT NULL,
            op_kind TEXT NOT NULL,
            summary TEXT NOT NULL,
            rejection_reason TEXT NOT NULL,
            created_at TEXT NOT NULL,
            UNIQUE(skill_name, fingerprint)
        );",
    )?;
    Ok(())
}

pub(crate) fn tokenize_search_query(query: &str) -> Vec<String> {
    let stop_words = [
        "http", "https", "www", "com", "net", "org", "localhost", "the", "and", "for", "with",
        "from", "that", "this", "into", "target", "goal", "flag", "capture",
    ];
    let fts_operators = ["and", "or", "not", "near"];

    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for raw_part in query.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
        let trimmed = raw_part.trim_matches(|c: char| !c.is_alphanumeric());
        if trimmed.is_empty() {
            continue;
        }
        // Split hyphenated ASCII identifiers only for secondary indexing while keeping clean tokens.
        for sub in trimmed.split(['-', '_']) {
            if sub.is_empty() {
                continue;
            }
            let lower = sub.to_lowercase();
            let is_ascii_only = sub.is_ascii();
            if is_ascii_only && lower.len() < 2 {
                continue;
            }
            if stop_words.contains(&lower.as_str()) || fts_operators.contains(&lower.as_str()) {
                continue;
            }
            if seen.insert(lower.clone()) {
                out.push(sub.to_string());
            }
        }
    }
    out
}

fn build_safe_fts5_match(tokens: &[String]) -> Option<String> {
    let terms: Vec<String> = tokens
        .iter()
        .take(12)
        .filter_map(|t| {
            let cleaned: String = t.chars().filter(|c| c.is_alphanumeric()).collect();
            if cleaned.is_empty() {
                return None;
            }
            // Quote each sanitized token so SQL/URL symbols or reserved words never break FTS5 MATCH.
            if cleaned.is_ascii() {
                Some(format!("\"{cleaned}\"*"))
            } else {
                Some(format!("\"{cleaned}\""))
            }
        })
        .collect();

    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" OR "))
    }
}
