use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::assets::ProjectMode;
use crate::config::{expand_tilde, is_wsl_unc_path};
use crate::error::{CoreError, CoreResult};

const HANDLER_INTERNAL_DIR: &str = ".handler";
const WORKSPACE_TOML: &str = "workspace.toml";
const PROJECT_META_JSON: &str = "project_meta.json";
const AGENTS_MD_FILE: &str = "AGENTS.md";
const POLICY_JSON_FILE: &str = "policy.json";
const GRAPH_DIR: &str = "graph";
const GRAPH_DB_FILE: &str = "handler.db";
const ARTIFACTS_DIR: &str = "artifacts";
const BLOBS_DIR: &str = "blobs";
const SCRATCH_DIR: &str = "scratch";
const REPORTS_DIR: &str = "reports";
const ASSETS_DIR: &str = "assets";
const TRAFFIC_DIR: &str = "traffic";
const RUNS_DIR: &str = "runs";
const MEMORY_DIR: &str = "memory";
const MEMORY_SESSIONS_DIR: &str = "sessions";
const UPLOADS_DIR: &str = "uploads";
const SCOPE_MD_FILE: &str = "scope.md";
const CHALLENGES_DIR: &str = "challenges";
const ATTACHMENTS_DIR: &str = "attachments";
const WORK_DIR: &str = "work";
const WRITEUPS_DIR: &str = "writeups";
const CTF_LEDGER_JSON: &str = "ctf_ledger.json";
const CTF_SUBMISSIONS_JSONL: &str = "submissions.jsonl";

/// Current workspace layout version tag (`v0.9.0`).
pub const CURRENT_LAYOUT_VERSION: &str = "v0.9.0";

/// Canonical 7 CTF categories (including dedicated `ai` security track).
pub const CTF_STANDARD_CATEGORIES: [&str; 7] = [
    "web", "pwn", "reverse", "crypto", "misc", "ai", "other",
];

/// Returns `true` if `name` represents a Windows NTFS Alternate Data Stream artifact
/// such as `file.pptx:WPSSyncID` or `archive.zip:Zone.Identifier`.
pub fn is_ntfs_ads_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    let bytes = trimmed.as_bytes();
    // Ignore Windows drive-letter prefix like `C:\...` when checking bare names or paths.
    let scan_from = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        2
    } else {
        0
    };
    let tail = &trimmed[scan_from..];
    // Handle both literal `:` and WSL DrvFs / Windows mangled `?` or U+F03A before Zone.Identifier
    let tail_low = tail.to_ascii_lowercase();
    if tail_low.ends_with("zone.identifier")
        || tail_low.contains(":zone.identifier")
        || tail_low.contains("?zone.identifier")
        || tail_low.contains("\u{f03a}zone.identifier")
    {
        return true;
    }
    if let Some(colon_idx) = tail.find([':', '\u{f03a}']) {
        let stream = &tail[colon_idx + 1..];
        let low = stream.to_ascii_lowercase();
        if low.contains("zone.identifier")
            || low.contains("wpssyncid")
            || low.contains("$data")
            || low.contains("encryptable")
            || (!stream.is_empty() && !stream.contains('/') && !stream.contains('\\'))
        {
            return true;
        }
    }
    false
}

/// Strips any trailing Windows NTFS Alternate Data Stream suffix (`:WPSSyncID`, `:Zone.Identifier`, `?Zone.Identifier`, etc.).
pub fn strip_ntfs_ads_suffix(name: &str) -> &str {
    let trimmed = name.trim();
    let bytes = trimmed.as_bytes();
    let scan_from = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        2
    } else {
        0
    };
    let tail = &trimmed[scan_from..];
    for sep in [':', '\u{f03a}'] {
        if let Some(rel_idx) = tail.find(sep) {
            let cut = scan_from + rel_idx;
            let head = trimmed[..cut].trim();
            if !head.is_empty() {
                return head;
            }
        }
    }
    if let Some(q_idx) = tail.to_ascii_lowercase().find("?zone.identifier") {
        let cut = scan_from + q_idx;
        let head = trimmed[..cut].trim();
        if !head.is_empty() {
            return head;
        }
    }
    trimmed
}

/// Maps any raw CTF challenge category string to one of the 7 standard folders:
/// `web`, `pwn`, `reverse`, `crypto`, `misc`, `ai`, `other`.
pub fn normalize_ctf_category(raw: &str) -> &'static str {
    let low = raw.trim().to_ascii_lowercase();
    match low.as_str() {
        "web" | "http" | "api" | "websec" => "web",
        "pwn" | "binary" | "binexp" | "exploit" | "kernel" => "pwn",
        "reverse" | "re" | "rev" | "firmware" | "mcu" | "iot" => "reverse",
        "crypto" | "cryptography" | "math" => "crypto",
        "misc" | "stego" | "osint" | "ppc" => "misc",
        "ai" | "llm" | "ml" | "agent" | "prompt" | "ai-security" | "ai_security" => "ai",
        "other" | "forensics" | "mobile" | "android" | "ios" | "cloud" | "blockchain"
        | "取证" | "其他" => "other",
        _ => {
            if low.contains("web") {
                "web"
            } else if low.contains("pwn") {
                "pwn"
            } else if low.contains("rev") || low.contains("firmware") || low.contains("逆向") {
                "reverse"
            } else if low.contains("crypt") || low.contains("密码") {
                "crypto"
            } else if low.contains("ai") || low.contains("llm") || low.contains("prompt") {
                "ai"
            } else if low.contains("misc") || low.contains("杂项") {
                "misc"
            } else {
                "other"
            }
        }
    }
}

/// Project directory layout version (`v0.6.7` legacy vs `v0.6.8` minimal 4-dir + `.handler/`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceLayout {
    LegacyV067,
    MinimalV068,
}

/// Summary of migrating a legacy `v0.6.7` project workspace to the `v0.6.8` minimal layout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceMigrationReport {
    pub migrated: bool,
    pub moved_entries: Vec<String>,
    pub skipped_entries: Vec<String>,
    pub layout: WorkspaceLayout,
}

/// Per-project configuration stored at `<workspace>/.handler/workspace.toml` (v0.6.8)
/// or `<workspace>/workspace.toml` (legacy v0.6.7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceConfig {
    pub project_slug: String,
    pub created_at: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub source_dir: Option<String>,
    #[serde(default)]
    pub default_host: Option<String>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub sort_order: i64,
    #[serde(default)]
    pub is_standalone: bool,
    #[serde(default)]
    pub project_mode: ProjectMode,
    #[serde(default)]
    pub target_scope: Vec<String>,
    #[serde(default = "default_agent_group")]
    pub agent_group: String,
    #[serde(default)]
    pub enabled_mcp_servers: Vec<String>,
    #[serde(default)]
    pub enabled_skills: Vec<String>,
}

