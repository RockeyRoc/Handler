//! Full-Screen Interactive `ratatui` TUI (Default `handler` entry, v0.7.2).
//!
//! Aligns CLI UX 1:1 with Handler Desktop:
//! - Live streaming Thinking / Output feed
//! - Unified `/` slash command palette (`/goal`, `/compact`, `/small-model`, `/mcp`, `/report`, `/clear`, `/quit`)
//! - `@` workspace file reference completion
//! - Interactive Permission Approval Card (`[Y] Approve / [N] Deny`)
//! - Bottom Status Bar (active model, token usage, context ring %, prompt profile, Lazy MCP status)

use crate::assets::{
    delete_cli_project, delete_cli_task, discover_cli_hosts, fetch_all_workspaces,
    focus_desktop_session, open_or_init_standalone_workspace, open_unified_runtime,
    persist_host_selection, save_cli_ssh_host, CliHostOption, DesktopWorkspaceItem,
};
use anyhow::Result;
use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
        MouseButton, MouseEventKind,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use handler_core::{
    derive_adaptive_title, is_placeholder_title, sanitize_llm_generated_title, ExecutionMode,
    GlobalConfig, JudgeBackendConfig, JudgeChainEntry, LocalJudgeProtocol, ProviderConfig,
    ReasoningEffort, Workspace,
};
use handler_execd::ExecdRequest;
use handler_gateway::build_secret_store;
use handler_runtime::{
    ApprovalDecision, HandlerRuntime, PromptProfile, RuntimeClientSurface, RuntimeEvent,
    TurnOutcome, TurnRequest,
};
use crate::tui_v072::{
    draw_v072_ui_interactive, PickerOption, PickerViewModel, ProviderFormField,
    ProviderFormViewModel, SidebarGroupMode, SidebarRow, SidebarRowKind, SidebarStatusFilter,
    TuiFeedItem, TuiHitMap, TuiInteractiveView, TuiRenderModel, TuiSideChatLine,
};
use ratatui::{backend::CrosstermBackend, Frame, Terminal};
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc};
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
    meta_footer: Option<String>,
}

#[derive(Debug, Clone)]
struct PendingApproval {
    approval_id: String,
    tool_name: String,
    summary: String,
}

#[derive(Debug, Clone)]
enum ModelWizardStep {
    SelectModel,
    SelectMode { chosen_model: String },
    SelectEffort { chosen_model: String, chosen_mode: ExecutionMode },
    SelectContext {
        chosen_model: String,
        chosen_mode: ExecutionMode,
        chosen_effort: ReasoningEffort,
    },
}

#[derive(Debug, Clone)]
struct ModelWizardState {
    step: ModelWizardStep,
    selected: usize,
    options: Vec<PickerOption>,
}

#[derive(Debug, Clone)]
struct ProviderWizardState {
    fields: Vec<ProviderFormField>,
    active_field: usize,
    error: Option<String>,
}

#[derive(Debug, Clone)]
enum HostWizardStep {
    SelectHost,
    SelectHostConfig { chosen_host: CliHostOption },
}

#[derive(Debug, Clone)]
struct HostWizardState {
    step: HostWizardStep,
    selected: usize,
    options: Vec<PickerOption>,
    hosts: Vec<CliHostOption>,
}

#[derive(Debug, Clone)]
enum PendingDeleteTarget {
    Task {
        workspace_path: PathBuf,
        thread_id: String,
        label: String,
    },
    Project {
        workspace_path: PathBuf,
        label: String,
    },
}

enum BgHydrationMsg {
    DesktopLinked(bool),
    WorkspacesLoaded(Vec<DesktopWorkspaceItem>),
    HostsLoaded(Vec<CliHostOption>),
    WorkspaceSwitched(Result<(Arc<HandlerRuntime>, String, String, Vec<FeedEntry>), String>),
    TitleRefined { thread_id: String, title: String },
}

