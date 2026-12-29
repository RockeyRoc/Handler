use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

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
    #[serde(default)]
    pub description: String,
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

/// Request for editing an existing memory item from the v0.6.8 Minimalist Memory Editor Modal
/// (4 fields: `title`, `kind`, `description`, `content`, plus `pinned` switch).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedMemoryUpdateRequest {
    pub slug: String,
    pub title: String,
    pub kind: MemoryKind,
    #[serde(default)]
    pub description: String,
    pub content: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub scope: Option<MemoryScope>,
}

/// Maximum Unicode character length for a single-line memory card `description` (`design-v0-6-8.md` §6.2).
pub const MEMORY_DESCRIPTION_MAX_CHARS: usize = 40;

/// Inputs evaluated by the v0.6.8 empty-progress hard gate before emitting a `SessionReport`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionReportInput {
    pub scope: Option<MemoryScope>,
    pub project_id: String,
    pub workspace_root: PathBuf,
    pub run_id: String,
    #[serde(default)]
    pub business_name: String,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub raw_title: String,
    #[serde(default)]
    pub touched_assets: Vec<String>,
    #[serde(default)]
    pub jev_findings_count: usize,
    #[serde(default)]
    pub jev_summary: String,
    #[serde(default)]
    pub actionable_lessons: Vec<String>,
    #[serde(default)]
    pub open_leads: String,
    #[serde(default)]
    pub how_to_apply: String,
    #[serde(default)]
    pub user_interrupted: bool,
}

fn forbidden_title_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:\bsession[-_][a-z0-9_-]{2,}|\brun[-_][a-z0-9_-]{2,}|\btask[-_][0-9a-f]{4,}|\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b|\b[0-9a-f]{8,}\b)"
        ).unwrap()
    })
}

fn strip_forbidden_title_ids_preserving_flags(text: &str) -> String {
    static FLAG_TOKEN_RE: OnceLock<Regex> = OnceLock::new();
    let flag_re = FLAG_TOKEN_RE.get_or_init(|| {
        Regex::new(
            r"(?i)\b(?:flag|ctf\d*|tsec|tsecbench|[a-z0-9]{1,12}ctf|awdp|ctfshow|buuctf|xctf|qwb|ciscn|hgame|picoctf|htb|thm)\{[^}\r\n]{1,128}\}",
        )
        .unwrap()
    });
    // Temporarily mask valid `{...}` flag bodies so hex digests inside flags are NEVER gutted into `flag{}`.
    let mut preserved: Vec<String> = Vec::new();
    let masked = flag_re.replace_all(text, |caps: &regex::Captures<'_>| {
        let idx = preserved.len();
        preserved.push(caps[0].to_string());
        format!("__HANDLER_FLAG_PRESERVE_{idx}__")
    });
    let mut cleaned = forbidden_title_id_regex().replace_all(&masked, "").into_owned();
    for (idx, tok) in preserved.into_iter().enumerate() {
        cleaned = cleaned.replace(&format!("__HANDLER_FLAG_PRESERVE_{idx}__"), &tok);
    }
    cleaned
}

/// Returns true if a memory title contains internal `run_id`, `session-xxx`, UUID, or random hash noise
/// outside of preserved `flag{...}` tokens.
pub fn has_forbidden_memory_title_noise(title: &str) -> bool {
    strip_forbidden_title_ids_preserving_flags(title) != title
}

/// Strips `run_id` / `session-xxx` / UUID / random hash fragments and produces a clean human-readable
/// title grounded in target business and core finding (`design-v0-6-8.md` §6.2).
pub fn generate_human_readable_memory_title(
    business_or_target: &str,
    core_finding: &str,
    fallback_raw_title: Option<&str>,
) -> String {
    let strip_noise = |raw: &str| -> String {
        let no_url = raw
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://");
        let cleaned = strip_forbidden_title_ids_preserving_flags(no_url);
        let collapsed = cleaned
            .replace("[[", "")
            .replace("]]", "")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        collapsed
            .trim_matches(|c: char| {
                matches!(c, '-' | '_' | ':' | '·' | '|' | '/' | '：' | '—' | ' ' | '（' | '）' | '(' | ')')
            })
            .to_string()
    };

    let biz = strip_noise(business_or_target);
    let biz_short: String = biz
        .split('/')
        .next()
        .unwrap_or(&biz)
        .chars()
        .take(24)
        .collect();
    let finding = strip_noise(core_finding);
    let finding_short: String = finding.chars().take(32).collect();

    if let Some(raw) = fallback_raw_title {
        let trimmed = raw.trim();
        let cleaned = strip_noise(trimmed);
        // Preserve caller-supplied human title if it had no forbidden ID noise and is meaningful.
        if !trimmed.is_empty()
            && !has_forbidden_memory_title_noise(trimmed)
            && cleaned.chars().count() >= 4
            && !is_user_interrupted_empty_boilerplate(&cleaned)
        {
            return cleaned.chars().take(60).collect();
        }
        // If fallback still has meaningful text after stripping noise, prefer combining with business.
        if cleaned.chars().count() >= 4 && !is_user_interrupted_empty_boilerplate(&cleaned) {
            if !biz_short.is_empty() && !cleaned.contains(&biz_short) {
                return format!("{biz_short} · {cleaned}").chars().take(60).collect();
            }
            return cleaned.chars().take(60).collect();
        }
    }

    match (biz_short.is_empty(), finding_short.is_empty()) {
        (false, false) => {
            if finding_short.contains(&biz_short) {
                finding_short.chars().take(60).collect()
            } else {
                format!("{biz_short} · {finding_short}").chars().take(60).collect()
            }
        }
        (false, true) => format!("{biz_short} · 攻防排查记录").chars().take(60).collect(),
        (true, false) => finding_short.chars().take(60).collect(),
        (true, true) => "安全测试实战纪要".to_string(),
    }
}

