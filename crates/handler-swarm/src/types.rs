use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use handler_core::Verdict;
use regex::Regex;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{SwarmError, SwarmResult};

/// Dual execution channel selector separating host ConPTY from WSL2 Kali `tmux`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecEnv {
    Host,
    WslKali,
    NativeApi,
}

impl ExecEnv {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::WslKali => "wsl_kali",
            Self::NativeApi => "native_api",
        }
    }

    pub fn parse(raw: &str) -> SwarmResult<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "host" | "conpty" | "pty" => Ok(Self::Host),
            "wsl_kali" | "wsl" | "kali" | "tmux" => Ok(Self::WslKali),
            "native_api" | "native_llm" | "strata" => Ok(Self::NativeApi),
            other => Err(SwarmError::ExecEnvUnsupported(other.to_string())),
        }
    }
}

/// Supported external CLI and native agent adapter kinds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CliAgentKind {
    CyberStrike,
    ClaudeCode,
    Codex,
    GeminiCli,
    NativeStrata,
    Custom(String),
}

impl CliAgentKind {
    pub fn as_str(&self) -> &str {
        match self {
            Self::CyberStrike => "cyberstrike",
            Self::ClaudeCode => "claude_code",
            Self::Codex => "codex",
            Self::GeminiCli => "gemini_cli",
            Self::NativeStrata => "native_strata",
            Self::Custom(name) => name.as_str(),
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "cyberstrike" => Self::CyberStrike,
            "claude_code" | "claude" => Self::ClaudeCode,
            "codex" => Self::Codex,
            "gemini_cli" | "gemini" => Self::GeminiCli,
            "native_strata" | "native_llm" => Self::NativeStrata,
            other => Self::Custom(other.to_string()),
        }
    }
}

/// Micro-task dispatched to an expert routing group in the Swarm scheduler.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmTask {
    pub task_id: String,
    pub run_id: String,
    #[serde(default)]
    pub parent_node_id: Option<String>,
    pub group_name: String,
    #[serde(default)]
    pub specialty: Option<String>,
    pub title: String,
    pub hypothesis: String,
    pub prompt: String,
    pub success_criteria: String,
    #[serde(default)]
    pub expected_regex: Option<String>,
    #[serde(default = "default_task_timeout")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub handoff_context: Option<String>,
}

fn default_task_timeout() -> u64 {
    120
}

impl SwarmTask {
    pub fn new(
        run_id: impl Into<String>,
        group_name: impl Into<String>,
        title: impl Into<String>,
        hypothesis: impl Into<String>,
        prompt: impl Into<String>,
        success_criteria: impl Into<String>,
    ) -> Self {
        Self {
            task_id: format!("swarm_{}", &Uuid::new_v4().simple().to_string()[..12]),
            run_id: run_id.into(),
            parent_node_id: None,
            group_name: group_name.into(),
            specialty: None,
            title: title.into(),
            hypothesis: hypothesis.into(),
            prompt: prompt.into(),
            success_criteria: success_criteria.into(),
            expected_regex: None,
            timeout_secs: default_task_timeout(),
            handoff_context: None,
        }
    }

    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.task_id = id.into();
        self
    }

    pub fn with_specialty(mut self, specialty: impl Into<String>) -> Self {
        self.specialty = Some(specialty.into());
        self
    }

    pub fn with_expected_regex(mut self, regex: impl Into<String>) -> Self {
        self.expected_regex = Some(regex.into());
        self
    }

    pub fn with_timeout_secs(mut self, secs: u64) -> Self {
        self.timeout_secs = secs.max(1);
        self
    }

    pub fn with_parent_node_id(mut self, parent_id: impl Into<String>) -> Self {
        self.parent_node_id = Some(parent_id.into());
        self
    }
}

/// Real-time lifecycle state of a supervised swarm worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum WorkerLifecycleState {
    Idle,
    Starting,
    Running,
    HandingOff,
    Restarting { attempt: u32 },
    RateLimited,
    Completed,
    Failed { reason: String },
    Cancelled,
}

/// Live heartbeat emitted over `tokio::sync::watch` and stored in `DashMap` for UI/Watchdog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerHeartbeat {
    pub worker_id: String,
    pub adapter: String,
    pub exec_env: ExecEnv,
    pub state: WorkerLifecycleState,
    pub pid: Option<u32>,
    pub tmux_session: Option<String>,
    pub estimated_tokens: usize,
    pub max_ctx: usize,
    pub restart_count: u32,
    pub handoff_count: u32,
    pub last_output_at_ms: u64,
    pub last_beat_at_ms: u64,
}

