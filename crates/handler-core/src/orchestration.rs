use serde::{Deserialize, Serialize};

/// Hard cap on Coordinator <-> Worker back-and-forth bounces on the same problem.
pub const MAX_BOUNCE_COUNT: u8 = 3;

/// Top-level 4 execution modes for Handler v0.6.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMode {
    #[serde(alias = "fast")]
    Quick,
    Solo,
    #[serde(alias = "delegate")]
    MasterWorker,
    #[serde(alias = "swarm")]
    Cluster,
}

impl AgentMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Solo => "solo",
            Self::MasterWorker => "delegate",
            Self::Cluster => "cluster",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "quick" | "fast" => Some(Self::Quick),
            "solo" => Some(Self::Solo),
            "master_worker" | "master-worker" | "delegate" => Some(Self::MasterWorker),
            "cluster" | "swarm" | "orca" => Some(Self::Cluster),
            _ => None,
        }
    }
}

/// Structured handback returned by a Worker or Subagent to Coordinator / Orchestrator.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubagentHandback {
    pub worker_id: String,
    pub task_id: String,
    /// `completed` | `partial` | `blocked`
    pub status: String,
    pub summary: String,
    #[serde(default)]
    pub evidence_paths: Vec<String>,
    pub next_step: Option<String>,
    #[serde(default)]
    pub bounce_count: u8,
}

impl SubagentHandback {
    pub fn exceeds_bounce_limit(&self) -> bool {
        self.bounce_count > MAX_BOUNCE_COUNT
    }
}

/// Decision Gate types supported in Cluster/Orca & MasterWorker workflows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateKind {
    DestructiveExploitGate,
    ScopeExpansionGate,
    RunRequiredGate,
    JevEvidenceGate,
}

impl GateKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::DestructiveExploitGate => "destructive_exploit_gate",
            Self::ScopeExpansionGate => "scope_expansion_gate",
            Self::RunRequiredGate => "run_required_gate",
            Self::JevEvidenceGate => "jev_evidence_gate",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "destructive_exploit_gate" | "destructive_exploit" => Some(Self::DestructiveExploitGate),
            "scope_expansion_gate" | "scope_expansion" => Some(Self::ScopeExpansionGate),
            "run_required_gate" | "run_required" => Some(Self::RunRequiredGate),
            "jev_evidence_gate" | "jev_evidence" => Some(Self::JevEvidenceGate),
            _ => None,
        }
    }
}

/// Role of the actor attempting to resolve a Decision Gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateResolver {
    Human,
    Coordinator,
    Supervisor,
    JevVerifier,
    Worker,
}

impl GateResolver {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Coordinator => "coordinator",
            Self::Supervisor => "supervisor",
            Self::JevVerifier => "jev_verifier",
            Self::Worker => "worker",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "human" | "user" => Some(Self::Human),
            "coordinator" => Some(Self::Coordinator),
            "supervisor" => Some(Self::Supervisor),
            "jev_verifier" | "jev" => Some(Self::JevVerifier),
            "worker" => Some(Self::Worker),
            _ => None,
        }
    }

    /// Plain workers are strictly forbidden from self-approving gates.
    pub fn is_authorized_approver(&self) -> bool {
        !matches!(self, Self::Worker)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationRun {
    pub id: String,
    pub session_id: String,
    pub name: String,
    pub mode: String,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationTask {
    pub id: String,
    pub run_id: String,
    pub title: String,
    pub spec: String,
    pub depends_on: Vec<String>,
    pub status: String,
    pub bounce_count: u8,
    pub evidence_path: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationDispatch {
    pub id: String,
    pub task_id: String,
    pub worker_kind: String,
    pub host_id: String,
    pub model_id: Option<String>,
    pub effort: Option<String>,
    pub status: String,
    pub summary: Option<String>,
    pub duration_ms: i64,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationGate {
    pub id: String,
    pub run_id: String,
    pub task_id: Option<String>,
    pub kind: String,
    pub reason: String,
    pub status: String,
    pub resolved_by_kind: Option<String>,
    pub resolved_by_actor: Option<String>,
    pub resolution_note: Option<String>,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestrationMessage {
    pub id: String,
    pub run_id: String,
    pub from_actor: String,
    pub to_actor: String,
    pub kind: String,
    pub subject: String,
    pub body: String,
    pub read_flag: bool,
    pub created_at: i64,
}
