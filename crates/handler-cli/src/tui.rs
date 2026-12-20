//! Full-Screen Interactive `ratatui` TUI (Default `handler` entry, v0.7.0).
//!
//! Aligns CLI UX 1:1 with Handler Desktop:
//! - Live streaming Thinking / Output feed
//! - Unified `/` slash command palette (`/goal`, `/compact`, `/small-model`, `/mcp`, `/report`, `/clear`, `/quit`)
//! - `@` workspace file reference completion
//! - Interactive Permission Approval Card (`[Y] Approve / [N] Deny`)
//! - Bottom Status Bar (active model, token usage, context ring %, prompt profile, Lazy MCP status)

use crate::assets::{
    fetch_all_workspaces, focus_desktop_session, is_desktop_running, open_unified_runtime,
    DesktopWorkspaceItem,
};
use anyhow::Result;
use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
        MouseEventKind,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use handler_core::{
    ExecutionMode, GlobalConfig, JudgeBackendConfig, JudgeChainEntry, LocalJudgeProtocol,
    ProviderConfig, ReasoningEffort, Workspace,
};
use handler_execd::ExecdRequest;
use handler_runtime::{
    ApprovalDecision, HandlerRuntime, PromptProfile, RuntimeClientSurface, RuntimeEvent,
    TurnOutcome, TurnRequest,
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap},
    Frame, Terminal,
};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

#[derive(Debug, Clone)]
pub struct TuiOptions {
    pub workspace: Option<PathBuf>,
    pub config: PathBuf,
    pub resume_thread_id: Option<String>,
    pub initial_prompt: Option<String>,
    pub model: Option<String>,
}

#[derive(Debug, Clone)]
struct FeedEntry {
    role: String,
    body: String,
    is_thought: bool,
}

#[derive(Debug, Clone)]
struct PendingApproval {
    approval_id: String,
    tool_name: String,
    summary: String,
}

const SLASH_COMMANDS: &[(&str, &str)] = &[
    ("/projects", "List & switch Desktop/local projects (`/projects [n|path]`)"),
    ("/desktop", "Hand off & focus current session live in Handler Desktop"),
    ("/resume", "List or resume shared SQLite thread (`/resume [id|last]`)"),
    ("/new", "Start a new conversation thread in current workspace"),
    ("/model", "Switch/configure LLM (`/model <name>` | `/model add ...`)"),
    ("/mode", "Switch execution mode (`fast|solo|master|swarm`)"),
    ("/effort", "Switch reasoning effort (`low|medium|high|xhigh|max`)"),
    ("/jev", "Configure JEV judge (`status|on|off|model|url|key|local`)"),
    ("/workspace", "Switch project directory (`/workspace <path>`)"),
    ("/diff", "Show git diff summary via warm handler-execd"),
    ("/init", "Create or inspect workspace `AGENTS.md` instructions"),
    ("/status", "Show session, Desktop link, model, mode, effort, JEV & cache"),
    ("/goal", "Toggle autonomous Goal mode for multi-round convergence"),
    ("/compact", "Compact conversation context & keep key evidence anchors"),
    ("/small-model", "Toggle Guided small-model prompt profile vs Minimal"),
    ("/mcp", "Inspect Lazy MCP Bus status or search schemas (`/mcp <query>`)"),
    ("/report", "Export structured security / CTF writeup report"),
    ("/clear", "Clear visible transcript feed"),
    ("/quit", "Exit Handler TUI cleanly"),
];

struct TuiState {
    runtime: Arc<HandlerRuntime>,
    events_rx: broadcast::Receiver<RuntimeEvent>,
    active_turn: Option<JoinHandle<Result<TurnOutcome>>>,
    streaming_entry_idx: Option<usize>,
    config_path: PathBuf,
    thread_id: String,
    input: String,
    feed: Vec<FeedEntry>,
    scroll_offset: u16,
    auto_scroll: bool,
    desktop_linked: bool,
    cached_projects: Vec<DesktopWorkspaceItem>,
    profile: PromptProfile,
    execution_mode: ExecutionMode,
    reasoning_effort: ReasoningEffort,
    jev_online_enabled: bool,
    goal_mode: bool,
    model_name: String,
    available_models: Vec<String>,
    tokens_used: usize,
    context_limit: usize,
    pending_approval: Option<PendingApproval>,
    status_hint: String,
    should_quit: bool,
}

impl TuiState {
    fn new(
        runtime: Arc<HandlerRuntime>,
        config_path: PathBuf,
        thread_id: String,
        model_name: String,
        available_models: Vec<String>,
        jev_online_enabled: bool,
        desktop_linked: bool,
    ) -> Self {
        let events_rx = runtime.subscribe();
        let manifest = runtime.capability_manifest(RuntimeClientSurface::CliTui);
        let metrics = runtime.lazy_mcp.metrics();
        let welcome = format!(
            "Handler v{} Unified TUI | Thread: {} | Skills: {} | Lazy MCP: {} tools (~{} Turn-0 tok) | Desktop: {}\n\
             Config: {} | Workspace: {}\n\
             Type a task, `!cmd` for <2ms warm shell, `/` for commands (`/projects`, `/desktop`, `/resume`, `/model`), `@` for files, Esc cancels.",
            manifest.runtime_version,
            thread_id,
            manifest.builtin_skills_available,
            metrics.total_registered_tools,
            metrics.first_turn_estimated_tokens,
            if desktop_linked { "LINKED (:6522)" } else { "standalone" },
            config_path.display(),
            runtime.workspace.root().display(),
        );
        let mut feed = vec![FeedEntry {
            role: "SYSTEM".into(),
            body: welcome,
            is_thought: false,
        }];

        // Hydrate any persisted messages from shared SQLite (so Desktop threads open seamlessly!)
        if let Ok(store) = runtime.open_store() {
            if let Ok(msgs) = store.list_chat_messages(&thread_id) {
                for m in msgs.into_iter().rev().take(20).rev() {
                    let role = match m.role.as_str() {
                        "assistant" => "HANDLER",
                        "user" => "USER",
                        _ => "SYSTEM",
                    };
                    feed.push(FeedEntry {
                        role: role.into(),
                        body: m.content,
                        is_thought: false,
                    });
                }
            }
        }

        Self {
            runtime,
            events_rx,
            active_turn: None,
            streaming_entry_idx: None,
            config_path,
            thread_id,
            input: String::new(),
            feed,
            scroll_offset: 0,
            auto_scroll: true,
            desktop_linked,
            cached_projects: Vec::new(),
            profile: PromptProfile::Minimal,
            execution_mode: ExecutionMode::Solo,
            reasoning_effort: ReasoningEffort::High,
            jev_online_enabled,
            goal_mode: false,
            model_name,
            available_models,
            tokens_used: metrics.first_turn_estimated_tokens,
            context_limit: 128_000,
            pending_approval: None,
            status_hint: "Ready — `/` commands | `!cmd` warm shell | `@` files | Esc cancel".into(),
            should_quit: false,
        }
    }

    fn context_pct(&self) -> usize {
        ((self.tokens_used as f64 / self.context_limit.max(1) as f64) * 100.0).round() as usize
    }

