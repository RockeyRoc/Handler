use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use chrono::Utc;
use handler_core::{
    expand_tilde, hidden_std_command, parse_skill_markdown_lenient, McpServerConfig,
    SkillIndexEntry, SkillMetadata, SkillRegistry,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::{BrainError, BrainResult};
use crate::skill_export::slugify_skill_name;
use crate::store::tokenize_search_query;

const INIT_SKILLS_INDEX_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS skills_catalog (
    name TEXT PRIMARY KEY,
    category TEXT NOT NULL,
    source_group TEXT NOT NULL,
    summary TEXT NOT NULL,
    triggers_json TEXT NOT NULL,
    required_mcp_tools_json TEXT NOT NULL,
    offline_ready INTEGER NOT NULL DEFAULT 1,
    skill_dir TEXT NOT NULL,
    skill_md_path TEXT NOT NULL,
    scripts_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_skills_category ON skills_catalog(category, name);
CREATE INDEX IF NOT EXISTS idx_skills_source_group ON skills_catalog(source_group, name);

CREATE VIRTUAL TABLE IF NOT EXISTS skills_fts USING fts5(
    name,
    category,
    source_group,
    triggers,
    summary,
    tokenize='unicode61'
);
"#;

/// Indexed skill record persisted in `~/.handler/skills_index.db`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexedSkillRecord {
    pub name: String,
    pub category: String,
    pub source_group: String,
    pub summary: String,
    pub triggers: Vec<String>,
    pub required_mcp_tools: Vec<String>,
    pub offline_ready: bool,
    pub skill_dir: String,
    pub skill_md_path: String,
    pub scripts: Vec<String>,
    pub updated_at: String,
}

impl IndexedSkillRecord {
    pub fn to_skill_index_entry(&self) -> SkillIndexEntry {
        SkillIndexEntry {
            meta: SkillMetadata {
                name: self.name.clone(),
                category: self.category.clone(),
                triggers: self.triggers.clone(),
                summary: self.summary.clone(),
                offline_ready: self.offline_ready,
                required_mcp_tools: self.required_mcp_tools.clone(),
                ..Default::default()
            },
            skill_dir: PathBuf::from(&self.skill_dir),
            skill_md_path: PathBuf::from(&self.skill_md_path),
            scripts: self.scripts.iter().map(PathBuf::from).collect(),
            source_group: Some(self.source_group.clone()),
        }
    }
}

/// FTS5 search hit with rank and query latency telemetry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillSearchResult {
    pub query: String,
    pub elapsed_ms: u64,
    pub total_indexed: usize,
    pub hits: Vec<IndexedSkillRecord>,
}

/// Summary returned after syncing CyberStrike 7,600+ or another external skill pack.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncPackSummary {
    pub source_dir: String,
    pub indexed_count: usize,
    pub total_in_db: usize,
    pub elapsed_ms: u64,
    pub linked_dest: Option<String>,
}

/// High-speed SQLite FTS5 index (`~/.handler/skills_index.db`) capable of `< 20ms` recall over 10,000+ skills.
pub struct SkillsIndexStore {
    conn: Mutex<Connection>,
    path: PathBuf,
}

