use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::assets::ProjectMode;
use crate::config::{expand_tilde, is_wsl_unc_path};
use crate::error::{CoreError, CoreResult};

const WORKSPACE_TOML: &str = "workspace.toml";
const GRAPH_DIR: &str = "graph";
const GRAPH_DB_FILE: &str = "handler.db";
const ARTIFACTS_DIR: &str = "artifacts";
const SCRATCH_DIR: &str = "scratch";
const REPORTS_DIR: &str = "reports";
const ASSETS_DIR: &str = "assets";
const TRAFFIC_DIR: &str = "traffic";
const RUNS_DIR: &str = "runs";
const MEMORY_DIR: &str = "memory";
const MEMORY_SESSIONS_DIR: &str = "sessions";
const UPLOADS_DIR: &str = "uploads";
const SCOPE_MD_FILE: &str = "scope.md";

/// Per-project configuration stored at `<workspace>/workspace.toml`.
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

/// Isolated Antigravity-style project workspace (`graph/`, `artifacts/`, `scratch/`, `reports/`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    root: PathBuf,
    config: WorkspaceConfig,
}

impl Workspace {
    /// Returns the default workspace root (`~/.handler/workspaces`).
    pub fn default_workspaces_root() -> PathBuf {
        expand_tilde("~/.handler/workspaces")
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

    /// Creates an isolated Antigravity-style per-conversation folder under `base_dir`
    /// named after the conversation's main purpose (`purpose_title`).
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
        let cfg_path = root.join(WORKSPACE_TOML);
        let mut dirs = vec![
            root.join(ARTIFACTS_DIR),
            root.join(UPLOADS_DIR),
            root.join(SCRATCH_DIR),
            root.join(REPORTS_DIR),
        ];
        if !is_wsl_unc_path(&root) {
            dirs.push(root.join(GRAPH_DIR));
        }
        for dir in dirs {
            fs::create_dir_all(&dir).map_err(|source| CoreError::Io { path: dir, source })?;
        }

        let mut config = WorkspaceConfig::new(Self::slugify_project_name(&candidate));
        let clean_title = purpose_title.trim();
        config.display_name = Some(if clean_title.is_empty() {
            candidate.clone()
        } else {
            clean_title.chars().take(60).collect()
        });
        config.default_host = default_host;

        let serialized = toml::to_string_pretty(&config)?;
        fs::write(&cfg_path, serialized).map_err(|source| CoreError::Io {
            path: cfg_path,
            source,
        })?;

        let ws = Self { root, config };
        if let Some(parent) = ws.graph_db_path().parent() {
            let _ = fs::create_dir_all(parent);
        }
        Ok(ws)
    }

    /// Initializes a new isolated workspace directory under `workspaces_root/<project_slug>`.
    pub fn init(workspaces_root: &Path, project_slug: &str) -> CoreResult<Self> {
        Self::validate_slug(project_slug)?;

        let root = workspaces_root.join(project_slug);
        let cfg_path = root.join(WORKSPACE_TOML);
        if cfg_path.exists() {
            return Err(CoreError::WorkspaceAlreadyExists(root));
        }

        for dir in [
            root.join(GRAPH_DIR),
            root.join(ARTIFACTS_DIR),
            root.join(SCRATCH_DIR),
            root.join(REPORTS_DIR),
            root.join(ASSETS_DIR),
            root.join(ASSETS_DIR).join(TRAFFIC_DIR),
            root.join(RUNS_DIR),
            root.join(MEMORY_DIR),
            root.join(MEMORY_DIR).join(MEMORY_SESSIONS_DIR),
            root.join(UPLOADS_DIR),
        ] {
            fs::create_dir_all(&dir).map_err(|source| CoreError::Io { path: dir, source })?;
        }

        let config = WorkspaceConfig::new(project_slug);
        let serialized = toml::to_string_pretty(&config)?;
        fs::write(&cfg_path, serialized).map_err(|source| CoreError::Io {
            path: cfg_path,
            source,
        })?;

        Ok(Self { root, config })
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
        while workspaces_root.join(&candidate_slug).join(WORKSPACE_TOML).exists() {
            candidate_slug = format!("{base_slug}-{suffix}");
            suffix += 1;
        }

        let mut ws = Self::init(workspaces_root, &candidate_slug)?;
        ws.update_metadata(
            Some(trimmed_name.to_string()),
            source_dir,
            default_host,
            Some(false),
        )?;
        ws.set_project_mode(project_mode)?;
        Ok(ws)
    }

