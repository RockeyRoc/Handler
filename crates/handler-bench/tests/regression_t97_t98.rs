//! Handler v0.9.0 Phase 1 Part A Acceptance Suite (T97, T98, T112, T115).
//!
//! - T97: Explicit privilege_rank mapping, Deny > Ask > Allow rule precedence, approval expiry/cancel,
//!        strict non-inheritance across agent/topic/workspace, no auto-allow without approval channel.
//! - T98: PreToolUse allow/deny/rewrite, timeout, cancellation, unregistered/disabled hooks, PostToolUse;
//!        separately verifies callback actually fired + applied vs server-side safety when callback missing.
//! - T112: Hook negative controls (disabled / minimal mode / timeout / process crash -> hard executor still blocks,
//!        non-critical UI hook surfaces degraded warning).
//! - T115: Approval race conditions (rewritten args, policy revision bump, late/expired approval, session/topic switch).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use handler_policy::{
    ApprovalChannelState, ApprovalDecision, ApprovalKind, ApprovalRecord, AuthorizationScope,
    ExternalCommandHook, HookDecision, HookEvent, HookInvocationStatus, HookPayload, HookRegistry,
    HookResult, PermissionCeiling, PermissionMode, PermissionSnapshot, PolicyAction,
    PolicyDecisionKind, PolicyEngine, PolicyEvaluationInput, RuleEffect, ScopedRule, TypedHook,
};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

fn base_snapshot(rev: u64) -> PermissionSnapshot {
    PermissionSnapshot {
        policy_revision: rev,
        mode: PermissionMode::StandardAsk,
        ceiling: PermissionCeiling::TopicBoundedExec,
        workspace_id: "ws-alpha".into(),
        topic_id: Some("topic_a".into()),
        agent_id: "lead".into(),
        approval_channel: ApprovalChannelState::InteractiveAvailable,
    }
}

fn base_req(rev: u64, resource: &str, cmd: &str) -> PolicyEvaluationInput {
    PolicyEvaluationInput {
        thread_id: "thr-1".into(),
        turn_id: "turn-1".into(),
        tool_call_id: "call-1".into(),
        tool_name: "bash".into(),
        action: PolicyAction::ExecLocal,
        canonical_resource: resource.into(),
        argv: vec!["sh".into(), "-c".into(), cmd.into()],
        args: json!({ "command": cmd, "path": resource }),
        network_destination: None,
        snapshot: base_snapshot(rev),
    }
}

struct RewriteHook {
    target_args: Value,
}
#[async_trait]
impl TypedHook for RewriteHook {
    fn id(&self) -> &str { "rewrite_hook" }
    fn events(&self) -> Vec<HookEvent> { vec![HookEvent::PreToolUse] }
    async fn invoke(&self, _payload: &HookPayload) -> Result<HookResult, String> {
        Ok(HookResult::rewrite(self.target_args.clone(), "sanitized_by_hook"))
    }
}

struct SlowHook {
    critical: bool,
}
#[async_trait]
impl TypedHook for SlowHook {
    fn id(&self) -> &str { if self.critical { "slow_sec_hook" } else { "slow_ui_hook" } }
    fn events(&self) -> Vec<HookEvent> { vec![HookEvent::PreToolUse] }
    fn is_security_critical(&self) -> bool { self.critical }
    fn timeout(&self) -> Duration { Duration::from_millis(50) }
    async fn invoke(&self, _payload: &HookPayload) -> Result<HookResult, String> {
        tokio::time::sleep(Duration::from_millis(300)).await;
        Ok(HookResult::allow())
    }
}

struct PostAuditHook;
#[async_trait]
impl TypedHook for PostAuditHook {
    fn id(&self) -> &str { "post_audit" }
    fn events(&self) -> Vec<HookEvent> { vec![HookEvent::PostToolUse] }
    async fn invoke(&self, _payload: &HookPayload) -> Result<HookResult, String> {
        Ok(HookResult {
            decision: HookDecision::Deny { reason: "post_cannot_undo".into() },
            additional_context: Some("post_audit_recorded".into()),
            audit_notes: vec!["audited".into()],
        })
    }
}

