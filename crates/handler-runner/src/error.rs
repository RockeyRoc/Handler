use std::path::PathBuf;
use thiserror::Error;

/// Unified error type for `handler-runner`.
#[derive(Debug, Error)]
pub enum RunnerError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to spawn shell command '{command}': {source}")]
    SpawnFailed {
        command: String,
        #[source]
        source: std::io::Error,
    },

    #[error("dangerous command blocked by safety guard: {0}")]
    DangerousCommandBlocked(String),

    #[error("failed to convert path '{0}' between Windows and WSL")]
    PathConversionFailed(String),

    #[error("invalid shell backend configuration: {0}")]
    InvalidBackend(String),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type RunnerResult<T> = Result<T, RunnerError>;