fn default_agent_group() -> String {
    "offline_solo".to_string()
}

impl WorkspaceConfig {
    pub fn new(project_slug: impl Into<String>) -> Self {
        Self {
            project_slug: project_slug.into(),
            created_at: Utc::now().to_rfc3339(),
            display_name: None,
            source_dir: None,
            default_host: None,
            hidden: false,
            sort_order: 0,
            is_standalone: false,
            project_mode: ProjectMode::Pentest,
            target_scope: Vec::new(),
            agent_group: default_agent_group(),
            enabled_mcp_servers: Vec::new(),
            enabled_skills: Vec::new(),
        }
    }

    pub fn effective_display_name(&self) -> &str {
        self.display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.project_slug)
    }
}

/// Isolated project workspace.
///
/// New projects (`v0.6.8`) create ONLY 4 visible business directories (`assets/`, `reports/`,
/// `uploads/`, `runs/`) + `scope.md` (+ optional `policy.json`) and keep all internal metadata
/// (`handler.db`, `project_meta.json`, `workspace.toml`, `AGENTS.md`, `memory/`, `scratch/`)
/// inside `.handler/`. Existing `v0.6.7` workspaces open transparently without breaking paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    root: PathBuf,
    config: WorkspaceConfig,
    layout: WorkspaceLayout,
}

impl Workspace {
    /// Returns the default workspace root (`~/.handler/workspaces`).
    pub fn default_workspaces_root() -> PathBuf {
        expand_tilde("~/.handler/workspaces")
    }

    /// Returns `true` if `dir` contains either a `v0.6.8` (`.handler/workspace.toml`)
    /// or legacy `v0.6.7` (`workspace.toml`) workspace config file.
    pub fn is_workspace_dir(dir: &Path) -> bool {
        Self::find_config_path(dir).is_some()
    }

    /// Locates the `workspace.toml` file for `dir`, preferring `.handler/workspace.toml` (`v0.6.8`)
    /// and falling back to root `workspace.toml` (`v0.6.7`).
    pub fn find_config_path(dir: &Path) -> Option<PathBuf> {
        let v068 = dir.join(HANDLER_INTERNAL_DIR).join(WORKSPACE_TOML);
        if v068.is_file() {
            return Some(v068);
        }
        let legacy = dir.join(WORKSPACE_TOML);
        if legacy.is_file() {
            return Some(legacy);
        }
        None
    }

