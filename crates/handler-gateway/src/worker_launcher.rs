use std::collections::BTreeMap;
use std::path::Path;

use handler_core::{
    build_allowlisted_env, PermissionCeiling, ProcessTerminationRecord, ToolActionCategory,
};
use handler_runner::{
    configure_isolated_process_group, terminate_process_tree_confirmed, DEFAULT_STOP_GRACE_SECS,
};
use tokio::process::{Child, Command};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Legacy constant kept for backwards compatibility; v0.6.5 enforces a strict allowlist via
/// `handler_core::SUBPROCESS_ENV_ALLOWLIST` + `cmd.env_clear()` (`design-v0-6-5.md` §5.2, H-07).
pub const STRIPPED_ENV_PREFIXES: &[&str] = &[
    "ANTHROPIC_",
    "CLAUDE_",
    "OPENAI_",
    "AWS_",
    "AZURE_",
    "GCP_",
    "GOOGLE_",
    "GH_",
    "GITHUB_",
    "DEEPSEEK_",
    "XAI_",
];

/// Parameters injected into every external worker CLI subprocess routed through the Handler gateway.
#[derive(Debug, Clone)]
pub struct IsolatedWorkerEnvSpec {
    pub gateway_base_url: String,
    pub gateway_token: String,
    pub run_id: String,
    pub task_id: String,
    pub dispatch_id: String,
    pub cli_command: String,
    pub mcp_profile: Option<String>,
    pub permission_ceiling: PermissionCeiling,
    /// Enable Handler v0.8.0 Armory Projection (`127.0.0.1:6522/mcp` + `minimal.md`/`guided.md` + `h.py`).
    pub armory_projection: bool,
    /// Aggregated MCP gateway URL (defaults to `http://127.0.0.1:6522/mcp` when `armory_projection` is enabled).
    pub mcp_gateway_url: Option<String>,
    /// Projected prompt profile (`"minimal"` or `"guided"`).
    pub prompt_profile: Option<String>,
    /// Role affinity tags (`["commander", "soldier", "reviewer"]`).
    pub role_affinity: Vec<String>,
    /// Optional bound execution host (`wsl_kali` / `host_local` / `ssh:*`).
    pub bound_host: Option<String>,
    /// Optional per-CLI concurrency limit.
    pub max_concurrency: Option<usize>,
}

/// Files materialized into an external CLI's isolated working directory by Armory Projection (`v0.8.0`).
#[derive(Debug, Clone)]
pub struct ArmoryProjectionBundle {
    pub instructions_path: std::path::PathBuf,
    pub h_sdk_path: std::path::PathBuf,
    pub mcp_gateway_url: String,
    pub prompt_profile: String,
    pub auth_status_badge: &'static str,
}

impl IsolatedWorkerEnvSpec {
    pub fn with_defaults(
        gateway_base_url: impl Into<String>,
        gateway_token: impl Into<String>,
        run_id: impl Into<String>,
        task_id: impl Into<String>,
        dispatch_id: impl Into<String>,
        cli_command: impl Into<String>,
    ) -> Self {
        let cli = cli_command.into();
        let default_profile = handler_core::ExternalCliArmoryConfig::default_profile_for_cli(&cli);
        Self {
            gateway_base_url: gateway_base_url.into(),
            gateway_token: gateway_token.into(),
            run_id: run_id.into(),
            task_id: task_id.into(),
            dispatch_id: dispatch_id.into(),
            cli_command: cli,
            mcp_profile: None,
            permission_ceiling: PermissionCeiling::RequestReview,
            armory_projection: true,
            mcp_gateway_url: Some("http://127.0.0.1:6522/mcp".to_string()),
            prompt_profile: Some(default_profile.to_string()),
            role_affinity: vec!["soldier".to_string()],
            bound_host: Some("host_local".to_string()),
            max_concurrency: Some(2),
        }
    }
}

/// Resolves the UI/runtime auth status badge for an external CLI (`v0.8.0` §2.2):
/// when routed through Handler's local gateway (`:6520/v1`), official cloud login is unnecessary
/// so the badge reports `网关代理就绪` instead of `认证未知`.
pub fn resolve_external_cli_auth_badge(gateway_enabled: bool, native_logged_in: bool) -> &'static str {
    if gateway_enabled {
        "网关代理就绪"
    } else if native_logged_in {
        "官方已认证"
    } else {
        "认证未知"
    }
}

/// Materializes Armory Projection artifacts (`AGENTS.md` / `CLAUDE.md` matching `minimal.md`/`guided.md`
/// plus `h.py` SDK) inside the isolated working directory before spawning an external CLI.
pub fn materialize_armory_projection(
    work_dir: &Path,
    spec: &IsolatedWorkerEnvSpec,
    minimal_md: &str,
    guided_md: &str,
    h_py_source: &str,
) -> std::io::Result<ArmoryProjectionBundle> {
    std::fs::create_dir_all(work_dir)?;
    let profile = spec
        .prompt_profile
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s == "minimal" || s == "guided")
        .unwrap_or_else(|| {
            handler_core::ExternalCliArmoryConfig::default_profile_for_cli(&spec.cli_command)
                .to_string()
        });

    let profile_body = if profile == "guided" {
        guided_md
    } else {
        minimal_md
    };

    let cli_low = spec.cli_command.to_ascii_lowercase();
    let instr_filename = if cli_low.contains("claude") {
        "CLAUDE.md"
    } else {
        "AGENTS.md"
    };
    let mcp_url = spec
        .mcp_gateway_url
        .clone()
        .unwrap_or_else(|| "http://127.0.0.1:6522/mcp".to_string());
    let instr_path = work_dir.join(instr_filename);
    let projected_doc = format!(
        "<!-- Handler v0.8.0 Armory Projection | profile={profile} | mcp={mcp_url} -->\n\
         {profile_body}\n\n\
         ## Handler Armory Projection Runtime\n\
         - LLM Gateway: `{}/v1` (网关代理就绪)\n\
         - MCP Aggregated Gateway: `{mcp_url}` (L4 容错护盾已开启)\n\
         - Python Code Mode SDK: `import h` (`./h.py`)\n",
        spec.gateway_base_url.trim_end_matches('/')
    );
    std::fs::write(&instr_path, projected_doc)?;

    let h_sdk_path = work_dir.join("h.py");
    std::fs::write(&h_sdk_path, h_py_source)?;

    Ok(ArmoryProjectionBundle {
        instructions_path: instr_path,
        h_sdk_path,
        mcp_gateway_url: mcp_url,
        prompt_profile: profile,
        auth_status_badge: resolve_external_cli_auth_badge(true, false),
    })
}

