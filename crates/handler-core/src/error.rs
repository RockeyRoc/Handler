use std::path::PathBuf;
use thiserror::Error;

/// Unified error type for `handler-core`.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("invalid project slug '{0}': must be non-empty ASCII alphanumeric, '-', or '_'")]
    InvalidProjectSlug(String),

    #[error("workspace already exists at {0}")]
    WorkspaceAlreadyExists(PathBuf),

    #[error("workspace not found at {0}")]
    WorkspaceNotFound(PathBuf),

    #[error("failed to serialize TOML: {0}")]
    TomlSerialize(#[from] toml::ser::Error),

    #[error("failed to deserialize TOML: {0}")]
    TomlDeserialize(#[from] toml::de::Error),

    #[error("skill markdown is missing YAML frontmatter: {0}")]
    SkillFrontmatterMissing(PathBuf),

    #[error("failed to parse skill frontmatter in {path}: {source}")]
    SkillFrontmatterParse {
        path: PathBuf,
        #[source]
        source: serde_yaml::Error,
    },

    #[error("skill not found: {0}")]
    SkillNotFound(String),

    #[error("duplicate skill name '{name}' found at {first} and {second}")]
    DuplicateSkillName {
        name: String,
        first: PathBuf,
        second: PathBuf,
    },

    #[error("invalid verdict: {0}")]
    InvalidVerdict(String),

    #[error("invalid configuration: {0}")]
    InvalidConfig(String),
}

pub type CoreResult<T> = Result<T, CoreError>;
