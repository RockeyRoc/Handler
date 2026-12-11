use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::graph::RunMode;
use crate::secret::SecretRef;

/// Root global configuration loaded from `handler.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GlobalConfig {
    pub runtime: RuntimeConfig,
    #[serde(default)]
    pub gateway: GatewayConfig,
    #[serde(default)]
    pub brain: BrainConfig,
    pub shell: ShellConfig,
    pub skills: SkillsConfig,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderConfig>,
    pub judge: JudgeConfig,
    #[serde(default)]
    pub mcp_servers: Vec<McpServerConfig>,
    #[serde(default)]
    pub agent_groups: BTreeMap<String, AgentGroupConfig>,
}

impl GlobalConfig {
    /// Loads and validates a `handler.toml` file from disk.
    pub fn load(path: &Path) -> CoreResult<Self> {
        let raw = fs::read_to_string(path).map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let cfg: Self = toml::from_str(&raw)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> CoreResult<()> {
        if self.runtime.default_timeout_secs == 0 {
            return Err(CoreError::InvalidConfig(
                "runtime.default_timeout_secs must be greater than 0".to_string(),
            ));
        }
        if self.runtime.max_inline_output_bytes == 0 {
            return Err(CoreError::InvalidConfig(
                "runtime.max_inline_output_bytes must be greater than 0".to_string(),
            ));
        }
        if self.skills.max_active_per_task == 0 {
            return Err(CoreError::InvalidConfig(
                "skills.max_active_per_task must be greater than 0".to_string(),
            ));
        }
        if !(0.0..=1.0).contains(&self.judge.verify_threshold)
            || !(0.0..=1.0).contains(&self.judge.confirm_threshold)
            || self.judge.verify_threshold > self.judge.confirm_threshold
        {
            return Err(CoreError::InvalidConfig(
                "judge thresholds must satisfy 0.0 <= verify_threshold <= confirm_threshold <= 1.0"
                    .to_string(),
            ));
        }
        if !(0.0..=10.0).contains(&self.judge.high_severity_score_threshold)
            || self.judge.high_severity_score_threshold.is_nan()
        {
            return Err(CoreError::InvalidConfig(
                "judge.high_severity_score_threshold must be within 0.0..=10.0".to_string(),
            ));
        }

        for (name, provider) in &self.providers {
            if !provider.is_loopback()
                && (SecretRef::looks_like_plaintext_cloud_key(&provider.api_key)
                    || provider
                        .api_key_ref
                        .as_deref()
                        .is_some_and(SecretRef::looks_like_plaintext_cloud_key))
            {
                return Err(CoreError::InvalidConfig(format!(
                    "provider '{name}' must not store a plaintext cloud API key in handler.toml; use secret://<name> or env://<VAR>"
                )));
            }
        }

        Ok(())
    }

    pub fn workspace_root_path(&self) -> PathBuf {
        resolve_host_path_for_os(&self.runtime.workspace_root, &self.shell.wsl_distro)
    }

    pub fn default_work_dir_resolved(&self) -> PathBuf {
        resolve_host_path_for_os(&self.runtime.default_work_dir, &self.shell.wsl_distro)
    }

    pub fn skill_dir_paths(&self) -> Vec<PathBuf> {
        self.skills
            .dirs
            .iter()
            .map(|dir| expand_tilde(dir))
            .collect()
    }

    pub fn brain_db_path(&self) -> PathBuf {
        expand_tilde(&self.brain.db_path)
    }

    pub fn user_skills_dir(&self) -> PathBuf {
        expand_tilde(&self.brain.user_skills_dir)
    }
}

fn default_work_dir_path() -> String {
    "~/.handler/workspaces".to_string()
}

fn default_max_concurrency() -> usize {
    16
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeConfig {
    pub mode: RunMode,
    pub workspace_root: String,
    #[serde(default = "default_work_dir_path")]
    pub default_work_dir: String,
    pub default_timeout_secs: u64,
    pub max_inline_output_bytes: usize,
    #[serde(default = "default_max_concurrency")]
    pub max_concurrency: usize,
}

fn default_brain_db_path() -> String {
    "~/.handler/brain.db".to_string()
}

fn default_user_skills_dir() -> String {
    "~/.handler/skills".to_string()
}

fn default_recall_top_k() -> usize {
    3
}

/// Configuration for `handler-brain` cross-workspace SQLite FTS5 memory & skill flywheel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrainConfig {
    #[serde(default = "default_brain_db_path")]
    pub db_path: String,
    #[serde(default = "default_user_skills_dir")]
    pub user_skills_dir: String,
    #[serde(default = "default_true")]
    pub auto_distill_after_run: bool,
    #[serde(default = "default_true")]
    pub auto_recall_in_planner: bool,
    #[serde(default = "default_recall_top_k")]
    pub recall_top_k: usize,
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self {
            db_path: default_brain_db_path(),
            user_skills_dir: default_user_skills_dir(),
            auto_distill_after_run: true,
            auto_recall_in_planner: true,
            recall_top_k: default_recall_top_k(),
        }
    }
}