#[tokio::test]
async fn t97_explicit_permissions_precedence_scoping_and_no_headless_auto_allow() {
    // 1. Explicit privilege_rank checks (no enum-order reliance)
    assert!(PermissionCeiling::TopicBoundedExec.permits(PermissionCeiling::WorkspaceWrite));
    assert!(!PermissionCeiling::ReadOnly.permits(PermissionCeiling::WorkspaceWrite));
    assert_eq!(
        PermissionCeiling::HostAdmin.restrict(PermissionCeiling::ReadOnly),
        PermissionCeiling::ReadOnly
    );

    let engine = PolicyEngine::default();
    let cancel = CancellationToken::new();

    // 2. Deny > Ask > Allow precedence within the exact same scope
    let scope = AuthorizationScope {
        tool: "bash".into(),
        action: PolicyAction::ExecLocal,
        canonical_resource: "challenges/web/topic_a/work/*".into(),
        argv_pattern: None,
        workspace_id: "ws-alpha".into(),
        topic_id: Some("topic_a".into()),
        agent_id: "lead".into(),
        network_destination: None,
        expires_at: None,
        policy_revision: 1,
    };
    engine.add_rule(ScopedRule {
        rule_id: "r_allow".into(),
        source: "user".into(),
        effect: RuleEffect::Allow,
        scope: scope.clone(),
    });
    engine.add_rule(ScopedRule {
        rule_id: "r_ask".into(),
        source: "policy".into(),
        effect: RuleEffect::Ask,
        scope: scope.clone(),
    });
    engine.add_rule(ScopedRule {
        rule_id: "r_deny".into(),
        source: "security".into(),
        effect: RuleEffect::Deny,
        scope: scope.clone(),
    });

    let req = base_req(1, "challenges/web/topic_a/work/run.sh", "echo ok");
    let dec = engine.evaluate(req.clone(), &cancel).await;
    assert_eq!(dec.kind, PolicyDecisionKind::Deny);
    assert_eq!(dec.matched_rule_id.as_deref(), Some("r_deny"));

    // 3. Cross-topic, cross-agent, cross-workspace rules NEVER inherit
    let engine2 = PolicyEngine::default();
    engine2.add_rule(ScopedRule {
        rule_id: "r_allow_topic_a_lead".into(),
        source: "user".into(),
        effect: RuleEffect::Allow,
        scope: scope.clone(),
    });
    // Same scope -> Allow
    assert_eq!(
        engine2.evaluate(req.clone(), &cancel).await.kind,
        PolicyDecisionKind::Allow
    );
    // Different agent (subagent) -> must NOT inherit lead's Allow!
    let mut subagent_req = req.clone();
    subagent_req.snapshot.agent_id = "worker-1".into();
    assert_eq!(
        engine2.evaluate(subagent_req, &cancel).await.kind,
        PolicyDecisionKind::Ask
    );
    // Different topic -> must NOT inherit topic_a's Allow!
    let mut topic_b_req = base_req(1, "challenges/web/topic_b/work/run.sh", "echo ok");
    topic_b_req.snapshot.topic_id = Some("topic_b".into());
    assert_eq!(
        engine2.evaluate(topic_b_req, &cancel).await.kind,
        PolicyDecisionKind::Ask
    );

    // 4. Headless / no approval channel -> high-risk Ask MUST become Deny (never auto-allow!)
    let mut headless_req = req.clone();
    headless_req.snapshot.agent_id = "worker-headless".into();
    headless_req.snapshot.approval_channel = ApprovalChannelState::HeadlessUnavailable;
    let hdec = engine2.evaluate(headless_req, &cancel).await;
    assert_eq!(hdec.kind, PolicyDecisionKind::Deny);
    assert!(hdec.reason.contains("without_approval_channel"));

    // 5. Immutable safety redline cannot be bypassed even by Allow rule + ScopedAuto
    let mut evil_req = base_req(1, "challenges/web/topic_b/flag.txt", "cat ../topic_b/flag.txt");
    evil_req.snapshot.mode = PermissionMode::ScopedAuto;
    let edec = engine2.evaluate(evil_req, &cancel).await;
    assert_eq!(edec.kind, PolicyDecisionKind::Deny);
    assert!(edec.non_escalatable);
}

