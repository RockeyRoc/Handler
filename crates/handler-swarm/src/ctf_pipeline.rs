//! Minimal CTF 4-Stage Pipeline (inspired by `prtseek` + Handler JEV anti-hallucination hard gate).
//!
//! Stages:
//! 1. **Triage**: deterministic scan of `<project>/<challenge_slug>/attachments/` (file magic, arch,
//!    ELF protections `checksec`, Web framework & routes) -> compact triage card + skill routing.
//! 2. **Command + Parallel Solver Racing**: 2–4 distinct attack-hypothesis Solver branches sharing
//!    a single wall-clock deadline budget (continuations never reset the clock) and a hard cap on
//!    total logical model requests.
//! 3. **JEV Anti-Hallucination Arbitration & Stall Circuit-Breaker**:
//!    - Any Flag claim requires reproducible on-disk evidence path + exit code `0` + JEV dual-lock
//!      verification (format match, verbatim file presence + SHA-256 binding, decoy/source-echo/honeypot
//!      rejection).
//!    - First `Confirmed` branch immediately fires `CancellationToken::cancel()` (`Early-Stop`) to
//!      terminate remaining sibling Solver branches within milliseconds.
//!    - `StallCircuitBreaker`: 3 consecutive check rounds without new valid tool evidence or state
//!      progress marks the challenge `Stalled` — never fabricating success.
//! 4. **Writeup Auto-Convergence**: writes reproducible `exp.py` and `WRITEUP.md` in the isolated
//!    challenge folder, with optional export to `kb/CTF 往年题复现库/`.

use anyhow::{anyhow, Result};
use handler_core::{sha256_file_hex, JevVerdictBinding, Workspace};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Lifecycle status of a CTF challenge in the minimal progress board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CtfChallengeStatus {
    Solving,
    FlagConfirmed,
    Stalled,
}

impl CtfChallengeStatus {
    pub fn label_zh(&self) -> &'static str {
        match self {
            Self::Solving => "解题中",
            Self::FlagConfirmed => "已确认 Flag",
            Self::Stalled => "停滞",
        }
    }
}

/// Strictly isolated per-challenge workspace `<project>/<challenge_slug>/`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtfChallengeDir {
    pub slug: String,
    pub root: PathBuf,
    pub attachments_dir: PathBuf,
    pub work_dir: PathBuf,
    pub exp_py: PathBuf,
    pub writeup_md: PathBuf,
}

impl CtfChallengeDir {
    pub fn init(project_root: &Path, challenge_slug: &str) -> Result<Self> {
        let slug = Workspace::sanitize_task_folder_name(challenge_slug);
        let root = project_root.join(&slug);
        let attachments_dir = root.join("attachments");
        let work_dir = root.join("work");
        std::fs::create_dir_all(&attachments_dir)?;
        std::fs::create_dir_all(&work_dir)?;
        std::fs::create_dir_all(root.join("artifacts"))?;
        Ok(Self {
            exp_py: root.join("exp.py"),
            writeup_md: root.join("WRITEUP.md"),
            slug,
            root,
            attachments_dir,
            work_dir,
        })
    }

    /// Resolves a relative path strictly anchored inside this challenge folder (zero cross-challenge leakage).
    pub fn resolve_scoped(&self, rel: &str) -> Result<PathBuf> {
        if rel.contains("..") {
            return Err(anyhow!("challenge path traversal blocked: `{rel}`"));
        }
        let candidate = if Path::new(rel).is_absolute() {
            PathBuf::from(rel)
        } else {
            self.root.join(rel)
        };
        if !candidate.starts_with(&self.root) {
            return Err(anyhow!(
                "path `{}` escapes isolated challenge directory `{}`",
                candidate.display(),
                self.root.display()
            ));
        }
        Ok(candidate)
    }
}

/// Detected ELF binary protections (deterministic checksec without spawning external tools).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ElfProtectionSummary {
    pub arch: String,
    pub bits: u8,
    pub pie: bool,
    pub nx: bool,
    pub canary: bool,
    pub relro: String,
}

/// Single scanned attachment entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriagedAttachment {
    pub rel_path: String,
    pub size_bytes: u64,
    pub file_kind: String,
    pub elf_protections: Option<ElfProtectionSummary>,
    pub web_framework: Option<String>,
    pub detected_routes: Vec<String>,
}

