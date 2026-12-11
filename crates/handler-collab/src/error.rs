use std::path::PathBuf;

use thiserror::Error;

pub type CollabResult<T> = Result<T, CollabError>;

#[derive(Debug, Error)]
pub enum CollabError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("transport I/O error: {0}")]
    Transport(#[from] std::io::Error),

    #[error("HTTP client error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("store error: {0}")]
    Store(#[from] handler_store::StoreError),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("collaboration room is not active")]
    RoomClosed,

    #[error("unauthorized team invite code or session token")]
    Unauthorized,

    #[error("node '{node_id}' is already claimed by '{holder}'")]
    ClaimConflict { node_id: String, holder: String },

    #[error("artifact not found: {0}")]
    ArtifactNotFound(String),

    #[error("websocket protocol error: {0}")]
    WebSocket(String),

    #[error("invalid collaboration request: {0}")]
    InvalidRequest(String),
}