/// Strictly truncates any string to a clean single line `<= 40` Unicode characters.
pub fn truncate_single_line_description(raw: &str) -> String {
    let without_links = Regex::new(r"\[\[([^\]]+)\]\]")
        .map(|re| re.replace_all(raw, "$1").to_string())
        .unwrap_or_else(|_| raw.to_string());
    let cleaned = strip_forbidden_title_ids_preserving_flags(&without_links);
    let single_line = cleaned
        .replace("**核心结论:**", "")
        .replace("**核心结论：**", "")
        .replace("**Why:**", "")
        .replace("**How to apply:**", "")
        .replace("**关键发现与证据:**", "")
        .replace(['*', '#', '`'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = single_line.trim_matches(|c: char| matches!(c, '-' | ':' | '：' | '·' | ' '));
    let count = trimmed.chars().count();
    if count <= MEMORY_DESCRIPTION_MAX_CHARS {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed
            .chars()
            .take(MEMORY_DESCRIPTION_MAX_CHARS.saturating_sub(1))
            .collect();
        out.push('…');
        out
    }
}

/// Auto-generates a `<= 40`-char single-line memory description from `body` (preferring `**核心结论:**`)
/// with fallback to `title`.
pub fn generate_memory_description(title: &str, body: &str) -> String {
    for line in body.lines() {
        let t = line.trim();
        if let Some(rest) = t
            .strip_prefix("**核心结论:**")
            .or_else(|| t.strip_prefix("**核心结论：**"))
        {
            let desc = truncate_single_line_description(rest);
            if !desc.is_empty() {
                return desc;
            }
        }
    }
    for line in body.lines() {
        let t = line.trim();
        if t.is_empty()
            || t.starts_with('#')
            || t.starts_with("---")
            || t.starts_with("**关键发现")
            || t.starts_with("**How to apply")
        {
            continue;
        }
        let desc = truncate_single_line_description(t);
        if desc.chars().count() >= 4 {
            return desc;
        }
    }
    let fallback = truncate_single_line_description(title);
    if fallback.is_empty() {
        "项目实战记忆条目".to_string()
    } else {
        fallback
    }
}

/// Enforces the v0.6.8 3-section concise memory body format (`design-v0-6-8.md` §6.2):
/// `**核心结论:**` / `**关键发现与证据:**` / `**How to apply:**`.
pub fn format_three_section_memory_body(
    core_conclusion: &str,
    key_findings: &str,
    how_to_apply: &str,
) -> String {
    let c = if core_conclusion.trim().is_empty() {
        "已完成阶段性安全排查与证据整理。"
    } else {
        core_conclusion.trim()
    };
    let k = if key_findings.trim().is_empty() {
        "- 暂无新增实证条目。"
    } else {
        key_findings.trim()
    };
    let h = if how_to_apply.trim().is_empty() {
        "后续同项目任务开局优先复用本结论，避免重复探测并聚焦未覆盖攻击面。"
    } else {
        how_to_apply.trim()
    };
    format!(
        "**核心结论:** {c}\n\n**关键发现与证据:**\n{k}\n\n**How to apply:** {h}\n"
    )
}

/// Checks whether a memory body satisfies the 3-section structure (`**核心结论:**`, `**关键发现与证据:**`, `**How to apply:**`).
pub fn validate_three_section_memory_body(body: &str) -> bool {
    body.contains("**核心结论:**")
        && body.contains("**关键发现与证据:**")
        && body.contains("**How to apply:**")
}

/// Detects empty user-interrupted boilerplate strings that must never pollute Shared Memory.
pub fn is_user_interrupted_empty_boilerplate(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    text.contains("任务已由用户手动中断")
        || text.contains("已由用户手动中断")
        || text.contains("用户手动中断")
        || text.contains("已完整保留")
        || low.contains("interrupted by user")
        || low.contains("cancelled by user")
        || low.contains("canceled by user")
}

fn is_empty_or_placeholder(text: &str) -> bool {
    let t = text.trim();
    t.is_empty()
        || t == "无"
        || t == "-"
        || t.eq_ignore_ascii_case("none")
        || t.eq_ignore_ascii_case("n/a")
        || t.contains("无新增 JEV")
        || t.contains("无新增资产")
        || is_user_interrupted_empty_boilerplate(t)
}

/// v0.6.8 Empty-Progress Hard Gate (`design-v0-6-8.md` §6.2):
/// Returns `true` (silently skip generating `会话战报`) when a run was user-interrupted AND
/// produced zero new assets, zero JEV findings, and zero actionable lessons.
pub fn should_skip_empty_session_report(input: &SessionReportInput) -> bool {
    let interrupted = input.user_interrupted
        || is_user_interrupted_empty_boilerplate(&input.raw_title)
        || is_user_interrupted_empty_boilerplate(&input.jev_summary)
        || is_user_interrupted_empty_boilerplate(&input.open_leads);
    if !interrupted {
        return false;
    }
    let target_norm = input.target.trim().to_ascii_lowercase();
    let project_norm = input.project_id.trim().to_ascii_lowercase();
    let has_assets = input.touched_assets.iter().any(|a| {
        let norm = a.trim().to_ascii_lowercase();
        !norm.is_empty() && norm != target_norm && norm != project_norm
    });
    let has_jev = input.jev_findings_count > 0 || !is_empty_or_placeholder(&input.jev_summary);
    let has_lessons = input.actionable_lessons.iter().any(|l| !is_empty_or_placeholder(l))
        || !is_empty_or_placeholder(&input.open_leads);
    !has_assets && !has_jev && !has_lessons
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

/// Summary returned by `SharedMemoryEngine::clean_contaminated_memories()` (`handler doctor --clean-memory`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryCleanReport {
    pub removed_everywhere_findings: usize,
    pub removed_empty_or_fake_flags: usize,
    pub preserved_lessons: usize,
    pub total_remaining: usize,
    pub removed_slugs: Vec<String>,
}

fn contains_flag_token_or_empty_flag(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    if low.contains("flag{}")
        || low.contains("ctf{}")
        || low.contains("ctf2{}")
        || low.contains("example_flag_value")
        || low.contains("your_flag_here")
    {
        return true;
    }
    handler_core::FlagSourceGuard::extract_valid_flag(text).is_some()
}

fn contains_empty_or_placeholder_flag(text: &str) -> bool {
    static EMPTY_OR_PLACEHOLDER_RE: OnceLock<Regex> = OnceLock::new();
    let re = EMPTY_OR_PLACEHOLDER_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:flag|ctf\d*|tsec|tsecbench)\{([^}]{0,128})\}").unwrap()
    });
    for cap in re.captures_iter(text) {
        let inner = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        if !handler_core::FlagSourceGuard::is_valid_flag_inner(inner) {
            return true;
        }
    }
    false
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
        let store = GraphStore::open(&db_path)?;
        ensure_shared_memory_v068_columns(store.conn());
        store.conn().execute_batch(handler_store::schema::SHARED_MEMORY_LIST_INDEXES)?;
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
        let store = GraphStore::open(&self.db_path)?;
        ensure_shared_memory_v068_columns(store.conn());
        Ok(store)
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
        let raw_title = req.title.trim();
        if raw_title.is_empty() {
            return Err(BrainError::InvalidInput("memory title cannot be empty".to_string()));
        }
        let clean_title = if req.kind == MemoryKind::SessionReport
            || has_forbidden_memory_title_noise(raw_title)
        {
            generate_human_readable_memory_title(
                req.project_id.as_deref().unwrap_or(""),
                raw_title,
                Some(raw_title),
            )
        } else {
            raw_title.to_string()
        };
        let title = clean_title.as_str();
        let description = generate_memory_description(title, &req.body);
        let mut effective_scope = req.scope;
        let mut gate_downgraded = false;
        let mut gate_note: Option<String> = None;

        // v0.7.1 Hard Isolation Gate:
        // 1. `MemoryScope::Everywhere` ONLY allows general `lesson_learned`, `user`, `feedback`, `reference`.
        //    Writing ANY `finding` or `flag` into `everywhere` or with `project_id = NULL` is hard-rejected.
        let has_flag_tag = req
            .tags
            .iter()
            .any(|t| matches!(t.trim().to_ascii_lowercase().as_str(), "flag" | "ctf_flag" | "finding"));
        let has_flag_payload = contains_flag_token_or_empty_flag(title)
            || contains_flag_token_or_empty_flag(&req.body);
        if effective_scope == MemoryScope::Everywhere
            && (req.kind == MemoryKind::Finding || has_flag_tag || has_flag_payload)
        {
            return Err(BrainError::InvalidInput(
                "memory isolation gate: MemoryScope::Everywhere strictly forbids finding/flag records (only lesson_learned, user_preference, and general cross-project techniques are allowed)"
                    .to_string(),
            ));
        }
        // Reject empty/placeholder flags (`flag{}`, `flag{example_flag_value}`) from entering Shared Memory at all.
        if (req.kind == MemoryKind::Finding || has_flag_tag)
            && (contains_empty_or_placeholder_flag(title)
                || contains_empty_or_placeholder_flag(&req.body))
            && handler_core::FlagSourceGuard::extract_valid_flag(&req.body).is_none()
            && handler_core::FlagSourceGuard::extract_valid_flag(title).is_none()
        {
            return Err(BrainError::InvalidInput(
                "FlagSourceGuard gate: empty or placeholder flag (e.g. flag{}, flag{example_flag_value}) cannot be written to Shared Memory"
                    .to_string(),
            ));
        }
        // Reject `finding` targeting `MemoryScope::Project` without a non-empty `project_id`.
        if req.kind == MemoryKind::Finding
            && effective_scope == MemoryScope::Project
            && req.project_id.as_deref().map(str::trim).unwrap_or("").is_empty()
        {
            return Err(BrainError::InvalidInput(
                "memory isolation gate: project-scoped finding requires a non-empty project_id"
                    .to_string(),
            ));
        }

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

        // Slugs are global primary keys even though Markdown lives under per-owner folders.
        // Existing explicit keys and their links stay intact; never re-key old rows on startup.
        let slug = match req.slug.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(explicit) => {
                let normalized = slugify_slug(explicit);
                if normalized.is_empty() {
                    return Err(BrainError::InvalidInput("invalid memory slug".into()));
                }
                normalized
            }
            None => {
                let owner_agent = if effective_scope == MemoryScope::Agent {
                    req.agent_id.as_deref()
                } else {
                    None
                };
                let key = serde_json::to_vec(&(
                    effective_scope.as_str(), req.project_id.as_deref(), owner_agent, raw_title,
                ))?;
                let digest = handler_core::sha256_hex(&key);
                let stem: String = slugify_slug(title).chars().take(48).collect();
                format!("{}-{}", if stem.is_empty() { "note" } else { &stem }, &digest[..32])
            }
        };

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
        let file_path = scope_dir.join(format!("{slug}.md"));
        let store = self.open_store()?;
        // Lock before checking ownership, including across two engines using different roots
        // with the same database. Reject collisions before touching any note, FTS row or link.
        let conn = rusqlite::Transaction::new_unchecked(
            store.conn(), rusqlite::TransactionBehavior::Immediate,
        )?;
        let owner = conn.query_row(
            "SELECT scope, project_id, agent_id FROM shared_memories WHERE slug = ?1",
            params![slug],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?)),
        ).optional()?;
        if let Some((scope, project, agent)) = owner {
            if MemoryScope::parse(&scope) != Some(effective_scope)
                || project != req.project_id
                || (effective_scope == MemoryScope::Agent && agent != req.agent_id)
            {
                return Err(BrainError::InvalidInput("memory slug belongs to another owner".into()));
            }
        } else if file_path.try_exists()? {
            return Err(BrainError::InvalidInput("unindexed memory file already exists".into()));
        }
        fs::create_dir_all(&scope_dir)?;

        let now = Utc::now().timestamp();
        let links = extract_wikilinks(&req.body);
        let md = render_memory_markdown(
            &slug,
            effective_scope,
            req.project_id.as_deref(),
            req.agent_id.as_deref(),
            req.kind,
            title,
            &description,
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

        conn.execute(
            "INSERT INTO shared_memories
             (slug, scope, project_id, agent_id, kind, title, description, file_path, tags_json, verdict, evidence_path, pinned, strength, access_count, updated_at, last_accessed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 1, ?14, ?14)
             ON CONFLICT(slug) DO UPDATE SET
                scope = excluded.scope,
                project_id = excluded.project_id,
                agent_id = excluded.agent_id,
                kind = excluded.kind,
                title = excluded.title,
                description = excluded.description,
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
                description,
                file_str,
                tags_json,
                req.verdict.map(|v| v.as_str()),
                req.evidence_path,
                if req.pinned { 1i64 } else { 0i64 },
                strength,
                now,
            ],
        )?;
        conn.execute("DELETE FROM shared_memories_fts WHERE slug = ?1", params![slug])?;
        conn.execute(
            "INSERT INTO shared_memories_fts (slug, title, tags, body) VALUES (?1, ?2, ?3, ?4)",
            params![slug, title, tags_space, req.body],
        )?;

        // Update bidirectional [[slug]] links
        conn.execute(
            "DELETE FROM shared_memory_links WHERE from_slug = ?1",
            params![slug],
        )?;
        for target in &links {
            if target != &slug {
                conn.execute(
                    "INSERT OR IGNORE INTO shared_memory_links (from_slug, to_slug) VALUES (?1, ?2)",
                    params![slug, target],
                )?;
            }
        }
        conn.commit()?;

        Ok(SharedMemoryRecord {
            slug,
            scope: effective_scope,
            project_id: req.project_id,
            agent_id: req.agent_id,
            kind: req.kind,
            title: title.to_string(),
            description,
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

    /// Updates an existing memory record cleanly from the v0.6.8 Minimalist Memory Editor Modal
    /// (`title`, `kind`, `description` <=40 chars, `content`, `pinned`).
    pub fn update_item(&self, req: SharedMemoryUpdateRequest) -> BrainResult<SharedMemoryRecord> {
        let slug = req.slug.trim();
        if slug.is_empty() {
            return Err(BrainError::InvalidInput("memory slug cannot be empty".to_string()));
        }
        let existing = match self.read(slug)? {
            MemoryReadStatus::Ok { record, .. } => record,
            MemoryReadStatus::Unknown { reason, .. } => {
                return Err(BrainError::NotFound(format!("{slug}: {reason}")));
            }
        };
        let title = if req.title.trim().is_empty() {
            existing.title.clone()
        } else {
            generate_human_readable_memory_title(
                req.project_id
                    .as_deref()
                    .or(existing.project_id.as_deref())
                    .unwrap_or(""),
                req.title.trim(),
                Some(req.title.trim()),
            )
        };
        let description = if req.description.trim().is_empty() {
            generate_memory_description(&title, &req.content)
        } else {
            truncate_single_line_description(&req.description)
        };
        let effective_scope = req.scope.unwrap_or(existing.scope);
        let project_id = req.project_id.or(existing.project_id.clone());
        let now = Utc::now().timestamp();
        let links = extract_wikilinks(&req.content);
        let file_path = PathBuf::from(&existing.file_path);

        let _mu = self.write_mu.lock().unwrap_or_else(|e| e.into_inner());
        let _flock = DirWriteLock::acquire(&self.memory_root)?;
        if let Some(parent) = file_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let md = render_memory_markdown(
            slug,
            effective_scope,
            project_id.as_deref(),
            existing.agent_id.as_deref(),
            req.kind,
            &title,
            &description,
            &existing.tags,
            existing.verdict,
            existing.evidence_path.as_deref(),
            req.pinned,
            now,
            &req.content,
        );
        atomic_write(&file_path, &md)?;

        let is_confirmed_finding =
            req.kind == MemoryKind::Finding && existing.verdict == Some(MemoryVerdict::Confirmed);
        let strength = compute_memory_strength(0.0, existing.access_count.max(1), req.pinned, is_confirmed_finding);
        let tags_space = existing.tags.join(" ");

        let store = self.open_store()?;
        let conn = store.conn();
        conn.execute(
            "UPDATE shared_memories
             SET scope = ?1, project_id = ?2, kind = ?3, title = ?4, description = ?5,
                 pinned = ?6, strength = ?7, updated_at = ?8
             WHERE slug = ?9",
            params![
                effective_scope.as_str(),
                project_id,
                req.kind.as_str(),
                title,
                description,
                if req.pinned { 1i64 } else { 0i64 },
                strength,
                now,
                slug,
            ],
        )?;
        let _ = conn.execute("DELETE FROM shared_memories_fts WHERE slug = ?1", params![slug]);
        conn.execute(
            "INSERT INTO shared_memories_fts (slug, title, tags, body) VALUES (?1, ?2, ?3, ?4)",
            params![slug, title, tags_space, req.content],
        )?;
        let _ = conn.execute("DELETE FROM shared_memory_links WHERE from_slug = ?1", params![slug]);
        for target in &links {
            if target != slug {
                let _ = conn.execute(
                    "INSERT OR IGNORE INTO shared_memory_links (from_slug, to_slug) VALUES (?1, ?2)",
                    params![slug, target],
                );
            }
        }
        append_journal(
            &self.memory_root,
            serde_json::json!({ "ts": now, "op": "update", "slug": slug, "pinned": req.pinned }),
        );

        Ok(SharedMemoryRecord {
            slug: slug.to_string(),
            scope: effective_scope,
            project_id,
            agent_id: existing.agent_id,
            kind: req.kind,
            title,
            description,
            file_path: existing.file_path,
            tags: existing.tags,
            verdict: existing.verdict,
            evidence_path: existing.evidence_path,
            pinned: req.pinned,
            strength,
            access_count: existing.access_count,
            updated_at: now,
            last_accessed_at: existing.last_accessed_at,
            links,
            gate_downgraded: false,
            gate_note: None,
        })
    }

    /// Reads a memory note by slug; corrupted/unreadable files return `Unknown` rather than empty text.
    pub fn read(&self, slug: &str) -> BrainResult<MemoryReadStatus> {
        let store = self.open_store()?;
        let conn = store.conn();
        let rec_opt = conn
            .query_row(
                "SELECT slug, scope, project_id, agent_id, kind, title, file_path, tags_json, verdict, evidence_path, pinned, strength, access_count, updated_at, last_accessed_at, COALESCE(description, '')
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
        if rec.description.trim().is_empty() {
            rec.description = generate_memory_description(&rec.title, &body);
        }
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

    /// Permanently purges all project-scoped memories (`shared_memories`, FTS, links, embeddings,
    /// and on-disk Markdown files under `memory/projects/<project_id>`) when a project is deleted,
    /// while leaving global `everywhere` memories untouched.
    pub fn purge_project(&self, project_id: &str) -> BrainResult<usize> {
        let pid = project_id.trim();
        if pid.is_empty() {
            return Ok(0);
        }
        let _mu = self.write_mu.lock().unwrap_or_else(|e| e.into_inner());
        let _flock = DirWriteLock::acquire(&self.memory_root)?;
        let store = self.open_store()?;
        let conn = store.conn();

        let mut stmt = conn.prepare(
            "SELECT slug, file_path FROM shared_memories
             WHERE LOWER(COALESCE(project_id, '')) = LOWER(?1) AND scope != 'everywhere'",
        )?;
        let rows: Vec<(String, String)> = stmt
            .query_map(params![pid], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);

        let mut removed = 0usize;
        for (slug, fp) in &rows {
            if !fp.trim().is_empty() {
                let p = PathBuf::from(fp);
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
            if changed > 0 {
                removed += 1;
            }
        }

        // Remove on-disk project memory folder if present (case-insensitive safe match)
        let proj_root = self.memory_root.join("projects");
        if let Ok(rd) = fs::read_dir(&proj_root) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.eq_ignore_ascii_case(pid) && entry.path().is_dir() {
                    let _ = fs::remove_dir_all(entry.path());
                }
            }
        }

        if removed > 0 {
            append_journal(
                &self.memory_root,
                serde_json::json!({
                    "ts": Utc::now().timestamp(),
                    "op": "purge_project",
                    "project_id": pid,
                    "removed": removed,
                }),
            );
        }
        Ok(removed)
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
            "SELECT slug, scope, project_id, agent_id, kind, title, file_path, tags_json, verdict, evidence_path, pinned, strength, access_count, updated_at, last_accessed_at, COALESCE(description, '')
             FROM shared_memories
             ORDER BY pinned DESC, updated_at DESC LIMIT ?1",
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
                match rec.scope {
                    MemoryScope::Everywhere => {
                        // v0.7.1: Never leak legacy `everywhere` findings into any project view
                        if rec.kind == MemoryKind::Finding {
                            continue;
                        }
                    }
                    MemoryScope::Project => {
                        if rec.project_id.as_deref() != Some(pid) {
                            continue;
                        }
                    }
                    MemoryScope::Agent => {
                        // Standalone/agent-only memories must never bleed into a project view
                        // unless the caller explicitly requested `scope = Agent`.
                        if scope != Some(MemoryScope::Agent) {
                            continue;
                        }
                    }
                }
            }
            if rec.description.trim().is_empty() {
                let raw = fs::read_to_string(&rec.file_path).unwrap_or_default();
                rec.description = generate_memory_description(&rec.title, strip_frontmatter(&raw));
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
        let tech_display = if tech_stack.is_empty() {
            "未知".to_string()
        } else {
            tech_stack.join(", ")
        };
        let core_conclusion = format!("已通过 JEV 实证确认：{}（技术栈：{}）。", title.trim(), tech_display);
        let key_findings = format!(
            "- 攻击路径：{}\n- 有效载荷摘要：{}\n- 证据路径：`{}`\n- 关联节点：{}",
            attack_path.trim(),
            payload_summary.trim(),
            evidence_path.trim(),
            link_tokens.join(" "),
        );
        let how_to_apply = if lessons.trim().is_empty() {
            "同类技术栈目标开局优先复现该路径并校验响应体差分。".to_string()
        } else {
            lessons.trim().to_string()
        };
        let body = format_three_section_memory_body(&core_conclusion, &key_findings, &how_to_apply);
        self.write(SharedMemoryWriteRequest {
            slug: None,
            scope: if project_id.is_some_and(|p| !p.trim().is_empty()) {
                MemoryScope::Project
            } else {
                MemoryScope::Agent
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
            "SELECT slug, scope, project_id, agent_id, kind, title, file_path, tags_json, verdict, evidence_path, pinned, strength, access_count, updated_at, last_accessed_at, COALESCE(description, '')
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
                match rec.scope {
                    MemoryScope::Everywhere => {
                        // v0.7.1: Never leak legacy `everywhere` findings into any project view
                        if rec.kind == MemoryKind::Finding {
                            continue;
                        }
                    }
                    MemoryScope::Project => {
                        if rec.project_id.as_deref() != Some(pid) {
                            continue;
                        }
                    }
                    MemoryScope::Agent => {
                        // Standalone/agent-only memories must never bleed into a project view
                        // unless the caller explicitly requested `scope = Agent`.
                        if scope != Some(MemoryScope::Agent) {
                            continue;
                        }
                    }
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
            if rec.description.trim().is_empty() {
                let raw = fs::read_to_string(&rec.file_path).unwrap_or_default();
                rec.description = generate_memory_description(&rec.title, strip_frontmatter(&raw));
            }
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
                MemoryScope::Everywhere => rec.kind != MemoryKind::Finding,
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

    /// v0.6.8 Quality-Gated `session_report` writer (`design-v0-6-8.md` §6.2):
    /// 1. Empty-progress filter: returns `Ok(None)` silently if user-interrupted with zero new assets,
    ///    zero JEV findings, and zero actionable lessons.
    /// 2. Human-readable title generator (strictly forbids `run_id` / `session-xxx` / random hashes).
    /// 3. Enforces concise 3-section body (`**核心结论:**` / `**关键发现与证据:**` / `**How to apply:**`)
    ///    and auto-generates `<=40`-char single-line `description`.
    pub fn write_session_report_gated(
        &self,
        input: &SessionReportInput,
    ) -> BrainResult<Option<(SharedMemoryRecord, PathBuf)>> {
        if should_skip_empty_session_report(input) {
            return Ok(None);
        }
        let scope = input.scope.unwrap_or(MemoryScope::Project);
        let business_label = if !input.business_name.trim().is_empty() {
            input.business_name.as_str()
        } else if !input.target.trim().is_empty() {
            input.target.as_str()
        } else {
            input.project_id.as_str()
        };
        let core_finding = if !is_empty_or_placeholder(&input.jev_summary) {
            input.jev_summary.as_str()
        } else if let Some(first_lesson) = input
            .actionable_lessons
            .iter()
            .find(|l| !is_empty_or_placeholder(l))
        {
            first_lesson.as_str()
        } else if !is_empty_or_placeholder(&input.open_leads) {
            input.open_leads.as_str()
        } else {
            "资产与攻击面排查"
        };
        let clean_title = generate_human_readable_memory_title(
            business_label,
            core_finding,
            if input.raw_title.trim().is_empty() {
                None
            } else {
                Some(input.raw_title.as_str())
            },
        );

        let safe_run = slugify_simple(&input.run_id);
        let safe_proj = slugify_simple(&input.project_id);
        let slug = format!("session-{safe_proj}-{safe_run}");

        let core_conclusion = if !is_empty_or_placeholder(&input.jev_summary) {
            format!(
                "针对 {} 完成实战排查：{}。",
                business_label.trim(),
                input.jev_summary.trim()
            )
        } else if !input.touched_assets.is_empty() {
            format!(
                "针对 {} 梳理并登记 {} 项新资产节点，未发现高危直出漏洞。",
                business_label.trim(),
                input.touched_assets.len()
            )
        } else {
            format!("针对 {} 沉淀有效攻防避坑经验。", business_label.trim())
        };

        let mut findings_lines = Vec::new();
        if !input.touched_assets.is_empty() {
            findings_lines.push(format!(
                "- 触达资产：{}",
                input.touched_assets.join("、")
            ));
        }
        if !is_empty_or_placeholder(&input.jev_summary) {
            findings_lines.push(format!("- JEV 核验：{}", input.jev_summary.trim()));
        }
        for lesson in &input.actionable_lessons {
            if !is_empty_or_placeholder(lesson) {
                findings_lines.push(format!("- 攻防教训：{}", lesson.trim()));
            }
        }
        if !is_empty_or_placeholder(&input.open_leads) {
            findings_lines.push(format!("- 后续线索：{}", input.open_leads.trim()));
        }
        let key_findings = if findings_lines.is_empty() {
            "- 本轮完成基线探测并记录资产状态。".to_string()
        } else {
            findings_lines.join("\n")
        };

        let how_to_apply = if !input.how_to_apply.trim().is_empty() {
            input.how_to_apply.trim().to_string()
        } else if !is_empty_or_placeholder(&input.open_leads) {
            format!(
                "后续同项目任务开局先核对本结论，避免重复测绘，优先跟进：{}。",
                input.open_leads.trim()
            )
        } else {
            "后续同项目任务开局优先复用本战报已确认资产与结论，聚焦未覆盖业务面。".to_string()
        };

        let body = format_three_section_memory_body(&core_conclusion, &key_findings, &how_to_apply);
        let record = self.write(SharedMemoryWriteRequest {
            slug: Some(slug.clone()),
            scope,
            project_id: Some(input.project_id.clone()),
            agent_id: Some("main".to_string()),
            kind: MemoryKind::SessionReport,
            title: clean_title.clone(),
            body: body.clone(),
            tags: vec![
                "session_report".to_string(),
                scope.as_str().to_string(),
                input.project_id.clone(),
            ],
            verdict: Some(MemoryVerdict::Confirmed),
            evidence_path: None,
            pinned: false,
            human_confirmed: true,
            strict_gate: false,
        })?;

        let mem_base = resolve_workspace_memory_dir(&input.workspace_root);
        let sessions_dir = mem_base.join("sessions");
        let _ = fs::create_dir_all(&sessions_dir);
        let mirror_path = sessions_dir.join(format!("{}.md", input.run_id));
        let mirror_md = format!(
            "---\nslug: {slug}\nkind: session_report\nscope: {}\nproject_id: {}\nrun_id: {}\ntarget: {}\ntitle: \"{}\"\ndescription: \"{}\"\nupdated_at: {}\n---\n\n# {clean_title}\n\n{body}",
            scope.as_str(),
            input.project_id,
            input.run_id,
            input.target,
            clean_title.replace('"', "\\\""),
            record.description.replace('"', "\\\""),
            Utc::now().to_rfc3339()
        );
        let _ = fs::write(&mirror_path, mirror_md);
        Ok(Some((record, mirror_path)))
    }

    /// v0.6.7+: Writes a `session_report` memory with explicit `scope` (`Project` for project
    /// conversations, `Agent` for standalone conversations) and mirrors it to
    /// `<workspace_root>/{.handler/}memory/sessions/<run_id>.md`.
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
        let input = SessionReportInput {
            scope: Some(scope),
            project_id: project_id.to_string(),
            workspace_root: workspace_root.to_path_buf(),
            run_id: run_id.to_string(),
            business_name: target.to_string(),
            target: target.to_string(),
            raw_title: title.to_string(),
            touched_assets: touched_assets.to_vec(),
            jev_findings_count: usize::from(!is_empty_or_placeholder(jev_summary)),
            jev_summary: jev_summary.to_string(),
            actionable_lessons: Vec::new(),
            open_leads: open_leads.to_string(),
            how_to_apply: String::new(),
            user_interrupted: false,
        };
        if let Some(res) = self.write_session_report_gated(&input)? {
            return Ok(res);
        }
        Err(BrainError::InvalidInput(
            "session report filtered by empty-progress hard gate".to_string(),
        ))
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
        let core_conclusion = format!(
            "已累计映射 {} 项域内资产（覆盖率 {:.1}%），JEV 确认漏洞 严重 {}/高危 {}/中危 {}/低危 {}。",
            summary.total_in_scope,
            summary.coverage_pct,
            summary.critical_count,
            summary.high_count,
            summary.medium_count,
            summary.low_count,
        );
        let key_findings = format!(
            "- 资产统计：域名 {} / 站点 {} / 接口 {} / 参数 {} / 指纹 {} / 服务 {}\n- 关键节点：\n{}\n- 已核验/待复核漏洞：\n{}",
            summary.domain_count,
            summary.site_count,
            summary.endpoint_count,
            summary.parameter_count,
            summary.fingerprint_count,
            summary.service_count,
            if asset_lines.is_empty() { "- 暂无资产节点".to_string() } else { asset_lines.join("\n") },
            if vuln_lines.is_empty() { "- 暂无已核验漏洞".to_string() } else { vuln_lines.join("\n") },
        );
        let body = format_three_section_memory_body(
            &core_conclusion,
            &key_findings,
            "新对话开局优先读取本全局资产记忆，避免重复测绘已覆盖节点，聚焦未测与高价值资产。",
        );

        let clean_title = generate_human_readable_memory_title(
            project_id,
            "全局资产态势",
            Some(&format!("{project_id} · 全局资产态势")),
        );
        let record = self.write(SharedMemoryWriteRequest {
            slug: Some(slug.clone()),
            scope: MemoryScope::Project,
            project_id: Some(project_id.to_string()),
            agent_id: Some("main".to_string()),
            kind: MemoryKind::GlobalAsset,
            title: clean_title.clone(),
            body: body.clone(),
            tags: vec!["global_asset".to_string(), project_id.to_string()],
            verdict: Some(MemoryVerdict::Confirmed),
            evidence_path: None,
            pinned: true,
            human_confirmed: true,
            strict_gate: false,
        })?;

        let memory_dir = resolve_workspace_memory_dir(workspace_root);
        let _ = fs::create_dir_all(&memory_dir);
        let mirror_path = memory_dir.join("global_assets.md");
        let mirror_md = format!(
            "---\nslug: {slug}\nkind: global_asset\nproject_id: {project_id}\ntitle: \"{}\"\ndescription: \"{}\"\npinned: true\nupdated_at: {}\n---\n\n# {clean_title}\n\n{body}",
            clean_title.replace('"', "\\\""),
            record.description.replace('"', "\\\""),
            Utc::now().to_rfc3339()
        );
        let _ = fs::write(&mirror_path, mirror_md);
        Ok((record, mirror_path))
    }

    /// v0.7.1: Startup digest for `ProjectMode::Ctf` — strictly excludes `global_assets.md` / `GlobalAsset`
    /// and any legacy `everywhere` finding records so dynamic target IPs never cross-contaminate challenges.
    pub fn build_project_startup_digest_ctf(
        &self,
        project_id: Option<&str>,
        agent_id: Option<&str>,
        max_tokens: usize,
    ) -> BrainResult<String> {
        let cap_tokens = if max_tokens == 0 {
            1200
        } else {
            max_tokens.min(1200)
        };
        let cap_chars = cap_tokens * 3;
        let header = format!("### Shared Memory Digest (CTF Isolated, <= {cap_tokens} tokens)\n");
        let records = self.list_recent(None, project_id, 60)?;

        let mut lines = Vec::new();
        let mut used_chars = header.chars().count();
        for rec in records {
            if rec.kind == MemoryKind::GlobalAsset {
                continue;
            }
            let visible = match rec.scope {
                MemoryScope::Everywhere => rec.kind != MemoryKind::Finding,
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

    /// v0.7.1 (`handler doctor --clean-memory`):
    /// Precisely purges historical contaminated memories:
    /// - Any `scope = 'everywhere'` record of `kind = 'finding'` (or `project_id IS NULL` finding)
    /// - Any memory containing empty `flag{}` / `CTF2{}` or placeholder fake flags (`example_flag_value`, `your_flag_here`)
    /// Strictly preserves valid `lesson_learned`, `user`, `feedback`, and clean project records.
    pub fn clean_contaminated_memories(&self) -> BrainResult<MemoryCleanReport> {
        let store = self.open_store()?;
        let conn = store.conn();
        let mut stmt = conn.prepare(
            "SELECT slug, scope, project_id, agent_id, kind, title, file_path, tags_json, verdict, evidence_path, pinned, strength, access_count, updated_at, last_accessed_at, COALESCE(description, '')
             FROM shared_memories",
        )?;
        let records: Vec<SharedMemoryRecord> = stmt
            .query_map([], row_to_record)?
            .flatten()
            .collect();
        drop(stmt);
        drop(store);

        let mut report = MemoryCleanReport::default();
        for rec in &records {
            let body = fs::read_to_string(&rec.file_path).unwrap_or_default();
            let is_everywhere_finding = (rec.scope == MemoryScope::Everywhere
                && (rec.kind == MemoryKind::Finding
                    || contains_flag_token_or_empty_flag(&rec.title)
                    || contains_flag_token_or_empty_flag(&body)))
                || (rec.kind == MemoryKind::Finding
                    && rec.project_id.as_deref().map(str::trim).unwrap_or("").is_empty());
            let is_empty_or_fake_flag = (contains_empty_or_placeholder_flag(&rec.title)
                || contains_empty_or_placeholder_flag(&body))
                && handler_core::FlagSourceGuard::extract_valid_flag(&body).is_none()
                && handler_core::FlagSourceGuard::extract_valid_flag(&rec.title).is_none();

            if is_everywhere_finding {
                if self.delete(&rec.slug).unwrap_or(false) {
                    report.removed_everywhere_findings += 1;
                    report.removed_slugs.push(rec.slug.clone());
                }
            } else if is_empty_or_fake_flag && rec.kind != MemoryKind::LessonLearned {
                if self.delete(&rec.slug).unwrap_or(false) {
                    report.removed_empty_or_fake_flags += 1;
                    report.removed_slugs.push(rec.slug.clone());
                }
            } else if rec.kind == MemoryKind::LessonLearned {
                report.preserved_lessons += 1;
            }
        }
        report.total_remaining = self.total_records();
        Ok(report)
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

/// Status report returned by `test_and_sync_embeddings` for live UI feedback.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbeddingSyncReport {
    pub connected: bool,
    pub enabled: bool,
    pub model: String,
    pub dim: usize,
    pub indexed: usize,
    pub skipped: usize,
    pub total: usize,
    pub latency_ms: u64,
    pub error: Option<String>,
}

impl SharedMemoryEngine {
    /// Verifies connectivity to the configured `/v1/embeddings` endpoint and backfills
    /// missing vectors for all existing `shared_memories` rows so RRF hybrid search works immediately.
    pub async fn test_and_sync_embeddings(
        &self,
        override_cfg: Option<&EmbeddingConfig>,
    ) -> EmbeddingSyncReport {
        let cfg = override_cfg
            .cloned()
            .unwrap_or_else(|| self.load_embedding_config());
        let started = std::time::Instant::now();
        if cfg.base_url.trim().is_empty() || cfg.model.trim().is_empty() {
            return EmbeddingSyncReport {
                connected: false,
                enabled: cfg.enabled,
                model: cfg.model,
                dim: 0,
                indexed: 0,
                skipped: 0,
                total: 0,
                latency_ms: 0,
                error: Some("请先填写 Base URL 和 Embedding Model 名称".to_string()),
            };
        }
        let probe = match fetch_openai_embedding(&cfg, "Handler Shared Memory semantic search probe").await {
            Ok(v) if !v.is_empty() => v,
            Ok(_) => {
                return EmbeddingSyncReport {
                    connected: false,
                    enabled: cfg.enabled,
                    model: cfg.model,
                    dim: 0,
                    indexed: 0,
                    skipped: 0,
                    total: 0,
                    latency_ms: started.elapsed().as_millis() as u64,
                    error: Some("Embedding 接口返回了空向量".to_string()),
                };
            }
            Err(e) => {
                return EmbeddingSyncReport {
                    connected: false,
                    enabled: cfg.enabled,
                    model: cfg.model,
                    dim: 0,
                    indexed: 0,
                    skipped: 0,
                    total: 0,
                    latency_ms: started.elapsed().as_millis() as u64,
                    error: Some(e.to_string()),
                };
            }
        };
        let dim = probe.len();

        // Collect all memories & check which already have embeddings for this model
        let items: Vec<(String, String, String, bool)> = {
            let Ok(store) = self.open_store() else {
                return EmbeddingSyncReport {
                    connected: true,
                    enabled: cfg.enabled,
                    model: cfg.model,
                    dim,
                    indexed: 0,
                    skipped: 0,
                    total: 0,
                    latency_ms: started.elapsed().as_millis() as u64,
                    error: Some("无法打开共享记忆数据库".to_string()),
                };
            };
            let conn = store.conn();
            let mut existing_models: std::collections::HashMap<String, String> =
                std::collections::HashMap::new();
            if let Ok(mut stmt) = conn.prepare("SELECT slug, model FROM shared_memory_embeddings") {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                }) {
                    for (s, m) in rows.flatten() {
                        existing_models.insert(s, m);
                    }
                }
            }
            let mut list = Vec::new();
            if let Ok(mut stmt) =
                conn.prepare("SELECT slug, title, file_path FROM shared_memories ORDER BY updated_at DESC LIMIT 200")
            {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                }) {
                    for (slug, title, fp) in rows.flatten() {
                        let has_same_model = existing_models
                            .get(&slug)
                            .map(|m| m == &cfg.model)
                            .unwrap_or(false);
                        list.push((slug, title, fp, has_same_model));
                    }
                }
            }
            list
        };

        let total = items.len();
        let mut indexed = 0usize;
        let mut skipped = 0usize;
        let mut last_err: Option<String> = None;

        for (slug, title, file_path, has_same) in items {
            if has_same {
                skipped += 1;
                continue;
            }
            let body = fs::read_to_string(&file_path).unwrap_or_default();
            let clean_body = strip_frontmatter(&body);
            let combined: String = format!("{title}\n{clean_body}").chars().take(4000).collect();
            match fetch_openai_embedding(&cfg, &combined).await {
                Ok(vec) if !vec.is_empty() => {
                    if self.store_embedding(&slug, &cfg.model, &vec).is_ok() {
                        indexed += 1;
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    last_err = Some(e.to_string());
                    break;
                }
            }
        }

        EmbeddingSyncReport {
            connected: true,
            enabled: cfg.enabled,
            model: cfg.model,
            dim,
            indexed,
            skipped,
            total,
            latency_ms: started.elapsed().as_millis() as u64,
            error: last_err,
        }
    }
}

async fn fetch_openai_embedding(cfg: &EmbeddingConfig, input: &str) -> BrainResult<Vec<f32>> {
    let url = format!("{}/embeddings", cfg.base_url.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| BrainError::InvalidInput(e.to_string()))?;
    let mut req = client.post(&url).json(&serde_json::json!({
        "model": cfg.model,
        "input": input,
    }));
    if !cfg.api_key.trim().is_empty() {
        req = req.bearer_auth(cfg.api_key.trim());
    }
    let resp = req
        .send()
        .await
        .map_err(|e| BrainError::InvalidInput(format!("请求 {url} 失败: {e}")))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| BrainError::InvalidInput(e.to_string()))?;
    if !status.is_success() {
        let preview: String = text.chars().take(240).collect();
        return Err(BrainError::InvalidInput(format!(
            "Embedding 接口返回 HTTP {}: {}",
            status.as_u16(),
            preview
        )));
    }
    let val: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| BrainError::InvalidInput(format!("解析 /v1/embeddings JSON 失败: {e}")))?;
    let arr = val["data"][0]["embedding"]
        .as_array()
        .ok_or_else(|| {
            let preview: String = text.chars().take(200).collect();
            BrainError::InvalidInput(format!("响应缺少 data[0].embedding 字段: {preview}"))
        })?;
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

fn resolve_workspace_memory_dir(workspace_root: &Path) -> PathBuf {
    let hidden = workspace_root.join(".handler");
    if hidden.is_dir() {
        hidden.join("memory")
    } else {
        workspace_root.join("memory")
    }
}

fn ensure_shared_memory_v068_columns(conn: &rusqlite::Connection) {
    let _ = conn.execute(
        "ALTER TABLE shared_memories ADD COLUMN description TEXT NOT NULL DEFAULT ''",
        [],
    );
}

#[allow(clippy::too_many_arguments)]
fn render_memory_markdown(
    slug: &str,
    scope: MemoryScope,
    project_id: Option<&str>,
    agent_id: Option<&str>,
    kind: MemoryKind,
    title: &str,
    description: &str,
    tags: &[String],
    verdict: Option<MemoryVerdict>,
    evidence_path: Option<&str>,
    pinned: bool,
    updated_at: i64,
    body: &str,
) -> String {
    let mut fm = format!(
        "---\nslug: {slug}\nscope: {}\nkind: {}\ntitle: \"{}\"\ndescription: \"{}\"\n",
        scope.as_str(),
        kind.as_str(),
        title.replace('"', "\\\""),
        description.replace('"', "\\\"")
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
    let description: String = row.get::<_, Option<String>>(15).unwrap_or(None).unwrap_or_default();
    Ok(SharedMemoryRecord {
        slug: row.get(0)?,
        scope: MemoryScope::parse(&scope_raw).unwrap_or(MemoryScope::Agent),
        project_id: row.get(2)?,
        agent_id: row.get(3)?,
        kind: MemoryKind::parse(&kind_raw).unwrap_or(MemoryKind::Project),
        title: row.get(5)?,
        description,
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

#[cfg(test)]
mod quality_gate_tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn memory_title_generator_forbids_run_ids_and_hashes() {
        let dirty = "session-bili-run_8a9f12bc34d0 翻译站点接口越权排查";
        assert!(has_forbidden_memory_title_noise(dirty));
        let clean = generate_human_readable_memory_title("B站SRC", "翻译站点接口越权排查", Some(dirty));
        assert!(!has_forbidden_memory_title_noise(&clean), "still noisy: {clean}");
        assert!(clean.contains("B站SRC") && clean.contains("翻译站点接口越权排查"));
    }

    #[test]
    fn empty_progress_filter_silently_skips_user_interrupted_empty_runs() {
        let dir = tempdir().unwrap();
        let engine = SharedMemoryEngine::open(
            dir.path().join("mem"),
            dir.path().join("handler.db"),
        )
        .unwrap();

        let empty_interrupted = SessionReportInput {
            scope: Some(MemoryScope::Project),
            project_id: "bilisrc".to_string(),
            workspace_root: dir.path().to_path_buf(),
            run_id: "run_ab12cd34ef56".to_string(),
            business_name: "B站SRC".to_string(),
            target: "https://api.bilibili.com".to_string(),
            raw_title: "任务已由用户手动中断（已完整保留 30 项步骤）".to_string(),
            touched_assets: vec![],
            jev_findings_count: 0,
            jev_summary: "任务已由用户手动中断".to_string(),
            actionable_lessons: vec![],
            open_leads: "无".to_string(),
            how_to_apply: String::new(),
            user_interrupted: true,
        };
        assert!(should_skip_empty_session_report(&empty_interrupted));
        let skipped = engine.write_session_report_gated(&empty_interrupted).unwrap();
        assert!(skipped.is_none());
        assert_eq!(engine.total_records(), 0);

        // Non-empty valid session -> creates clean 3-section memory with <=40-char single-line description
        fs::create_dir_all(dir.path().join(".handler")).unwrap();
        let valid_run = SessionReportInput {
            scope: Some(MemoryScope::Project),
            project_id: "bilisrc".to_string(),
            workspace_root: dir.path().to_path_buf(),
            run_id: "run_99887766aabb".to_string(),
            business_name: "B站SRC".to_string(),
            target: "https://translate.bilibili.com".to_string(),
            raw_title: "session-bili-run_99887766aabb 翻译站点接口越权排查".to_string(),
            touched_assets: vec!["translate.bilibili.com".to_string()],
            jev_findings_count: 1,
            jev_summary: "确认高危水平越权 1 项".to_string(),
            actionable_lessons: vec!["跳过静态 CDN 域名聚焦鉴权 API".to_string()],
            open_leads: "继续排查批量导出接口".to_string(),
            how_to_apply: String::new(),
            user_interrupted: false,
        };
        let (rec, mirror) = engine
            .write_session_report_gated(&valid_run)
            .unwrap()
            .expect("valid session should produce report");
        assert!(!has_forbidden_memory_title_noise(&rec.title));
        assert!(!rec.description.is_empty());
        assert!(!rec.description.contains('\n'));
        assert!(rec.description.chars().count() <= MEMORY_DESCRIPTION_MAX_CHARS);
        assert!(mirror.starts_with(dir.path().join(".handler").join("memory")));

        match engine.read(&rec.slug).unwrap() {
            MemoryReadStatus::Ok { body, record } => {
                assert!(validate_three_section_memory_body(&body), "body missing 3 sections:\n{body}");
                assert_eq!(record.description, rec.description);
            }
            other => panic!("unexpected read status: {other:?}"),
        }

        // Update via MemoryEditorModal CRUD API
        let updated = engine
            .update_item(SharedMemoryUpdateRequest {
                slug: rec.slug.clone(),
                title: "B站SRC · 翻译接口越权复盘".to_string(),
                kind: MemoryKind::LessonLearned,
                description: "已确认水平越权，聚焦鉴权接口".to_string(),
                content: format_three_section_memory_body("确认越权", "- 证据 A", "复核导出接口"),
                pinned: true,
                project_id: Some("bilisrc".to_string()),
                scope: Some(MemoryScope::Project),
            })
            .unwrap();
        assert!(updated.pinned);
        assert_eq!(updated.kind, MemoryKind::LessonLearned);
        assert_eq!(updated.description, "已确认水平越权，聚焦鉴权接口");
    }
}

