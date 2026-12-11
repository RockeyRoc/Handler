use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use handler_store::GraphStore;
use regex::Regex;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::error::{BrainError, BrainResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryScope {
    Everywhere,
    Project,
    Agent,
}

impl MemoryScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Everywhere => "everywhere",
            Self::Project => "project",
            Self::Agent => "agent",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "everywhere" | "global" => Some(Self::Everywhere),
            "project" => Some(Self::Project),
            "agent" | "private" => Some(Self::Agent),
            _ => None,
        }
    }

    pub fn priority_weight(&self) -> f64 {
        match self {
            Self::Project => 1.3,
            Self::Everywhere => 1.1,
            Self::Agent => 0.9,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    User,
    Feedback,
    Project,
    Reference,
    Finding,
}

impl MemoryKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Feedback => "feedback",
            Self::Project => "project",
            Self::Reference => "reference",
            Self::Finding => "finding",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "user" => Some(Self::User),
            "feedback" => Some(Self::Feedback),
            "project" => Some(Self::Project),
            "reference" => Some(Self::Reference),
            "finding" => Some(Self::Finding),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryVerdict {
    Confirmed,
    Draft,
}

impl MemoryVerdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Confirmed => "Confirmed",
            Self::Draft => "Draft",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "confirmed" => Some(Self::Confirmed),
            "draft" => Some(Self::Draft),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmbeddingConfig {
    pub enabled: bool,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedMemoryWriteRequest {
    pub slug: Option<String>,
    pub scope: MemoryScope,
    pub project_id: Option<String>,
    pub agent_id: Option<String>,
    pub kind: MemoryKind,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub verdict: Option<MemoryVerdict>,
    pub evidence_path: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub human_confirmed: bool,
    /// When true, fail with Error instead of downgrading unconfirmed shared findings to `agent`.
    #[serde(default)]
    pub strict_gate: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedMemoryRecord {
    pub slug: String,
    pub scope: MemoryScope,
    pub project_id: Option<String>,
    pub agent_id: Option<String>,
    pub kind: MemoryKind,
    pub title: String,
    pub file_path: String,
    pub tags: Vec<String>,
    pub verdict: Option<MemoryVerdict>,
    pub evidence_path: Option<String>,
    pub pinned: bool,
    pub strength: f64,
    pub access_count: u64,
    pub updated_at: i64,
    pub last_accessed_at: i64,
    pub links: Vec<String>,
    pub gate_downgraded: bool,
    pub gate_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum MemoryReadStatus {
    Ok {
        record: SharedMemoryRecord,
        body: String,
    },
    Unknown {
        slug: String,
        reason: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedMemorySearchHit {
    pub record: SharedMemoryRecord,
    pub snippet: String,
    pub score: f64,
    pub via_graph_hop: u8,
}

struct DirWriteLock {
    lock_path: PathBuf,
}

impl DirWriteLock {
    fn acquire(dir: &Path) -> BrainResult<Self> {
        fs::create_dir_all(dir)?;
        let lock_path = dir.join(".memory.write.lock");
        for _ in 0..50 {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(mut f) => {
                    let _ = writeln!(f, "{}", Utc::now().to_rfc3339());
                    return Ok(Self { lock_path });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    // Clean stale lock older than 10s
                    if let Ok(meta) = fs::metadata(&lock_path) {
                        if let Ok(mod_t) = meta.modified() {
                            if mod_t.elapsed().is_ok_and(|d| d.as_secs() > 10) {
                                let _ = fs::remove_file(&lock_path);
                                continue;
                            }
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(BrainError::InvalidInput(
            "shared memory write lock timeout".to_string(),
        ))
    }
}

impl Drop for DirWriteLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.lock_path);
    }
}

/// Computes time-decayed strength with exemptions for `pinned` or `Confirmed` findings.
pub fn compute_memory_strength(
    days_since_access: f64,
    access_count: u64,
    pinned: bool,
    is_confirmed_finding: bool,
) -> f64 {
    if pinned || is_confirmed_finding {
        return 1.2 + (access_count as f64 * 0.03).min(0.5);
    }
    let base_weight = 1.0_f64;
    let lambda = 0.05_f64;
    let access_boost = (access_count as f64 * 0.05).min(0.5);
    (base_weight * (-lambda * days_since_access.max(0.0)).exp() + access_boost).max(0.05)
}

/// Extracts `[[slug]]` bidirectional wikilinks from Markdown content.
pub fn extract_wikilinks(body: &str) -> Vec<String> {
    let Ok(re) = Regex::new(r"\[\[([a-zA-Z0-9_\-\u4e00-\u9fff]+)\]\]") else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for cap in re.captures_iter(body) {
        if let Some(m) = cap.get(1) {
            let s = m.as_str().trim().to_string();
            if !s.is_empty() && seen.insert(s.clone()) {
                out.push(s);
            }
        }
    }
    out
}

/// Magpie + A-MEM Multi-Agent Shared Memory Engine.
pub struct SharedMemoryEngine {
    memory_root: PathBuf,
    db_path: PathBuf,
    write_mu: Mutex<()>,
}

impl SharedMemoryEngine {
    pub fn open(memory_root: PathBuf, db_path: PathBuf) -> BrainResult<Self> {
        fs::create_dir_all(&memory_root)?;
        fs::create_dir_all(memory_root.join("everywhere"))?;
        fs::create_dir_all(memory_root.join("projects"))?;
        fs::create_dir_all(memory_root.join("agents"))?;
        let _ = GraphStore::open(&db_path)?;
        Ok(Self {
            memory_root,
            db_path,
            write_mu: Mutex::new(()),
        })
    }

    pub fn memory_root(&self) -> &Path {
        &self.memory_root
    }

    fn open_store(&self) -> BrainResult<GraphStore> {
        Ok(GraphStore::open(&self.db_path)?)
    }

    pub fn embedding_config_path(&self) -> PathBuf {
        self.memory_root.join("embedding_config.json")
    }

    pub fn load_embedding_config(&self) -> EmbeddingConfig {
        fs::read_to_string(self.embedding_config_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_embedding_config(&self, cfg: &EmbeddingConfig) -> BrainResult<()> {
        fs::create_dir_all(&self.memory_root)?;
        atomic_write(
            &self.embedding_config_path(),
            &serde_json::to_string_pretty(cfg)?,
        )?;
        Ok(())
    }

    /// Writes an atomic Markdown memory note with anti-hallucination gate, file lock, and journal.
    pub fn write(&self, req: SharedMemoryWriteRequest) -> BrainResult<SharedMemoryRecord> {
        let title = req.title.trim();
        if title.is_empty() {
            return Err(BrainError::InvalidInput("memory title cannot be empty".to_string()));
        }
        let mut effective_scope = req.scope;
        let mut gate_downgraded = false;
        let mut gate_note: Option<String> = None;

        // Anti-hallucination write gate (`design-v0-6.md` §7.1):
        // Findings targeting shared `project`/`everywhere` MUST be Confirmed with non-empty evidence_path or human_confirmed.
        if req.kind == MemoryKind::Finding && req.scope != MemoryScope::Agent {
            let has_evidence = req
                .evidence_path
                .as_deref()
                .is_some_and(|p| !p.trim().is_empty());
            let confirmed_ok = req.verdict == Some(MemoryVerdict::Confirmed) && has_evidence;
            if !confirmed_ok && !req.human_confirmed {
                if req.strict_gate {
                    return Err(BrainError::InvalidInput(
                        "anti-hallucination gate: unconfirmed finding cannot be written to shared project/everywhere memory without Confirmed verdict + evidence_path or human confirmation"
                            .to_string(),
                    ));
                }
                effective_scope = MemoryScope::Agent;
                gate_downgraded = true;
                gate_note = Some(
                    "未验证发现已由防幻觉门禁自动降级写入 agent 私有层（需 Confirmed + 非空 evidence_path 或人工确认方可进入共享层）"
                        .to_string(),
                );
            }
        }

        let slug = req
            .slug
            .as_deref()
            .map(slugify_slug)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| slugify_slug(title));

        let scope_dir = match effective_scope {
            MemoryScope::Everywhere => self.memory_root.join("everywhere"),
            MemoryScope::Project => self.memory_root.join("projects").join(
                req.project_id
                    .as_deref()
                    .map(slugify_slug)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "default".to_string()),
            ),
            MemoryScope::Agent => self.memory_root.join("agents").join(
                req.agent_id
                    .as_deref()
                    .map(slugify_slug)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "default".to_string()),
            ),
        };

        let _mu = self.write_mu.lock().unwrap_or_else(|e| e.into_inner());
        let _flock = DirWriteLock::acquire(&self.memory_root)?;
        fs::create_dir_all(&scope_dir)?;
        let file_path = scope_dir.join(format!("{slug}.md"));

        let now = Utc::now().timestamp();
        let links = extract_wikilinks(&req.body);
        let md = render_memory_markdown(
            &slug,
            effective_scope,
            req.project_id.as_deref(),
            req.agent_id.as_deref(),
            req.kind,
            title,
            &req.tags,
            req.verdict,
            req.evidence_path.as_deref(),
            req.pinned,
            now,
            &req.body,
        );
        atomic_write(&file_path, &md)?;
        append_journal(
            &self.memory_root,
            serde_json::json!({
                "ts": now,
                "op": "write",
                "slug": slug,
                "scope": effective_scope.as_str(),
                "kind": req.kind.as_str(),
                "gate_downgraded": gate_downgraded,
            }),
        );

        let is_confirmed_finding =
            req.kind == MemoryKind::Finding && req.verdict == Some(MemoryVerdict::Confirmed);
        let strength = compute_memory_strength(0.0, 1, req.pinned, is_confirmed_finding);
        let tags_json = serde_json::to_string(&req.tags)?;
        let tags_space = req.tags.join(" ");
        let file_str = file_path.to_string_lossy().to_string();

        let store = self.open_store()?;
        let conn = store.conn();
        conn.execute(
            "INSERT INTO shared_memories
             (slug, scope, project_id, agent_id, kind, title, file_path, tags_json, verdict, evidence_path, pinned, strength, access_count, updated_at, last_accessed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 1, ?13, ?13)
             ON CONFLICT(slug) DO UPDATE SET
                scope = excluded.scope,
                project_id = excluded.project_id,
                agent_id = excluded.agent_id,
                kind = excluded.kind,
                title = excluded.title,
                file_path = excluded.file_path,
                tags_json = excluded.tags_json,
                verdict = excluded.verdict,
                evidence_path = excluded.evidence_path,
                pinned = excluded.pinned,
                strength = excluded.strength,
                updated_at = excluded.updated_at",
            params![
                slug,
                effective_scope.as_str(),
                req.project_id,
                req.agent_id,
                req.kind.as_str(),
                title,
                file_str,
                tags_json,
                req.verdict.map(|v| v.as_str()),
                req.evidence_path,
                if req.pinned { 1i64 } else { 0i64 },
                strength,
                now,
            ],
        )?;
        let _ = conn.execute("DELETE FROM shared_memories_fts WHERE slug = ?1", params![slug]);
        conn.execute(
            "INSERT INTO shared_memories_fts (slug, title, tags, body) VALUES (?1, ?2, ?3, ?4)",
            params![slug, title, tags_space, req.body],
        )?;

        // Update bidirectional [[slug]] links
        let _ = conn.execute(
            "DELETE FROM shared_memory_links WHERE from_slug = ?1",
            params![slug],
        );
        for target in &links {
            if target != &slug {
                let _ = conn.execute(
                    "INSERT OR IGNORE INTO shared_memory_links (from_slug, to_slug) VALUES (?1, ?2)",
                    params![slug, target],
                );
            }
        }

        Ok(SharedMemoryRecord {
            slug,
            scope: effective_scope,
            project_id: req.project_id,
            agent_id: req.agent_id,
            kind: req.kind,
            title: title.to_string(),
            file_path: file_str,
            tags: req.tags,
            verdict: req.verdict,
            evidence_path: req.evidence_path,
            pinned: req.pinned,
            strength,
            access_count: 1,
            updated_at: now,
            last_accessed_at: now,
            links,
            gate_downgraded,
            gate_note,
        })
    }

    /// Reads a memory note by slug; corrupted/unreadable files return `Unknown` rather than empty text.
    pub fn read(&self, slug: &str) -> BrainResult<MemoryReadStatus> {
        let store = self.open_store()?;
        let conn = store.conn();
        let rec_opt = conn
            .query_row(
                "SELECT slug, scope, project_id, agent_id, kind, title, file_path, tags_json, verdict, evidence_path, pinned, strength, access_count, updated_at, last_accessed_at
                 FROM shared_memories WHERE slug = ?1",
                params![slug],
                row_to_record,
            )
            .optional()?;

        let Some(mut rec) = rec_opt else {
            return Ok(MemoryReadStatus::Unknown {
                slug: slug.to_string(),
                reason: "memory slug not found".to_string(),
            });
        };

        let path = PathBuf::from(&rec.file_path);
        let raw = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) => {
                return Ok(MemoryReadStatus::Unknown {
                    slug: slug.to_string(),
                    reason: format!("corrupted or unreadable memory file: {err}"),
                });
            }
        };
        if !raw.trim_start().starts_with("---") {
            return Ok(MemoryReadStatus::Unknown {
                slug: slug.to_string(),
                reason: "corrupted frontmatter: missing YAML header".to_string(),
            });
        }
        let body = strip_frontmatter(&raw).to_string();
        rec.links = self.get_bidirectional_links(slug)?;

        // Update access telemetry & strength
        let now = Utc::now().timestamp();
        let new_count = rec.access_count + 1;
        let is_confirmed_finding =
            rec.kind == MemoryKind::Finding && rec.verdict == Some(MemoryVerdict::Confirmed);
        let new_strength = compute_memory_strength(0.0, new_count, rec.pinned, is_confirmed_finding);
        let _ = conn.execute(
            "UPDATE shared_memories SET access_count = ?1, last_accessed_at = ?2, strength = ?3 WHERE slug = ?4",
            params![new_count as i64, now, new_strength, slug],
        );
        rec.access_count = new_count;
        rec.last_accessed_at = now;
        rec.strength = new_strength;

        Ok(MemoryReadStatus::Ok { record: rec, body })
    }

    pub fn link(&self, from_slug: &str, to_slug: &str) -> BrainResult<Vec<String>> {
        if from_slug.trim().is_empty() || to_slug.trim().is_empty() || from_slug == to_slug {
            return Err(BrainError::InvalidInput("invalid memory link slugs".to_string()));
        }
        let store = self.open_store()?;
        let conn = store.conn();
        conn.execute(
            "INSERT OR IGNORE INTO shared_memory_links (from_slug, to_slug) VALUES (?1, ?2)",
            params![from_slug.trim(), to_slug.trim()],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO shared_memory_links (from_slug, to_slug) VALUES (?1, ?2)",
            params![to_slug.trim(), from_slug.trim()],
        )?;
        append_journal(
            &self.memory_root,
            serde_json::json!({
                "ts": Utc::now().timestamp(),
                "op": "link",
                "from": from_slug.trim(),
                "to": to_slug.trim(),
            }),
        );
        self.get_bidirectional_links(from_slug.trim())
    }

    pub fn get_bidirectional_links(&self, slug: &str) -> BrainResult<Vec<String>> {
        let store = self.open_store()?;
        let conn = store.conn();
        let mut stmt = conn.prepare(
            "SELECT to_slug FROM shared_memory_links WHERE from_slug = ?1
             UNION
             SELECT from_slug FROM shared_memory_links WHERE to_slug = ?1",
        )?;
        let rows = stmt.query_map(params![slug], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows.flatten() {
            out.push(r);
        }
        out.sort();
        Ok(out)
    }

    pub fn delete(&self, slug: &str) -> BrainResult<bool> {
        let _mu = self.write_mu.lock().unwrap_or_else(|e| e.into_inner());
        let _flock = DirWriteLock::acquire(&self.memory_root)?;
        let store = self.open_store()?;
        let conn = store.conn();
        let file_path: Option<String> = conn
            .query_row(
                "SELECT file_path FROM shared_memories WHERE slug = ?1",
                params![slug],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(fp) = file_path {
            let p = PathBuf::from(&fp);
            if p.is_file() {
                let _ = fs::remove_file(&p);
            }
        }
        let _ = conn.execute("DELETE FROM shared_memories_fts WHERE slug = ?1", params![slug]);
        let _ = conn.execute(
            "DELETE FROM shared_memory_links WHERE from_slug = ?1 OR to_slug = ?1",
            params![slug],
        );
        let _ = conn.execute(
            "DELETE FROM shared_memory_embeddings WHERE slug = ?1",
            params![slug],
        );
        let changed = conn.execute("DELETE FROM shared_memories WHERE slug = ?1", params![slug])?;
        append_journal(
            &self.memory_root,
            serde_json::json!({ "ts": Utc::now().timestamp(), "op": "delete", "slug": slug }),
        );
        Ok(changed > 0)
    }

    pub fn list_recent(
        &self,
        scope: Option<MemoryScope>,
        project_id: Option<&str>,
        limit: usize,
    ) -> BrainResult<Vec<SharedMemoryRecord>> {
        let store = self.open_store()?;
        let conn = store.conn();
        let mut stmt = conn.prepare(
            "SELECT slug, scope, project_id, agent_id, kind, title, file_path, tags_json, verdict, evidence_path, pinned, strength, access_count, updated_at, last_accessed_at
             FROM shared_memories
             ORDER BY updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![(limit.max(1).min(200) * 3) as i64], row_to_record)?;
        let mut out = Vec::new();
        for mut rec in rows.flatten() {
            if let Some(sc) = scope {
                if rec.scope != sc {
                    continue;
                }
            }
            if let Some(pid) = project_id.filter(|s| !s.trim().is_empty()) {
                if rec.scope == MemoryScope::Project && rec.project_id.as_deref() != Some(pid) {
                    continue;
                }
            }
            rec.links = self.get_bidirectional_links(&rec.slug).unwrap_or_default();
            out.push(rec);
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }

    /// Stores a dense embedding vector for optional RRF hybrid retrieval.
    pub fn store_embedding(&self, slug: &str, model: &str, vector: &[f32]) -> BrainResult<()> {
        let store = self.open_store()?;
        let conn = store.conn();
        let mut blob = Vec::with_capacity(vector.len() * 4);
        for v in vector {
            blob.extend_from_slice(&v.to_le_bytes());
        }
        conn.execute(
            "INSERT INTO shared_memory_embeddings (slug, model, dim, vector, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(slug) DO UPDATE SET
                model = excluded.model,
                dim = excluded.dim,
                vector = excluded.vector,
                updated_at = excluded.updated_at",
            params![slug, model, vector.len() as i64, blob, Utc::now().timestamp()],
        )?;
        Ok(())
    }

    pub async fn maybe_compute_and_store_embedding(
        &self,
        slug: &str,
        text: &str,
    ) -> BrainResult<bool> {
        let cfg = self.load_embedding_config();
        if !cfg.enabled || cfg.base_url.trim().is_empty() || cfg.model.trim().is_empty() {
            return Ok(false);
        }
        let vec = fetch_openai_embedding(&cfg, text).await?;
        self.store_embedding(slug, &cfg.model, &vec)?;
        Ok(true)
    }

    /// Hybrid retrieval: FTS5 BM25 + CJK fallback + optional Embedding RRF + 1–2 hop `[[slug]]` graph spreading.
    pub fn search_with_optional_vector(
        &self,
        query: &str,
        query_vector: Option<&[f32]>,
        scope: Option<MemoryScope>,
        kind: Option<MemoryKind>,
        project_id: Option<&str>,
        limit: usize,
    ) -> BrainResult<Vec<SharedMemorySearchHit>> {
        let q = query.trim();
        let lim = limit.clamp(1, 50);
        let store = self.open_store()?;
        let conn = store.conn();
        let now = Utc::now().timestamp();

        let mut fts_ranks: HashMap<String, usize> = HashMap::new();
        let fts_q = build_fts_query(q);
        if !fts_q.is_empty() {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT slug FROM shared_memories_fts WHERE shared_memories_fts MATCH ?1 ORDER BY bm25(shared_memories_fts) ASC LIMIT 40",
            ) {
                if let Ok(rows) = stmt.query_map(params![fts_q], |r| r.get::<_, String>(0)) {
                    for (idx, slug) in rows.flatten().enumerate() {
                        fts_ranks.insert(slug, idx + 1);
                    }
                }
            }
        }

        // Substring fallback for CJK phrases
        let mut all_records = HashMap::new();
        let mut stmt = conn.prepare(
            "SELECT slug, scope, project_id, agent_id, kind, title, file_path, tags_json, verdict, evidence_path, pinned, strength, access_count, updated_at, last_accessed_at
             FROM shared_memories",
        )?;
        let rows = stmt.query_map([], row_to_record)?;
        let q_low = q.to_ascii_lowercase();
        let q_words: Vec<&str> = q_low.split_whitespace().collect();
        let mut fallback_rank = fts_ranks.len() + 1;
        for rec in rows.flatten() {
            if let Some(sc) = scope {
                if rec.scope != sc {
                    continue;
                }
            }
            if let Some(kd) = kind {
                if rec.kind != kd {
                    continue;
                }
            }
            if let Some(pid) = project_id.filter(|s| !s.trim().is_empty()) {
                if rec.scope == MemoryScope::Project && rec.project_id.as_deref() != Some(pid) {
                    continue;
                }
            }
            if !fts_ranks.contains_key(&rec.slug) && !q_words.is_empty() {
                let body = fs::read_to_string(&rec.file_path).unwrap_or_default();
                let hay = format!(
                    "{}\n{}\n{}\n{}",
                    rec.slug.to_ascii_lowercase(),
                    rec.title.to_ascii_lowercase(),
                    rec.tags.join(" ").to_ascii_lowercase(),
                    body.to_ascii_lowercase()
                );
                if q_words.iter().all(|w| hay.contains(w)) {
                    fts_ranks.insert(rec.slug.clone(), fallback_rank);
                    fallback_rank += 1;
                }
            }
            all_records.insert(rec.slug.clone(), rec);
        }

        // Optional vector similarity ranking for RRF
        let mut vec_ranks: HashMap<String, usize> = HashMap::new();
        if let Some(qvec) = query_vector {
            let mut sims: Vec<(String, f64)> = Vec::new();
            if let Ok(mut estmt) = conn.prepare("SELECT slug, vector FROM shared_memory_embeddings") {
                if let Ok(erows) = estmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))) {
                    for (slug, blob) in erows.flatten() {
                        if all_records.contains_key(&slug) {
                            let v = decode_f32_blob(&blob);
                            let cos = cosine_similarity(qvec, &v);
                            if cos > 0.1 {
                                sims.push((slug, cos));
                            }
                        }
                    }
                }
            }
            sims.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            for (idx, (slug, _)) in sims.into_iter().enumerate() {
                vec_ranks.insert(slug, idx + 1);
            }
        }

        // Combine FTS5 + vector RRF scores
        let mut candidate_scores: HashMap<String, (f64, u8)> = HashMap::new();
        let all_matched: HashSet<String> = fts_ranks
            .keys()
            .chain(vec_ranks.keys())
            .cloned()
            .collect();
        for slug in all_matched {
            let mut rrf = 0.0_f64;
            if let Some(r) = fts_ranks.get(&slug) {
                rrf += 1.0 / (60.0 + *r as f64);
            }
            if let Some(r) = vec_ranks.get(&slug) {
                rrf += 1.0 / (60.0 + *r as f64);
            }
            candidate_scores.insert(slug, (rrf, 0));
        }

        // 1-2 hop A-MEM [[slug]] graph spreading activation
        let seeds: Vec<(String, f64)> = candidate_scores
            .iter()
            .map(|(k, (s, _))| (k.clone(), *s))
            .collect();
        for (seed_slug, seed_score) in seeds {
            if let Ok(hop1) = self.get_bidirectional_links(&seed_slug) {
                for n1 in hop1 {
                    if all_records.contains_key(&n1) && !candidate_scores.contains_key(&n1) {
                        candidate_scores.insert(n1.clone(), (seed_score * 0.55, 1));
                        if let Ok(hop2) = self.get_bidirectional_links(&n1) {
                            for n2 in hop2 {
                                if all_records.contains_key(&n2)
                                    && !candidate_scores.contains_key(&n2)
                                {
                                    candidate_scores.insert(n2, (seed_score * 0.30, 2));
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut hits = Vec::new();
        for (slug, (rel, hop)) in candidate_scores {
            let Some(mut rec) = all_records.remove(&slug) else {
                continue;
            };
            let days = ((now - rec.last_accessed_at).max(0) as f64) / 86400.0;
            let is_confirmed_finding =
                rec.kind == MemoryKind::Finding && rec.verdict == Some(MemoryVerdict::Confirmed);
            let live_strength = compute_memory_strength(days, rec.access_count, rec.pinned, is_confirmed_finding);
            rec.strength = live_strength;
            rec.links = self.get_bidirectional_links(&rec.slug).unwrap_or_default();
            let final_score = rel * live_strength * rec.scope.priority_weight();
            let raw_body = fs::read_to_string(&rec.file_path).unwrap_or_default();
            let body_clean = strip_frontmatter(&raw_body);
            let snippet: String = body_clean.chars().take(240).collect();

            hits.push(SharedMemorySearchHit {
                record: rec,
                snippet,
                score: final_score,
                via_graph_hop: hop,
            });
        }

        hits.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        hits.truncate(lim);
        Ok(hits)
    }

    pub async fn search_hybrid(
        &self,
        query: &str,
        scope: Option<MemoryScope>,
        kind: Option<MemoryKind>,
        project_id: Option<&str>,
        limit: usize,
    ) -> BrainResult<Vec<SharedMemorySearchHit>> {
        let cfg = self.load_embedding_config();
        let qvec = if cfg.enabled && !cfg.base_url.trim().is_empty() && !cfg.model.trim().is_empty() {
            fetch_openai_embedding(&cfg, query).await.ok()
        } else {
            None
        };
        self.search_with_optional_vector(
            query,
            qvec.as_deref(),
            scope,
            kind,
            project_id,
            limit,
        )
    }

    /// Generates a concise `Digest(agent)` capped strictly at `<= max_tokens` (default 1500 tokens).
    pub fn build_agent_digest(
        &self,
        project_id: Option<&str>,
        agent_id: Option<&str>,
        max_tokens: usize,
    ) -> BrainResult<String> {
        let cap_tokens = if max_tokens == 0 { 1500 } else { max_tokens };
        let cap_chars = cap_tokens * 3;
        let header = format!("### Shared Memory Digest (<= {cap_tokens} tokens)\n");
        let records = self.list_recent(None, project_id, 60)?;

        let mut lines = Vec::new();
        let mut used_chars = header.chars().count();
        for rec in records {
            let visible = match rec.scope {
                MemoryScope::Everywhere => true,
                MemoryScope::Project => {
                    project_id.is_none() || rec.project_id.as_deref() == project_id
                }
                MemoryScope::Agent => {
                    agent_id.is_some() && rec.agent_id.as_deref() == agent_id
                }
            };
            if !visible {
                continue;
            }
            let raw = fs::read_to_string(&rec.file_path).unwrap_or_default();
            let first_line = strip_frontmatter(&raw)
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim()
                .chars()
                .take(120)
                .collect::<String>();
            let line = format!(
                "- [{}|{}] **{}** (`{}`): {}",
                rec.scope.as_str(),
                rec.kind.as_str(),
                rec.title,
                rec.slug,
                first_line
            );
            let line_len = line.chars().count() + 1;
            if used_chars + line_len > cap_chars {
                break;
            }
            used_chars += line_len;
            lines.push(line);
        }

        if lines.is_empty() {
            return Ok(String::new());
        }
        Ok(format!("{}{}", header, lines.join("\n")))
    }
}

async fn fetch_openai_embedding(cfg: &EmbeddingConfig, input: &str) -> BrainResult<Vec<f32>> {
    let url = format!("{}/embeddings", cfg.base_url.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| BrainError::InvalidInput(e.to_string()))?;
    let mut req = client.post(url).json(&serde_json::json!({
        "model": cfg.model,
        "input": input,
    }));
    if !cfg.api_key.trim().is_empty() {
        req = req.bearer_auth(cfg.api_key.trim());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| BrainError::InvalidInput(e.to_string()))?;
    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| BrainError::InvalidInput(e.to_string()))?;
    let arr = val["data"][0]["embedding"]
        .as_array()
        .ok_or_else(|| BrainError::InvalidInput("invalid /v1/embeddings response".to_string()))?;
    Ok(arr
        .iter()
        .filter_map(|v| v.as_f64().map(|x| x as f32))
        .collect())
}

fn decode_f32_blob(blob: &[u8]) -> Vec<f32> {
    blob.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (x, y) in a.iter().zip(b.iter()) {
        let xf = *x as f64;
        let yf = *y as f64;
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

fn build_fts_query(raw: &str) -> String {
    raw.split_whitespace()
        .filter_map(|t| {
            let cleaned: String = t
                .chars()
                .filter(|c| c.is_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(c) || *c == '_' || *c == '-')
                .collect();
            if cleaned.is_empty() {
                None
            } else {
                Some(format!("\"{cleaned}\""))
            }
        })
        .collect::<Vec<_>>()
        .join(" OR ")
}

fn slugify_slug(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(&ch) {
            out.push(ch.to_ascii_lowercase());
        } else if ch == '-' || ch == '_' || ch == ' ' {
            if !out.ends_with('-') {
                out.push('-');
            }
        }
    }
    out.trim_matches('-').to_string()
}

#[allow(clippy::too_many_arguments)]
fn render_memory_markdown(
    slug: &str,
    scope: MemoryScope,
    project_id: Option<&str>,
    agent_id: Option<&str>,
    kind: MemoryKind,
    title: &str,
    tags: &[String],
    verdict: Option<MemoryVerdict>,
    evidence_path: Option<&str>,
    pinned: bool,
    updated_at: i64,
    body: &str,
) -> String {
    let mut fm = format!(
        "---\nslug: {slug}\nscope: {}\nkind: {}\ntitle: \"{}\"\n",
        scope.as_str(),
        kind.as_str(),
        title.replace('"', "\\\"")
    );
    if let Some(pid) = project_id.filter(|s| !s.trim().is_empty()) {
        fm.push_str(&format!("project_id: {pid}\n"));
    }
    if let Some(aid) = agent_id.filter(|s| !s.trim().is_empty()) {
        fm.push_str(&format!("agent_id: {aid}\n"));
    }
    fm.push_str(&format!("tags: [{}]\n", tags.join(", ")));
    if let Some(v) = verdict {
        fm.push_str(&format!("verdict: {}\n", v.as_str()));
    }
    if let Some(ev) = evidence_path.filter(|s| !s.trim().is_empty()) {
        fm.push_str(&format!("evidence_path: \"{}\"\n", ev.replace('"', "\\\"")));
    }
    fm.push_str(&format!("pinned: {pinned}\nupdated_at: {updated_at}\n---\n\n"));
    fm.push_str(body.trim_start_matches('\n'));
    if !fm.ends_with('\n') {
        fm.push('\n');
    }
    fm
}

fn strip_frontmatter(raw: &str) -> &str {
    let norm = raw.trim_start_matches('\u{feff}');
    if let Some(after) = norm.strip_prefix("---\n").or_else(|| norm.strip_prefix("---\r\n")) {
        if let Some(idx) = after.find("\n---\n") {
            return after[idx + 5..].trim_start_matches('\n');
        }
        if let Some(idx) = after.find("\r\n---\r\n") {
            return after[idx + 7..].trim_start_matches(['\r', '\n']);
        }
    }
    norm
}

fn atomic_write(path: &Path, content: &str) -> BrainResult<()> {
    let tmp = path.with_extension(format!("tmp.{}", uuid::Uuid::new_v4().simple()));
    fs::write(&tmp, content.as_bytes())?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn append_journal(root: &Path, entry: serde_json::Value) {
    let jp = root.join("journal.jsonl");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(jp) {
        let _ = writeln!(f, "{}", entry);
    }
}

fn row_to_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<SharedMemoryRecord> {
    let scope_raw: String = row.get(1)?;
    let kind_raw: String = row.get(4)?;
    let tags_json: String = row.get(7)?;
    let verdict_raw: Option<String> = row.get(8)?;
    Ok(SharedMemoryRecord {
        slug: row.get(0)?,
        scope: MemoryScope::parse(&scope_raw).unwrap_or(MemoryScope::Agent),
        project_id: row.get(2)?,
        agent_id: row.get(3)?,
        kind: MemoryKind::parse(&kind_raw).unwrap_or(MemoryKind::Project),
        title: row.get(5)?,
        file_path: row.get(6)?,
        tags: serde_json::from_str(&tags_json).unwrap_or_default(),
        verdict: verdict_raw.as_deref().and_then(MemoryVerdict::parse),
        evidence_path: row.get(9)?,
        pinned: row.get::<_, i64>(10)? != 0,
        strength: row.get(11)?,
        access_count: row.get::<_, i64>(12)?.max(0) as u64,
        updated_at: row.get(13)?,
        last_accessed_at: row.get(14)?,
        links: Vec::new(),
        gate_downgraded: false,
        gate_note: None,
    })
}