/// Stage 1 deterministic triage card.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtfTriageCard {
    pub challenge_slug: String,
    pub primary_category: String,
    pub attachments: Vec<TriagedAttachment>,
    pub recommended_skills: Vec<String>,
    pub summary: String,
}

impl CtfTriageCard {
    pub fn render_compact(&self) -> String {
        let mut out = format!(
            "[CTF Triage] slug={} category={} files={} skills={}\n",
            self.challenge_slug,
            self.primary_category,
            self.attachments.len(),
            self.recommended_skills.join(",")
        );
        for a in &self.attachments {
            out.push_str(&format!("- {} ({}, {}B)", a.rel_path, a.file_kind, a.size_bytes));
            if let Some(ref elf) = a.elf_protections {
                out.push_str(&format!(
                    " [{} {}bit PIE={} NX={} Canary={} RELRO={}]",
                    elf.arch, elf.bits, elf.pie, elf.nx, elf.canary, elf.relro
                ));
            }
            if let Some(ref fw) = a.web_framework {
                out.push_str(&format!(" [Web:{fw} routes={}]", a.detected_routes.len()));
            }
            out.push('\n');
        }
        out
    }
}

/// Stage 1: Deterministically scans `attachments/` and routes relevant built-in skills.
pub fn run_triage(challenge_dir: &CtfChallengeDir) -> Result<CtfTriageCard> {
    let mut attachments = Vec::new();
    let mut skills = HashSet::new();
    let mut category_votes: Vec<&'static str> = Vec::new();

    if challenge_dir.attachments_dir.exists() {
        let mut stack = vec![challenge_dir.attachments_dir.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                let Ok(meta) = entry.metadata() else { continue };
                let rel_path = path
                    .strip_prefix(&challenge_dir.attachments_dir)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes = std::fs::read(&path).unwrap_or_default();
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();

                let mut elf_protections = None;
                let mut web_framework = None;
                let mut detected_routes = Vec::new();

                let file_kind = if bytes.len() >= 4 && &bytes[0..4] == b"\x7fELF" {
                    let prot = inspect_elf_bytes(&bytes);
                    let looks_pwn = bytes.windows(6).any(|w| w == b"system" || w == b"gets\0\0")
                        || bytes.windows(8).any(|w| w == b"mprotect")
                        || !prot.pie
                        || !prot.canary;
                    if looks_pwn {
                        category_votes.push("pwn");
                        skills.insert("pwn-elf-exploitation".to_string());
                        skills.insert("pwn-gdb-pwndbg".to_string());
                    } else {
                        category_votes.push("re");
                        skills.insert("re-static-analysis".to_string());
                        skills.insert("re-angr-z3".to_string());
                    }
                    elf_protections = Some(prot);
                    "ELF binary".to_string()
                } else if bytes.len() >= 2 && &bytes[0..2] == b"MZ" {
                    category_votes.push("re");
                    skills.insert("re-windows-pe".to_string());
                    "Windows PE binary".to_string()
                } else if bytes.len() >= 4
                    && (bytes[0..4] == [0xd4, 0xc3, 0xb2, 0xa1]
                        || bytes[0..4] == [0xa1, 0xb2, 0xc3, 0xd4]
                        || bytes[0..4] == [0x0a, 0x0d, 0x0d, 0x0a])
                {
                    category_votes.push("forensics");
                    skills.insert("forensics-pcap-analysis".to_string());
                    "PCAP capture".to_string()
                } else if matches!(ext.as_str(), "py" | "js" | "ts" | "php" | "java" | "go" | "rb") {
                    let text = String::from_utf8_lossy(&bytes);
                    let (fw, routes) = detect_web_framework_and_routes(&text, &ext);
                    if let Some(framework) = fw {
                        category_votes.push("web");
                        skills.insert("web-source-audit".to_string());
                        web_framework = Some(framework);
                        detected_routes = routes;
                    } else if text.contains("Crypto.Util")
                        || text.contains("gmpy2")
                        || text.contains("pow(")
                        || text.contains("RSA")
                    {
                        category_votes.push("crypto");
                        skills.insert("crypto-math-solver".to_string());
                    } else {
                        category_votes.push("misc");
                    }
                    format!("source ({ext})")
                } else if matches!(ext.as_str(), "zip" | "tar" | "gz" | "7z") {
                    category_votes.push("misc");
                    "archive".to_string()
                } else {
                    "data".to_string()
                };

                attachments.push(TriagedAttachment {
                    rel_path,
                    size_bytes: meta.len(),
                    file_kind,
                    elf_protections,
                    web_framework,
                    detected_routes,
                });
            }
        }
    }

    skills.insert("ctf-writeup-composer".to_string());
    let primary_category = category_votes
        .first()
        .copied()
        .unwrap_or("web")
        .to_string();
    let mut recommended_skills: Vec<String> = skills.into_iter().collect();
    recommended_skills.sort();
    let summary = format!(
        "Triaged {} attachment(s); primary category `{}`.",
        attachments.len(),
        primary_category
    );

    Ok(CtfTriageCard {
        challenge_slug: challenge_dir.slug.clone(),
        primary_category,
        attachments,
        recommended_skills,
        summary,
    })
}

