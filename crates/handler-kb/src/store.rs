use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use handler_core::sha256_hex;
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::external::{ExternalKbSource, ExternalKbSourceKind, ExternalSyncReport};
use crate::models::{
    BackfillFindingInput, BackfillOutcome, KbEntry, KbEntryDraft, KbEntryType, KbListFilter,
    KbPreflightBundle, KbStats, KbTier,
};
use crate::seed::{load_artex_taxonomy_dir, load_builtin_markdown_dir, tokenize_bilingual_fts};

const KB_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS kb_v2_external_sources (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    location TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    read_only INTEGER NOT NULL DEFAULT 1,
    bm25_weight REAL NOT NULL DEFAULT 1.0,
    last_synced_at TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS kb_v2_entries (
    id TEXT PRIMARY KEY,
    code TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    tier TEXT NOT NULL,
    category TEXT NOT NULL,
    entry_type TEXT NOT NULL,
    source_id TEXT NOT NULL DEFAULT 'builtin',
    source_name TEXT NOT NULL DEFAULT '内置库',
    read_only INTEGER NOT NULL DEFAULT 0,
    product TEXT NOT NULL DEFAULT '',
    cwe_cve TEXT NOT NULL DEFAULT '',
    tags_json TEXT NOT NULL DEFAULT '[]',
    summary TEXT NOT NULL DEFAULT '',
    body TEXT NOT NULL DEFAULT '',
    verified INTEGER NOT NULL DEFAULT 0,
    verified_note TEXT NOT NULL DEFAULT '',
    engagement TEXT NOT NULL DEFAULT '',
    asset_target TEXT NOT NULL DEFAULT '',
    hit_count INTEGER NOT NULL DEFAULT 0,
    used_on_json TEXT NOT NULL DEFAULT '[]',
    content_sha256 TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS kb_v2_fts USING fts5(
    code UNINDEXED,
    title,
    tags,
    cwe_cve,
    body,
    tokenize='unicode61'
);

CREATE INDEX IF NOT EXISTS idx_kb_v2_tier ON kb_v2_entries(tier, verified DESC, hit_count DESC);
CREATE INDEX IF NOT EXISTS idx_kb_v2_source ON kb_v2_entries(source_id);
"#;

pub struct KnowledgeBaseStore {
    conn: Connection,
}

impl KnowledgeBaseStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
        conn.execute_batch(KB_SCHEMA_SQL)?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(KB_SCHEMA_SQL)?;
        Ok(Self { conn })
    }

    pub fn seed_from_artex_taxonomy(&self, dir: &Path, max_per_source: usize) -> Result<usize> {
        let drafts = load_artex_taxonomy_dir(dir, max_per_source);
        let mut count = 0usize;
        for draft in drafts {
            self.upsert_builtin_entry(draft)?;
            count += 1;
        }
        Ok(count)
    }

    pub fn seed_from_builtin_markdown(&self, kb_root: &Path) -> Result<usize> {
        let drafts = load_builtin_markdown_dir(kb_root);
        let mut count = 0usize;
        for draft in drafts {
            self.upsert_builtin_entry(draft)?;
            count += 1;
        }
        Ok(count)
    }

    /// Removes legacy `artex-*` codes once migrated to clean `kb-*` codes.
    pub fn purge_legacy_prefixed_codes(&self) -> Result<usize> {
        let mut stmt = self
            .conn
            .prepare("SELECT code FROM kb_v2_entries WHERE source_id = 'builtin' AND code LIKE 'artex-%'")?;
        let codes: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for code in &codes {
            self.conn.execute("DELETE FROM kb_v2_fts WHERE code = ?1", params![code])?;
            self.conn.execute("DELETE FROM kb_v2_entries WHERE code = ?1", params![code])?;
        }
        Ok(codes.len())
    }

    pub fn has_builtin_markdown_entries(&self) -> bool {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM kb_v2_entries WHERE source_id = 'builtin' AND code LIKE 'builtin-%'",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            > 0
    }

    pub fn stats(&self) -> Result<KbStats> {
        let mut stmt = self.conn.prepare(
            "SELECT
                COUNT(*),
                COALESCE(SUM(CASE WHEN verified = 1 THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(hit_count), 0),
                COALESCE(SUM(CASE WHEN tier = 'negative' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN tier = 'ammo' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN tier = 'playbook' THEN 1 ELSE 0 END), 0)
             FROM kb_v2_entries e
             LEFT JOIN kb_v2_external_sources s ON e.source_id = s.id
             WHERE e.source_id = 'builtin' OR COALESCE(s.enabled, 1) = 1",
        )?;
        let stats = stmt.query_row([], |row| {
            Ok(KbStats {
                total: row.get::<_, i64>(0)? as usize,
                verified: row.get::<_, i64>(1)? as usize,
                total_hits: row.get(2)?,
                negative: row.get::<_, i64>(3)? as usize,
                ammo: row.get::<_, i64>(4)? as usize,
                playbook: row.get::<_, i64>(5)? as usize,
            })
        })?;
        Ok(stats)
    }
}

fn normalize_code(raw: Option<String>, title: &str) -> String {
    if let Some(c) = raw {
        let trimmed = c.trim().to_ascii_lowercase();
        if !trimmed.is_empty() {
            return trimmed;
        }
    }
    let slug: String = title
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        format!("kb-{}", &Uuid::new_v4().to_string()[..8])
    } else {
        format!("kb-{}", &trimmed.chars().take(48).collect::<String>())
    }
}

