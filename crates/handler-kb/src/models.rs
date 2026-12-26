use serde::{Deserialize, Serialize};

pub const KB_CATEGORIES: &[&str] = &[
    "web-injection",
    "auth-idor",
    "ssrf-cloud",
    "deserialization",
    "upload-xxe",
    "ssti-rce",
    "api-graphql",
    "js-frontend",
    "source-audit",
    "network-pivot",
    "ad-kerberos",
    "k8s-container",
    "mobile-client",
    "binary-reverse",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KbTier {
    Ammo,
    Playbook,
    Negative,
}

impl KbTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ammo => "ammo",
            Self::Playbook => "playbook",
            Self::Negative => "negative",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ammo" | "弹药" => Self::Ammo,
            "negative" | "负面" | "负面情报" => Self::Negative,
            _ => Self::Playbook,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KbEntryType {
    Exp,
    Poc,
    Script,
    Methodology,
    Bypass,
    NegativeIntel,
}

impl KbEntryType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Exp => "exp",
            Self::Poc => "poc",
            Self::Script => "script",
            Self::Methodology => "methodology",
            Self::Bypass => "bypass",
            Self::NegativeIntel => "negative_intel",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "exp" => Self::Exp,
            "poc" => Self::Poc,
            "script" | "脚本" => Self::Script,
            "bypass" | "绕过" => Self::Bypass,
            "negative_intel" | "negative" | "负面情报" => Self::NegativeIntel,
            _ => Self::Methodology,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KbEntry {
    pub id: String,
    pub code: String,
    pub title: String,
    pub tier: KbTier,
    pub category: String,
    pub entry_type: KbEntryType,
    pub source_id: String,
    pub source_name: String,
    pub read_only: bool,
    pub product: String,
    pub cwe_cve: String,
    pub tags: Vec<String>,
    pub summary: String,
    pub body: String,
    pub verified: bool,
    pub verified_note: String,
    pub engagement: String,
    pub asset_target: String,
    pub hit_count: i64,
    pub used_on: Vec<String>,
    pub content_sha256: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KbEntryDraft {
    pub code: Option<String>,
    pub title: String,
    pub tier: Option<KbTier>,
    pub category: String,
    pub entry_type: Option<KbEntryType>,
    pub product: String,
    pub cwe_cve: String,
    pub tags: Vec<String>,
    pub summary: String,
    pub body: String,
    pub verified: bool,
    pub verified_note: String,
    pub engagement: String,
    pub asset_target: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KbListFilter {
    pub query: Option<String>,
    pub category: Option<String>,
    pub entry_type: Option<KbEntryType>,
    pub tier: Option<KbTier>,
    pub source_id: Option<String>,
    pub only_verified: bool,
    pub match_body: bool,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KbPreflightBundle {
    pub query: String,
    pub ammo: Vec<KbEntry>,
    pub playbook: Vec<KbEntry>,
    pub negative: Vec<KbEntry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KbStats {
    pub total: usize,
    pub verified: usize,
    pub total_hits: i64,
    pub negative: usize,
    pub ammo: usize,
    pub playbook: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackfillFindingInput {
    pub code: String,
    pub title: String,
    pub category: String,
    pub product: String,
    pub cwe_cve: String,
    pub summary: String,
    pub body: String,
    pub engagement: String,
    pub asset_target: String,
    pub verified: bool,
    pub verified_note: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackfillOutcome {
    pub persisted: bool,
    pub reason: String,
    pub code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorHit {
    pub code: String,
    pub score: f64,
}

/// Extension hook for future dense embedding retrieval alongside SQLite FTS5/BM25.
pub trait VectorRetriever: Send + Sync {
    fn search(&self, query: &str, limit: usize) -> Vec<VectorHit>;
}