const SLASH_COMMANDS: &[(&str, &str)] = &[
    ("/model", "4-step picker: Model -> Mode -> Reasoning Effort -> Context"),
    ("/host", "Interactive host selector: Local / WSL distros / Desktop SSH hosts"),
    ("/provider", "Add a new LLM provider interactively (OS Keyring encrypted)"),
    ("/btw", "Zero-pollution companion side chat (`/btw <question>`, Ctrl+B)"),
    ("/projects", "Open Projects & Tasks sidebar (← / Ctrl+G) or switch project"),
    ("/ctf", "Inspect local 7-category CTF challenge board"),
    ("/cluster", "Inspect Swarm cluster status / freeze / budgets"),
    ("/hosts", "Open interactive host selector (alias of /host)"),
    ("/profile", "Switch Minimal vs Guided prompt profile"),
    ("/writeup", "Generate human-craft reproducible Writeup (`writeup-human-craft`)"),
    ("/desktop", "Hand off & focus current session live in Handler Desktop"),
    ("/resume", "List or resume shared SQLite thread (`/resume [id|last]`)"),
    ("/new", "Start a new conversation thread in current workspace"),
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
    bg_tx: mpsc::UnboundedSender<BgHydrationMsg>,
    bg_rx: mpsc::UnboundedReceiver<BgHydrationMsg>,
    active_turn: Option<JoinHandle<Result<TurnOutcome>>>,
    active_turn_started: Option<Instant>,
    active_turn_prompt: Option<String>,
    auto_titled_initial: Option<String>,
    streaming_entry_idx: Option<usize>,
    streaming_thought_idx: Option<usize>,
    in_think_tag: bool,
    config_path: PathBuf,
    thread_id: String,
    active_title: String,
    input: String,
    cursor_pos: usize,
    feed: Vec<FeedEntry>,
    scroll_offset: u16,
    auto_scroll: bool,
    desktop_linked: bool,
    cached_projects: Vec<DesktopWorkspaceItem>,
    cached_at_files: Vec<String>,
    cached_at_files_refreshed: Instant,
    sidebar_open: bool,
    sidebar_focused: bool,
    sidebar_group_mode: SidebarGroupMode,
    sidebar_status_filter: SidebarStatusFilter,
    sidebar_working_count: usize,
    sidebar_ready_count: usize,
    sidebar_rows: Vec<SidebarRow>,
    sidebar_selected: usize,
    sidebar_scroll: usize,
    expanded_projects: std::collections::HashSet<String>,
    switching_workspace: bool,
    model_wizard: Option<ModelWizardState>,
    host_wizard: Option<HostWizardState>,
    provider_wizard: Option<ProviderWizardState>,
    ssh_host_wizard: Option<ProviderWizardState>,
    pending_delete: Option<PendingDeleteTarget>,
    available_hosts: Vec<CliHostOption>,
    active_host_id: String,
    active_host_label: String,
    shortcuts_help_open: bool,
    slash_selected: usize,
    last_hit_map: TuiHitMap,
    spinner_tick: usize,
    dirty: bool,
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
    thoughts_expanded: bool,
    tools_expanded: bool,
    tool_details_expanded: bool,
    side_chat_open: bool,
    command_palette_open: bool,
    cluster_frozen: bool,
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
        bg_tx: mpsc::UnboundedSender<BgHydrationMsg>,
        bg_rx: mpsc::UnboundedReceiver<BgHydrationMsg>,
    ) -> Self {
        let events_rx = runtime.subscribe();
        let metrics = runtime.lazy_mcp.metrics();
        let mut feed: Vec<FeedEntry> = Vec::new();
        let mut active_title = String::new();

        // Hydrate any persisted messages & adaptive title from shared SQLite (so Desktop threads open seamlessly!)
        if let Ok(store) = runtime.open_store() {
            if let Ok(run) = store.get_run(&thread_id) {
                if !is_placeholder_title(run.title.as_deref()) {
                    active_title = run.title.unwrap_or_default().trim().to_string();
                } else if !is_placeholder_title(Some(&run.goal)) {
                    active_title = derive_adaptive_title(&run.goal);
                }
            }
            if let Ok(msgs) = store.list_chat_messages(&thread_id) {
                for m in msgs.into_iter().rev().take(20).rev() {
                    if let Some(ref th) = m.thinking {
                        if !th.trim().is_empty() {
                            feed.push(FeedEntry {
                                role: "THINK".into(),
                                body: th.trim().to_string(),
                                is_thought: true,
                                meta_footer: None,
                            });
                        }
                    }
                    let role = match m.role.as_str() {
                        "assistant" => "HANDLER",
                        "user" => "USER",
                        _ => "SYSTEM",
                    };
                    let meta_footer = if role == "HANDLER" {
                        m.elapsed_ms.map(|ms| format!("Worked for {:.1}s", ms as f64 / 1000.0))
                    } else {
                        None
                    };
                    feed.push(FeedEntry {
                        role: role.into(),
                        body: m.content,
                        is_thought: false,
                        meta_footer,
                    });
                }
            }
        }

        let init_wsl = runtime.config.shell.wsl_distro.trim().to_string();
        let (active_host_id, active_host_label) = if !init_wsl.is_empty() {
            (format!("wsl:{init_wsl}"), format!("{init_wsl} (WSL)"))
        } else {
            (
                "host_local".to_string(),
                if cfg!(windows) {
                    "本机 Windows".to_string()
                } else {
                    "本机 Local".to_string()
                },
            )
        };
        let mut expanded_projects = std::collections::HashSet::new();
        expanded_projects.insert("__standalone__".to_string());
        expanded_projects.insert(
            runtime
                .workspace
                .root()
                .to_string_lossy()
                .to_ascii_lowercase(),
        );

        let mut st = Self {
            runtime,
            events_rx,
            bg_tx,
            bg_rx,
            active_turn: None,
            active_turn_started: None,
            active_turn_prompt: None,
            auto_titled_initial: None,
            streaming_entry_idx: None,
            streaming_thought_idx: None,
            in_think_tag: false,
            config_path,
            thread_id,
            active_title,
            input: String::new(),
            cursor_pos: 0,
            feed,
            scroll_offset: 0,
            auto_scroll: true,
            desktop_linked,
            cached_projects: Vec::new(),
            cached_at_files: Vec::new(),
            cached_at_files_refreshed: Instant::now() - Duration::from_secs(60),
            sidebar_open: false,
            sidebar_focused: false,
            sidebar_group_mode: SidebarGroupMode::Project,
            sidebar_status_filter: SidebarStatusFilter::All,
            sidebar_working_count: 0,
            sidebar_ready_count: 0,
            sidebar_rows: Vec::new(),
            sidebar_selected: 0,
            sidebar_scroll: 0,
            expanded_projects,
            switching_workspace: false,
            model_wizard: None,
            host_wizard: None,
            provider_wizard: None,
            ssh_host_wizard: None,
            pending_delete: None,
            available_hosts: Vec::new(),
            active_host_id,
            active_host_label,
            shortcuts_help_open: false,
            slash_selected: 0,
            last_hit_map: TuiHitMap::default(),
            spinner_tick: 0,
            dirty: true,
            profile: PromptProfile::Minimal,
            execution_mode: ExecutionMode::Solo,
            reasoning_effort: ReasoningEffort::High,
            jev_online_enabled,
            goal_mode: false,
            model_name,
            available_models,
            tokens_used: metrics.first_turn_estimated_tokens,
            context_limit: 256_000,
            pending_approval: None,
            status_hint: "Ready — ← projects | /model | /host | /provider | Ctrl+T think | Ctrl+O steps".into(),
            should_quit: false,
            thoughts_expanded: false,
            tools_expanded: false,
            tool_details_expanded: false,
            side_chat_open: false,
            command_palette_open: false,
            cluster_frozen: false,
        };
        st.rebuild_sidebar_rows();
        st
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

    fn matching_at_files(&mut self) -> Vec<String> {
        let Some(pos) = self.input.rfind('@') else {
            return Vec::new();
        };
        let prefix = &self.input[pos + 1..];
        if prefix.contains(' ') {
            return Vec::new();
        }
        // Cache directory listing for 5 seconds so keystrokes never stall on filesystem I/O
        if self.cached_at_files_refreshed.elapsed() >= Duration::from_secs(5) {
            let mut fresh = Vec::new();
            if let Ok(entries) = std::fs::read_dir(self.runtime.workspace.root()) {
                for e in entries.flatten().take(60) {
                    let name = e.file_name().to_string_lossy().to_string();
                    if !name.starts_with('.') {
                        fresh.push(name);
                    }
                }
            }
            fresh.sort();
            self.cached_at_files = fresh;
            self.cached_at_files_refreshed = Instant::now();
        }
        let low = prefix.to_ascii_lowercase();
        self.cached_at_files
            .iter()
            .filter(|name| low.is_empty() || name.to_ascii_lowercase().contains(&low))
            .take(6)
            .cloned()
            .collect()
    }

    fn drain_bg_messages(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.bg_rx.try_recv() {
            match msg {
                BgHydrationMsg::DesktopLinked(linked) => {
                    self.desktop_linked = linked;
                    changed = true;
                }
                BgHydrationMsg::WorkspacesLoaded(items) => {
                    self.cached_projects = items;
                    self.rebuild_sidebar_rows();
                    changed = true;
                }
                BgHydrationMsg::HostsLoaded(hosts) => {
                    if !hosts.is_empty() {
                        self.available_hosts = hosts;
                        if let Some(matched) = self
                            .available_hosts
                            .iter()
                            .find(|h| h.id == self.active_host_id)
                        {
                            self.active_host_label = matched.label.clone();
                        }
                        if self.host_wizard.is_some() {
                            self.open_host_wizard();
                        }
                    }
                    changed = true;
                }
                BgHydrationMsg::WorkspaceSwitched(res) => {
                    self.switching_workspace = false;
                    match res {
                        Ok((new_rt, new_thread_id, new_title, new_feed)) => {
                            self.events_rx = new_rt.subscribe();
                            self.runtime = new_rt;
                            self.thread_id = new_thread_id.clone();
                            self.active_title = new_title.clone();
                            let ws_key = self
                                .runtime
                                .workspace
                                .root()
                                .to_string_lossy()
                                .to_ascii_lowercase();
                            self.expanded_projects.insert(ws_key);
                            set_terminal_window_title(&new_title);
                            self.feed = new_feed;
                            self.cached_at_files_refreshed = Instant::now() - Duration::from_secs(60);
                            self.status_hint = format!(
                                "• Switched -> {} ({})",
                                if new_title.is_empty() {
                                    self.runtime.workspace.root().display().to_string()
                                } else {
                                    new_title
                                },
                                crate::tui_v072::short_thread_code(&new_thread_id)
                            );
                            self.rebuild_sidebar_rows();
                            self.auto_scroll = true;
                        }
                        Err(e) => {
                            self.status_hint = format!("Switch failed: {e}");
                            self.feed.push(FeedEntry {
                                role: "ERROR".into(),
                                body: format!("Workspace switch failed: {e}"),
                                is_thought: false,
                                meta_footer: None,
                            });
                        }
                    }
                    changed = true;
                }
                BgHydrationMsg::TitleRefined { thread_id, title } => {
                    let _ = self.runtime.rename_thread(&thread_id, &title);
                    if thread_id == self.thread_id {
                        self.active_title = title.clone();
                        set_terminal_window_title(&title);
                    }
                    for p in &mut self.cached_projects {
                        for t in &mut p.threads {
                            if t.thread_id == thread_id {
                                t.title = title.clone();
                            }
                        }
                    }
                    self.rebuild_sidebar_rows();
                    changed = true;
                }
            }
        }
        changed
    }

    fn rebuild_sidebar_rows(&mut self) {
        let mut rows: Vec<SidebarRow> = Vec::new();
        let current_ws = self
            .runtime
            .workspace
            .root()
            .to_string_lossy()
            .to_string();
        let current_is_standalone = self.runtime.workspace.config().is_standalone
            || self
                .runtime
                .workspace
                .config()
                .project_slug
                .eq_ignore_ascii_case("standalone")
            || self
                .runtime
                .workspace
                .config()
                .project_slug
                .eq_ignore_ascii_case("handler_tui");

        // Unified entry representation for Codex-style Project vs Independent (`~`) grouping & status filters
        struct Entry {
            workspace_path: String,
            thread_id: String,
            title: String,
            status: String,
            project_name: String,
            is_standalone: bool,
            is_active: bool,
        }

        let mut all_entries: Vec<Entry> = Vec::new();
        let mut seen_threads = std::collections::HashSet::new();

        // 1. Live SQLite threads in the active workspace
        let cur_proj_name = if current_is_standalone {
            "~".to_string()
        } else {
            self.runtime
                .workspace
                .config()
                .effective_display_name()
                .to_string()
        };
        let cur_threads = self.runtime.list_threads().unwrap_or_default();
        for t in cur_threads.iter().take(20) {
            if !seen_threads.insert(t.thread_id.clone()) {
                continue;
            }
            let is_active = t.thread_id == self.thread_id;
            let title = if is_active && !self.active_title.trim().is_empty() {
                self.active_title.clone()
            } else if !is_placeholder_title(t.title.as_deref()) {
                t.title.clone().unwrap_or_default().trim().to_string()
            } else if !is_placeholder_title(Some(&t.goal)) {
                derive_adaptive_title(&t.goal)
            } else {
                "新对话".to_string()
            };
            let live_status = if is_active && self.active_turn.is_some() {
                "running".to_string()
            } else {
                t.status.clone()
            };
            all_entries.push(Entry {
                workspace_path: current_ws.clone(),
                thread_id: t.thread_id.clone(),
                title,
                status: live_status,
                project_name: cur_proj_name.clone(),
                is_standalone: current_is_standalone,
                is_active,
            });
        }

        // 2. Hydrated threads from Desktop / local workspaces (separating Independent `~` vs real Projects!)
        for proj in &self.cached_projects {
            if proj.path.eq_ignore_ascii_case(&current_ws) {
                continue;
            }
            let p_name = if proj.is_standalone {
                "~".to_string()
            } else if !proj.display_name.trim().is_empty() {
                proj.display_name.clone()
            } else {
                PathBuf::from(&proj.path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| proj.path.clone())
            };
            for th in &proj.threads {
                if !seen_threads.insert(th.thread_id.clone()) {
                    continue;
                }
                all_entries.push(Entry {
                    workspace_path: th.workspace_path.clone(),
                    thread_id: th.thread_id.clone(),
                    title: th.title.clone(),
                    status: th.status.clone(),
                    project_name: p_name.clone(),
                    is_standalone: proj.is_standalone,
                    is_active: false,
                });
            }
        }

        // Compute Working vs Ready counters (Image 4)
        let working_count = all_entries
            .iter()
            .filter(|e| e.status.eq_ignore_ascii_case("running") || e.status.eq_ignore_ascii_case("working"))
            .count();
        let ready_count = all_entries.len().saturating_sub(working_count);
        self.sidebar_working_count = working_count;
        self.sidebar_ready_count = ready_count;

        let matches_filter = |status: &str| -> bool {
            let is_w = status.eq_ignore_ascii_case("running") || status.eq_ignore_ascii_case("working");
            match self.sidebar_status_filter {
                SidebarStatusFilter::All => true,
                SidebarStatusFilter::Working => is_w,
                SidebarStatusFilter::Ready => !is_w,
            }
        };

        match self.sidebar_group_mode {
            SidebarGroupMode::Flat => {
                // Flat mode: all conversations cleanly sorted (active first) with project badge
                let standalone_ws_path = Workspace::default_workspaces_root()
                    .join("standalone")
                    .display()
                    .to_string();
                rows.push(SidebarRow {
                    label: "新独立对话".into(),
                    sublabel: String::new(),
                    is_active: false,
                    kind: SidebarRowKind::NewTaskAction {
                        workspace_path: if current_is_standalone {
                            current_ws.clone()
                        } else {
                            standalone_ws_path
                        },
                    },
                });
                for e in all_entries.into_iter().filter(|e| matches_filter(&e.status)) {
                    rows.push(SidebarRow {
                        label: e.title,
                        sublabel: e.status.clone(),
                        is_active: e.is_active,
                        kind: SidebarRowKind::TaskItem {
                            workspace_path: e.workspace_path,
                            thread_id: e.thread_id,
                            status: e.status,
                            project_tag: e.project_name,
                        },
                    });
                }
            }
            SidebarGroupMode::Project => {
                // Section A: Independent Conversations (`~`) — Image 4 style!
                let indep_entries: Vec<&Entry> = all_entries
                    .iter()
                    .filter(|e| e.is_standalone && matches_filter(&e.status))
                    .collect();
                let standalone_ws_path = if current_is_standalone {
                    current_ws.clone()
                } else {
                    self.cached_projects
                        .iter()
                        .find(|p| p.is_standalone)
                        .map(|p| p.path.clone())
                        .unwrap_or_else(|| {
                            Workspace::default_workspaces_root()
                                .join("standalone")
                                .display()
                                .to_string()
                        })
                };
                let indep_expanded = self.expanded_projects.contains("__standalone__");
                rows.push(SidebarRow {
                    label: "~".into(),
                    sublabel: standalone_ws_path.clone(),
                    is_active: current_is_standalone,
                    kind: SidebarRowKind::ProjectHeader {
                        workspace_path: standalone_ws_path.clone(),
                        task_count: indep_entries.len(),
                        is_standalone: true,
                        is_expanded: indep_expanded,
                    },
                });
                if indep_expanded {
                    for e in indep_entries.iter().take(12) {
                        rows.push(SidebarRow {
                            label: e.title.clone(),
                            sublabel: e.status.clone(),
                            is_active: e.is_active,
                            kind: SidebarRowKind::TaskItem {
                                workspace_path: e.workspace_path.clone(),
                                thread_id: e.thread_id.clone(),
                                status: e.status.clone(),
                                project_tag: "~".into(),
                            },
                        });
                    }
                    rows.push(SidebarRow {
                        label: "新独立对话".into(),
                        sublabel: String::new(),
                        is_active: false,
                        kind: SidebarRowKind::NewTaskAction {
                            workspace_path: standalone_ws_path,
                        },
                    });
                }

                // Section B: Real Projects (`!is_standalone`) — expandable right inside the sidebar!
                let mut seen_proj_paths = std::collections::HashSet::new();
                if !current_is_standalone {
                    let cur_key = current_ws.to_ascii_lowercase();
                    seen_proj_paths.insert(cur_key.clone());
                    let cur_expanded = self.expanded_projects.contains(&cur_key);
                    let cur_proj_entries: Vec<&Entry> = all_entries
                        .iter()
                        .filter(|e| {
                            !e.is_standalone
                                && e.workspace_path.eq_ignore_ascii_case(&current_ws)
                                && matches_filter(&e.status)
                        })
                        .collect();
                    rows.push(SidebarRow {
                        label: cur_proj_name.clone(),
                        sublabel: current_ws.clone(),
                        is_active: true,
                        kind: SidebarRowKind::ProjectHeader {
                            workspace_path: current_ws.clone(),
                            task_count: cur_proj_entries.len(),
                            is_standalone: false,
                            is_expanded: cur_expanded,
                        },
                    });
                    if cur_expanded {
                        for e in cur_proj_entries.iter().take(12) {
                            rows.push(SidebarRow {
                                label: e.title.clone(),
                                sublabel: e.status.clone(),
                                is_active: e.is_active,
                                kind: SidebarRowKind::TaskItem {
                                    workspace_path: e.workspace_path.clone(),
                                    thread_id: e.thread_id.clone(),
                                    status: e.status.clone(),
                                    project_tag: cur_proj_name.clone(),
                                },
                            });
                        }
                        rows.push(SidebarRow {
                            label: "New Task".into(),
                            sublabel: String::new(),
                            is_active: false,
                            kind: SidebarRowKind::NewTaskAction {
                                workspace_path: current_ws.clone(),
                            },
                        });
                    }
                }

                for proj in &self.cached_projects {
                    let p_key = proj.path.to_ascii_lowercase();
                    if proj.is_standalone || !seen_proj_paths.insert(p_key.clone()) {
                        continue;
                    }
                    let p_name = if !proj.display_name.trim().is_empty() {
                        proj.display_name.clone()
                    } else {
                        PathBuf::from(&proj.path)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| proj.path.clone())
                    };
                    let p_entries: Vec<&Entry> = all_entries
                        .iter()
                        .filter(|e| {
                            !e.is_standalone
                                && e.workspace_path.eq_ignore_ascii_case(&proj.path)
                                && matches_filter(&e.status)
                        })
                        .collect();
                    let p_expanded = self.expanded_projects.contains(&p_key);
                    rows.push(SidebarRow {
                        label: p_name.clone(),
                        sublabel: proj.path.clone(),
                        is_active: false,
                        kind: SidebarRowKind::ProjectHeader {
                            workspace_path: proj.path.clone(),
                            task_count: p_entries.len(),
                            is_standalone: false,
                            is_expanded: p_expanded,
                        },
                    });
                    if p_expanded {
                        for e in p_entries.iter().take(12) {
                            rows.push(SidebarRow {
                                label: e.title.clone(),
                                sublabel: e.status.clone(),
                                is_active: e.is_active,
                                kind: SidebarRowKind::TaskItem {
                                    workspace_path: e.workspace_path.clone(),
                                    thread_id: e.thread_id.clone(),
                                    status: e.status.clone(),
                                    project_tag: p_name.clone(),
                                },
                            });
                        }
                        rows.push(SidebarRow {
                            label: "New Task".into(),
                            sublabel: String::new(),
                            is_active: false,
                            kind: SidebarRowKind::NewTaskAction {
                                workspace_path: proj.path.clone(),
                            },
                        });
                    }
                }
            }
        }

        if self.sidebar_selected >= rows.len() {
            self.sidebar_selected = rows.len().saturating_sub(1);
        }
        self.sidebar_rows = rows;
    }

    fn context_label(&self) -> String {
        if self.context_limit >= 1_000_000 {
            "1M".to_string()
        } else {
            format!("{}K", self.context_limit / 1000)
        }
    }

    fn open_model_wizard(&mut self) {
        let cfg = GlobalConfig::load_or_default(&self.config_path);
        let mut opts: Vec<PickerOption> = Vec::new();
        let mut seen = std::collections::HashSet::new();

        // Routing groups first (legion / judge / local / custom)
        for (gname, gcfg) in &cfg.agent_groups {
            let id = format!("group/{gname}");
            if seen.insert(id.clone()) {
                let desc = gcfg
                    .display_name
                    .clone()
                    .unwrap_or_else(|| format!("Routing group ({}, {} members)", gcfg.strategy, gcfg.members.len()));
                opts.push(PickerOption {
                    is_current: self.model_name == id,
                    id,
                    label: format!("group/{gname}"),
                    description: desc,
                });
            }
        }

        // All configured provider models
        for (pname, pcfg) in &cfg.providers {
            let p_label = pcfg.display_name.as_deref().unwrap_or(pname);
            for m in &pcfg.models {
                if !m.trim().is_empty() && seen.insert(m.clone()) {
                    opts.push(PickerOption {
                        is_current: self.model_name == *m,
                        id: m.clone(),
                        label: m.clone(),
                        description: format!("{p_label} · {}", pcfg.base_url),
                    });
                }
            }
        }

        for m in &self.available_models {
            if !m.trim().is_empty() && seen.insert(m.clone()) {
                opts.push(PickerOption {
                    is_current: self.model_name == *m,
                    id: m.clone(),
                    label: m.clone(),
                    description: "Configured session model".into(),
                });
            }
        }

        opts.push(PickerOption {
            id: "__ADD_PROVIDER__".into(),
            label: "+ Add Model Provider...".into(),
            description: "添加新模型供应商（Base URL / API Key Keyring / 模型列表）".into(),
            is_current: false,
        });

        let selected = opts.iter().position(|o| o.is_current).unwrap_or(0);
        self.model_wizard = Some(ModelWizardState {
            step: ModelWizardStep::SelectModel,
            selected,
            options: opts,
        });
        self.command_palette_open = false;
        self.dirty = true;
    }

    fn open_host_wizard(&mut self) {
        self.model_wizard = None;
        self.provider_wizard = None;
        self.ssh_host_wizard = None;
        self.command_palette_open = false;

        if self.available_hosts.is_empty() {
            let cfg = GlobalConfig::load_or_default(&self.config_path);
            self.available_hosts = discover_cli_hosts(&cfg);
        }

        let mut options: Vec<PickerOption> = self
            .available_hosts
            .iter()
            .map(|h| PickerOption {
                id: h.id.clone(),
                label: h.label.clone(),
                description: h.detail.clone(),
                is_current: h.id == self.active_host_id,
            })
            .collect();
        options.push(PickerOption {
            id: "__ADD_SSH_HOST__".into(),
            label: "+ Add SSH Host...".into(),
            description: "添加新 SSH 远程主机（密码加密存系统 Keyring，同步 Desktop）".into(),
            is_current: false,
        });
        let selected = options.iter().position(|o| o.is_current).unwrap_or(0);
        self.host_wizard = Some(HostWizardState {
            step: HostWizardStep::SelectHost,
            selected,
            options,
            hosts: self.available_hosts.clone(),
        });
        self.dirty = true;
    }

    fn open_ssh_host_wizard(&mut self) {
        self.host_wizard = None;
        self.model_wizard = None;
        self.provider_wizard = None;
        self.command_palette_open = false;
        self.ssh_host_wizard = Some(ProviderWizardState {
            fields: vec![
                ProviderFormField {
                    label: "Host Alias".into(),
                    value: String::new(),
                    placeholder: "e.g. prod-kali / ctf-box".into(),
                    is_secret: false,
                },
                ProviderFormField {
                    label: "Host / IP".into(),
                    value: String::new(),
                    placeholder: "e.g. 192.168.1.50 or box.example.com".into(),
                    is_secret: false,
                },
                ProviderFormField {
                    label: "Port".into(),
                    value: "22".into(),
                    placeholder: "22".into(),
                    is_secret: false,
                },
                ProviderFormField {
                    label: "Username".into(),
                    value: "root".into(),
                    placeholder: "root / ubuntu / kali".into(),
                    is_secret: false,
                },
                ProviderFormField {
                    label: "Password / Key".into(),
                    value: String::new(),
                    placeholder: "密码 / 私钥路径(~/.ssh/id_ed25519) / 留空走 SSH Agent".into(),
                    is_secret: true,
                },
            ],
            active_field: 0,
            error: None,
        });
        self.dirty = true;
    }

    fn save_ssh_host_wizard(&mut self) {
        let Some(mut form) = self.ssh_host_wizard.clone() else {
            return;
        };
        let alias = form.fields[0].value.trim().to_string();
        let host = form.fields[1].value.trim().to_string();
        let port: u16 = form.fields[2].value.trim().parse().unwrap_or(22);
        let user = form.fields[3].value.trim().to_string();
        let auth = form.fields[4].value.trim().to_string();

        match save_cli_ssh_host(&alias, &host, port, &user, &auth) {
            Ok(created) => {
                self.ssh_host_wizard = None;
                self.available_hosts.push(created.clone());
                self.active_host_id = created.id.clone();
                self.active_host_label = created.label.clone();
                let msg = format!(
                    "• Added SSH host `{}` ({}) -> synced to Desktop hosts.json",
                    created.label, created.detail
                );
                self.status_hint = msg.clone();
                self.feed.push(FeedEntry {
                    role: "SYSTEM".into(),
                    body: msg,
                    is_thought: false,
                    meta_footer: None,
                });
            }
            Err(e) => {
                form.error = Some(format!("保存 SSH 主机失败: {e}"));
                self.ssh_host_wizard = Some(form);
            }
        }
        self.dirty = true;
    }

    fn advance_host_wizard(&mut self) {
        let Some(wiz) = self.host_wizard.clone() else {
            return;
        };
        let Some(chosen_opt) = wiz.options.get(wiz.selected) else {
            return;
        };

        match wiz.step {
            HostWizardStep::SelectHost => {
                if chosen_opt.id == "__ADD_SSH_HOST__" {
                    self.open_ssh_host_wizard();
                    return;
                }
                let Some(chosen_host) = wiz.hosts.iter().find(|h| h.id == chosen_opt.id).cloned()
                else {
                    self.host_wizard = None;
                    return;
                };
                let step2_opts = if chosen_host.kind == "local" && cfg!(windows) {
                    vec![
                        PickerOption {
                            id: "session:power_shell".into(),
                            label: "PowerShell · 当前会话".into(),
                            description: "本机 Windows PowerShell 执行（仅本次 CLI 会话）".into(),
                            is_current: true,
                        },
                        PickerOption {
                            id: "global:power_shell".into(),
                            label: "PowerShell · 设为全局默认".into(),
                            description: "写入 handler.toml 与 hosts.json，与 Desktop 同步".into(),
                            is_current: false,
                        },
                        PickerOption {
                            id: "session:cmd".into(),
                            label: "CMD (UTF-8) · 当前会话".into(),
                            description: "使用命令提示符执行本地命令".into(),
                            is_current: false,
                        },
                        PickerOption {
                            id: "session:git_bash".into(),
                            label: "Git Bash · 当前会话".into(),
                            description: "使用 Git Bash POSIX 环境执行本地命令".into(),
                            is_current: false,
                        },
                    ]
                } else {
                    vec![
                        PickerOption {
                            id: "session".into(),
                            label: "仅当前会话生效".into(),
                            description: format!("本次 CLI 会话立即切换到 {}", chosen_host.label),
                            is_current: true,
                        },
                        PickerOption {
                            id: "project".into(),
                            label: "设为当前项目默认主机".into(),
                            description: "写入当前项目 workspace.toml，与 Desktop 同步".into(),
                            is_current: false,
                        },
                        PickerOption {
                            id: "global".into(),
                            label: "设为全局默认主机".into(),
                            description: "写入 handler.toml 与 hosts.json，Desktop 与 CLI 同步生效".into(),
                            is_current: false,
                        },
                    ]
                };
                self.host_wizard = Some(HostWizardState {
                    step: HostWizardStep::SelectHostConfig { chosen_host },
                    selected: 0,
                    options: step2_opts,
                    hosts: wiz.hosts,
                });
            }
            HostWizardStep::SelectHostConfig { chosen_host } => {
                let (scope, shell_opt) = match chosen_opt.id.split_once(':') {
                    Some((sc, sh)) => (sc, Some(sh)),
                    None => (chosen_opt.id.as_str(), None),
                };
                self.active_host_id = chosen_host.id.clone();
                self.active_host_label = if let Some(sh) = shell_opt {
                    let sh_name = match sh {
                        "cmd" => "CMD",
                        "git_bash" => "Git Bash",
                        _ => "PowerShell",
                    };
                    format!("本机 Windows ({sh_name})")
                } else {
                    chosen_host.label.clone()
                };
                if let Some(ref distro) = chosen_host.wsl_distro {
                    self.runtime = self.runtime.with_wsl_distro(distro.clone());
                    self.events_rx = self.runtime.subscribe();
                }
                let persist_note = persist_host_selection(
                    &self.config_path,
                    self.runtime.workspace.root(),
                    &chosen_host,
                    shell_opt,
                    scope,
                )
                .unwrap_or_else(|e| format!("会话已切换（持久化提示: {e}）"));
                self.host_wizard = None;
                let msg = format!(
                    "• Execution host switched to {} · {}",
                    self.active_host_label, persist_note
                );
                self.status_hint = msg.clone();
                self.feed.push(FeedEntry {
                    role: "SYSTEM".into(),
                    body: msg,
                    is_thought: false,
                    meta_footer: None,
                });
            }
        }
        self.dirty = true;
    }

    fn step_back_host_wizard(&mut self) {
        let Some(wiz) = self.host_wizard.clone() else {
            return;
        };
        match wiz.step {
            HostWizardStep::SelectHost => {
                self.host_wizard = None;
            }
            HostWizardStep::SelectHostConfig { .. } => {
                self.open_host_wizard();
            }
        }
        self.dirty = true;
    }

    async fn execute_pending_delete(&mut self, target: PendingDeleteTarget) {
        let wsl_distro = self.runtime.config.shell.wsl_distro.clone();
        let current_ws = self.runtime.workspace.root().to_string_lossy().to_string();
        match target {
            PendingDeleteTarget::Task {
                workspace_path,
                thread_id,
                label,
            } => {
                let ws_clone = workspace_path.clone();
                let tid_clone = thread_id.clone();
                let res = tokio::task::spawn_blocking(move || {
                    delete_cli_task(&ws_clone, &tid_clone, &wsl_distro)
                })
                .await
                .unwrap_or_else(|e| Err(anyhow::anyhow!("{e}")));
                match res {
                    Ok(msg) => {
                        for p in &mut self.cached_projects {
                            p.threads.retain(|t| t.thread_id != thread_id);
                        }
                        self.cached_projects.retain(|p| {
                            !(p.is_standalone
                                && p.path.eq_ignore_ascii_case(&workspace_path.to_string_lossy())
                                && p.threads.is_empty())
                        });
                        if self.thread_id == thread_id {
                            if let Ok(new_t) = self.runtime.start_thread("", "Interactive TUI Session") {
                                self.thread_id = new_t.thread_id;
                                self.active_title.clear();
                                self.feed.clear();
                                set_terminal_window_title("");
                            }
                        }
                        self.rebuild_sidebar_rows();
                        let full = format!("• {msg}（{label}）");
                        self.status_hint = full.clone();
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: full,
                            is_thought: false,
                            meta_footer: None,
                        });
                    }
                    Err(e) => {
                        self.status_hint = format!("删除任务失败: {e}");
                    }
                }
            }
            PendingDeleteTarget::Project {
                workspace_path,
                label,
            } => {
                let ws_clone = workspace_path.clone();
                let res = tokio::task::spawn_blocking(move || {
                    delete_cli_project(&ws_clone, &wsl_distro)
                })
                .await
                .unwrap_or_else(|e| Err(anyhow::anyhow!("{e}")));
                match res {
                    Ok(msg) => {
                        let target_str = workspace_path.to_string_lossy().to_string();
                        self.cached_projects
                            .retain(|p| !p.path.eq_ignore_ascii_case(&target_str));
                        self.expanded_projects.remove(&target_str.to_ascii_lowercase());
                        if current_ws.eq_ignore_ascii_case(&target_str) {
                            if let Ok(standalone) = open_or_init_standalone_workspace() {
                                self.switch_workspace_to_thread(
                                    standalone.root().to_path_buf(),
                                    None,
                                    false,
                                )
                                .await;
                            }
                        }
                        self.rebuild_sidebar_rows();
                        let full = format!("• {msg}（{label}）");
                        self.status_hint = full.clone();
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: full,
                            is_thought: false,
                            meta_footer: None,
                        });
                    }
                    Err(e) => {
                        self.status_hint = format!("移除项目失败: {e}");
                    }
                }
            }
        }
        // Re-sync workspace list in background so Desktop & CLI stay 100% identical
        let bg_tx = self.bg_tx.clone();
        tokio::spawn(async move {
            let (linked, items) = fetch_all_workspaces().await;
            let _ = bg_tx.send(BgHydrationMsg::DesktopLinked(linked));
            let _ = bg_tx.send(BgHydrationMsg::WorkspacesLoaded(items));
        });
        self.dirty = true;
    }

    fn open_provider_wizard(&mut self) {
        self.model_wizard = None;
        self.command_palette_open = false;
        self.provider_wizard = Some(ProviderWizardState {
            fields: vec![
                ProviderFormField {
                    label: "Provider ID".into(),
                    value: String::new(),
                    placeholder: "e.g. deepseek / openai / ollama".into(),
                    is_secret: false,
                },
                ProviderFormField {
                    label: "Display Name".into(),
                    value: String::new(),
                    placeholder: "e.g. DeepSeek Cloud".into(),
                    is_secret: false,
                },
                ProviderFormField {
                    label: "Protocol".into(),
                    value: "openai_compatible".into(),
                    placeholder: "openai_compatible | anthropic | ollama".into(),
                    is_secret: false,
                },
                ProviderFormField {
                    label: "Base URL".into(),
                    value: String::new(),
                    placeholder: "https://api.deepseek.com/v1".into(),
                    is_secret: false,
                },
                ProviderFormField {
                    label: "API Key".into(),
                    value: String::new(),
                    placeholder: "sk-... (or leave empty for local loopback)".into(),
                    is_secret: true,
                },
                ProviderFormField {
                    label: "Models (csv)".into(),
                    value: String::new(),
                    placeholder: "deepseek-chat, deepseek-reasoner".into(),
                    is_secret: false,
                },
            ],
            active_field: 0,
            error: None,
        });
        self.dirty = true;
    }

    fn advance_model_wizard(&mut self) {
        let Some(wiz) = self.model_wizard.clone() else {
            return;
        };
        let Some(chosen) = wiz.options.get(wiz.selected) else {
            return;
        };

        match wiz.step {
            ModelWizardStep::SelectModel => {
                if chosen.id == "__ADD_PROVIDER__" {
                    self.open_provider_wizard();
                    return;
                }
                let chosen_model = chosen.id.clone();
                let mode_opts = vec![
                    PickerOption {
                        id: "fast".into(),
                        label: "Fast".into(),
                        description: "快速直答 / 单步本地验证（不拉起子智能体）".into(),
                        is_current: self.execution_mode == ExecutionMode::Fast,
                    },
                    PickerOption {
                        id: "solo".into(),
                        label: "Solo".into(),
                        description: "单兵深度推进（全量 L1–L4 四层工具调用引擎）".into(),
                        is_current: self.execution_mode == ExecutionMode::Solo,
                    },
                    PickerOption {
                        id: "master_worker".into(),
                        label: "MasterWorker".into(),
                        description: "主从模式（仅内部预设子智能体并发，不拉外部 CLI）".into(),
                        is_current: self.execution_mode == ExecutionMode::MasterWorker,
                    },
                    PickerOption {
                        id: "swarm".into(),
                        label: "Swarm".into(),
                        description: "集群模式（内部子智能体 + 外部 CLI + 远程 Runner）".into(),
                        is_current: self.execution_mode == ExecutionMode::Swarm,
                    },
                ];
                let sel = mode_opts.iter().position(|o| o.is_current).unwrap_or(1);
                self.model_wizard = Some(ModelWizardState {
                    step: ModelWizardStep::SelectMode { chosen_model },
                    selected: sel,
                    options: mode_opts,
                });
            }
            ModelWizardStep::SelectMode { chosen_model } => {
                let chosen_mode = ExecutionMode::parse(&chosen.id).unwrap_or(ExecutionMode::Solo);
                let effort_opts = vec![
                    PickerOption {
                        id: "low".into(),
                        label: "Low".into(),
                        description: "Fast responses with lighter reasoning".into(),
                        is_current: self.reasoning_effort == ReasoningEffort::Low,
                    },
                    PickerOption {
                        id: "medium".into(),
                        label: "Medium".into(),
                        description: "Balances speed and reasoning depth for everyday tasks".into(),
                        is_current: self.reasoning_effort == ReasoningEffort::Medium,
                    },
                    PickerOption {
                        id: "high".into(),
                        label: "High".into(),
                        description: "Greater reasoning depth for complex problems".into(),
                        is_current: self.reasoning_effort == ReasoningEffort::High,
                    },
                    PickerOption {
                        id: "xhigh".into(),
                        label: "Extra high".into(),
                        description: "Extra high reasoning depth for complex problems".into(),
                        is_current: self.reasoning_effort == ReasoningEffort::XHigh,
                    },
                    PickerOption {
                        id: "max".into(),
                        label: "Max".into(),
                        description: "Maximum reasoning budget for hardest targets".into(),
                        is_current: self.reasoning_effort == ReasoningEffort::Max,
                    },
                ];
                let sel = effort_opts.iter().position(|o| o.is_current).unwrap_or(2);
                self.model_wizard = Some(ModelWizardState {
                    step: ModelWizardStep::SelectEffort {
                        chosen_model,
                        chosen_mode,
                    },
                    selected: sel,
                    options: effort_opts,
                });
            }
            ModelWizardStep::SelectEffort {
                chosen_model,
                chosen_mode,
            } => {
                let chosen_effort = match chosen.id.as_str() {
                    "low" => ReasoningEffort::Low,
                    "medium" => ReasoningEffort::Medium,
                    "xhigh" => ReasoningEffort::XHigh,
                    "max" => ReasoningEffort::Max,
                    _ => ReasoningEffort::High,
                };
                // Exact Image 2 context ordering, default 256K!
                let ctx_opts = vec![
                    PickerOption {
                        id: "16000".into(),
                        label: "16K".into(),
                        description: "极速轻量".into(),
                        is_current: self.context_limit == 16_000,
                    },
                    PickerOption {
                        id: "32000".into(),
                        label: "32K".into(),
                        description: "常规单兵".into(),
                        is_current: self.context_limit == 32_000,
                    },
                    PickerOption {
                        id: "128000".into(),
                        label: "128K".into(),
                        description: "中等代码库".into(),
                        is_current: self.context_limit == 128_000,
                    },
                    PickerOption {
                        id: "256000".into(),
                        label: "256K (default)".into(),
                        description: "长程审计".into(),
                        is_current: self.context_limit == 256_000,
                    },
                    PickerOption {
                        id: "512000".into(),
                        label: "512K".into(),
                        description: "整库 / 大包".into(),
                        is_current: self.context_limit == 512_000,
                    },
                    PickerOption {
                        id: "1000000".into(),
                        label: "1M".into(),
                        description: "超长上下文".into(),
                        is_current: self.context_limit >= 1_000_000,
                    },
                ];
                let sel = ctx_opts.iter().position(|o| o.is_current).unwrap_or(3);
                self.model_wizard = Some(ModelWizardState {
                    step: ModelWizardStep::SelectContext {
                        chosen_model,
                        chosen_mode,
                        chosen_effort,
                    },
                    selected: sel,
                    options: ctx_opts,
                });
            }
            ModelWizardStep::SelectContext {
                chosen_model,
                chosen_mode,
                chosen_effort,
            } => {
                let ctx_limit = chosen.id.parse::<usize>().unwrap_or(128_000);
                self.model_name = chosen_model.clone();
                if !self.available_models.iter().any(|m| m == &chosen_model) {
                    self.available_models.insert(0, chosen_model.clone());
                }
                self.execution_mode = chosen_mode;
                self.reasoning_effort = chosen_effort;
                self.context_limit = ctx_limit;
                self.model_wizard = None;
                let summary = format!(
                    "• Model changed to {} {} · mode={} · ctx={}",
                    self.model_name,
                    self.reasoning_effort.as_str(),
                    self.execution_mode.as_str(),
                    self.context_label()
                );
                self.status_hint = summary.clone();
                self.feed.push(FeedEntry {
                    role: "SYSTEM".into(),
                    body: summary,
                    is_thought: false,
                    meta_footer: None,
                });
            }
        }
        self.dirty = true;
    }

    fn step_back_model_wizard(&mut self) {
        let Some(wiz) = self.model_wizard.clone() else {
            return;
        };
        match wiz.step {
            ModelWizardStep::SelectModel => {
                self.model_wizard = None;
            }
            ModelWizardStep::SelectMode { .. } => {
                self.open_model_wizard();
            }
            ModelWizardStep::SelectEffort { chosen_model, .. } => {
                self.model_wizard = Some(ModelWizardState {
                    step: ModelWizardStep::SelectModel,
                    selected: 0,
                    options: vec![PickerOption {
                        id: chosen_model,
                        label: String::new(),
                        description: String::new(),
                        is_current: true,
                    }],
                });
                self.advance_model_wizard();
            }
            ModelWizardStep::SelectContext {
                chosen_model,
                chosen_mode,
                ..
            } => {
                self.model_wizard = Some(ModelWizardState {
                    step: ModelWizardStep::SelectMode { chosen_model },
                    selected: 0,
                    options: vec![PickerOption {
                        id: chosen_mode.as_str().to_string(),
                        label: String::new(),
                        description: String::new(),
                        is_current: true,
                    }],
                });
                self.advance_model_wizard();
            }
        }
        self.dirty = true;
    }

    fn save_provider_wizard(&mut self) {
        let Some(mut form) = self.provider_wizard.clone() else {
            return;
        };
        let pid = form.fields[0].value.trim().to_string();
        let display = form.fields[1].value.trim().to_string();
        let protocol = form.fields[2].value.trim().to_string();
        let base_url = form.fields[3].value.trim().to_string();
        let api_key = form.fields[4].value.trim().to_string();
        let models_raw = form.fields[5].value.trim().to_string();

        if pid.is_empty() || base_url.is_empty() || models_raw.is_empty() {
            form.error = Some("Provider ID、Base URL 与 Models 均不能为空".into());
            self.provider_wizard = Some(form);
            self.dirty = true;
            return;
        }
        let models: Vec<String> = models_raw
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if models.is_empty() {
            form.error = Some("请至少填写 1 个模型名称".into());
            self.provider_wizard = Some(form);
            self.dirty = true;
            return;
        }

        let is_local = base_url.contains("127.0.0.1") || base_url.contains("localhost");
        let key_ref = if is_local && api_key.is_empty() {
            "local-no-key".to_string()
        } else if api_key.starts_with("env://") || api_key.starts_with("secret://") {
            api_key.clone()
        } else if !api_key.is_empty() {
            let secret_name = format!("provider_{pid}_api_key");
            let store = build_secret_store("os_keyring");
            if let Err(e) = store.set_secret(&secret_name, &api_key) {
                form.error = Some(format!("写入系统 Keyring 失败: {e}（也可填 env://VAR）"));
                self.provider_wizard = Some(form);
                self.dirty = true;
                return;
            }
            format!("secret://{secret_name}")
        } else {
            "local-no-key".to_string()
        };

        let mut cfg = GlobalConfig::load_or_default(&self.config_path);
        cfg.providers.insert(
            pid.clone(),
            ProviderConfig {
                display_name: Some(if display.is_empty() { pid.clone() } else { display }),
                base_url: base_url.clone(),
                api_key: if is_local { "local-no-key".into() } else { String::new() },
                api_key_ref: Some(key_ref.clone()),
                protocol: Some(if protocol.is_empty() {
                    "openai_compatible".into()
                } else {
                    protocol
                }),
                is_local: Some(is_local),
                models: models.clone(),
            },
        );
        match save_config_toml(&cfg, &self.config_path) {
            Ok(()) => {
                for m in &models {
                    if !self.available_models.iter().any(|x| x == m) {
                        self.available_models.insert(0, m.clone());
                    }
                }
                self.model_name = models[0].clone();
                self.provider_wizard = None;
                let msg = format!(
                    "• Provider `{pid}` saved ({} models, key_ref=`{key_ref}`) -> active model `{}`",
                    models.len(),
                    self.model_name
                );
                self.status_hint = msg.clone();
                self.feed.push(FeedEntry {
                    role: "SYSTEM".into(),
                    body: msg,
                    is_thought: false,
                    meta_footer: None,
                });
            }
            Err(e) => {
                form.error = Some(format!("保存 handler.toml 失败: {e}"));
                self.provider_wizard = Some(form);
            }
        }
        self.dirty = true;
    }

    async fn activate_sidebar_row(&mut self, idx: usize) {
        let Some(row) = self.sidebar_rows.get(idx).cloned() else {
            return;
        };
        let current_ws = self.runtime.workspace.root().to_string_lossy().to_string();
        match row.kind {
            SidebarRowKind::ProjectHeader {
                workspace_path,
                is_standalone,
                ..
            } => {
                let key = if is_standalone {
                    "__standalone__".to_string()
                } else {
                    workspace_path.to_ascii_lowercase()
                };
                if self.expanded_projects.contains(&key) {
                    // Collapse if already expanded (and already in this workspace or toggling)
                    self.expanded_projects.remove(&key);
                } else {
                    // Expand right inside the sidebar AND switch to this project instantaneously (<2ms)!
                    self.expanded_projects.insert(key);
                    if !workspace_path.eq_ignore_ascii_case(&current_ws) {
                        self.switch_workspace_to_thread(PathBuf::from(&workspace_path), None, false)
                            .await;
                    }
                }
                self.rebuild_sidebar_rows();
                self.dirty = true;
                return;
            }
            SidebarRowKind::TaskItem {
                workspace_path,
                thread_id,
                ..
            } => {
                if !workspace_path.eq_ignore_ascii_case(&current_ws) {
                    self.switch_workspace_to_thread(
                        PathBuf::from(&workspace_path),
                        Some(thread_id),
                        false,
                    )
                    .await;
                } else if let Ok(th) = self.runtime.resume_thread(&thread_id) {
                    self.thread_id = thread_id.clone();
                    self.active_title = if !is_placeholder_title(th.title.as_deref()) {
                        th.title.unwrap_or_default().trim().to_string()
                    } else if !is_placeholder_title(Some(&th.goal)) {
                        derive_adaptive_title(&th.goal)
                    } else {
                        String::new()
                    };
                    set_terminal_window_title(&self.active_title);
                    self.feed.clear();
                    if let Ok(store) = self.runtime.open_store() {
                        if let Ok(msgs) = store.list_chat_messages(&thread_id) {
                            for m in msgs.into_iter().rev().take(30).rev() {
                                if let Some(ref th_txt) = m.thinking {
                                    if !th_txt.trim().is_empty() {
                                        self.feed.push(FeedEntry {
                                            role: "THINK".into(),
                                            body: th_txt.trim().to_string(),
                                            is_thought: true,
                                            meta_footer: None,
                                        });
                                    }
                                }
                                let role = match m.role.as_str() {
                                    "assistant" => "HANDLER",
                                    "user" => "USER",
                                    _ => "SYSTEM",
                                };
                                let meta_footer = if role == "HANDLER" {
                                    m.elapsed_ms
                                        .map(|ms| format!("Worked for {:.1}s", ms as f64 / 1000.0))
                                } else {
                                    None
                                };
                                self.feed.push(FeedEntry {
                                    role: role.into(),
                                    body: m.content,
                                    is_thought: false,
                                    meta_footer,
                                });
                            }
                        }
                    }
                    self.status_hint = format!(
                        "• Switched to {}",
                        if self.active_title.is_empty() {
                            crate::tui_v072::short_thread_code(&thread_id)
                        } else {
                            self.active_title.clone()
                        }
                    );
                }
                self.rebuild_sidebar_rows();
                self.sidebar_focused = false;
            }
            SidebarRowKind::NewTaskAction { workspace_path } => {
                if !workspace_path.eq_ignore_ascii_case(&current_ws) {
                    self.switch_workspace_to_thread(PathBuf::from(&workspace_path), None, true)
                        .await;
                } else if let Ok(t) = self.runtime.start_thread("", "Interactive TUI Session") {
                    self.thread_id = t.thread_id.clone();
                    self.active_title.clear();
                    set_terminal_window_title("");
                    self.feed.clear();
                    self.status_hint = format!(
                        "• New conversation {}",
                        crate::tui_v072::short_thread_code(&t.thread_id)
                    );
                }
                self.rebuild_sidebar_rows();
                self.sidebar_focused = false;
            }
        }
        self.auto_scroll = true;
        self.dirty = true;
    }

    fn insert_char_at_cursor(&mut self, c: char) {
        let byte_idx = char_idx_to_byte_idx(&self.input, self.cursor_pos);
        self.input.insert(byte_idx, c);
        self.cursor_pos += 1;
        self.slash_selected = 0;
        self.dirty = true;
    }

    fn backspace_at_cursor(&mut self) {
        if self.cursor_pos == 0 {
            return;
        }
        let start = char_idx_to_byte_idx(&self.input, self.cursor_pos - 1);
        let end = char_idx_to_byte_idx(&self.input, self.cursor_pos);
        self.input.replace_range(start..end, "");
        self.cursor_pos -= 1;
        self.slash_selected = 0;
        self.dirty = true;
    }

    fn delete_at_cursor(&mut self) {
        let total = self.input.chars().count();
        if self.cursor_pos >= total {
            return;
        }
        let start = char_idx_to_byte_idx(&self.input, self.cursor_pos);
        let end = char_idx_to_byte_idx(&self.input, self.cursor_pos + 1);
        self.input.replace_range(start..end, "");
        self.dirty = true;
    }

    fn drain_runtime_events(&mut self) -> bool {
        let mut any = false;
        while let Ok(ev) = self.events_rx.try_recv() {
            any = true;
            match ev {
                RuntimeEvent::ItemStarted { kind, title, .. } => {
                    if kind == "tool" {
                        self.streaming_entry_idx = None;
                        self.feed.push(FeedEntry {
                            role: "TOOL".into(),
                            body: format!("Running: {title}"),
                            is_thought: true,
                    meta_footer: None,
                        });
                        self.status_hint = format!("Tool: {title}");
                    } else if kind == "assistant" {
                        self.status_hint = format!("Streaming: {title} (Esc to cancel)");
                    }
                    self.auto_scroll = true;
                }
                RuntimeEvent::ItemDelta { delta, .. } => {
                    self.tokens_used += (delta.len() + 3) / 4;
                    // Split `<think>...</think>` blocks cleanly into collapsible Thinking entries!
                    let mut rest = delta.as_str();
                    while !rest.is_empty() {
                        if self.in_think_tag {
                            if let Some(end_pos) = rest.find("</think>") {
                                let thought_part = &rest[..end_pos];
                                self.append_streaming_thought(thought_part);
                                self.in_think_tag = false;
                                rest = &rest[end_pos + "</think>".len()..];
                            } else {
                                self.append_streaming_thought(rest);
                                break;
                            }
                        } else if let Some(start_pos) = rest.find("<think>") {
                            let content_part = &rest[..start_pos];
                            if !content_part.is_empty() {
                                self.append_streaming_content(content_part);
                            }
                            self.in_think_tag = true;
                            rest = &rest[start_pos + "<think>".len()..];
                        } else {
                            self.append_streaming_content(rest);
                            break;
                        }
                    }
                    self.auto_scroll = true;
                }
                RuntimeEvent::ItemCompleted { summary, .. } => {
                    if summary.contains("ms") {
                        self.feed.push(FeedEntry {
                            role: "TOOL".into(),
                            body: format!("Done: {summary}"),
                            is_thought: true,
                    meta_footer: None,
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
                    meta_footer: None,
                    });
                    self.auto_scroll = true;
                }
                RuntimeEvent::TurnInterrupted { reason, .. } => {
                    self.streaming_entry_idx = None;
                    self.feed.push(FeedEntry {
                        role: "SYSTEM".into(),
                        body: format!("Turn interrupted ({reason})."),
                        is_thought: true,
                    meta_footer: None,
                    });
                    self.status_hint = "Turn interrupted".into();
                }
                _ => {}
            }
        }
        any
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
            let stream_idx = self.streaming_entry_idx.take();
            self.streaming_thought_idx = None;
            self.in_think_tag = false;
            let elapsed_wall = self
                .active_turn_started
                .take()
                .map(|t| t.elapsed().as_secs_f64())
                .unwrap_or(0.0);
            let turn_prompt = self.active_turn_prompt.take();
            let auto_init = self.auto_titled_initial.take();
            let now_hhmm = chrono::Local::now().format("%H:%M").to_string();

            match handle.await {
                Ok(Ok(outcome)) => {
                    let secs = if outcome.elapsed_ms > 0 {
                        outcome.elapsed_ms as f64 / 1000.0
                    } else {
                        elapsed_wall
                    };
                    let meta = if secs >= 1.0 {
                        format!("Worked for {:.0}s · {now_hhmm}", secs.round())
                    } else {
                        format!("Worked for {:.1}s · {now_hhmm}", secs.max(0.1))
                    };
                    let mut reply_for_title = outcome.final_text.clone();
                    if let Some(idx) = stream_idx {
                        if let Some(entry) = self.feed.get_mut(idx) {
                            entry.meta_footer = Some(meta);
                            if reply_for_title.trim().is_empty() {
                                reply_for_title = entry.body.clone();
                            }
                        }
                    } else if !outcome.final_text.trim().is_empty() {
                        // Also split any `<think>...</think>` in non-streamed final_text
                        let (th, body) = split_think_blocks(&outcome.final_text);
                        if !th.trim().is_empty() {
                            self.feed.push(FeedEntry {
                                role: "THINK".into(),
                                body: th.trim().to_string(),
                                is_thought: true,
                                meta_footer: None,
                            });
                        }
                        self.tokens_used += (body.len() + 3) / 4;
                        reply_for_title = body.clone();
                        self.feed.push(FeedEntry {
                            role: "HANDLER".into(),
                            body,
                            is_thought: false,
                            meta_footer: Some(meta),
                        });
                    }
                    self.status_hint = format!(
                        "Turn {} done in {}ms | steps={} | cache_hits={}",
                        outcome.turn_id,
                        outcome.elapsed_ms,
                        outcome.steps_executed,
                        outcome.cache_hits
                    );

                    // Tier-2 background semantic title refinement (non-blocking, skips trivial greetings)
                    if let (Some(init_title), Some(u_prompt)) = (auto_init, turn_prompt) {
                        if init_title != "回应问候" && !reply_for_title.trim().is_empty() {
                            let model_ov = if self.model_name == "auto/default" {
                                None
                            } else {
                                Some(self.model_name.clone())
                            };
                            if let Some(ep) = handler_runtime::resolve_llm_endpoint(
                                &self.runtime,
                                model_ov.as_deref(),
                            ) {
                                let tx = self.bg_tx.clone();
                                let tid = self.thread_id.clone();
                                tokio::spawn(async move {
                                    let url = format!("{}/chat/completions", ep.base_url.trim_end_matches('/'));
                                    let u_snip: String = u_prompt.chars().take(240).collect();
                                    let a_snip: String = reply_for_title.chars().take(240).collect();
                                    let payload = serde_json::json!({
                                        "model": ep.model,
                                        "stream": false,
                                        "max_tokens": 36,
                                        "temperature": 0.2,
                                        "messages": [
                                            {
                                                "role": "system",
                                                "content": "为下面的对话起一个简短准确的标题（4到10个中文字符或2到5个英文单词，与用户语言一致）。只输出标题文本，不要引号、标点、序号或解释。"
                                            },
                                            {
                                                "role": "user",
                                                "content": format!("用户：{u_snip}\n助手：{a_snip}")
                                            }
                                        ]
                                    });
                                    let client = reqwest::Client::builder()
                                        .timeout(Duration::from_secs(6))
                                        .build()
                                        .unwrap_or_else(|_| reqwest::Client::new());
                                    let mut req_b = client.post(&url).json(&payload);
                                    if !ep.api_key.trim().is_empty() && ep.api_key.trim() != "local-no-key" {
                                        req_b = req_b.bearer_auth(ep.api_key.trim());
                                    }
                                    if let Ok(resp) = req_b.send().await {
                                        if let Ok(val) = resp.json::<serde_json::Value>().await {
                                            if let Some(raw) = val
                                                .pointer("/choices/0/message/content")
                                                .and_then(|v| v.as_str())
                                            {
                                                if let Some(refined) = sanitize_llm_generated_title(raw) {
                                                    let _ = tx.send(BgHydrationMsg::TitleRefined {
                                                        thread_id: tid,
                                                        title: refined,
                                                    });
                                                }
                                            }
                                        }
                                    }
                                });
                            }
                        }
                    }
                }
                Ok(Err(e)) => {
                    self.feed.push(FeedEntry {
                        role: "ERROR".into(),
                        body: e.to_string(),
                        is_thought: false,
                        meta_footer: None,
                    });
                    self.status_hint = "Turn failed".into();
                }
                Err(e) => {
                    self.feed.push(FeedEntry {
                        role: "ERROR".into(),
                        body: format!("Runtime task error: {e}"),
                        is_thought: false,
                        meta_footer: None,
                    });
                    self.status_hint = "Turn panicked".into();
                }
            }
            self.rebuild_sidebar_rows();
            self.auto_scroll = true;
            self.dirty = true;
        }
    }

    fn append_streaming_thought(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        if let Some(idx) = self.streaming_thought_idx {
            if let Some(entry) = self.feed.get_mut(idx) {
                entry.body.push_str(chunk);
                return;
            }
        }
        self.feed.push(FeedEntry {
            role: "THINK".into(),
            body: chunk.to_string(),
            is_thought: true,
            meta_footer: None,
        });
        self.streaming_thought_idx = Some(self.feed.len() - 1);
    }

    fn append_streaming_content(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        if let Some(idx) = self.streaming_entry_idx {
            if let Some(entry) = self.feed.get_mut(idx) {
                entry.body.push_str(chunk);
                return;
            }
        }
        self.feed.push(FeedEntry {
            role: "HANDLER".into(),
            body: chunk.to_string(),
            is_thought: false,
            meta_footer: None,
        });
        self.streaming_entry_idx = Some(self.feed.len() - 1);
    }

    async fn handle_submit(&mut self) {
        let text = self.input.trim().to_string();
        self.input.clear();
        self.cursor_pos = 0;
        self.slash_selected = 0;
        self.dirty = true;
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
                    meta_footer: None,
            });
            let t0 = Instant::now();
            let cwd = self.runtime.workspace.root().to_path_buf();
            let active_host = self
                .available_hosts
                .iter()
                .find(|h| h.id == self.active_host_id)
                .cloned();
            let shell_res = match active_host.as_ref().map(|h| h.kind.as_str()) {
                Some("wsl") if cfg!(windows) => {
                    let distro = active_host
                        .as_ref()
                        .and_then(|h| h.wsl_distro.clone())
                        .unwrap_or_else(|| self.runtime.config.shell.wsl_distro.clone());
                    let cmd_owned = cmd.to_string();
                    tokio::task::spawn_blocking(move || {
                        let out = handler_core::hidden_std_command("wsl.exe")
                            .args(["-d", &distro, "--", "bash", "-lc", &cmd_owned])
                            .output()
                            .map_err(|e| anyhow::anyhow!("wsl.exe failed: {e}"))?;
                        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
                        let err = String::from_utf8_lossy(&out.stderr);
                        if !err.trim().is_empty() {
                            if !text.is_empty() {
                                text.push('\n');
                            }
                            text.push_str(&err);
                        }
                        Ok::<String, anyhow::Error>(text)
                    })
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))
                    .and_then(|r| r)
                }
                Some("ssh") => {
                    let ssh_target = active_host
                        .as_ref()
                        .and_then(|h| h.ssh_target.clone())
                        .unwrap_or_default();
                    let ssh_port = active_host
                        .as_ref()
                        .and_then(|h| h.ssh_port)
                        .unwrap_or(22)
                        .to_string();
                    let cmd_owned = cmd.to_string();
                    tokio::task::spawn_blocking(move || {
                        let out = handler_core::hidden_std_command("ssh")
                            .args([
                                "-o",
                                "BatchMode=yes",
                                "-o",
                                "ConnectTimeout=8",
                                "-p",
                                &ssh_port,
                                &ssh_target,
                                &cmd_owned,
                            ])
                            .output()
                            .map_err(|e| anyhow::anyhow!("ssh failed: {e}"))?;
                        let mut text = String::from_utf8_lossy(&out.stdout).to_string();
                        let err = String::from_utf8_lossy(&out.stderr);
                        if !err.trim().is_empty() {
                            if !text.is_empty() {
                                text.push('\n');
                            }
                            text.push_str(&err);
                        }
                        Ok::<String, anyhow::Error>(text)
                    })
                    .await
                    .map_err(|e| anyhow::anyhow!("{e}"))
                    .and_then(|r| r)
                }
                _ => self
                    .runtime
                    .execd
                    .execute(ExecdRequest::shell(cmd, Some(&cwd)))
                    .await
                    .map(|r| r.output),
            };
            match shell_res {
                Ok(output) => {
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    self.feed.push(FeedEntry {
                        role: "SHELL".into(),
                        body: if output.trim().is_empty() {
                            format!("{cmd}\n(exit 0, {ms:.2}ms on {})", self.active_host_label)
                        } else {
                            format!("{cmd}\n{output}")
                        },
                        is_thought: false,
                        meta_footer: None,
                    });
                    self.status_hint =
                        format!("Shell finished in {ms:.2}ms on {}", self.active_host_label);
                }
                Err(e) => {
                    self.feed.push(FeedEntry {
                        role: "ERROR".into(),
                        body: format!("Shell error ({}): {e}", self.active_host_label),
                        is_thought: false,
                        meta_footer: None,
                    });
                }
            }
            self.auto_scroll = true;
            return;
        }

        if let Some(rest) = text.strip_prefix("/btw") {
            let q = rest.trim();
            self.side_chat_open = true;
            if !q.is_empty() {
                let snap = handler_runtime::SideChatContextSnapshot {
                    thread_id: self.thread_id.clone(),
                    blackboard_facts: self
                        .runtime
                        .side_chat
                        .list_blackboard(&self.thread_id)
                        .into_iter()
                        .map(|f| f.fact)
                        .collect(),
                    plan_summary: format!(
                        "Mode={} Profile={:?}",
                        self.execution_mode.as_str(),
                        self.profile
                    ),
                    artifact_paths: Vec::new(),
                    active_model: Some(self.model_name.clone()),
                };
                let _ = self.runtime.side_chat.ask(&snap, q, None, None);
                self.status_hint = "/btw 侧聊已回复（0 主线污染 · Ctrl+B 关闭浮层）".into();
            } else {
                self.status_hint = "/btw 侧聊浮层已展开（Ctrl+B 关闭）".into();
            }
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
        // Tier-1 instant adaptive title on first turn (0ms latency, matching Codex CLI Image 4!)
        if is_placeholder_title(Some(&self.active_title)) {
            let adaptive = derive_adaptive_title(&text);
            self.active_title = adaptive.clone();
            self.auto_titled_initial = Some(adaptive.clone());
            let _ = self.runtime.rename_thread(&self.thread_id, &adaptive);
            set_terminal_window_title(&adaptive);
        } else {
            self.auto_titled_initial = None;
        }

        self.feed.push(FeedEntry {
            role: "USER".into(),
            body: text.clone(),
            is_thought: false,
            meta_footer: None,
        });
        self.tokens_used += (text.len() + 3) / 4;
        self.streaming_entry_idx = None;
        self.streaming_thought_idx = None;
        self.in_think_tag = false;
        self.active_turn_started = Some(Instant::now());
        self.active_turn_prompt = Some(text.clone());
        self.auto_scroll = true;
        self.status_hint = format!(
            "Thinking ({}, mode={}, Esc cancel)...",
            self.model_name,
            self.execution_mode.as_str()
        );
        self.rebuild_sidebar_rows();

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
        self.switch_workspace_to_thread(target, None, false).await;
    }

    async fn switch_workspace_to_thread(
        &mut self,
        target: PathBuf,
        preferred_thread_id: Option<String>,
        force_new_thread: bool,
    ) {
        if self.switching_workspace {
            self.status_hint = "正在切换工作区，请稍候...".into();
            return;
        }
        self.switching_workspace = true;
        self.status_hint = format!("Switching to {}...", target.display());
        self.dirty = true;
        let base_rt = self.runtime.clone();
        let tx = self.bg_tx.clone();
        // Zero-cost instant switch (<2ms): reuses already-warm KB, LazyMcpBus & ExecdDaemon
        // via `base_rt.with_workspace(ws)` — NEVER rebuilds FTS5 KB or MCP servers!
        tokio::spawn(async move {
            let task = tokio::task::spawn_blocking(move || -> Result<(Arc<HandlerRuntime>, String, String, Vec<FeedEntry>), String> {
                let ws = Workspace::open(&target)
                    .or_else(|_| Workspace::open(&target.join("handler_tui")))
                    .or_else(|_| {
                        let slug = target
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("standalone");
                        let mut w = Workspace::init_at_dir(&target, slug)?;
                        if slug.eq_ignore_ascii_case("standalone") {
                            let _ = w.set_standalone(true);
                        }
                        Ok::<Workspace, handler_core::CoreError>(w)
                    })
                    .map_err(|e| format!("open `{}`: {e}", target.display()))?;
                let new_rt = base_rt.with_workspace(ws);
                let thread = if force_new_thread {
                    new_rt
                        .start_thread("", "Interactive TUI Session")
                        .map_err(|e| format!("start thread: {e}"))?
                } else if let Some(ref tid) = preferred_thread_id {
                    new_rt
                        .resume_thread(tid)
                        .or_else(|_| new_rt.start_thread("", "Interactive TUI Session"))
                        .map_err(|e| format!("resume thread: {e}"))?
                } else {
                    let existing = new_rt.list_threads().ok().and_then(|v| v.into_iter().next());
                    match existing {
                        Some(t) => t,
                        None => new_rt
                            .start_thread("", "Interactive TUI Session")
                            .map_err(|e| format!("start thread: {e}"))?,
                    }
                };
                let title = if !is_placeholder_title(thread.title.as_deref()) {
                    thread.title.clone().unwrap_or_default().trim().to_string()
                } else if !is_placeholder_title(Some(&thread.goal)) {
                    derive_adaptive_title(&thread.goal)
                } else {
                    String::new()
                };
                let mut feed = Vec::new();
                if let Ok(store) = new_rt.open_store() {
                    if let Ok(msgs) = store.list_chat_messages(&thread.thread_id) {
                        for m in msgs.into_iter().rev().take(30).rev() {
                            if let Some(ref th_txt) = m.thinking {
                                if !th_txt.trim().is_empty() {
                                    feed.push(FeedEntry {
                                        role: "THINK".into(),
                                        body: th_txt.trim().to_string(),
                                        is_thought: true,
                                        meta_footer: None,
                                    });
                                }
                            }
                            let role = match m.role.as_str() {
                                "assistant" => "HANDLER",
                                "user" => "USER",
                                _ => "SYSTEM",
                            };
                            let meta_footer = if role == "HANDLER" {
                                m.elapsed_ms
                                    .map(|ms| format!("Worked for {:.1}s", ms as f64 / 1000.0))
                            } else {
                                None
                            };
                            feed.push(FeedEntry {
                                role: role.into(),
                                body: m.content,
                                is_thought: false,
                                meta_footer,
                            });
                        }
                    }
                }
                Ok((new_rt, thread.thread_id, title, feed))
            });
            let res = match tokio::time::timeout(Duration::from_secs(6), task).await {
                Ok(Ok(inner)) => inner,
                Ok(Err(join_err)) => Err(format!("worker panic: {join_err}")),
                Err(_) => Err("workspace open timed out (>6s, SQLite busy)".to_string()),
            };
            let _ = tx.send(BgHydrationMsg::WorkspaceSwitched(res));
        });
    }

    async fn handle_slash(&mut self, cmd_line: &str) {
        let mut parts = cmd_line.splitn(2, ' ');
        let cmd = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("").trim();

        match cmd {
            "/host" | "/hosts" => {
                if rest.is_empty() {
                    self.open_host_wizard();
                } else {
                    if self.available_hosts.is_empty() {
                        let cfg = GlobalConfig::load_or_default(&self.config_path);
                        self.available_hosts = discover_cli_hosts(&cfg);
                    }
                    let q = rest.to_ascii_lowercase();
                    if let Some(idx) = self.available_hosts.iter().position(|h| {
                        h.id.to_ascii_lowercase().contains(&q)
                            || h.label.to_ascii_lowercase().contains(&q)
                    }) {
                        self.open_host_wizard();
                        if let Some(ref mut wiz) = self.host_wizard {
                            wiz.selected = idx;
                        }
                        self.advance_host_wizard();
                    } else {
                        self.open_host_wizard();
                    }
                }
            }
            "/provider" => {
                self.open_provider_wizard();
            }
            "/model" => {
                if rest.is_empty() {
                    self.open_model_wizard();
                } else if let Some(add_args) = rest.strip_prefix("add ") {
                    let tokens: Vec<&str> = add_args.split_whitespace().collect();
                    if tokens.len() < 3 {
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: "Usage: /model add <provider> <base_url> <model> [env://VAR|secret://name|local-no-key]\nExample: /model add deepseek https://api.deepseek.com/v1 deepseek-chat env://DEEPSEEK_API_KEY".into(),
                            is_thought: false,
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
                            });
                        }
                        Err(e) => {
                            self.feed.push(FeedEntry {
                                role: "ERROR".into(),
                                body: format!("Failed to save `{}`: {e}", self.config_path.display()),
                                is_thought: false,
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
                                });
                            }
                            Err(e) => {
                                self.feed.push(FeedEntry {
                                    role: "ERROR".into(),
                                    body: format!("Failed to save JEV config: {e}"),
                                    is_thought: false,
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
                                });
                            }
                            Err(e) => {
                                self.feed.push(FeedEntry {
                                    role: "ERROR".into(),
                                    body: format!("Failed to save JEV model: {e}"),
                                    is_thought: false,
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
                                });
                            }
                            Err(e) => {
                                self.feed.push(FeedEntry {
                                    role: "ERROR".into(),
                                    body: format!("Failed to save JEV URL: {e}"),
                                    is_thought: false,
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
                                });
                            }
                            Err(e) => {
                                self.feed.push(FeedEntry {
                                    role: "ERROR".into(),
                                    body: format!("Failed to save JEV key_ref: {e}"),
                                    is_thought: false,
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
                                });
                            }
                            Err(e) => {
                                self.feed.push(FeedEntry {
                                    role: "ERROR".into(),
                                    body: format!("Failed to save local JEV config: {e}"),
                                    is_thought: false,
                    meta_footer: None,
                                });
                            }
                        }
                    }
                    other => {
                        self.feed.push(FeedEntry {
                            role: "SYSTEM".into(),
                            body: format!("Unknown /jev subcommand `{other}`. Use: status | on | off | model | url | key | local"),
                            is_thought: false,
                    meta_footer: None,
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
                    meta_footer: None,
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
                    self.cached_projects = items;
                    self.rebuild_sidebar_rows();
                    self.sidebar_open = true;
                    self.sidebar_focused = true;
                    self.status_hint = "Projects & Tasks sidebar open (↑/↓ · Enter · Click · → chat)".into();
                    self.dirty = true;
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
                            });
                            if let Ok(store) = self.runtime.open_store() {
                                if let Ok(msgs) = store.list_chat_messages(&self.thread_id) {
                                    for m in msgs.into_iter().rev().take(12).rev() {
                                        self.feed.push(FeedEntry {
                                            role: if m.role == "assistant" { "HANDLER" } else { "USER" }.into(),
                                            body: m.content,
                                            is_thought: false,
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
                        });
                        self.status_hint = format!("New thread {}", self.thread_id);
                    }
                    Err(e) => self.feed.push(FeedEntry {
                        role: "ERROR".into(),
                        body: e.to_string(),
                        is_thought: false,
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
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
                    meta_footer: None,
                });
            }
            other => {
                self.feed.push(FeedEntry {
                    role: "SYSTEM".into(),
                    body: format!("Unknown slash command `{other}`. Type `/` to browse commands."),
                    is_thought: false,
                    meta_footer: None,
                });
            }
        }
    }
}