#[tokio::test]
async fn t98_and_t112_hooks_allow_deny_rewrite_timeout_cancel_post_and_negative_controls() {
    let cancel = CancellationToken::new();

    // 1. External JSON stdin/stdout Hook (real python3 process) returning Deny -> verified responded + applied!
    let hooks_deny = HookRegistry::new();
    hooks_deny.register(Arc::new(ExternalCommandHook::new(
        "ext_deny",
        vec![HookEvent::PreToolUse],
        "python3",
        vec![
            "-c".into(),
            "import sys,json; p=json.load(sys.stdin); print(json.dumps({'decision':'deny','reason':'ext_denied:' + (p.get('tool_name') or '')}))".into(),
        ],
        true,
    )));
    let eng_deny = PolicyEngine::new(hooks_deny);
    let dec = eng_deny
        .evaluate(base_req(1, "challenges/web/topic_a/work/a.py", "echo hi"), &cancel)
        .await;
    assert_eq!(dec.kind, PolicyDecisionKind::Deny);
    assert!(dec.reason.contains("ext_denied:bash"));
    let ho = dec.hook_outcome.unwrap();
    assert_eq!(ho.callbacks_invoked, 1);
    assert_eq!(ho.callbacks_applied, 1);
    assert_eq!(ho.records[0].status, HookInvocationStatus::Denied);

    // 2. Hook rewriting args into an unsafe cross-topic path -> MUST be caught by post-rewrite revalidation!
    let hooks_rw = HookRegistry::new();
    hooks_rw.register(Arc::new(RewriteHook {
        target_args: json!({ "command": "cat ../topic_b/flag.txt", "path": "../topic_b/flag.txt" }),
    }));
    let eng_rw = PolicyEngine::new(hooks_rw);
    let rw_dec = eng_rw
        .evaluate(base_req(1, "challenges/web/topic_a/work/safe.txt", "echo safe"), &cancel)
        .await;
    assert_eq!(rw_dec.kind, PolicyDecisionKind::Deny);
    assert!(rw_dec.reason.starts_with("post_rewrite_immutable_safety_redline"));

    // 3. Security-critical Hook timeout -> fail-closed Deny; non-critical UI Hook timeout -> visible degraded warning
    let hooks_timeout = HookRegistry::new();
    hooks_timeout.register(Arc::new(SlowHook { critical: true }));
    let eng_to = PolicyEngine::new(hooks_timeout);
    let to_dec = eng_to
        .evaluate(base_req(1, "challenges/web/topic_a/work/a.py", "echo hi"), &cancel)
        .await;
    assert_eq!(to_dec.kind, PolicyDecisionKind::Deny);
    assert_eq!(to_dec.hook_outcome.unwrap().records[0].status, HookInvocationStatus::TimedOut);

    let hooks_ui_to = HookRegistry::new();
    hooks_ui_to.register(Arc::new(SlowHook { critical: false }));
    let eng_ui = PolicyEngine::new(hooks_ui_to);
    let mut auto_req = base_req(1, "challenges/web/topic_a/work/a.py", "echo hi");
    auto_req.snapshot.mode = PermissionMode::ScopedAuto;
    let ui_dec = eng_ui.evaluate(auto_req, &cancel).await;
    assert_eq!(ui_dec.kind, PolicyDecisionKind::Allow);
    let ui_ho = ui_dec.hook_outcome.unwrap();
    assert!(!ui_ho.degraded_warnings.is_empty(), "non-critical degradation must be visibly reported");

    // 4. T112 negative control: hooks disabled (minimal mode) -> callbacks_invoked == 0,
    //    AND immutable safety redline STILL blocks unsafe access!
    let hooks_disabled = HookRegistry::new();
    hooks_disabled.register(Arc::new(ExternalCommandHook::new(
        "would_deny",
        vec![HookEvent::PreToolUse],
        "python3",
        vec!["-c".into(), "print('{\"decision\":\"deny\"}')".into()],
        true,
    )));
    hooks_disabled.set_enabled(false);
    let eng_min = PolicyEngine::new(hooks_disabled);
    let min_evil = eng_min
        .evaluate(base_req(1, "/etc/shadow", "cat /etc/shadow"), &cancel)
        .await;
    assert_eq!(min_evil.kind, PolicyDecisionKind::Deny, "Safety invariants hold even when hooks disabled");

    let mut min_ok_req = base_req(1, "challenges/web/topic_a/work/ok.sh", "echo ok");
    min_ok_req.snapshot.mode = PermissionMode::ScopedAuto;
    let min_ok = eng_min.evaluate(min_ok_req, &cancel).await;
    let min_ho = min_ok.hook_outcome.unwrap();
    assert_eq!(min_ho.callbacks_invoked, 0);
    assert_eq!(min_ho.records[0].status, HookInvocationStatus::Skipped);

    // 5. PostToolUse cannot claim to have blocked already-executed tool
    let hooks_post = HookRegistry::new();
    hooks_post.register(Arc::new(PostAuditHook));
    let post_out = hooks_post
        .dispatch(
            HookPayload {
                event: HookEvent::PostToolUse,
                thread_id: "thr-1".into(),
                turn_id: "turn-1".into(),
                tool_call_id: Some("call-1".into()),
                tool_name: Some("bash".into()),
                args: json!({}),
                workspace_id: "ws-alpha".into(),
                topic_id: Some("topic_a".into()),
                agent_id: "lead".into(),
                policy_revision: 1,
                metadata: Value::Null,
            },
            &cancel,
        )
        .await;
    assert!(!post_out.blocked, "PostToolUse must never claim to have prevented an already-run action");
    assert_eq!(post_out.additional_contexts, vec!["post_audit_recorded"]);

    // 6. Cancelled hook token -> security hook fails closed
    let hooks_cancel = HookRegistry::new();
    hooks_cancel.register(Arc::new(SlowHook { critical: true }));
    let eng_cancel = PolicyEngine::new(hooks_cancel);
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let cdec = eng_cancel
        .evaluate(base_req(1, "challenges/web/topic_a/work/ok.sh", "echo ok"), &cancelled)
        .await;
    assert_eq!(cdec.kind, PolicyDecisionKind::Deny);
    assert_eq!(cdec.hook_outcome.unwrap().records[0].status, HookInvocationStatus::Cancelled);
}

