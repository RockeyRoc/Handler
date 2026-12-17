use async_trait::async_trait;
use handler_core::{PolicyGradedVerdict, ScoringPolicy, Verdict};

use crate::error::JudgeResult;
use crate::hard_gate::HardGateValidator;
use crate::offline_judge::map_jev_decision_to_verdict;
use crate::policy_grader::{
    enforce_l4_and_grade_verdict, sanitize_judge_request_l1, CompositePolicyJudgeOutcome,
    PolicyEvaluationContext,
};
use crate::types::{
    ChainJudgeBackend, CompositeJudgeOutcome, FallbackAttempt, HardGateOutcome, JudgeEngine,
    JudgeRequest,
};

/// 3-mode pluggable JEV arbiter router (`HardGate` -> `OnlineTypeSafeJev` | `OnlineGeneralLlm` | `LocalModel`)
/// with automatic chain fallback, offline/privacy egress guard, high-severity double-sign confirmation,
/// and v0.6.8 `ScoringPolicy` + L4 anti-honeypot baseline differential enforcement.
pub struct CompositeJudgeRouter {
    hard_gate: HardGateValidator,
    hard_gate_first: bool,
    confirm_threshold: f32,
    verify_threshold: f32,
    double_sign_high_severity: bool,
    high_severity_score_threshold: f32,
    offline_mode: bool,
    privacy_locked: bool,
    scoring_policy: Option<ScoringPolicy>,
    backends: Vec<Box<dyn ChainJudgeBackend>>,
}

impl CompositeJudgeRouter {
    pub fn new(hard_gate_first: bool, confirm_threshold: f32, verify_threshold: f32) -> Self {
        Self {
            hard_gate: HardGateValidator,
            hard_gate_first,
            confirm_threshold,
            verify_threshold,
            double_sign_high_severity: false,
            high_severity_score_threshold: 7.0,
            offline_mode: false,
            privacy_locked: false,
            scoring_policy: None,
            backends: Vec::new(),
        }
    }

    pub fn with_scoring_policy(mut self, policy: ScoringPolicy) -> Self {
        self.scoring_policy = Some(policy);
        self
    }

    pub fn with_offline_mode(mut self, offline: bool) -> Self {
        self.offline_mode = offline;
        self
    }

    pub fn with_privacy_locked(mut self, locked: bool) -> Self {
        self.privacy_locked = locked;
        self
    }

    pub fn with_double_sign(mut self, enabled: bool, high_severity_score_threshold: f32) -> Self {
        self.double_sign_high_severity = enabled;
        self.high_severity_score_threshold = high_severity_score_threshold;
        self
    }

    pub fn add_backend(mut self, backend: Box<dyn ChainJudgeBackend>) -> Self {
        self.backends.push(backend);
        self
    }

    pub fn push_backend(&mut self, backend: Box<dyn ChainJudgeBackend>) {
        self.backends.push(backend);
    }