    /// Validates that a project slug is non-empty and safe as a single directory component.
    pub fn validate_slug(slug: &str) -> CoreResult<()> {
        if slug.is_empty()
            || slug == "."
            || slug == ".."
            || !slug
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(CoreError::InvalidProjectSlug(slug.to_string()));
        }
        Ok(())
    }

    /// Converts an arbitrary project name (including Chinese/Unicode) into a safe directory slug.
    pub fn slugify_project_name(raw: &str) -> String {
        let mut slug = String::new();
        let mut prev_hyphen = false;
        for ch in raw.trim().chars() {
            if ch.is_ascii_alphanumeric() {
                slug.push(ch.to_ascii_lowercase());
                prev_hyphen = false;
            } else if (ch == '-' || ch == '_' || ch.is_whitespace())
                && !prev_hyphen
                && !slug.is_empty()
            {
                slug.push(if ch == '_' { '_' } else { '-' });
                prev_hyphen = true;
            }
        }
        let trimmed = slug.trim_matches(|c| c == '-' || c == '_').to_string();
        if trimmed.is_empty() {
            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
            for b in raw.as_bytes() {
                hash ^= u64::from(*b);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
            format!("proj-{:08x}", (hash & 0xffff_ffff) as u32)
        } else if trimmed.len() > 48 {
            trimmed[..48]
                .trim_end_matches(|c| c == '-' || c == '_')
                .to_string()
        } else {
            trimmed
        }
    }

    /// Derives a concise, filesystem-safe folder name representing the main purpose of a conversation
    /// (preserving Chinese/Unicode letters and ASCII alphanumerics, capped at 36 chars).
    pub fn derive_conversation_folder_name(raw_prompt: &str) -> String {
        let mut s = raw_prompt.trim().to_string();
        if s.starts_with("bash:") {
            s = s["bash:".len()..].trim().to_string();
        } else if let Some(rest) = s.strip_prefix('!') {
            s = rest.trim().to_string();
        } else if s.starts_with('/') {
            if let Some(idx) = s.find(char::is_whitespace) {
                let after = s[idx..].trim();
                if !after.is_empty() {
                    s = after.to_string();
                } else {
                    s = s[1..].to_string();
                }
            } else {
                s = s[1..].to_string();
            }
        }
        s = s
            .replace("https://", "")
            .replace("http://", "")
            .trim()
            .to_string();

        for prefix in [
            "请帮我",
            "帮我",
            "请问",
            "能不能",
            "麻烦",
            "please ",
            "help me ",
            "can you ",
        ] {
            if s.to_ascii_lowercase().starts_with(prefix) {
                s = s[prefix.len()..].trim().to_string();
                break;
            }
        }

        let mut cleaned = String::new();
        let mut prev_hyphen = false;
        for ch in s.chars() {
            let forbidden = matches!(
                ch,
                '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\n' | '\r' | '\t'
            );
            if !forbidden && (ch.is_alphanumeric() || ch == '_' || ch == '-') {
                if ch == '-' {
                    if !prev_hyphen && !cleaned.is_empty() {
                        cleaned.push('-');
                        prev_hyphen = true;
                    }
                } else {
                    cleaned.push(ch);
                    prev_hyphen = false;
                }
            } else if !prev_hyphen && !cleaned.is_empty() {
                cleaned.push('-');
                prev_hyphen = true;
            }
            if cleaned.chars().count() >= 36 {
                break;
            }
        }
        let result = cleaned
            .trim_matches(|c| c == '-' || c == '_' || c == '.')
            .to_string();
        if result.is_empty() {
            "conversation".to_string()
        } else {
            result
        }
    }

    /// Creates an isolated per-conversation folder under `base_dir` using the `v0.6.8` minimal layout.
    pub fn init_conversation_folder(
        base_dir: &Path,
        purpose_title: &str,
        default_host: Option<String>,
    ) -> CoreResult<Self> {
        fs::create_dir_all(base_dir).map_err(|source| CoreError::Io {
            path: base_dir.to_path_buf(),
            source,
        })?;
        let base_folder = Self::derive_conversation_folder_name(purpose_title);
        let mut candidate = base_folder.clone();
        let mut suffix = 2usize;
        while base_dir.join(&candidate).exists() {
            candidate = format!("{base_folder}-{suffix}");
            suffix += 1;
        }

        let root = base_dir.join(&candidate);
        let mut config = WorkspaceConfig::new(Self::slugify_project_name(&candidate));
        let clean_title = purpose_title.trim();
        config.display_name = Some(if clean_title.is_empty() {
            candidate.clone()
        } else {
            clean_title.chars().take(60).collect()
        });
        config.default_host = default_host;

        Self::create_minimal_v068_at(root, config)
    }

    /// Initializes a new isolated workspace directory under `workspaces_root/<project_slug>`
    /// using the `v0.6.8` minimal layout (4 business dirs + `.handler/`).
    pub fn init(workspaces_root: &Path, project_slug: &str) -> CoreResult<Self> {
        Self::validate_slug(project_slug)?;

        let root = workspaces_root.join(project_slug);
        if Self::is_workspace_dir(&root) {
            return Err(CoreError::WorkspaceAlreadyExists(root));
        }

        let config = WorkspaceConfig::new(project_slug);
        Self::create_minimal_v068_at(root, config)
    }

    /// Opens an existing workspace at `root` or initializes `root` directly in place
    /// (never appends `<slug>/<slug>`). Safe to call repeatedly across restarts.
    pub fn init_at_dir(root: &Path, display_name: &str) -> CoreResult<Self> {
        if Self::is_workspace_dir(root) {
            return Self::open(root);
        }
        let trimmed = display_name.trim();
        let slug = if !trimmed.is_empty() && Self::validate_slug(trimmed).is_ok() {
            trimmed.to_string()
        } else {
            let fallback = if trimmed.is_empty() { "project" } else { trimmed };
            Self::slugify_project_name(fallback)
        };
        let mut config = WorkspaceConfig::new(&slug);
        if !trimmed.is_empty() && trimmed != slug {
            config.display_name = Some(trimmed.to_string());
        }
        Self::create_minimal_v068_at(root.to_path_buf(), config)
    }

    fn create_minimal_v068_at(root: PathBuf, config: WorkspaceConfig) -> CoreResult<Self> {
        let handler_dir = root.join(HANDLER_INTERNAL_DIR);
        let mut dirs: Vec<PathBuf> = if config.project_mode == ProjectMode::Ctf {
            // v0.7.1 CTF one-challenge-one-folder directory layout (`challenges/` + hidden `.handler/`)
            vec![
                root.join(CHALLENGES_DIR),
                handler_dir.join(RUNS_DIR),
            ]
        } else {
            // v0.7.1 SRC / Pentest / Audit minimal 4-dir business layout
            vec![
                root.join(ASSETS_DIR),
                root.join(ASSETS_DIR).join(TRAFFIC_DIR),
                root.join(REPORTS_DIR),
                root.join(UPLOADS_DIR),
                root.join(RUNS_DIR),
            ]
        };
        dirs.extend([
            // Internal hidden metadata directories under `.handler/`
            handler_dir.clone(),
            handler_dir.join(MEMORY_DIR),
            handler_dir.join(MEMORY_DIR).join(MEMORY_SESSIONS_DIR),
            handler_dir.join(SCRATCH_DIR),
        ]);
        for dir in dirs {
            fs::create_dir_all(&dir).map_err(|source| CoreError::Io { path: dir, source })?;
        }

        let cfg_path = handler_dir.join(WORKSPACE_TOML);
        let serialized = toml::to_string_pretty(&config)?;
        fs::write(&cfg_path, serialized).map_err(|source| CoreError::Io {
            path: cfg_path,
            source,
        })?;

        let meta_path = handler_dir.join(PROJECT_META_JSON);
        if !meta_path.exists() {
            let meta = serde_json::json!({
                "layout_version": CURRENT_LAYOUT_VERSION,
                "project_slug": config.project_slug,
                "display_name": config.effective_display_name(),
                "project_mode": config.project_mode.as_str(),
                "created_at": config.created_at,
            });
            let _ = fs::write(
                &meta_path,
                serde_json::to_string_pretty(&meta).unwrap_or_else(|_| "{}".to_string()),
            );
        }

        // Defense in depth: `create_minimal_v068_at` is only called when initializing a brand-new
        // workspace. Wipe any orphaned Windows-side WSL `db_cache/<hash>/` left over from a
        // previously deleted project at the same path so stale runs/assets can never resurrect.
        if let Some(cache_dir) = Self::wsl_db_cache_dir_for_root(&root) {
            if cache_dir.exists() {
                let _ = fs::remove_dir_all(&cache_dir);
            }
        }

        let ws = Self {
            root,
            config,
            layout: WorkspaceLayout::MinimalV068,
        };
        if let Some(parent) = ws.graph_db_path().parent() {
            let _ = fs::create_dir_all(parent);
        }
        Ok(ws)
    }

    /// Initializes a new project workspace supporting human display names (including Chinese),
    /// auto-disambiguated slugs, optional bound `source_dir`, and `default_host`.
    pub fn init_with_options(
        workspaces_root: &Path,
        display_name: &str,
        source_dir: Option<String>,
        default_host: Option<String>,
    ) -> CoreResult<Self> {
        Self::init_with_mode(
            workspaces_root,
            display_name,
            source_dir,
            default_host,
            ProjectMode::Pentest,
        )
    }

    /// Initializes a new project workspace with an explicit `ProjectMode` (`src`/`pentest`/`ctf`/`audit`).
    pub fn init_with_mode(
        workspaces_root: &Path,
        display_name: &str,
        source_dir: Option<String>,
        default_host: Option<String>,
        project_mode: ProjectMode,
    ) -> CoreResult<Self> {
        let trimmed_name = display_name.trim();
        if trimmed_name.is_empty() {
            return Err(CoreError::InvalidProjectSlug(display_name.to_string()));
        }
        let base_slug = if Self::validate_slug(trimmed_name).is_ok() {
            trimmed_name.to_string()
        } else {
            Self::slugify_project_name(trimmed_name)
        };

        let mut candidate_slug = base_slug.clone();
        let mut suffix = 2usize;
        while Self::is_workspace_dir(&workspaces_root.join(&candidate_slug)) {
            candidate_slug = format!("{base_slug}-{suffix}");
            suffix += 1;
        }

        Self::validate_slug(&candidate_slug)?;
        let root = workspaces_root.join(&candidate_slug);
        if Self::is_workspace_dir(&root) {
            return Err(CoreError::WorkspaceAlreadyExists(root));
        }
        let mut config = WorkspaceConfig::new(&candidate_slug);
        config.display_name = Some(trimmed_name.to_string());
        config.source_dir = source_dir
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        config.default_host = default_host
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        config.hidden = false;
        config.project_mode = project_mode;

        let mut ws = Self::create_minimal_v068_at(root, config)?;
        ws.set_project_mode(project_mode)?;
        Ok(ws)
    }

    /// Updates project mode (`src`/`pentest`/`ctf`/`audit`), persists `workspace.toml`,
    /// and initializes mode-specific scaffolding (CTF `challenges/attachments/work/writeups`,
    /// or SRC/Pentest `assets/reports/uploads/runs` + `scope.md`) without overwriting user files.
    pub fn set_project_mode(&mut self, mode: ProjectMode) -> CoreResult<()> {
        self.config.project_mode = mode;
        self.persist_config()?;
        if !self.config.is_standalone {
            if mode == ProjectMode::Ctf {
                for dir in [
                    self.root.join(CHALLENGES_DIR),
                    self.root.join(ATTACHMENTS_DIR),
                    self.root.join(WORK_DIR),
                    self.root.join(WRITEUPS_DIR),
                    self.memory_dir(),
                    self.memory_sessions_dir(),
                ] {
                    if !dir.exists() {
                        let _ = fs::create_dir_all(&dir);
                    }
                }
                // Prune empty SRC-only folders if this workspace was switched into CTF mode cleanly
                for empty_src in [
                    self.root.join(ASSETS_DIR).join(TRAFFIC_DIR),
                    self.root.join(ASSETS_DIR),
                    self.root.join(REPORTS_DIR),
                    self.root.join(UPLOADS_DIR),
                    self.root.join(RUNS_DIR),
                ] {
                    let _ = remove_dir_if_empty(&empty_src);
                }
            } else {
                for dir in [
                    self.assets_dir(),
                    self.traffic_dir(),
                    self.runs_dir(),
                    self.memory_dir(),
                    self.memory_sessions_dir(),
                    self.reports_dir(),
                    self.uploads_dir(),
                ] {
                    if !dir.exists() {
                        let _ = fs::create_dir_all(&dir);
                    }
                }
                if matches!(mode, ProjectMode::Src | ProjectMode::Audit) {
                    let scope_path = self.scope_md_path();
                    if !scope_path.exists() {
                        let template = mode.default_scope_template(self.config.effective_display_name());
                        let _ = fs::write(&scope_path, template);
                    }
                }
            }
        }
        Ok(())
    }

    /// Updates mutable project lifecycle fields and persists `workspace.toml`.
    pub fn update_metadata(
        &mut self,
        display_name: Option<String>,
        source_dir: Option<String>,
        default_host: Option<String>,
        hidden: Option<bool>,
    ) -> CoreResult<()> {
        if let Some(name) = display_name {
            let trimmed = name.trim().to_string();
            self.config.display_name = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        if let Some(src) = source_dir {
            let trimmed = src.trim().to_string();
            self.config.source_dir = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        if let Some(host) = default_host {
            let trimmed = host.trim().to_string();
            self.config.default_host = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            };
        }
        if let Some(h) = hidden {
            self.config.hidden = h;
        }
        self.persist_config()
    }

    /// Updates persisted sidebar ordering (`sort_order`) in `workspace.toml`.
    pub fn set_sort_order(&mut self, sort_order: i64) -> CoreResult<()> {
        self.config.sort_order = sort_order;
        self.persist_config()
    }

    /// Marks whether this workspace belongs to a standalone sidebar session (not an explicit project).
    pub fn set_standalone(&mut self, standalone: bool) -> CoreResult<()> {
        self.config.is_standalone = standalone;
        self.persist_config()
    }

    fn persist_config(&self) -> CoreResult<()> {
        let cfg_path = self.config_path();
        if let Some(parent) = cfg_path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
        }
        let serialized = toml::to_string_pretty(&self.config)?;
        fs::write(&cfg_path, serialized).map_err(|source| CoreError::Io {
            path: cfg_path,
            source,
        })?;
        Ok(())
    }

    /// Opens an existing workspace directory (both `v0.6.8` minimal and `v0.6.7` legacy layouts)
    /// and ensures required subdirectories exist without polluting the root of `v0.6.8` workspaces.
    pub fn open(workspace_dir: &Path) -> CoreResult<Self> {
        let v068_cfg = workspace_dir.join(HANDLER_INTERNAL_DIR).join(WORKSPACE_TOML);
        let legacy_cfg = workspace_dir.join(WORKSPACE_TOML);

        let (cfg_path, layout) = if v068_cfg.is_file() {
            (v068_cfg, WorkspaceLayout::MinimalV068)
        } else if legacy_cfg.is_file() {
            (legacy_cfg, WorkspaceLayout::LegacyV067)
        } else {
            return Err(CoreError::WorkspaceNotFound(workspace_dir.to_path_buf()));
        };

        let raw = fs::read_to_string(&cfg_path).map_err(|source| CoreError::Io {
            path: cfg_path,
            source,
        })?;
        let config: WorkspaceConfig = toml::from_str(&raw)?;

        let ws = Self {
            root: workspace_dir.to_path_buf(),
            config,
            layout,
        };

        let mut dirs = match layout {
            WorkspaceLayout::MinimalV068 => {
                if ws.config.project_mode == ProjectMode::Ctf {
                    vec![
                        ws.challenges_dir(),
                        ws.handler_dir(),
                        ws.runs_dir(),
                        ws.memory_sessions_dir(),
                        ws.scratch_dir(),
                    ]
                } else {
                    vec![
                        ws.assets_dir(),
                        ws.reports_dir(),
                        ws.uploads_dir(),
                        ws.runs_dir(),
                        ws.handler_dir(),
                        ws.memory_sessions_dir(),
                        ws.scratch_dir(),
                    ]
                }
            }
            WorkspaceLayout::LegacyV067 => {
                let mut legacy_dirs = vec![
                    workspace_dir.join(ARTIFACTS_DIR),
                    workspace_dir.join(SCRATCH_DIR),
                    workspace_dir.join(REPORTS_DIR),
                ];
                if !is_wsl_unc_path(workspace_dir) {
                    legacy_dirs.push(workspace_dir.join(GRAPH_DIR));
                }
                legacy_dirs
            }
        };

        if let Some(parent) = ws.graph_db_path().parent() {
            if !parent.as_os_str().is_empty() {
                dirs.push(parent.to_path_buf());
            }
        }
        for dir in dirs {
            if !dir.exists() {
                fs::create_dir_all(&dir).map_err(|source| CoreError::Io { path: dir, source })?;
            }
        }

        Ok(ws)
    }

    /// Returns `true` if any legacy `v0.6.7` root entries (`workspace.toml`, `project_meta.json`,
    /// `AGENTS.md`, `graph/`, `memory/`, `scratch/`, `artifacts/`) still exist at the workspace root.
    pub fn has_legacy_root_entries(&self) -> bool {
        for filename in [WORKSPACE_TOML, PROJECT_META_JSON, AGENTS_MD_FILE] {
            if self.root.join(filename).is_file() {
                return true;
            }
        }
        for dirname in [GRAPH_DIR, MEMORY_DIR, SCRATCH_DIR, ARTIFACTS_DIR] {
            let p = self.root.join(dirname);
            if p.is_dir() {
                return true;
            }
        }
        false
    }

    /// Migrates a legacy `v0.6.7` workspace into the `v0.6.8` minimal directory layout:
    /// - Moves `workspace.toml`, `project_meta.json`, `AGENTS.md`, `graph/handler.db*`,
    ///   `memory/`, and `scratch/` into `.handler/`
    /// - Moves `artifacts/<run_id>/...` into `runs/<run_id>/artifacts/...` using O(1) whole-directory
    ///   renames wherever possible (avoids slow per-file traversal over `\\wsl.localhost` 9P mounts)
    /// - Ensures the 4 clean business directories (`assets/`, `reports/`, `uploads/`, `runs/`) exist
    /// - Safe, resumable & idempotent: finishes leftover root entries even after an interrupted run,
    ///   and returns `migrated = false` only when already `MinimalV068` with no legacy root leftovers.
    pub fn migrate_to_v068_layout(&mut self) -> CoreResult<WorkspaceMigrationReport> {
        let is_ctf = self.config.project_mode == ProjectMode::Ctf;
        let has_leftovers = self.has_legacy_root_entries();
        let ctf_has_root_runs = is_ctf
            && fs::read_dir(&self.root)
                .map(|rd| {
                    rd.flatten().any(|e| {
                        e.path().is_dir()
                            && e.file_name().to_string_lossy().starts_with("run_")
                    })
                })
                .unwrap_or(false);
        let ctf_needs_normalize = is_ctf
            && (!self.root.join(CHALLENGES_DIR).is_dir()
                || self.root.join(ASSETS_DIR).is_dir()
                || self.root.join(REPORTS_DIR).is_dir()
                || self.root.join(RUNS_DIR).is_dir()
                || ctf_has_root_runs);
        if self.layout == WorkspaceLayout::MinimalV068 && !has_leftovers && !ctf_needs_normalize {
            return Ok(WorkspaceMigrationReport {
                migrated: false,
                moved_entries: Vec::new(),
                skipped_entries: Vec::new(),
                layout: WorkspaceLayout::MinimalV068,
            });
        }

        let handler_dir = self.root.join(HANDLER_INTERNAL_DIR);
        // Note: Do NOT pre-create `.handler/memory` or `.handler/scratch` before attempting O(1)
        // directory renames, otherwise `dst.exists()` forces a slow per-file recursive copy/move.
        let required_dirs: Vec<PathBuf> = if is_ctf {
            vec![
                self.root.join(CHALLENGES_DIR),
                self.root.join(ATTACHMENTS_DIR),
                self.root.join(WORK_DIR),
                self.root.join(WRITEUPS_DIR),
                handler_dir.clone(),
            ]
        } else {
            vec![
                self.root.join(ASSETS_DIR),
                self.root.join(ASSETS_DIR).join(TRAFFIC_DIR),
                self.root.join(REPORTS_DIR),
                self.root.join(UPLOADS_DIR),
                self.root.join(RUNS_DIR),
                handler_dir.clone(),
            ]
        };
        for dir in required_dirs {
            fs::create_dir_all(&dir).map_err(|source| CoreError::Io { path: dir, source })?;
        }
        let mut moved = Vec::new();
        let mut skipped = Vec::new();

        if is_ctf {
            for (src_name, dst_sub) in [
                (ASSETS_DIR, "legacy_assets"),
                (REPORTS_DIR, "legacy_reports"),
                (UPLOADS_DIR, "legacy_uploads"),
                (RUNS_DIR, RUNS_DIR),
            ] {
                let src = self.root.join(src_name);
                if !src.is_dir() {
                    continue;
                }
                if remove_dir_if_empty(&src).is_ok() {
                    moved.push(format!("removed empty {src_name}/"));
                } else {
                    let dst = handler_dir.join(dst_sub);
                    move_dir_fast(&src, &dst, src_name, &mut moved, &mut skipped)?;
                    let _ = remove_dir_if_empty(&src);
                }
            }
            if let Ok(entries) = fs::read_dir(&self.root) {
                for ent in entries.flatten() {
                    let p = ent.path();
                    let name = ent.file_name().to_string_lossy().to_string();
                    if p.is_dir() && name.starts_with("run_") && name.len() > 4 {
                        let nested = p.join(&name);
                        let target = handler_dir.join(RUNS_DIR).join(&name);
                        if nested.is_dir() {
                            move_dir_fast(
                                &nested,
                                &target,
                                &format!("{name}/{name}"),
                                &mut moved,
                                &mut skipped,
                            )?;
                        }
                        move_dir_fast(&p, &target, &name, &mut moved, &mut skipped)?;
                        let _ = remove_dir_if_empty(&p);
                    }
                }
            }
        }

        // 1. Move root `project_meta.json` and `AGENTS.md` into `.handler/` (move `workspace.toml` last)
        for filename in [PROJECT_META_JSON, AGENTS_MD_FILE] {
            let src = self.root.join(filename);
            let dst = handler_dir.join(filename);
            if src.is_file() {
                move_entry_merge(&src, &dst, filename, &mut moved, &mut skipped)?;
            }
        }

        // 2. Move `graph/handler.db` (+ WAL/SHM sidecars) into `.handler/`
        let legacy_graph = self.root.join(GRAPH_DIR);
        if legacy_graph.is_dir() {
            for db_name in [GRAPH_DB_FILE, "handler.db-wal", "handler.db-shm"] {
                let src = legacy_graph.join(db_name);
                let dst = handler_dir.join(db_name);
                if src.is_file() {
                    move_entry_merge(
                        &src,
                        &dst,
                        &format!("{GRAPH_DIR}/{db_name}"),
                        &mut moved,
                        &mut skipped,
                    )?;
                }
            }
            let _ = remove_dir_if_empty(&legacy_graph);
        }

        // 3. Move `memory/` into `.handler/memory/` (O(1) rename when target absent/empty)
        let legacy_memory = self.root.join(MEMORY_DIR);
        if legacy_memory.is_dir() {
            move_dir_fast(
                &legacy_memory,
                &handler_dir.join(MEMORY_DIR),
                MEMORY_DIR,
                &mut moved,
                &mut skipped,
            )?;
            let _ = remove_dir_if_empty(&legacy_memory);
        }

        // 4. Move `scratch/` into `.handler/scratch/` (O(1) rename when target absent/empty)
        let legacy_scratch = self.root.join(SCRATCH_DIR);
        if legacy_scratch.is_dir() {
            move_dir_fast(
                &legacy_scratch,
                &handler_dir.join(SCRATCH_DIR),
                SCRATCH_DIR,
                &mut moved,
                &mut skipped,
            )?;
            let _ = remove_dir_if_empty(&legacy_scratch);
        }

        // 5. Move `artifacts/<run_id>/...` into `runs/<run_id>/artifacts/...` using O(1) directory rename
        let legacy_artifacts = self.root.join(ARTIFACTS_DIR);
        if legacy_artifacts.is_dir() {
            if let Ok(entries) = fs::read_dir(&legacy_artifacts) {
                for entry in entries.flatten() {
                    let src = entry.path();
                    let name = entry.file_name();
                    let name_str = name.to_string_lossy().to_string();
                    if src.is_dir() {
                        let run_parent = self.root.join(RUNS_DIR).join(&name);
                        fs::create_dir_all(&run_parent).map_err(|source| CoreError::Io {
                            path: run_parent.clone(),
                            source,
                        })?;
                        let dst = run_parent.join(ARTIFACTS_DIR);
                        move_dir_fast(
                            &src,
                            &dst,
                            &format!("{ARTIFACTS_DIR}/{name_str}"),
                            &mut moved,
                            &mut skipped,
                        )?;
                        let _ = remove_dir_if_empty(&src);
                    } else if src.is_file() {
                        let dst = self.root.join(RUNS_DIR).join(&name);
                        move_entry_merge(
                            &src,
                            &dst,
                            &format!("{ARTIFACTS_DIR}/{name_str}"),
                            &mut moved,
                            &mut skipped,
                        )?;
                    }
                }
            }
            let _ = remove_dir_if_empty(&legacy_artifacts);
        }

        // 6. Ensure `.handler/memory/sessions` and `.handler/scratch` exist after moves
        for dir in [
            handler_dir.join(MEMORY_DIR),
            handler_dir.join(MEMORY_DIR).join(MEMORY_SESSIONS_DIR),
            handler_dir.join(SCRATCH_DIR),
        ] {
            fs::create_dir_all(&dir).map_err(|source| CoreError::Io { path: dir, source })?;
        }

        // 7. Move root `workspace.toml` last so interrupted migrations stay detectable & resumable
        let root_ws_toml = self.root.join(WORKSPACE_TOML);
        let dst_ws_toml = handler_dir.join(WORKSPACE_TOML);
        if root_ws_toml.is_file() {
            move_entry_merge(
                &root_ws_toml,
                &dst_ws_toml,
                WORKSPACE_TOML,
                &mut moved,
                &mut skipped,
            )?;
        }

        // Ensure `.handler/project_meta.json` exists
        let meta_path = handler_dir.join(PROJECT_META_JSON);
        if !meta_path.exists() {
            let meta = serde_json::json!({
                "layout_version": CURRENT_LAYOUT_VERSION,
                "project_slug": self.config.project_slug,
                "display_name": self.config.effective_display_name(),
                "project_mode": self.config.project_mode.as_str(),
                "migrated_at": Utc::now().to_rfc3339(),
            });
            let _ = fs::write(
                &meta_path,
                serde_json::to_string_pretty(&meta).unwrap_or_else(|_| "{}".to_string()),
            );
        }

        self.layout = WorkspaceLayout::MinimalV068;
        self.persist_config()?;

        Ok(WorkspaceMigrationReport {
            migrated: true,
            moved_entries: moved,
            skipped_entries: skipped,
            layout: WorkspaceLayout::MinimalV068,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn config(&self) -> &WorkspaceConfig {
        &self.config
    }

    pub fn layout(&self) -> WorkspaceLayout {
        self.layout
    }

    pub fn is_minimal_v068(&self) -> bool {
        self.layout == WorkspaceLayout::MinimalV068
    }

    pub fn handler_dir(&self) -> PathBuf {
        self.root.join(HANDLER_INTERNAL_DIR)
    }

    pub fn config_path(&self) -> PathBuf {
        match self.layout {
            WorkspaceLayout::MinimalV068 => self.handler_dir().join(WORKSPACE_TOML),
            WorkspaceLayout::LegacyV067 => self.root.join(WORKSPACE_TOML),
        }
    }

    pub fn project_meta_path(&self) -> PathBuf {
        match self.layout {
            WorkspaceLayout::MinimalV068 => self.handler_dir().join(PROJECT_META_JSON),
            WorkspaceLayout::LegacyV067 => self.root.join(PROJECT_META_JSON),
        }
    }

    pub fn agents_md_path(&self) -> PathBuf {
        match self.layout {
            WorkspaceLayout::MinimalV068 => self.handler_dir().join(AGENTS_MD_FILE),
            WorkspaceLayout::LegacyV067 => self.root.join(AGENTS_MD_FILE),
        }
    }

    pub fn policy_json_path(&self) -> PathBuf {
        self.root.join(POLICY_JSON_FILE)
    }

    pub fn graph_dir(&self) -> PathBuf {
        match self.layout {
            WorkspaceLayout::MinimalV068 => self.handler_dir(),
            WorkspaceLayout::LegacyV067 => self.root.join(GRAPH_DIR),
        }
    }

    /// Returns the Windows-side SQLite cache directory (`~/.handler/db_cache/<fnv1a_16hex>`)
    /// used when `root` is a WSL UNC path (`\\wsl.localhost\...` or `\\wsl$\...`), or `None`
    /// for native local workspaces whose `handler.db` lives inside `.handler/`.
    pub fn wsl_db_cache_dir_for_root(root: &Path) -> Option<PathBuf> {
        if !is_wsl_unc_path(root) {
            return None;
        }
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in root.to_string_lossy().as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        Some(expand_tilde("~/.handler/db_cache").join(format!("{hash:016x}")))
    }

    pub fn graph_db_path(&self) -> PathBuf {
        if let Some(cache_dir) = Self::wsl_db_cache_dir_for_root(&self.root) {
            cache_dir.join(GRAPH_DB_FILE)
        } else {
            self.graph_dir().join(GRAPH_DB_FILE)
        }
    }

    pub fn sanitize_task_folder_name(run_id: &str) -> String {
        let cleaned: String = run_id
            .trim()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let trimmed = cleaned.trim_matches(|c| c == '.' || c == '_');
        if trimmed.is_empty() {
            "task".to_string()
        } else {
            trimmed.chars().take(80).collect()
        }
    }

    /// Per-task working directory (`v0.7.1` anti-double-write & anti-nesting):
    /// - NEVER creates `<project>/run_<id>/` directly at the project root.
    /// - NEVER nests `run_x/run_x/` when `root` or `runs_dir` already terminates at `run_<id>`.
    /// - Registered CTF conversations use their private work folder; old runs retain their layout.
    /// - In `ProjectMode::Src` / `Pentest` / `Audit`, all tasks share the project root.
    pub fn task_work_dir(&self, run_id: &str) -> PathBuf {
        if self.config.project_mode == ProjectMode::Ctf && !run_id.trim().is_empty() {
            match self.local_topic(run_id) {
                Ok(Some(topic)) => topic.join(WORK_DIR),
                // Fail closed to the non-shared legacy data location. The fallible
                // ensure_task_work_dir and topic_file APIs propagate invalid bindings.
                _ => self.run_dir(run_id),
            }
        } else {
            self.root.clone()
        }
    }

    /// Ensure the task working directory exists on disk without creating root `run_*` duplicates.
    pub fn ensure_task_work_dir(&self, run_id: &str) -> std::io::Result<PathBuf> {
        if self.is_ctf_project() && !run_id.trim().is_empty() && self.local_topic(run_id)?.is_some() {
            let work = self.topic_file(run_id, Path::new("."))?;
            fs::create_dir_all(&work)?;
            return Ok(work);
        }
        let dir = self.task_work_dir(run_id);
        fs::create_dir_all(&dir)?;
        if self.config.project_mode == ProjectMode::Ctf && !run_id.trim().is_empty() {
            let _ = fs::create_dir_all(dir.join(ARTIFACTS_DIR));
            let _ = fs::create_dir_all(dir.join(SCRATCH_DIR));
        }
        Ok(dir)
    }

    /// Root `challenges/` directory for CTF one-challenge-one-folder layout.
    pub fn challenges_dir(&self) -> PathBuf {
        self.root.join(CHALLENGES_DIR)
    }

    /// Isolated per-challenge directory `<project>/challenges/<category>/<challenge_slug>/`.
    pub fn challenge_dir(&self, category: &str, challenge_slug: &str) -> PathBuf {
        let cat = normalize_ctf_category(category);
        let slug = Self::sanitize_task_folder_name(challenge_slug);
        self.challenges_dir().join(cat).join(slug)
    }

    /// Initializes `<project>/challenges/<category>/<challenge_slug>/{attachments,work,artifacts}`.
    pub fn ensure_challenge_dir(
        &self,
        category: &str,
        challenge_slug: &str,
    ) -> std::io::Result<PathBuf> {
        let dir = self.challenge_dir(category, challenge_slug);
        fs::create_dir_all(dir.join(ATTACHMENTS_DIR))?;
        fs::create_dir_all(dir.join(WORK_DIR))?;
        fs::create_dir_all(dir.join(ARTIFACTS_DIR))?;
        Ok(dir)
    }

    /// Path to the authoritative CTF ledger (`.handler/ctf_ledger.json`).
    pub fn ctf_ledger_path(&self) -> PathBuf {
        self.handler_dir().join(CTF_LEDGER_JSON)
    }

    /// Path to the append-only CTF submission receipt journal (`.handler/submissions.jsonl`).
    pub fn ctf_submissions_path(&self) -> PathBuf {
        self.handler_dir().join(CTF_SUBMISSIONS_JSONL)
    }

    pub fn artifacts_dir(&self) -> PathBuf {
        match self.layout {
            WorkspaceLayout::MinimalV068 => self.runs_dir(),
            WorkspaceLayout::LegacyV067 => self.root.join(ARTIFACTS_DIR),
        }
    }

    pub fn run_artifacts_dir(&self, run_id: &str) -> PathBuf {
        if self.is_ctf_project() && !run_id.trim().is_empty() {
            if let Ok(Some(topic)) = self.local_topic(run_id) {
                return topic.join(ARTIFACTS_DIR);
            }
        }
        match self.layout {
            WorkspaceLayout::MinimalV068 => self.run_dir(run_id).join(ARTIFACTS_DIR),
            WorkspaceLayout::LegacyV067 => self.artifacts_dir().join(Self::sanitize_task_folder_name(run_id)),
        }
    }

    pub fn run_blobs_dir(&self, run_id: &str) -> PathBuf {
        self.run_dir(run_id).join(BLOBS_DIR)
    }

    pub fn run_scratch_dir(&self, run_id: &str) -> PathBuf {
        self.run_dir(run_id).join(SCRATCH_DIR)
    }

    pub fn scratch_dir(&self) -> PathBuf {
        match self.layout {
            WorkspaceLayout::MinimalV068 => self.handler_dir().join(SCRATCH_DIR),
            WorkspaceLayout::LegacyV067 => self.root.join(SCRATCH_DIR),
        }
    }

    pub fn reports_dir(&self) -> PathBuf {
        self.root.join(REPORTS_DIR)
    }

    pub fn assets_dir(&self) -> PathBuf {
        self.root.join(ASSETS_DIR)
    }

    pub fn traffic_dir(&self) -> PathBuf {
        self.assets_dir().join(TRAFFIC_DIR)
    }

    pub fn runs_dir(&self) -> PathBuf {
        if self.config.project_mode == ProjectMode::Ctf && self.layout == WorkspaceLayout::MinimalV068
        {
            self.handler_dir().join(RUNS_DIR)
        } else {
            self.root.join(RUNS_DIR)
        }
    }

    pub fn run_dir(&self, run_id: &str) -> PathBuf {
        let safe = Self::sanitize_task_folder_name(run_id);
        let base = self.runs_dir();
        if base
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == safe)
        {
            return base;
        }
        if self
            .root
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == safe)
        {
            return self.root.clone();
        }
        base.join(safe)
    }

    pub fn memory_dir(&self) -> PathBuf {
        match self.layout {
            WorkspaceLayout::MinimalV068 => self.handler_dir().join(MEMORY_DIR),
            WorkspaceLayout::LegacyV067 => self.root.join(MEMORY_DIR),
        }
    }

    pub fn memory_sessions_dir(&self) -> PathBuf {
        self.memory_dir().join(MEMORY_SESSIONS_DIR)
    }

    pub fn uploads_dir(&self) -> PathBuf {
        if self.config.project_mode == ProjectMode::Ctf {
            self.root.join(ATTACHMENTS_DIR)
        } else {
            self.root.join(UPLOADS_DIR)
        }
    }

    pub fn uploads_dir_name(&self) -> &'static str {
        if self.config.project_mode == ProjectMode::Ctf {
            ATTACHMENTS_DIR
        } else {
            UPLOADS_DIR
        }
    }

    pub fn scope_md_path(&self) -> PathBuf {
        self.root.join(SCOPE_MD_FILE)
    }

    pub fn inventory_json_path(&self) -> PathBuf {
        self.assets_dir().join("inventory.json")
    }
}