pub async fn run_tui(opts: TuiOptions) -> Result<()> {
    // Codex-style Project vs Independent (`~`) startup:
    // - Explicit `-C <dir>`: open/init as that project workspace.
    // - No `-C`: if CWD is already a Handler project workspace, open it; otherwise open the shared
    //   standalone independent-chat workspace (`~/.handler/workspaces/standalone`, displayed as `~`).
    let ws = if let Some(ref explicit_ws) = opts.workspace {
        Workspace::open(explicit_ws)
            .or_else(|_| Workspace::open(&explicit_ws.join("handler_tui")))
            .or_else(|_| {
                let slug = explicit_ws
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("project");
                Workspace::init_at_dir(explicit_ws, slug)
            })?
    } else {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        if Workspace::is_workspace_dir(&cwd) {
            Workspace::open(&cwd)?
        } else {
            open_or_init_standalone_workspace()?
        }
    };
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

    let thread = if let Some(ref tid) = opts.resume_thread_id {
        runtime.resume_thread(tid)?
    } else {
        runtime.start_thread("", "Interactive TUI Session")?
    };

    // Non-blocking background hydration so the first frame renders in < 5ms with zero network/WSL stall!
    let (bg_tx, bg_rx) = mpsc::unbounded_channel();
    let bg_tx_init = bg_tx.clone();
    let cfg_for_hosts = runtime.config.clone();
    tokio::spawn(async move {
        let (linked, projects) = fetch_all_workspaces().await;
        let _ = bg_tx_init.send(BgHydrationMsg::DesktopLinked(linked));
        let _ = bg_tx_init.send(BgHydrationMsg::WorkspacesLoaded(projects));
        let hosts = tokio::task::spawn_blocking(move || discover_cli_hosts(&cfg_for_hosts))
            .await
            .unwrap_or_default();
        let _ = bg_tx_init.send(BgHydrationMsg::HostsLoaded(hosts));
    });

    let mut state = TuiState::new(
        runtime.clone(),
        assets.config_path,
        thread.thread_id,
        model_name,
        available_models,
        jev_online_enabled,
        false,
        bg_tx,
        bg_rx,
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
    let _ = tokio::time::timeout(Duration::from_millis(800), state.runtime.execd.shutdown()).await;

    loop_res
}

async fn run_tui_event_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut TuiState,
) -> Result<()> {
    // Dedicated OS thread for crossterm input: never blocks Tokio workers and filters out
    // high-frequency MouseMoved / KeyRelease / KeyRepeat noise at the source!
    let (input_tx, mut input_rx) = mpsc::unbounded_channel::<Event>();
    let stop_reader = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_flag = stop_reader.clone();
    std::thread::spawn(move || {
        while !stop_flag.load(std::sync::atomic::Ordering::Relaxed) {
            match event::poll(Duration::from_millis(25)) {
                Ok(true) => match event::read() {
                    Ok(ev) => {
                        let keep = match &ev {
                            Event::Key(k) => k.kind == KeyEventKind::Press,
                            Event::Mouse(m) => matches!(
                                m.kind,
                                MouseEventKind::Down(_)
                                    | MouseEventKind::ScrollUp
                                    | MouseEventKind::ScrollDown
                            ),
                            Event::Resize(_, _) | Event::Paste(_) => true,
                            _ => false,
                        };
                        if keep && input_tx.send(ev).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                },
                Ok(false) => {}
                Err(_) => break,
            }
        }
    });

    let mut tick_interval = tokio::time::interval(Duration::from_millis(50));
    tick_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last_spinner_tick = Instant::now();

    while !state.should_quit {
        if state.drain_bg_messages() {
            state.dirty = true;
        }
        if state.drain_runtime_events() {
            state.dirty = true;
        }
        state.poll_active_turn().await;

        if state.active_turn.is_some() && last_spinner_tick.elapsed() >= Duration::from_millis(100) {
            state.spinner_tick = state.spinner_tick.wrapping_add(1);
            last_spinner_tick = Instant::now();
            state.dirty = true;
        }

        // Dirty-flag render: zero redundant redraws -> 100x smoother & zero ConPTY flicker
        if state.dirty {
            terminal.draw(|f| draw_ui(f, state))?;
            state.dirty = false;
        }

        tokio::select! {
            biased;
            maybe_ev = input_rx.recv() => {
                let Some(first_ev) = maybe_ev else { break; };
                handle_tui_event(state, first_ev).await;
                state.dirty = true;
                // Drain burst events (paste / fast typing / rapid wheel) in one single frame!
                let mut burst = 1usize;
                while burst < 128 && !state.should_quit {
                    match input_rx.try_recv() {
                        Ok(ev) => {
                            handle_tui_event(state, ev).await;
                            burst += 1;
                        }
                        Err(_) => break,
                    }
                }
            }
            _ = tick_interval.tick() => {}
        }
    }

    stop_reader.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

async fn handle_tui_event(state: &mut TuiState, ev: Event) {
    match ev {
        Event::Resize(_, _) => {
            state.dirty = true;
        }
        Event::Paste(pasted) => {
            for c in pasted.chars() {
                if c != '\r' && c != '\n' {
                    state.insert_char_at_cursor(c);
                }
            }
        }
        Event::Mouse(m) => {
            let hit = state.last_hit_map.clone();
            let in_rect = |r: Option<ratatui::layout::Rect>, x: u16, y: u16| -> bool {
                r.is_some_and(|rect| {
                    x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
                })
            };
            match m.kind {
                MouseEventKind::ScrollUp => {
                    if in_rect(hit.sidebar_area, m.column, m.row) {
                        state.sidebar_selected = state.sidebar_selected.saturating_sub(1);
                        if state.sidebar_selected < state.sidebar_scroll {
                            state.sidebar_scroll = state.sidebar_selected;
                        }
                    } else if let Some(ref mut wiz) = state.model_wizard {
                        wiz.selected = wiz.selected.saturating_sub(1);
                    } else if let Some(ref mut wiz) = state.host_wizard {
                        wiz.selected = wiz.selected.saturating_sub(1);
                    } else {
                        state.auto_scroll = false;
                        state.scroll_offset = state.scroll_offset.saturating_sub(3);
                    }
                }
                MouseEventKind::ScrollDown => {
                    if in_rect(hit.sidebar_area, m.column, m.row) {
                        if state.sidebar_selected + 1 < state.sidebar_rows.len() {
                            state.sidebar_selected += 1;
                        }
                    } else if let Some(ref mut wiz) = state.model_wizard {
                        if wiz.selected + 1 < wiz.options.len() {
                            wiz.selected += 1;
                        }
                    } else if let Some(ref mut wiz) = state.host_wizard {
                        if wiz.selected + 1 < wiz.options.len() {
                            wiz.selected += 1;
                        }
                    } else {
                        state.scroll_offset = state.scroll_offset.saturating_add(3);
                    }
                }
                MouseEventKind::Down(MouseButton::Left) => {
                    // 1. Click inside active `/model` or `/host` bottom-sheet picker
                    if (state.model_wizard.is_some() || state.host_wizard.is_some())
                        && in_rect(hit.picker_area, m.column, m.row)
                    {
                        if m.row >= hit.picker_list_start_y {
                            let idx = hit.picker_scroll + (m.row - hit.picker_list_start_y) as usize;
                            if let Some(ref mut wiz) = state.model_wizard {
                                if idx < wiz.options.len() {
                                    wiz.selected = idx;
                                    state.advance_model_wizard();
                                }
                            } else if let Some(ref mut wiz) = state.host_wizard {
                                if idx < wiz.options.len() {
                                    wiz.selected = idx;
                                    state.advance_host_wizard();
                                }
                            }
                        }
                        return;
                    }
                    // 2. Click inside slash palette
                    if in_rect(hit.slash_area, m.column, m.row) && m.row >= hit.slash_list_start_y {
                        let idx = (m.row - hit.slash_list_start_y) as usize;
                        let matches = state.matching_slash_commands();
                        if let Some((cmd, _)) = matches.get(idx) {
                            state.input = (*cmd).to_string();
                            state.cursor_pos = state.input.chars().count();
                            state.handle_submit().await;
                        }
                        return;
                    }
                    // 3. Click inside Left Projects & Tasks Sidebar -> group toggle, filter toggle, or 2-line task card!
                    if state.sidebar_open && in_rect(hit.sidebar_area, m.column, m.row) {
                        state.sidebar_focused = true;
                        if hit.sidebar_group_toggle_y == Some(m.row) {
                            state.sidebar_group_mode = match state.sidebar_group_mode {
                                SidebarGroupMode::Project => SidebarGroupMode::Flat,
                                SidebarGroupMode::Flat => SidebarGroupMode::Project,
                            };
                            state.sidebar_scroll = 0;
                            state.rebuild_sidebar_rows();
                            return;
                        }
                        if hit.sidebar_filter_y == Some(m.row) {
                            state.sidebar_status_filter = match state.sidebar_status_filter {
                                SidebarStatusFilter::All => SidebarStatusFilter::Working,
                                SidebarStatusFilter::Working => SidebarStatusFilter::Ready,
                                SidebarStatusFilter::Ready => SidebarStatusFilter::All,
                            };
                            state.sidebar_scroll = 0;
                            state.rebuild_sidebar_rows();
                            return;
                        }
                        if let Some(&(_, idx)) = hit.sidebar_row_hits.iter().find(|&&(y, _)| y == m.row) {
                            if idx < state.sidebar_rows.len() {
                                state.sidebar_selected = idx;
                                state.activate_sidebar_row(idx).await;
                            }
                        }
                        return;
                    }
                    // 4. Click inside Main Chat: toggle AGY Thinking / Activity / Tool Detail cards or return focus to composer
                    if in_rect(hit.main_area, m.column, m.row) {
                        if hit.thought_toggle_rows.contains(&m.row) {
                            state.thoughts_expanded = !state.thoughts_expanded;
                            state.status_hint = if state.thoughts_expanded {
                                "推理过程已展开 (Ctrl+T / 点击折叠)".into()
                            } else {
                                "推理过程已折叠 (Ctrl+T / 点击展开)".into()
                            };
                            return;
                        }
                        if hit.tool_toggle_rows.contains(&m.row) {
                            let next = !(state.tools_expanded || state.thoughts_expanded);
                            state.tools_expanded = next;
                            if !next {
                                state.thoughts_expanded = false;
                                state.tool_details_expanded = false;
                            }
                            state.status_hint = if next {
                                "已展开 AGY 执行步骤列表 (Ctrl+O 收起)".into()
                            } else {
                                "已折叠执行步骤 (Ctrl+O 展开)".into()
                            };
                            return;
                        }
                        if hit.tool_detail_toggle_rows.contains(&m.row) {
                            state.tool_details_expanded = !state.tool_details_expanded;
                            return;
                        }
                        state.sidebar_focused = false;
                    }
                }
                _ => {}
            }
        }
        Event::Key(key) => {
            if key.kind != KeyEventKind::Press {
                return;
            }
            // Global Ctrl shortcuts
            if key.modifiers.contains(KeyModifiers::CONTROL) {
                match key.code {
                    KeyCode::Char('c') => {
                        if state.active_turn.is_some() {
                            state.runtime.interrupt_turn(&state.thread_id, "ctrl_c");
                            state.status_hint = "Cancelling active turn (Ctrl+C again to exit)...".into();
                        } else {
                            state.should_quit = true;
                        }
                        return;
                    }
                    KeyCode::Char('g') => {
                        if !state.sidebar_open {
                            state.sidebar_open = true;
                            state.sidebar_focused = true;
                        } else {
                            // Codex Image 4: Ctrl+G toggles Group: Project <-> Flat!
                            state.sidebar_group_mode = match state.sidebar_group_mode {
                                SidebarGroupMode::Project => SidebarGroupMode::Flat,
                                SidebarGroupMode::Flat => SidebarGroupMode::Project,
                            };
                            state.sidebar_scroll = 0;
                        }
                        state.rebuild_sidebar_rows();
                        return;
                    }
                    KeyCode::Char('b') => {
                        state.side_chat_open = !state.side_chat_open;
                        state.status_hint = if state.side_chat_open {
                            "/btw 侧聊浮层已展开 (Ctrl+B 关闭)".into()
                        } else {
                            "/btw 侧聊浮层已收起".into()
                        };
                        return;
                    }
                    KeyCode::Char('t') => {
                        state.thoughts_expanded = !state.thoughts_expanded;
                        state.status_hint = if state.thoughts_expanded {
                            "思考过程已展开 (Ctrl+T 折叠)".into()
                        } else {
                            "思考过程已折叠 (Ctrl+T 展开)".into()
                        };
                        return;
                    }
                    KeyCode::Char('o') => {
                        state.tools_expanded = !state.tools_expanded;
                        state.status_hint = if state.tools_expanded {
                            "工具调用过程已展开 (Ctrl+O 折叠)".into()
                        } else {
                            "工具调用过程已折叠 (Ctrl+O 展开)".into()
                        };
                        return;
                    }
                    KeyCode::Char('k') => {
                        state.command_palette_open = !state.command_palette_open;
                        state.slash_selected = 0;
                        return;
                    }
                    KeyCode::Char('f') => {
                        state.cluster_frozen = !state.cluster_frozen;
                        state.status_hint = if state.cluster_frozen {
                            "Cluster FROZEN (Ctrl+F to unfreeze)".into()
                        } else {
                            "Cluster UNFROZEN".into()
                        };
                        return;
                    }
                    KeyCode::Char('a') => {
                        state.cursor_pos = 0;
                        return;
                    }
                    KeyCode::Char('e') => {
                        state.cursor_pos = state.input.chars().count();
                        return;
                    }
                    KeyCode::Char('u') => {
                        state.input.clear();
                        state.cursor_pos = 0;
                        return;
                    }
                    _ => {}
                }
            }

            // 1. Permission Approval modal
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
                return;
            }

            // 1b. Delete Task / Project Confirmation modal
            if let Some(target) = state.pending_delete.clone() {
                match key.code {
                    KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                        state.pending_delete = None;
                        state.execute_pending_delete(target).await;
                    }
                    KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                        state.pending_delete = None;
                        state.status_hint = "已取消删除".into();
                    }
                    _ => {}
                }
                return;
            }

            // 2. `?` Shortcuts Help overlay
            if state.shortcuts_help_open {
                if matches!(key.code, KeyCode::Esc | KeyCode::Char('?') | KeyCode::Enter) {
                    state.shortcuts_help_open = false;
                }
                return;
            }

            // 3. Interactive Add Model Provider Form (`/provider`)
            if let Some(ref mut form) = state.provider_wizard {
                let total_fields = form.fields.len();
                match key.code {
                    KeyCode::Esc => {
                        state.provider_wizard = None;
                    }
                    KeyCode::Tab | KeyCode::Down => {
                        form.active_field = (form.active_field + 1) % total_fields;
                        form.error = None;
                    }
                    KeyCode::BackTab | KeyCode::Up => {
                        form.active_field = if form.active_field == 0 {
                            total_fields - 1
                        } else {
                            form.active_field - 1
                        };
                        form.error = None;
                    }
                    KeyCode::Left | KeyCode::Right if form.active_field == 2 => {
                        // Cycle protocol cleanly on field #2
                        let next_proto = match form.fields[2].value.as_str() {
                            "openai_compatible" => "anthropic",
                            "anthropic" => "ollama",
                            _ => "openai_compatible",
                        };
                        form.fields[2].value = next_proto.to_string();
                    }
                    KeyCode::Enter => {
                        if form.active_field + 1 < total_fields {
                            form.active_field += 1;
                            form.error = None;
                        } else {
                            state.save_provider_wizard();
                        }
                    }
                    KeyCode::Backspace => {
                        form.fields[form.active_field].value.pop();
                    }
                    KeyCode::Char(c) => {
                        form.fields[form.active_field].value.push(c);
                    }
                    _ => {}
                }
                return;
            }

            // 3b. Interactive Add SSH Host Form (`+ Add SSH Host...` inside `/host`)
            if let Some(ref mut form) = state.ssh_host_wizard {
                let total_fields = form.fields.len();
                match key.code {
                    KeyCode::Esc => {
                        state.ssh_host_wizard = None;
                        state.open_host_wizard();
                    }
                    KeyCode::Tab | KeyCode::Down => {
                        form.active_field = (form.active_field + 1) % total_fields;
                        form.error = None;
                    }
                    KeyCode::BackTab | KeyCode::Up => {
                        form.active_field = if form.active_field == 0 {
                            total_fields - 1
                        } else {
                            form.active_field - 1
                        };
                        form.error = None;
                    }
                    KeyCode::Enter => {
                        if form.active_field + 1 < total_fields {
                            form.active_field += 1;
                            form.error = None;
                        } else {
                            state.save_ssh_host_wizard();
                        }
                    }
                    KeyCode::Backspace => {
                        form.fields[form.active_field].value.pop();
                    }
                    KeyCode::Char(c) => {
                        form.fields[form.active_field].value.push(c);
                    }
                    _ => {}
                }
                return;
            }

            // 4. Interactive 4-Step `/model` Picker (Model -> Mode -> Effort -> Context)
            if state.model_wizard.is_some() {
                match key.code {
                    KeyCode::Up => {
                        if let Some(ref mut wiz) = state.model_wizard {
                            wiz.selected = wiz.selected.saturating_sub(1);
                        }
                    }
                    KeyCode::Down => {
                        if let Some(ref mut wiz) = state.model_wizard {
                            if wiz.selected + 1 < wiz.options.len() {
                                wiz.selected += 1;
                            }
                        }
                    }
                    KeyCode::Enter => {
                        state.advance_model_wizard();
                    }
                    KeyCode::Esc => {
                        state.step_back_model_wizard();
                    }
                    KeyCode::Char(c) if c.is_ascii_digit() && c != '0' => {
                        let idx = (c as usize) - ('1' as usize);
                        let valid = state
                            .model_wizard
                            .as_ref()
                            .is_some_and(|w| idx < w.options.len());
                        if valid {
                            if let Some(ref mut wiz) = state.model_wizard {
                                wiz.selected = idx;
                            }
                            state.advance_model_wizard();
                        }
                    }
                    _ => {}
                }
                return;
            }

            // 4b. Interactive 2-Step `/host` Picker (Host -> Shell/Scope, matching `/model` UX!)
            if state.host_wizard.is_some() {
                match key.code {
                    KeyCode::Up => {
                        if let Some(ref mut wiz) = state.host_wizard {
                            wiz.selected = wiz.selected.saturating_sub(1);
                        }
                    }
                    KeyCode::Down => {
                        if let Some(ref mut wiz) = state.host_wizard {
                            if wiz.selected + 1 < wiz.options.len() {
                                wiz.selected += 1;
                            }
                        }
                    }
                    KeyCode::Enter => {
                        state.advance_host_wizard();
                    }
                    KeyCode::Esc => {
                        state.step_back_host_wizard();
                    }
                    KeyCode::Char(c) if c.is_ascii_digit() && c != '0' => {
                        let idx = (c as usize) - ('1' as usize);
                        let valid = state
                            .host_wizard
                            .as_ref()
                            .is_some_and(|w| idx < w.options.len());
                        if valid {
                            if let Some(ref mut wiz) = state.host_wizard {
                                wiz.selected = idx;
                            }
                            state.advance_host_wizard();
                        }
                    }
                    _ => {}
                }
                return;
            }

            // 5. Left Projects & Tasks Sidebar keyboard mode (`←` closes, `↑/↓` moves, `Enter` switches, `→`/`Esc` returns; typing any normal char auto-focuses composer!)
            if state.sidebar_open && state.sidebar_focused {
                match key.code {
                    KeyCode::Up => {
                        state.sidebar_selected = state.sidebar_selected.saturating_sub(1);
                        if state.sidebar_selected < state.sidebar_scroll {
                            state.sidebar_scroll = state.sidebar_selected;
                        }
                        return;
                    }
                    KeyCode::Down => {
                        if state.sidebar_selected + 1 < state.sidebar_rows.len() {
                            state.sidebar_selected += 1;
                        }
                        return;
                    }
                    KeyCode::Enter => {
                        let sel = state.sidebar_selected;
                        state.activate_sidebar_row(sel).await;
                        return;
                    }
                    KeyCode::Delete | KeyCode::Char('d') | KeyCode::Char('D') => {
                        if let Some(row) = state.sidebar_rows.get(state.sidebar_selected).cloned() {
                            match row.kind {
                                SidebarRowKind::TaskItem {
                                    workspace_path,
                                    thread_id,
                                    ..
                                } => {
                                    state.pending_delete = Some(PendingDeleteTarget::Task {
                                        workspace_path: PathBuf::from(workspace_path),
                                        thread_id,
                                        label: row.label,
                                    });
                                }
                                SidebarRowKind::ProjectHeader {
                                    workspace_path,
                                    is_standalone,
                                    ..
                                } => {
                                    if is_standalone {
                                        state.status_hint =
                                            "独立对话分组 ~ 不可整体删除，请选中单条任务按 d / Del 删除"
                                                .into();
                                    } else {
                                        state.pending_delete = Some(PendingDeleteTarget::Project {
                                            workspace_path: PathBuf::from(workspace_path),
                                            label: row.label,
                                        });
                                    }
                                }
                                SidebarRowKind::NewTaskAction { .. } => {
                                    state.status_hint = "请选中具体任务或项目后再按 d / Del 删除".into();
                                }
                            }
                        }
                        return;
                    }
                    KeyCode::Tab => {
                        state.sidebar_status_filter = match state.sidebar_status_filter {
                            SidebarStatusFilter::All => SidebarStatusFilter::Working,
                            SidebarStatusFilter::Working => SidebarStatusFilter::Ready,
                            SidebarStatusFilter::Ready => SidebarStatusFilter::All,
                        };
                        state.sidebar_scroll = 0;
                        state.rebuild_sidebar_rows();
                        return;
                    }
                    KeyCode::Right => {
                        state.sidebar_focused = false;
                        return;
                    }
                    KeyCode::Left | KeyCode::Esc => {
                        state.sidebar_focused = false;
                        state.sidebar_open = false;
                        return;
                    }
                    KeyCode::Char('?') => {
                        state.shortcuts_help_open = true;
                        return;
                    }
                    _ => {
                        // Never trap the user in sidebar mode: typing any command or text returns to composer!
                        state.sidebar_focused = false;
                    }
                }
            }

            // 6. Main Composer & Global Navigation
            let slash_matches = state.matching_slash_commands();
            match key.code {
                KeyCode::Left => {
                    if state.input.is_empty() {
                        // Exact Codex UX (Image 6): `←` opens & focuses left Projects/Tasks sidebar!
                        state.sidebar_open = true;
                        state.sidebar_focused = true;
                        state.rebuild_sidebar_rows();
                    } else {
                        state.cursor_pos = state.cursor_pos.saturating_sub(1);
                    }
                }
                KeyCode::Right => {
                    if state.input.is_empty() && state.sidebar_open {
                        state.sidebar_open = false;
                        state.sidebar_focused = false;
                    } else {
                        let max_pos = state.input.chars().count();
                        if state.cursor_pos < max_pos {
                            state.cursor_pos += 1;
                        }
                    }
                }
                KeyCode::Up if !slash_matches.is_empty() => {
                    state.slash_selected = state.slash_selected.saturating_sub(1);
                }
                KeyCode::Down if !slash_matches.is_empty() => {
                    if state.slash_selected + 1 < slash_matches.len() {
                        state.slash_selected += 1;
                    }
                }
                KeyCode::Home => {
                    state.cursor_pos = 0;
                }
                KeyCode::End => {
                    state.cursor_pos = state.input.chars().count();
                }
                KeyCode::Enter => {
                    if !slash_matches.is_empty() && !state.input.contains(' ') {
                        let sel = state.slash_selected.min(slash_matches.len() - 1);
                        let cmd = slash_matches[sel].0;
                        state.input = cmd.to_string();
                        state.cursor_pos = state.input.chars().count();
                    }
                    state.handle_submit().await;
                }
                KeyCode::Tab => {
                    if !slash_matches.is_empty() {
                        let sel = state.slash_selected.min(slash_matches.len() - 1);
                        state.input = format!("{} ", slash_matches[sel].0);
                        state.cursor_pos = state.input.chars().count();
                    } else if state.input.trim().is_empty() {
                        state.execution_mode = match state.execution_mode {
                            ExecutionMode::Fast => ExecutionMode::Solo,
                            ExecutionMode::Solo => ExecutionMode::MasterWorker,
                            ExecutionMode::MasterWorker => ExecutionMode::Swarm,
                            ExecutionMode::Swarm => ExecutionMode::Fast,
                        };
                        state.status_hint = format!(
                            "Mode -> {} (Tab to cycle)",
                            state.execution_mode.as_str()
                        );
                    } else {
                        let files = state.matching_at_files();
                        if let Some(f) = files.first() {
                            if let Some(pos) = state.input.rfind('@') {
                                state.input.truncate(pos + 1);
                                state.input.push_str(f);
                                state.input.push(' ');
                                state.cursor_pos = state.input.chars().count();
                            }
                        }
                    }
                }
                KeyCode::Backspace => {
                    state.backspace_at_cursor();
                }
                KeyCode::Delete => {
                    state.delete_at_cursor();
                }
                KeyCode::PageUp => {
                    state.auto_scroll = false;
                    state.scroll_offset = state.scroll_offset.saturating_sub(8);
                }
                KeyCode::PageDown => {
                    state.scroll_offset = state.scroll_offset.saturating_add(8);
                }
                KeyCode::Esc => {
                    if state.command_palette_open {
                        state.command_palette_open = false;
                    } else if state.side_chat_open {
                        state.side_chat_open = false;
                    } else if state.active_turn.is_some() {
                        state.runtime.interrupt_turn(&state.thread_id, "user_esc");
                        state.status_hint = "Cancelling active turn...".into();
                    } else {
                        state.input.clear();
                        state.cursor_pos = 0;
                    }
                }
                KeyCode::Char('?') if state.input.is_empty() => {
                    state.shortcuts_help_open = true;
                }
                KeyCode::Char(c) => {
                    state.insert_char_at_cursor(c);
                }
                _ => {}
            }
        }
        _ => {}
    }
}