pub const DEFAULT_GATEWAY_PORT: u16 = 6520;
pub const GATEWAY_PORT_PROBE_MAX: u16 = 6530;

/// Four execution modes unified in Handler v0.3 (`design_v0_3.md` §2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    Fast,
    #[default]
    Solo,
    MasterWorker,
    Swarm,
}

impl ExecutionMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Solo => "solo",
            Self::MasterWorker => "master_worker",
            Self::Swarm => "swarm",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fast" | "quick" => Some(Self::Fast),
            "solo" => Some(Self::Solo),
            "master_worker" | "master-worker" | "masterworker" | "delegate" => {
                Some(Self::MasterWorker)
            }
            "swarm" | "cluster" => Some(Self::Swarm),
            _ => None,
        }
    }

    pub fn as_v06_str(&self) -> &'static str {
        match self {
            Self::Fast => "quick",
            Self::Solo => "solo",
            Self::MasterWorker => "delegate",
            Self::Swarm => "cluster",
        }
    }

    pub fn uses_tools(&self) -> bool {
        !matches!(self, Self::Fast)
    }

    pub fn shows_subagent_menu(&self) -> bool {
        matches!(self, Self::MasterWorker | Self::Swarm)
    }
}

/// Reasoning effort tiers mapped to output/thinking token budgets (`design_v0_3.md` §2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    Low,
    Medium,
    #[default]
    High,
    XHigh,
    Max,
}

impl ReasoningEffort {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }

    pub fn max_output_tokens(&self) -> usize {
        match self {
            Self::Low => 2_048,
            Self::Medium => 8_192,
            Self::High => 16_384,
            Self::XHigh => 32_768,
            Self::Max => 64_000,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "low" => Some(Self::Low),
            "medium" | "med" => Some(Self::Medium),
            "high" => Some(Self::High),
            "xhigh" | "very_high" => Some(Self::XHigh),
            "max" | "extreme" => Some(Self::Max),
            _ => None,
        }
    }
}

/// Decimal context tiers for v0.6.0 five-dimensional task launch parameters (`256k` | `512k` | `1m`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextTier {
    #[default]
    #[serde(rename = "256k")]
    Tier256k,
    #[serde(rename = "512k")]
    Tier512k,
    #[serde(rename = "1m")]
    Tier1m,
}

impl ContextTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Tier256k => "256k",
            Self::Tier512k => "512k",
            Self::Tier1m => "1m",
        }
    }

    pub fn decimal_tokens(&self) -> usize {
        match self {
            Self::Tier256k => 256_000,
            Self::Tier512k => 512_000,
            Self::Tier1m => 1_000_000,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "256k" | "256000" | "262144" => Some(Self::Tier256k),
            "512k" | "512000" | "524288" => Some(Self::Tier512k),
            "1m" | "1000000" | "1048576" => Some(Self::Tier1m),
            _ => None,
        }
    }
}

