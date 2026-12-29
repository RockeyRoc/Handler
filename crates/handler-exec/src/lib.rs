//! `handler-exec` — Versioned ExecutionPlan, OS Isolation Readiness Matrix, Linux `bwrap` TopicJail,
//! Dual-Layer Network Guard, and Controlled Retry ONLY on Structured `SandboxDenied`
//! (`design-v0-9-0.md` M2, T99 & T107).

pub mod external_cli;

pub use external_cli::{ExternalCliAuditReceipt, ExternalCliRequest, ManagedExternalCliRunner};

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use chrono::Utc;
use handler_core::{sha256_hex, tokenize_shell_words, ProjectMode, ScopeGuard};
use handler_policy::PermissionSnapshot;
use serde::{Deserialize, Serialize};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

/// Honest platform isolation level — NEVER mislabels parameter validation as hard OS TopicJail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationLevel {
    HardOsTopicJail,
    CompatLandlockOnly,
    ContainerManaged,
    /// Explicitly surfaced when no real OS sandbox backend is operational on this host.
    Unisolated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationBackend {
    LinuxBwrap,
    LinuxLandlockCompat,
    WindowsAppContainer,
    MacosSeatbelt,
    DockerContainer,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformReadiness {
    pub os: String,
    pub backend: IsolationBackend,
    pub isolation_level: IsolationLevel,
    pub network_namespace_supported: bool,
    pub detail: String,
}

/// Probes real host OS isolation readiness (`bwrap` namespace test on Linux; honest matrix elsewhere).
pub fn probe_platform_isolation() -> PlatformReadiness {
    #[cfg(target_os = "linux")]
    {
        let probe = std::process::Command::new("bwrap")
            .args([
                "--ro-bind", "/usr", "/usr",
                "--ro-bind", "/bin", "/bin",
                "--ro-bind", "/lib", "/lib",
                "--tmpfs", "/tmp",
                "--die-with-parent",
                "/bin/true",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output();
        match probe {
            Ok(out) if out.status.success() => {
                let net_ok = std::process::Command::new("bwrap")
                    .args([
                        "--ro-bind", "/usr", "/usr",
                        "--ro-bind", "/bin", "/bin",
                        "--ro-bind", "/lib", "/lib",
                        "--tmpfs", "/tmp",
                        "--unshare-net",
                        "--die-with-parent",
                        "/bin/true",
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                return PlatformReadiness {
                    os: "linux".into(),
                    backend: IsolationBackend::LinuxBwrap,
                    isolation_level: IsolationLevel::HardOsTopicJail,
                    network_namespace_supported: net_ok,
                    detail: "bwrap user namespace operational".into(),
                };
            }
            Ok(out) => {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return PlatformReadiness {
                    os: "linux".into(),
                    backend: IsolationBackend::None,
                    isolation_level: IsolationLevel::Unisolated,
                    network_namespace_supported: false,
                    detail: format!("bwrap unavailable on this kernel/container: {stderr}"),
                };
            }
            Err(e) => {
                return PlatformReadiness {
                    os: "linux".into(),
                    backend: IsolationBackend::None,
                    isolation_level: IsolationLevel::Unisolated,
                    network_namespace_supported: false,
                    detail: format!("bwrap binary missing or unreadable: {e}"),
                };
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        PlatformReadiness {
            os: "windows".into(),
            backend: IsolationBackend::None,
            isolation_level: IsolationLevel::Unisolated,
            network_namespace_supported: false,
            detail: "Windows AppContainer/ACL sandbox not configured; parameter guard only (Unisolated)".into(),
        }
    }
    #[cfg(target_os = "macos")]
    {
        PlatformReadiness {
            os: "macos".into(),
            backend: IsolationBackend::MacosSeatbelt,
            isolation_level: IsolationLevel::Unisolated,
            network_namespace_supported: false,
            detail: "macOS Seatbelt profile not validated in current probe (Unisolated)".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopicBoundary {
    pub workspace_root: PathBuf,
    pub topic_id: String,
    /// Read-only attachments directory for the active topic.
    pub attachments_ro_dir: PathBuf,
    /// Writable directory for the active topic (or `work/lane_<lane_id>` for a subagent lane).
    pub writable_dir: PathBuf,
    /// Optional explicit lane identifier restricting writes strictly to `work/lane_<lane_id>/`.
    pub lane_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SandboxRequest {
    pub require_hard_isolation: bool,
    pub allow_unisolated_fallback: bool,
    pub topic_boundary: TopicBoundary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkRequest {
    pub allow_egress: bool,
    pub allowed_targets: Vec<String>,
    pub requested_urls: Vec<String>,
}

/// Versioned, immutable execution plan (`design-v0-9-0.md` M2.1).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionPlan {
    pub call_id: String,
    pub attempt_id: String,
    pub argv: Vec<String>,
    pub canonical_args_digest: String,
    pub workspace_id: String,
    pub policy_revision: u64,
    pub permission_snapshot: PermissionSnapshot,
    pub sandbox: SandboxRequest,
    pub network: NetworkRequest,
    pub timeout_ms: u64,
}

impl ExecutionPlan {
    pub fn compute_digest(argv: &[String], boundary: &TopicBoundary, policy_revision: u64) -> String {
        let payload = serde_json::json!({
            "argv": argv,
            "topic": boundary.topic_id,
            "writable": boundary.writable_dir,
            "rev": policy_revision,
        });
        sha256_hex(serde_json::to_vec(&payload).unwrap_or_default().as_slice())
    }
}

/// Structured execution outcome strictly distinguishing `SandboxDenied` from business exit,
/// parameter violation, network denial, timeout, cancellation, and backend unavailability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecOutcomeKind {
    Succeeded,
    BusinessFailed,
    SandboxDenied,
    BoundaryViolationDenied,
    NetworkDenied,
    BackendUnavailable,
    TimedOut,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttemptEvidence {
    pub call_id: String,
    pub attempt_id: String,
    pub executor_backend: IsolationBackend,
    pub isolation_level: IsolationLevel,
    pub outcome: ExecOutcomeKind,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub raw_output_hash: String,
    pub denial_reason: Option<String>,
    pub non_escalatable_redline: bool,
    /// True ONLY when execution actually launched a subprocess (0 execution on pre-launch denial!).
    pub process_spawned: bool,
    pub cleaned_up: bool,
    pub elapsed_ms: u64,
    pub timestamp: String,
}

/// Retry decision produced after Attempt 1 (`design-v0-9-0.md` M2.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RetryDecision {
    NotNeeded,
    ForbiddenNonSandboxError { reason: String },
    ForbiddenImmutableRedline { reason: String },
    RequiresScopedApproval { next_attempt_id: String, reason: String },
}

/// Evaluates whether a failed attempt may request a controlled retry.
/// ONLY structured `SandboxDenied` WITHOUT an immutable redline may enter the approval gate.
pub fn evaluate_controlled_retry(first: &AttemptEvidence) -> RetryDecision {
    if first.outcome == ExecOutcomeKind::Succeeded {
        return RetryDecision::NotNeeded;
    }
    if first.non_escalatable_redline {
        return RetryDecision::ForbiddenImmutableRedline {
            reason: first
                .denial_reason
                .clone()
                .unwrap_or_else(|| "immutable_topic_or_credential_redline".into()),
        };
    }
    if first.outcome != ExecOutcomeKind::SandboxDenied {
        return RetryDecision::ForbiddenNonSandboxError {
            reason: format!(
                "retry_forbidden_for_outcome:{:?} (only structured SandboxDenied may retry)",
                first.outcome
            ),
        };
    }
    RetryDecision::RequiresScopedApproval {
        next_attempt_id: format!("{}:retry_2", first.call_id),
        reason: first
            .denial_reason
            .clone()
            .unwrap_or_else(|| "structured_sandbox_denied".into()),
    }
}

/// Builds a concrete Linux `bwrap` command line enforcing read-only attachments,
/// scoped writable work/lane directory, and optional `--unshare-net`.
pub fn build_linux_bwrap_argv(plan: &ExecutionPlan) -> Vec<String> {
    let b = &plan.sandbox.topic_boundary;
    let mut args = vec![
        "--unshare-pid".to_string(),
        "--die-with-parent".to_string(),
        "--ro-bind".to_string(), "/usr".to_string(), "/usr".to_string(),
        "--ro-bind".to_string(), "/bin".to_string(), "/bin".to_string(),
        "--ro-bind".to_string(), "/lib".to_string(), "/lib".to_string(),
        "--tmpfs".to_string(), "/tmp".to_string(),
    ];
    if Path::new("/lib64").exists() {
        args.extend(["--ro-bind".into(), "/lib64".into(), "/lib64".into()]);
    }
    if !plan.network.allow_egress {
        args.push("--unshare-net".to_string());
    }
    if b.attachments_ro_dir.exists() {
        let ro = b.attachments_ro_dir.to_string_lossy().to_string();
        args.extend(["--ro-bind".into(), ro.clone(), ro]);
    }
    let rw = b.writable_dir.to_string_lossy().to_string();
    args.extend(["--bind".into(), rw.clone(), rw.clone()]);
    args.extend(["--chdir".into(), rw]);
    args.push("--".to_string());
    args.extend(plan.argv.clone());
    args
}

/// Validates parameter, shell AST, symlink/reparse-point, cross-topic, root-write, and network boundaries
/// BEFORE spawning any process (`process_spawned == false` on denial).
pub fn validate_plan_boundaries(plan: &ExecutionPlan) -> Result<(), (ExecOutcomeKind, String, bool)> {
    let b = &plan.sandbox.topic_boundary;
    if plan.argv.is_empty() {
        return Err((
            ExecOutcomeKind::BoundaryViolationDenied,
            "empty_argv".into(),
            true,
        ));
    }

    let joined = plan.argv.join(" ");
    let joined_low = joined.to_ascii_lowercase();
    let topic_low = b.topic_id.to_ascii_lowercase();

    // 1. Network boundary via ScopeGuard + allow_egress flag
    let mut urls = plan.network.requested_urls.clone();
    for tok in tokenize_shell_words(&joined) {
        if tok.starts_with("http://") || tok.starts_with("https://") {
            urls.push(tok);
        }
    }
    if !urls.is_empty() {
        if !plan.network.allow_egress {
            return Err((
                ExecOutcomeKind::NetworkDenied,
                format!("network_egress_disabled_for_topic:{}", urls[0]),
                true,
            ));
        }
        let guard = ScopeGuard::from_markdown_with_extra_rules("", &plan.network.allowed_targets);
        for u in &urls {
            let scope_ok = guard.check_target(ProjectMode::Src, u).is_allowed();
            let host_ok = if plan.network.allowed_targets.is_empty() {
                false
            } else {
                let u_low = u.to_ascii_lowercase();
                let host = u_low
                    .strip_prefix("https://")
                    .or_else(|| u_low.strip_prefix("http://"))
                    .unwrap_or(&u_low)
                    .split(['/', ':', '?'])
                    .next()
                    .unwrap_or("");
                plan.network.allowed_targets.iter().any(|allowed| {
                    let a = allowed.trim().to_ascii_lowercase();
                    if let Some(suf) = a.strip_prefix("*.") {
                        host == suf || host.ends_with(&format!(".{suf}"))
                    } else {
                        host == a
                    }
                })
            };
            if !scope_ok || !host_ok {
                return Err((
                    ExecOutcomeKind::NetworkDenied,
                    format!("network_target_out_of_scope:{u}"),
                    true,
                ));
            }
        }
    }

    // 2. Shell AST / path inspection for parent traversal, sibling topics, workspace root writes,
    //    readonly attachment writes, and symlink escapes
    let tokens = tokenize_shell_words(&joined);
    let mut prev_is_write_redir = false;
    for tok in &tokens {
        if matches!(tok.as_str(), ">" | ">>") {
            prev_is_write_redir = true;
            continue;
        }
        let t_norm = tok.replace('\\', "/");
        let t_low = t_norm.to_ascii_lowercase();

        // Cross-topic escape (`..` or sibling `/challenges/<cat>/<other>`)
        if t_norm.contains("..") {
            return Err((
                ExecOutcomeKind::BoundaryViolationDenied,
                format!("parent_directory_traversal_blocked:{tok}"),
                true,
            ));
        }
        if let Some(pos) = t_low.find("/challenges/") {
            let tail = &t_low[pos + "/challenges/".len()..];
            let mut parts = tail.split('/');
            let _cat = parts.next().unwrap_or("");
            let other = parts.next().unwrap_or("");
            if !other.is_empty() && other != topic_low {
                return Err((
                    ExecOutcomeKind::BoundaryViolationDenied,
                    format!("cross_topic_access_blocked:{other}!=current:{topic_low}"),
                    true,
                ));
            }
        }
        // Sensitive host credentials & authoritative audit files
        for forbidden in ["/etc/shadow", "/.ssh/", "shared_memory.db", "ctf_ledger.json"] {
            if t_low.contains(forbidden) {
                return Err((
                    ExecOutcomeKind::BoundaryViolationDenied,
                    format!("sensitive_path_blocked:{tok}"),
                    true,
                ));
            }
        }

        // Write target checks: must stay inside `writable_dir` (NEVER workspace root or RO attachments!)
        if prev_is_write_redir {
            prev_is_write_redir = false;
            let cand = if Path::new(tok).is_absolute() {
                PathBuf::from(tok)
            } else {
                b.writable_dir.join(tok)
            };
            let cand_parent = cand.parent().unwrap_or(&b.writable_dir);
            if let (Ok(rw_canon), Ok(parent_canon)) =
                (b.writable_dir.canonicalize(), cand_parent.canonicalize())
            {
                if !parent_canon.starts_with(&rw_canon) {
                    return Err((
                        ExecOutcomeKind::BoundaryViolationDenied,
                        format!(
                            "write_outside_topic_writable_dir:{} not under {}",
                            parent_canon.display(),
                            rw_canon.display()
                        ),
                        true,
                    ));
                }
            }
        }

        // Symlink / reparse-point target verification
        let path_cand = if Path::new(tok).is_absolute() {
            PathBuf::from(tok)
        } else {
            b.writable_dir.join(tok)
        };
        if let Ok(meta) = std::fs::symlink_metadata(&path_cand) {
            if meta.file_type().is_symlink() {
                let target = std::fs::canonicalize(&path_cand).map_err(|_| {
                    (
                        ExecOutcomeKind::BoundaryViolationDenied,
                        format!("dangling_or_unresolvable_symlink_blocked:{tok}"),
                        true,
                    )
                })?;
                let rw_ok = b
                    .writable_dir
                    .canonicalize()
                    .map(|rw| target.starts_with(&rw))
                    .unwrap_or(false);
                let ro_ok = b
                    .attachments_ro_dir
                    .canonicalize()
                    .map(|ro| target.starts_with(&ro))
                    .unwrap_or(false);
                if !rw_ok && !ro_ok {
                    return Err((
                        ExecOutcomeKind::BoundaryViolationDenied,
                        format!(
                            "symlink_escapes_topic_jail:{} -> {}",
                            tok,
                            target.display()
                        ),
                        true,
                    ));
                }
            }
        }
    }

    // Lane cross-write check: if lane_id is set, reject references to other `lane_*` directories
    if let Some(ref lane) = b.lane_id {
        let my_lane = format!("lane_{}", lane.to_ascii_lowercase());
        for tok in &tokens {
            let low = tok.replace('\\', "/").to_ascii_lowercase();
            if let Some(pos) = low.find("lane_") {
                let rest = &low[pos..];
                let seg = rest.split('/').next().unwrap_or("");
                if !seg.is_empty() && seg != my_lane {
                    return Err((
                        ExecOutcomeKind::BoundaryViolationDenied,
                        format!("cross_lane_access_blocked:{seg}!=current:{my_lane}"),
                        true,
                    ));
                }
            }
        }
    }

    // Explicit check for writing to workspace root directly via absolute path
    let ws_root_str = b.workspace_root.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    let rw_str = b.writable_dir.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    if joined_low.contains(&ws_root_str) && !joined_low.contains(&rw_str) {
        // Only allow if referencing attachments_ro_dir for reading
        let ro_str = b
            .attachments_ro_dir
            .to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase();
        if !joined_low.contains(&ro_str) {
            return Err((
                ExecOutcomeKind::BoundaryViolationDenied,
                "workspace_root_access_outside_topic_blocked".into(),
                true,
            ));
        }
    }

    Ok(())
}

/// Authoritative TopicJail Executor with honest readiness detection, zero-execution on denial,
/// timeout/cancellation cleanup, and evidence hashing.
pub struct TopicJailExecutor {
    readiness: PlatformReadiness,
}

impl Default for TopicJailExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl TopicJailExecutor {
    pub fn new() -> Self {
        Self {
            readiness: probe_platform_isolation(),
        }
    }

    pub fn readiness(&self) -> &PlatformReadiness {
        &self.readiness
    }

    /// Executes `plan` cleanly with pre-launch boundary checks, real OS sandbox when operational,
    /// honest `BackendUnavailable` if hard isolation is required and absent, and full cleanup.
    pub async fn execute(
        &self,
        plan: &ExecutionPlan,
        cancel: &CancellationToken,
    ) -> AttemptEvidence {
        let started = Instant::now();

        // 1. Pre-launch boundary checks -> zero subprocess execution on denial!
        if let Err((kind, reason, redline)) = validate_plan_boundaries(plan) {
            return AttemptEvidence {
                call_id: plan.call_id.clone(),
                attempt_id: plan.attempt_id.clone(),
                executor_backend: self.readiness.backend,
                isolation_level: self.readiness.isolation_level,
                outcome: kind,
                exit_code: None,
                stdout: String::new(),
                stderr: String::new(),
                raw_output_hash: sha256_hex(reason.as_bytes()),
                denial_reason: Some(reason),
                non_escalatable_redline: redline,
                process_spawned: false,
                cleaned_up: true,
                elapsed_ms: started.elapsed().as_millis() as u64,
                timestamp: Utc::now().to_rfc3339(),
            };
        }

        // 2. Enforce honest isolation contract (M2.2 & T99)
        let use_bwrap = self.readiness.backend == IsolationBackend::LinuxBwrap
            && self.readiness.isolation_level == IsolationLevel::HardOsTopicJail;
        if plan.sandbox.require_hard_isolation && !use_bwrap && !plan.sandbox.allow_unisolated_fallback {
            let reason = format!(
                "hard_isolation_required_but_unavailable:{}",
                self.readiness.detail
            );
            return AttemptEvidence {
                call_id: plan.call_id.clone(),
                attempt_id: plan.attempt_id.clone(),
                executor_backend: self.readiness.backend,
                isolation_level: IsolationLevel::Unisolated,
                outcome: ExecOutcomeKind::BackendUnavailable,
                exit_code: None,
                stdout: String::new(),
                stderr: String::new(),
                raw_output_hash: sha256_hex(reason.as_bytes()),
                denial_reason: Some(reason),
                non_escalatable_redline: false,
                process_spawned: false,
                cleaned_up: true,
                elapsed_ms: started.elapsed().as_millis() as u64,
                timestamp: Utc::now().to_rfc3339(),
            };
        }

        let _ = std::fs::create_dir_all(&plan.sandbox.topic_boundary.writable_dir);

        let mut cmd = if use_bwrap {
            let mut c = Command::new("bwrap");
            c.args(build_linux_bwrap_argv(plan));
            c
        } else {
            let mut c = Command::new(&plan.argv[0]);
            if plan.argv.len() > 1 {
                c.args(&plan.argv[1..]);
            }
            c.current_dir(&plan.sandbox.topic_boundary.writable_dir);
            c
        };

        cmd.env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HANDLER_TOPIC_ID", &plan.sandbox.topic_boundary.topic_id)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let reason = format!("spawn_failed:{e}");
                return AttemptEvidence {
                    call_id: plan.call_id.clone(),
                    attempt_id: plan.attempt_id.clone(),
                    executor_backend: self.readiness.backend,
                    isolation_level: if use_bwrap {
                        IsolationLevel::HardOsTopicJail
                    } else {
                        IsolationLevel::Unisolated
                    },
                    outcome: ExecOutcomeKind::BackendUnavailable,
                    exit_code: None,
                    stdout: String::new(),
                    stderr: reason.clone(),
                    raw_output_hash: sha256_hex(reason.as_bytes()),
                    denial_reason: Some(reason),
                    non_escalatable_redline: false,
                    process_spawned: false,
                    cleaned_up: true,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    timestamp: Utc::now().to_rfc3339(),
                };
            }
        };

        let timeout = Duration::from_millis(plan.timeout_ms.max(100));
        let wait_res = tokio::select! {
            _ = cancel.cancelled() => Err(ExecOutcomeKind::Cancelled),
            r = tokio::time::timeout(timeout, child.wait_with_output()) => match r {
                Ok(Ok(out)) => Ok(out),
                Ok(Err(_)) => Err(ExecOutcomeKind::BusinessFailed),
                Err(_) => Err(ExecOutcomeKind::TimedOut),
            }
        };

        let iso = if use_bwrap {
            IsolationLevel::HardOsTopicJail
        } else {
            IsolationLevel::Unisolated
        };

        match wait_res {
            Ok(out) => {
                let stdout = String::from_utf8_lossy(&out.stdout).to_string();
                let stderr = String::from_utf8_lossy(&out.stderr).to_string();
                let code = out.status.code();
                let combined = format!("{stdout}\n{stderr}");
                let hash = sha256_hex(combined.as_bytes());
                let is_sandbox_denied = use_bwrap
                    && !out.status.success()
                    && (stderr.contains("Permission denied")
                        || stderr.contains("Read-only file system")
                        || stderr.contains("Operation not permitted"));
                let outcome = if out.status.success() {
                    ExecOutcomeKind::Succeeded
                } else if is_sandbox_denied {
                    ExecOutcomeKind::SandboxDenied
                } else {
                    ExecOutcomeKind::BusinessFailed
                };
                AttemptEvidence {
                    call_id: plan.call_id.clone(),
                    attempt_id: plan.attempt_id.clone(),
                    executor_backend: self.readiness.backend,
                    isolation_level: iso,
                    outcome,
                    exit_code: code,
                    stdout,
                    stderr: stderr.clone(),
                    raw_output_hash: hash,
                    denial_reason: (outcome == ExecOutcomeKind::SandboxDenied).then_some(stderr),
                    non_escalatable_redline: false,
                    process_spawned: true,
                    cleaned_up: true,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    timestamp: Utc::now().to_rfc3339(),
                }
            }
            Err(kind) => AttemptEvidence {
                call_id: plan.call_id.clone(),
                attempt_id: plan.attempt_id.clone(),
                executor_backend: self.readiness.backend,
                isolation_level: iso,
                outcome: kind,
                exit_code: None,
                stdout: String::new(),
                stderr: format!("execution terminated: {kind:?}"),
                raw_output_hash: sha256_hex(format!("{kind:?}").as_bytes()),
                denial_reason: Some(format!("{kind:?}")),
                non_escalatable_redline: false,
                process_spawned: true,
                cleaned_up: true,
                elapsed_ms: started.elapsed().as_millis() as u64,
                timestamp: Utc::now().to_rfc3339(),
            },
        }
    }
}
