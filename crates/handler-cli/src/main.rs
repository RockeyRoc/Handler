//! Handler v0.8.0 Unified CLI (Codex Paradigm — 8 High-Cohesion Commands).
//!
//! 1. `handler` (no args)        -> Full-screen interactive `ratatui` TUI
//! 2. `handler exec <prompt>`    -> Non-interactive headless execution on `HandlerRuntime`
//! 3. `handler resume [run_id]`  -> Resume any CLI / Desktop historical thread from shared SQLite
//! 4. `handler desktop`          -> Launch or focus Handler Desktop on current workspace
//! 5. `handler doctor`           -> Compact colored diagnostics (LLM, WSL/Docker, 18 MCPs, 5 KBs, execd)
//! 6. `handler mcp`              -> MCP registry, start/stop, Lazy schema search, `stdio-to-http` bridge
//! 7. `handler team`             -> LAN Teamserver (Host) start/stop & Peer connection diagnostics
//! 8. `handler bench-worker`     -> Competition / benchmark adapter (`--adapter tsecbench`)
//!
//! Tracing logs are directed strictly to `stderr` (quiet by default unless `HANDLER_LOG` is set)
//! so TUI rendering and stdout JSON pipelines are never polluted.

use anyhow::{anyhow, Context, Result};
use clap::{Parser, Subcommand};
use handler_cli::v080_cmd::{
    handle_agent, handle_company, handle_concurrency, handle_config, handle_finding, handle_guard,
    handle_kb, handle_project, handle_proxy, AgentSubcommand, CompanySubcommand,
    ConcurrencySubcommand, ConfigSubcommand, FindingSubcommand, GuardSubcommand, KbSubcommand,
    ProjectSubcommand, ProxySubcommand,
};
use handler_cli::{
    focus_desktop_session, open_unified_runtime, run_bench, run_bench_worker, run_doctor, run_exec,
    run_tui, BenchArgs, BenchWorkerArgs, DoctorArgs, ExecArgs, TuiOptions,
};
use handler_collab::{collab_routes, CollabHub, CollabPeerClient};
use handler_core::Workspace;
use handler_server::AppServer;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, Parser)]
#[command(
    name = "handler",
    version,
    about = "Handler v0.8.0 — Autonomous Offensive Security Engine (Unified CLI × Desktop × Docker)"
)]
struct Cli {
    /// Path to `handler.toml` (auto-discovers Desktop's config if omitted)
    #[arg(long, global = true, default_value = "handler.toml")]
    config: PathBuf,

    /// Workspace path override (Codex `-C` alias; defaults to current directory)
    #[arg(short = 'C', long, global = true)]
    workspace: Option<PathBuf>,

    /// Active model override (Codex `-m` alias)
    #[arg(short = 'm', long, global = true)]
    model: Option<String>,

    /// Optional initial prompt to open directly in interactive TUI (like `codex "prompt"`)
    prompt: Option<String>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Print the same local, redacted CTF board as Desktop. No provider or connection required.
    CtfBoard,
    /// Non-interactive headless execution on unified HandlerRuntime
    Exec(ExecArgs),

    /// Attach to a live session managed by `handler-server` (`127.0.0.1:6522`) using full or 6-char short ID
    Attach {
        /// Full thread ID or 6-character short code (e.g. `#d678a6`)
        short_id: String,
        /// App-Server base URL (defaults to `http://127.0.0.1:6522`)
        #[arg(long, default_value = "http://127.0.0.1:6522")]
        server: String,
    },

    /// Resume an existing CLI or Desktop session by run/thread ID (shared SQLite graph)
    Resume {
        /// Optional thread/run ID; omit to list recent sessions
        run_id: Option<String>,
        /// Immediately resume the most recent thread in interactive TUI (Codex `--last` parity)
        #[arg(long, default_value_t = false)]
        last: bool,
        /// Launch interactive TUI directly on the resumed thread
        #[arg(long, default_value_t = false)]
        tui: bool,
    },

    /// Launch or focus Handler Desktop on the current workspace (live via 127.0.0.1:6522)
    #[command(alias = "open")]
    Desktop {
        /// Optional thread/run ID to focus
        #[arg(long)]
        run_id: Option<String>,
    },

    /// Run built-in 100x performance benchmark suite (execd, native FS, cache, parallel JoinSet, Lazy MCP)
    Bench(BenchArgs),

