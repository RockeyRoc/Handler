use std::path::PathBuf;

use thiserror::Error;

pub type BrainResult<T> = Result<T, BrainError>;

#[derive(Debug, Error)]
pub enum BrainError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("SQLite error in brain.db: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("core error: {0}")]
    Core(#[from] handler_core::CoreError),

    #[error("store error: {0}")]
    Store(#[from] handler_store::StoreError),

    #[error("llm error: {0}")]
    Llm(#[from] handler_llm::LlmError),

    #[error("YAML serialization error: {0}")]
    Yaml(#[from] serde_yaml::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("experience card not found: {0}")]
    NotFound(String),

    #[error("brain validation error: {0}")]
    Validation(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("exported skill already exists at {0} (set overwrite=true to replace)")]
    SkillAlreadyExists(PathBuf),
}

impl From<std::io::Error> for BrainError {
    fn from(source: std::io::Error) -> Self {
        Self::Io {
            path: PathBuf::new(),
            source,
        }
    }
}