/// Streaming output chunk produced by a PTY, WSL2 tmux pane, or native LLM worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerOutputChunk {
    pub worker_id: String,
    pub task_id: String,
    pub text: String,
    pub is_stderr: bool,
    pub timestamp_ms: u64,
}

/// Result returned by an `AgentAdapter::execute_task` invocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTaskOutcome {
    pub worker_id: String,
    pub task_id: String,
    pub adapter: String,
    pub exec_env: ExecEnv,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub rate_limited: bool,
    pub context_saturated: bool,
    pub output_text: String,
    pub evidence_path: Option<String>,
    pub estimated_tokens: usize,
    pub duration_ms: u64,
}

/// Structured handoff summary persisted to `scratch/` before restarting a saturated or crashed worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffSummary {
    pub previous_worker_id: String,
    pub task_id: String,
    pub reason: String,
    pub used_tokens: usize,
    pub max_ctx: usize,
    pub output_tail: String,
    pub created_at_ms: u64,
}

impl HandoffSummary {
    pub fn to_markdown(&self) -> String {
        format!(
            "# Handler Swarm Worker Handoff\n\
             - Previous Worker: `{}`\n\
             - Task ID: `{}`\n\
             - Reason: {}\n\
             - Context Usage: {} / {} tokens\n\
             - Timestamp (ms): {}\n\n\
             ## Recent Output Tail\n```\n{}\n```\n",
            self.previous_worker_id,
            self.task_id,
            self.reason,
            self.used_tokens,
            self.max_ctx,
            self.created_at_ms,
            self.output_tail.trim()
        )
    }

    pub fn write_to_file(&self, path: &Path) -> SwarmResult<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|source| SwarmError::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
            }
        }
        fs::write(path, self.to_markdown()).map_err(|source| SwarmError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(())
    }
}

/// Canonical 7 built-in specialist IDs in Handler v0.6.4.
pub const BUILTIN_SPECIALIST_IDS: [&str; 7] = [
    "recon_scout",
    "web_auditor",
    "crypto_decoder",
    "pwn_reverse",
    "exploit_builder",
    "forensics_observer",
    "ai_security_auditor",
];

/// Deduplication key for Speculative Fan-Out (`(method, normalized_endpoint, hypothesis_key)`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VisitedSurfaceKey {
    pub method: String,
    pub normalized_endpoint: String,
    pub hypothesis_key: String,
}

impl VisitedSurfaceKey {
    pub fn new(method: &str, endpoint: &str, hypothesis: &str) -> Self {
        let m = method.trim().to_ascii_uppercase();
        let ep = endpoint
            .trim()
            .trim_end_matches('/')
            .to_ascii_lowercase();
        let hyp: String = hypothesis
            .trim()
            .to_ascii_lowercase()
            .split_whitespace()
            .take(10)
            .collect::<Vec<_>>()
            .join(" ");
        Self {
            method: if m.is_empty() { "ANY".to_string() } else { m },
            normalized_endpoint: ep,
            hypothesis_key: hyp,
        }
    }
}

/// Broadcast events published by the Swarm scheduler & Watchdog for live UI / diagnostics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum SwarmEvent {
    WorkerStarted {
        worker_id: String,
        task_id: String,
        adapter: String,
        exec_env: ExecEnv,
    },
    WorkerOutput {
        worker_id: String,
        task_id: String,
        chunk: String,
    },
    WorkerCrashed {
        worker_id: String,
        task_id: String,
        reason: String,
    },
    WorkerRestarted {
        worker_id: String,
        task_id: String,
        attempt: u32,
        recovery_ms: u64,
    },
    WorkerHandoffTriggered {
        worker_id: String,
        task_id: String,
        used_tokens: usize,
        max_ctx: usize,
        handoff_path: String,
    },
    WorkerRateLimited {
        worker_id: String,
        task_id: String,
        from_adapter: String,
        to_adapter: String,
    },
    EarlyWrapUpBroadcast {
        run_id: String,
        winning_worker_id: String,
        reason: String,
    },
    TaskJudged {
        task_id: String,
        run_id: String,
        verdict: Verdict,
        evidence_path: String,
    },
}