    /// One-shot colored environment check (LLM, Desktop link, WSL/Docker, 18 MCPs, 5 KBs, execd)
    Doctor(DoctorArgs),

    /// Manage MCP servers, Lazy schema search, and `stdio-to-http` bridge
    Mcp {
        #[command(subcommand)]
        command: McpSubcommand,
    },

    /// LAN Red Team Teamserver (Host) & Peer connection diagnostics
    Team {
        #[command(subcommand)]
        command: TeamSubcommand,
    },

    /// Competition & benchmark worker adapter (`--adapter tsecbench`)
    BenchWorker(BenchWorkerArgs),

    /// Manage shared `<HANDLER_HOME>/config.toml` (CLI × Desktop single source of truth)
    Config {
        #[command(subcommand)]
        command: ConfigSubcommand,
    },

    /// Manage `:6521` Unified Egress Proxy, compat-path toggle, and Traffic Replay
    Proxy {
        #[command(subcommand)]
        command: ProxySubcommand,
    },

    /// Three-tier FTS5/BM25 Knowledge Base & external KB sources
    Kb {
        #[command(subcommand)]
        command: KbSubcommand,
    },

    /// Manage 13 built-in agents (with Overlay) and custom agents
    Agent {
        #[command(subcommand)]
        command: AgentSubcommand,
    },

    /// ARTEX-grade Pentest / SRC project views (dashboard/tasks/findings/assets/graph)
    Project {
        #[command(subcommand)]
        command: ProjectSubcommand,
    },

    /// Manage enterprise scope rules (`新增企业` auto-claim + ScopeGuard sync)
    Company {
        #[command(subcommand)]
        command: CompanySubcommand,
    },

    /// Trigger finding Retest or Deepen actions
    Finding {
        #[command(subcommand)]
        command: FindingSubcommand,
    },

    /// AST `argv` approval rules & Turbo mode
    Guard {
        #[command(subcommand)]
        command: GuardSubcommand,
    },

    /// Hot-scale live worker concurrency (`0` paused or `1..=50`)
    Concurrency {
        #[command(subcommand)]
        command: ConcurrencySubcommand,
    },

    /// Hidden internal JSON-RPC 2.0 App Server (`--stdio` or `--listen`)
    #[command(hide = true)]
    Server {
        #[arg(long, default_value_t = false)]
        stdio: bool,
        #[arg(long, default_value = "127.0.0.1:6522")]
        listen: String,
    },
}

#[derive(Debug, Subcommand)]
enum McpSubcommand {
    /// Show mounted MCP servers & Lazy MCP Bus token metrics
    Status {
        #[arg(long, default_value_t = false)]
        json: bool,
    },
    /// Search 350+ MCP tools on demand and print exact JSON schemas
    Search {
        query: String,
        #[arg(long, default_value_t = 8)]
        limit: usize,
    },
    /// Bridge newline-delimited stdio JSON-RPC to an HTTP MCP endpoint
    Proxy {
        #[arg(long, default_value = "http://127.0.0.1:6522/mcp")]
        url: String,
    },
}

#[derive(Debug, Subcommand)]
enum TeamSubcommand {
    /// Start a LAN Red Team Host Teamserver and print invite code
    Host {
        #[arg(long, default_value = "Operator")]
        name: String,
        #[arg(long, default_value = "0.0.0.0:6520")]
        listen: String,
    },
    /// Join an existing LAN Teamserver as Peer
    Join {
        /// Host address (`IP:Port`)
        host: String,
        /// 6-character dynamic invite code
        invite_code: String,
        #[arg(long, default_value = "Operator")]
        name: String,
    },
    /// Diagnose connectivity to a LAN Teamserver (`/v1/team/status`)
    Status {
        #[arg(long, default_value = "http://127.0.0.1:6520")]
        host: String,
    },
}

fn main() -> Result<()> {
    let builder = std::thread::Builder::new()
        .name("handler-cli-main".into())
        .stack_size(8 * 1024 * 1024);
    let handle = builder.spawn(|| {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_stack_size(8 * 1024 * 1024)
            .build()
            .context("build tokio runtime")?;
        rt.block_on(async_main())
    })?;
    handle
        .join()
        .map_err(|_| anyhow!("handler-cli worker thread panicked"))?
}

