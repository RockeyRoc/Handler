use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::scoring_policy::{BusinessTier, PolicyGradeMatch, PolicySeverity};

/// Source that produced a verification verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgeSource {
    HardGate,
    TypeSafeJev,
    OfflineLocal,
    OnlineTypeSafeJev { model: String },
    OnlineGeneralLlm { provider: String, model: String },
    LocalModel { backend: String, model: String },
}

impl JudgeSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::HardGate => "hard_gate",
            Self::TypeSafeJev => "type_safe_jev",
            Self::OfflineLocal => "offline_local",
            Self::OnlineTypeSafeJev { .. } => "online_type_safe_jev",
            Self::OnlineGeneralLlm { .. } => "online_general_llm",
            Self::LocalModel { .. } => "local_model",
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::HardGate => "hard_gate".to_string(),
            Self::TypeSafeJev => "type_safe_jev".to_string(),
            Self::OfflineLocal => "offline_local".to_string(),
            Self::OnlineTypeSafeJev { model } => format!("online_type_safe_jev({model})"),
            Self::OnlineGeneralLlm { provider, model } => {
                format!("online_general_llm({provider}/{model})")
            }
            Self::LocalModel { backend, model } => format!("local_model({backend}/{model})"),
        }
    }
}

/// Persisted verdict status stored in the SQLite research graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerdictStatus {
    Confirmed,
    NeedsVerify,
    Rejected,
}

impl VerdictStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::NeedsVerify => "needs_verify",
            Self::Rejected => "rejected",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "confirmed" => Some(Self::Confirmed),
            "needs_verify" => Some(Self::NeedsVerify),
            "rejected" => Some(Self::Rejected),
            _ => None,
        }
    }
}

/// Strongly typed verification verdict eliminating ambiguous "Schrödinger" findings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Verdict {
    Confirmed {
        confidence: f32,
        source: JudgeSource,
        summary: String,
        evidence_path: String,
    },
    NeedsVerify {
        confidence: f32,
        next_probe_hint: String,
    },
    Rejected {
        reason: String,
    },
}

impl Verdict {
    pub fn status(&self) -> VerdictStatus {
        match self {
            Self::Confirmed { .. } => VerdictStatus::Confirmed,
            Self::NeedsVerify { .. } => VerdictStatus::NeedsVerify,
            Self::Rejected { .. } => VerdictStatus::Rejected,
        }
    }

    pub fn confidence(&self) -> f32 {
        match self {
            Self::Confirmed { confidence, .. } | Self::NeedsVerify { confidence, .. } => {
                *confidence
            }
            Self::Rejected { .. } => 0.0,
        }
    }

    pub fn is_confirmed(&self) -> bool {
        matches!(self, Self::Confirmed { .. })
    }

    pub fn evidence_path(&self) -> Option<&str> {
        match self {
            Self::Confirmed { evidence_path, .. } => Some(evidence_path.as_str()),
            Self::NeedsVerify { .. } | Self::Rejected { .. } => None,
        }
    }

    /// Validates Zero-Schrödinger invariants on the verdict.
    pub fn validate(&self) -> CoreResult<()> {
        match self {
            Self::Confirmed {
                confidence,
                summary,
                evidence_path,
                ..
            } => {
                if !(0.0..=1.0).contains(confidence) || confidence.is_nan() {
                    return Err(CoreError::InvalidVerdict(format!(
                        "confirmed confidence {confidence} must be within 0.0..=1.0"
                    )));
                }
                if evidence_path.trim().is_empty() {
                    return Err(CoreError::InvalidVerdict(
                        "confirmed verdict requires a non-empty evidence_path".to_string(),
                    ));
                }
                if summary.trim().is_empty() {
                    return Err(CoreError::InvalidVerdict(
                        "confirmed verdict requires a non-empty summary".to_string(),
                    ));
                }
            }
            Self::NeedsVerify {
                confidence,
                next_probe_hint,
            } => {
                if !(0.0..=1.0).contains(confidence) || confidence.is_nan() {
                    return Err(CoreError::InvalidVerdict(format!(
                        "needs_verify confidence {confidence} must be within 0.0..=1.0"
                    )));
                }
                if next_probe_hint.trim().is_empty() {
                    return Err(CoreError::InvalidVerdict(
                        "needs_verify verdict requires a non-empty next_probe_hint".to_string(),
                    ));
                }
            }
            Self::Rejected { reason } => {
                if reason.trim().is_empty() {
                    return Err(CoreError::InvalidVerdict(
                        "rejected verdict requires a non-empty reason".to_string(),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Attaches deterministic `ScoringPolicy` grading and optional L4 baseline diff status
    /// without altering the core `Verdict` enum representation.
    pub fn with_policy_grade(
        self,
        grade: &PolicyGradeMatch,
        baseline_diff_passed: Option<bool>,
    ) -> PolicyGradedVerdict {
        PolicyGradedVerdict {
            verdict: self,
            policy_severity: Some(grade.severity),
            matched_policy_clause: Some(grade.matched_clause.clone()),
            business_tier: grade.business_tier,
            baseline_diff_passed,
        }
    }
}

/// JEV verdict enriched with `policy.json` SRC grading metadata and L4 baseline differential status (`v0.6.8`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PolicyGradedVerdict {
    pub verdict: Verdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_severity: Option<PolicySeverity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_policy_clause: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub business_tier: Option<BusinessTier>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline_diff_passed: Option<bool>,
}

impl PolicyGradedVerdict {
    pub fn is_ignored_by_policy(&self) -> bool {
        self.policy_severity == Some(PolicySeverity::Ignore)
    }

    pub fn is_confirmed_actionable(&self) -> bool {
        self.verdict.is_confirmed()
            && !self.is_ignored_by_policy()
            && self.baseline_diff_passed != Some(false)
    }
}