fn row_to_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<KbEntry> {
    let tags_json: String = row.get(11)?;
    let used_on_json: String = row.get(19)?;
    Ok(KbEntry {
        id: row.get(0)?,
        code: row.get(1)?,
        title: row.get(2)?,
        tier: KbTier::parse(&row.get::<_, String>(3)?),
        category: row.get(4)?,
        entry_type: KbEntryType::parse(&row.get::<_, String>(5)?),
        source_id: row.get(6)?,
        source_name: row.get(7)?,
        read_only: row.get::<_, i64>(8)? != 0,
        product: row.get(9)?,
        cwe_cve: row.get(10)?,
        tags: serde_json::from_str(&tags_json).unwrap_or_default(),
        summary: row.get(12)?,
        body: row.get(13)?,
        verified: row.get::<_, i64>(14)? != 0,
        verified_note: row.get(15)?,
        engagement: row.get(16)?,
        asset_target: row.get(17)?,
        hit_count: row.get(18)?,
        used_on: serde_json::from_str(&used_on_json).unwrap_or_default(),
        content_sha256: row.get(20)?,
        updated_at: row.get(21)?,
    })
}

const SELECT_ENTRY_COLS: &str = "e.id, e.code, e.title, e.tier, e.category, e.entry_type, e.source_id, e.source_name, e.read_only, e.product, e.cwe_cve, e.tags_json, e.summary, e.body, e.verified, e.verified_note, e.engagement, e.asset_target, e.hit_count, e.used_on_json, e.content_sha256, e.updated_at";

impl KnowledgeBaseStore {
    fn sync_fts_row(&self, code: &str, title: &str, tags: &[String], cwe_cve: &str, body: &str) -> Result<()> {
        self.conn.execute("DELETE FROM kb_v2_fts WHERE code = ?1", params![code])?;
        let t_title = tokenize_bilingual_fts(title);
        let t_tags = tokenize_bilingual_fts(&tags.join(" "));
        let t_cwe = tokenize_bilingual_fts(cwe_cve);
        let t_body = tokenize_bilingual_fts(body);
        self.conn.execute(
            "INSERT INTO kb_v2_fts(code, title, tags, cwe_cve, body) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![code, t_title, t_tags, t_cwe, t_body],
        )?;
        Ok(())
    }

    pub fn upsert_builtin_entry(&self, draft: KbEntryDraft) -> Result<KbEntry> {
        self.upsert_entry_for_source(draft, "builtin", "内置库", false)
    }

