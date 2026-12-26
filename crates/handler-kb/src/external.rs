use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalKbSourceKind {
    LocalDir,
    Obsidian,
    GitRepo,
    McpSource,
}

impl ExternalKbSourceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LocalDir => "local_dir",
            Self::Obsidian => "obsidian",
            Self::GitRepo => "git_repo",
            Self::McpSource => "mcp_source",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "obsidian" => Self::Obsidian,
            "git_repo" | "git" => Self::GitRepo,
            "mcp_source" | "mcp" => Self::McpSource,
            _ => Self::LocalDir,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalKbSource {
    pub id: String,
    pub name: String,
    pub kind: ExternalKbSourceKind,
    pub location: String,
    pub enabled: bool,
    pub read_only: bool,
    pub bm25_weight: f64,
    pub entry_count: usize,
    pub last_synced_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExternalSyncReport {
    pub source_id: String,
    pub indexed: usize,
    pub skipped_unchanged: usize,
    pub removed: usize,
}
