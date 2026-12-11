use std::sync::OnceLock;

use handler_core::{JudgeSource, Verdict};
use regex::Regex;

use crate::error::JudgeResult;
use crate::types::{CommandEvidence, HardGateOutcome, HttpDiffEvidence, JudgeRequest};

fn default_flag_regex() -> &'static Regex {
    static FLAG_RE: OnceLock<Regex> = OnceLock::new();
    FLAG_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:flag|ctf)\{[A-Za-z0-9_\-!@#$%^&*+=.?]+\}").unwrap()
    })
}

/// Level-1 deterministic, zero-token verification gate (`design_v0_1.md` §3.2).
#[derive(Debug, Clone, Default)]
pub struct HardGateValidator;

impl HardGateValidator {
    pub fn evaluate_deterministic(&self, req: &JudgeRequest) -> JudgeResult<HardGateOutcome> {
        let has_evidence_path = !req.evidence_path.trim().is_empty();

        if let Some(ref diff) = req.http_diff {
            return Ok(evaluate_http_diff(diff, req, has_evidence_path));
        }

        if let Some(ref cmd) = req.command_evidence {
            return evaluate_command_evidence(cmd, req, has_evidence_path);
        }

        Ok(HardGateOutcome::Ambiguous {
            reason: "no deterministic HTTP diff or command evidence attached".to_string(),
        })
    }
}

fn evaluate_http_diff(
    diff: &HttpDiffEvidence,
    req: &JudgeRequest,
    has_evidence_path: bool,
) -> HardGateOutcome {
    if diff.attack.status_code == 0 {
        return HardGateOutcome::Decided(Verdict::Rejected {
            reason: "attack HTTP probe failed to connect or received status 0".to_string(),
        });
    }

    // Gate 1: Explicit pattern matched in attack response and absent from baseline.
    if diff.attack.regex_matched && !diff.baseline.regex_matched {
        if !has_evidence_path {
            return HardGateOutcome::Ambiguous {
                reason: "attack matched differential regex, but evidence_path is missing"
                    .to_string(),
            };
        }
        return HardGateOutcome::Decided(Verdict::Confirmed {
            confidence: 1.0,
            source: JudgeSource::HardGate,
            summary: format!(
                "HTTP three-gate diff confirmed ({} -> {}, length_delta={}): {}",
                diff.baseline.status_code,
                diff.attack.status_code,
                diff.length_delta,
                req.hypothesis
            ),
            evidence_path: req.evidence_path.clone(),
        });
    }

    // Gate 2: Deterministic time-based delay relative to fast baseline.
    if diff.latency_delta_ms >= 2500.0 && diff.baseline.duration_ms < 1000.0 && !diff.status_changed
    {
        if !has_evidence_path {
            return HardGateOutcome::Ambiguous {
                reason: "time-based HTTP latency delta detected, but evidence_path is missing"
                    .to_string(),
            };
        }
        return HardGateOutcome::Decided(Verdict::Confirmed {
            confidence: 0.95,
            source: JudgeSource::HardGate,
            summary: format!(
                "HTTP time-based differential confirmed (baseline={:.0}ms, delta=+{:.0}ms)",
                diff.baseline.duration_ms, diff.latency_delta_ms
            ),
            evidence_path: req.evidence_path.clone(),
        });
    }

    // Gate 3: Identical baseline and attack response -> clean rejection.
    let same_hash = !diff.baseline.body_sha256.is_empty()
        && diff.baseline.body_sha256 == diff.attack.body_sha256;
    if !diff.status_changed && diff.length_delta == 0 && (same_hash || diff.similarity_ratio >= 0.999)
    {
        return HardGateOutcome::Decided(Verdict::Rejected {
            reason: format!(
                "attack response matches baseline (status={}, len={})",
                diff.attack.status_code, diff.attack.body_len
            ),
        });
    }

    HardGateOutcome::Ambiguous {
        reason: format!(
            "ambiguous HTTP diff (status {}->{}, len_delta={}, sim={:.3}); escalating to JEV",
            diff.baseline.status_code,
            diff.attack.status_code,
            diff.length_delta,
            diff.similarity_ratio
        ),
    }
}

fn evaluate_command_evidence(
    cmd: &CommandEvidence,
    req: &JudgeRequest,
    has_evidence_path: bool,
) -> JudgeResult<HardGateOutcome> {
    if cmd.timed_out {
        return Ok(HardGateOutcome::Ambiguous {
            reason: format!("command '{}' timed out before completion", cmd.command),
        });
    }

    let matched = if let Some(ref pattern) = cmd.expected_regex {
        let re = Regex::new(pattern)?;
        re.is_match(&cmd.output_preview)
    } else {
        default_flag_regex().is_match(&cmd.output_preview)
    };

    if cmd.exit_code == Some(0) && matched {
        if !has_evidence_path {
            return Ok(HardGateOutcome::Ambiguous {
                reason: "command exited 0 and matched expected pattern, but evidence_path is missing"
                    .to_string(),
            });
        }
        return Ok(HardGateOutcome::Decided(Verdict::Confirmed {
            confidence: 1.0,
            source: JudgeSource::HardGate,
            summary: format!(
                "Command '{}' exited 0 and matched verification pattern: {}",
                cmd.command, req.hypothesis
            ),
            evidence_path: req.evidence_path.clone(),
        }));
    }

    if cmd.exit_code.is_some_and(|c| c != 0) && !matched {
        return Ok(HardGateOutcome::Decided(Verdict::Rejected {
            reason: format!(
                "command '{}' failed with exit_code={:?} and no verification pattern matched",
                cmd.command, cmd.exit_code
            ),
        }));
    }

    Ok(HardGateOutcome::Ambiguous {
        reason: format!(
            "command '{}' produced ambiguous outcome (exit_code={:?}, pattern_matched={matched})",
            cmd.command, cmd.exit_code
        ),
    })
}