    pub fn upsert_entry_for_source(
        &self,
        draft: KbEntryDraft,
        source_id: &str,
        source_name: &str,
        read_only: bool,
    ) -> Result<KbEntry> {
        let code = normalize_code(draft.code, &draft.title);
        let tier = draft.tier.unwrap_or_else(|| {
            if draft.verified {
                KbTier::Ammo
            } else {
                KbTier::Playbook
            }
        });
        let entry_type = draft.entry_type.unwrap_or(match tier {
            KbTier::Negative => KbEntryType::NegativeIntel,
            KbTier::Ammo => KbEntryType::Poc,
            KbTier::Playbook => KbEntryType::Methodology,
        });
        let now = Utc::now().to_rfc3339();
        let tags_json = serde_json::to_string(&draft.tags)?;
        let sha = sha256_hex(format!("{}\n{}\n{}", draft.title, draft.summary, draft.body).as_bytes());
        let id = Uuid::new_v4().to_string();

        self.conn.execute(
            "INSERT INTO kb_v2_entries (
                id, code, title, tier, category, entry_type, source_id, source_name, read_only,
                product, cwe_cve, tags_json, summary, body, verified, verified_note,
                engagement, asset_target, hit_count, used_on_json, content_sha256, updated_at
            ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,0,'[]',?19,?20)
            ON CONFLICT(code) DO UPDATE SET
                title = excluded.title,
                tier = excluded.tier,
                category = excluded.category,
                entry_type = excluded.entry_type,
                source_id = excluded.source_id,
                source_name = excluded.source_name,
                read_only = excluded.read_only,
                product = excluded.product,
                cwe_cve = excluded.cwe_cve,
                tags_json = excluded.tags_json,
                summary = excluded.summary,
                body = excluded.body,
                verified = excluded.verified,
                verified_note = excluded.verified_note,
                engagement = excluded.engagement,
                asset_target = excluded.asset_target,
                content_sha256 = excluded.content_sha256,
                updated_at = excluded.updated_at",
            params![
                id, code, draft.title, tier.as_str(), draft.category, entry_type.as_str(),
                source_id, source_name, if read_only { 1 } else { 0 },
                draft.product, draft.cwe_cve, tags_json, draft.summary, draft.body,
                if draft.verified { 1 } else { 0 }, draft.verified_note,
                draft.engagement, draft.asset_target, sha, now
            ],
        )?;
        self.sync_fts_row(&code, &draft.title, &draft.tags, &draft.cwe_cve, &draft.body)?;
        self.get_entry(&code, false, None)?
            .ok_or_else(|| anyhow!("failed to reload entry {code}"))
    }
}

impl KnowledgeBaseStore {
    pub fn get_entry(
        &self,
        code: &str,
        record_agent_reuse: bool,
        task_ref: Option<&str>,
    ) -> Result<Option<KbEntry>> {
        let sql = format!("SELECT {SELECT_ENTRY_COLS} FROM kb_v2_entries e WHERE e.code = ?1");
        let mut entry = match self.conn.query_row(&sql, params![code], row_to_entry).optional()? {
            Some(e) => e,
            None => return Ok(None),
        };
        if record_agent_reuse {
            entry.hit_count += 1;
            if let Some(t) = task_ref.map(str::trim).filter(|s| !s.is_empty()) {
                if !entry.used_on.iter().any(|x| x == t) {
                    entry.used_on.push(t.to_string());
                }
            }
            let used_json = serde_json::to_string(&entry.used_on)?;
            self.conn.execute(
                "UPDATE kb_v2_entries SET hit_count = ?1, used_on_json = ?2 WHERE code = ?3",
                params![entry.hit_count, used_json, code],
            )?;
        }
        Ok(Some(entry))
    }

    pub fn delete_entry(&self, code: &str) -> Result<bool> {
        let ro: Option<i64> = self
            .conn
            .query_row(
                "SELECT read_only FROM kb_v2_entries WHERE code = ?1",
                params![code],
                |r| r.get(0),
            )
            .optional()?;
        if ro == Some(1) {
            return Err(anyhow!("cannot delete read-only external entry '{code}'; clone to builtin or remove its external source"));
        }
        let changed = self.conn.execute("DELETE FROM kb_v2_entries WHERE code = ?1", params![code])?;
        self.conn.execute("DELETE FROM kb_v2_fts WHERE code = ?1", params![code])?;
        Ok(changed > 0)
    }

    pub fn clone_to_builtin(&self, code: &str) -> Result<KbEntry> {
        let src = self
            .get_entry(code, false, None)?
            .ok_or_else(|| anyhow!("entry '{code}' not found"))?;
        let new_code = format!("{}-local-{}", src.code, &Uuid::new_v4().to_string()[..6]);
        self.upsert_builtin_entry(KbEntryDraft {
            code: Some(new_code),
            title: format!("{} (本地副本)", src.title),
            tier: Some(src.tier),
            category: src.category,
            entry_type: Some(src.entry_type),
            product: src.product,
            cwe_cve: src.cwe_cve,
            tags: src.tags,
            summary: src.summary,
            body: src.body,
            verified: src.verified,
            verified_note: src.verified_note,
            engagement: src.engagement,
            asset_target: src.asset_target,
        })
    }