/// Track-B pre-execution permission policy (`design-v0-6-1.md` §2.1).
/// Track-A post-execution JEV anti-hallucination verification ALWAYS stays enabled regardless of this mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JevGuardMode {
    #[default]
    RequestReview,
    JevAutoJudge,
    Turbo,
}

impl JevGuardMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::RequestReview => "request_review",
            Self::JevAutoJudge => "jev_auto_judge",
            Self::Turbo => "turbo",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "request_review" | "request" | "review" | "ask" => Some(Self::RequestReview),
            "jev_auto_judge" | "jev" | "auto_judge" | "auto" => Some(Self::JevAutoJudge),
            "turbo" | "full" | "all" => Some(Self::Turbo),
            _ => None,
        }
    }
}

/// Orthogonal 6-dimensional task launch parameters (`design-v0-6-1.md` §6.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskLaunchParams {
    pub mode: ExecutionMode,
    pub model_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subagent_model_id: Option<String>,
    pub effort: ReasoningEffort,
    pub context_tier: ContextTier,
    #[serde(default)]
    pub jev_guard_mode: JevGuardMode,
}

/// Context budget helper parsing `"16K" | "32K" | "128K" | "256K" | "512K" | "1M"` or raw token counts.
pub struct ContextBudget;

impl ContextBudget {
    pub const STANDARD_TIERS: [&'static str; 6] = ["16K", "32K", "128K", "256K", "512K", "1M"];

    pub fn parse_context_tokens(raw: &str) -> Option<usize> {
        let norm = raw.trim().to_ascii_lowercase();
        match norm.as_str() {
            "16k" => Some(16_384),
            "32k" => Some(32_768),
            "64k" => Some(65_536),
            "128k" => Some(131_072),
            "256k" => Some(262_144),
            "512k" => Some(524_288),
            "1m" | "1024k" | "1mb" => Some(1_048_576),
            _ => norm.parse::<usize>().ok().filter(|&n| n > 0),
        }
    }

    /// Parses decimal token tiers (`256k` -> 256_000, `512k` -> 512_000, `1m` -> 1_000_000) for v0.6.0.
    pub fn parse_decimal_context_tokens(raw: &str) -> Option<usize> {
        let norm = raw.trim().to_ascii_lowercase();
        match norm.as_str() {
            "256k" => Some(256_000),
            "512k" => Some(512_000),
            "1m" => Some(1_000_000),
            _ => Self::parse_context_tokens(raw),
        }
    }

    /// Soft-clamps oversized context requests (`512K` / `1M`) on local VRAM-constrained models
    /// while permitting full budgets on long-context cloud models. Returns `(effective_tokens, was_clamped)`.
    pub fn clamp_for_model(
        requested_tokens: usize,
        is_local: bool,
        model_max_ctx: usize,
    ) -> (usize, bool) {
        if is_local && model_max_ctx > 0 && requested_tokens > model_max_ctx {
            (model_max_ctx, true)
        } else if !is_local && model_max_ctx > 0 && requested_tokens > model_max_ctx {
            (model_max_ctx, true)
        } else {
            (requested_tokens, false)
        }
    }
}

/// LAN collaboration role in the Workspace switcher (`design_v0_3.md` §3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamRole {
    #[default]
    Personal,
    Host,
    Peer,
}

/// Persistent or active team room profile metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamProfile {
    pub id: String,
    pub name: String,
    pub role: TeamRole,
    #[serde(default)]
    pub host_addr: Option<String>,
    #[serde(default)]
    pub invite_code: Option<String>,
    #[serde(default)]
    pub project_slug: Option<String>,
}

fn default_gateway_listen() -> String {
    format!("127.0.0.1:{DEFAULT_GATEWAY_PORT}")
}

fn default_true() -> bool {
    true
}

fn default_secret_store() -> String {
    "dpapi".to_string()
}

