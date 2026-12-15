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
    /// v0.6.7: Per-conversation battle report mirrored to `memory/sessions/<run_id>.md`.
    SessionReport,
    /// v0.6.7: Unique project-level global asset summary mirrored to `memory/global_assets.md`.
    GlobalAsset,
    /// v0.6.7: Distilled positive exploitation chain or negative WAF/anti-pattern lesson.
    LessonLearned,
}

impl MemoryKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Feedback => "feedback",
            Self::Project => "project",
            Self::Reference => "reference",
            Self::Finding => "finding",
            Self::SessionReport => "session_report",
            Self::GlobalAsset => "global_asset",
            Self::LessonLearned => "lesson_learned",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "user" => Some(Self::User),
            "feedback" => Some(Self::Feedback),
            "project" => Some(Self::Project),
            "reference" => Some(Self::Reference),
            "finding" => Some(Self::Finding),
            "session_report" | "session" | "report" => Some(Self::SessionReport),
            "global_asset" | "global_assets" | "asset" => Some(Self::GlobalAsset),
            "lesson_learned" | "lesson" | "lessons" => Some(Self::LessonLearned),
            _ => None,
        }
    }

    /// Type-specific exponential decay lambda (half-life governance from v0.6.7 MIRAS design).
    pub fn decay_lambda(&self) -> f64 {
        let ln2 = std::f64::consts::LN_2;
        match self {
            Self::GlobalAsset => 0.0,            // never decays
            Self::LessonLearned => ln2 / 180.0,  // 180-day half-life
            Self::SessionReport | Self::Project | Self::Reference | Self::User | Self::Feedback => {
                ln2 / 60.0
            }
            Self::Finding => ln2 / 30.0, // unconfirmed temporary leads: 30-day half-life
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

/// v0.6.7 MIRAS decay weight formula:
/// `W(t) = min(1.0, W_0 * exp(-lambda * delta_t_days) + alpha * ln(1 + hit_count))`.
/// `GlobalAsset` and `pinned` memories are exempt from decay (`1.0`).
pub fn compute_decay_weight(
    kind: MemoryKind,
    days_since_access: f64,
    hit_count: u64,
    pinned: bool,
) -> f64 {
    if pinned || kind == MemoryKind::GlobalAsset {
        return 1.0;
    }
    let lambda = kind.decay_lambda();
    let alpha = 0.08_f64;
    let decayed = (-lambda * days_since_access.max(0.0)).exp();
    let reinforcement = alpha * (1.0 + hit_count as f64).ln();
    (decayed + reinforcement).clamp(0.05, 1.0)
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

    /// Returns total number of stored memory records (used to detect cold-start empty state).
    pub fn total_records(&self) -> usize {
        self.open_store()
            .ok()
            .and_then(|s| {
                s.conn()
                    .query_row("SELECT COUNT(*) FROM shared_memories", [], |r| {
                        r.get::<_, i64>(0)
                    })
                    .ok()
            })
            .unwrap_or(0)
            .max(0) as usize
    }

    /// Reads the current memory knowledge graph (nodes + bidirectional `[[slug]]` relations).
    pub fn read_graph(
        &self,
        project_id: Option<&str>,
        limit: usize,
    ) -> BrainResult<(Vec<SharedMemoryRecord>, Vec<(String, String)>)> {
        let nodes = self.list_recent(None, project_id, limit.clamp(1, 200))?;
        let allowed: HashSet<String> = nodes.iter().map(|n| n.slug.clone()).collect();
        let mut edges_seen: HashSet<(String, String)> = HashSet::new();
        let mut edges = Vec::new();
        for node in &nodes {
            for target in &node.links {
                if allowed.contains(target) && target != &node.slug {
                    let pair = if node.slug < *target {
                        (node.slug.clone(), target.clone())
                    } else {
                        (target.clone(), node.slug.clone())
                    };
                    if edges_seen.insert(pair.clone()) {
                        edges.push(pair);
                    }
                }
            }
        }
        Ok((nodes, edges))
    }

    /// A-MEM automatic post-JEV write-back loop (`design-v0-6-6.md` §2.3):
    /// Distills a JEV-confirmed finding (tech stack + attack path + payload summary + lessons)
    /// into structured Shared Memory with `[[slug]]` links. Strictly refuses unverified inputs.
    #[allow(clippy::too_many_arguments)]
    pub fn record_verified_finding(
        &self,
        project_id: Option<&str>,
        title: &str,
        tech_stack: &[String],
        attack_path: &str,
        payload_summary: &str,
        lessons: &str,
        evidence_path: &str,
        related_slugs: &[String],
    ) -> BrainResult<SharedMemoryRecord> {
        if evidence_path.trim().is_empty() {
            return Err(BrainError::InvalidInput(
                "record_verified_finding requires a non-empty evidence_path (anti-poisoning gate)"
                    .to_string(),
            ));
        }
        let mut tags: Vec<String> = tech_stack
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if !tags.iter().any(|t| t.eq_ignore_ascii_case("jev_verified")) {
            tags.push("jev_verified".to_string());
        }
        let mut link_tokens: Vec<String> = related_slugs
            .iter()
            .map(|s| slugify_slug(s))
            .filter(|s| !s.is_empty())
            .map(|s| format!("[[{s}]]"))
            .collect();
        for tech in tech_stack.iter().take(4) {
            let s = slugify_slug(tech);
            if !s.is_empty() {
                let tok = format!("[[{s}]]");
                if !link_tokens.contains(&tok) {
                    link_tokens.push(tok);
                }
            }
        }
        let body = format!(
            "## 技术栈\n{}\n\n## 攻击路径\n{}\n\n## 有效载荷摘要\n{}\n\n## 避坑教训\n{}\n\n## 关联节点\n{}\n",
            if tech_stack.is_empty() {
                "未知".to_string()
            } else {
                tech_stack.join(", ")
            },
            attack_path.trim(),
            payload_summary.trim(),
            lessons.trim(),
            link_tokens.join(" "),
        );
        self.write(SharedMemoryWriteRequest {
            slug: None,
            scope: if project_id.is_some_and(|p| !p.trim().is_empty()) {
                MemoryScope::Project
            } else {
                MemoryScope::Everywhere
            },
            project_id: project_id.map(ToString::to_string),
            agent_id: Some("jev-auto-writeback".to_string()),
            kind: MemoryKind::Finding,
            title: title.trim().to_string(),
            body,
            tags,
            verdict: Some(MemoryVerdict::Confirmed),
            evidence_path: Some(evidence_path.trim().to_string()),
            pinned: false,
            human_confirmed: false,
            strict_gate: true,
        })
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

    /// Three-stage relaxed hybrid retrieval (`design-v0-6-6.md` §2.2):
    /// - Stage 1: Mixed CN/EN entity + technical identifier + CJK 2-gram extraction with stopword filtering.
    /// - Stage 2: High-weight exact/AND FTS5 -> relaxed OR + BM25 Top-K fallback (<3 hits) + lexical term-overlap scoring -> optional `/v1/embeddings` RRF (`k=60`).
    /// - Stage 3: 1–2 hop `[[slug]]` bidirectional graph spreading activation.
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

        // Stage 1: Extract high-signal technical entities, camelCase/hyphenated identifiers & CJK 2-grams.
        let extracted_terms = extract_query_terms(q);

        // Stage 2a: Exact / strict AND FTS5 match first (highest precision).
        let mut fts_ranks: HashMap<String, usize> = HashMap::new();
        let mut exact_boost: HashSet<String> = HashSet::new();
        let fts_and = build_fts_query_from_terms(&extracted_terms, true);
        if !fts_and.is_empty() {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT slug FROM shared_memories_fts WHERE shared_memories_fts MATCH ?1 ORDER BY bm25(shared_memories_fts) ASC LIMIT 40",
            ) {
                if let Ok(rows) = stmt.query_map(params![fts_and], |r| r.get::<_, String>(0)) {
                    for (idx, slug) in rows.flatten().enumerate() {
                        exact_boost.insert(slug.clone());
                        fts_ranks.insert(slug, idx + 1);
                    }
                }
            }
        }

        // Stage 2b: Automatic relaxed OR + BM25 downgrade whenever strict match yields < 3 hits.
        if fts_ranks.len() < 3 {
            let fts_or = build_fts_query_from_terms(&extracted_terms, false);
            if !fts_or.is_empty() {
                let mut next_rank = fts_ranks.len() + 1;
                if let Ok(mut stmt) = conn.prepare(
                    "SELECT slug FROM shared_memories_fts WHERE shared_memories_fts MATCH ?1 ORDER BY bm25(shared_memories_fts) ASC LIMIT 40",
                ) {
                    if let Ok(rows) = stmt.query_map(params![fts_or], |r| r.get::<_, String>(0)) {
                        for slug in rows.flatten() {
                            if !fts_ranks.contains_key(&slug) {
                                fts_ranks.insert(slug, next_rank);
                                next_rank += 1;
                            }
                        }
                    }
                }
            }
        }

        // Load eligible records + relaxed lexical overlap fallback (handles CJK 2-grams, URL paths,
        // hyphenated headers like `Content-Disposition`, and mixed long sentences without failing on `all()`).
        let mut all_records = HashMap::new();
        let mut stmt = conn.prepare(
            "SELECT slug, scope, project_id, agent_id, kind, title, file_path, tags_json, verdict, evidence_path, pinned, strength, access_count, updated_at, last_accessed_at
             FROM shared_memories",
        )?;
        let rows = stmt.query_map([], row_to_record)?;
        let mut overlap_candidates: Vec<(String, f64)> = Vec::new();
        let q_low = q.to_ascii_lowercase();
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
            if !extracted_terms.is_empty() || !q_low.is_empty() {
                let body = fs::read_to_string(&rec.file_path).unwrap_or_default();
                let title_low = rec.title.to_ascii_lowercase();
                let tags_low = rec.tags.join(" ").to_ascii_lowercase();
                let hay = format!(
                    "{}\n{}\n{}\n{}",
                    rec.slug.to_ascii_lowercase(),
                    title_low,
                    tags_low,
                    body.to_ascii_lowercase()
                );
                let mut overlap_score = 0.0_f64;
                if !q_low.is_empty() && hay.contains(&q_low) {
                    overlap_score += 5.0;
                }
                for term in &extracted_terms {
                    if hay.contains(term.as_str()) {
                        // Weight technical/longer identifiers higher than short 2-char tokens.
                        let weight = if term.contains('-')
                            || term.contains('/')
                            || term.starts_with("cve-")
                            || term.chars().count() >= 5
                        {
                            2.2
                        } else {
                            1.0
                        };
                        let title_bonus = if title_low.contains(term.as_str()) || tags_low.contains(term.as_str()) {
                            1.5
                        } else {
                            1.0
                        };
                        overlap_score += weight * title_bonus;
                    }
                }
                if overlap_score > 0.0 && !fts_ranks.contains_key(&rec.slug) {
                    overlap_candidates.push((rec.slug.clone(), overlap_score));
                }
            }
            all_records.insert(rec.slug.clone(), rec);
        }
        overlap_candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let mut fallback_rank = fts_ranks.len() + 1;
        for (slug, _) in overlap_candidates.into_iter().take(40) {
            fts_ranks.entry(slug).or_insert_with(|| {
                let r = fallback_rank;
                fallback_rank += 1;
                r
            });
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

        // Combine FTS5 + vector RRF scores (k = 60), boosting strict exact matches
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
            if exact_boost.contains(&slug) {
                rrf *= 1.35;
            }
            candidate_scores.insert(slug, (rrf, 0));
        }

        // Stage 3: 1-2 hop A-MEM [[slug]] graph spreading activation
        let seeds: Vec<(String, f64)> = candidate_scores
            .iter()
            .map(|(k, (s, _))| (k.clone(), *s))
            .collect();
        for (seed_slug, seed_score) in seeds {
            if let Ok(hop1) = self.get_bidirectional_links(&seed_slug) {
                for n1 in hop1 {
                    if all_records.contains_key(&n1) && !candidate_scores.contains_key(&n1) {
                        candidate_scores.insert(n1.clone(), (seed_score * 0.60, 1));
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

    /// v0.6.7: Writes a `session_report` memory for a completed run and mirrors it to
    /// `<workspace_root>/memory/sessions/<run_id>.md`.
    #[allow(clippy::too_many_arguments)]
    pub fn write_session_report(
        &self,
        project_id: &str,
        workspace_root: &Path,
        run_id: &str,
        title: &str,
        target: &str,
        touched_assets: &[String],
        jev_summary: &str,
        open_leads: &str,
    ) -> BrainResult<(SharedMemoryRecord, PathBuf)> {
        self.write_session_report_scoped(
            MemoryScope::Project,
            project_id,
            workspace_root,
            run_id,
            title,
            target,
            touched_assets,
            jev_summary,
            open_leads,
        )
    }

    /// v0.6.7+: Writes a `session_report` memory with explicit `scope` (`Project` for project
    /// conversations, `Agent` for standalone conversations) and mirrors it to
    /// `<workspace_root>/memory/sessions/<run_id>.md`.
    #[allow(clippy::too_many_arguments)]
    pub fn write_session_report_scoped(
        &self,
        scope: MemoryScope,
        project_id: &str,
        workspace_root: &Path,
        run_id: &str,
        title: &str,
        target: &str,
        touched_assets: &[String],
        jev_summary: &str,
        open_leads: &str,
    ) -> BrainResult<(SharedMemoryRecord, PathBuf)> {
        let safe_run = slugify_simple(run_id);
        let safe_proj = slugify_simple(project_id);
        let slug = format!("session-{safe_proj}-{safe_run}");
        let asset_links = if touched_assets.is_empty() {
            "- 无新增资产记录".to_string()
        } else {
            touched_assets
                .iter()
                .map(|a| format!("- `[[{}]]` ({a})", slugify_simple(a)))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let scope_hint = match scope {
            MemoryScope::Project => format!("项目内跨对话共享（`scope: project`, `project_id: {project_id}`），关联 `[[global-assets-{safe_proj}]]`"),
            MemoryScope::Agent => "独立对话专属（`scope: agent`）".to_string(),
            MemoryScope::Everywhere => "全局共享（`scope: everywhere`）".to_string(),
        };
        let body = format!(
            "**Why:** 对话 `{run_id}` 针对目标 `{target}` 的实战战报与资产触达沉淀（范围：{scope_hint}）。\n\n\
             **How to apply:** 后续同项目对话应先检索本战报与 `[[global-assets-{safe_proj}]]`，避免重复测绘与遗失上下文。\n\n\
             ## 触达资产\n{asset_links}\n\n\
             ## JEV 核验结论\n{}\n\n\
             ## 未尽线索\n{}\n",
            if jev_summary.trim().is_empty() { "本轮无新增 JEV 确认漏洞。" } else { jev_summary.trim() },
            if open_leads.trim().is_empty() { "无" } else { open_leads.trim() },
        );
        let record = self.write(SharedMemoryWriteRequest {
            slug: Some(slug.clone()),
            scope,
            project_id: Some(project_id.to_string()),
            agent_id: Some("main".to_string()),
            kind: MemoryKind::SessionReport,
            title: title.to_string(),
            body: body.clone(),
            tags: vec![
                "session_report".to_string(),
                scope.as_str().to_string(),
                project_id.to_string(),
            ],
            verdict: Some(MemoryVerdict::Confirmed),
            evidence_path: None,
            pinned: false,
            human_confirmed: true,
            strict_gate: false,
        })?;

        let sessions_dir = workspace_root.join("memory").join("sessions");
        let _ = fs::create_dir_all(&sessions_dir);
        let mirror_path = sessions_dir.join(format!("{run_id}.md"));
        let mirror_md = format!(
            "---\nslug: {slug}\nkind: session_report\nscope: {}\nproject_id: {project_id}\nrun_id: {run_id}\ntarget: {target}\nupdated_at: {}\n---\n\n# {title}\n\n{body}",
            scope.as_str(),
            Utc::now().to_rfc3339()
        );
        let _ = fs::write(&mirror_path, mirror_md);
        Ok((record, mirror_path))
    }

    /// v0.6.7: Incrementally syncs the unique project-level `global_asset` memory from the
    /// Master Asset Graph and mirrors it to `<workspace_root>/memory/global_assets.md`.
    pub fn sync_global_asset_memory(
        &self,
        project_id: &str,
        workspace_root: &Path,
        summary: &handler_core::AssetGraphSummary,
        nodes: &[handler_core::AssetNodeRecord],
        anchors: &[handler_core::AssetAnchorRecord],
    ) -> BrainResult<(SharedMemoryRecord, PathBuf)> {
        let safe_proj = slugify_simple(project_id);
        let slug = format!("global-assets-{safe_proj}");
        let mut asset_lines = Vec::new();
        for n in nodes.iter().take(40) {
            asset_lines.push(format!(
                "- [{}|{}] {} (`{}`)",
                n.asset_type.as_str(),
                n.test_status.as_str(),
                n.display_name,
                n.canonical_key
            ));
        }
        let mut vuln_lines = Vec::new();
        for a in anchors.iter().take(20) {
            if matches!(
                a.relation,
                handler_core::AssetAnchorRelation::VulnConfirmed
                    | handler_core::AssetAnchorRelation::VulnVerify
            ) {
                vuln_lines.push(format!(
                    "- [{}|{}] {} (run: `{}`, sha256: `{}`)",
                    a.relation.as_str(),
                    a.severity.map(|s| s.as_str()).unwrap_or("info"),
                    a.vuln_title.as_deref().unwrap_or("Untitled Finding"),
                    a.run_id,
                    a.evidence_sha256
                        .as_deref()
                        .map(|h| &h[..h.len().min(12)])
                        .unwrap_or("-")
                ));
            }
        }
        let body = format!(
            "**Why:** 项目 `{project_id}` 跨对话共享的全局资产态势摘要与 JEV 核验漏洞索引。\n\n\
             **How to apply:** 新对话开局优先读取本全局资产记忆，避免重复测绘已覆盖节点。\n\n\
             ## 态势统计\n\
             - 漏洞核验：严重 {} / 高危 {} / 中危 {} / 低危 {}（待复核 {}）\n\
             - 资产总量：域名 {} / 站点 {} / 接口 {} / 参数 {} / 指纹 {} / 服务 {}\n\
             - 测试覆盖率：{}/{} ({:.1}%)\n\n\
             ## 关键资产节点\n{}\n\n\
             ## 已核验/待复核漏洞\n{}\n",
            summary.critical_count,
            summary.high_count,
            summary.medium_count,
            summary.low_count,
            summary.verify_count,
            summary.domain_count,
            summary.site_count,
            summary.endpoint_count,
            summary.parameter_count,
            summary.fingerprint_count,
            summary.service_count,
            summary.tested_in_scope,
            summary.total_in_scope,
            summary.coverage_pct,
            if asset_lines.is_empty() { "- 暂无资产节点".to_string() } else { asset_lines.join("\n") },
            if vuln_lines.is_empty() { "- 暂无已核验漏洞".to_string() } else { vuln_lines.join("\n") },
        );

        let record = self.write(SharedMemoryWriteRequest {
            slug: Some(slug.clone()),
            scope: MemoryScope::Project,
            project_id: Some(project_id.to_string()),
            agent_id: Some("main".to_string()),
            kind: MemoryKind::GlobalAsset,
            title: format!("{project_id} 全局资产态势记忆"),
            body: body.clone(),
            tags: vec!["global_asset".to_string(), project_id.to_string()],
            verdict: Some(MemoryVerdict::Confirmed),
            evidence_path: None,
            pinned: true,
            human_confirmed: true,
            strict_gate: false,
        })?;

        let memory_dir = workspace_root.join("memory");
        let _ = fs::create_dir_all(&memory_dir);
        let mirror_path = memory_dir.join("global_assets.md");
        let mirror_md = format!(
            "---\nslug: {slug}\nkind: global_asset\nproject_id: {project_id}\npinned: true\nupdated_at: {}\n---\n\n# {project_id} 全局资产与态势汇总\n\n{body}",
            Utc::now().to_rfc3339()
        );
        let _ = fs::write(&mirror_path, mirror_md);
        Ok((record, mirror_path))
    }

    /// v0.6.7: Builds a low-token startup digest (`<= 1200 tokens`) combining `scope.md` summary,
    /// `global_asset` compact index, and active non-archived project memories.
    pub fn build_project_startup_digest(
        &self,
        project_id: Option<&str>,
        workspace_root: Option<&Path>,
        agent_id: Option<&str>,
        max_tokens: usize,
    ) -> BrainResult<String> {
        let cap_tokens = if max_tokens == 0 {
            1200
        } else {
            max_tokens.min(1200)
        };
        // Conservative token estimate (~3 chars/token for mixed CN/EN)
        let cap_chars = cap_tokens * 3;
        let mut sections = Vec::new();
        let mut used_chars = 0usize;

        if let Some(ws_root) = workspace_root {
            let scope_path = ws_root.join("scope.md");
            if let Ok(raw_scope) = fs::read_to_string(&scope_path) {
                let compact_scope: String = raw_scope
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with("# 每行"))
                    .take(18)
                    .collect::<Vec<_>>()
                    .join("\n")
                    .chars()
                    .take(cap_chars / 3)
                    .collect();
                if !compact_scope.is_empty() {
                    let block = format!("### Scope Summary (`scope.md`)\n{compact_scope}");
                    used_chars += block.chars().count();
                    sections.push(block);
                }
            }
        }

        let remaining_tokens = cap_chars.saturating_sub(used_chars) / 3;
        if remaining_tokens >= 80 {
            let mem_digest = self.build_agent_digest(project_id, agent_id, remaining_tokens)?;
            if !mem_digest.is_empty() {
                sections.push(mem_digest);
            }
        }

        let combined = sections.join("\n\n");
        let final_str: String = combined.chars().take(cap_chars).collect();
        Ok(final_str)
    }

    /// v0.6.7: Updates `decay_weight` across all memories and archives stale zero-hit entries
    /// older than `stale_days` (default 90 days; exempts `pinned = 1` and `global_asset`).
    pub fn consolidate_and_archive_stale(&self, stale_days: i64) -> BrainResult<usize> {
        let store = self.open_store()?;
        let conn = store.conn();
        let now = Utc::now().timestamp();
        let cutoff = now - stale_days.max(1) * 86_400;

        let mut stmt = conn.prepare(
            "SELECT slug, kind, pinned, access_count, last_accessed_at, COALESCE(hit_count, 0)
             FROM shared_memories",
        )?;
        let rows: Vec<(String, String, bool, u64, i64, u64)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? != 0,
                    r.get::<_, i64>(3)?.max(0) as u64,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?.max(0) as u64,
                ))
            })?
            .filter_map(Result::ok)
            .collect();

        let mut archived_count = 0usize;
        for (slug, kind_raw, pinned, access_count, last_accessed, hit_count) in rows {
            let kind = MemoryKind::parse(&kind_raw).unwrap_or(MemoryKind::Project);
            let days = ((now - last_accessed).max(0) as f64) / 86_400.0;
            let total_hits = hit_count.max(access_count);
            let decay_w = compute_decay_weight(kind, days, total_hits, pinned);
            let should_archive = !pinned
                && kind != MemoryKind::GlobalAsset
                && total_hits == 0
                && last_accessed < cutoff;
            let _ = conn.execute(
                "UPDATE shared_memories SET decay_weight = ?1, archived = ?2 WHERE slug = ?3",
                params![decay_w, if should_archive { 1i64 } else { 0i64 }, slug],
            );
            if should_archive {
                archived_count += 1;
            }
        }
        Ok(archived_count)
    }
}

fn slugify_simple(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let clean = out.trim_matches('-').to_string();
    if clean.is_empty() {
        "item".to_string()
    } else {
        clean.chars().take(40).collect()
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

const QUERY_STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "from", "that", "this", "into", "onto", "about", "what", "how",
    "why", "when", "where", "which", "please", "help", "welcome", "join", "us", "to", "in", "of",
    "on", "at", "by", "is", "are", "was", "were", "be", "can", "could", "would", "should", "find",
    "get", "show", "me", "my", "our", "your", "找到", "请问", "帮忙", "帮我", "如何", "怎么",
    "这个", "那个", "一下", "进行", "分析", "查看", "检查", "测试", "目标", "任务", "需要",
];

fn is_stopword(term: &str) -> bool {
    let low = term.trim().to_ascii_lowercase();
    if low.len() <= 1 {
        return true;
    }
    QUERY_STOPWORDS.iter().any(|sw| *sw == low)
}

/// Stage 1 mixed CN/EN entity & keyword extractor (`design-v0-6-6.md` §2.2):
/// Preserves technical identifiers (`Spring Boot`, `Content-Disposition`, `CVE-2026-*`, `/actuator`,
/// camelCase/snake_case tokens) and generates Chinese 2-grams while stripping high-frequency stopwords.
pub fn extract_query_terms(raw: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |tok: String| {
        let norm = tok.trim().to_ascii_lowercase();
        if norm.chars().count() < 2 || is_stopword(&norm) {
            return;
        }
        if seen.insert(norm.clone()) {
            terms.push(norm);
        }
    };

    // 1. Capture high-value technical patterns: CVE IDs, URL paths (/actuator), HTTP headers (Content-Disposition), multi-word tech stacks
    if let Ok(re_cve) = Regex::new(r"(?i)\bCVE-\d{4}-\d{4,7}\b") {
        for m in re_cve.find_iter(raw) {
            push(m.as_str().to_string());
        }
    }
    if let Ok(re_path) = Regex::new(r"/[a-zA-Z0-9_./-]{2,48}") {
        for m in re_path.find_iter(raw) {
            let p = m.as_str().trim_end_matches('/');
            if p.len() >= 2 {
                push(p.to_string());
                if let Some(seg) = p.trim_start_matches('/').split('/').next() {
                    if seg.len() >= 3 {
                        push(seg.to_string());
                    }
                }
            }
        }
    }
    if let Ok(re_ident) = Regex::new(r"[A-Za-z][A-Za-z0-9]*(?:[-./][A-Za-z0-9]+)+") {
        for m in re_ident.find_iter(raw) {
            let full = m.as_str();
            push(full.to_string());
            if !full.to_ascii_lowercase().starts_with("cve-") {
                for part in full.split(['-', '.', '/']) {
                    if part.len() >= 3 {
                        push(part.to_string());
                    }
                }
            }
        }
    }

    // 2. Capture ASCII words (keep snake_case intact; split camelCase tokens like `ContentDisposition`)
    let mut ascii_words: Vec<String> = Vec::new();
    let mut cur_ascii = String::new();
    let mut cur_cjk: Vec<char> = Vec::new();
    let flush_cjk = |buf: &mut Vec<char>, push_fn: &mut dyn FnMut(String)| {
        if buf.is_empty() {
            return;
        }
        if buf.len() <= 4 {
            let whole: String = buf.iter().collect();
            push_fn(whole);
        }
        if buf.len() >= 2 {
            for win in buf.windows(2) {
                let bg: String = win.iter().collect();
                push_fn(bg);
            }
        }
        buf.clear();
    };

    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            flush_cjk(&mut cur_cjk, &mut push);
            cur_ascii.push(ch);
        } else if ('\u{4e00}'..='\u{9fff}').contains(&ch) {
            if !cur_ascii.is_empty() {
                ascii_words.push(std::mem::take(&mut cur_ascii));
            }
            cur_cjk.push(ch);
        } else {
            if !cur_ascii.is_empty() {
                ascii_words.push(std::mem::take(&mut cur_ascii));
            }
            flush_cjk(&mut cur_cjk, &mut push);
        }
    }
    if !cur_ascii.is_empty() {
        ascii_words.push(cur_ascii);
    }
    flush_cjk(&mut cur_cjk, &mut push);

    // Adjacent technical bigrams (e.g. `Spring Boot` -> `spring boot`)
    for pair in ascii_words.windows(2) {
        let a = pair[0].to_ascii_lowercase();
        let b = pair[1].to_ascii_lowercase();
        if !is_stopword(&a) && !is_stopword(&b) {
            push(format!("{a} {b}"));
        }
    }
    for word in ascii_words {
        // Split camelCase parts
        let mut part = String::new();
        for ch in word.chars() {
            if ch.is_ascii_uppercase() && !part.is_empty() && part.chars().last().is_some_and(|p| p.is_ascii_lowercase()) {
                push(std::mem::take(&mut part));
            }
            part.push(ch);
        }
        if !part.is_empty() {
            push(part);
        }
        push(word);
    }

    // Cap to top 24 terms so FTS5 queries stay fast even on huge pasted prompts.
    terms.truncate(24);
    terms
}

fn build_fts_query_from_terms(terms: &[String], strict_and: bool) -> String {
    let cleaned: Vec<String> = terms
        .iter()
        .filter_map(|t| {
            let safe: String = t
                .chars()
                .filter(|c| {
                    c.is_alphanumeric()
                        || ('\u{4e00}'..='\u{9fff}').contains(c)
                        || *c == '_'
                        || *c == '-'
                        || *c == ' '
                })
                .collect();
            let trimmed = safe.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(format!("\"{trimmed}\""))
            }
        })
        .collect();
    if cleaned.is_empty() {
        return String::new();
    }
    if strict_and {
        // Use up to 4 highest-signal terms for strict AND pass to avoid over-constraining long sentences.
        cleaned.into_iter().take(4).collect::<Vec<_>>().join(" AND ")
    } else {
        cleaned.join(" OR ")
    }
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
