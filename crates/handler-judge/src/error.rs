use std::path::PathBuf;
use thiserror::Error;

/// Unified error type for `handler-judge`.
#[derive(Debug, Error)]
pub enum JudgeError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("LLM error during JEV arbitration: {0}")]
    Llm(#[from] handler_llm::LlmError),

    #[error("HTTP error calling TypeSafe Jev API: {0}")]
    Http(#[from] reqwest::Error),

    #[error("TypeSafe Jev API returned HTTP {status}: {body}")]
    ApiError { status: u16, body: String },

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("invalid regex pattern: {0}")]
    Regex(#[from] regex::Error),

    #[error("online TypeSafe Jev arbiter is disabled in offline mode")]
    OfflineBlocked,

    #[error("core error: {0}")]
    Core(#[from] handler_core::CoreError),

    #[error("invalid JEV decision: {0}")]
    InvalidDecision(String),
}

pub type JudgeResult<T> = Result<T, JudgeError>;