fn move_entry_merge(
    src: &Path,
    dst: &Path,
    label: &str,
    moved: &mut Vec<String>,
    skipped: &mut Vec<String>,
) -> CoreResult<()> {
    if dst.exists() {
        // If this is a leftover identical copy from a previously interrupted migration,
        // safely remove the duplicate source file so the legacy folder can finish emptying.
        if let (Ok(sm), Ok(dm)) = (fs::metadata(src), fs::metadata(dst)) {
            if sm.is_file() && dm.is_file() && sm.len() == dm.len() {
                let _ = fs::remove_file(src);
                moved.push(format!("{label} (deduped)"));
                return Ok(());
            }
        }
        skipped.push(format!("{label} (destination exists)"));
        return Ok(());
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    if fs::rename(src, dst).is_err() {
        fs::copy(src, dst).map_err(|source| CoreError::Io {
            path: dst.to_path_buf(),
            source,
        })?;
        let _ = fs::remove_file(src);
    }
    moved.push(label.to_string());
    Ok(())
}

/// O(1) directory move helper: attempts a single atomic `fs::rename(src_dir, dst_dir)` when
/// `dst_dir` does not exist or is empty, avoiding slow recursive per-file copies over UNC/WSL 9P.
/// Falls back to `move_dir_contents` only when merging into a non-empty destination directory or
/// across filesystems.
fn move_dir_fast(
    src_dir: &Path,
    dst_dir: &Path,
    prefix: &str,
    moved: &mut Vec<String>,
    skipped: &mut Vec<String>,
) -> CoreResult<()> {
    if dst_dir.is_dir() {
        let is_empty = fs::read_dir(dst_dir)
            .map(|mut rd| rd.next().is_none())
            .unwrap_or(false);
        if is_empty {
            let _ = fs::remove_dir(dst_dir);
        }
    }
    if !dst_dir.exists() {
        if let Some(parent) = dst_dir.parent() {
            fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        if fs::rename(src_dir, dst_dir).is_ok() {
            moved.push(format!("{prefix}/"));
            return Ok(());
        }
    }
    move_dir_contents(src_dir, dst_dir, prefix, moved, skipped)
}

fn move_dir_contents(
    src_dir: &Path,
    dst_dir: &Path,
    prefix: &str,
    moved: &mut Vec<String>,
    skipped: &mut Vec<String>,
) -> CoreResult<()> {
    fs::create_dir_all(dst_dir).map_err(|source| CoreError::Io {
        path: dst_dir.to_path_buf(),
        source,
    })?;
    let entries = fs::read_dir(src_dir).map_err(|source| CoreError::Io {
        path: src_dir.to_path_buf(),
        source,
    })?;
    for entry in entries.flatten() {
        let src = entry.path();
        let name = entry.file_name();
        let label = format!("{prefix}/{}", name.to_string_lossy());
        let dst = dst_dir.join(&name);
        if src.is_dir() {
            move_dir_fast(&src, &dst, &label, moved, skipped)?;
            let _ = remove_dir_if_empty(&src);
        } else if src.is_file() {
            move_entry_merge(&src, &dst, &label, moved, skipped)?;
        }
    }
    Ok(())
}

fn remove_dir_if_empty(dir: &Path) -> std::io::Result<()> {
    if fs::read_dir(dir)?.next().is_none() {
        fs::remove_dir(dir)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn new_v068_src_workspace_has_only_4_business_dirs_scope_and_hidden_handler() {
        let tmp = TempDir::new().unwrap();
        let ws = Workspace::init_with_mode(
            tmp.path(),
            "BiliSRC Minimal",
            None,
            None,
            ProjectMode::Src,
        )
        .unwrap();

        assert_eq!(ws.layout(), WorkspaceLayout::MinimalV068);
        let mut visible: Vec<String> = Vec::new();
        let mut hidden: Vec<String> = Vec::new();
        for entry in fs::read_dir(ws.root()).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                hidden.push(name);
            } else {
                visible.push(name);
            }
        }
        visible.sort();
        assert_eq!(visible, vec!["assets", "reports", "runs", "scope.md", "uploads"]);
        assert_eq!(hidden, vec![".handler"]);
        assert!(ws.config_path().ends_with(".handler/workspace.toml"));
        assert!(ws.graph_db_path().ends_with(".handler/handler.db"));
        assert!(ws.memory_sessions_dir().is_dir());

        let reopened = Workspace::open(ws.root()).unwrap();
        assert_eq!(reopened.layout(), WorkspaceLayout::MinimalV068);
    }

    #[test]
    fn opens_legacy_v067_workspace_and_migrates_cleanly_to_v068() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("legacy-proj");
        for d in ["graph", "artifacts/run-1", "scratch", "memory/sessions", "reports", "uploads", "assets"] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        let cfg = WorkspaceConfig::new("legacy-proj");
        fs::write(root.join("workspace.toml"), toml::to_string_pretty(&cfg).unwrap()).unwrap();
        fs::write(root.join("graph/handler.db"), b"fake-db").unwrap();
        fs::write(root.join("artifacts/run-1/out.txt"), b"evidence").unwrap();
        fs::write(root.join("memory/sessions/run-1.md"), b"mem").unwrap();
        fs::write(root.join("AGENTS.md"), b"# agents").unwrap();

        let mut ws = Workspace::open(&root).unwrap();
        assert_eq!(ws.layout(), WorkspaceLayout::LegacyV067);
        assert!(ws.graph_db_path().ends_with("graph/handler.db"));

        let report = ws.migrate_to_v068_layout().unwrap();
        assert!(report.migrated);
        assert_eq!(ws.layout(), WorkspaceLayout::MinimalV068);
        assert!(root.join(".handler/workspace.toml").is_file());
        assert!(root.join(".handler/handler.db").is_file());
        assert!(root.join(".handler/AGENTS.md").is_file());
        assert!(root.join(".handler/memory/sessions/run-1.md").is_file());
        assert!(root.join("runs/run-1/artifacts/out.txt").is_file());
        assert!(!root.join("workspace.toml").exists());
        assert!(!root.join("graph").exists());
        assert!(!root.join("artifacts").exists());
        assert!(!root.join("memory").exists());

        // Idempotent second call
        let report2 = ws.migrate_to_v068_layout().unwrap();
        assert!(!report2.migrated);
        assert!(!ws.has_legacy_root_entries());
    }

    #[test]
    fn resumes_partially_migrated_workspace_with_leftover_artifacts() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().join("half-migrated");
        fs::create_dir_all(root.join(".handler")).unwrap();
        fs::create_dir_all(root.join("artifacts/lane_big/nested")).unwrap();
        fs::create_dir_all(root.join("runs/lane_big/artifacts")).unwrap();
        let cfg = WorkspaceConfig::new("half-migrated");
        fs::write(
            root.join(".handler/workspace.toml"),
            toml::to_string_pretty(&cfg).unwrap(),
        )
        .unwrap();
        fs::write(root.join("artifacts/lane_big/dup.txt"), b"same-data").unwrap();
        fs::write(root.join("runs/lane_big/artifacts/dup.txt"), b"same-data").unwrap();
        fs::write(root.join("artifacts/lane_big/nested/new.txt"), b"fresh").unwrap();

        let mut ws = Workspace::open(&root).unwrap();
        assert_eq!(ws.layout(), WorkspaceLayout::MinimalV068);
        assert!(ws.has_legacy_root_entries());

        let report = ws.migrate_to_v068_layout().unwrap();
        assert!(report.migrated);
        assert!(!ws.has_legacy_root_entries());
        assert!(!root.join("artifacts").exists());
        assert!(root.join("runs/lane_big/artifacts/nested/new.txt").is_file());
    }
}