    /// Updates project mode (`src`/`pentest`/`ctf`/`audit`), persists `workspace.toml`,
    /// and initializes mode-specific scaffolding (e.g. `scope.md` & `assets/traffic/` for SRC)
    /// without overwriting existing user files.
    pub fn set_project_mode(&mut self, mode: ProjectMode) -> CoreResult<()> {
        self.config.project_mode = mode;
        let cfg_path = self.config_path();
        let serialized = toml::to_string_pretty(&self.config)?;
        fs::write(&cfg_path, serialized).map_err(|source| CoreError::Io {
            path: cfg_path,
            source,
        })?;
        if !self.config.is_standalone {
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
        let cfg_path = self.config_path();
        let serialized = toml::to_string_pretty(&self.config)?;
        fs::write(&cfg_path, serialized).map_err(|source| CoreError::Io {
            path: cfg_path,
            source,
        })?;
        Ok(())
    }

    /// Updates persisted sidebar ordering (`sort_order`) in `workspace.toml`.
    pub fn set_sort_order(&mut self, sort_order: i64) -> CoreResult<()> {
        self.config.sort_order = sort_order;
        let cfg_path = self.config_path();
        let serialized = toml::to_string_pretty(&self.config)?;
        fs::write(&cfg_path, serialized).map_err(|source| CoreError::Io {
            path: cfg_path,
            source,
        })?;
        Ok(())
    }

    /// Marks whether this workspace belongs to a standalone sidebar session (not an explicit project).
    pub fn set_standalone(&mut self, standalone: bool) -> CoreResult<()> {
        self.config.is_standalone = standalone;
        let cfg_path = self.config_path();
        let serialized = toml::to_string_pretty(&self.config)?;
        fs::write(&cfg_path, serialized).map_err(|source| CoreError::Io {
            path: cfg_path,
            source,
        })?;
        Ok(())
    }

    /// Opens an existing workspace directory and ensures standard subdirectories exist.
    pub fn open(workspace_dir: &Path) -> CoreResult<Self> {
        let cfg_path = workspace_dir.join(WORKSPACE_TOML);
        if !cfg_path.is_file() {
            return Err(CoreError::WorkspaceNotFound(workspace_dir.to_path_buf()));
        }

        let raw = fs::read_to_string(&cfg_path).map_err(|source| CoreError::Io {
            path: cfg_path,
            source,
        })?;
        let config: WorkspaceConfig = toml::from_str(&raw)?;

        let mut dirs = vec![
            workspace_dir.join(ARTIFACTS_DIR),
            workspace_dir.join(SCRATCH_DIR),
            workspace_dir.join(REPORTS_DIR),
        ];
        if !is_wsl_unc_path(workspace_dir) {
            dirs.push(workspace_dir.join(GRAPH_DIR));
        }
        for dir in dirs {
            if !dir.exists() {
                fs::create_dir_all(&dir).map_err(|source| CoreError::Io { path: dir, source })?;
            }
        }
        let ws = Self {
            root: workspace_dir.to_path_buf(),
            config,
        };
        if let Some(parent) = ws.graph_db_path().parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                fs::create_dir_all(parent).map_err(|source| CoreError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
        }

        Ok(ws)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn config(&self) -> &WorkspaceConfig {
        &self.config
    }

    pub fn config_path(&self) -> PathBuf {
        self.root.join(WORKSPACE_TOML)
    }

    pub fn graph_dir(&self) -> PathBuf {
        self.root.join(GRAPH_DIR)
    }

    pub fn graph_db_path(&self) -> PathBuf {
        if is_wsl_unc_path(&self.root) {
            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
            for b in self.root.to_string_lossy().as_bytes() {
                hash ^= u64::from(*b);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
            expand_tilde("~/.handler/db_cache")
                .join(format!("{hash:016x}"))
                .join(GRAPH_DB_FILE)
        } else {
            self.graph_dir().join(GRAPH_DB_FILE)
        }
    }

    pub fn artifacts_dir(&self) -> PathBuf {
        self.root.join(ARTIFACTS_DIR)
    }

    pub fn run_artifacts_dir(&self, run_id: &str) -> PathBuf {
        self.artifacts_dir().join(run_id)
    }

    pub fn scratch_dir(&self) -> PathBuf {
        self.root.join(SCRATCH_DIR)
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
        self.root.join(RUNS_DIR)
    }

    pub fn run_dir(&self, run_id: &str) -> PathBuf {
        self.runs_dir().join(run_id)
    }

    pub fn memory_dir(&self) -> PathBuf {
        self.root.join(MEMORY_DIR)
    }

    pub fn memory_sessions_dir(&self) -> PathBuf {
        self.memory_dir().join(MEMORY_SESSIONS_DIR)
    }

    pub fn uploads_dir(&self) -> PathBuf {
        self.root.join(UPLOADS_DIR)
    }

    pub fn scope_md_path(&self) -> PathBuf {
        self.root.join(SCOPE_MD_FILE)
    }

    pub fn inventory_json_path(&self) -> PathBuf {
        self.assets_dir().join("inventory.json")
    }
}
