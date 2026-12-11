use std::path::PathBuf;
use thiserror::Error;

/// Unified error type for `handler-store`.
#[derive(Debug, Error)]
pub enum StoreError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("JSON serialization error: {0}")]
    SerdeJson(#[from] serde_json::Error),

    #[error("core domain error: {0}")]
    Core(#[from] handler_core::CoreError),

    #[error("run not found: {0}")]
    RunNotFound(String),

    #[error("graph node not found: {0}")]
    NodeNotFound(String),

    #[error("invalid {field} enum value '{value}' in database")]
    InvalidEnumValue { field: &'static str, value: String },

    #[error("Zero-Schrodinger invariant violation: {0}")]
    InvariantViolation(String),
}

pub type StoreResult<T> = Result<T, StoreError>;