impl SkillsIndexStore {
    pub fn default_db_path() -> PathBuf {
        expand_tilde("~/.handler/skills_index.db")
    }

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
        conn.execute_batch(INIT_SKILLS_INDEX_SQL)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
        })
    }

    pub fn open_in_memory() -> BrainResult<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(INIT_SKILLS_INDEX_SQL)?;
        Ok(Self {
            conn: Mutex::new(conn),
            path: PathBuf::from(":memory:"),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn total_count(&self) -> BrainResult<usize> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM skills_catalog", [], |r| r.get(0))?;
        Ok(count.max(0) as usize)
    }

    /// Bulk-upserts indexed skill records inside a single SQLite transaction.
    pub fn upsert_many(&self, records: &[IndexedSkillRecord]) -> BrainResult<usize> {
        if records.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction()?;
        {
            let mut upsert_stmt = tx.prepare(
                "INSERT INTO skills_catalog (
                    name, category, source_group, summary, triggers_json,
                    required_mcp_tools_json, offline_ready, skill_dir, skill_md_path,
                    scripts_json, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(name) DO UPDATE SET
                    category = excluded.category,
                    source_group = excluded.source_group,
                    summary = excluded.summary,
                    triggers_json = excluded.triggers_json,
                    required_mcp_tools_json = excluded.required_mcp_tools_json,
                    offline_ready = excluded.offline_ready,
                    skill_dir = excluded.skill_dir,
                    skill_md_path = excluded.skill_md_path,
                    scripts_json = excluded.scripts_json,
                    updated_at = excluded.updated_at",
            )?;
            let mut del_fts = tx.prepare("DELETE FROM skills_fts WHERE name = ?1")?;
            let mut ins_fts = tx.prepare(
                "INSERT INTO skills_fts (name, category, source_group, triggers, summary)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;

            for rec in records {
                let triggers_json = serde_json::to_string(&rec.triggers)?;
                let mcp_json = serde_json::to_string(&rec.required_mcp_tools)?;
                let scripts_json = serde_json::to_string(&rec.scripts)?;
                upsert_stmt.execute(params![
                    rec.name,
                    rec.category,
                    rec.source_group,
                    rec.summary,
                    triggers_json,
                    mcp_json,
                    if rec.offline_ready { 1i64 } else { 0i64 },
                    rec.skill_dir,
                    rec.skill_md_path,
                    scripts_json,
                    rec.updated_at,
                ])?;
                del_fts.execute(params![rec.name])?;
                ins_fts.execute(params![
                    rec.name,
                    rec.category,
                    rec.source_group,
                    rec.triggers.join(" "),
                    rec.summary,
                ])?;
            }
        }
        tx.commit()?;
        Ok(records.len())
    }

    /// Indexes all entries from an in-memory `SkillRegistry` scan.
    pub fn index_registry(&self, reg: &SkillRegistry, override_source: Option<&str>) -> BrainResult<usize> {
        let now = Utc::now().to_rfc3339();
        let records: Vec<IndexedSkillRecord> = reg
            .list()
            .iter()
            .map(|e| IndexedSkillRecord {
                name: e.meta.name.clone(),
                category: e.meta.category.clone(),
                source_group: override_source
                    .map(ToString::to_string)
                    .or_else(|| e.source_group.clone())
                    .unwrap_or_else(|| "library".to_string()),
                summary: e.meta.summary.clone(),
                triggers: e.meta.triggers.clone(),
                required_mcp_tools: e.meta.required_mcp_tools.clone(),
                offline_ready: e.meta.offline_ready,
                skill_dir: e.skill_dir.display().to_string(),
                skill_md_path: e.skill_md_path.display().to_string(),
                scripts: e.scripts.iter().map(|p| p.display().to_string()).collect(),
                updated_at: now.clone(),
            })
            .collect();
        self.upsert_many(&records)
    }

    pub fn get_by_name(&self, name: &str) -> BrainResult<Option<IndexedSkillRecord>> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT name, category, source_group, summary, triggers_json,
                    required_mcp_tools_json, offline_ready, skill_dir, skill_md_path,
                    scripts_json, updated_at
             FROM skills_catalog WHERE name = ?1",
        )?;
        Ok(stmt.query_row(params![name], row_to_skill_record).optional()?)
    }

    pub fn list_paginated(
        &self,
        category: Option<&str>,
        source_group: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> BrainResult<Vec<IndexedSkillRecord>> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let cap = limit.clamp(1, 500) as i64;
        let off = offset as i64;

        let mut clauses = Vec::new();
        let mut args: Vec<rusqlite::types::Value> = Vec::new();

        if let Some(cat) = category.map(str::trim).filter(|s| !s.is_empty() && *s != "all") {
            clauses.push("category = ?");
            args.push(cat.to_string().into());
        }
        if let Some(src) = source_group.map(str::trim).filter(|s| !s.is_empty() && *s != "all") {
            clauses.push("source_group = ?");
            args.push(src.to_string().into());
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let sql = format!(
            "SELECT name, category, source_group, summary, triggers_json,
                    required_mcp_tools_json, offline_ready, skill_dir, skill_md_path,
                    scripts_json, updated_at
             FROM skills_catalog
             {where_sql}
             ORDER BY source_group ASC, category ASC, name ASC
             LIMIT ? OFFSET ?"
        );
        args.push(cap.into());
        args.push(off.into());

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args), row_to_skill_record)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Sub-20ms FTS5 search across 7,600+ skills with automatic LIKE fallback.
    pub fn search(
        &self,
        query: &str,
        category: Option<&str>,
        offline_only: bool,
        limit: usize,
    ) -> BrainResult<SkillSearchResult> {
        let started = Instant::now();
        let total_indexed = self.total_count()?;
        let cap = limit.clamp(1, 200);
        let trimmed = query.trim();

        if trimmed.is_empty() {
            let hits = self.list_paginated(category, None, 0, cap)?;
            let hits: Vec<IndexedSkillRecord> = if offline_only {
                hits.into_iter().filter(|h| h.offline_ready).collect()
            } else {
                hits
            };
            return Ok(SkillSearchResult {
                query: trimmed.to_string(),
                elapsed_ms: started.elapsed().as_millis() as u64,
                total_indexed,
                hits,
            });
        }

        let tokens = tokenize_search_query(trimmed);
        let fts_match = build_skills_fts_match(&tokens);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut hits = Vec::new();

        if let Some(expr) = fts_match {
            let cat_filter = category
                .map(str::trim)
                .filter(|s| !s.is_empty() && *s != "all");
            let off_sql = if offline_only {
                "AND c.offline_ready = 1"
            } else {
                ""
            };
            if let Some(cat) = cat_filter {
                let sql = format!(
                    "SELECT c.name, c.category, c.source_group, c.summary, c.triggers_json,
                            c.required_mcp_tools_json, c.offline_ready, c.skill_dir, c.skill_md_path,
                            c.scripts_json, c.updated_at
                     FROM skills_fts f
                     JOIN skills_catalog c ON c.name = f.name
                     WHERE skills_fts MATCH ?1 AND c.category = ?2 {off_sql}
                     ORDER BY bm25(skills_fts, 4.0, 2.0, 1.0, 3.0, 1.5)
                     LIMIT ?3"
                );
                let mut stmt = conn.prepare(&sql)?;
                let rows = stmt.query_map(params![expr, cat, cap as i64], row_to_skill_record)?;
                for r in rows {
                    hits.push(r?);
                }
            } else {
                let sql = format!(
                    "SELECT c.name, c.category, c.source_group, c.summary, c.triggers_json,
                            c.required_mcp_tools_json, c.offline_ready, c.skill_dir, c.skill_md_path,
                            c.scripts_json, c.updated_at
                     FROM skills_fts f
                     JOIN skills_catalog c ON c.name = f.name
                     WHERE skills_fts MATCH ?1 {off_sql}
                     ORDER BY bm25(skills_fts, 4.0, 2.0, 1.0, 3.0, 1.5)
                     LIMIT ?2"
                );
                let mut stmt = conn.prepare(&sql)?;
                let rows = stmt.query_map(params![expr, cap as i64], row_to_skill_record)?;
                for r in rows {
                    hits.push(r?);
                }
            }
        }

        if hits.is_empty() {
            let like_pat = format!("%{trimmed}%");
            let off_sql = if offline_only {
                "AND offline_ready = 1"
            } else {
                ""
            };
            let sql = format!(
                "SELECT name, category, source_group, summary, triggers_json,
                        required_mcp_tools_json, offline_ready, skill_dir, skill_md_path,
                        scripts_json, updated_at
                 FROM skills_catalog
                 WHERE (name LIKE ?1 OR summary LIKE ?1 OR triggers_json LIKE ?1 OR category LIKE ?1)
                 {off_sql}
                 ORDER BY name ASC
                 LIMIT ?2"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![like_pat, cap as i64], row_to_skill_record)?;
            for r in rows {
                hits.push(r?);
            }
        }

        Ok(SkillSearchResult {
            query: trimmed.to_string(),
            elapsed_ms: started.elapsed().as_millis() as u64,
            total_indexed,
            hits,
        })
    }

    /// Imports CyberStrike's 7,600+ skill pack (or any large skill folder) directly into `skills_index.db`,
    /// optionally linking `dest_pack_dir` (e.g. `~/.handler/skills/cyberstrike`) without copying 7,600 files.
    pub fn sync_cyberstrike_pack(
        &self,
        source_dir: &Path,
        dest_pack_dir: Option<&Path>,
    ) -> BrainResult<SyncPackSummary> {
        if !source_dir.is_dir() {
            return Err(BrainError::Validation(format!(
                "CyberStrike skill source directory not found: {}",
                source_dir.display()
            )));
        }
        let started = Instant::now();

        // Optional CyberStrike `index.json` enrichment
        let index_meta = load_cyberstrike_index_json(&source_dir.join("index.json"));

        let mut skill_files = Vec::new();
        collect_skill_md_fast(source_dir, &mut skill_files)?;
        skill_files.sort();

        let now = Utc::now().to_rfc3339();
        let mut used_names: HashSet<String> = HashSet::with_capacity(skill_files.len());
        let mut records: Vec<IndexedSkillRecord> = Vec::with_capacity(skill_files.len());

        for md_path in skill_files {
            let Ok(raw) = fs::read_to_string(&md_path) else {
                continue;
            };
            let (mut meta, _) = parse_skill_markdown_lenient(&raw, &md_path)?;
            if let Some(extra) = index_meta.get(&meta.name) {
                if !extra.tags.is_empty() && meta.triggers.is_empty() {
                    meta.triggers = extra.tags.clone();
                }
                if let Some(ref cat) = extra.category {
                    if meta.category == "general" || meta.category.is_empty() {
                        meta.category = cat.clone();
                    }
                }
                if let Some(ref desc) = extra.description {
                    if meta.summary.is_empty() {
                        meta.summary = desc.clone();
                    }
                }
            }

            let mut canonical_name = meta.name.clone();
            if !used_names.insert(canonical_name.clone()) {
                let rel_hint = md_path
                    .parent()
                    .and_then(|p| p.strip_prefix(source_dir).ok())
                    .map(|p| {
                        p.to_string_lossy()
                            .replace(['/', '\\', ' '], "-")
                            .to_ascii_lowercase()
                    })
                    .unwrap_or_else(|| "cs".to_string());
                canonical_name = if rel_hint.is_empty() {
                    format!("cs-{}", meta.name)
                } else {
                    rel_hint
                };
                let mut suffix = 2usize;
                while !used_names.insert(canonical_name.clone()) {
                    canonical_name = format!("{}-{suffix}", meta.name);
                    suffix += 1;
                }
            }

            let skill_dir = md_path.parent().map(Path::to_path_buf).unwrap_or_default();
            records.push(IndexedSkillRecord {
                name: canonical_name,
                category: if meta.category.trim().is_empty() {
                    "cyberstrike".to_string()
                } else {
                    meta.category
                },
                source_group: "cyberstrike".to_string(),
                summary: meta.summary,
                triggers: meta.triggers,
                required_mcp_tools: meta.required_mcp_tools,
                offline_ready: meta.offline_ready,
                skill_dir: skill_dir.display().to_string(),
                skill_md_path: md_path.display().to_string(),
                scripts: Vec::new(),
                updated_at: now.clone(),
            });
        }

        let indexed_count = self.upsert_many(&records)?;

        let linked_dest = if let Some(dest) = dest_pack_dir {
            if !dest.exists() {
                if let Some(p) = dest.parent() {
                    let _ = fs::create_dir_all(p);
                }
                let _ = link_or_copy_dir(source_dir, dest, true);
            }
            Some(dest.display().to_string())
        } else {
            None
        };

        let total_in_db = self.total_count()?;
        Ok(SyncPackSummary {
            source_dir: source_dir.display().to_string(),
            indexed_count,
            total_in_db,
            elapsed_ms: started.elapsed().as_millis() as u64,
            linked_dest,
        })
    }
}