    pub fn backfill_from_finding(&self, input: BackfillFindingInput) -> Result<BackfillOutcome> {
        let cat = input.category.trim().to_ascii_lowercase();
        if cat.is_empty() || cat == "other" {
            return Ok(BackfillOutcome {
                persisted: false,
                reason: "rejected: category must not be empty or 'other'".to_string(),
                code: input.code,
            });
        }
        if input.engagement.trim().is_empty() || input.asset_target.trim().is_empty() {
            return Ok(BackfillOutcome {
                persisted: false,
                reason: "rejected: engagement and asset_target are required".to_string(),
                code: input.code,
            });
        }
        if !input.verified || input.verified_note.trim().is_empty() {
            return Ok(BackfillOutcome {
                persisted: false,
                reason: "rejected: verified=true and non-empty verified_note are required".to_string(),
                code: input.code,
            });
        }
        let saved = self.upsert_builtin_entry(KbEntryDraft {
            code: Some(input.code.clone()),
            title: input.title,
            tier: Some(KbTier::Ammo),
            category: input.category,
            entry_type: Some(KbEntryType::Poc),
            product: input.product,
            cwe_cve: input.cwe_cve,
            tags: input.tags,
            summary: input.summary,
            body: input.body,
            verified: true,
            verified_note: input.verified_note,
            engagement: input.engagement,
            asset_target: input.asset_target,
        })?;
        Ok(BackfillOutcome {
            persisted: true,
            reason: "backfilled into ammo tier preserving hit_count".to_string(),
            code: saved.code,
        })
    }
}

fn build_fts_query(raw: &str) -> String {
    let tok = tokenize_bilingual_fts(raw);
    let terms: Vec<String> = tok
        .split(|c: char| !c.is_alphanumeric() && !('\u{4E00}'..='\u{9FFF}').contains(&c))
        .filter(|s| !s.is_empty())
        .map(|s| format!("\"{}\"", s.replace('"', "")))
        .collect();
    terms.join(" OR ")
}

impl KnowledgeBaseStore {
    pub fn list_and_search(&self, filter: &KbListFilter) -> Result<Vec<KbEntry>> {
        let limit = filter.limit.unwrap_or(100).clamp(1, 500) as i64;
        let query_trimmed = filter.query.as_deref().map(str::trim).unwrap_or("");
        let mut results: Vec<KbEntry> = if !query_trimmed.is_empty() {
            let fts_q = build_fts_query(query_trimmed);
            if fts_q.is_empty() {
                Vec::new()
            } else {
                let match_expr = if filter.match_body {
                    fts_q
                } else {
                    format!("{{title tags cwe_cve}} : ({fts_q})")
                };
                let sql = format!(
                    "SELECT {SELECT_ENTRY_COLS}
                     FROM kb_v2_fts f
                     JOIN kb_v2_entries e ON e.code = f.code
                     LEFT JOIN kb_v2_external_sources s ON e.source_id = s.id
                     WHERE kb_v2_fts MATCH ?1
                       AND (e.source_id = 'builtin' OR COALESCE(s.enabled, 1) = 1)
                     ORDER BY (bm25(kb_v2_fts, 0.0, 3.0, 2.5, 2.5, 1.0) * COALESCE(s.bm25_weight, 1.0)
                               - (e.verified * 0.6) - (MIN(e.hit_count, 20) * 0.05)) ASC
                     LIMIT ?2"
                );
                let mut stmt = self.conn.prepare(&sql)?;
                let rows = stmt.query_map(params![match_expr, limit * 3], row_to_entry)?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            }
        } else {
            let sql = format!(
                "SELECT {SELECT_ENTRY_COLS}
                 FROM kb_v2_entries e
                 LEFT JOIN kb_v2_external_sources s ON e.source_id = s.id
                 WHERE e.source_id = 'builtin' OR COALESCE(s.enabled, 1) = 1
                 ORDER BY e.verified DESC, e.hit_count DESC, e.updated_at DESC
                 LIMIT ?1"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params![limit * 3], row_to_entry)?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        results.retain(|e| {
            if let Some(cat) = filter.category.as_deref().filter(|s| !s.is_empty() && *s != "all") {
                if !e.category.eq_ignore_ascii_case(cat) {
                    return false;
                }
            }
            if let Some(et) = filter.entry_type {
                if e.entry_type != et {
                    return false;
                }
            }
            if let Some(t) = filter.tier {
                if e.tier != t {
                    return false;
                }
            }
            if let Some(src) = filter.source_id.as_deref().filter(|s| !s.is_empty() && *s != "all") {
                if e.source_id != src {
                    return false;
                }
            }
            if filter.only_verified && !e.verified {
                return false;
            }
            true
        });
        results.truncate(limit as usize);
        Ok(results)
    }