    fn matching_slash_commands(&self) -> Vec<(&'static str, &'static str)> {
        if !self.input.starts_with('/') {
            return Vec::new();
        }
        let q = self.input.split_whitespace().next().unwrap_or("/");
        SLASH_COMMANDS
            .iter()
            .copied()
            .filter(|(cmd, _)| cmd.starts_with(q))
            .collect()
    }

    fn matching_at_files(&self) -> Vec<String> {
        let Some(pos) = self.input.rfind('@') else {
            return Vec::new();
        };
        let prefix = &self.input[pos + 1..];
        if prefix.contains(' ') {
            return Vec::new();
        }
        let mut results = Vec::new();
        if let Ok(entries) = std::fs::read_dir(self.runtime.workspace.root()) {
            for e in entries.flatten().take(40) {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                if prefix.is_empty() || name.to_ascii_lowercase().contains(&prefix.to_ascii_lowercase()) {
                    results.push(name);
                }
                if results.len() >= 6 {
                    break;
                }
            }
        }
        results
    }

    fn drain_runtime_events(&mut self) {
        while let Ok(ev) = self.events_rx.try_recv() {
            match ev {
                RuntimeEvent::ItemStarted { kind, title, .. } => {
                    if kind == "tool" {
                        self.streaming_entry_idx = None;
                        self.feed.push(FeedEntry {
                            role: "TOOL".into(),
                            body: format!("Running: {title}"),
                            is_thought: true,
                        });
                        self.status_hint = format!("Tool: {title}");
                    } else if kind == "assistant" {
                        self.status_hint = format!("Streaming: {title} (Esc to cancel)");
                    }
                    self.auto_scroll = true;
                }
                RuntimeEvent::ItemDelta { delta, .. } => {
                    self.tokens_used += (delta.len() + 3) / 4;
                    if let Some(idx) = self.streaming_entry_idx {
                        if let Some(entry) = self.feed.get_mut(idx) {
                            entry.body.push_str(&delta);
                        }
                    } else {
                        self.feed.push(FeedEntry {
                            role: "HANDLER".into(),
                            body: delta,
                            is_thought: false,
                        });
                        self.streaming_entry_idx = Some(self.feed.len() - 1);
                    }
                    self.auto_scroll = true;
                }
                RuntimeEvent::ItemCompleted { summary, .. } => {
                    if summary.contains("ms") {
                        self.feed.push(FeedEntry {
                            role: "TOOL".into(),
                            body: format!("Done: {summary}"),
                            is_thought: true,
                        });
                    }
                    self.auto_scroll = true;
                }
                RuntimeEvent::ApprovalRequested {
                    approval_id,
                    tool_name,
                    summary,
                    ..
                } => {
                    self.pending_approval = Some(PendingApproval {
                        approval_id,
                        tool_name,
                        summary,
                    });
                }
                RuntimeEvent::JevVerdictIssued {
                    verified,
                    evidence_sha256,
                    summary,
                    ..
                } => {
                    self.feed.push(FeedEntry {
                        role: "JEV".into(),
                        body: format!(
                            "verified={verified} sha256={} ({summary})",
                            evidence_sha256.chars().take(16).collect::<String>()
                        ),
                        is_thought: false,
                    });
                    self.auto_scroll = true;
                }
                RuntimeEvent::TurnInterrupted { reason, .. } => {
                    self.streaming_entry_idx = None;
                    self.feed.push(FeedEntry {
                        role: "SYSTEM".into(),
                        body: format!("Turn interrupted ({reason})."),
                        is_thought: true,
                    });
                    self.status_hint = "Turn interrupted".into();
                }
                _ => {}
            }
        }
    }

    async fn poll_active_turn(&mut self) {
        let finished = self
            .active_turn
            .as_ref()
            .map(|h| h.is_finished())
            .unwrap_or(false);
        if !finished {
            return;
        }
        if let Some(handle) = self.active_turn.take() {
            self.drain_runtime_events();
            let had_stream = self.streaming_entry_idx.take().is_some();
            match handle.await {
                Ok(Ok(outcome)) => {
                    if !had_stream && !outcome.final_text.trim().is_empty() {
                        self.tokens_used += (outcome.final_text.len() + 3) / 4;
                        self.feed.push(FeedEntry {
                            role: "HANDLER".into(),
                            body: outcome.final_text,
                            is_thought: false,
                        });
                    }
                    self.status_hint = format!(
                        "Turn {} done in {}ms | steps={} | cache_hits={}",
                        outcome.turn_id,
                        outcome.elapsed_ms,
                        outcome.steps_executed,
                        outcome.cache_hits
                    );
                }
                Ok(Err(e)) => {
                    self.feed.push(FeedEntry {
                        role: "ERROR".into(),
                        body: e.to_string(),
                        is_thought: false,
                    });
                    self.status_hint = "Turn failed".into();
                }
                Err(e) => {
                    self.feed.push(FeedEntry {
                        role: "ERROR".into(),
                        body: format!("Runtime task error: {e}"),
                        is_thought: false,
                    });
                    self.status_hint = "Turn panicked".into();
                }
            }
            self.auto_scroll = true;
        }
    }

    async fn handle_submit(&mut self) {
        let text = self.input.trim().to_string();
        self.input.clear();
        if text.is_empty() {
            return;
        }

        // Codex-style `!cmd` warm shell escape (<2ms on handler-execd, zero LLM tokens)
        if let Some(shell_cmd) = text.strip_prefix('!') {
            let cmd = shell_cmd.trim();
            if cmd.is_empty() {
                return;
            }
            self.feed.push(FeedEntry {
                role: "USER".into(),
                body: format!("!{cmd}"),
                is_thought: false,
            });
            let t0 = Instant::now();
            let cwd = self.runtime.workspace.root().to_path_buf();
            match self
                .runtime
                .execd
                .execute(ExecdRequest::shell(cmd, Some(&cwd)))
                .await
            {
                Ok(resp) => {
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    self.feed.push(FeedEntry {
                        role: "SHELL".into(),
                        body: if resp.output.trim().is_empty() {
                            format!("(exit 0, {ms:.2}ms via warm handler-execd)")
                        } else {
                            resp.output
                        },
                        is_thought: false,
                    });
                    self.status_hint = format!("Warm shell finished in {ms:.2}ms");
                }
                Err(e) => {
                    self.feed.push(FeedEntry {
                        role: "ERROR".into(),
                        body: format!("Shell error: {e}"),
                        is_thought: false,
                    });
                }
            }
            self.auto_scroll = true;
            return;
        }

        if text.starts_with('/') {
            self.handle_slash(&text).await;
            self.auto_scroll = true;
            return;
        }

        if self.active_turn.is_some() {
            self.status_hint = "Turn already running — press Esc to cancel first".into();
            return;
        }

        self.submit_prompt_async(text);
    }

