use std::time::Duration;

use async_trait::async_trait;
use handler_core::{is_loopback_url, JudgeSource, Verdict};
use reqwest::Client;
use serde_json::{json, Value};

use crate::error::{JudgeError, JudgeResult};
use crate::offline_judge::map_jev_decision_to_verdict;
use crate::types::{ChainJudgeBackend, JevChoice, JevDecision, JudgeEngine, JudgeRequest};

/// Online (or local System-1) TypeSafe Jev discriminative arbiter (`https://api.typesafe.ai/v1/systemone`).
#[derive(Debug, Clone)]
pub struct TypeSafeJevJudge {
    http: Client,
    name: String,
    api_url: String,
    model: String,
    api_key: String,
    enabled: bool,
    online: bool,
    use_legacy_source_tag: bool,
    confirm_threshold: f32,
    verify_threshold: f32,
}

impl TypeSafeJevJudge {
    /// v0.1-compatible constructor (preserves `JudgeSource::TypeSafeJev`).
    pub fn new(
        api_url: impl Into<String>,
        api_key: impl Into<String>,
        enabled: bool,
        confirm_threshold: f32,
        verify_threshold: f32,
        timeout_secs: u64,
    ) -> JudgeResult<Self> {
        let api_url = api_url.into();
        let http = Client::builder()
            .timeout(Duration::from_secs(timeout_secs.max(1)))
            .build()?;
        let online = !is_loopback_url(&api_url);
        Ok(Self {
            http,
            name: "typesafe_jev".to_string(),
            api_url,
            model: "jev-latest".to_string(),
            api_key: api_key.into(),
            enabled,
            online,
            use_legacy_source_tag: true,
            confirm_threshold,
            verify_threshold,
        })
    }

    /// v0.2 constructor targeting an explicit System-1 model (emits `JudgeSource::OnlineTypeSafeJev`).
    #[allow(clippy::too_many_arguments)]
    pub fn with_model(
        name: impl Into<String>,
        api_url: impl Into<String>,
        model: impl Into<String>,
        api_key: impl Into<String>,
        enabled: bool,
        confirm_threshold: f32,
        verify_threshold: f32,
        timeout_secs: u64,
    ) -> JudgeResult<Self> {
        let mut inner = Self::new(
            api_url,
            api_key,
            enabled,
            confirm_threshold,
            verify_threshold,
            timeout_secs,
        )?;
        inner.name = name.into();
        inner.model = model.into();
        inner.use_legacy_source_tag = false;
        Ok(inner)
    }

    pub fn with_online(mut self, online: bool) -> Self {
        self.online = online;
        self
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn model_name(&self) -> &str {
        &self.model
    }

    pub async fn evaluate_raw_decision(&self, req: &JudgeRequest) -> JudgeResult<JevDecision> {
        if !self.enabled {
            return Err(JudgeError::OfflineBlocked);
        }

        let payload = build_system_one_payload(&self.model, req);
        let mut http_req = self.http.post(&self.api_url).json(&payload);
        if !self.api_key.trim().is_empty() && self.api_key.trim() != "local-no-key" {
            http_req = http_req.bearer_auth(self.api_key.trim());
        }

        let resp = http_req.send().await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            return Err(JudgeError::ApiError {
                status: status.as_u16(),
                body,
            });
        }

        parse_system_one_or_direct_decision(&body)
    }

    fn source_tag(&self) -> JudgeSource {
        if self.use_legacy_source_tag {
            JudgeSource::TypeSafeJev
        } else if self.online {
            JudgeSource::OnlineTypeSafeJev {
                model: self.model.clone(),
            }
        } else {
            JudgeSource::LocalModel {
                backend: "local_system_one".to_string(),
                model: self.model.clone(),
            }
        }
    }
}