    /// Agent Hook #1 + #2: preflight recall strictly budgeted to ammo<=3, playbook<=2, negative<=2.
    pub fn preflight_for_agent(&self, query: &str) -> Result<KbPreflightBundle> {
        let hits = self.list_and_search(&KbListFilter {
            query: Some(query.to_string()),
            match_body: true,
            limit: Some(40),
            ..Default::default()
        })?;
        let mut bundle = KbPreflightBundle {
            query: query.to_string(),
            ..Default::default()
        };
        for item in hits {
            match item.tier {
                KbTier::Ammo if bundle.ammo.len() < 3 => bundle.ammo.push(item),
                KbTier::Playbook if bundle.playbook.len() < 2 => bundle.playbook.push(item),
                KbTier::Negative if bundle.negative.len() < 2 => bundle.negative.push(item),
                _ => {}
            }
        }
        Ok(bundle)
    }
}

impl KnowledgeBaseStore {
    pub fn list_external_sources(&self) -> Result<Vec<ExternalKbSource>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.name, s.kind, s.location, s.enabled, s.read_only, s.bm25_weight,
                    (SELECT COUNT(*) FROM kb_v2_entries e WHERE e.source_id = s.id),
                    s.last_synced_at, s.created_at
             FROM kb_v2_external_sources s
             ORDER BY s.created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ExternalKbSource {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: ExternalKbSourceKind::parse(&r.get::<_, String>(2)?),
                location: r.get(3)?,
                enabled: r.get::<_, i64>(4)? != 0,
                read_only: r.get::<_, i64>(5)? != 0,
                bm25_weight: r.get(6)?,
                entry_count: r.get::<_, i64>(7)? as usize,
                last_synced_at: r.get(8)?,
                created_at: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn add_external_source(
        &self,
        name: &str,
        kind: ExternalKbSourceKind,
        location: &str,
        bm25_weight: f64,
    ) -> Result<ExternalKbSource> {
        let id = format!("ext-{}", &Uuid::new_v4().to_string()[..8]);
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO kb_v2_external_sources (id, name, kind, location, enabled, read_only, bm25_weight, created_at)
             VALUES (?1, ?2, ?3, ?4, 1, 1, ?5, ?6)",
            params![id, name.trim(), kind.as_str(), location.trim(), bm25_weight.clamp(0.1, 5.0), now],
        )?;
        let _ = self.sync_external_source(&id);
        self.list_external_sources()?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| anyhow!("added external source missing"))
    }

    pub fn set_external_source_enabled(&self, source_id: &str, enabled: bool) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE kb_v2_external_sources SET enabled = ?1 WHERE id = ?2",
            params![if enabled { 1 } else { 0 }, source_id],
        )?;
        Ok(n > 0)
    }

    pub fn set_external_source_weight(&self, source_id: &str, weight: f64) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE kb_v2_external_sources SET bm25_weight = ?1 WHERE id = ?2",
            params![weight.clamp(0.1, 5.0), source_id],
        )?;
        Ok(n > 0)
    }

    pub fn remove_external_source(&self, source_id: &str) -> Result<bool> {
        let mut stmt = self.conn.prepare("SELECT code FROM kb_v2_entries WHERE source_id = ?1")?;
        let codes: Vec<String> = stmt
            .query_map(params![source_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for code in codes {
            self.conn.execute("DELETE FROM kb_v2_fts WHERE code = ?1", params![code])?;
        }
        self.conn.execute("DELETE FROM kb_v2_entries WHERE source_id = ?1", params![source_id])?;
        let n = self.conn.execute("DELETE FROM kb_v2_external_sources WHERE id = ?1", params![source_id])?;
        Ok(n > 0)
    }
}

fn collect_markdown_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if p.file_name().and_then(|n| n.to_str()).map(|n| n.starts_with('.')).unwrap_or(false) {
                continue;
            }
            collect_markdown_files(&p, out);
        } else if matches!(
            p.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref(),
            Some("md") | Some("markdown") | Some("txt")
        ) {
            out.push(p);
        }
    }
}

