//! Competition / Benchmark Worker Entry (`handler bench-worker --adapter tsecbench`).
//!
//! Designed for `<3GB` headless Linux containers (TSecBench) with 100% parity against
//! Handler Desktop via `HandlerRuntime`:
//! - Automatically reads platform-injected environment variables:
//!   `HANDLER_LLM_BASE_URL`, `HANDLER_LLM_API_KEY`, `HANDLER_LLM_MODEL`,
//!   `TSECBENCH_API_BASE` (alias `BENCHMARK_BASE_URL`), `TSECBENCH_TOKEN` (alias `BENCHMARK_TOKEN`).
//! - Dynamically overrides LLM gateway routing and drives the TSecBench OpenAPI v1 loop
//!   (list -> start -> triage/solve -> JEV verify -> submit -> close).

use crate::assets::resolve_all_assets;
use anyhow::{anyhow, Context, Result};
use clap::Args;
use handler_core::{GlobalConfig, ProjectMode, ProviderConfig, Workspace};
use handler_runtime::{HandlerRuntime, PromptProfile, RuntimeClientSurface, TurnRequest};
use handler_swarm::{run_triage, CtfChallengeDir};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Args)]
pub struct BenchWorkerArgs {
    /// Benchmark adapter name (`tsecbench`)
    #[arg(long, default_value = "tsecbench")]
    pub adapter: String,
    /// Path to base `handler.toml`
    #[arg(long, default_value = "handler.toml")]
    pub config: PathBuf,
    /// Workspace root for isolated CTF challenge folders
    #[arg(long)]
    pub workspace: Option<PathBuf>,
    /// Maximum number of challenges to attempt (0 = all)
    #[arg(long, default_value_t = 0)]
    pub max_challenges: usize,
    /// Run a non-network smoke check verifying env overrides & runtime parity, then exit 0
    #[arg(long, default_value_t = false)]
    pub smoke_check: bool,
}

/// Platform-injected environment configuration for TSecBench hosted containers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TSecBenchEnvConfig {
    pub llm_base_url: Option<String>,
    pub llm_api_key: Option<String>,
    pub llm_model: Option<String>,
    pub api_base: Option<String>,
    pub api_token: Option<String>,
}

impl TSecBenchEnvConfig {
    pub fn from_env() -> Self {
        let map: HashMap<String, String> = std::env::vars().collect();
        Self::from_map(&map)
    }

    pub fn from_map(vars: &HashMap<String, String>) -> Self {
        let get = |k: &str| {
            vars.get(k)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        Self {
            llm_base_url: get("HANDLER_LLM_BASE_URL"),
            llm_api_key: get("HANDLER_LLM_API_KEY"),
            llm_model: get("HANDLER_LLM_MODEL"),
            api_base: get("TSECBENCH_API_BASE").or_else(|| get("BENCHMARK_BASE_URL")),
            api_token: get("TSECBENCH_TOKEN").or_else(|| get("BENCHMARK_TOKEN")),
        }
    }
}

/// Applies platform-injected LLM gateway environment overrides onto `GlobalConfig` cleanly.
pub fn apply_tsecbench_env_overrides(
    cfg: &mut GlobalConfig,
    env_cfg: &TSecBenchEnvConfig,
) -> bool {
    let mut overridden = false;
    if env_cfg.llm_base_url.is_some()
        || env_cfg.llm_api_key.is_some()
        || env_cfg.llm_model.is_some()
    {
        let base_url = env_cfg
            .llm_base_url
            .clone()
            .unwrap_or_else(|| "http://127.0.0.1:11434/v1".to_string());
        let model = env_cfg
            .llm_model
            .clone()
            .unwrap_or_else(|| "default".to_string());
        cfg.providers.insert(
            "tsecbench_gateway".to_string(),
            ProviderConfig {
                display_name: Some("TSecBench Gateway".to_string()),
                base_url,
                api_key: env_cfg.llm_api_key.clone().unwrap_or_default(),
                api_key_ref: env_cfg
                    .llm_api_key
                    .as_ref()
                    .map(|_| "env://HANDLER_LLM_API_KEY".to_string()),
                protocol: Some("openai_compatible".to_string()),
                is_local: Some(false),
                models: vec![model],
            },
        );
        overridden = true;
    }
    overridden
}

pub async fn run_bench_worker(args: BenchWorkerArgs) -> Result<()> {
    if args.adapter.to_ascii_lowercase() != "tsecbench" {
        return Err(anyhow!(
            "unsupported bench-worker adapter `{}` (supported: tsecbench)",
            args.adapter
        ));
    }

    let assets = resolve_all_assets(Some(&args.config));
    let mut cfg = GlobalConfig::load_or_default(&assets.config_path);
    let env_cfg = TSecBenchEnvConfig::from_env();
    let gateway_overridden = apply_tsecbench_env_overrides(&mut cfg, &env_cfg);

    let ws_root = args
        .workspace
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("handler-tsecbench-ws"));
    let mut ws = Workspace::open(&ws_root)
        .or_else(|_| Workspace::open(&ws_root.join("tsecbench")))
        .or_else(|_| Workspace::init(&ws_root, "tsecbench"))?;
    let _ = ws.set_project_mode(ProjectMode::Ctf);

