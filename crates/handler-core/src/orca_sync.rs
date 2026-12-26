//! M4: Orca-grade 5-state terminal CLI × sidebar × bottom-tab × drawer sync engine.
//! Eliminates `#24177` (missing hook/OSC), `#18491` (false done/active color collision),
//! and `#9217` (stale ghost rows after disconnect) via dual-source fusion + 5s reaper.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use std::sync::RwLock;
use serde::{Deserialize, Serialize};

pub const REAPER_GRACE_MS: u64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentPaneState {
    Working,
    WaitingInput,
    Done,
    Failed,
    Idle,
}

impl AgentPaneState {
    pub fn symbol(&self) -> &'static str {
        match self {
            Self::Working => "amber_pulse_dot",
            Self::WaitingInput => "blue_hollow_ring",
            Self::Done => "emerald_check",
            Self::Failed => "red_solid_dot",
            Self::Idle => "slate_quiet_dot",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalPaneSnapshot {
    pub pane_id: String,
    pub task_id: Option<String>,
    pub cli_name: String,
    pub state: AgentPaneState,
    pub symbol: String,
    pub has_hook: bool,
    pub active_child_pgid: Option<u32>,
    pub exit_code: Option<i32>,
    pub last_output_ms: u64,
    pub disconnected_at_ms: Option<u64>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Default)]
pub struct TerminalStateHub {
    panes: RwLock<HashMap<String, TerminalPaneSnapshot>>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl TerminalStateHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_pane(&self, pane_id: &str, task_id: Option<String>, cli_name: &str, has_hook: bool) -> TerminalPaneSnapshot {
        let ts = now_ms();
        let snap = TerminalPaneSnapshot {
            pane_id: pane_id.to_string(),
            task_id,
            cli_name: cli_name.to_string(),
            state: AgentPaneState::Idle,
            symbol: AgentPaneState::Idle.symbol().to_string(),
            has_hook,
            active_child_pgid: None,
            exit_code: None,
            last_output_ms: ts,
            disconnected_at_ms: None,
            updated_at_ms: ts,
        };
        self.panes.write().unwrap().insert(pane_id.to_string(), snap.clone());
        snap
    }

    /// Authoritative Gateway/Hook transition (highest priority).
    pub fn apply_hook_state(&self, pane_id: &str, state: AgentPaneState, exit_code: Option<i32>) -> Option<TerminalPaneSnapshot> {
        let mut map = self.panes.write().unwrap();
        let p = map.get_mut(pane_id)?;
        p.state = state;
        p.symbol = state.symbol().to_string();
        p.exit_code = exit_code;
        p.disconnected_at_ms = None;
        p.updated_at_ms = now_ms();
        Some(p.clone())
    }

    /// Dual-source fallback for hookless CLIs (`#24177` fix): PTY output window + foreground PGID.
    /// Never promotes to `Done` on silence alone (`#18491` fix).
    pub fn observe_pty_activity(&self, pane_id: &str, had_output: bool, child_pgid: Option<u32>, waiting_prompt: bool) -> Option<TerminalPaneSnapshot> {
        let mut map = self.panes.write().unwrap();
        let p = map.get_mut(pane_id)?;
        let ts = now_ms();
        p.active_child_pgid = child_pgid;
        if had_output {
            p.last_output_ms = ts;
        }
        if matches!(p.state, AgentPaneState::Done | AgentPaneState::Failed) && child_pgid.is_none() && !had_output {
            return Some(p.clone());
        }
        let next = if waiting_prompt {
            AgentPaneState::WaitingInput
        } else if had_output || child_pgid.is_some() {
            AgentPaneState::Working
        } else {
            AgentPaneState::Idle
        };
        p.state = next;
        p.symbol = next.symbol().to_string();
        p.updated_at_ms = ts;
        Some(p.clone())
    }

    pub fn mark_disconnected(&self, pane_id: &str, at_ms: Option<u64>) {
        if let Some(p) = self.panes.write().unwrap().get_mut(pane_id) {
            p.disconnected_at_ms = Some(at_ms.unwrap_or_else(now_ms));
            p.active_child_pgid = None;
            p.updated_at_ms = now_ms();
        }
    }

    pub fn mark_exited(&self, pane_id: &str, exit_code: i32) -> Option<TerminalPaneSnapshot> {
        let next = if exit_code == 0 {
            AgentPaneState::Done
        } else {
            AgentPaneState::Failed
        };
        self.apply_hook_state(pane_id, next, Some(exit_code))
    }

    /// PTY Lifecycle Reaper (`#9217` fix): removes panes disconnected longer than `REAPER_GRACE_MS`.
    pub fn reap_stale_panes(&self, current_ms: Option<u64>) -> Vec<String> {
        let now = current_ms.unwrap_or_else(now_ms);
        let mut map = self.panes.write().unwrap();
        let stale: Vec<String> = map
            .iter()
            .filter_map(|(id, p)| {
                let d = p.disconnected_at_ms?;
                if now.saturating_sub(d) >= REAPER_GRACE_MS {
                    Some(id.clone())
                } else {
                    None
                }
            })
            .collect();
        for id in &stale {
            map.remove(id);
        }
        stale
    }

    /// Instant Hydrate snapshot for sidebar/bottom-tab/drawer mount.
    pub fn snapshot(&self) -> Vec<TerminalPaneSnapshot> {
        let mut list: Vec<_> = self.panes.read().unwrap().values().cloned().collect();
        list.sort_by(|a, b| a.pane_id.cmp(&b.pane_id));
        list
    }
}