/// Individual step item inside a collapsible step group in the v0.5 TaskWorkbenchView.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepStreamItem {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub detail: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub output_preview: Option<String>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub verdict_status: Option<String>,
    #[serde(default)]
    pub evidence_path: Option<String>,
    #[serde(default)]
    pub elapsed_ms: Option<u64>,
}

/// Layered conversational execution stream events (`handler://task-stream`, v0.5.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum TaskStreamEvent {
    ThoughtDelta {
        run_id: String,
        text: String,
        elapsed_ms: u64,
        #[serde(default)]
        seq: u64,
        #[serde(default)]
        event_id: String,
    },
    ContentDelta {
        run_id: String,
        text: String,
        #[serde(default)]
        seq: u64,
        #[serde(default)]
        event_id: String,
    },
    Narration {
        run_id: String,
        text: String,
        #[serde(default)]
        seq: u64,
        #[serde(default)]
        event_id: String,
    },
    StepGroupUpdated {
        run_id: String,
        group_id: String,
        label: String,
        step_count: usize,
        items: Vec<StepStreamItem>,
        #[serde(default)]
        seq: u64,
        #[serde(default)]
        event_id: String,
    },
    FinalReport {
        run_id: String,
        markdown: String,
        #[serde(default)]
        writeup_path: Option<String>,
        #[serde(default)]
        seq: u64,
        #[serde(default)]
        event_id: String,
    },
}

impl TaskStreamEvent {
    pub fn thought_delta(run_id: impl Into<String>, text: impl Into<String>, elapsed_ms: u64) -> Self {
        Self::ThoughtDelta {
            run_id: run_id.into(),
            text: text.into(),
            elapsed_ms,
            seq: 0,
            event_id: String::new(),
        }
    }

    pub fn content_delta(run_id: impl Into<String>, text: impl Into<String>) -> Self {
        Self::ContentDelta {
            run_id: run_id.into(),
            text: text.into(),
            seq: 0,
            event_id: String::new(),
        }
    }

    pub fn narration(run_id: impl Into<String>, text: impl Into<String>) -> Self {
        Self::Narration {
            run_id: run_id.into(),
            text: text.into(),
            seq: 0,
            event_id: String::new(),
        }
    }

    pub fn step_group_updated(
        run_id: impl Into<String>,
        group_id: impl Into<String>,
        label: impl Into<String>,
        items: Vec<StepStreamItem>,
    ) -> Self {
        Self::StepGroupUpdated {
            run_id: run_id.into(),
            group_id: group_id.into(),
            label: label.into(),
            step_count: items.len(),
            items,
            seq: 0,
            event_id: String::new(),
        }
    }

    pub fn final_report(
        run_id: impl Into<String>,
        markdown: impl Into<String>,
        writeup_path: Option<String>,
    ) -> Self {
        Self::FinalReport {
            run_id: run_id.into(),
            markdown: markdown.into(),
            writeup_path,
            seq: 0,
            event_id: String::new(),
        }
    }

    pub fn run_id(&self) -> &str {
        match self {
            Self::ThoughtDelta { run_id, .. }
            | Self::ContentDelta { run_id, .. }
            | Self::Narration { run_id, .. }
            | Self::StepGroupUpdated { run_id, .. }
            | Self::FinalReport { run_id, .. } => run_id,
        }
    }

    pub fn set_meta(&mut self, next_seq: u64, next_event_id: String) {
        match self {
            Self::ThoughtDelta { seq, event_id, .. }
            | Self::ContentDelta { seq, event_id, .. }
            | Self::Narration { seq, event_id, .. }
            | Self::StepGroupUpdated { seq, event_id, .. }
            | Self::FinalReport { seq, event_id, .. } => {
                *seq = next_seq;
                *event_id = next_event_id;
            }
        }
    }
}

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn ansi_escape_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\x1B(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1B]*(?:\x07|\x1B\\)|[@-Z\\-_])")
            .unwrap()
    })
}

/// Strips ANSI CSI/OSC escape sequences emitted by ConPTY/tmux terminals.
pub fn strip_ansi(raw: &str) -> String {
    ansi_escape_regex()
        .replace_all(raw, "")
        .replace('\r', "")
}

/// Detects common HTTP 429 / rate-limit / quota exhaustion signals in CLI stdout/stderr.
pub fn detect_rate_limit_signal(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("429 too many requests")
        || lower.contains("http 429")
        || lower.contains("status 429")
        || lower.contains("rate_limit_exceeded")
        || lower.contains("rate limit exceeded")
        || lower.contains("quota exceeded")
        || lower.contains("insufficient_quota")
}