async fn async_main() -> Result<()> {
    // Route logs strictly to stderr; stay silent unless HANDLER_LOG is explicitly configured.
    if let Ok(filter) = std::env::var("HANDLER_LOG") {
        let _ = tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .with_env_filter(filter)
            .try_init();
    }

    let cli = Cli::parse();
    match cli.command {
        Some(Commands::CtfBoard) => {
            let root = cli.workspace.unwrap_or(std::env::current_dir()?);
            anyhow::ensure!(root.is_dir(), "workspace directory not found");
            let snapshot = handler_core::CtfLedger::read_board_snapshot(&root)?;
            println!("{}", serde_json::to_string_pretty(&snapshot)?);
            Ok(())
        }
        None => {
            run_tui(TuiOptions {
                workspace: cli.workspace,
                config: cli.config,
                resume_thread_id: None,
                initial_prompt: cli.prompt,
                model: cli.model,
            })
            .await
        }
        Some(Commands::Exec(mut args)) => {
            if args.workspace.is_none() {
                args.workspace = cli.workspace;
            }
            if args.model.is_none() {
                args.model = cli.model;
            }
            if args.config == PathBuf::from("handler.toml") && cli.config != PathBuf::from("handler.toml") {
                args.config = cli.config;
            }
            run_exec(args).await
        }
        Some(Commands::Attach { short_id, server }) => {
            let client = reqwest::Client::new();
            let resp = client
                .post(format!("{}/rpc", server.trim_end_matches('/')))
                .json(&json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "thread/attach",
                    "params": { "short_id": short_id }
                }))
                .send()
                .await
                .ok();
            let resolved_id = if let Some(r) = resp {
                let body: serde_json::Value = r.json().await.unwrap_or_default();
                body.get("result")
                    .and_then(|res| res.get("thread"))
                    .and_then(|t| t.get("thread_id"))
                    .and_then(|s| s.as_str())
                    .map(str::to_string)
                    .unwrap_or(short_id)
            } else {
                short_id
            };
            run_tui(TuiOptions {
                workspace: cli.workspace,
                config: cli.config,
                resume_thread_id: Some(resolved_id),
                initial_prompt: None,
                model: cli.model,
            })
            .await
        }
        Some(Commands::Resume { run_id, last, tui }) => {
            cmd_resume(cli.config, cli.workspace, cli.model, run_id, last, tui).await
        }
        Some(Commands::Desktop { run_id }) => cmd_desktop(cli.workspace, run_id).await,
        Some(Commands::Bench(mut args)) => {
            if args.config.is_none() && cli.config != PathBuf::from("handler.toml") {
                args.config = Some(cli.config);
            }
            let _ = run_bench(args).await?;
            Ok(())
        }
        Some(Commands::Doctor(mut args)) => {
            if args.config == PathBuf::from("handler.toml") && cli.config != PathBuf::from("handler.toml") {
                args.config = cli.config;
            }
            let _ = run_doctor(args).await?;
            Ok(())
        }
        Some(Commands::Mcp { command }) => cmd_mcp(cli.config, cli.workspace, command).await,
        Some(Commands::Team { command }) => cmd_team(cli.config, cli.workspace, command).await,
        Some(Commands::BenchWorker(mut args)) => {
            if args.workspace.is_none() {
                args.workspace = cli.workspace;
            }
            if args.config == PathBuf::from("handler.toml") && cli.config != PathBuf::from("handler.toml") {
                args.config = cli.config;
            }
            run_bench_worker(args).await
        }
        Some(Commands::Config { command }) => handle_config(command).await,
        Some(Commands::Proxy { command }) => handle_proxy(command).await,
        Some(Commands::Kb { command }) => handle_kb(command).await,
        Some(Commands::Agent { command }) => handle_agent(command).await,
        Some(Commands::Project { command }) => handle_project(command).await,
        Some(Commands::Company { command }) => handle_company(command).await,
        Some(Commands::Finding { command }) => handle_finding(command).await,
        Some(Commands::Guard { command }) => handle_guard(command).await,
        Some(Commands::Concurrency { command }) => handle_concurrency(command).await,
        Some(Commands::Server { stdio, listen }) => {
            let ws_root = cli
                .workspace
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let ws = Workspace::open(&ws_root).or_else(|_| Workspace::init(&ws_root, "server"))?;
            let (runtime, _assets) = open_unified_runtime(Some(&cli.config), ws)?;
            let server = AppServer::new(runtime);
            if stdio {
                server.serve_stdio().await
            } else {
                let (addr, cancel) = server.start_tcp(&listen).await?;
                eprintln!("handler-server listening on http://{addr} (ws://{addr}/ws/rpc)");
                tokio::signal::ctrl_c().await?;
                cancel.cancel();
                Ok(())
            }
        }
    }
}