fn default_cooldown_429_secs() -> u64 {
    60
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayConfig {
    #[serde(default = "default_gateway_listen")]
    pub listen: String,
    #[serde(default = "default_true")]
    pub preflight_check: bool,
    #[serde(default = "default_secret_store")]
    pub secret_store: String,
    #[serde(default = "default_true")]
    pub privacy_masking: bool,
    #[serde(default = "default_true")]
    pub block_all_egress_in_offline: bool,
    #[serde(default = "default_cooldown_429_secs")]
    pub cooldown_429_secs: u64,
    #[serde(default = "default_true")]
    pub mask_private_ips: bool,
    #[serde(default = "default_true")]
    pub mask_cookies: bool,
    #[serde(default = "default_true")]
    pub mask_auth_tokens: bool,
    #[serde(default = "default_true")]
    pub mask_private_keys: bool,
    #[serde(default = "default_true")]
    pub mask_internal_domains: bool,
    #[serde(default)]
    pub custom_mask_domains: Vec<String>,
    #[serde(default)]
    pub custom_mask_terms: Vec<String>,
}

impl Default for GatewayConfig {
    fn default() -> Self {
        Self {
            listen: default_gateway_listen(),
            preflight_check: true,
            secret_store: default_secret_store(),
            privacy_masking: true,
            block_all_egress_in_offline: true,
            cooldown_429_secs: default_cooldown_429_secs(),
            mask_private_ips: true,
            mask_cookies: true,
            mask_auth_tokens: true,
            mask_private_keys: true,
            mask_internal_domains: true,
            custom_mask_domains: Vec::new(),
            custom_mask_terms: Vec::new(),
        }
    }
}

/// Default local Windows shell choice (`design-v0-6.md` §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowsShellKind {
    #[default]
    PowerShell,
    Cmd,
    GitBash,
}

impl WindowsShellKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PowerShell => "power_shell",
            Self::Cmd => "cmd",
            Self::GitBash => "git_bash",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "powershell" | "power_shell" | "pwsh" => Some(Self::PowerShell),
            "cmd" | "cmd.exe" | "command_prompt" => Some(Self::Cmd),
            "git_bash" | "git-bash" | "gitbash" | "bash" => Some(Self::GitBash),
            _ => None,
        }
    }
}

fn default_shell_backend() -> String {
    "auto".to_string()
}

