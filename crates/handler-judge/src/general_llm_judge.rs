use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use handler_core::{JudgeSource, PolicyGradedVerdict, ScoringPolicy, Verdict};
use handler_llm::{
    parse_json_lenient, ChatCompletionRequest, ChatMessage, LlmClient, PromptAssembler,
    PromptRole, ResponseFormat,
};
use tokio::task::JoinSet;

use crate::error::{JudgeError, JudgeResult};
use crate::offline_judge::map_jev_decision_to_verdict;
use crate::policy_grader::{
    build_sanitized_jev_user_prompt_with_policy, map_jev_decision_to_policy_verdict,
    PolicyEvaluationContext,
};
use crate::types::{ChainJudgeBackend, JevChoice, JevDecision, JudgeEngine, JudgeRequest};

/// Mode 2 online general LLM arbiter (Claude / GPT / Gemini / DeepSeek via `handler-gateway` or direct).
///
/// Defaults to `use_server_json_schema = false` and relies on `parse_json_lenient` (stripping
/// `<think>` blocks and repairing pentest regex backslashes) with high `max_output_tokens`.
pub struct OnlineGeneralLlmJudge {
    name: String,
    provider_label: String,
    clients: Vec<Arc<dyn LlmClient>>,
    assembler: PromptAssembler,
    use_server_json_schema: bool,
    max_output_tokens: u32,
    cross_vote: bool,
    confirm_threshold: f32,
    verify_threshold: f32,
    online: bool,
    scoring_policy: Option<ScoringPolicy>,
}

