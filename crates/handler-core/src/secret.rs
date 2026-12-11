use serde::{Deserialize, Serialize};

/// Logical secret reference stored in `handler.toml` so plaintext cloud API keys never hit disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SecretRef {
    Keyring { name: String },
    EnvVar { name: String },
    None,
    Inline(String),
}

impl SecretRef {
    /// Parses a secret reference string (`secret://...`, `env://...`, `local-no-key`, or literal).
    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed == "local-no-key" {
            return Self::None;
        }
        if let Some(name) = trimmed.strip_prefix("secret://") {
            let clean = name.trim();
            if clean.is_empty() {
                return Self::None;
            }
            return Self::Keyring {
                name: clean.to_string(),
            };
        }
        if let Some(name) = trimmed.strip_prefix("env://") {
            let clean = name.trim();
            if clean.is_empty() {
                return Self::None;
            }
            return Self::EnvVar {
                name: clean.to_string(),
            };
        }
        Self::Inline(trimmed.to_string())
    }

    /// Detects common plaintext cloud API key prefixes to prevent accidental secret commits in `handler.toml`.
    pub fn looks_like_plaintext_cloud_key(raw: &str) -> bool {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("secret://")
            || trimmed.starts_with("env://")
            || trimmed == "local-no-key"
        {
            return false;
        }
        const PREFIXES: &[&str] = &[
            "sk-",
            "sk-ant-",
            "AIza",
            "ghp_",
            "github_pat_",
            "xoxb-",
            "xoxp-",
            "AKIA",
        ];
        PREFIXES.iter().any(|p| trimmed.starts_with(p))
    }
}
