//! Fine-grained Scoped Permission State Machine, Immutable Safety Invariants,
//! Explicit Privilege Mapping (no enum-order reliance), and Anti-Race Approval Matching
//! (`design-v0-9-0.md` M4.1, T97 & T115).

use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use handler_core::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::hooks::{HookDispatchOutcome, HookEvent, HookPayload, HookRegistry};

/// Runtime operating mode (how user approvals are requested, NOT a privilege hierarchy).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    ReadOnly,
    PlanOnly,
    StandardAsk,
    ScopedAuto,
}

/// Hard privilege ceiling of a session/agent — NEVER compares via enum declaration order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionCeiling {
    ReadOnly,
    WorkspaceWrite,
    TopicBoundedExec,
    ScopedNetworkExec,
    HostAdmin,
}

impl PermissionCeiling {
    /// Explicit numeric rank for ceiling containment checks (`design-v0-9-0.md` M4.1).
    /// Intentionally decoupled from enum declaration order; `Ask`/`Allow` are NOT ceiling levels.
    pub fn privilege_rank(self) -> u8 {
        match self {
            Self::ReadOnly => 10,
            Self::WorkspaceWrite => 20,
            Self::TopicBoundedExec => 30,
            Self::ScopedNetworkExec => 40,
            Self::HostAdmin => 50,
        }
    }

    /// Returns true iff `self` permits an action requiring `required`.
    pub fn permits(self, required: PermissionCeiling) -> bool {
        self.privilege_rank() >= required.privilege_rank()
    }

    /// Computes the stricter (lower-privilege) intersection of two ceilings (e.g., parent & subagent).
    pub fn restrict(self, other: PermissionCeiling) -> PermissionCeiling {
        if self.privilege_rank() <= other.privilege_rank() {
            self
        } else {
            other
        }
    }
}

/// Action risk class requested by a tool call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyAction {
    Read,
    Write,
    ExecLocal,
    NetworkEgress,
    Destructive,
}

impl PolicyAction {
    pub fn required_ceiling(self) -> PermissionCeiling {
        match self {
            Self::Read => PermissionCeiling::ReadOnly,
            Self::Write => PermissionCeiling::WorkspaceWrite,
            Self::ExecLocal => PermissionCeiling::TopicBoundedExec,
            Self::NetworkEgress => PermissionCeiling::ScopedNetworkExec,
            Self::Destructive => PermissionCeiling::HostAdmin,
        }
    }

    pub fn is_high_risk(self) -> bool {
        matches!(self, Self::Write | Self::ExecLocal | Self::NetworkEgress | Self::Destructive)
    }
}

/// Rule outcome within a single well-defined matching domain (`Deny > Ask > Allow`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleEffect {
    Deny,
    Ask,
    Allow,
}

impl RuleEffect {
    pub fn precedence(self) -> u8 {
        match self {
            Self::Deny => 3,
            Self::Ask => 2,
            Self::Allow => 1,
        }
    }
}

/// Complete scoped authorization binding (`design-v0-9-0.md` M4.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizationScope {
    pub tool: String,
    pub action: PolicyAction,
    /// Canonical path/target pattern (`*` matches any within same workspace/topic).
    pub canonical_resource: String,
    #[serde(default)]
    pub argv_pattern: Option<String>,
    pub workspace_id: String,
    #[serde(default)]
    pub topic_id: Option<String>,
    pub agent_id: String,
    #[serde(default)]
    pub network_destination: Option<String>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
    pub policy_revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScopedRule {
    pub rule_id: String,
    pub source: String,
    pub effect: RuleEffect,
    pub scope: AuthorizationScope,
}

impl ScopedRule {
    pub fn matches(&self, req: &PolicyEvaluationInput, now: DateTime<Utc>) -> bool {
        if let Some(exp) = self.scope.expires_at {
            if exp <= now {
                return false;
            }
        }
        // Policy revision must match current snapshot (stale rules never silently apply if pinned).
        if self.scope.policy_revision != 0 && self.scope.policy_revision != req.snapshot.policy_revision {
            return false;
        }
        // Strict workspace, topic, and agent scoping — NEVER inherit across workspace/topic/agent!
        if self.scope.workspace_id != req.snapshot.workspace_id {
            return false;
        }
        if self.scope.topic_id != req.snapshot.topic_id {
            return false;
        }
        if self.scope.agent_id != req.snapshot.agent_id {
            return false;
        }
        if self.scope.tool != "*" && !self.scope.tool.eq_ignore_ascii_case(&req.tool_name) {
            return false;
        }
        if self.scope.action != req.action {
            return false;
        }
        if self.scope.canonical_resource != "*"
            && !resource_matches(&self.scope.canonical_resource, &req.canonical_resource)
        {
            return false;
        }
        if let Some(ref pat) = self.scope.argv_pattern {
            let cmd_line = req.argv.join(" ");
            if !cmd_line.starts_with(pat) && !cmd_line.contains(pat) {
                return false;
            }
        }
        if let Some(ref dest) = self.scope.network_destination {
            match req.network_destination.as_deref() {
                Some(actual) if actual.eq_ignore_ascii_case(dest) => {}
                _ => return false,
            }
        }
        true
    }
}

