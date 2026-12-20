//! Headless non-interactive execution (`handler exec <prompt>`).
//!
//! Runs directly on the unified `HandlerRuntime` (or dispatches live into Handler Desktop
//! when `--via-desktop` is set), streaming tokens/tools live while keeping `--json` stdout
//! strictly pure machine-readable JSON.

use crate::assets::{launch_via_desktop, open_unified_runtime};
use anyhow::Result;
use clap::Args;
use handler_core::{ExecutionMode, ProjectMode, ReasoningEffort, Workspace};
use handler_runtime::{PromptProfile, RuntimeClientSurface, RuntimeEvent, TurnRequest};
use serde_json::json;
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone, Args)]
pub struct ExecArgs {
    /// Prompt or task instruction to execute non-interactively
    pub prompt: String,
    /// Project mode (`src`, `pentest`, `ctf`, `audit`)
    #[arg(long, default_value = "pentest")]
    pub mode: String,
    /// Agent execution mode (`fast`, `solo`, `master-worker`, `swarm`)
    #[arg(long, default_value = "solo")]
    pub exec_mode: String,
    /// Model override (e.g. `deepseek-chat`, `magpie:auto/deepseek-chat`)
    #[arg(short = 'm', long)]
    pub model: Option<String>,
    /// Target URL, host, or binary path
    #[arg(long, default_value = "")]
    pub target: String,
    /// Workspace directory (defaults to current working directory)
    #[arg(short = 'C', long)]
    pub workspace: Option<PathBuf>,
    /// Resume an existing run/thread ID instead of creating a new thread
    #[arg(long)]
    pub run_id: Option<String>,
    /// Path to `handler.toml` (auto-discovers Desktop's config if omitted)
    #[arg(long, default_value = "handler.toml")]
    pub config: PathBuf,
    /// Use Guided small-model prompt profile (`/small-model`)
    #[arg(long, default_value_t = false)]
    pub small_model: bool,
    /// Codex-style full-auto execution (non-interactive auto-approve inside workspace)
    #[arg(long, default_value_t = false)]
    pub full_auto: bool,
    /// Dispatch and stream this task directly inside the running Handler Desktop GUI (`127.0.0.1:6522`)
    #[arg(long, default_value_t = false)]
    pub via_desktop: bool,
    /// Maximum ReAct tool steps per turn
    #[arg(long)]
    pub max_steps: Option<usize>,
    /// Optional disk evidence file for deterministic JEV dual-lock verification
    #[arg(long)]
    pub evidence: Option<PathBuf>,
    /// Optional regex required inside disk evidence for JEV verification
    #[arg(long)]
    pub expected_regex: Option<String>,
    /// Emit machine-readable JSON output to stdout
    #[arg(long, default_value_t = false)]
    pub json: bool,
}