    /// Evaluates a request through HardGate and the ordered backend chain, returning rich telemetry.
    pub async fn evaluate_detailed(&self, req: JudgeRequest) -> JudgeResult<CompositeJudgeOutcome> {
        if self.hard_gate_first {
            match self.hard_gate.evaluate_deterministic(&req)? {
                HardGateOutcome::Decided(verdict) => {
                    tracing::info!(
                        status = verdict.status().as_str(),
                        "HardGate short-circuited CompositeJudgeRouter"
                    );
                    return Ok(CompositeJudgeOutcome {
                        verdict,
                        primary_backend: "hard_gate".to_string(),
                        double_signed: false,
                        cosigner_backend: None,
                        fallbacks: Vec::new(),
                    });
                }
                HardGateOutcome::Ambiguous { reason } => {
                    tracing::info!(
                        reason = %reason,
                        "HardGate ambiguous; routing through 3-mode JEV chain"
                    );
                }
            }
        }

        let block_online = self.offline_mode || self.privacy_locked;
        let eligible_indices: Vec<usize> = self
            .backends
            .iter()
            .enumerate()
            .filter_map(|(idx, backend)| {
                if backend.is_online() && block_online {
                    tracing::debug!(
                        backend = backend.name(),
                        offline = self.offline_mode,
                        privacy_locked = self.privacy_locked,
                        "skipping online judge backend under offline/privacy lock"
                    );
                    None
                } else {
                    Some(idx)
                }
            })
            .collect();

        let mut fallbacks = Vec::new();

        for (pos, &idx) in eligible_indices.iter().enumerate() {
            let backend = &self.backends[idx];
            match backend.evaluate_decision(&req).await {
                Ok((decision, source)) => {
                    let candidate = map_jev_decision_to_verdict(
                        &decision,
                        &req.evidence_path,
                        source.clone(),
                        self.confirm_threshold,
                        self.verify_threshold,
                    )?;

                    let needs_double_sign = self.double_sign_high_severity
                        && !self.offline_mode
                        && candidate.is_confirmed()
                        && decision.score >= self.high_severity_score_threshold;

                    if !needs_double_sign {
                        return Ok(CompositeJudgeOutcome {
                            verdict: candidate,
                            primary_backend: backend.name().to_string(),
                            double_signed: false,
                            cosigner_backend: None,
                            fallbacks,
                        });
                    }

                    // High-severity confirmation requires an independent second opinion from a
                    // downstream eligible backend in the chain.
                    let mut cosign_errors = Vec::new();
                    for &next_idx in eligible_indices.iter().skip(pos + 1) {
                        let cosigner = &self.backends[next_idx];
                        match cosigner.evaluate_decision(&req).await {
                            Ok((d2, src2)) => {
                                let v2 = map_jev_decision_to_verdict(
                                    &d2,
                                    &req.evidence_path,
                                    src2.clone(),
                                    self.confirm_threshold,
                                    self.verify_threshold,
                                )?;
                                if v2.is_confirmed() {
                                    let primary_summary = match &candidate {
                                        Verdict::Confirmed { summary, .. } => summary.as_str(),
                                        _ => &decision.reason,
                                    };
                                    let merged = Verdict::Confirmed {
                                        confidence: candidate.confidence().min(v2.confidence()),
                                        source: source.clone(),
                                        summary: format!(
                                            "{primary_summary} [double-signed: {} + {}]",
                                            source.label(),
                                            src2.label()
                                        ),
                                        evidence_path: req.evidence_path.clone(),
                                    };
                                    return Ok(CompositeJudgeOutcome {
                                        verdict: merged,
                                        primary_backend: backend.name().to_string(),
                                        double_signed: true,
                                        cosigner_backend: Some(cosigner.name().to_string()),
                                        fallbacks,
                                    });
                                } else {
                                    let downgraded = Verdict::NeedsVerify {
                                        confidence: ((decision.noul + d2.noul) / 2.0)
                                            .min((self.confirm_threshold - 0.05).max(0.0)),
                                        next_probe_hint: format!(
                                            "High-severity double-sign disagreed ({} confirmed, {} returned {}): {}",
                                            source.label(),
                                            src2.label(),
                                            v2.status().as_str(),
                                            d2.reason
                                        ),
                                    };
                                    return Ok(CompositeJudgeOutcome {
                                        verdict: downgraded,
                                        primary_backend: backend.name().to_string(),
                                        double_signed: false,
                                        cosigner_backend: Some(cosigner.name().to_string()),
                                        fallbacks,
                                    });
                                }
                            }
                            Err(err) => {
                                tracing::warn!(
                                    cosigner = cosigner.name(),
                                    error = %err,
                                    "double-sign cosigner failed; trying next eligible backend"
                                );
                                cosign_errors.push(format!("{}: {err}", cosigner.name()));
                            }
                        }
                    }

                    // No secondary backend was able to cosign a high-severity finding -> hold in NeedsVerify.
                    let hint = if cosign_errors.is_empty() {
                        "High-severity finding requires double-sign confirmation, but no secondary judge backend was available".to_string()
                    } else {
                        format!(
                            "High-severity finding requires double-sign confirmation, but secondary backends failed ({})",
                            cosign_errors.join("; ")
                        )
                    };
                    let held = Verdict::NeedsVerify {
                        confidence: decision
                            .noul
                            .min((self.confirm_threshold - 0.05).max(self.verify_threshold)),
                        next_probe_hint: hint,
                    };
                    return Ok(CompositeJudgeOutcome {
                        verdict: held,
                        primary_backend: backend.name().to_string(),
                        double_signed: false,
                        cosigner_backend: None,
                        fallbacks,
                    });
                }
                Err(err) => {
                    tracing::warn!(
                        backend = backend.name(),
                        error = %err,
                        "judge backend failed; falling back to next chain entry"
                    );
                    fallbacks.push(FallbackAttempt {
                        backend: backend.name().to_string(),
                        error: err.to_string(),
                    });
                }
            }
        }

        // All backends failed or none were eligible -> safe Zero-Schrödinger degradation.
        let err_summary = if fallbacks.is_empty() {
            "no eligible judge backends configured".to_string()
        } else {
            fallbacks
                .iter()
                .map(|f| format!("{}: {}", f.backend, f.error))
                .collect::<Vec<_>>()
                .join("; ")
        };

        Ok(CompositeJudgeOutcome {
            verdict: Verdict::NeedsVerify {
                confidence: 0.0,
                next_probe_hint: format!(
                    "All judge backends unavailable ({err_summary}); verify manually"
                ),
            },
            primary_backend: "none".to_string(),
            double_signed: false,
            cosigner_backend: None,
            fallbacks,
        })
    }