fn draw_ui(f: &mut Frame, state: &mut TuiState) {
    let has_user_message = state.feed.iter().any(|e| e.role == "USER" || e.body.starts_with("• "));
    let feed_items: Vec<TuiFeedItem> = state
        .feed
        .iter()
        .map(|e| TuiFeedItem {
            role: e.role.clone(),
            body: e.body.clone(),
            is_thought: e.is_thought,
            is_tool: matches!(e.role.as_str(), "TOOL" | "SHELL" | "MCP"),
            meta_footer: e.meta_footer.clone(),
        })
        .collect();
    let side_msgs: Vec<TuiSideChatLine> = state
        .runtime
        .side_chat
        .list_messages(&state.thread_id)
        .into_iter()
        .map(|m| TuiSideChatLine {
            role: m.role,
            content: m.content,
        })
        .collect();
    let slash_matches: Vec<(String, String)> = state
        .matching_slash_commands()
        .into_iter()
        .map(|(c, d)| (c.to_string(), d.to_string()))
        .collect();
    let at_matches = state.matching_at_files();
    let model = TuiRenderModel {
        thread_id: state.thread_id.clone(),
        host_label: state.active_host_label.clone(),
        mode_label: state.execution_mode.as_str().to_string(),
        profile_label: format!("{:?}", state.profile),
        model_name: state.model_name.clone(),
        tokens_used: state.tokens_used,
        context_pct: state.context_pct(),
        desktop_linked: state.desktop_linked,
        cluster_frozen: state.cluster_frozen,
        tools_expanded: state.tools_expanded,
        side_chat_open: state.side_chat_open,
        command_palette_open: state.command_palette_open,
        has_user_message,
        input: state.input.clone(),
        status_hint: state.status_hint.clone(),
        feed: feed_items,
        side_chat_messages: side_msgs,
        scroll_offset: state.scroll_offset,
        active_turn: state.active_turn.is_some(),
        slash_matches,
        at_matches,
        pending_approval: state
            .pending_approval
            .as_ref()
            .map(|p| (p.tool_name.clone(), p.summary.clone())),
    };

    let picker_vm = if let Some(ref w) = state.model_wizard {
        let (title, subtitle) = match &w.step {
            ModelWizardStep::SelectModel => (
                "Select Model and Effort".to_string(),
                "Step 1/4 · 选择模型或路由组".to_string(),
            ),
            ModelWizardStep::SelectMode { chosen_model } => (
                format!("Select Execution Mode for {chosen_model}"),
                "Step 2/4 · 选择执行模式".to_string(),
            ),
            ModelWizardStep::SelectEffort { chosen_model, .. } => (
                format!("Select Reasoning Level for {chosen_model}"),
                "Step 3/4 · 选择推理强度".to_string(),
            ),
            ModelWizardStep::SelectContext { chosen_model, .. } => (
                format!("Select Context Budget for {chosen_model}"),
                "Step 4/4 · 选择上下文窗口".to_string(),
            ),
        };
        Some(PickerViewModel {
            title,
            subtitle,
            options: w.options.clone(),
            selected: w.selected,
        })
    } else {
        state.host_wizard.as_ref().map(|h| {
            let (title, subtitle) = match &h.step {
                HostWizardStep::SelectHost => (
                    "Select Execution Host".to_string(),
                    "Step 1/2 · 选择执行主机（本机 / WSL / SSH / + 添加 SSH）".to_string(),
                ),
                HostWizardStep::SelectHostConfig { chosen_host } => (
                    format!("Configure Host: {}", chosen_host.label),
                    if chosen_host.kind == "local" && cfg!(windows) {
                        "Step 2/2 · 选择本机终端与作用范围".to_string()
                    } else {
                        "Step 2/2 · 选择生效范围（当前会话 / 项目默认 / 全局默认）".to_string()
                    },
                ),
            };
            PickerViewModel {
                title,
                subtitle,
                options: h.options.clone(),
                selected: h.selected,
            }
        })
    };

    let provider_vm = if let Some(ref p) = state.provider_wizard {
        Some(ProviderFormViewModel {
            title: "Add Model Provider".to_string(),
            fields: p.fields.clone(),
            active_field: p.active_field,
            error: p.error.clone(),
        })
    } else {
        state.ssh_host_wizard.as_ref().map(|s| ProviderFormViewModel {
            title: "Add SSH Host".to_string(),
            fields: s.fields.clone(),
            active_field: s.active_field,
            error: s.error.clone(),
        })
    };

    let delete_confirm_vm = state.pending_delete.as_ref().map(|t| match t {
        PendingDeleteTarget::Task { label, .. } => (
            format!("确认删除任务「{label}」？"),
            "将从共享 SQLite 移除该对话记录；若为独立单任务空目录将安全清理。".to_string(),
        ),
        PendingDeleteTarget::Project { label, .. } => (
            format!("确认移除项目「{label}」？"),
            "将同步从 Desktop 与 CLI 项目列表移除并隐藏，您的项目源码文件将 100% 保留。".to_string(),
        ),
    });

    let is_standalone_ws = state.runtime.workspace.config().is_standalone
        || state
            .runtime
            .workspace
            .config()
            .project_slug
            .eq_ignore_ascii_case("standalone");
    let cwd_display = if is_standalone_ws {
        "~".to_string()
    } else {
        state.runtime.workspace.root().display().to_string()
    };

    let extra = TuiInteractiveView {
        cwd_display,
        active_title: state.active_title.clone(),
        effort_label: state.reasoning_effort.as_str().to_string(),
        context_label: state.context_label(),
        cursor_char_idx: state.cursor_pos,
        thoughts_expanded: state.thoughts_expanded,
        tool_details_expanded: state.tool_details_expanded,
        sidebar_open: state.sidebar_open,
        sidebar_focused: state.sidebar_focused,
        sidebar_group_mode: state.sidebar_group_mode,
        sidebar_status_filter: state.sidebar_status_filter,
        sidebar_working_count: state.sidebar_working_count,
        sidebar_ready_count: state.sidebar_ready_count,
        sidebar_rows: state.sidebar_rows.clone(),
        sidebar_selected: state.sidebar_selected,
        sidebar_scroll: state.sidebar_scroll,
        picker: picker_vm,
        provider_form: provider_vm,
        delete_confirm: delete_confirm_vm,
        shortcuts_help_open: state.shortcuts_help_open,
        spinner_tick: state.spinner_tick,
        slash_selected: state.slash_selected,
    };

    state.last_hit_map = draw_v072_ui_interactive(f, &model, &extra);
}

fn split_think_blocks(raw: &str) -> (String, String) {
    let mut thinking = String::new();
    let mut content = String::new();
    let mut rest = raw;
    while let Some(s) = rest.find("<think>") {
        content.push_str(&rest[..s]);
        let after = &rest[s + "<think>".len()..];
        if let Some(e) = after.find("</think>") {
            if !thinking.is_empty() {
                thinking.push('\n');
            }
            thinking.push_str(after[..e].trim());
            rest = &after[e + "</think>".len()..];
        } else {
            if !thinking.is_empty() {
                thinking.push('\n');
            }
            thinking.push_str(after.trim());
            rest = "";
            break;
        }
    }
    content.push_str(rest);
    (thinking, content.trim().to_string())
}

fn set_terminal_window_title(title: &str) {
    use std::io::Write;
    let clean: String = title
        .chars()
        .filter(|c| !c.is_control())
        .take(36)
        .collect();
    let full = if clean.trim().is_empty() {
        "Handler v0.7.2".to_string()
    } else {
        format!("{clean} · Handler")
    };
    let mut out = io::stdout();
    let _ = write!(out, "\x1b]0;{full}\x07");
    let _ = out.flush();
}

fn char_idx_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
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