#[derive(Debug, Deserialize)]
struct CyberStrikeIndexFile {
    #[serde(default)]
    skills: Vec<CyberStrikeIndexEntry>,
}

#[derive(Debug, Deserialize)]
struct CyberStrikeIndexEntry {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

fn load_cyberstrike_index_json(path: &Path) -> HashMap<String, CyberStrikeIndexEntry> {
    let mut map = HashMap::new();
    let Ok(raw) = fs::read_to_string(path) else {
        return map;
    };
    let Ok(parsed) = serde_json::from_str::<CyberStrikeIndexFile>(&raw) else {
        return map;
    };
    for item in parsed.skills {
        map.insert(item.name.clone(), item);
    }
    map
}

fn collect_skill_md_fast(dir: &Path, out: &mut Vec<PathBuf>) -> BrainResult<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            collect_skill_md_fast(&path, out)?;
        } else if ft.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(|n| n == "SKILL.md")
        {
            out.push(path);
        }
    }
    Ok(())
}

fn row_to_skill_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<IndexedSkillRecord> {
    let triggers_json: String = row.get(4)?;
    let mcp_json: String = row.get(5)?;
    let offline_i: i64 = row.get(6)?;
    let scripts_json: String = row.get(9)?;
    Ok(IndexedSkillRecord {
        name: row.get(0)?,
        category: row.get(1)?,
        source_group: row.get(2)?,
        summary: row.get(3)?,
        triggers: serde_json::from_str(&triggers_json).unwrap_or_default(),
        required_mcp_tools: serde_json::from_str(&mcp_json).unwrap_or_default(),
        offline_ready: offline_i != 0,
        skill_dir: row.get(7)?,
        skill_md_path: row.get(8)?,
        scripts: serde_json::from_str(&scripts_json).unwrap_or_default(),
        updated_at: row.get(10)?,
    })
}