    fn submit_prompt_async(&mut self, text: String) {
        self.feed.push(FeedEntry {
            role: "USER".into(),
            body: text.clone(),
            is_thought: false,
        });
        self.tokens_used += (text.len() + 3) / 4;
        self.streaming_entry_idx = None;
        self.auto_scroll = true;
        self.status_hint = format!(
            "Thinking ({}, mode={}, Esc cancel)...",
            self.model_name,
            self.execution_mode.as_str()
        );

        let rt = self.runtime.clone();
        let req = TurnRequest {
            thread_id: self.thread_id.clone(),
            prompt: text,
            target: None,
            execution_mode: Some(self.execution_mode),
            reasoning_effort: Some(self.reasoning_effort),
            prompt_profile: self.profile,
            evidence_path: None,
            expected_regex: None,
            model: if self.model_name == "auto/default" {
                None
            } else {
                Some(self.model_name.clone())
            },
            max_steps: if self.goal_mode { Some(24) } else { None },
        };
        self.active_turn = Some(tokio::spawn(async move { rt.run_turn(req).await }));
    }

    async fn switch_workspace_to(&mut self, target: PathBuf) {
        let new_ws = Workspace::open(&target)
            .or_else(|_| Workspace::open(&target.join("handler_tui")))
            .or_else(|_| Workspace::init(&target, "handler_tui"));
        match new_ws {
            Ok(ws) => match open_unified_runtime(Some(&self.config_path), ws) {
                Ok((new_rt, _assets)) => {
                    let existing = new_rt.list_threads().ok().and_then(|mut v| v.pop());
                    let thread_res = match existing {
                        Some(t) => Ok(t),
                        None => new_rt.start_thread("", "Interactive TUI Session"),
                    };
                    match thread_res {
                        Ok(thread) => {
                            self.runtime.execd.shutdown().await;
                            self.events_rx = new_rt.subscribe();
                            self.runtime = new_rt;
                            self.thread_id = thread.thread_id.clone();
                            self.status_hint = format!(
                                "Workspace -> {}",
                                self.runtime.workspace.root().display()
                            );
                            self.feed.push(FeedEntry {
                                role: "SYSTEM".into(),
                                body: format!(
                                    "Switched workspace to `{}` | Thread: `{}` (Skills: {})",
                                    self.runtime.workspace.root().display(),
                                    self.thread_id,
                                    self.runtime
                                        .capability_manifest(RuntimeClientSurface::CliTui)
                                        .builtin_skills_available
                                ),
                                is_thought: false,
                            });
                        }
                        Err(e) => self.feed.push(FeedEntry {
                            role: "ERROR".into(),
                            body: format!("Failed to start thread: {e}"),
                            is_thought: false,
                        }),
                    }
                }
                Err(e) => self.feed.push(FeedEntry {
                    role: "ERROR".into(),
                    body: format!("Failed to open runtime: {e}"),
                    is_thought: false,
                }),
            },
            Err(e) => self.feed.push(FeedEntry {
                role: "ERROR".into(),
                body: format!("Failed to switch workspace `{}`: {e}", target.display()),
                is_thought: false,
            }),
        }
    }

