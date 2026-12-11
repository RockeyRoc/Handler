use std::path::PathBuf;
use thiserror::Error;

/// Unified error type for `handler-mcp`.
#[derive(Debug, Error)]
pub enum McpError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to spawn stdio MCP server '{command}': {source}")]
    SpawnFailed {
        command: String,
        #[source]
        source: std::io::Error,
    },

    #[error("MCP transport error: {0}")]
    Transport(String),

    #[error("MCP request timed out after {0}s")]
    Timeout(u64),

    #[error("HTTP MCP error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("MCP JSON-RPC error ({code}): {message}")]
    RpcError { code: i64, message: String },

    #[error("MCP tool not found: {0}")]
    ToolNotFound(String),

    #[error("MCP server not found: {0}")]
    ServerNotFound(String),

    #[error("invalid qualified MCP tool name '{0}' (expected '<server>:<tool>')")]
    InvalidQualifiedTool(String),

    #[error("invalid MCP configuration: {0}")]
    Config(String),

    #[error("artifact spill error: {0}")]
    Runner(#[from] handler_runner::RunnerError),
}

pub type McpResult<T> = Result<T, McpError>;
