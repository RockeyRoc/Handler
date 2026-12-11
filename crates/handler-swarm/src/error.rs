use std::path::PathBuf;
use thiserror::Error;

/// Unified error type for `handler-swarm`.
#[derive(Debug, Error)]
pub enum SwarmError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("I/O error: {0}")]
    RawIo(#[from] std::io::Error),

    #[error("PTY execution error: {0}")]
    Pty(String),

    #[error("WSL2 tmux execution error: {0}")]
    Tmux(String),

    #[error("no eligible adapter found for group '{0}'")]
    AdapterNotFound(String),

    #[error("unsupported exec_env '{0}' (expected host | wsl_kali | native_api)")]
    ExecEnvUnsupported(String),

    #[error("worker '{worker_id}' crashed (exit_code={exit_code:?})")]
    WorkerCrashed {
        worker_id: String,
        exit_code: Option<i32>,
        partial_output: String,
    },

    #[error("worker '{worker_id}' timed out after {timeout_secs}s")]
    WorkerTimedOut {
        worker_id: String,
        timeout_secs: u64,
        partial_output: String,
    },

    #[error("worker '{worker_id}' reached context saturation ({used_tokens}/{max_ctx} tokens)")]
    ContextSaturated {
        worker_id: String,
        used_tokens: usize,
        max_ctx: usize,
    },

    #[error("worker '{worker_id}' hit rate limit: {hint}")]
    RateLimited { worker_id: String, hint: String },

    #[error("swarm execution cancelled")]
    Cancelled,

    #[error("invalid swarm configuration: {0}")]
    Config(String),

    #[error("core error: {0}")]
    Core(#[from] handler_core::CoreError),

    #[error("store error: {0}")]
    Store(#[from] handler_store::StoreError),

    #[error("LLM error: {0}")]
    Llm(#[from] handler_llm::LlmError),

    #[error("runner error: {0}")]
    Runner(#[from] handler_runner::RunnerError),

    #[error("judge error: {0}")]
    Judge(#[from] handler_judge::JudgeError),

    #[error("gateway error: {0}")]
    Gateway(#[from] handler_gateway::GatewayError),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type SwarmResult<T> = Result<T, SwarmError>;
