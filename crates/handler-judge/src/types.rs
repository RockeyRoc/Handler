use async_trait::async_trait;
use handler_core::{EvidenceQuote, JudgeSource, Verdict};
use serde::{Deserialize, Serialize};

use crate::error::JudgeResult;

/// Single HTTP probe observation (used for baseline and attack comparison).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HttpObservation {
    pub status_code: u16,
    pub body_len: usize,
    pub duration_ms: f64,
    #[serde(default)]
    pub body_sha256: String,
    #[serde(default)]
    pub body_snippet: String,
    #[serde(default)]
    pub regex_matched: bool,
}

/// Three-gate differential HTTP evidence comparing Baseline vs Attack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HttpDiffEvidence {
    pub baseline: HttpObservation,
    pub attack: HttpObservation,
    pub status_changed: bool,
    pub length_delta: isize,
    pub latency_delta_ms: f64,
    pub similarity_ratio: f64,
    #[serde(default)]
    pub gate_hint: Option<String>,
}

/// Shell or MCP command execution evidence submitted for verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandEvidence {
    pub command: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub output_preview: String,
    #[serde(default)]
    pub expected_regex: Option<String>,
}

/// Verification request submitted to `HardGateValidator` / `JudgeEngine`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JudgeRequest {
    pub hypothesis: String,
    pub success_criteria: String,
    pub evidence_path: String,
    #[serde(default)]
    pub http_diff: Option<HttpDiffEvidence>,
    #[serde(default)]
    pub command_evidence: Option<CommandEvidence>,
}

/// Outcome from the deterministic zero-token Level-1 HardGate.
#[derive(Debug, Clone, PartialEq)]
pub enum HardGateOutcome {
    Decided(Verdict),
    Ambiguous { reason: String },
}

/// Discriminative choice returned by TypeSafe Jev or OfflineLocalJudge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JevChoice {
    Confirm,
    ProbeAgain,
    Reject,
}

/// Isomorphic JEV response schema (`design_v0_1.md` §3.7.3 + `design-v0-6-6.md` §5.3 verbatim quotes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JevDecision {
    pub noul: f32,
    #[serde(default)]
    pub score: f32,
    pub choice: JevChoice,
    #[serde(default)]
    pub next_probe_hint: String,
    pub reason: String,
    /// Post-JEV Rust deterministic verbatim evidence anchors (`design-v0-6-6.md` §5.3).
    #[serde(default)]
    pub evidence_quotes: Vec<EvidenceQuote>,
}

#[async_trait]
pub trait JudgeEngine: Send + Sync {
    async fn evaluate(&self, req: JudgeRequest) -> JudgeResult<Verdict>;
}

/// Individual judge backend participating in a `CompositeJudgeRouter` fallback/double-sign chain.
#[async_trait]
pub trait ChainJudgeBackend: Send + Sync {
    fn name(&self) -> &str;
    fn is_online(&self) -> bool;
    async fn evaluate_decision(&self, req: &JudgeRequest) -> JudgeResult<(JevDecision, JudgeSource)>;
}

/// Recorded fallback failure when a higher-priority judge backend failed or timed out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FallbackAttempt {
    pub backend: String,
    pub error: String,
}

/// Detailed outcome from `CompositeJudgeRouter` including fallback and double-sign telemetry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompositeJudgeOutcome {
    pub verdict: Verdict,
    pub primary_backend: String,
    pub double_signed: bool,
    pub cosigner_backend: Option<String>,
    pub fallbacks: Vec<FallbackAttempt>,
}