async fn cmd_resume(
    config: PathBuf,
    workspace: Option<PathBuf>,
    model: Option<String>,
    run_id: Option<String>,
    resume_last: bool,
    open_tui: bool,
) -> Result<()> {
    let ws_root = workspace
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let ws = Workspace::open(&ws_root).or_else(|_| Workspace::init(&ws_root, "handler_resume"))?;
    let (runtime, _assets) = open_unified_runtime(Some(&config), ws)?;

    let effective_id = if let Some(id) = run_id {
        Some(id)
    } else if resume_last {
        runtime
            .list_threads()?
            .into_iter()
            .next()
            .map(|t| t.thread_id)
    } else {
        None
    };

    if let Some(id) = effective_id {
        let thread = runtime.resume_thread(&id)?;
        if open_tui || resume_last {
            runtime.execd.shutdown().await;
            return run_tui(TuiOptions {
                workspace: Some(ws_root),
                config,
                resume_thread_id: Some(thread.thread_id),
                initial_prompt: None,
                model,
            })
            .await;
        }
        println!("{}", serde_json::to_string_pretty(&thread)?);
    } else {
        let threads = runtime.list_threads()?;
        if threads.is_empty() {
            println!("No historical threads found in {}.", ws_root.display());
        } else {
            println!("{:<22} {:<10} {:<12} {}", "THREAD ID", "MODE", "STATUS", "GOAL");
            println!("{}", "-".repeat(78));
            for t in threads {
                println!(
                    "{:<22} {:<10} {:<12} {}",
                    t.thread_id,
                    format!("{:?}", t.project_mode).to_lowercase(),
                    t.status,
                    t.goal.chars().take(40).collect::<String>()
                );
            }
            println!("\nResume with: handler resume <THREAD_ID> --tui  (or: handler resume --last)");
        }
    }
    runtime.execd.shutdown().await;
    Ok(())
}

async fn cmd_desktop(workspace: Option<PathBuf>, run_id: Option<String>) -> Result<()> {
    let ws_root =
        workspace.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    // 1. Try live loopback handoff to running Handler Desktop first (127.0.0.1:6522)
    if focus_desktop_session(Some(&ws_root), run_id.as_deref())
        .await
        .unwrap_or(false)
    {
        println!(
            "Focused live Handler Desktop (:6522) on workspace `{}`{}",
            ws_root.display(),
            run_id
                .as_deref()
                .map(|r| format!(" (thread `{r}`)"))
                .unwrap_or_default()
        );
        return Ok(());
    }

    // 2. Fallback: launch installed Handler Desktop binary
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local_app).join("Handler").join("Handler.exe"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("Handler.exe"));
        }
    }
    candidates.push(PathBuf::from("apps/handler-desktop/src-tauri/target/release/handler-desktop.exe"));
    candidates.push(PathBuf::from("apps/handler-desktop/src-tauri/target/debug/handler-desktop.exe"));

    if let Some(exe) = candidates.into_iter().find(|p| p.exists()) {
        let mut cmd = std::process::Command::new(&exe);
        cmd.env("HANDLER_OPEN_WORKSPACE", &ws_root);
        if let Some(rid) = run_id {
            cmd.env("HANDLER_OPEN_RUN_ID", rid);
        }
        cmd.spawn()
            .with_context(|| format!("launch desktop executable {}", exe.display()))?;
        println!("Launched Handler Desktop ({}) on {}", exe.display(), ws_root.display());
        Ok(())
    } else {
        println!(
            "Handler Desktop binary not found in standard install paths.\n\
             Run `scripts/install_local.ps1` or `scripts/dev_run.ps1 -Mode tauri` to build & launch on {}.",
            ws_root.display()
        );
        Ok(())
    }
}