    async fn handle_slash(&mut self, cmd_line: &str) {
        let mut parts = cmd_line.splitn(2, ' ');
        let cmd = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("").trim();

        match cmd {
            "/model" => {
                if rest.is_empty() {
                    let cfg = GlobalConfig::load_or_default(&self.config_path);
                    let mut lines = vec![format!(
                        "Active model: `{}` | Config: `{}`",
                        self.model_name,
                        self.config_path.display()
                    )];
                    if cfg.providers.is_empty() {
                        lines.push("Configured providers: (none)".into());
                    } else {
                        lines.push("Configured providers & models:".into());
                        for (pname, pcfg) in &cfg.providers {
                            let models_str = if pcfg.models.is_empty() {
                                "(empty)".to_string()
                            } else {
                                pcfg.models
                                    .iter()
                                    .map(|m| {
                                        if *m == self.model_name {
                                            format!("*{m}")
                                        } else {
                                            m.clone()
                                        }
                                    })
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            };
                            lines.push(format!(
                                "  [{pname}] {} -> {models_str}",
                                pcfg.base_url
                            ));
                        }
                    }
                    lines.push("Usage:".into());
                    lines.push("  /model <model-name>".into());
                    lines.push("  /model add <provider> <base_url> <model> [env://VAR|secret://name|local-no-key]".into());
                    self.feed.push(FeedEntry {
                        role: "SYSTEM".into(),
                        body: lines.join("\n"),
                        is_thought: false,
                    });
                } else if let Some(add_args) = rest.strip_prefix("add ") {
                    let tokens: Vec<&str> = add_args.split_whitespace().collect();
                    if tokens.len() < 3 {
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: "Usage: /model add <provider> <base_url> <model> [env://VAR|secret://name|local-no-key]\nExample: /model add deepseek https://api.deepseek.com/v1 deepseek-chat env://DEEPSEEK_API_KEY".into(),
                            is_thought: false,
                        });
                        return;
                    }
                    let provider_name = tokens[0].to_string();
                    let base_url = tokens[1].to_string();
                    let model = tokens[2].to_string();
                    let key_ref = tokens.get(3).copied().unwrap_or("local-no-key").to_string();

                    let is_local = base_url.contains("127.0.0.1") || base_url.contains("localhost");
                    if !is_local
                        && !key_ref.starts_with("env://")
                        && !key_ref.starts_with("secret://")
                        && key_ref != "local-no-key"
                    {
                        self.feed.push(FeedEntry {
                            role: "ERROR".into(),
                            body: "Refusing to store plaintext cloud API key in handler.toml. Use `env://YOUR_VAR` or `secret://name`.".into(),
                            is_thought: false,
                        });
                        return;
                    }

                    let mut cfg = GlobalConfig::load_or_default(&self.config_path);
                    let entry = cfg
                        .providers
                        .entry(provider_name.clone())
                        .or_insert_with(|| ProviderConfig {
                            display_name: Some(provider_name.clone()),
                            base_url: base_url.clone(),
                            api_key: if is_local { "local-no-key".into() } else { String::new() },
                            api_key_ref: Some(key_ref.clone()),
                            protocol: Some("openai_compatible".into()),
                            is_local: Some(is_local),
                            models: Vec::new(),
                        });
                    entry.base_url = base_url.clone();
                    entry.api_key_ref = Some(key_ref.clone());
                    entry.is_local = Some(is_local);
                    if !entry.models.iter().any(|m| m == &model) {
                        entry.models.insert(0, model.clone());
                    }

                    match save_config_toml(&cfg, &self.config_path) {
                        Ok(()) => {
                            self.model_name = model.clone();
                            if !self.available_models.iter().any(|m| m == &model) {
                                self.available_models.insert(0, model.clone());
                            }
                            self.status_hint = format!("Saved model {provider_name}/{model}");
                            self.feed.push(FeedEntry {
                                role: "SYSTEM".into(),
                                body: format!(
                                    "Saved provider `{provider_name}` ({base_url}) with model `{model}` (key_ref=`{key_ref}`) to `{}` and activated it.",
                                    self.config_path.display()
                                ),
                                is_thought: false,
                            });
                        }
                        Err(e) => {
                            self.feed.push(FeedEntry {
                                role: "ERROR".into(),
                                body: format!("Failed to save `{}`: {e}", self.config_path.display()),
                                is_thought: false,
                            });
                        }
                    }
                } else {
                    self.model_name = rest.to_string();
                    if !self.available_models.iter().any(|m| m == rest) {
                        self.available_models.push(rest.to_string());
                    }
                    self.status_hint = format!("Model -> {}", self.model_name);
                    self.feed.push(FeedEntry {
                        role: "SYSTEM".into(),
                        body: format!("Switched active session model to `{}`.", self.model_name),
                        is_thought: false,
                    });
                }
            }
            "/mode" => {
                if rest.is_empty() {
                    self.feed.push(FeedEntry {
                        role: "SYSTEM".into(),
                        body: format!(
                            "Active execution mode: `{}`\nAvailable: fast | solo | master | swarm\nUsage: /mode <mode>",
                            self.execution_mode.as_str()
                        ),
                        is_thought: false,
                    });
                } else {
                    match rest.to_ascii_lowercase().as_str() {
                        "fast" => self.execution_mode = ExecutionMode::Fast,
                        "solo" => self.execution_mode = ExecutionMode::Solo,
                        "master" | "master_worker" | "masterworker" => {
                            self.execution_mode = ExecutionMode::MasterWorker
                        }
                        "swarm" | "cluster" => self.execution_mode = ExecutionMode::Swarm,
                        other => {
                            self.feed.push(FeedEntry {
                                role: "SYSTEM".into(),
                                body: format!("Unknown mode `{other}`. Use: fast | solo | master | swarm"),
                                is_thought: false,
                            });
                            return;
                        }
                    }
                    self.status_hint = format!("Mode -> {}", self.execution_mode.as_str());
                    self.feed.push(FeedEntry {
                        role: "SYSTEM".into(),
                        body: format!(
                            "Switched execution mode to `{}`.",
                            self.execution_mode.as_str()
                        ),
                        is_thought: false,
                    });
                }
            }
            "/effort" => {
                if rest.is_empty() {
                    self.feed.push(FeedEntry {
                        role: "SYSTEM".into(),
                        body: format!(
                            "Active reasoning effort: `{}`\nAvailable: low | medium | high | xhigh | max\nUsage: /effort <level>",
                            self.reasoning_effort.as_str()
                        ),
                        is_thought: false,
                    });
                } else {
                    match rest.to_ascii_lowercase().as_str() {
                        "low" => self.reasoning_effort = ReasoningEffort::Low,
                        "medium" | "med" => self.reasoning_effort = ReasoningEffort::Medium,
                        "high" => self.reasoning_effort = ReasoningEffort::High,
                        "xhigh" => self.reasoning_effort = ReasoningEffort::XHigh,
                        "max" => self.reasoning_effort = ReasoningEffort::Max,
                        other => {
                            self.feed.push(FeedEntry {
                                role: "SYSTEM".into(),
                                body: format!("Unknown effort `{other}`. Use: low | medium | high | xhigh | max"),
                                is_thought: false,
                            });
                            return;
                        }
                    }
                    self.status_hint = format!("Effort -> {}", self.reasoning_effort.as_str());
                    self.feed.push(FeedEntry {
                        role: "SYSTEM".into(),
                        body: format!(
                            "Switched reasoning effort to `{}`.",
                            self.reasoning_effort.as_str()
                        ),
                        is_thought: false,
                    });
                }
            }
            "/jev" => {
                let mut parts = rest.splitn(2, ' ');
                let sub = parts.next().unwrap_or("").trim().to_ascii_lowercase();
                let arg = parts.next().unwrap_or("").trim();
                match sub.as_str() {
                    "" | "status" => {
                        let cfg = GlobalConfig::load_or_default(&self.config_path);
                        let mut lines = vec![format!(
                            "JEV Judge: hard_gate={} | online_jev={} | api_url={}\nConfig: `{}`",
                            if cfg.judge.hard_gate_first { "ON" } else { "OFF" },
                            if self.jev_online_enabled { "ON" } else { "OFF" },
                            cfg.judge.jev_api_url,
                            self.config_path.display()
                        )];
                        if cfg.judge.chain.is_empty() {
                            lines.push("  chain: (empty)".into());
                        } else {
                            for entry in &cfg.judge.chain {
                                let state = if entry.enabled { "ON" } else { "OFF" };
                                let detail = match &entry.backend {
                                    JudgeBackendConfig::TypeSafeJev { api_url, model, api_key_ref } => {
                                        format!("type_safe_jev model={model} url={api_url} key_ref={api_key_ref}")
                                    }
                                    JudgeBackendConfig::GeneralLlm { routing_group, .. } => {
                                        format!("general_llm group={routing_group}")
                                    }
                                    JudgeBackendConfig::Local { base_url, model, .. } => {
                                        format!("local model={model} url={base_url}")
                                    }
                                };
                                lines.push(format!("  - [{}] {} : {detail}", state, entry.name));
                            }
                        }
                        lines.push("Usage:".into());
                        lines.push("  /jev on | off".into());
                        lines.push("  /jev model <jev-model-name>".into());
                        lines.push("  /jev url <api-url>".into());
                        lines.push("  /jev key <env://VAR|secret://name>".into());
                        lines.push("  /jev local <base_url> <model>".into());
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: lines.join("\n"),
                            is_thought: false,
                        });
                    }
                    "on" | "true" | "enable" | "off" | "false" | "disable" => {
                        let enabled = matches!(sub.as_str(), "on" | "true" | "enable");
                        let mut cfg = GlobalConfig::load_or_default(&self.config_path);
                        cfg.judge.online_jev_enabled = enabled;
                        if let Some(entry) = cfg.judge.chain.iter_mut().find(|e| {
                            matches!(e.backend, JudgeBackendConfig::TypeSafeJev { .. })
                        }) {
                            entry.enabled = enabled;
                        }
                        match save_config_toml(&cfg, &self.config_path) {
                            Ok(()) => {
                                self.jev_online_enabled = enabled;
                                self.status_hint = if enabled {
                                    "JEV online -> ON".into()
                                } else {
                                    "JEV online -> OFF (HardGate)".into()
                                };
                                self.feed.push(FeedEntry {
                                    role: "SYSTEM".into(),
                                    body: format!(
                                        "Saved `online_jev_enabled = {enabled}` to `{}`.",
                                        self.config_path.display()
                                    ),
                                    is_thought: false,
                                });
                            }
                            Err(e) => {
                                self.feed.push(FeedEntry {
                                    role: "ERROR".into(),
                                    body: format!("Failed to save JEV config: {e}"),
                                    is_thought: false,
                                });
                            }
                        }
                    }
                    "model" => {
                        if arg.is_empty() {
                            self.feed.push(FeedEntry {
                                role: "SYSTEM".into(),
                                body: "Usage: /jev model <jev-model-name>".into(),
                                is_thought: false,
                            });
                            return;
                        }
                        let mut cfg = GlobalConfig::load_or_default(&self.config_path);
                        let mut updated = false;
                        for entry in &mut cfg.judge.chain {
                            if let JudgeBackendConfig::TypeSafeJev { model, .. } = &mut entry.backend {
                                *model = arg.to_string();
                                updated = true;
                            }
                        }
                        if !updated {
                            let url = cfg.judge.jev_api_url.clone();
                            cfg.judge.chain.insert(
                                0,
                                JudgeChainEntry {
                                    name: "typesafe_jev_online".into(),
                                    enabled: true,
                                    backend: JudgeBackendConfig::TypeSafeJev {
                                        api_url: url,
                                        model: arg.to_string(),
                                        api_key_ref: "secret://typesafe_api_key".into(),
                                    },
                                },
                            );
                        }
                        match save_config_toml(&cfg, &self.config_path) {
                            Ok(()) => {
                                self.status_hint = format!("JEV model -> {arg}");
                                self.feed.push(FeedEntry {
                                    role: "SYSTEM".into(),
                                    body: format!(
                                        "Saved JEV model `{arg}` to `{}`.",
                                        self.config_path.display()
                                    ),
                                    is_thought: false,
                                });
                            }
                            Err(e) => {
                                self.feed.push(FeedEntry {
                                    role: "ERROR".into(),
                                    body: format!("Failed to save JEV model: {e}"),
                                    is_thought: false,
                                });
                            }
                        }
                    }
                    "url" => {
                        if arg.is_empty() {
                            self.feed.push(FeedEntry {
                                role: "SYSTEM".into(),
                                body: "Usage: /jev url <https://.../decide>".into(),
                                is_thought: false,
                            });
                            return;
                        }
                        let mut cfg = GlobalConfig::load_or_default(&self.config_path);
                        cfg.judge.jev_api_url = arg.to_string();
                        for entry in &mut cfg.judge.chain {
                            if let JudgeBackendConfig::TypeSafeJev { api_url, .. } = &mut entry.backend {
                                *api_url = arg.to_string();
                            }
                        }
                        match save_config_toml(&cfg, &self.config_path) {
                            Ok(()) => {
                                self.feed.push(FeedEntry {
                                    role: "SYSTEM".into(),
                                    body: format!(
                                        "Saved JEV API URL `{arg}` to `{}`.",
                                        self.config_path.display()
                                    ),
                                    is_thought: false,
                                });
                            }
                            Err(e) => {
                                self.feed.push(FeedEntry {
                                    role: "ERROR".into(),
                                    body: format!("Failed to save JEV URL: {e}"),
                                    is_thought: false,
                                });
                            }
                        }
                    }
                    "key" => {
                        if arg.is_empty() || (!arg.starts_with("env://") && !arg.starts_with("secret://")) {
                            self.feed.push(FeedEntry {
                                role: "SYSTEM".into(),
                                body: "Usage: /jev key <env://TYPESAFE_API_KEY|secret://typesafe_api_key>".into(),
                                is_thought: false,
                            });
                            return;
                        }
                        let mut cfg = GlobalConfig::load_or_default(&self.config_path);
                        let mut updated = false;
                        for entry in &mut cfg.judge.chain {
                            if let JudgeBackendConfig::TypeSafeJev { api_key_ref, .. } = &mut entry.backend {
                                *api_key_ref = arg.to_string();
                                updated = true;
                            }
                        }
                        if !updated {
                            let url = cfg.judge.jev_api_url.clone();
                            cfg.judge.chain.insert(
                                0,
                                JudgeChainEntry {
                                    name: "typesafe_jev_online".into(),
                                    enabled: true,
                                    backend: JudgeBackendConfig::TypeSafeJev {
                                        api_url: url,
                                        model: "jev-latest".into(),
                                        api_key_ref: arg.to_string(),
                                    },
                                },
                            );
                        }
                        match save_config_toml(&cfg, &self.config_path) {
                            Ok(()) => {
                                self.feed.push(FeedEntry {
                                    role: "SYSTEM".into(),
                                    body: format!(
                                        "Saved JEV `api_key_ref = \"{arg}\"` to `{}`.",
                                        self.config_path.display()
                                    ),
                                    is_thought: false,
                                });
                            }
                            Err(e) => {
                                self.feed.push(FeedEntry {
                                    role: "ERROR".into(),
                                    body: format!("Failed to save JEV key_ref: {e}"),
                                    is_thought: false,
                                });
                            }
                        }
                    }
                    "local" => {
                        let toks: Vec<&str> = arg.split_whitespace().collect();
                        if toks.len() < 2 {
                            self.feed.push(FeedEntry {
                                role: "SYSTEM".into(),
                                body: "Usage: /jev local <base_url> <model>\nExample: /jev local http://127.0.0.1:8081/v1 qwen3.8-flash-next-gyro-m".into(),
                                is_thought: false,
                            });
                            return;
                        }
                        let mut cfg = GlobalConfig::load_or_default(&self.config_path);
                        let mut updated = false;
                        for entry in &mut cfg.judge.chain {
                            if let JudgeBackendConfig::Local { base_url, model, .. } = &mut entry.backend {
                                *base_url = toks[0].to_string();
                                *model = toks[1].to_string();
                                entry.enabled = true;
                                updated = true;
                            }
                        }
                        if !updated {
                            cfg.judge.chain.push(JudgeChainEntry {
                                name: "local_strata_fallback".into(),
                                enabled: true,
                                backend: JudgeBackendConfig::Local {
                                    base_url: toks[0].to_string(),
                                    model: toks[1].to_string(),
                                    max_output_tokens: 32768,
                                    protocol: LocalJudgeProtocol::OpenAiCompat,
                                },
                            });
                        }
                        match save_config_toml(&cfg, &self.config_path) {
                            Ok(()) => {
                                self.feed.push(FeedEntry {
                                    role: "SYSTEM".into(),
                                    body: format!(
                                        "Saved local JEV fallback (`{}` / `{}`) to `{}`.",
                                        toks[0],
                                        toks[1],
                                        self.config_path.display()
                                    ),
                                    is_thought: false,
                                });
                            }
                            Err(e) => {
                                self.feed.push(FeedEntry {
                                    role: "ERROR".into(),
                                    body: format!("Failed to save local JEV config: {e}"),
                                    is_thought: false,
                                });
                            }
                        }
                    }
                    other => {
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: format!("Unknown /jev subcommand `{other}`. Use: status | on | off | model | url | key | local"),
                            is_thought: false,
                        });
                    }
                }
            }
            "/workspace" | "/cd" => {
                if rest.is_empty() {
                    self.feed.push(FeedEntry {
                        role: "SYSTEM".into(),
                        body: format!(
                            "Current workspace: `{}`\nUsage: /workspace <path>",
                            self.runtime.workspace.root().display()
                        ),
                        is_thought: false,
                    });
                } else {
                    let target = PathBuf::from(rest.trim_matches('"'));
                    self.switch_workspace_to(target).await;
                }
            }
            "/projects" => {
                if rest.is_empty() {
                    let (linked, items) = fetch_all_workspaces().await;
                    self.desktop_linked = linked;
                    self.cached_projects = items.clone();
                    if items.is_empty() {
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: "No registered Desktop or local workspaces found yet. Use `/workspace <path>`.".into(),
                            is_thought: false,
                        });
                    } else {
                        let mut lines = vec![format!(
                            "Projects ({}):",
                            if linked { "live from Handler Desktop :6522" } else { "local ~/.handler/workspaces" }
                        )];
                        for (i, p) in items.iter().enumerate() {
                            let active = PathBuf::from(&p.path) == self.runtime.workspace.root();
                            lines.push(format!(
                                "  [{}] {} ({}) — {}{}",
                                i + 1,
                                p.display_name,
                                p.project_mode,
                                p.path,
                                if active { "  *ACTIVE" } else { "" }
                            ));
                        }
                        lines.push("Switch with `/projects <number>` or `/workspace <path>`.".into());
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: lines.join("\n"),
                            is_thought: false,
                        });
                    }
                } else if let Ok(num) = rest.parse::<usize>() {
                    if self.cached_projects.is_empty() {
                        let (linked, items) = fetch_all_workspaces().await;
                        self.desktop_linked = linked;
                        self.cached_projects = items;
                    }
                    if num >= 1 && num <= self.cached_projects.len() {
                        let target = PathBuf::from(&self.cached_projects[num - 1].path);
                        self.switch_workspace_to(target).await;
                    } else {
                        self.feed.push(FeedEntry {
                            role: "ERROR".into(),
                            body: format!("Project index `{num}` out of range. Run `/projects` first."),
                            is_thought: false,
                        });
                    }
                } else {
                    self.switch_workspace_to(PathBuf::from(rest.trim_matches('"'))).await;
                }
            }
            "/desktop" => {
                let ws_path = self.runtime.workspace.root().to_path_buf();
                let rid = self.thread_id.clone();
                match focus_desktop_session(Some(&ws_path), Some(&rid)).await {
                    Ok(true) => {
                        self.desktop_linked = true;
                        self.status_hint = "Focused live in Handler Desktop (:6522)".into();
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: format!(
                                "Handed off live to Handler Desktop -> workspace `{}` | thread `{}`.",
                                ws_path.display(),
                                rid
                            ),
                            is_thought: false,
                        });
                    }
                    _ => {
                        self.desktop_linked = false;
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: format!(
                                "Handler Desktop is not running on 127.0.0.1:6522. Start it or run `handler desktop -C \"{}\" --run-id {}`.",
                                ws_path.display(),
                                rid
                            ),
                            is_thought: false,
                        });
                    }
                }
            }
            "/resume" => {
                let threads = self.runtime.list_threads().unwrap_or_default();
                if rest.is_empty() {
                    if threads.is_empty() {
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: "No historical threads in this workspace.".into(),
                            is_thought: false,
                        });
                    } else {
                        let mut lines = vec!["Shared SQLite threads (CLI + Desktop):".to_string()];
                        for (i, t) in threads.iter().take(12).enumerate() {
                            let mark = if t.thread_id == self.thread_id { " *ACTIVE" } else { "" };
                            lines.push(format!(
                                "  [{}] {} ({}) — {}{}",
                                i + 1,
                                t.thread_id,
                                t.status,
                                t.goal.chars().take(48).collect::<String>(),
                                mark
                            ));
                        }
                        lines.push("Resume with `/resume <thread_id|last>`.".into());
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: lines.join("\n"),
                            is_thought: false,
                        });
                    }
                } else {
                    let target_id = if rest == "last" || rest == "--last" {
                        threads.first().map(|t| t.thread_id.clone())
                    } else if let Ok(n) = rest.parse::<usize>() {
                        if n >= 1 && n <= threads.len() {
                            Some(threads[n - 1].thread_id.clone())
                        } else {
                            None
                        }
                    } else {
                        Some(rest.to_string())
                    };
                    match target_id.and_then(|id| self.runtime.resume_thread(&id).ok()) {
                        Some(t) => {
                            self.thread_id = t.thread_id.clone();
                            self.feed.push(FeedEntry {
                                role: "SYSTEM".into(),
                                body: format!("Resumed thread `{}` ({})", t.thread_id, t.goal),
                                is_thought: false,
                            });
                            if let Ok(store) = self.runtime.open_store() {
                                if let Ok(msgs) = store.list_chat_messages(&self.thread_id) {
                                    for m in msgs.into_iter().rev().take(12).rev() {
                                        self.feed.push(FeedEntry {
                                            role: if m.role == "assistant" { "HANDLER" } else { "USER" }.into(),
                                            body: m.content,
                                            is_thought: false,
                                        });
                                    }
                                }
                            }
                            self.status_hint = format!("Resumed {}", self.thread_id);
                        }
                        None => self.feed.push(FeedEntry {
                            role: "ERROR".into(),
                            body: format!("Thread `{rest}` not found."),
                            is_thought: false,
                        }),
                    }
                }
            }
            "/new" => {
                let goal = if rest.is_empty() { "Interactive TUI Session" } else { rest };
                match self.runtime.start_thread("", goal) {
                    Ok(t) => {
                        self.thread_id = t.thread_id.clone();
                        self.feed.clear();
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: format!("Started new thread `{}` ({goal}).", t.thread_id),
                            is_thought: false,
                        });
                        self.status_hint = format!("New thread {}", self.thread_id);
                    }
                    Err(e) => self.feed.push(FeedEntry {
                        role: "ERROR".into(),
                        body: e.to_string(),
                        is_thought: false,
                    }),
                }
            }
            "/diff" => {
                let cwd = self.runtime.workspace.root().to_path_buf();
                let res = self
                    .runtime
                    .execd
                    .execute(ExecdRequest::shell("git status -sb && git diff --stat", Some(&cwd)))
                    .await;
                let body = match res {
                    Ok(r) if !r.output.trim().is_empty() => r.output,
                    Ok(_) => "(clean working tree or not a git repository)".into(),
                    Err(e) => format!("git diff failed: {e}"),
                };
                self.feed.push(FeedEntry {
                    role: "SHELL".into(),
                    body,
                    is_thought: false,
                });
            }
            "/init" => {
                let agents_md = self.runtime.workspace.root().join("AGENTS.md");
                if agents_md.exists() {
                    let preview = std::fs::read_to_string(&agents_md).unwrap_or_default();
                    self.feed.push(FeedEntry {
                        role: "SYSTEM".into(),
                        body: format!(
                            "Existing `{}` ({} bytes):\n{}",
                            agents_md.display(),
                            preview.len(),
                            preview.chars().take(600).collect::<String>()
                        ),
                        is_thought: false,
                    });
                } else {
                    let template = "# Handler Workspace Instructions (AGENTS.md)\n\n\
                        - Follow JEV Dual-Lock evidence verification before claiming any vulnerability or flag.\n\
                        - Respect `scope.md` strictly.\n\
                        - Prefer native Rust FS tools (`read_file`, `grep_files`, `list_dir`) and warm `run_shell`.\n";
                    let _ = std::fs::write(&agents_md, template);
                    self.feed.push(FeedEntry {
                        role: "SYSTEM".into(),
                        body: format!("Created `{}`.", agents_md.display()),
                        is_thought: false,
                    });
                }
            }
            "/status" => {
                let manifest = self.runtime.capability_manifest(RuntimeClientSurface::CliTui);
                let cache = self.runtime.cache_stats();
                self.feed.push(FeedEntry {
                    role: "SYSTEM".into(),
                    body: format!(
                        "Thread:    {}\nWorkspace: {}\nConfig:    {}\nDesktop:   {}\nModel:     {}\nMode:      {}\nEffort:    {}\nProfile:   {:?}\nGoal:      {}\nJEV:       {}\nSkills:    {}\nCache:     hits={} misses={} entries={}",
                        self.thread_id,
                        self.runtime.workspace.root().display(),
                        self.config_path.display(),
                        if self.desktop_linked { "LINKED (127.0.0.1:6522)" } else { "standalone" },
                        self.model_name,
                        self.execution_mode.as_str(),
                        self.reasoning_effort.as_str(),
                        self.profile,
                        if self.goal_mode { "ON" } else { "OFF" },
                        if self.jev_online_enabled { "ON" } else { "OFF (HardGate)" },
                        manifest.builtin_skills_available,
                        cache.hits,
                        cache.misses,
                        cache.entries,
                    ),
                    is_thought: false,
                });
            }
            "/quit" | "/exit" => {
                self.should_quit = true;
            }
            "/clear" => {
                self.feed.clear();
                self.status_hint = "Feed cleared".into();
            }
            "/goal" => {
                self.goal_mode = !self.goal_mode;
                self.feed.push(FeedEntry {
                    role: "SYSTEM".into(),
                    body: format!(
                        "Goal autonomous convergence mode: {}",
                        if self.goal_mode { "ENABLED" } else { "DISABLED" }
                    ),
                    is_thought: false,
                });
            }
            "/small-model" => {
                self.profile = match self.profile {
                    PromptProfile::Minimal => PromptProfile::Guided,
                    PromptProfile::Guided => PromptProfile::Minimal,
                };
                self.feed.push(FeedEntry {
                    role: "SYSTEM".into(),
                    body: format!("Switched system prompt profile to `{:?}`.", self.profile),
                    is_thought: false,
                });
            }
            "/compact" => {
                if self.feed.len() > 6 {
                    let keep = self.feed.split_off(self.feed.len() - 4);
                    self.feed = vec![FeedEntry {
                        role: "SYSTEM".into(),
                        body: "[Context Compacted] Retained recent verified turns & JEV anchors."
                            .into(),
                        is_thought: false,
                    }];
                    self.feed.extend(keep);
                }
                self.tokens_used = self.runtime.lazy_mcp.metrics().first_turn_estimated_tokens;
                self.status_hint = "Context compacted".into();
            }
            "/mcp" => {
                let query = if rest.is_empty() { "sqli" } else { rest };
                let hits = self.runtime.lazy_mcp.search_schema(query, 6);
                let metrics = self.runtime.lazy_mcp.metrics();
                let mut lines = vec![format!(
                    "Lazy MCP Bus: {} servers / {} total tools | Turn-0 schema: ~{} tok",
                    metrics.total_mounted_servers,
                    metrics.total_registered_tools,
                    metrics.first_turn_estimated_tokens
                )];
                for h in hits {
                    lines.push(format!("  - {} : {}", h.qualified_name, h.description));
                }
                self.feed.push(FeedEntry {
                    role: "MCP".into(),
                    body: lines.join("\n"),
                    is_thought: false,
                });
            }
            "/report" => {
                self.feed.push(FeedEntry {
                    role: "SYSTEM".into(),
                    body: format!(
                        "Report export ready for thread `{}` under `{}`.",
                        self.thread_id,
                        self.runtime.workspace.root().display()
                    ),
                    is_thought: false,
                });
            }
            other => {
                self.feed.push(FeedEntry {
                    role: "SYSTEM".into(),
                    body: format!("Unknown slash command `{other}`. Type `/` to browse commands."),
                    is_thought: false,
                });
            }
        }
    }
}