fn default_wsl_distro() -> String {
    "kali-linux".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellConfig {
    #[serde(default = "default_shell_backend")]
    pub backend: String,
    #[serde(default = "default_wsl_distro")]
    pub wsl_distro: String,
    #[serde(default = "default_true")]
    pub prefer_wsl_native_fs: bool,
    #[serde(default)]
    pub wsl_proxy_inherit: bool,
    #[serde(default)]
    pub windows_shell: WindowsShellKind,
    #[serde(default = "default_true")]
    pub wsl_as_host_enabled: bool,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self {
            backend: default_shell_backend(),
            wsl_distro: default_wsl_distro(),
            prefer_wsl_native_fs: true,
            wsl_proxy_inherit: false,
            windows_shell: WindowsShellKind::PowerShell,
            wsl_as_host_enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillsConfig {
    pub dirs: Vec<String>,
    pub max_active_per_task: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_mirror_prefix: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderConfig {
    #[serde(default)]
    pub display_name: Option<String>,
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub api_key_ref: Option<String>,
    #[serde(default)]
    pub protocol: Option<String>,
    #[serde(default)]
    pub is_local: Option<bool>,
    #[serde(default)]
    pub models: Vec<String>,
}

impl ProviderConfig {
    /// Returns the preferred credential reference (`api_key_ref` if non-empty, else `api_key`).
    pub fn effective_key_ref(&self) -> &str {
        match self.api_key_ref.as_deref() {
            Some(r) if !r.trim().is_empty() => r.trim(),
            _ => self.api_key.trim(),
        }
    }

    pub fn parsed_secret_ref(&self) -> SecretRef {
        SecretRef::parse(self.effective_key_ref())
    }

    pub fn is_loopback(&self) -> bool {
        if let Some(explicit) = self.is_local {
            return explicit;
        }
        is_loopback_url(&self.base_url)
    }
}

/// Checks whether a URL targets loopback (`127.0.0.1`, `localhost`, or `[::1]`).
pub fn is_loopback_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let without_scheme = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
        .unwrap_or(&lower);
    let host_port = without_scheme.split('/').next().unwrap_or("");
    let host = if let Some(rest) = host_port.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

fn default_jev_api_url() -> String {
    "https://api.typesafe.ai/v1/systemone".to_string()
}

fn default_jev_model() -> String {
    "jev-latest".to_string()
}

fn default_confirm_threshold() -> f32 {
    0.85
}

fn default_verify_threshold() -> f32 {
    0.40
}

fn default_high_severity_score() -> f32 {
    7.0
}

fn default_general_judge_max_tokens() -> u32 {
    16_384
}

fn default_local_judge_max_tokens() -> u32 {
    32_768
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JudgeConfig {
    #[serde(default = "default_true")]
    pub hard_gate_first: bool,
    #[serde(default)]
    pub online_jev_enabled: bool,
    #[serde(default = "default_jev_api_url")]
    pub jev_api_url: String,
    #[serde(default = "default_confirm_threshold")]
    pub confirm_threshold: f32,
    #[serde(default = "default_verify_threshold")]
    pub verify_threshold: f32,
    #[serde(default)]
    pub double_sign_high_severity: bool,
    #[serde(default = "default_high_severity_score")]
    pub high_severity_score_threshold: f32,
    #[serde(default)]
    pub default_jev_guard_mode: JevGuardMode,
    #[serde(default)]
    pub chain: Vec<JudgeChainEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JudgeChainEntry {
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(flatten)]
    pub backend: JudgeBackendConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JudgeBackendConfig {
    TypeSafeJev {
        #[serde(default = "default_jev_api_url")]
        api_url: String,
        #[serde(default = "default_jev_model")]
        model: String,
        #[serde(default)]
        api_key_ref: String,
    },
    GeneralLlm {
        routing_group: String,
        #[serde(default)]
        use_server_json_schema: bool,
        #[serde(default = "default_general_judge_max_tokens")]
        max_output_tokens: u32,
        #[serde(default)]
        cross_vote: bool,
    },
    Local {
        base_url: String,
        model: String,
        #[serde(default = "default_local_judge_max_tokens")]
        max_output_tokens: u32,
        #[serde(default)]
        protocol: LocalJudgeProtocol,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalJudgeProtocol {
    #[default]
    OpenAiCompat,
    LocalSystemOne,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerConfig {
    pub name: String,
    pub transport: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub offline_safe: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
}

/// Supported routing strategies for Magpie-style agent/model routing groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingStrategy {
    QuotaFirst,
    #[default]
    SpeedFirst,
    DrainThenSwitch,
    SpecialtyMatch,
    Fallback,
}

impl RoutingStrategy {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "quota_first" => Some(Self::QuotaFirst),
            "speed_first" => Some(Self::SpeedFirst),
            "drain_then_switch" => Some(Self::DrainThenSwitch),
            "specialty_match" => Some(Self::SpecialtyMatch),
            "fallback" => Some(Self::Fallback),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::QuotaFirst => "quota_first",
            Self::SpeedFirst => "speed_first",
            Self::DrainThenSwitch => "drain_then_switch",
            Self::SpecialtyMatch => "specialty_match",
            Self::Fallback => "fallback",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentGroupConfig {
    pub strategy: String,
    #[serde(default)]
    pub members: Vec<AgentMemberConfig>,
}

impl AgentGroupConfig {
    pub fn parsed_strategy(&self) -> RoutingStrategy {
        RoutingStrategy::parse(&self.strategy).unwrap_or(RoutingStrategy::Fallback)
    }
}

fn default_max_ctx() -> usize {
    16_384
}

fn default_max_output_tokens() -> usize {
    2048
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentMemberConfig {
    pub kind: String,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_max_ctx")]
    pub max_ctx: usize,
    #[serde(default = "default_max_output_tokens")]
    pub max_output_tokens: usize,
    #[serde(default)]
    pub adapter: Option<String>,
    #[serde(default)]
    pub exec_env: Option<String>,
    #[serde(default)]
    pub max_concurrency: Option<usize>,
    #[serde(default)]
    pub specialties: Vec<String>,
    #[serde(default)]
    pub quota_limit: Option<u64>,
    #[serde(default)]
    pub priority: Option<u32>,
    #[serde(default)]
    pub api_key_ref: Option<String>,
}

/// Returns the Handler home directory, honoring `HANDLER_HOME` when set and non-empty
/// (isolating dev runs via `.handler-dev/` from production `~/.handler/`).
pub fn handler_home_dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("HANDLER_HOME") {
        let s = custom.to_string_lossy();
        if !s.trim().is_empty() {
            return PathBuf::from(custom);
        }
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        return PathBuf::from(home).join(".handler");
    }
    PathBuf::from(".handler")
}

/// Expands a leading `~` or `~/` using `HANDLER_HOME` (for `~/.handler` paths when set),
/// `HOME` (Unix/WSL), or `USERPROFILE` (Windows).
pub fn expand_tilde(raw: &str) -> PathBuf {
    let custom_home = std::env::var_os("HANDLER_HOME")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty());
    expand_tilde_with_handler_home(raw, custom_home.as_deref())
}

pub fn expand_tilde_with_handler_home(raw: &str, handler_home: Option<&Path>) -> PathBuf {
    if let Some(custom) = handler_home {
        if raw == "~/.handler" || raw == "~\\.handler" {
            return custom.to_path_buf();
        }
        if let Some(rest) = raw
            .strip_prefix("~/.handler/")
            .or_else(|| raw.strip_prefix("~/.handler\\"))
            .or_else(|| raw.strip_prefix("~\\.handler\\"))
            .or_else(|| raw.strip_prefix("~\\.handler/"))
        {
            return custom.join(rest);
        }
    }
    if raw == "~" || raw.starts_with("~/") || raw.starts_with("~\\") {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            let home_path = PathBuf::from(home);
            if raw.len() == 1 {
                return home_path;
            }
            return home_path.join(&raw[2..]);
        }
    }
    PathBuf::from(raw)
}

/// Returns `true` when `path` points to a WSL network share (`\\wsl.localhost\...` or `\\wsl$\...`).
pub fn is_wsl_unc_path(path: &Path) -> bool {
    let raw = path.to_string_lossy().to_ascii_lowercase();
    raw.starts_with(r"\\wsl.localhost\") || raw.starts_with(r"\\wsl$\")
}

/// Resolves a configured host or Linux WSL path to a host-accessible `PathBuf`:
/// - `~` / `~/.handler/...` uses `expand_tilde`
/// - On Windows, `/home/...` (or any Unix root path `/...`) maps to `\\wsl.localhost\<wsl_distro>\...`
pub fn resolve_host_path_for_os(raw_path: &str, wsl_distro: &str) -> PathBuf {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return handler_home_dir().join("workspaces");
    }
    if trimmed.starts_with('~') {
        return expand_tilde(trimmed);
    }
    if cfg!(windows) && trimmed.starts_with('/') {
        let distro = if wsl_distro.trim().is_empty() {
            "kali-linux"
        } else {
            wsl_distro.trim()
        };
        let rel = trimmed.trim_start_matches('/').replace('/', "\\");
        return if rel.is_empty() {
            PathBuf::from(format!(r"\\wsl.localhost\{distro}"))
        } else {
            PathBuf::from(format!(r"\\wsl.localhost\{distro}\{rel}"))
        };
    }
    PathBuf::from(trimmed)
}
