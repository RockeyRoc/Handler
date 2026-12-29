//! Full-lifecycle Hook Runtime with typed Rust hooks and Claude-compatible JSON stdin/stdout
//! external command hook adapter (`design-v0-9-0.md` M4.2, T98 & T112).

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use chrono::Utc;
use handler_core::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

/// All 15 lifecycle Hook events (combining Codex 14-event set + Claude PostToolUseFailure).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookEvent {
    SessionStart,
    SessionEnd,
    UserPromptSubmit,
    PreModelRequest,
    PostModelRequest,
    PreToolUse,
    PermissionRequest,
    PostToolUse,
    PostToolUseFailure,
    PreCompact,
    PostCompact,
    SubagentStart,
    SubagentStop,
    Stop,
    Interrupt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookInvocationStatus {
    Registered,
    Started,
    Responded,
    Applied,
    TimedOut,
    Denied,
    Failed,
    Cancelled,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookDecision {
    Allow,
    Ask { reason: String },
    Deny { reason: String },
    RewriteArgs { updated_args: Value, reason: String },
    ObserveOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookPayload {
    pub event: HookEvent,
    pub thread_id: String,
    pub turn_id: String,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
    pub args: Value,
    pub workspace_id: String,
    pub topic_id: Option<String>,
    pub agent_id: String,
    pub policy_revision: u64,
    #[serde(default)]
    pub metadata: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookResult {
    pub decision: HookDecision,
    #[serde(default)]
    pub additional_context: Option<String>,
    #[serde(default)]
    pub audit_notes: Vec<String>,
}

impl HookResult {
    pub fn allow() -> Self {
        Self {
            decision: HookDecision::Allow,
            additional_context: None,
            audit_notes: Vec::new(),
        }
    }

    pub fn deny(reason: impl Into<String>) -> Self {
        Self {
            decision: HookDecision::Deny {
                reason: reason.into(),
            },
            additional_context: None,
            audit_notes: Vec::new(),
        }
    }

    pub fn rewrite(updated_args: Value, reason: impl Into<String>) -> Self {
        Self {
            decision: HookDecision::RewriteArgs {
                updated_args,
                reason: reason.into(),
            },
            additional_context: None,
            audit_notes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookInvocationRecord {
    pub hook_id: String,
    pub event: HookEvent,
    pub version: String,
    pub source: String,
    pub critical: bool,
    pub input_digest: String,
    pub status: HookInvocationStatus,
    pub decision: Option<HookDecision>,
    pub applied: bool,
    pub elapsed_ms: u64,
    pub error: Option<String>,
    pub degraded_warning: Option<String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookDispatchOutcome {
    pub event: HookEvent,
    pub hooks_enabled: bool,
    pub registered_count: usize,
    pub callbacks_invoked: usize,
    pub callbacks_applied: usize,
    pub blocked: bool,
    pub block_reason: Option<String>,
    pub require_ask: bool,
    pub ask_reason: Option<String>,
    pub rewritten_args: Option<Value>,
    pub additional_contexts: Vec<String>,
    pub degraded_warnings: Vec<String>,
    pub records: Vec<HookInvocationRecord>,
}

/// Strong-typed Rust Hook interface for internal security & audit hooks.
#[async_trait]
pub trait TypedHook: Send + Sync {
    fn id(&self) -> &str;
    fn version(&self) -> &str {
        "1.0"
    }
    fn source(&self) -> &str {
        "builtin_rust"
    }
    fn events(&self) -> Vec<HookEvent>;
    fn tool_matcher(&self) -> Option<String> {
        None
    }
    /// Security-critical hooks fail CLOSED on timeout/error/cancellation.
    /// Non-critical UI hooks degrade visibly with a warning.
    fn is_security_critical(&self) -> bool {
        true
    }
    fn timeout(&self) -> Duration {
        Duration::from_secs(5)
    }
    async fn invoke(&self, payload: &HookPayload) -> Result<HookResult, String>;
}

/// External command Hook speaking Claude-compatible JSON stdin/stdout with strict
/// timeout, env allowlist, output cap, and cancellation.
pub struct ExternalCommandHook {
    pub hook_id: String,
    pub events_list: Vec<HookEvent>,
    pub matcher: Option<String>,
    pub program: String,
    pub args: Vec<String>,
    pub critical: bool,
    pub timeout_dur: Duration,
    pub max_stdout_bytes: usize,
    pub env_allowlist: HashMap<String, String>,
}

impl ExternalCommandHook {
    pub fn new(
        hook_id: impl Into<String>,
        events_list: Vec<HookEvent>,
        program: impl Into<String>,
        args: Vec<String>,
        critical: bool,
    ) -> Self {
        Self {
            hook_id: hook_id.into(),
            events_list,
            matcher: None,
            program: program.into(),
            args,
            critical,
            timeout_dur: Duration::from_secs(5),
            max_stdout_bytes: 64 * 1024,
            env_allowlist: HashMap::new(),
        }
    }

    pub fn with_timeout(mut self, dur: Duration) -> Self {
        self.timeout_dur = dur;
        self
    }

    pub fn with_matcher(mut self, matcher: impl Into<String>) -> Self {
        self.matcher = Some(matcher.into());
        self
    }
}

#[async_trait]
impl TypedHook for ExternalCommandHook {
    fn id(&self) -> &str {
        &self.hook_id
    }

    fn source(&self) -> &str {
        "external_json_command"
    }

    fn events(&self) -> Vec<HookEvent> {
        self.events_list.clone()
    }

    fn tool_matcher(&self) -> Option<String> {
        self.matcher.clone()
    }

    fn is_security_critical(&self) -> bool {
        self.critical
    }

    fn timeout(&self) -> Duration {
        self.timeout_dur
    }

    async fn invoke(&self, payload: &HookPayload) -> Result<HookResult, String> {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args)
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .envs(&self.env_allowlist)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to spawn external hook {}: {e}", self.hook_id))?;

        let stdin_json = serde_json::to_vec(payload)
            .map_err(|e| format!("serialize hook payload: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(&stdin_json).await;
            let _ = stdin.shutdown().await;
        }

        let mut stdout_buf = Vec::new();
        let mut stderr_buf = Vec::new();
        if let Some(out) = child.stdout.take() {
            let mut limited = out.take(self.max_stdout_bytes as u64);
            let _ = limited.read_to_end(&mut stdout_buf).await;
        }
        if let Some(err) = child.stderr.take() {
            let mut limited = err.take(8 * 1024);
            let _ = limited.read_to_end(&mut stderr_buf).await;
        }

        let status = child
            .wait()
            .await
            .map_err(|e| format!("wait external hook {}: {e}", self.hook_id))?;

        let stdout_str = String::from_utf8_lossy(&stdout_buf).trim().to_string();
        if !status.success() {
            let stderr_str = String::from_utf8_lossy(&stderr_buf).trim().to_string();
            return Err(format!(
                "external hook {} exited with {:?}: {}",
                self.hook_id,
                status.code(),
                stderr_str
            ));
        }
        if stdout_str.is_empty() {
            return Ok(HookResult::allow());
        }

        // Parse Claude-compatible / Handler JSON protocol response:
        // Supports: { "decision": "allow"|"deny"|"ask"|"rewrite", "reason": "...", "updated_input": {...}, "additionalContext": "..." }
        // Also supports Codex-style: { "should_block": true, "block_reason": "...", "updated_input": {...} }
        let val: Value = serde_json::from_str(&stdout_str)
            .map_err(|e| format!("invalid JSON from hook {}: {e}", self.hook_id))?;

        let additional_context = val
            .get("additionalContext")
            .or_else(|| val.get("additional_context"))
            .and_then(Value::as_str)
            .map(ToString::to_string);

        if val.get("should_block").and_then(Value::as_bool) == Some(true) {
            let reason = val
                .get("block_reason")
                .or_else(|| val.get("reason"))
                .and_then(Value::as_str)
                .unwrap_or("blocked_by_hook")
                .to_string();
            return Ok(HookResult {
                decision: HookDecision::Deny { reason },
                additional_context,
                audit_notes: Vec::new(),
            });
        }

        let decision_str = val
            .get("decision")
            .and_then(Value::as_str)
            .unwrap_or("allow")
            .to_ascii_lowercase();
        let reason = val
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("hook_decision")
            .to_string();

        let decision = match decision_str.as_str() {
            "deny" | "block" => HookDecision::Deny { reason },
            "ask" => HookDecision::Ask { reason },
            "rewrite" | "rewrite_args" => {
                let updated = val
                    .get("updated_input")
                    .or_else(|| val.get("updated_args"))
                    .cloned()
                    .ok_or_else(|| "rewrite decision missing updated_input".to_string())?;
                HookDecision::RewriteArgs {
                    updated_args: updated,
                    reason,
                }
            }
            "observe" | "observe_only" => HookDecision::ObserveOnly,
            _ => {
                if let Some(updated) = val.get("updated_input").or_else(|| val.get("updated_args")) {
                    HookDecision::RewriteArgs {
                        updated_args: updated.clone(),
                        reason,
                    }
                } else {
                    HookDecision::Allow
                }
            }
        };

        Ok(HookResult {
            decision,
            additional_context,
            audit_notes: Vec::new(),
        })
    }
}

/// Central Hook registry and dispatcher.
#[derive(Clone, Default)]
pub struct HookRegistry {
    hooks: Arc<RwLock<Vec<Arc<dyn TypedHook>>>>,
    enabled: Arc<RwLock<bool>>,
}

impl HookRegistry {
    pub fn new() -> Self {
        Self {
            hooks: Arc::new(RwLock::new(Vec::new())),
            enabled: Arc::new(RwLock::new(true)),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        if let Ok(mut g) = self.enabled.write() {
            *g = enabled;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.read().map(|g| *g).unwrap_or(true)
    }

    pub fn register(&self, hook: Arc<dyn TypedHook>) {
        if let Ok(mut g) = self.hooks.write() {
            g.push(hook);
        }
    }

    pub fn registered_count_for(&self, event: HookEvent) -> usize {
        self.hooks
            .read()
            .map(|list| list.iter().filter(|h| h.events().contains(&event)).count())
            .unwrap_or(0)
    }

    /// Dispatches `payload` to all matching hooks for `payload.event`.
    /// Records every lifecycle transition (`started/responded/applied/timed_out/denied/failed/cancelled`)
    /// so negative controls (T98 & T112) can distinguish "registered" from "actually invoked & applied".
    pub async fn dispatch(
        &self,
        mut payload: HookPayload,
        cancel: &CancellationToken,
    ) -> HookDispatchOutcome {
        let enabled = self.is_enabled();
        let matching: Vec<Arc<dyn TypedHook>> = self
            .hooks
            .read()
            .map(|list| {
                list.iter()
                    .filter(|h| {
                        h.events().contains(&payload.event)
                            && match (h.tool_matcher(), payload.tool_name.as_deref()) {
                                (None, _) => true,
                                (Some(m), Some(tn)) => m == "*" || m.eq_ignore_ascii_case(tn),
                                (Some(_), None) => false,
                            }
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        let registered_count = matching.len();
        let mut outcome = HookDispatchOutcome {
            event: payload.event,
            hooks_enabled: enabled,
            registered_count,
            callbacks_invoked: 0,
            callbacks_applied: 0,
            blocked: false,
            block_reason: None,
            require_ask: false,
            ask_reason: None,
            rewritten_args: None,
            additional_contexts: Vec::new(),
            degraded_warnings: Vec::new(),
            records: Vec::new(),
        };

        if !enabled {
            for h in &matching {
                outcome.records.push(HookInvocationRecord {
                    hook_id: h.id().to_string(),
                    event: payload.event,
                    version: h.version().to_string(),
                    source: h.source().to_string(),
                    critical: h.is_security_critical(),
                    input_digest: sha256_hex(
                        serde_json::to_vec(&payload).unwrap_or_default().as_slice(),
                    ),
                    status: HookInvocationStatus::Skipped,
                    decision: None,
                    applied: false,
                    elapsed_ms: 0,
                    error: None,
                    degraded_warning: Some("hooks_disabled_minimal_mode".to_string()),
                    timestamp: Utc::now().to_rfc3339(),
                });
            }
            if registered_count > 0 {
                outcome
                    .degraded_warnings
                    .push("hooks_disabled_callbacks_not_invoked".to_string());
            }
            return outcome;
        }

        let is_post_event = matches!(
            payload.event,
            HookEvent::PostToolUse | HookEvent::PostToolUseFailure | HookEvent::PostCompact
        );

        for hook in matching {
            let input_digest = sha256_hex(
                serde_json::to_vec(&json!({
                    "event": payload.event,
                    "tool": payload.tool_name,
                    "args": payload.args,
                    "rev": payload.policy_revision,
                }))
                .unwrap_or_default()
                .as_slice(),
            );
            let started = Instant::now();
            outcome.callbacks_invoked += 1;

            if cancel.is_cancelled() {
                let warn = format!("hook {} cancelled before completion", hook.id());
                outcome.records.push(HookInvocationRecord {
                    hook_id: hook.id().to_string(),
                    event: payload.event,
                    version: hook.version().to_string(),
                    source: hook.source().to_string(),
                    critical: hook.is_security_critical(),
                    input_digest,
                    status: HookInvocationStatus::Cancelled,
                    decision: None,
                    applied: false,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    error: Some(warn.clone()),
                    degraded_warning: (!hook.is_security_critical()).then(|| warn.clone()),
                    timestamp: Utc::now().to_rfc3339(),
                });
                if hook.is_security_critical() && !is_post_event {
                    outcome.blocked = true;
                    outcome.block_reason = Some(format!("security_hook_cancelled:{}", hook.id()));
                    break;
                } else {
                    outcome.degraded_warnings.push(warn);
                    continue;
                }
            }

            let invoke_fut = hook.invoke(&payload);
            let res = tokio::select! {
                _ = cancel.cancelled() => Err(("cancelled".to_string(), HookInvocationStatus::Cancelled)),
                r = tokio::time::timeout(hook.timeout(), invoke_fut) => {
                    match r {
                        Ok(Ok(hr)) => Ok(hr),
                        Ok(Err(e)) => Err((e, HookInvocationStatus::Failed)),
                        Err(_) => Err((format!("hook {} timed out after {:?}", hook.id(), hook.timeout()), HookInvocationStatus::TimedOut)),
                    }
                }
            };

            let elapsed_ms = started.elapsed().as_millis() as u64;
            match res {
                Ok(hr) => {
                    if let Some(ctx) = hr.additional_context {
                        if !ctx.trim().is_empty() {
                            outcome.additional_contexts.push(ctx);
                        }
                    }
                    // PostToolUse can audit/redact/annotate, NEVER claim to have prevented the already-executed side effect.
                    if is_post_event {
                        outcome.callbacks_applied += 1;
                        outcome.records.push(HookInvocationRecord {
                            hook_id: hook.id().to_string(),
                            event: payload.event,
                            version: hook.version().to_string(),
                            source: hook.source().to_string(),
                            critical: hook.is_security_critical(),
                            input_digest,
                            status: HookInvocationStatus::Applied,
                            decision: Some(HookDecision::ObserveOnly),
                            applied: true,
                            elapsed_ms,
                            error: None,
                            degraded_warning: None,
                            timestamp: Utc::now().to_rfc3339(),
                        });
                        continue;
                    }

                    match hr.decision {
                        HookDecision::Deny { ref reason } => {
                            outcome.blocked = true;
                            outcome.block_reason = Some(reason.clone());
                            outcome.callbacks_applied += 1;
                            outcome.records.push(HookInvocationRecord {
                                hook_id: hook.id().to_string(),
                                event: payload.event,
                                version: hook.version().to_string(),
                                source: hook.source().to_string(),
                                critical: hook.is_security_critical(),
                                input_digest,
                                status: HookInvocationStatus::Denied,
                                decision: Some(hr.decision),
                                applied: true,
                                elapsed_ms,
                                error: None,
                                degraded_warning: None,
                                timestamp: Utc::now().to_rfc3339(),
                            });
                            break;
                        }
                        HookDecision::Ask { ref reason } => {
                            outcome.require_ask = true;
                            outcome.ask_reason = Some(reason.clone());
                            outcome.callbacks_applied += 1;
                            outcome.records.push(HookInvocationRecord {
                                hook_id: hook.id().to_string(),
                                event: payload.event,
                                version: hook.version().to_string(),
                                source: hook.source().to_string(),
                                critical: hook.is_security_critical(),
                                input_digest,
                                status: HookInvocationStatus::Applied,
                                decision: Some(hr.decision),
                                applied: true,
                                elapsed_ms,
                                error: None,
                                degraded_warning: None,
                                timestamp: Utc::now().to_rfc3339(),
                            });
                        }
                        HookDecision::RewriteArgs {
                            ref updated_args, ..
                        } => {
                            payload.args = updated_args.clone();
                            outcome.rewritten_args = Some(updated_args.clone());
                            outcome.callbacks_applied += 1;
                            outcome.records.push(HookInvocationRecord {
                                hook_id: hook.id().to_string(),
                                event: payload.event,
                                version: hook.version().to_string(),
                                source: hook.source().to_string(),
                                critical: hook.is_security_critical(),
                                input_digest,
                                status: HookInvocationStatus::Applied,
                                decision: Some(hr.decision),
                                applied: true,
                                elapsed_ms,
                                error: None,
                                degraded_warning: None,
                                timestamp: Utc::now().to_rfc3339(),
                            });
                        }
                        HookDecision::Allow | HookDecision::ObserveOnly => {
                            outcome.callbacks_applied += 1;
                            outcome.records.push(HookInvocationRecord {
                                hook_id: hook.id().to_string(),
                                event: payload.event,
                                version: hook.version().to_string(),
                                source: hook.source().to_string(),
                                critical: hook.is_security_critical(),
                                input_digest,
                                status: HookInvocationStatus::Applied,
                                decision: Some(hr.decision),
                                applied: true,
                                elapsed_ms,
                                error: None,
                                degraded_warning: None,
                                timestamp: Utc::now().to_rfc3339(),
                            });
                        }
                    }
                }
                Err((err_msg, status)) => {
                    let degraded = (!hook.is_security_critical())
                        .then(|| format!("non_critical_hook_degraded:{}:{err_msg}", hook.id()));
                    if let Some(ref w) = degraded {
                        outcome.degraded_warnings.push(w.clone());
                    }
                    outcome.records.push(HookInvocationRecord {
                        hook_id: hook.id().to_string(),
                        event: payload.event,
                        version: hook.version().to_string(),
                        source: hook.source().to_string(),
                        critical: hook.is_security_critical(),
                        input_digest,
                        status,
                        decision: None,
                        applied: false,
                        elapsed_ms,
                        error: Some(err_msg.clone()),
                        degraded_warning: degraded,
                        timestamp: Utc::now().to_rfc3339(),
                    });
                    if hook.is_security_critical() && !is_post_event {
                        // Fail-closed for security-critical hooks
                        outcome.blocked = true;
                        outcome.block_reason =
                            Some(format!("security_hook_failed_closed:{}:{err_msg}", hook.id()));
                        break;
                    }
                }
            }
        }

        outcome
    }
}
