use std::path::PathBuf;
use thiserror::Error;

/// Unified error type for `handler-llm`.
#[derive(Debug, Error)]
pub enum LlmError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("HTTP request error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("LLM API returned HTTP {status}: {body}")]
    ApiError { status: u16, body: String },

    #[error("LLM API returned empty choices or empty message content")]
    EmptyResponse,

    #[error("failed to extract JSON from LLM output: {raw}")]
    JsonExtractFailed { raw: String },

    #[error("failed to parse extracted JSON: {source}; raw={raw}")]
    JsonParse {
        #[source]
        source: serde_json::Error,
        raw: String,
    },

    #[error("configuration error: {0}")]
    Config(String),

    #[error("provider '{0}' not found in configuration")]
    ProviderNotFound(String),

    #[error("agent group '{0}' not found in configuration")]
    AgentGroupNotFound(String),

    #[error("core error: {0}")]
    Core(#[from] handler_core::CoreError),

    #[error("store error: {0}")]
    Store(#[from] handler_store::StoreError),

    #[error("validation error: {0}")]
    Validation(String),
}

pub type LlmResult<T> = Result<T, LlmError>;