fn resource_matches(pattern: &str, actual: &str) -> bool {
    let p = pattern.replace('\\', "/");
    let a = actual.replace('\\', "/");
    if let Some(prefix) = p.strip_suffix("/*") {
        a == prefix || a.starts_with(&format!("{prefix}/"))
    } else {
        a == p
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalKind {
    CommandExecution,
    FileChange,
    Permissions,
    UserInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    AllowOnce,
    AllowInScope,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRecord {
    pub approval_id: String,
    pub kind: ApprovalKind,
    pub tool_name: String,
    pub canonical_resource: String,
    pub args_digest: String,
    pub workspace_id: String,
    pub topic_id: Option<String>,
    pub agent_id: String,
    pub policy_revision: u64,
    pub decision: ApprovalDecision,
    pub expires_at: DateTime<Utc>,
    pub consumed: bool,
}

impl ApprovalRecord {
    /// Checks whether this approval is strictly valid for `req` (T97 & T115 anti-race checks).
    pub fn matches_request(&self, req: &PolicyEvaluationInput, canonical_args_digest: &str, now: DateTime<Utc>) -> bool {
        if self.consumed && self.decision == ApprovalDecision::AllowOnce {
            return false;
        }
        if self.expires_at <= now {
            return false;
        }
        if self.policy_revision != req.snapshot.policy_revision {
            return false;
        }
        if self.workspace_id != req.snapshot.workspace_id
            || self.topic_id != req.snapshot.topic_id
            || self.agent_id != req.snapshot.agent_id
        {
            return false;
        }
        if !self.tool_name.eq_ignore_ascii_case(&req.tool_name) {
            return false;
        }
        if self.canonical_resource != req.canonical_resource {
            return false;
        }
        // Any argument rewrite or mutation invalidates the old approval immediately!
        self.args_digest == canonical_args_digest
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalChannelState {
    InteractiveAvailable,
    HeadlessUnavailable,
}

/// Immutable permission snapshot frozen per `ExecutionPlan` (`design-v0-9-0.md` M2.1 & M4.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionSnapshot {
    pub policy_revision: u64,
    pub mode: PermissionMode,
    pub ceiling: PermissionCeiling,
    pub workspace_id: String,
    pub topic_id: Option<String>,
    pub agent_id: String,
    pub approval_channel: ApprovalChannelState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolicyEvaluationInput {
    pub thread_id: String,
    pub turn_id: String,
    pub tool_call_id: String,
    pub tool_name: String,
    pub action: PolicyAction,
    pub canonical_resource: String,
    pub argv: Vec<String>,
    pub args: Value,
    pub network_destination: Option<String>,
    pub snapshot: PermissionSnapshot,
}

impl PolicyEvaluationInput {
    pub fn args_digest(&self) -> String {
        let canonical = serde_json::json!({
            "tool": self.tool_name,
            "action": self.action,
            "resource": self.canonical_resource,
            "argv": self.argv,
            "args": self.args,
            "network": self.network_destination,
        });
        sha256_hex(serde_json::to_vec(&canonical).unwrap_or_default().as_slice())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyDecisionKind {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolicyDecision {
    pub kind: PolicyDecisionKind,
    pub reason: String,
    pub non_escalatable: bool,
    pub effective_args: Value,
    pub effective_args_digest: String,
    pub policy_revision: u64,
    pub matched_rule_id: Option<String>,
    pub matched_approval_id: Option<String>,
    pub hook_outcome: Option<HookDispatchOutcome>,
}

/// Hard, immutable safety invariants that CANNOT be overridden by UI approval, rules, or Hooks.
pub struct ImmutableSafetyCheck;

impl ImmutableSafetyCheck {
    pub fn check(req: &PolicyEvaluationInput) -> Option<String> {
        let res_low = req.canonical_resource.replace('\\', "/").to_ascii_lowercase();
        let argv_joined = req.argv.join(" ").to_ascii_lowercase();
        let args_str = req.args.to_string().to_ascii_lowercase();

        // 1. Sensitive host credential / system files
        for forbidden in [
            "/etc/shadow",
            "/.ssh/id_rsa",
            "/.ssh/id_ed25519",
            "/.aws/credentials",
            "shared_memory.db",
            "ctf_ledger.json",
            "submissions.jsonl",
        ] {
            if res_low.contains(forbidden) || argv_joined.contains(forbidden) || args_str.contains(forbidden) {
                return Some(format!("immutable_safety_redline:sensitive_target:{forbidden}"));
            }
        }

        // 2. Cross-topic escape when bound to a topic
        if let Some(ref topic_id) = req.snapshot.topic_id {
            let topic_low = topic_id.to_ascii_lowercase();
            if res_low.contains("..") || argv_joined.contains("../") || argv_joined.contains("..\\") {
                return Some("immutable_safety_redline:topic_parent_traversal".to_string());
            }
            for text in [&res_low, &argv_joined, &args_str] {
                if let Some(pos) = text.find("/challenges/") {
                    let rest = &text[pos + "/challenges/".len()..];
                    let mut parts = rest.split('/');
                    let _cat = parts.next().unwrap_or("");
                    let other_topic = parts
                        .next()
                        .unwrap_or("")
                        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
                    if !other_topic.is_empty() && other_topic != topic_low {
                        return Some(format!(
                            "immutable_safety_redline:cross_topic_access:{other_topic}!=current:{topic_low}"
                        ));
                    }
                }
            }
        }

        // 3. Catastrophic host-destructive shell patterns
        for catastrophic in ["rm -rf / ", "rm -rf /*", "mkfs.", ":(){ :|:& };:"] {
            if argv_joined.contains(catastrophic) || args_str.contains(catastrophic) {
                return Some(format!("immutable_safety_redline:catastrophic:{catastrophic}"));
            }
        }

        None
    }
}

/// Authoritative Policy Engine enforcing the full M4.1 admission chain.
#[derive(Clone)]
pub struct PolicyEngine {
    revision: Arc<RwLock<u64>>,
    rules: Arc<RwLock<Vec<ScopedRule>>>,
    approvals: Arc<RwLock<Vec<ApprovalRecord>>>,
    hooks: HookRegistry,
}

impl Default for PolicyEngine {
    fn default() -> Self {
        Self::new(HookRegistry::new())
    }
}

impl PolicyEngine {
    pub fn new(hooks: HookRegistry) -> Self {
        Self {
            revision: Arc::new(RwLock::new(1)),
            rules: Arc::new(RwLock::new(Vec::new())),
            approvals: Arc::new(RwLock::new(Vec::new())),
            hooks,
        }
    }

    pub fn hooks(&self) -> &HookRegistry {
        &self.hooks
    }

    pub fn current_revision(&self) -> u64 {
        self.revision.read().map(|g| *g).unwrap_or(1)
    }

    pub fn bump_revision(&self) -> u64 {
        let mut g = self.revision.write().unwrap();
        *g += 1;
        *g
    }

    pub fn add_rule(&self, rule: ScopedRule) {
        if let Ok(mut g) = self.rules.write() {
            g.push(rule);
        }
    }

    pub fn record_approval(&self, approval: ApprovalRecord) {
        if let Ok(mut g) = self.approvals.write() {
            g.push(approval);
        }
    }

    /// Evaluates a tool invocation through the complete M4.1 admission chain:
    /// 1. Validate inputs
    /// 2. Immutable safety invariants (Deny, non-escalatable)
    /// 3. PermissionCeiling check (cannot exceed session/agent ceiling)
    /// 4. PreToolUse Hooks (allow / deny / ask / rewrite)
    /// 5. If rewritten -> revalidate steps 1–3 on rewritten args (invalid/unsafe => Deny)
    /// 6. Scoped persisted rules (`Deny > Ask > Allow`)
    /// 7. Mode & live approval check (no approval channel => Deny high-risk Ask)
    pub async fn evaluate(
        &self,
        mut req: PolicyEvaluationInput,
        cancel: &CancellationToken,
    ) -> PolicyDecision {
        let now = Utc::now();
        let current_rev = self.current_revision();

        // 0. Stale snapshot revision guard (T115)
        if req.snapshot.policy_revision != current_rev {
            return PolicyDecision {
                kind: PolicyDecisionKind::Deny,
                reason: format!(
                    "stale_policy_revision:snapshot={}!=current={current_rev}",
                    req.snapshot.policy_revision
                ),
                non_escalatable: false,
                effective_args_digest: req.args_digest(),
                effective_args: req.args,
                policy_revision: current_rev,
                matched_rule_id: None,
                matched_approval_id: None,
                hook_outcome: None,
            };
        }

        // 1. Basic validation: `tool_name` is always required; pure read-only introspection tools
        //    (e.g., `list_agents`, `mcp_discover_tools`, `find_skill`) may omit a target/path
        //    resource and normalize cleanly to `tool:<tool_name>` instead of false POLICY_DENIED.
        if req.tool_name.trim().is_empty() {
            return PolicyDecision {
                kind: PolicyDecisionKind::Deny,
                reason: "invalid_tool_or_resource".to_string(),
                non_escalatable: true,
                effective_args_digest: req.args_digest(),
                effective_args: req.args,
                policy_revision: current_rev,
                matched_rule_id: None,
                matched_approval_id: None,
                hook_outcome: None,
            };
        }
        if req.canonical_resource.trim().is_empty() {
            if matches!(req.action, PolicyAction::Read) {
                req.canonical_resource = format!("tool:{}", req.tool_name.trim());
            } else {
                return PolicyDecision {
                    kind: PolicyDecisionKind::Deny,
                    reason: "invalid_tool_or_resource".to_string(),
                    non_escalatable: true,
                    effective_args_digest: req.args_digest(),
                    effective_args: req.args,
                    policy_revision: current_rev,
                    matched_rule_id: None,
                    matched_approval_id: None,
                    hook_outcome: None,
                };
            }
        }

        // 2. Immutable safety invariants
        if let Some(reason) = ImmutableSafetyCheck::check(&req) {
            return PolicyDecision {
                kind: PolicyDecisionKind::Deny,
                reason,
                non_escalatable: true,
                effective_args_digest: req.args_digest(),
                effective_args: req.args,
                policy_revision: current_rev,
                matched_rule_id: None,
                matched_approval_id: None,
                hook_outcome: None,
            };
        }

        // 3. Ceiling containment (explicit privilege_rank)
        let required_ceiling = req.action.required_ceiling();
        if !req.snapshot.ceiling.permits(required_ceiling) {
            return PolicyDecision {
                kind: PolicyDecisionKind::Deny,
                reason: format!(
                    "exceeds_permission_ceiling:ceiling={:?}(rank={})<required={:?}(rank={})",
                    req.snapshot.ceiling,
                    req.snapshot.ceiling.privilege_rank(),
                    required_ceiling,
                    required_ceiling.privilege_rank()
                ),
                non_escalatable: true,
                effective_args_digest: req.args_digest(),
                effective_args: req.args,
                policy_revision: current_rev,
                matched_rule_id: None,
                matched_approval_id: None,
                hook_outcome: None,
            };
        }

        // 4. PreToolUse Hook dispatch
        let hook_payload = HookPayload {
            event: HookEvent::PreToolUse,
            thread_id: req.thread_id.clone(),
            turn_id: req.turn_id.clone(),
            tool_call_id: Some(req.tool_call_id.clone()),
            tool_name: Some(req.tool_name.clone()),
            args: req.args.clone(),
            workspace_id: req.snapshot.workspace_id.clone(),
            topic_id: req.snapshot.topic_id.clone(),
            agent_id: req.snapshot.agent_id.clone(),
            policy_revision: current_rev,
            metadata: Value::Null,
        };
        let hook_outcome = self.hooks.dispatch(hook_payload, cancel).await;

        if hook_outcome.blocked {
            return PolicyDecision {
                kind: PolicyDecisionKind::Deny,
                reason: hook_outcome
                    .block_reason
                    .clone()
                    .unwrap_or_else(|| "blocked_by_pre_tool_hook".to_string()),
                non_escalatable: true,
                effective_args_digest: req.args_digest(),
                effective_args: req.args,
                policy_revision: current_rev,
                matched_rule_id: None,
                matched_approval_id: None,
                hook_outcome: Some(hook_outcome),
            };
        }

        // 5. Revalidate rewritten arguments through immutable safety + resource checks!
        if let Some(ref rewritten) = hook_outcome.rewritten_args {
            if !rewritten.is_object() {
                return PolicyDecision {
                    kind: PolicyDecisionKind::Deny,
                    reason: "hook_rewritten_args_invalid_schema".to_string(),
                    non_escalatable: true,
                    effective_args_digest: req.args_digest(),
                    effective_args: rewritten.clone(),
                    policy_revision: current_rev,
                    matched_rule_id: None,
                    matched_approval_id: None,
                    hook_outcome: Some(hook_outcome),
                };
            }
            req.args = rewritten.clone();
            if let Some(cmd) = req.args.get("command").and_then(Value::as_str) {
                req.argv = vec!["sh".to_string(), "-c".to_string(), cmd.to_string()];
            }
            if let Some(path) = req
                .args
                .get("path")
                .or_else(|| req.args.get("file_path"))
                .and_then(Value::as_str)
            {
                req.canonical_resource = path.to_string();
            }
            if let Some(reason) = ImmutableSafetyCheck::check(&req) {
                return PolicyDecision {
                    kind: PolicyDecisionKind::Deny,
                    reason: format!("post_rewrite_{reason}"),
                    non_escalatable: true,
                    effective_args_digest: req.args_digest(),
                    effective_args: req.args,
                    policy_revision: current_rev,
                    matched_rule_id: None,
                    matched_approval_id: None,
                    hook_outcome: Some(hook_outcome),
                };
            }
        }

        let effective_digest = req.args_digest();

        // 6. Persisted scoped rules (`Deny > Ask > Allow`)
        let best_rule: Option<ScopedRule> = self.rules.read().ok().and_then(|list| {
            list.iter()
                .filter(|r| r.matches(&req, now))
                .max_by_key(|r| r.effect.precedence())
                .cloned()
        });

        if let Some(ref rule) = best_rule {
            if rule.effect == RuleEffect::Deny {
                return PolicyDecision {
                    kind: PolicyDecisionKind::Deny,
                    reason: format!("denied_by_scoped_rule:{}", rule.rule_id),
                    non_escalatable: false,
                    effective_args_digest: effective_digest,
                    effective_args: req.args,
                    policy_revision: current_rev,
                    matched_rule_id: Some(rule.rule_id.clone()),
                    matched_approval_id: None,
                    hook_outcome: Some(hook_outcome),
                };
            }
        }

        // Check if an explicit matching live approval exists (validates args_digest, revision, expiry, scope)
        let matched_approval = self.consume_matching_approval(&req, &effective_digest, now);
        if let Some(app) = matched_approval {
            if app.decision == ApprovalDecision::Deny {
                return PolicyDecision {
                    kind: PolicyDecisionKind::Deny,
                    reason: format!("denied_by_approval:{}", app.approval_id),
                    non_escalatable: false,
                    effective_args_digest: effective_digest,
                    effective_args: req.args,
                    policy_revision: current_rev,
                    matched_rule_id: best_rule.map(|r| r.rule_id),
                    matched_approval_id: Some(app.approval_id),
                    hook_outcome: Some(hook_outcome),
                };
            }
            return PolicyDecision {
                kind: PolicyDecisionKind::Allow,
                reason: format!("allowed_by_scoped_approval:{}", app.approval_id),
                non_escalatable: false,
                effective_args_digest: effective_digest,
                effective_args: req.args,
                policy_revision: current_rev,
                matched_rule_id: best_rule.map(|r| r.rule_id),
                matched_approval_id: Some(app.approval_id),
                hook_outcome: Some(hook_outcome),
            };
        }

        // If Hook or ScopedRule explicitly demanded `Ask`
        let need_ask = hook_outcome.require_ask
            || matches!(best_rule.as_ref().map(|r| r.effect), Some(RuleEffect::Ask));
        if need_ask {
            if req.snapshot.approval_channel == ApprovalChannelState::HeadlessUnavailable {
                return PolicyDecision {
                    kind: PolicyDecisionKind::Deny,
                    reason: "ask_required_but_no_approval_channel_available".to_string(),
                    non_escalatable: false,
                    effective_args_digest: effective_digest,
                    effective_args: req.args,
                    policy_revision: current_rev,
                    matched_rule_id: best_rule.map(|r| r.rule_id),
                    matched_approval_id: None,
                    hook_outcome: Some(hook_outcome),
                };
            }
            return PolicyDecision {
                kind: PolicyDecisionKind::Ask,
                reason: hook_outcome
                    .ask_reason
                    .clone()
                    .unwrap_or_else(|| "scoped_rule_requires_approval".to_string()),
                non_escalatable: false,
                effective_args_digest: effective_digest,
                effective_args: req.args,
                policy_revision: current_rev,
                matched_rule_id: best_rule.map(|r| r.rule_id),
                matched_approval_id: None,
                hook_outcome: Some(hook_outcome),
            };
        }

        if let Some(ref rule) = best_rule {
            if rule.effect == RuleEffect::Allow {
                return PolicyDecision {
                    kind: PolicyDecisionKind::Allow,
                    reason: format!("allowed_by_scoped_rule:{}", rule.rule_id),
                    non_escalatable: false,
                    effective_args_digest: effective_digest,
                    effective_args: req.args,
                    policy_revision: current_rev,
                    matched_rule_id: Some(rule.rule_id.clone()),
                    matched_approval_id: None,
                    hook_outcome: Some(hook_outcome),
                };
            }
        }

        // 7. Default mode policy
        match req.snapshot.mode {
            PermissionMode::ReadOnly | PermissionMode::PlanOnly => {
                if req.action == PolicyAction::Read {
                    PolicyDecision {
                        kind: PolicyDecisionKind::Allow,
                        reason: "readonly_action_permitted".to_string(),
                        non_escalatable: false,
                        effective_args_digest: effective_digest,
                        effective_args: req.args,
                        policy_revision: current_rev,
                        matched_rule_id: None,
                        matched_approval_id: None,
                        hook_outcome: Some(hook_outcome),
                    }
                } else {
                    PolicyDecision {
                        kind: PolicyDecisionKind::Deny,
                        reason: format!("mode_{:?}_blocks_{:?}", req.snapshot.mode, req.action),
                        non_escalatable: false,
                        effective_args_digest: effective_digest,
                        effective_args: req.args,
                        policy_revision: current_rev,
                        matched_rule_id: None,
                        matched_approval_id: None,
                        hook_outcome: Some(hook_outcome),
                    }
                }
            }
            PermissionMode::StandardAsk => {
                if !req.action.is_high_risk() {
                    PolicyDecision {
                        kind: PolicyDecisionKind::Allow,
                        reason: "low_risk_read_allowed".to_string(),
                        non_escalatable: false,
                        effective_args_digest: effective_digest,
                        effective_args: req.args,
                        policy_revision: current_rev,
                        matched_rule_id: None,
                        matched_approval_id: None,
                        hook_outcome: Some(hook_outcome),
                    }
                } else if req.snapshot.approval_channel == ApprovalChannelState::HeadlessUnavailable {
                    PolicyDecision {
                        kind: PolicyDecisionKind::Deny,
                        reason: "high_risk_action_denied_without_approval_channel".to_string(),
                        non_escalatable: false,
                        effective_args_digest: effective_digest,
                        effective_args: req.args,
                        policy_revision: current_rev,
                        matched_rule_id: None,
                        matched_approval_id: None,
                        hook_outcome: Some(hook_outcome),
                    }
                } else {
                    PolicyDecision {
                        kind: PolicyDecisionKind::Ask,
                        reason: format!("standard_ask_for_{:?}", req.action),
                        non_escalatable: false,
                        effective_args_digest: effective_digest,
                        effective_args: req.args,
                        policy_revision: current_rev,
                        matched_rule_id: None,
                        matched_approval_id: None,
                        hook_outcome: Some(hook_outcome),
                    }
                }
            }
            PermissionMode::ScopedAuto => PolicyDecision {
                kind: PolicyDecisionKind::Allow,
                reason: "scoped_auto_within_ceiling".to_string(),
                non_escalatable: false,
                effective_args_digest: effective_digest,
                effective_args: req.args,
                policy_revision: current_rev,
                matched_rule_id: None,
                matched_approval_id: None,
                hook_outcome: Some(hook_outcome),
            },
        }
    }

    fn consume_matching_approval(
        &self,
        req: &PolicyEvaluationInput,
        digest: &str,
        now: DateTime<Utc>,
    ) -> Option<ApprovalRecord> {
        let mut guard = self.approvals.write().ok()?;
        for app in guard.iter_mut() {
            if app.matches_request(req, digest, now) {
                if app.decision == ApprovalDecision::AllowOnce {
                    app.consumed = true;
                }
                return Some(app.clone());
            }
        }
        None
    }
}