fn build_skills_fts_match(tokens: &[String]) -> Option<String> {
    let terms: Vec<String> = tokens
        .iter()
        .take(10)
        .filter_map(|t| {
            let cleaned: String = t.chars().filter(|c| c.is_alphanumeric()).collect();
            if cleaned.is_empty() {
                None
            } else if cleaned.is_ascii() {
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

/// Distribution strategy across external agents (`design_v0_4.md` §6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillEnableMode {
    #[default]
    Symlink,
    Copy,
    PerAgent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillLibraryState {
    #[serde(default)]
    pub enable_mode: SkillEnableMode,
    #[serde(default = "default_router_true")]
    pub router_enabled: bool,
    #[serde(default = "default_router_name")]
    pub router_skill_name: String,
    #[serde(default)]
    pub per_skill_agents: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub synced_targets: Vec<String>,
}

fn default_router_true() -> bool {
    true
}

fn default_router_name() -> String {
    "handler-skills".to_string()
}

impl Default for SkillLibraryState {
    fn default() -> Self {
        Self {
            enable_mode: SkillEnableMode::Symlink,
            router_enabled: true,
            router_skill_name: default_router_name(),
            per_skill_agents: BTreeMap::new(),
            synced_targets: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillSyncReport {
    pub state: SkillLibraryState,
    pub router_md_path: Option<String>,
    pub linked_agents: Vec<String>,
    pub total_skills_available: usize,
}

/// Manages Handler's Single Source of Truth skill library (`~/.handler/skills/`),
/// cross-agent symlinks/junctions/copies, and the `handler-skills` routing meta-skill.
pub struct SkillLibraryManager {
    pub library_root: PathBuf,
    pub state_path: PathBuf,
    pub router_root: PathBuf,
}

impl SkillLibraryManager {
    pub fn new(library_root: PathBuf) -> Self {
        let handler_home = library_root
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| expand_tilde("~/.handler"));
        Self {
            state_path: handler_home.join("skill_library_state.json"),
            router_root: handler_home.join("router"),
            library_root,
        }
    }

    pub fn load_state(&self) -> SkillLibraryState {
        if let Ok(raw) = fs::read_to_string(&self.state_path) {
            if let Ok(st) = serde_json::from_str::<SkillLibraryState>(&raw) {
                return st;
            }
        }
        SkillLibraryState::default()
    }

    pub fn save_state(&self, state: &SkillLibraryState) -> BrainResult<()> {
        if let Some(parent) = self.state_path.parent() {
            fs::create_dir_all(parent).map_err(|source| BrainError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        fs::write(&self.state_path, serde_json::to_string_pretty(state)?).map_err(|source| {
            BrainError::Io {
                path: self.state_path.clone(),
                source,
            }
        })?;
        Ok(())
    }

    /// Generates `~/.handler/router/handler-skills/SKILL.md` (< 250 tokens) so external agents
    /// keep only ONE skill description in their system prompt regardless of having 7,600+ skills.
    pub fn write_router_meta_skill(&self, total_skills: usize) -> BrainResult<PathBuf> {
        let router_dir = self.router_root.join("handler-skills");
        fs::create_dir_all(&router_dir).map_err(|source| BrainError::Io {
            path: router_dir.clone(),
            source,
        })?;
        let md_path = router_dir.join("SKILL.md");
        let content = format!(
            "---\nname: handler-skills\ncategory: router\ntriggers:\n  - search\n  - skills\n  - sop\n  - cyberstrike\nsummary: Dynamic FTS5 skill router over {total_skills} Handler & CyberStrike security SOPs (<20ms recall).\noffline_ready: true\n---\n\n# Handler Unified Skill Router\n\nInstead of loading {total_skills}+ skill descriptions into your prompt, retrieve only what your current target needs:\n\n1. Search relevant skills via FTS5:\n   ```bash\n   handler skills search \"<target or vulnerability keyword>\" --limit 8\n   ```\n2. Load the full L1 SOP for at most 1–2 matched skills:\n   ```bash\n   handler skills show <skill_name>\n   ```\n"
        );
        fs::write(&md_path, content).map_err(|source| BrainError::Io {
            path: md_path.clone(),
            source,
        })?;
        Ok(md_path)
    }

    /// Applies the current `SkillLibraryState` across a map of `(agent_id -> agent_skills_dir)`.
    pub fn sync_to_agent_dirs(
        &self,
        agent_skill_dirs: &BTreeMap<String, PathBuf>,
        index: &SkillsIndexStore,
    ) -> BrainResult<SkillSyncReport> {
        let mut state = self.load_state();
        let total_skills = index.total_count()?;
        let router_md = if state.router_enabled {
            Some(self.write_router_meta_skill(total_skills)?)
        } else {
            None
        };

        let mut linked_agents = Vec::new();
        for (agent_id, target_dir) in agent_skill_dirs {
            fs::create_dir_all(target_dir).map_err(|source| BrainError::Io {
                path: target_dir.clone(),
                source,
            })?;

            if state.router_enabled {
                // Remove bulk individual links managed by Handler when router is active
                let router_src = self.router_root.join("handler-skills");
                let router_dst = target_dir.join("handler-skills");
                remove_existing_target(&router_dst);
                let prefer_symlink = state.enable_mode != SkillEnableMode::Copy;
                link_or_copy_dir(&router_src, &router_dst, prefer_symlink)?;
                linked_agents.push(agent_id.clone());
            } else {
                // Link/copy top library skills (respecting per-skill agent selection if configured)
                let router_dst = target_dir.join("handler-skills");
                remove_existing_target(&router_dst);
                let skills = index.list_paginated(None, Some("library"), 0, 200)?;
                let prefer_symlink = state.enable_mode != SkillEnableMode::Copy;
                for s in skills {
                    if state.enable_mode == SkillEnableMode::PerAgent {
                        let allowed = state
                            .per_skill_agents
                            .get(&s.name)
                            .map(|list| list.iter().any(|a| a == agent_id || a == "all"))
                            .unwrap_or(true);
                        if !allowed {
                            continue;
                        }
                    }
                    let src = PathBuf::from(&s.skill_dir);
                    if src.is_dir() {
                        let dst = target_dir.join(&s.name);
                        remove_existing_target(&dst);
                        let _ = link_or_copy_dir(&src, &dst, prefer_symlink);
                    }
                }
                linked_agents.push(agent_id.clone());
            }
        }

        state.synced_targets = linked_agents.clone();
        self.save_state(&state)?;

        Ok(SkillSyncReport {
            state,
            router_md_path: router_md.map(|p| p.display().to_string()),
            linked_agents,
            total_skills_available: total_skills,
        })
    }

    /// Creates a new custom skill in `~/.handler/skills/<slug>/SKILL.md` and indexes it into FTS5.
    pub fn create_custom_skill(
        &self,
        name: &str,
        category: &str,
        summary: &str,
        triggers: Vec<String>,
        body: &str,
        offline_ready: bool,
        index: &SkillsIndexStore,
    ) -> BrainResult<IndexedSkillRecord> {
        let slug = slugify_skill_name(name);
        if slug.is_empty() {
            return Err(BrainError::Validation("skill name cannot be empty".to_string()));
        }
        let cat = if category.trim().is_empty() {
            "custom"
        } else {
            category.trim()
        };
        let skill_dir = self.library_root.join(&slug);
        fs::create_dir_all(&skill_dir).map_err(|source| BrainError::Io {
            path: skill_dir.clone(),
            source,
        })?;
        let md_path = skill_dir.join("SKILL.md");

        let meta = SkillMetadata {
            name: slug.clone(),
            category: cat.to_string(),
            triggers: triggers.clone(),
            summary: summary.trim().to_string(),
            offline_ready,
            required_mcp_tools: Vec::new(),
            ..Default::default()
        };
        let yaml_raw = serde_yaml::to_string(&meta)?;
        let yaml_body = yaml_raw
            .strip_prefix("---\n")
            .unwrap_or(&yaml_raw)
            .trim_end();
        let full_md = format!("---\n{yaml_body}\n---\n\n{}\n", body.trim());
        fs::write(&md_path, full_md).map_err(|source| BrainError::Io {
            path: md_path.clone(),
            source,
        })?;

        let rec = IndexedSkillRecord {
            name: slug,
            category: cat.to_string(),
            source_group: "library".to_string(),
            summary: meta.summary,
            triggers,
            required_mcp_tools: Vec::new(),
            offline_ready,
            skill_dir: skill_dir.display().to_string(),
            skill_md_path: md_path.display().to_string(),
            scripts: Vec::new(),
            updated_at: Utc::now().to_rfc3339(),
        };
        index.upsert_many(std::slice::from_ref(&rec))?;
        Ok(rec)
    }

    /// Imports skills from a local directory, `owner/repo` shorthand, or Git repository URL.
    pub fn import_source(
        &self,
        source_spec: &str,
        index: &SkillsIndexStore,
    ) -> BrainResult<SyncPackSummary> {
        let trimmed = source_spec.trim();
        if trimmed.is_empty() {
            return Err(BrainError::Validation("import source cannot be empty".to_string()));
        }

        let local_cand = expand_tilde(trimmed);
        if local_cand.is_dir() {
            let folder_name = local_cand
                .file_name()
                .and_then(|s| s.to_str())
                .map(slugify_skill_name)
                .unwrap_or_else(|| "imported".to_string());
            let dest = self.library_root.join(&folder_name);
            return index.sync_cyberstrike_pack(&local_cand, Some(&dest));
        }

        // Convert `owner/repo` -> https://github.com/owner/repo.git
        let git_url = if !trimmed.contains("://")
            && !trimmed.starts_with("git@")
            && trimmed.split('/').count() == 2
        {
            format!("https://github.com/{trimmed}.git")
        } else {
            trimmed.to_string()
        };

        let repo_slug = git_url
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .rsplit('/')
            .next()
            .map(slugify_skill_name)
            .unwrap_or_else(|| format!("repo-{}", Utc::now().timestamp()));
        let repos_dir = self.library_root.join("_repos");
        fs::create_dir_all(&repos_dir).map_err(|source| BrainError::Io {
            path: repos_dir.clone(),
            source,
        })?;
        let target_dir = repos_dir.join(&repo_slug);

        let status = if target_dir.exists() {
            hidden_std_command("git")
                .arg("-C")
                .arg(&target_dir)
                .args(["pull", "--ff-only"])
                .status()
        } else {
            hidden_std_command("git")
                .args(["clone", "--depth", "1", &git_url])
                .arg(&target_dir)
                .status()
        };

        match status {
            Ok(s) if s.success() => index.sync_cyberstrike_pack(&target_dir, None),
            Ok(s) => Err(BrainError::Validation(format!(
                "git import exited with status {s} for '{git_url}'"
            ))),
            Err(err) => Err(BrainError::Validation(format!(
                "failed to invoke git for '{git_url}': {err}"
            ))),
        }
    }
}

/// Creates a directory symlink (or NTFS Junction / recursive copy fallback on Windows).
pub fn link_or_copy_dir(src: &Path, dst: &Path, prefer_symlink: bool) -> BrainResult<()> {
    if !src.exists() {
        return Err(BrainError::Validation(format!(
            "source skill directory does not exist: {}",
            src.display()
        )));
    }
    if prefer_symlink {
        #[cfg(unix)]
        {
            if std::os::unix::fs::symlink(src, dst).is_ok() {
                return Ok(());
            }
        }
        #[cfg(windows)]
        {
            if std::os::windows::fs::symlink_dir(src, dst).is_ok() {
                return Ok(());
            }
            // Windows unprivileged fallback: NTFS Directory Junction (`mklink /J`)
            let status = hidden_std_command("cmd")
                .args([
                    "/c",
                    "mklink",
                    "/J",
                    &dst.display().to_string(),
                    &src.display().to_string(),
                ])
                .status();
            if status.is_ok_and(|s| s.success()) {
                return Ok(());
            }
        }
    }
    copy_dir_recursive(src, dst)
}

fn remove_existing_target(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            #[cfg(windows)]
            {
                let _ = fs::remove_dir(path).or_else(|_| fs::remove_file(path));
            }
            #[cfg(unix)]
            {
                let _ = fs::remove_file(path);
            }
        } else if meta.is_dir() {
            let _ = fs::remove_dir_all(path);
        } else {
            let _ = fs::remove_file(path);
        }
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> BrainResult<()> {
    fs::create_dir_all(dst).map_err(|source| BrainError::Io {
        path: dst.to_path_buf(),
        source,
    })?;
    for entry in fs::read_dir(src).map_err(|source| BrainError::Io {
        path: src.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| BrainError::Io {
            path: src.to_path_buf(),
            source,
        })?;
        let p = entry.path();
        let target = dst.join(entry.file_name());
        if p.is_dir() {
            copy_dir_recursive(&p, &target)?;
        } else {
            fs::copy(&p, &target).map_err(|source| BrainError::Io {
                path: target,
                source,
            })?;
        }
    }
    Ok(())
}

/// CyberStrike's 5 security MCP templates decoupled as optional presets (`design_v0_4.md` §6.2).
pub fn cyberstrike_mcp_templates() -> Vec<McpServerConfig> {
    vec![
        McpServerConfig {
            name: "hackbrowser-mcp".to_string(),
            transport: "stdio".to_string(),
            command: Some("npx".to_string()),
            args: vec!["-y".to_string(), "@cyberstrike/hackbrowser-mcp".to_string()],
            url: None,
            offline_safe: false,
            env: BTreeMap::new(),
            headers: BTreeMap::new(),
        },
        McpServerConfig {
            name: "cve-mcp".to_string(),
            transport: "stdio".to_string(),
            command: Some("npx".to_string()),
            args: vec!["-y".to_string(), "@cyberstrike/cve-mcp".to_string()],
            url: None,
            offline_safe: false,
            env: BTreeMap::new(),
            headers: BTreeMap::new(),
        },
        McpServerConfig {
            name: "cve-mcp-badchars".to_string(),
            transport: "stdio".to_string(),
            command: Some("uvx".to_string()),
            args: vec!["--from".to_string(), "git+https://github.com/badchars/cve-mcp".to_string(), "cve-mcp".to_string()],
            url: None,
            offline_safe: false,
            env: BTreeMap::from([
                ("NVD_API_KEY".to_string(), "".to_string()),
                ("GITHUB_TOKEN".to_string(), "".to_string()),
            ]),
            headers: BTreeMap::new(),
        },
        McpServerConfig {
            name: "osint-mcp-server".to_string(),
            transport: "stdio".to_string(),
            command: Some("npx".to_string()),
            args: vec!["-y".to_string(), "@cyberstrike/osint-mcp-server".to_string()],
            url: None,
            offline_safe: false,
            env: BTreeMap::new(),
            headers: BTreeMap::new(),
        },
        McpServerConfig {
            name: "cloud-audit-mcp".to_string(),
            transport: "stdio".to_string(),
            command: Some("npx".to_string()),
            args: vec!["-y".to_string(), "@cyberstrike/cloud-audit-mcp".to_string()],
            url: None,
            offline_safe: false,
            env: BTreeMap::new(),
            headers: BTreeMap::new(),
        },
        McpServerConfig {
            name: "github-security-mcp".to_string(),
            transport: "stdio".to_string(),
            command: Some("npx".to_string()),
            args: vec!["-y".to_string(), "@cyberstrike/github-security-mcp".to_string()],
            url: None,
            offline_safe: false,
            env: BTreeMap::from([("GITHUB_TOKEN".to_string(), "".to_string())]),
            headers: BTreeMap::new(),
        },
    ]
}

/// 4-stage Skill lifecycle matching ClawsGO (`design-v0-6.md` §10.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillLifecycleStage {
    Installed,
    Enabled,
    Mentioned,
    Loaded,
}

/// Parses `@[skill:SLUG|LABEL]` mentions from composer input into `(slug, label)` pairs.
pub fn parse_skill_mentions(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("@[skill:") {
        let after = &rest[start + "@[skill:".len()..];
        let Some(end) = after.find(']') else {
            break;
        };
        let inner = &after[..end];
        let (slug, label) = match inner.split_once('|') {
            Some((s, l)) => (s.trim().to_string(), l.trim().to_string()),
            None => (inner.trim().to_string(), inner.trim().to_string()),
        };
        if !slug.is_empty() && !out.iter().any(|(s, _)| s == &slug) {
            out.push((slug, label));
        }
        rest = &after[end + 1..];
    }
    out
}