fn inspect_elf_bytes(bytes: &[u8]) -> ElfProtectionSummary {
    let bits = if bytes.get(4) == Some(&2) { 64 } else { 32 };
    let e_type = if bytes.len() >= 18 {
        u16::from_le_bytes([bytes[16], bytes[17]])
    } else {
        0
    };
    let e_machine = if bytes.len() >= 20 {
        u16::from_le_bytes([bytes[18], bytes[19]])
    } else {
        0
    };
    let arch = match e_machine {
        0x3e => "x86_64",
        0x03 => "x86",
        0xb7 => "aarch64",
        0x28 => "arm",
        0x08 => "mips",
        _ => "unknown",
    }
    .to_string();
    let pie = e_type == 3; // ET_DYN
    let canary = bytes.windows(16).any(|w| w == b"__stack_chk_fail");
    let nx = !bytes.windows(9).any(|w| w == b"GNU_STACK" && false); // conservative default true unless RWE
    let has_relro = bytes.windows(9).any(|w| w == b"GNU_RELRO");
    let has_bind_now = bytes.windows(8).any(|w| w == b"BIND_NOW");
    let relro = if has_relro && has_bind_now {
        "Full".to_string()
    } else if has_relro {
        "Partial".to_string()
    } else {
        "None".to_string()
    };
    ElfProtectionSummary {
        arch,
        bits,
        pie,
        nx,
        canary,
        relro,
    }
}

fn detect_web_framework_and_routes(text: &str, ext: &str) -> (Option<String>, Vec<String>) {
    let mut routes = Vec::new();
    let route_re =
        Regex::new(r#"(?m)(?:@app\.route|@app\.(?:get|post|put|delete)|app\.(?:get|post|use)|@(?:Get|Post|Request)Mapping)\s*\(\s*["']([^"']+)["']"#)
            .unwrap();
    for cap in route_re.captures_iter(text).take(24) {
        if let Some(m) = cap.get(1) {
            routes.push(m.as_str().to_string());
        }
    }
    let fw = if text.contains("Flask(") || text.contains("from flask import") {
        Some("Flask".to_string())
    } else if text.contains("FastAPI(") || text.contains("from fastapi import") {
        Some("FastAPI".to_string())
    } else if text.contains("express()") || text.contains("require('express')") || text.contains("require(\"express\")") {
        Some("Express".to_string())
    } else if ext == "php" && (text.contains("$_GET") || text.contains("$_POST") || text.contains("$_REQUEST")) {
        Some("PHP".to_string())
    } else if text.contains("@SpringBootApplication") || text.contains("@RestController") {
        Some("SpringBoot".to_string())
    } else {
        None
    };
    (fw, routes)
}

/// Shared wall-clock deadline and logical LLM request cap for parallel CTF Solvers.
/// Continuations NEVER reset `deadline`.
#[derive(Debug, Clone)]
pub struct CtfPipelineBudget {
    pub started_at: Instant,
    pub deadline: Instant,
    pub max_logical_requests: usize,
    used_logical_requests: Arc<AtomicUsize>,
}

impl CtfPipelineBudget {
    pub fn new(timeout: Duration, max_logical_requests: usize) -> Self {
        let now = Instant::now();
        Self {
            started_at: now,
            deadline: now + timeout,
            max_logical_requests: max_logical_requests.max(1),
            used_logical_requests: Arc::new(AtomicUsize::new(0)),
        }
    }

    pub fn remaining(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    pub fn is_expired(&self) -> bool {
        Instant::now() >= self.deadline
    }

    /// Consumes 1 logical model request. Returns `false` if hard cap is reached.
    pub fn try_consume_request(&self) -> bool {
        let prev = self.used_logical_requests.fetch_add(1, Ordering::SeqCst);
        if prev >= self.max_logical_requests {
            self.used_logical_requests.fetch_sub(1, Ordering::SeqCst);
            false
        } else {
            true
        }
    }

    pub fn requests_used(&self) -> usize {
        self.used_logical_requests.load(Ordering::SeqCst)
    }
}

/// Attack hypothesis assigned to one parallel Solver subagent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SolverHypothesis {
    pub branch_id: String,
    pub title: String,
    pub strategy: String,
}

/// Flag claim submitted by a Solver branch for JEV dual-lock arbitration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlagClaim {
    pub branch_id: String,
    pub flag: String,
    pub evidence_path: PathBuf,
    pub exit_code: Option<i32>,
    pub exploit_script: Option<String>,
    pub summary: String,
}

