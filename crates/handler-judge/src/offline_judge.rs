use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use handler_core::{
    JudgeSource, LocalJudgeProtocol, PolicyGradedVerdict, ScoringPolicy, Verdict,
};
use handler_llm::{
    parse_json_lenient, ChatCompletionRequest, ChatMessage, LlmClient, PromptAssembler,
    PromptRole,
};

use crate::error::{JudgeError, JudgeResult};
use crate::policy_grader::{
    build_sanitized_jev_user_prompt_with_policy, map_jev_decision_to_policy_verdict,
    PolicyEvaluationContext,
};
use crate::types::{ChainJudgeBackend, JevChoice, JevDecision, JudgeEngine, JudgeRequest};
use crate::typesafe_jev::TypeSafeJevJudge;

/// Level-2 offline discriminative JEV arbiter powered by local Strata (`prompts/offline_jev.md`).
#[derive(Debug, Clone)]
pub struct OfflineLocalJudge<C: LlmClient> {
    client: C,
    assembler: PromptAssembler,
    confirm_threshold: f32,
    verify_threshold: f32,
    scoring_policy: Option<ScoringPolicy>,
}

impl<C: LlmClient> OfflineLocalJudge<C> {
    pub fn new(
        client: C,
        prompts_dir: impl Into<PathBuf>,
        confirm_threshold: f32,
        verify_threshold: f32,
    ) -> Self {
        Self {
            client,
            assembler: PromptAssembler::new(prompts_dir),
            confirm_threshold,
            verify_threshold,
            scoring_policy: None,
        }
    }

    pub fn with_scoring_policy(mut self, policy: ScoringPolicy) -> Self {
        self.scoring_policy = Some(policy);
        self
    }

    pub async fn evaluate_raw_decision(&self, req: &JudgeRequest) -> JudgeResult<JevDecision> {
        self.evaluate_raw_decision_with_context(req, None).await
    }

    pub async fn evaluate_raw_decision_with_context(
        &self,
        req: &JudgeRequest,
        ctx: Option<&PolicyEvaluationContext>,
    ) -> JudgeResult<JevDecision> {
        let sys_prompt = self.assembler.load_system_prompt(PromptRole::OfflineJev)?;
        let active_policy = ctx
            .and_then(|c| c.policy.as_ref())
            .or(self.scoring_policy.as_ref());
        let user_prompt = build_sanitized_jev_user_prompt_with_policy(
            req,
            active_policy,
            ctx.and_then(|c| c.target_asset.as_deref()),
            ctx.and_then(|c| c.baseline_diff.as_ref()),
        )?;

        let llm_req = ChatCompletionRequest {
            model: self.client.model_name().to_string(),
            messages: vec![
                ChatMessage::system(sys_prompt),
                ChatMessage::user(user_prompt),
            ],
            temperature: Some(0.0),
            max_tokens: Some(self.client.max_output_tokens() as u32),
            response_format: None,
        };

        let resp = self.client.chat(&llm_req).await?;
        let raw = resp
            .first_content()
            .ok_or(handler_llm::LlmError::EmptyResponse)?;
        let decision: JevDecision = parse_json_lenient(raw)?;
        Ok(decision)
    }

    /// Evaluates a request with L1 sanitization, L4 baseline differential check, and `ScoringPolicy` grading.
    pub async fn evaluate_with_policy(
        &self,
        req: JudgeRequest,
        ctx: &PolicyEvaluationContext,
    ) -> JudgeResult<PolicyGradedVerdict> {
        let mut effective_ctx = ctx.clone();
        if effective_ctx.policy.is_none() {
            effective_ctx.policy = self.scoring_policy.clone();
        }
        let decision = self
            .evaluate_raw_decision_with_context(&req, Some(&effective_ctx))
            .await?;
        map_jev_decision_to_policy_verdict(
            &decision,
            &req.hypothesis,
            &req.evidence_path,
            JudgeSource::OfflineLocal,
            self.confirm_threshold,
            self.verify_threshold,
            &effective_ctx,
        )
    }
}

#[async_trait]
impl<C: LlmClient + 'static> ChainJudgeBackend for OfflineLocalJudge<C> {
    fn name(&self) -> &str {
        "offline_local"
    }

    fn is_online(&self) -> bool {
        false
    }

    async fn evaluate_decision(&self, req: &JudgeRequest) -> JudgeResult<(JevDecision, JudgeSource)> {
        let decision = self.evaluate_raw_decision(req).await?;
        Ok((decision, JudgeSource::OfflineLocal))
    }
}