/// Builds a TypeSafe System One `/v1/systemone` request payload evaluating `noul`, `score`, and `choice` in parallel.
pub fn build_system_one_payload(model: &str, req: &JudgeRequest) -> Value {
    json!({
        "model": model,
        "state": req,
        "questions": {
            "is_valid": {
                "type": "noul",
                "instructions": "Does the recorded evidence concretely satisfy all 3 quality gates (actual executed request/command, Baseline-vs-Attack differential response proof, and counterfactual exclusion of WAF/generic-500 noise) rather than speculation?"
            },
            "severity_score": {
                "type": "score",
                "instructions": "Rate the security severity demonstrated strictly by reproducible proof (distinguish passive error/version leaks from verified exploitation or chained impact).",
                "criteria": [
                    "0: Unconfirmed noise, missing baseline comparison, or WAF block.",
                    "1: Informational disclosure only (error trace, framework/version hint) without exploit.",
                    "2: Low or moderate confirmed impact (user enumeration, CORS/header issue, partial chain link).",
                    "3: High severity confirmed with diff proof (auth bypass, SQLi/IDOR data leak, SSRF, sensitive exposure).",
                    "4: Critical severity (verified RCE, full admin/account takeover, chained escalation, confirmed flag capture)."
                ]
            },
            "next_action": {
                "type": "choice",
                "instructions": "Which verification action should Handler take next based on evidence closure and chain potential?",
                "criteria": {
                    "confirm": "Evidence concretely proves the hypothesis with reproducible Baseline-vs-Attack diff and artifact proof.",
                    "probe_again": "Promising hint or incomplete diff; run a targeted differential or counterfactual falsification probe.",
                    "reject": "Evidence disproves the hypothesis, lacks differential proof, or reflects generic error noise."
                }
            }
        }
    })
}

/// Parses either a native TypeSafe System One response (`{"answers": ...}`) or a direct `JevDecision` JSON.
pub fn parse_system_one_or_direct_decision(body: &str) -> JudgeResult<JevDecision> {
    let value: Value = serde_json::from_str(body)?;
    if let Some(answers) = value.get("answers").and_then(|v| v.as_object()) {
        let noul = answers
            .get("is_valid")
            .and_then(|v| v.get("noul"))
            .and_then(|v| v.as_f64())
            .ok_or_else(|| {
                JudgeError::InvalidDecision(
                    "TypeSafe SystemOne response missing answers.is_valid.noul".to_string(),
                )
            })? as f32;

        let raw_score = answers
            .get("severity_score")
            .and_then(|v| v.get("score"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        // System One rubric has 5 levels (0..4); normalize to Handler's 0..10 severity scale.
        let score = if raw_score <= 4.0 {
            (raw_score * 2.5).clamp(0.0, 10.0)
        } else {
            raw_score.clamp(0.0, 10.0)
        };

        let choice_str = answers
            .get("next_action")
            .and_then(|v| v.get("choice"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                JudgeError::InvalidDecision(
                    "TypeSafe SystemOne response missing answers.next_action.choice".to_string(),
                )
            })?;

        let choice = match choice_str {
            "confirm" => JevChoice::Confirm,
            "probe_again" => JevChoice::ProbeAgain,
            "reject" => JevChoice::Reject,
            other => {
                return Err(JudgeError::InvalidDecision(format!(
                    "unexpected SystemOne next_action.choice '{other}'"
                )));
            }
        };

        let reason = value
            .get("reason")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                format!("TypeSafe SystemOne ({choice_str}, noul={noul:.2}, score={score:.1})")
            });

        let next_probe_hint = value
            .get("next_probe_hint")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                if choice == JevChoice::ProbeAgain {
                    "Run targeted differential probe to confirm SystemOne signal".to_string()
                } else {
                    String::new()
                }
            });

        return Ok(JevDecision {
            noul,
            score,
            choice,
            next_probe_hint,
            reason,
            evidence_quotes: Vec::new(),
        });
    }

    let direct: JevDecision = serde_json::from_value(value)?;
    Ok(direct)
}

#[async_trait]
impl ChainJudgeBackend for TypeSafeJevJudge {
    fn name(&self) -> &str {
        &self.name
    }

    fn is_online(&self) -> bool {
        self.online
    }

    async fn evaluate_decision(&self, req: &JudgeRequest) -> JudgeResult<(JevDecision, JudgeSource)> {
        let decision = self.evaluate_raw_decision(req).await?;
        Ok((decision, self.source_tag()))
    }
}

#[async_trait]
impl JudgeEngine for TypeSafeJevJudge {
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