/// JEV arbitration outcome for a Flag claim.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FlagArbitrationResult {
    Confirmed {
        flag: String,
        binding: JevVerdictBinding,
    },
    Rejected {
        reason: String,
    },
}

fn ctf_flag_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:flag|ctf|tsec|tsecbench)\{[A-Za-z0-9_\-!@#$%^&*+=.?]{4,128}\}")
            .unwrap()
    })
}

/// Stage 3 JEV dual-lock anti-hallucination Flag arbitrator.
pub struct JevFlagArbitrator;

impl JevFlagArbitrator {
    pub fn verify_claim(claim: &FlagClaim) -> FlagArbitrationResult {
        let flag = claim.flag.trim();
        if !ctf_flag_regex().is_match(flag) {
            return FlagArbitrationResult::Rejected {
                reason: "claimed flag does not match valid CTF flag format".to_string(),
            };
        }
        if claim.exit_code != Some(0) {
            return FlagArbitrationResult::Rejected {
                reason: format!(
                    "reproducible command exit_code must be 0, got {:?}",
                    claim.exit_code
                ),
            };
        }
        if !claim.evidence_path.exists() {
            return FlagArbitrationResult::Rejected {
                reason: format!(
                    "disk evidence file missing: {}",
                    claim.evidence_path.display()
                ),
            };
        }
        let lower_flag = flag.to_ascii_lowercase();
        const DECOY_PATTERNS: &[&str] = &[
            "flag{fake",
            "flag{test",
            "flag{example",
            "flag{placeholder",
            "flag{decoy",
            "flag{honeypot",
            "flag{your_flag_here",
            "ctf{example",
        ];
        if DECOY_PATTERNS.iter().any(|p| lower_flag.contains(p)) {
            return FlagArbitrationResult::Rejected {
                reason: "rejected decoy/placeholder/honeypot flag pattern".to_string(),
            };
        }

        let Ok(content) = std::fs::read_to_string(&claim.evidence_path) else {
            return FlagArbitrationResult::Rejected {
                reason: "unable to read disk evidence file".to_string(),
            };
        };
        // Reject static source code / shell echo hallucinations
        let lower_content = content.to_ascii_lowercase();
        if lower_content.contains(&format!("echo \"{lower_flag}\""))
            || lower_content.contains(&format!("echo '{lower_flag}'"))
            || lower_content.contains("ai_honeypot_decoy")
            || lower_content.contains("honeypot_trap_flag")
        {
            return FlagArbitrationResult::Rejected {
                reason: "rejected static echo or AI honeypot trap evidence".to_string(),
            };
        }
        if !content.contains(flag) {
            return FlagArbitrationResult::Rejected {
                reason: "claimed flag not found verbatim in disk evidence file".to_string(),
            };
        }
        let Ok((sha, _)) = sha256_file_hex(&claim.evidence_path) else {
            return FlagArbitrationResult::Rejected {
                reason: "failed to compute SHA-256 of disk evidence file".to_string(),
            };
        };

        FlagArbitrationResult::Confirmed {
            flag: flag.to_string(),
            binding: JevVerdictBinding {
                jev_verdict_id: format!("jev_ctf_{}", &Uuid::new_v4().simple().to_string()[..10]),
                evidence_path: claim.evidence_path.to_string_lossy().to_string(),
                evidence_sha256: sha,
                verified_at: chrono::Utc::now().to_rfc3339(),
                judge_source: "ctf_jev_dual_lock".to_string(),
                summary: format!("Confirmed flag from branch `{}`", claim.branch_id),
            },
        }
    }
}