#[async_trait]
impl<C: LlmClient> JudgeEngine for OfflineLocalJudge<C> {
    async fn evaluate(&self, req: JudgeRequest) -> JudgeResult<Verdict> {
        let decision = self.evaluate_raw_decision(&req).await?;

        map_jev_decision_to_verdict(
            &decision,
            &req.evidence_path,
            JudgeSource::OfflineLocal,
            self.confirm_threshold,
            self.verify_threshold,
        )
    }
}

/// Mode 3 local JEV / local Strata arbiter supporting both `OpenAiCompat` and `LocalSystemOne`.
pub struct LocalJudge {
    name: String,
    backend_label: String,
    protocol: LocalJudgeProtocol,
    llm_client: Option<Arc<dyn LlmClient>>,
    system_one: Option<TypeSafeJevJudge>,
    assembler: PromptAssembler,
    max_output_tokens: u32,
    confirm_threshold: f32,
    verify_threshold: f32,
    scoring_policy: Option<ScoringPolicy>,
}

impl LocalJudge {
    #[allow(clippy::too_many_arguments)]
    pub fn open_ai_compat(
        name: impl Into<String>,
        backend_label: impl Into<String>,
        client: Arc<dyn LlmClient>,
        prompts_dir: impl Into<PathBuf>,
        max_output_tokens: u32,
        confirm_threshold: f32,
        verify_threshold: f32,
    ) -> Self {
        Self {
            name: name.into(),
            backend_label: backend_label.into(),
            protocol: LocalJudgeProtocol::OpenAiCompat,
            llm_client: Some(client),
            system_one: None,
            assembler: PromptAssembler::new(prompts_dir),
            max_output_tokens: max_output_tokens.max(1024),
            confirm_threshold,
            verify_threshold,
            scoring_policy: None,
        }
    }

    pub fn local_system_one(
        name: impl Into<String>,
        api_url: impl Into<String>,
        model: impl Into<String>,
        prompts_dir: impl Into<PathBuf>,
        confirm_threshold: f32,
        verify_threshold: f32,
        timeout_secs: u64,
    ) -> JudgeResult<Self> {
        let name_str = name.into();
        let jev = TypeSafeJevJudge::with_model(
            name_str.clone(),
            api_url,
            model,
            "local-no-key",
            true,
            confirm_threshold,
            verify_threshold,
            timeout_secs,
        )?
        .with_online(false);
        Ok(Self {
            name: name_str,
            backend_label: "local_system_one".to_string(),
            protocol: LocalJudgeProtocol::LocalSystemOne,
            llm_client: None,
            system_one: Some(jev),
            assembler: PromptAssembler::new(prompts_dir),
            max_output_tokens: 1024,
            confirm_threshold,
            verify_threshold,
            scoring_policy: None,
        })
    }

    pub fn with_scoring_policy(mut self, policy: ScoringPolicy) -> Self {
        self.scoring_policy = Some(policy);
        self
    }

    pub async fn evaluate_with_policy(
        &self,
        req: JudgeRequest,
        ctx: &PolicyEvaluationContext,
    ) -> JudgeResult<PolicyGradedVerdict> {
        let mut effective_ctx = ctx.clone();
        if effective_ctx.policy.is_none() {
            effective_ctx.policy = self.scoring_policy.clone();
        }
        let (decision, source) = self.evaluate_decision(&req).await?;
        map_jev_decision_to_policy_verdict(
            &decision,
            &req.hypothesis,
            &req.evidence_path,
            source,
            self.confirm_threshold,
            self.verify_threshold,
            &effective_ctx,
        )
    }
}

#[async_trait]
impl ChainJudgeBackend for LocalJudge {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_online(&self) -> bool {
        false
    }