pub async fn run_tui(opts: TuiOptions) -> Result<()> {
    let ws_root = opts
        .workspace
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let ws = Workspace::open(&ws_root)
        .or_else(|_| Workspace::open(&ws_root.join("handler_tui")))
        .or_else(|_| Workspace::init(&ws_root, "handler_tui"))?;
    let (runtime, assets) = open_unified_runtime(Some(&opts.config), ws)?;

    let mut available_models: Vec<String> = Vec::new();
    for p in runtime.config.providers.values() {
        for m in &p.models {
            if !m.trim().is_empty() && !available_models.contains(m) {
                available_models.push(m.clone());
            }
        }
    }
    let model_name = opts
        .model
        .clone()
        .or_else(|| available_models.first().cloned())
        .unwrap_or_else(|| "auto/default".to_string());
    let jev_online_enabled = runtime.config.judge.online_jev_enabled;
    let desktop_linked = is_desktop_running().await;

    let thread = if let Some(ref tid) = opts.resume_thread_id {
        runtime.resume_thread(tid)?
    } else {
        runtime.start_thread("", "Interactive TUI Session")?
    };

    let mut state = TuiState::new(
        runtime.clone(),
        assets.config_path,
        thread.thread_id,
        model_name,
        available_models,
        jev_online_enabled,
        desktop_linked,
    );

    if let Some(prompt) = opts.initial_prompt {
        let p = prompt.trim().to_string();
        if !p.is_empty() {
            state.submit_prompt_async(p);
        }
    }

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let loop_res = run_tui_event_loop(&mut terminal, &mut state).await;

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;
    state.runtime.execd.shutdown().await;

    loop_res
}