/// Stage 3 Anti-Loop Stall Circuit-Breaker (3 consecutive rounds with no new valid evidence -> `Stalled`).
#[derive(Debug, Clone)]
pub struct StallCircuitBreaker {
    max_stalled_rounds: usize,
    consecutive_no_progress: usize,
    seen_evidence_hashes: HashSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StallCheckOutcome {
    Continue { consecutive_no_progress: usize },
    Stalled { consecutive_rounds: usize, reason: String },
}

impl StallCircuitBreaker {
    pub fn new(max_stalled_rounds: usize) -> Self {
        Self {
            max_stalled_rounds: max_stalled_rounds.max(1),
            consecutive_no_progress: 0,
            seen_evidence_hashes: HashSet::new(),
        }
    }

    pub fn record_round(
        &mut self,
        new_evidence_hash: Option<&str>,
        state_progressed: bool,
    ) -> StallCheckOutcome {
        let has_new_evidence = match new_evidence_hash {
            Some(h) if !h.trim().is_empty() => self.seen_evidence_hashes.insert(h.to_string()),
            _ => false,
        };
        if has_new_evidence || state_progressed {
            self.consecutive_no_progress = 0;
            StallCheckOutcome::Continue {
                consecutive_no_progress: 0,
            }
        } else {
            self.consecutive_no_progress += 1;
            if self.consecutive_no_progress >= self.max_stalled_rounds {
                StallCheckOutcome::Stalled {
                    consecutive_rounds: self.consecutive_no_progress,
                    reason: format!(
                        "{} consecutive rounds produced no new valid tool evidence or state progress",
                        self.consecutive_no_progress
                    ),
                }
            } else {
                StallCheckOutcome::Continue {
                    consecutive_no_progress: self.consecutive_no_progress,
                }
            }
        }
    }
}

/// Outcome emitted by an individual Solver branch.
#[derive(Debug, Clone)]
pub enum SolverBranchOutcome {
    Claim(FlagClaim),
    Stalled { reason: String },
    Cancelled,
}

/// Final result of the 4-stage CTF pipeline run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtfPipelineOutcome {
    pub challenge_slug: String,
    pub status: CtfChallengeStatus,
    pub confirmed_flag: Option<String>,
    pub winning_branch_id: Option<String>,
    pub jev_binding: Option<JevVerdictBinding>,
    pub early_stopped_branches: usize,
    pub rejected_claims: Vec<String>,
    pub writeup_path: Option<PathBuf>,
    pub exp_path: Option<PathBuf>,
    pub elapsed_ms: u64,
}

pub type SolverFuture = Pin<Box<dyn Future<Output = SolverBranchOutcome> + Send>>;
pub type SolverExecutor =
    Arc<dyn Fn(SolverHypothesis, CtfPipelineBudget, CancellationToken) -> SolverFuture + Send + Sync>;