/// Computes the strictly allowlisted environment map (`H-07`) with zero host secret leakage.
/// Only OS baseline vars (`PATH`, `HOME`/`USERPROFILE`, `TEMP`, `LANG`, etc.) + explicit Handler gateway
/// routing vars are present; arbitrary host secrets are never inherited.
pub fn build_isolated_env_map(
    inherited: &BTreeMap<String, String>,
    spec: &IsolatedWorkerEnvSpec,
) -> BTreeMap<String, String> {
    let gw_root = spec.gateway_base_url.trim_end_matches('/');
    let mut injected = BTreeMap::new();
    injected.insert("ANTHROPIC_BASE_URL".to_string(), gw_root.to_string());
    injected.insert("ANTHROPIC_API_KEY".to_string(), spec.gateway_token.clone());
    injected.insert("OPENAI_BASE_URL".to_string(), format!("{gw_root}/v1"));
    injected.insert("OPENAI_API_KEY".to_string(), spec.gateway_token.clone());
    injected.insert("HANDLER_GATEWAY_URL".to_string(), gw_root.to_string());
    injected.insert("HANDLER_RUN_TOKEN".to_string(), spec.gateway_token.clone());
    injected.insert("HANDLER_RUN_ID".to_string(), spec.run_id.clone());
    injected.insert("HANDLER_TASK_ID".to_string(), spec.task_id.clone());
    injected.insert("HANDLER_DISPATCH_ID".to_string(), spec.dispatch_id.clone());
    injected.insert("HANDLER_CLI_COMMAND".to_string(), spec.cli_command.clone());
    injected.insert(
        "HANDLER_PERMISSION_CEILING".to_string(),
        spec.permission_ceiling.as_str().to_string(),
    );
    if spec.armory_projection {
        let mcp_url = spec
            .mcp_gateway_url
            .clone()
            .unwrap_or_else(|| "http://127.0.0.1:6522/mcp".to_string());
        injected.insert("HANDLER_ARMORY_PROJECTION".to_string(), "1".to_string());
        injected.insert("HANDLER_MCP_ENDPOINT".to_string(), mcp_url);
        injected.insert(
            "HANDLER_PROMPT_PROFILE".to_string(),
            spec.prompt_profile
                .clone()
                .unwrap_or_else(|| "minimal".to_string()),
        );
        injected.insert("HANDLER_AUTH_STATUS".to_string(), "网关代理就绪".to_string());
    }
    if let Some(ref profile) = spec.mcp_profile {
        if !profile.trim().is_empty() {
            injected.insert(
                "HANDLER_MCP_PROFILE".to_string(),
                profile.trim().to_string(),
            );
            injected
                .entry("HANDLER_MCP_ENDPOINT".to_string())
                .or_insert_with(|| format!("{gw_root}/mcp?profile={}", profile.trim()));
        }
    }
    build_allowlisted_env(inherited, &injected)
}

/// Validates `PermissionCeiling` before constructing an external worker CLI command (`H-07`).
pub fn check_worker_launch_ceiling(
    ceiling: PermissionCeiling,
    work_dir: &Path,
    workspace_root: Option<&Path>,
) -> Result<(), String> {
    let decision = ceiling.evaluate_action(
        ToolActionCategory::ExternalCli,
        Some(work_dir),
        workspace_root,
    );
    if !decision.allowed {
        return Err(decision.reason);
    }
    Ok(())
}

/// Builds an isolated hidden `tokio::process::Command` with `env_clear()` + allowlisted environment
/// and isolated process-group configuration for reliable process-tree teardown (`H-07` & `H-06`).
pub fn build_isolated_worker_command(
    program: &str,
    args: &[&str],
    work_dir: &Path,
    spec: &IsolatedWorkerEnvSpec,
) -> Command {
    let inherited: BTreeMap<String, String> = std::env::vars().collect();
    let env_map = build_isolated_env_map(&inherited, spec);

    let mut cmd = Command::new(program);
    cmd.args(args)
        .current_dir(work_dir)
        .env_clear()
        .envs(env_map)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    configure_isolated_process_group(&mut cmd);

    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    cmd
}

/// Terminates a spawned worker process and its descendant process tree with real exit confirmation (`H-06`).
pub async fn kill_process_tree(child: &mut Child) -> ProcessTerminationRecord {
    terminate_process_tree_confirmed(child, DEFAULT_STOP_GRACE_SECS, "worker_cancel").await
}