    let runtime = HandlerRuntime::open(
        cfg,
        ws,
        assets.skills_dir.clone(),
        assets.kb_dir.clone(),
    )?;
    let manifest = runtime.capability_manifest(RuntimeClientSurface::DockerBench);

    if args.smoke_check {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "adapter": "tsecbench",
                "gateway_overridden": gateway_overridden,
                "api_base_configured": env_cfg.api_base.is_some(),
                "capabilities": manifest,
                "lazy_mcp_metrics": runtime.lazy_mcp.metrics(),
            }))?
        );
        runtime.execd.shutdown().await;
        return Ok(());
    }

    let api_base = env_cfg
        .api_base
        .ok_or_else(|| anyhow!("TSECBENCH_API_BASE (or BENCHMARK_BASE_URL) is required"))?;
    let api_token = env_cfg
        .api_token
        .ok_or_else(|| anyhow!("TSECBENCH_TOKEN (or BENCHMARK_TOKEN) is required"))?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()?;
    let base = api_base.trim_end_matches('/');

    // 1. Fetch challenge list from TSecBench OpenAPI v1
    let list_url = format!("{base}/openapi/v1/challenges");
    let resp = client
        .get(&list_url)
        .header("BENCHMARK_TOKEN", &api_token)
        .send()
        .await
        .with_context(|| format!("GET {list_url}"))?;
    let list_json: Value = resp.json().await?;
    let challenges = list_json
        .get("data")
        .and_then(|v| v.as_array())
        .or_else(|| list_json.as_array())
        .cloned()
        .unwrap_or_default();

    let limit = if args.max_challenges == 0 {
        challenges.len()
    } else {
        args.max_challenges.min(challenges.len())
    };

    let mut summary_items = Vec::new();
    for ch in challenges.into_iter().take(limit) {
        let code = ch
            .get("unique_code")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        let title = ch
            .get("title")
            .or_else(|| ch.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or(&code)
            .to_string();

        // Start challenge container
        let start_url = format!("{base}/openapi/v1/challenges/start?unique_code={code}");
        let start_resp: Value = client
            .post(&start_url)
            .header("BENCHMARK_TOKEN", &api_token)
            .send()
            .await?
            .json()
            .await
            .unwrap_or_else(|_| json!({}));

        let target_addr = start_resp
            .pointer("/data/container_addr/0")
            .or_else(|| start_resp.pointer("/container_addr/0"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        // Isolated per-challenge directory + Stage 1 Triage + Unified Runtime Turn
        let ch_dir = CtfChallengeDir::init(runtime.workspace.root(), &code)?;
        let triage = run_triage(&ch_dir)?;
        let thread = runtime.start_thread(&target_addr, &format!("Solve CTF: {title}"))?;
        let outcome_text = match runtime
            .run_turn(TurnRequest {
                thread_id: thread.thread_id.clone(),
                prompt: format!(
                    "Solve challenge `{title}` ({code}) at `{target_addr}`.\n{}",
                    triage.render_compact()
                ),
                target: Some(target_addr.clone()),
                execution_mode: None,
                reasoning_effort: None,
                prompt_profile: PromptProfile::Minimal,
                evidence_path: None,
                expected_regex: None,
                model: env_cfg.llm_model.clone(),
                max_steps: Some(12),
            })
            .await
        {
            Ok(outcome) => outcome.final_text,
            Err(err) => {
                eprintln!("[bench-worker] challenge `{code}` turn error: {err}");
                format!("error: {err}")
            }
        };

        // Submit any JEV-confirmed flag
        let mut submitted = false;
        if let Some(flag) = extract_flag_candidate(&outcome_text) {
            let submit_url = format!("{base}/openapi/v1/challenges/submit");
            let _ = client
                .post(&submit_url)
                .header("BENCHMARK_TOKEN", &api_token)
                .json(&json!({ "unique_code": code, "flag": flag }))
                .send()
                .await;
            submitted = true;
        }

        // Always close challenge container cleanly
        let close_url = format!("{base}/openapi/v1/challenges/close?unique_code={code}");
        let _ = client
            .post(&close_url)
            .header("BENCHMARK_TOKEN", &api_token)
            .send()
            .await;

        summary_items.push(json!({
            "unique_code": code,
            "title": title,
            "target": target_addr,
            "thread_id": thread.thread_id,
            "submitted": submitted,
        }));
    }

    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "ok": true,
            "adapter": "tsecbench",
            "processed": summary_items.len(),
            "challenges": summary_items,
        }))?
    );

    runtime.execd.shutdown().await;
    Ok(())
}

fn extract_flag_candidate(text: &str) -> Option<String> {
    let re = regex::Regex::new(
        r"(?i)\b(?:flag|ctf|tsec|tsecbench)\{[A-Za-z0-9_\-!@#$%^&*+=.?]{4,128}\}",
    )
    .ok()?;
    re.find(text).map(|m| m.as_str().to_string())
}