pub async fn run_exec(args: ExecArgs) -> Result<()> {
    let ws_root = args
        .workspace
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    // Optional live Desktop dispatch mode (`--via-desktop`)
    if args.via_desktop {
        let res = launch_via_desktop(
            &ws_root,
            args.run_id.as_deref(),
            &args.target,
            &args.prompt,
            args.model.as_deref(),
            true,
        )
        .await?;
        if args.json {
            println!("{}", serde_json::to_string_pretty(&res)?);
        } else {
            println!(
                "[Handler Desktop Linked | run_id={}]",
                res.get("run_id").and_then(|v| v.as_str()).unwrap_or("-")
            );
            if let Some(snippet) = res.get("last_assistant_snippet").and_then(|v| v.as_str()) {
                println!("{snippet}");
            }
        }
        return Ok(());
    }

    let mut ws = Workspace::open(&ws_root)
        .or_else(|_| Workspace::open(&ws_root.join("handler_exec")))
        .or_else(|_| Workspace::init(&ws_root, "handler_exec"))?;
    let project_mode = parse_project_mode(&args.mode);
    if ws.config().project_mode != project_mode {
        let _ = ws.set_project_mode(project_mode);
    }

    let (runtime, _assets) = open_unified_runtime(Some(&args.config), ws)?;
    let thread = if let Some(ref rid) = args.run_id {
        runtime.resume_thread(rid)?
    } else {
        runtime.start_thread(&args.target, &args.prompt)?
    };

    let profile = if args.small_model {
        PromptProfile::Guided
    } else {
        PromptProfile::Minimal
    };

    // Live streaming event consumer for text mode (never spawns in `--json` mode!)
    let stream_task = if args.json {
        None
    } else {
        let mut rx = runtime.subscribe();
        Some(tokio::spawn(async move {
            let mut printed_delta = false;
            while let Ok(ev) = rx.recv().await {
                match ev {
                    RuntimeEvent::ItemStarted { kind, title, .. } if kind == "tool" => {
                        if printed_delta {
                            eprintln!();
                            printed_delta = false;
                        }
                        eprintln!("\x1b[35m[TOOL]\x1b[0m {title}");
                    }
                    RuntimeEvent::ItemCompleted { summary, .. } if summary.contains("ms") => {
                        eprintln!("\x1b[90m  -> {summary}\x1b[0m");
                    }
                    RuntimeEvent::ItemDelta { delta, .. } => {
                        print!("{delta}");
                        let _ = std::io::stdout().flush();
                        printed_delta = true;
                    }
                    RuntimeEvent::TurnCompleted { .. } | RuntimeEvent::TurnInterrupted { .. } => {
                        if printed_delta {
                            println!();
                        }
                        break;
                    }
                    _ => {}
                }
            }
            printed_delta
        }))
    };

    let outcome = runtime
        .run_turn(TurnRequest {
            thread_id: thread.thread_id.clone(),
            prompt: args.prompt.clone(),
            target: if args.target.is_empty() {
                None
            } else {
                Some(args.target.clone())
            },
            execution_mode: Some(parse_exec_mode(&args.exec_mode)),
            reasoning_effort: Some(ReasoningEffort::High),
            prompt_profile: profile,
            evidence_path: args
                .evidence
                .as_ref()
                .map(|p| p.to_string_lossy().to_string()),
            expected_regex: args.expected_regex.clone(),
            model: args.model.clone(),
            max_steps: args.max_steps,
        })
        .await?;

    let streamed = match stream_task {
        Some(h) => h.await.unwrap_or(false),
        None => false,
    };
    let manifest = runtime.capability_manifest(RuntimeClientSurface::CliExec);

    if args.json {
        let payload = json!({
            "ok": true,
            "surface": manifest.surface,
            "runtime_version": manifest.runtime_version,
            "thread": thread,
            "outcome": outcome,
            "capabilities": manifest,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        if !streamed {
            println!("{}", outcome.final_text);
        }
        eprintln!(
            "\x1b[90m[Handler v{} | exec | mode={:?} | thread={} | steps={} | {}ms | cache_hits={}]\x1b[0m",
            manifest.runtime_version,
            project_mode,
            outcome.thread_id,
            outcome.steps_executed,
            outcome.elapsed_ms,
            outcome.cache_hits
        );
        if let Some(ref binding) = outcome.jev_binding {
            println!(
                "JEV Confirmed: id={} sha256={} path={}",
                binding.jev_verdict_id, binding.evidence_sha256, binding.evidence_path
            );
        }
    }

    runtime.execd.shutdown().await;
    Ok(())
}

fn parse_project_mode(raw: &str) -> ProjectMode {
    match raw.trim().to_ascii_lowercase().as_str() {
        "src" => ProjectMode::Src,
        "ctf" => ProjectMode::Ctf,
        "audit" => ProjectMode::Audit,
        _ => ProjectMode::Pentest,
    }
}

fn parse_exec_mode(raw: &str) -> ExecutionMode {
    match raw.trim().to_ascii_lowercase().as_str() {
        "fast" => ExecutionMode::Fast,
        "master-worker" | "master_worker" => ExecutionMode::MasterWorker,
        "swarm" => ExecutionMode::Swarm,
        _ => ExecutionMode::Solo,
    }
}