    async fn evaluate_decision(&self, req: &JudgeRequest) -> JudgeResult<(JevDecision, JudgeSource)> {
        match self.protocol {
            LocalJudgeProtocol::OpenAiCompat => {
                let client = self.llm_client.as_ref().ok_or_else(|| {
                    JudgeError::InvalidDecision("LocalJudge missing OpenAiCompat client".to_string())
                })?;
                let sys_prompt = self.assembler.load_system_prompt(PromptRole::OfflineJev)?;
                let user_prompt = build_sanitized_jev_user_prompt_with_policy(
                    req,
                    self.scoring_policy.as_ref(),
                    None,
                    None,
                )?;
                let llm_req = ChatCompletionRequest {
                    model: client.model_name().to_string(),
                    messages: vec![
                        ChatMessage::system(sys_prompt),
                        ChatMessage::user(user_prompt),
                    ],
                    temperature: Some(0.0),
                    max_tokens: Some(self.max_output_tokens),
                    response_format: None,
                };
                let resp = client.chat(&llm_req).await?;
                let raw = resp
                    .first_content()
                    .ok_or(handler_llm::LlmError::EmptyResponse)?;
                let decision: JevDecision = parse_json_lenient(raw)?;
                Ok((
                    decision,
                    JudgeSource::LocalModel {
                        backend: self.backend_label.clone(),
                        model: client.model_name().to_string(),
                    },
                ))
            }
            LocalJudgeProtocol::LocalSystemOne => {
                let jev = self.system_one.as_ref().ok_or_else(|| {
                    JudgeError::InvalidDecision(
                        "LocalJudge missing LocalSystemOne client".to_string(),
                    )
                })?;
                let decision = jev.evaluate_raw_decision(req).await?;
                Ok((
                    decision,
                    JudgeSource::LocalModel {
                        backend: self.backend_label.clone(),
                        model: jev.model_name().to_string(),
                    },
                ))
            }
        }
    }
}

#[async_trait]
impl JudgeEngine for LocalJudge {
    async fn evaluate(&self, req: JudgeRequest) -> JudgeResult<Verdict> {
        let (decision, source) = self.evaluate_decision(&req).await?;
        map_jev_decision_to_verdict(
            &decision,
            &req.evidence_path,
            source,
            self.confirm_threshold,
            self.verify_threshold,
        )
    }
}

/// Pre-JEV anti-indirect-prompt-injection framing (`design-v0-6-6.md` §5.3 + `design-v0-6-8.md` §5):
/// Runs L1 sanitization (zero-width/BiDi/homoglyph stripping + injection/Base64 scanning) and wraps
/// untrusted target HTTP responses / command artifacts inside `<untrusted_target_artifact sha256="...">`.
pub fn build_sanitized_jev_user_prompt(req: &JudgeRequest) -> JudgeResult<String> {
    build_sanitized_jev_user_prompt_with_policy(req, None, None, None)
}

/// Applies Handler's `noul` redline thresholds (`0.85` / `0.40`), Zero-Schrödinger guard,
/// and v0.6.6 Post-JEV Rust deterministic verbatim quote anchor verification.
pub fn map_jev_decision_to_verdict(
    decision: &JevDecision,
    evidence_path: &str,
    source: JudgeSource,
    confirm_threshold: f32,
    verify_threshold: f32,
) -> JudgeResult<Verdict> {
    if decision.noul.is_nan() || !(0.0..=1.0).contains(&decision.noul) {
        return Err(JudgeError::InvalidDecision(format!(
            "noul score {} must be in 0.0..=1.0",
            decision.noul
        )));
    }

    let reason = if decision.reason.trim().is_empty() {
        "JEV evaluation completed".to_string()
    } else {
        decision.reason.trim().to_string()
    };

    if decision.choice == JevChoice::Reject || decision.noul < verify_threshold {
        return Ok(Verdict::Rejected { reason });
    }

    if decision.choice == JevChoice::Confirm && decision.noul >= confirm_threshold {
        if evidence_path.trim().is_empty() {
            return Ok(Verdict::NeedsVerify {
                confidence: decision.noul,
                next_probe_hint:
                    "JEV scored high confidence, but evidence_path is empty; persist raw log first"
                        .to_string(),
            });
        }
        // Post-JEV deterministic Rust verbatim quote verification (`design-v0-6-6.md` §5.3):
        // Whenever the judge supplies `evidence_quotes`, every single excerpt MUST exist verbatim in the
        // SHA-256 locked file; any fabricated quote triggers `JevHallucinationRejected` -> downgrade to NeedsVerify.
        if !decision.evidence_quotes.is_empty() {
            if let Err(hallucination_err) = handler_core::verify_evidence_quotes_verbatim(
                &decision.evidence_quotes,
                evidence_path,
                None,
                true,
            ) {
                return Ok(Verdict::NeedsVerify {
                    confidence: (decision.noul * 0.5).min(verify_threshold),
                    next_probe_hint: hallucination_err,
                });
            }
        }
        return Ok(Verdict::Confirmed {
            confidence: decision.noul,
            source,
            summary: reason,
            evidence_path: evidence_path.to_string(),
        });
    }

    let hint = if decision.next_probe_hint.trim().is_empty() {
        reason
    } else {
        decision.next_probe_hint.trim().to_string()
    };

    Ok(Verdict::NeedsVerify {
        confidence: decision.noul,
        next_probe_hint: hint,
    })
}