async fn cmd_mcp(config: PathBuf, workspace: Option<PathBuf>, sub: McpSubcommand) -> Result<()> {
    match sub {
        McpSubcommand::Status { json: as_json } => {
            let ws_root = workspace
                .unwrap_or_else(|| std::env::temp_dir().join("handler-mcp-status"));
            let ws = Workspace::open(&ws_root)
                .or_else(|_| Workspace::open(&ws_root.join("mcp")))
                .or_else(|_| Workspace::init(&ws_root, "mcp"))?;
            let (runtime, _assets) = open_unified_runtime(Some(&config), ws)?;
            let metrics = runtime.lazy_mcp.metrics();
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "metrics": metrics,
                        "statuses": runtime.lazy_mcp.statuses(),
                    }))?
                );
            } else {
                println!(
                    "Lazy MCP Bus: {} servers | {} total tools | Turn-0 schema: {} primitives (~{} tok)",
                    metrics.total_mounted_servers,
                    metrics.total_registered_tools,
                    metrics.first_turn_tool_count,
                    metrics.first_turn_estimated_tokens
                );
                for s in runtime.lazy_mcp.statuses() {
                    println!("  - {:<24} [{:<12}] {} tools", s.name, s.transport, s.tool_count);
                }
            }
            runtime.execd.shutdown().await;
            Ok(())
        }
        McpSubcommand::Search { query, limit } => {
            let ws_root = workspace
                .unwrap_or_else(|| std::env::temp_dir().join("handler-mcp-search"));
            let ws = Workspace::open(&ws_root)
                .or_else(|_| Workspace::open(&ws_root.join("mcp")))
                .or_else(|_| Workspace::init(&ws_root, "mcp"))?;
            let (runtime, _assets) = open_unified_runtime(Some(&config), ws)?;
            let hits = runtime.lazy_mcp.search_schema(&query, limit);
            println!("{}", serde_json::to_string_pretty(&hits)?);
            runtime.execd.shutdown().await;
            Ok(())
        }
        McpSubcommand::Proxy { url } => {
            let client = reqwest::Client::new();
            let stdin = tokio::io::stdin();
            let mut stdout = tokio::io::stdout();
            let mut reader = BufReader::new(stdin);
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).await? == 0 {
                    break;
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let resp = client
                    .post(&url)
                    .header("Content-Type", "application/json")
                    .body(trimmed.to_string())
                    .send()
                    .await?;
                let body = resp.text().await?;
                stdout.write_all(body.as_bytes()).await?;
                stdout.write_all(b"\n").await?;
                stdout.flush().await?;
            }
            Ok(())
        }
    }
}

async fn cmd_team(_config: PathBuf, workspace: Option<PathBuf>, sub: TeamSubcommand) -> Result<()> {
    match sub {
        TeamSubcommand::Host { name, listen } => {
            let ws_root = workspace
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let ws = Workspace::open(&ws_root).or_else(|_| Workspace::init(&ws_root, "team_host"))?;
            let listener = tokio::net::TcpListener::bind(&listen).await?;
            let bound = listener.local_addr()?;
            let hub = Arc::new(CollabHub::new());
            let info = hub.open_room(
                &ws.config().project_slug,
                ws.root(),
                &name,
                bound.to_string(),
            )?;
            let app = collab_routes(hub.clone());
            println!(
                "LAN Teamserver Host started on {bound}\n  Room: {}\n  Host: {}\n  Invite Code: {}",
                info.room_id, info.host_name, info.invite_code
            );
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await?;
            Ok(())
        }
        TeamSubcommand::Join {
            host,
            invite_code,
            name,
        } => {
            let ws_root = workspace
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let ws = Workspace::open(&ws_root).or_else(|_| Workspace::init(&ws_root, "team_peer"))?;
            let peer = CollabPeerClient::connect(&host, &invite_code, &name, ws.root().to_path_buf()).await?;
            let members = peer.current_members();
            println!(
                "Connected to LAN Teamserver `{}` as `{}` (members={})",
                host,
                name,
                members.len()
            );
            tokio::signal::ctrl_c().await?;
            Ok(())
        }
        TeamSubcommand::Status { host } => {
            let base = host.trim_end_matches('/');
            let url = if base.starts_with("http://") || base.starts_with("https://") {
                format!("{base}/v1/team/status")
            } else {
                format!("http://{base}/v1/team/status")
            };
            let resp = reqwest::get(&url).await.with_context(|| format!("GET {url}"))?;
            let text = resp.text().await?;
            println!("{text}");
            Ok(())
        }
    }
}
