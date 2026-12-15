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

fn direct_rce_id_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\buid=\d+\([a-zA-Z0-9_.\-]+\)\s+gid=\d+\([a-zA-Z0-9_.\-]+\)").unwrap()
    })
}

fn direct_passwd_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?m)^root:[x*]:0:0:").unwrap())
}

fn direct_win_system_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\bnt authority\\system\b").unwrap())
}

/// Checks whether command output contains unambiguous, non-source-code deterministic proof
/// matching the hypothesis (e.g., POSIX `uid=0(root) gid=0(root)`, `/etc/passwd`, `NT AUTHORITY\SYSTEM`).
fn matches_direct_exploitation_proof(hypothesis: &str, output: &str) -> Option<&'static str> {
    let hyp = hypothesis.to_ascii_lowercase();
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Guard against matching string literals inside source code or shell echo commands
    let lower_out = trimmed.to_ascii_lowercase();
    let looks_like_code_or_error = lower_out.contains("echo \"uid=")
        || lower_out.contains("echo 'uid=")
        || lower_out.contains("syntaxerror:")
        || lower_out.contains("traceback (most recent call last)");
    if looks_like_code_or_error {
        return None;
    }

    let claims_rce = hyp.contains("rce")
        || hyp.contains("exec")
        || hyp.contains("command")
        || hyp.contains("shell")
        || hyp.contains("root")
        || hyp.contains("代码执行")
        || hyp.contains("命令执行")
        || hyp.contains("提权");
    if claims_rce && direct_rce_id_regex().is_match(trimmed) {
        return Some("POSIX id execution proof (`uid=... gid=...`)");
    }
    if claims_rce && direct_win_system_regex().is_match(trimmed) {
        return Some("Windows SYSTEM execution proof (`NT AUTHORITY\\SYSTEM`)");
    }

    let claims_file_read = hyp.contains("file")
        || hyp.contains("lfi")
        || hyp.contains("passwd")
        || hyp.contains("read")
        || hyp.contains("traversal")
        || hyp.contains("文件读取")
        || hyp.contains("任意文件");
    if claims_file_read && direct_passwd_regex().is_match(trimmed) {
        return Some("POSIX /etc/passwd read proof (`root:x:0:0:`)");
    }

    None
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

    let direct_proof_label = if cmd.expected_regex.is_none() {
        matches_direct_exploitation_proof(&req.hypothesis, &cmd.output_preview)
    } else {
        None
    };

    let matched = if let Some(ref pattern) = cmd.expected_regex {
        let re = Regex::new(pattern)?;
        re.is_match(&cmd.output_preview)
    } else {
        default_flag_regex().is_match(&cmd.output_preview) || direct_proof_label.is_some()
    };

    if cmd.exit_code == Some(0) && matched {
        if !has_evidence_path {
            return Ok(HardGateOutcome::Ambiguous {
                reason: "command exited 0 and matched expected pattern, but evidence_path is missing"
                    .to_string(),
            });
        }
        let summary = if let Some(proof_kind) = direct_proof_label {
            format!(
                "HardGate confirmed direct {proof_kind} via '{}': {}",
                cmd.command, req.hypothesis
            )
        } else {
            format!(
                "Command '{}' exited 0 and matched verification pattern: {}",
                cmd.command, req.hypothesis
            )
        };
        return Ok(HardGateOutcome::Decided(Verdict::Confirmed {
            confidence: if direct_proof_label.is_some() { 0.96 } else { 1.0 },
            source: JudgeSource::HardGate,
            summary,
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
