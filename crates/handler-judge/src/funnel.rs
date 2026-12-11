use async_trait::async_trait;
use handler_core::Verdict;

use crate::error::JudgeResult;
use crate::hard_gate::HardGateValidator;
use crate::types::{HardGateOutcome, JudgeEngine, JudgeRequest};

/// Two-stage anti-hallucination funnel: deterministic HardGate first, JEV arbiter on Ambiguous.
pub struct DualCoreJudge {
    hard_gate: HardGateValidator,
    hard_gate_first: bool,
    arbiter: Box<dyn JudgeEngine>,
}

impl DualCoreJudge {
    pub fn new(hard_gate_first: bool, arbiter: Box<dyn JudgeEngine>) -> Self {
        Self {
            hard_gate: HardGateValidator,
            hard_gate_first,
            arbiter,
        }
    }
}

#[async_trait]
impl JudgeEngine for DualCoreJudge {
    async fn evaluate(&self, req: JudgeRequest) -> JudgeResult<Verdict> {
        if self.hard_gate_first {
            match self.hard_gate.evaluate_deterministic(&req)? {
                HardGateOutcome::Decided(verdict) => {
                    tracing::info!(status = verdict.status().as_str(), "HardGate short-circuited verdict");
                    return Ok(verdict);
                }
                HardGateOutcome::Ambiguous { reason } => {
                    tracing::info!(reason = %reason, "HardGate ambiguous; escalating to JEV arbiter");
                }
            }
        }
        self.arbiter.evaluate(req).await
    }
}