impl KnowledgeBaseStore {
    pub fn sync_external_source(&self, source_id: &str) -> Result<ExternalSyncReport> {
        let src = self
            .list_external_sources()?
            .into_iter()
            .find(|s| s.id == source_id)
            .ok_or_else(|| anyhow!("external source '{source_id}' not found"))?;
        let mut report = ExternalSyncReport {
            source_id: src.id.clone(),
            ..Default::default()
        };
        let root = PathBuf::from(&src.location);
        if !root.exists() {
            return Ok(report);
        }
        let mut existing: HashMap<String, (String, String)> = HashMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT code, content_sha256, asset_target FROM kb_v2_entries WHERE source_id = ?1")?;
            let rows = stmt.query_map(params![source_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
            })?;
            for row in rows.flatten() {
                existing.insert(row.0, (row.1, row.2));
            }
        }
        let mut files = Vec::new();
        collect_markdown_files(&root, &mut files);
        let mut seen = HashSet::new();
        for file in files {
            let rel = file.strip_prefix(&root).unwrap_or(&file).to_string_lossy().replace('\\', "/");
            let code = normalize_code(Some(format!("{}-{}", src.id, rel)), &rel);
            seen.insert(code.clone());
            let Ok(raw) = fs::read_to_string(&file) else {
                continue;
            };
            let title = raw
                .lines()
                .find_map(|l| l.trim().strip_prefix("# ").map(str::to_string))
                .unwrap_or_else(|| {
                    file.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("note")
                        .to_string()
                });
            let summary: String = raw.lines().take(3).collect::<Vec<_>>().join(" ").chars().take(180).collect();
            let sha = sha256_hex(format!("{title}\n{summary}\n{raw}").as_bytes());
            if let Some((old_sha, old_rel)) = existing.get(&code) {
                if old_sha == &sha {
                    if old_rel.is_empty() {
                        let _ = self.conn.execute(
                            "UPDATE kb_v2_entries SET asset_target = ?1 WHERE code = ?2",
                            params![rel, code],
                        );
                    }
                    report.skipped_unchanged += 1;
                    continue;
                }
            }
            self.upsert_entry_for_source(
                KbEntryDraft {
                    code: Some(code),
                    title,
                    tier: Some(KbTier::Playbook),
                    category: "source-audit".to_string(),
                    entry_type: Some(KbEntryType::Methodology),
                    product: src.name.clone(),
                    cwe_cve: String::new(),
                    tags: vec!["external".to_string(), src.name.clone()],
                    summary,
                    body: raw,
                    verified: false,
                    verified_note: String::new(),
                    engagement: String::new(),
                    asset_target: rel,
                },
                &src.id,
                &src.name,
                true,
            )?;
            report.indexed += 1;
        }
        for stale_code in existing.keys().filter(|c| !seen.contains(*c)) {
            self.conn.execute("DELETE FROM kb_v2_entries WHERE code = ?1", params![stale_code])?;
            self.conn.execute("DELETE FROM kb_v2_fts WHERE code = ?1", params![stale_code])?;
            report.removed += 1;
        }
        self.conn.execute(
            "UPDATE kb_v2_external_sources SET last_synced_at = ?1 WHERE id = ?2",
            params![Utc::now().to_rfc3339(), source_id],
        )?;
        Ok(report)
    }

    pub fn export_builtin_json(&self) -> Result<String> {
        let entries = self.list_and_search(&KbListFilter {
            source_id: Some("builtin".to_string()),
            limit: Some(500),
            ..Default::default()
        })?;
        serde_json::to_string_pretty(&entries).context("serialize kb export")
    }

    pub fn import_entries_json(&self, raw_json: &str) -> Result<usize> {
        let drafts: Vec<KbEntryDraft> = serde_json::from_str(raw_json)?;
        let mut n = 0usize;
        for d in drafts {
            self.upsert_builtin_entry(d)?;
            n += 1;
        }
        Ok(n)
    }
}