    /// v0.6.8 policy-aware evaluation: runs L1 threat audit, routes through HardGate + JEV chain,
    /// enforces L4 baseline differential BEFORE `Confirmed` promotion, and grades against `ScoringPolicy`.
    pub async fn evaluate_detailed_with_policy(
        &self,
        req: JudgeRequest,
        ctx: &PolicyEvaluationContext,
    ) -> JudgeResult<CompositePolicyJudgeOutcome> {
        let mut effective_ctx = ctx.clone();
        if effective_ctx.policy.is_none() {
            effective_ctx.policy = self.scoring_policy.clone();
        }
        let (l1_blocks, _) = sanitize_judge_request_l1(&req);
        let l1_threats_detected: usize = l1_blocks
            .iter()
            .map(|(_, rep)| rep.injection_hits.len() + rep.nested_b64_hits.len())
            .sum();

        let hypothesis = req.hypothesis.clone();
        let evidence_preview = req
            .command_evidence
            .as_ref()
            .map(|c| c.output_preview.clone())
            .or_else(|| req.http_diff.as_ref().map(|d| d.attack.body_snippet.clone()))
            .unwrap_or_default();

        let base = self.evaluate_detailed(req).await?;
        let verdict_text = match &base.verdict {
            Verdict::Confirmed { summary, .. } => summary.as_str(),
            Verdict::NeedsVerify { next_probe_hint, .. } => next_probe_hint.as_str(),
            Verdict::Rejected { reason } => reason.as_str(),
        };
        let combined_summary = format!("{verdict_text}\n{evidence_preview}");
        let graded = enforce_l4_and_grade_verdict(
            base.verdict,
            &hypothesis,
            &combined_summary,
            &effective_ctx,
        );

        Ok(CompositePolicyJudgeOutcome {
            graded,
            primary_backend: base.primary_backend,
            double_signed: base.double_signed,
            cosigner_backend: base.cosigner_backend,
            fallbacks: base.fallbacks,
            l1_threats_detected,
        })
    }

    pub async fn evaluate_with_policy(
        &self,
        req: JudgeRequest,
        ctx: &PolicyEvaluationContext,
    ) -> JudgeResult<PolicyGradedVerdict> {
        Ok(self.evaluate_detailed_with_policy(req, ctx).await?.graded)
    }
}

#[async_trait]
impl JudgeEngine for CompositeJudgeRouter {
    async fn evaluate(&self, req: JudgeRequest) -> JudgeResult<Verdict> {
        Ok(self.evaluate_detailed(req).await?.verdict)
    }
}