impl OnlineGeneralLlmJudge {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        name: impl Into<String>,
        provider_label: impl Into<String>,
        clients: Vec<Arc<dyn LlmClient>>,
        prompts_dir: impl Into<PathBuf>,
        use_server_json_schema: bool,
        max_output_tokens: u32,
        cross_vote: bool,
        confirm_threshold: f32,
        verify_threshold: f32,
    ) -> JudgeResult<Self> {
        if clients.is_empty() {
            return Err(JudgeError::InvalidDecision(
                "OnlineGeneralLlmJudge requires at least one LlmClient".to_string(),
            ));
        }
        Ok(Self {
            name: name.into(),
            provider_label: provider_label.into(),
            clients,
            assembler: PromptAssembler::new(prompts_dir),
            use_server_json_schema,
            max_output_tokens: max_output_tokens.max(1024),
            cross_vote,
            confirm_threshold,
            verify_threshold,
            online: true,
            scoring_policy: None,
        })
    }

    pub fn with_online(mut self, online: bool) -> Self {
        self.online = online;
        self
    }

    pub fn with_scoring_policy(mut self, policy: ScoringPolicy) -> Self {
        self.scoring_policy = Some(policy);
        self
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
        let sys_prompt = self.load_system_prompt()?;
        let user_prompt = build_sanitized_jev_user_prompt_with_policy(
            &req,
            effective_ctx.policy.as_ref(),
            effective_ctx.target_asset.as_deref(),
            effective_ctx.baseline_diff.as_ref(),
        )?;
        let (decision, source) = if self.cross_vote && self.clients.len() >= 2 {
            self.evaluate_cross_vote(&sys_prompt, &user_prompt).await?
        } else {
            let client = Arc::clone(&self.clients[0]);
            let (dec, model) = Self::query_client(
                client,
                sys_prompt,
                user_prompt,
                self.use_server_json_schema,
                self.max_output_tokens,
            )
            .await?;
            (
                dec,
                JudgeSource::OnlineGeneralLlm {
                    provider: self.provider_label.clone(),
                    model,
                },
            )
        };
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

    fn load_system_prompt(&self) -> JudgeResult<String> {
        match self.assembler.load_system_prompt(PromptRole::OnlineLlmJudge) {
            Ok(prompt) => Ok(prompt),
            Err(_) => Ok(self.assembler.load_system_prompt(PromptRole::OfflineJev)?),
        }
    }

    async fn query_client(
        client: Arc<dyn LlmClient>,
        sys_prompt: String,
        user_prompt: String,
        use_server_json_schema: bool,
        max_output_tokens: u32,
    ) -> JudgeResult<(JevDecision, String)> {
        let model = client.model_name().to_string();
        let req = ChatCompletionRequest {
            model: model.clone(),
            messages: vec![
                ChatMessage::system(sys_prompt),
                ChatMessage::user(user_prompt),
            ],
            temperature: Some(0.0),
            max_tokens: Some(max_output_tokens),
            response_format: if use_server_json_schema {
                Some(ResponseFormat::json_object())
            } else {
                None
            },
        };

        let resp = client.chat(&req).await?;
        let raw = resp
            .first_content()
            .ok_or(handler_llm::LlmError::EmptyResponse)?;
        let decision: JevDecision = parse_json_lenient(raw)?;
        if decision.noul.is_nan() || !(0.0..=1.0).contains(&decision.noul) {
            return Err(JudgeError::InvalidDecision(format!(
                "model '{model}' returned out-of-range noul {}",
                decision.noul
            )));
        }
        Ok((decision, model))
    }

    async fn evaluate_cross_vote(
        &self,
        sys_prompt: &str,
        user_prompt: &str,
    ) -> JudgeResult<(JevDecision, JudgeSource)> {
        let mut set = JoinSet::new();
        for client in self.clients.iter().take(3) {
            let c = Arc::clone(client);
            let sys = sys_prompt.to_string();
            let usr = user_prompt.to_string();
            let schema = self.use_server_json_schema;
            let max_tok = self.max_output_tokens;
            set.spawn(async move { Self::query_client(c, sys, usr, schema, max_tok).await });
        }

        let mut votes: Vec<(JevDecision, String)> = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        while let Some(res) = set.join_next().await {
            match res {
                Ok(Ok(item)) => votes.push(item),
                Ok(Err(e)) => errors.push(e.to_string()),
                Err(e) => errors.push(format!("voter task panicked: {e}")),
            }
        }

        if votes.is_empty() {
            return Err(JudgeError::InvalidDecision(format!(
                "all cross-vote judges failed: {}",
                errors.join("; ")
            )));
        }

        let mut confirm_votes = Vec::new();
        let mut reject_votes = Vec::new();
        let mut probe_votes = Vec::new();

        for (dec, model) in &votes {
            match dec.choice {
                JevChoice::Confirm => confirm_votes.push((dec, model)),
                JevChoice::Reject => reject_votes.push((dec, model)),
                JevChoice::ProbeAgain => probe_votes.push((dec, model)),
            }
        }

        let total = votes.len();
        let models_summary: Vec<String> = votes.iter().map(|(_, m)| m.clone()).collect();

        if confirm_votes.len() >= 2 {
            let avg_noul = confirm_votes.iter().map(|(d, _)| d.noul).sum::<f32>()
                / confirm_votes.len() as f32;
            let avg_score = confirm_votes.iter().map(|(d, _)| d.score).sum::<f32>()
                / confirm_votes.len() as f32;
            let reasons = confirm_votes
                .iter()
                .map(|(d, m)| format!("{m}: {}", d.reason.trim()))
                .collect::<Vec<_>>()
                .join(" | ");
            let merged_quotes = confirm_votes
                .iter()
                .flat_map(|(d, _)| d.evidence_quotes.clone())
                .collect::<Vec<_>>();
            return Ok((
                JevDecision {
                    noul: avg_noul,
                    score: avg_score,
                    choice: JevChoice::Confirm,
                    next_probe_hint: String::new(),
                    reason: format!(
                        "[cross-vote {}/{} confirm] {}",
                        confirm_votes.len(),
                        total,
                        reasons
                    ),
                    evidence_quotes: merged_quotes,
                },
                JudgeSource::OnlineGeneralLlm {
                    provider: self.provider_label.clone(),
                    model: format!("cross_vote({})", models_summary.join("+")),
                },
            ));
        }

        if reject_votes.len() >= 2 {
            let avg_noul =
                reject_votes.iter().map(|(d, _)| d.noul).sum::<f32>() / reject_votes.len() as f32;
            let avg_score = reject_votes.iter().map(|(d, _)| d.score).sum::<f32>()
                / reject_votes.len() as f32;
            let reasons = reject_votes
                .iter()
                .map(|(d, m)| format!("{m}: {}", d.reason.trim()))
                .collect::<Vec<_>>()
                .join(" | ");
            return Ok((
                JevDecision {
                    noul: avg_noul,
                    score: avg_score,
                    choice: JevChoice::Reject,
                    next_probe_hint: String::new(),
                    reason: format!(
                        "[cross-vote {}/{} reject] {}",
                        reject_votes.len(),
                        total,
                        reasons
                    ),
                    evidence_quotes: Vec::new(),
                },
                JudgeSource::OnlineGeneralLlm {
                    provider: self.provider_label.clone(),
                    model: format!("cross_vote({})", models_summary.join("+")),
                },
            ));
        }

        // Split vote or insufficient consensus -> safely hold as ProbeAgain (NeedsVerify).
        let avg_noul = (votes.iter().map(|(d, _)| d.noul).sum::<f32>() / total as f32)
            .min((self.confirm_threshold - 0.05).max(self.verify_threshold));
        let avg_score = votes.iter().map(|(d, _)| d.score).sum::<f32>() / total as f32;
        let hint = probe_votes
            .first()
            .map(|(d, _)| d.next_probe_hint.trim().to_string())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| {
                format!(
                    "Cross-vote split (confirm={}, reject={}, probe_again={}); run deterministic follow-up probe",
                    confirm_votes.len(),
                    reject_votes.len(),
                    probe_votes.len()
                )
            });

        Ok((
            JevDecision {
                noul: avg_noul,
                score: avg_score,
                choice: JevChoice::ProbeAgain,
                next_probe_hint: hint,
                reason: format!(
                    "[cross-vote split {}/{}/{} across {}]",
                    confirm_votes.len(),
                    probe_votes.len(),
                    reject_votes.len(),
                    models_summary.join(",")
                ),
                evidence_quotes: Vec::new(),
            },
            JudgeSource::OnlineGeneralLlm {
                provider: self.provider_label.clone(),
                model: format!("cross_vote({})", models_summary.join("+")),
            },
        ))
    }
}

#[async_trait]
impl ChainJudgeBackend for OnlineGeneralLlmJudge {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_online(&self) -> bool {
        self.online
    }

    async fn evaluate_decision(&self, req: &JudgeRequest) -> JudgeResult<(JevDecision, JudgeSource)> {
        let sys_prompt = self.load_system_prompt()?;
        let user_prompt = build_sanitized_jev_user_prompt_with_policy(
            req,
            self.scoring_policy.as_ref(),
            None,
            None,
        )?;

        if self.cross_vote && self.clients.len() >= 2 {
            return self.evaluate_cross_vote(&sys_prompt, &user_prompt).await;
        }

        let client = Arc::clone(&self.clients[0]);
        let (decision, model) = Self::query_client(
            client,
            sys_prompt,
            user_prompt,
            self.use_server_json_schema,
            self.max_output_tokens,
        )
        .await?;

        Ok((
            decision,
            JudgeSource::OnlineGeneralLlm {
                provider: self.provider_label.clone(),
                model,
            },
        ))
    }
}

#[async_trait]
impl JudgeEngine for OnlineGeneralLlmJudge {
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