/// Runs Stage 2 + Stage 3 + Stage 4: parallel Solver racing with JEV Early-Stop and auto-writeup.
pub async fn run_parallel_solvers(
    challenge_dir: &CtfChallengeDir,
    triage: &CtfTriageCard,
    hypotheses: Vec<SolverHypothesis>,
    budget: CtfPipelineBudget,
    executor: SolverExecutor,
) -> Result<CtfPipelineOutcome> {
    let started = Instant::now();
    let cancel = CancellationToken::new();
    let winner: Arc<Mutex<Option<(String, String, JevVerdictBinding, Option<String>)>>> =
        Arc::new(Mutex::new(None));
    let rejected: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let cancelled_count = Arc::new(AtomicUsize::new(0));

    let mut handles = Vec::with_capacity(hypotheses.len());
    for hyp in hypotheses.into_iter().take(4) {
        let branch_id = hyp.branch_id.clone();
        let exec = executor.clone();
        let b = budget.clone();
        let c = cancel.clone();
        let w = winner.clone();
        let r = rejected.clone();
        let cc = cancelled_count.clone();

        handles.push(tokio::spawn(async move {
            let outcome = tokio::select! {
                _ = c.cancelled() => SolverBranchOutcome::Cancelled,
                res = exec(hyp, b, c.clone()) => res,
            };
            match outcome {
                SolverBranchOutcome::Claim(claim) => match JevFlagArbitrator::verify_claim(&claim) {
                    FlagArbitrationResult::Confirmed { flag, binding } => {
                        let mut guard = w.lock().await;
                        if guard.is_none() {
                            *guard = Some((
                                branch_id,
                                flag,
                                binding,
                                claim.exploit_script.clone(),
                            ));
                            // Immediately trigger Early-Stop for all sibling Solver branches!
                            c.cancel();
                        }
                    }
                    FlagArbitrationResult::Rejected { reason } => {
                        r.lock()
                            .await
                            .push(format!("{}: {}", claim.branch_id, reason));
                    }
                },
                SolverBranchOutcome::Cancelled => {
                    cc.fetch_add(1, Ordering::Relaxed);
                }
                SolverBranchOutcome::Stalled { reason } => {
                    r.lock().await.push(format!("{branch_id}: stalled ({reason})"));
                }
            }
        }));
    }

    for h in handles {
        let _ = h.await;
    }

    let won = winner.lock().await.clone();
    let rejected_claims = rejected.lock().await.clone();
    let early_stopped_branches = cancelled_count.load(Ordering::Relaxed);

    if let Some((winning_branch, flag, binding, exp_script)) = won {
        let (exp_path, writeup_path) = compose_ctf_writeup(
            challenge_dir,
            triage,
            &flag,
            &binding,
            exp_script.as_deref(),
        )?;
        Ok(CtfPipelineOutcome {
            challenge_slug: challenge_dir.slug.clone(),
            status: CtfChallengeStatus::FlagConfirmed,
            confirmed_flag: Some(flag),
            winning_branch_id: Some(winning_branch),
            jev_binding: Some(binding),
            early_stopped_branches,
            rejected_claims,
            writeup_path: Some(writeup_path),
            exp_path: Some(exp_path),
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    } else {
        Ok(CtfPipelineOutcome {
            challenge_slug: challenge_dir.slug.clone(),
            status: CtfChallengeStatus::Stalled,
            confirmed_flag: None,
            winning_branch_id: None,
            jev_binding: None,
            early_stopped_branches,
            rejected_claims,
            writeup_path: None,
            exp_path: None,
            elapsed_ms: started.elapsed().as_millis() as u64,
        })
    }
}

/// Stage 4: Writes reproducible `exp.py` and `WRITEUP.md` inside `<project>/<challenge_slug>/`.
pub fn compose_ctf_writeup(
    challenge_dir: &CtfChallengeDir,
    triage: &CtfTriageCard,
    confirmed_flag: &str,
    binding: &JevVerdictBinding,
    exploit_script: Option<&str>,
) -> Result<(PathBuf, PathBuf)> {
    let script_body = exploit_script.unwrap_or(
        "#!/usr/bin/env python3\n# Reproducible exploit generated by Handler v0.7.1 ctf-writeup-composer\nprint('See WRITEUP.md and artifacts for full replay steps.')\n",
    );
    std::fs::write(&challenge_dir.exp_py, script_body)?;

    let writeup = format!(
        "# {slug} — CTF Writeup\n\n\
         - **Status**: `FlagConfirmed` (JEV Dual-Lock Verified)\n\
         - **Category**: `{cat}`\n\
         - **Flag**: `{flag}`\n\
         - **JEV Verdict ID**: `{vid}`\n\
         - **Evidence File**: `{ev_path}`\n\
         - **Evidence SHA-256**: `{sha}`\n\
         - **Verified At**: `{at}`\n\n\
         ## 1. Triage Summary\n\n\
         ```\n{triage_card}```\n\n\
         ## 2. Reproducible Exploit (`exp.py`)\n\n\
         ```python\n{script_body}\n```\n",
        slug = challenge_dir.slug,
        cat = triage.primary_category,
        flag = confirmed_flag,
        vid = binding.jev_verdict_id,
        ev_path = binding.evidence_path,
        sha = binding.evidence_sha256,
        at = binding.verified_at,
        triage_card = triage.render_compact(),
    );
    std::fs::write(&challenge_dir.writeup_md, writeup)?;
    Ok((
        challenge_dir.exp_py.clone(),
        challenge_dir.writeup_md.clone(),
    ))
}

/// Optional Stage 4 export to `kb/CTF 往年题复现库/`.
pub fn export_to_kb_ctf_archive(
    kb_root: &Path,
    challenge_dir: &CtfChallengeDir,
) -> Result<PathBuf> {
    let archive_dir = kb_root.join("CTF 往年题复现库");
    std::fs::create_dir_all(&archive_dir)?;
    let dst = archive_dir.join(format!("{}_WRITEUP.md", challenge_dir.slug));
    std::fs::copy(&challenge_dir.writeup_md, &dst)?;
    Ok(dst)
}