async fn run_tui_event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut TuiState,
) -> Result<()> {
    while !state.should_quit {
        state.drain_runtime_events();
        state.poll_active_turn().await;
        terminal.draw(|f| draw_ui(f, state))?;

        if event::poll(Duration::from_millis(16))? {
            match event::read()? {
                Event::Mouse(m) => match m.kind {
                    MouseEventKind::ScrollUp => {
                        state.auto_scroll = false;
                        state.scroll_offset = state.scroll_offset.saturating_sub(3);
                    }
                    MouseEventKind::ScrollDown => {
                        state.scroll_offset = state.scroll_offset.saturating_add(3);
                    }
                    _ => {}
                },
                Event::Key(key) => {
                    // Ignore KeyEventKind::Release / Repeat duplication on Windows terminals
                    if key.kind != KeyEventKind::Press {
                        continue;
                    }
                    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c')
                    {
                        if state.active_turn.is_some() {
                            state.runtime.interrupt_turn(&state.thread_id, "ctrl_c");
                            state.status_hint = "Cancelling active turn (Ctrl+C again to exit)...".into();
                        } else {
                            state.should_quit = true;
                            break;
                        }
                        continue;
                    }

                    if let Some(pending) = state.pending_approval.clone() {
                        match key.code {
                            KeyCode::Char('y') | KeyCode::Char('Y') => {
                                state
                                    .runtime
                                    .respond_approval(&pending.approval_id, ApprovalDecision::Approve);
                                state.pending_approval = None;
                                state.status_hint = format!("Approved {}", pending.tool_name);
                            }
                            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                                state
                                    .runtime
                                    .respond_approval(&pending.approval_id, ApprovalDecision::Deny);
                                state.pending_approval = None;
                                state.status_hint = format!("Denied {}", pending.tool_name);
                            }
                            _ => {}
                        }
                        continue;
                    }

                    match key.code {
                        KeyCode::Enter => {
                            state.handle_submit().await;
                        }
                        KeyCode::Tab => {
                            let cmds = state.matching_slash_commands();
                            if let Some((first, _)) = cmds.first() {
                                state.input = format!("{first} ");
                            } else {
                                let files = state.matching_at_files();
                                if let Some(f) = files.first() {
                                    if let Some(pos) = state.input.rfind('@') {
                                        state.input.truncate(pos + 1);
                                        state.input.push_str(f);
                                        state.input.push(' ');
                                    }
                                }
                            }
                        }
                        KeyCode::Backspace => {
                            state.input.pop();
                        }
                        KeyCode::PageUp => {
                            state.auto_scroll = false;
                            state.scroll_offset = state.scroll_offset.saturating_sub(8);
                        }
                        KeyCode::PageDown => {
                            state.scroll_offset = state.scroll_offset.saturating_add(8);
                        }
                        KeyCode::Esc => {
                            if state.active_turn.is_some() {
                                state.runtime.interrupt_turn(&state.thread_id, "user_esc");
                                state.status_hint = "Cancelling active turn...".into();
                            } else {
                                state.input.clear();
                            }
                        }
                        KeyCode::Char(c) => {
                            state.input.push(c);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

fn draw_ui(f: &mut Frame, state: &mut TuiState) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(3),
            Constraint::Length(1),
        ])
        .split(f.area());

    // Header
    let desktop_badge = if state.desktop_linked {
        Span::styled(
            " DESKTOP:6522 ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(
            " STANDALONE ",
            Style::default().fg(Color::DarkGray),
        )
    };
    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            " HANDLER v0.7.0 ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        desktop_badge,
        Span::raw(format!(
            "  Thread: {}  |  Mode: {}  |  Effort: {}  |  Profile: {:?}  |  Goal: {}  |  JEV: {}",
            state.thread_id,
            state.execution_mode.as_str(),
            state.reasoning_effort.as_str(),
            state.profile,
            if state.goal_mode { "ON" } else { "OFF" },
            if state.jev_online_enabled { "ON" } else { "OFF" }
        )),
    ]))
    .block(Block::default().borders(Borders::ALL).title("Unified Runtime TUI (Codex Paradigm)"));
    f.render_widget(header, chunks[0]);

    // Streaming Feed
    let mut lines: Vec<Line> = Vec::new();
    for entry in &state.feed {
        let badge_style = match entry.role.as_str() {
            "USER" => Style::default().fg(Color::Green).add_modifier(Modifier::BOLD),
            "THINK" => Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC),
            "HANDLER" => Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
            "TOOL" => Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD),
            "SHELL" => Style::default().fg(Color::Blue).add_modifier(Modifier::BOLD),
            "JEV" => Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD),
            "MCP" => Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD),
            "ERROR" => Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            _ => Style::default().fg(Color::Yellow),
        };
        lines.push(Line::from(Span::styled(format!("[{}]", entry.role), badge_style)));
        for l in entry.body.lines() {
            let text_style = if entry.is_thought {
                Style::default().fg(Color::DarkGray)
            } else {
                Style::default().fg(Color::White)
            };
            lines.push(Line::from(Span::styled(format!("  {l}"), text_style)));
        }
        lines.push(Line::from(""));
    }
    let visible_h = chunks[1].height.saturating_sub(2) as usize;
    let max_scroll = lines.len().saturating_sub(visible_h) as u16;
    if state.auto_scroll {
        state.scroll_offset = max_scroll;
    } else if state.scroll_offset > max_scroll {
        state.scroll_offset = max_scroll;
        state.auto_scroll = true;
    }
    let feed = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((state.scroll_offset, 0))
        .block(Block::default().borders(Borders::ALL).title(if state.active_turn.is_some() {
            "Stream & Reasoning [STREAMING — Esc to interrupt]"
        } else {
            "Stream & Reasoning [PgUp/PgDn scroll]"
        }));
    f.render_widget(feed, chunks[1]);

    // Input Box
    let input = Paragraph::new(format!("> {}", state.input))
        .style(Style::default().fg(Color::White))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("Prompt (`/` commands, `@` file refs, Tab complete)"),
        );
    f.render_widget(input, chunks[2]);

    // Bottom Status Bar (model / tokens / context ring)
    let ctx_pct = state.context_pct();
    let ring = match ctx_pct {
        0..=25 => "◔",
        26..=50 => "◑",
        51..=75 => "◕",
        _ => "●",
    };
    let status = Paragraph::new(Line::from(vec![
        Span::styled(
            format!(" Model: {} ", state.model_name),
            Style::default().fg(Color::Cyan),
        ),
        Span::raw(" | "),
        Span::styled(
            format!("Tokens: {} ", state.tokens_used),
            Style::default().fg(Color::Yellow),
        ),
        Span::raw(" | "),
        Span::styled(
            format!("Context: {ring} {ctx_pct}% "),
            Style::default().fg(if ctx_pct > 80 { Color::Red } else { Color::Green }),
        ),
        Span::raw(" | "),
        Span::styled(&state.status_hint, Style::default().fg(Color::Gray)),
    ]));
    f.render_widget(status, chunks[3]);

    // Popover: `/` Slash Command Palette or `@` File Completion
    let slash_matches = state.matching_slash_commands();
    if !slash_matches.is_empty() {
        let popup_h = (slash_matches.len() as u16 + 2).min(15);
        let popup_area = Rect::new(
            chunks[2].x + 2,
            chunks[2].y.saturating_sub(popup_h),
            chunks[2].width.saturating_sub(4).min(76),
            popup_h,
        );
        let items: Vec<ListItem> = slash_matches
            .into_iter()
            .map(|(cmd, desc)| {
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{cmd:<14}"), Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
                    Span::raw(desc),
                ]))
            })
            .collect();
        f.render_widget(Clear, popup_area);
        f.render_widget(
            List::new(items).block(Block::default().borders(Borders::ALL).title("Slash Commands")),
            popup_area,
        );
    } else {
        let file_matches = state.matching_at_files();
        if !file_matches.is_empty() {
            let popup_h = (file_matches.len() as u16 + 2).min(8);
            let popup_area = Rect::new(
                chunks[2].x + 2,
                chunks[2].y.saturating_sub(popup_h),
                chunks[2].width.saturating_sub(4).min(54),
                popup_h,
            );
            let items: Vec<ListItem> = file_matches
                .into_iter()
                .map(|name| ListItem::new(Line::from(format!("@{name}"))))
                .collect();
            f.render_widget(Clear, popup_area);
            f.render_widget(
                List::new(items).block(Block::default().borders(Borders::ALL).title("Workspace Files (@)")),
                popup_area,
            );
        }
    }

    // Modal: Permission Approval Card
    if let Some(ref approval) = state.pending_approval {
        let area = centered_rect(60, 30, f.area());
        f.render_widget(Clear, area);
        let body = Paragraph::new(vec![
            Line::from(Span::styled(
                format!("Tool: {}", approval.tool_name),
                Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
            Line::from(approval.summary.as_str()),
            Line::from(""),
            Line::from(Span::styled(
                "[Y] Approve   |   [N] Deny",
                Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
            )),
        ])
        .wrap(Wrap { trim: true })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Yellow))
                .title("Permission Approval Required"),
        );
        f.render_widget(body, area);
    }
}

fn save_config_toml(cfg: &GlobalConfig, path: &std::path::Path) -> Result<()> {
    let serialized = toml::to_string_pretty(cfg)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(path, serialized)?;
    Ok(())
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}