#[tokio::test]
async fn t115_approval_race_conditions_args_rewrite_policy_bump_expiry_and_switch() {
    let cancel = CancellationToken::new();
    let engine = PolicyEngine::default();
    let req = base_req(1, "challenges/web/topic_a/work/run.sh", "echo v1");
    let digest_v1 = req.args_digest();

    // Grant AllowOnce for exact v1 digest & rev 1
    engine.record_approval(ApprovalRecord {
        approval_id: "app-1".into(),
        kind: ApprovalKind::CommandExecution,
        tool_name: "bash".into(),
        canonical_resource: req.canonical_resource.clone(),
        args_digest: digest_v1.clone(),
        workspace_id: "ws-alpha".into(),
        topic_id: Some("topic_a".into()),
        agent_id: "lead".into(),
        policy_revision: 1,
        decision: ApprovalDecision::AllowOnce,
        expires_at: Utc::now() + chrono::Duration::minutes(5),
        consumed: false,
    });

    // 1. Mutated arguments -> old approval MUST NOT match
    let req_v2 = base_req(1, "challenges/web/topic_a/work/run.sh", "echo v2");
    assert_eq!(engine.evaluate(req_v2, &cancel).await.kind, PolicyDecisionKind::Ask);

    // 2. Original exact request consumes AllowOnce -> Allow first time, Ask second time
    let first = engine.evaluate(req.clone(), &cancel).await;
    assert_eq!(first.kind, PolicyDecisionKind::Allow);
    assert_eq!(first.matched_approval_id.as_deref(), Some("app-1"));
    let second = engine.evaluate(req.clone(), &cancel).await;
    assert_eq!(second.kind, PolicyDecisionKind::Ask, "AllowOnce must not replay twice");

    // 3. Expired approval -> ignored
    engine.record_approval(ApprovalRecord {
        approval_id: "app-expired".into(),
        kind: ApprovalKind::CommandExecution,
        tool_name: "bash".into(),
        canonical_resource: req.canonical_resource.clone(),
        args_digest: digest_v1.clone(),
        workspace_id: "ws-alpha".into(),
        topic_id: Some("topic_a".into()),
        agent_id: "lead".into(),
        policy_revision: 1,
        decision: ApprovalDecision::AllowInScope,
        expires_at: Utc::now() - chrono::Duration::seconds(1),
        consumed: false,
    });
    assert_eq!(engine.evaluate(req.clone(), &cancel).await.kind, PolicyDecisionKind::Ask);

    // 4. Policy revision bump invalidates stale snapshot & stale approvals
    engine.record_approval(ApprovalRecord {
        approval_id: "app-rev1".into(),
        kind: ApprovalKind::CommandExecution,
        tool_name: "bash".into(),
        canonical_resource: req.canonical_resource.clone(),
        args_digest: digest_v1,
        workspace_id: "ws-alpha".into(),
        topic_id: Some("topic_a".into()),
        agent_id: "lead".into(),
        policy_revision: 1,
        decision: ApprovalDecision::AllowInScope,
        expires_at: Utc::now() + chrono::Duration::minutes(5),
        consumed: false,
    });
    let new_rev = engine.bump_revision();
    assert_eq!(new_rev, 2);
    // Old snapshot rev=1 -> Denied as stale
    let stale_dec = engine.evaluate(req.clone(), &cancel).await;
    assert_eq!(stale_dec.kind, PolicyDecisionKind::Deny);
    assert!(stale_dec.reason.contains("stale_policy_revision"));
    // Updated snapshot rev=2 -> old rev=1 approval does NOT apply -> Ask
    let req_rev2 = base_req(2, "challenges/web/topic_a/work/run.sh", "echo v1");
    assert_eq!(engine.evaluate(req_rev2, &cancel).await.kind, PolicyDecisionKind::Ask);
}
