//! Handler v0.9.0 Phase 4 Cross-Module Proofs (T118 Evidence Chain, T119 License Manifest, T120 Full E2E).

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use chrono::{Duration, Utc};
use handler_core::{
    plan_skill_router_injection, sha256_hex, FlagCandidateInput, FlagLifecycleStage,
    FlagSourceGuard, GlobalConfig, JudgeSource, ProjectMode, Verdict, Workspace,
};
use handler_exec::{
    ExecOutcomeKind, ExecutionPlan, IsolationLevel, NetworkRequest, SandboxRequest, TopicBoundary,
    TopicJailExecutor,
};
use handler_memory::{
    BlobExternalizer, CompactionBudgetConfig, CompactionInputItem, ContextCompactor, CrashJournal,
    CrashPhase, MemoryIndexBudget, MemoryWriteStatus, ReconcileAction, TopicMemoryStore,
};
use handler_memory::compaction::CompactionItemKind;
use handler_policy::{
    ApprovalChannelState, HookRegistry, PermissionCeiling, PermissionMode,
    PermissionSnapshot, PolicyAction, PolicyDecisionKind, PolicyEngine, PolicyEvaluationInput,
};
use handler_protocol::{
    EvidenceRecord, ProtocolSessionStore, ThreadItemPayload, TurnStatus,
};
use handler_runtime::HandlerRuntime;
use handler_server::{AppServer, RpcRequest, V080ControlPlane};
use handler_swarm::{
    AsyncOrchestrationHub, OrchestrationLayer, OutcomeVerification, TeamCoordinator,
};
use serde_json::json;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

#[test]
fn t118_evidence_chain_links_every_conclusion_and_blocks_report_text_self_proof() {
    let store = ProtocolSessionStore::new();
    let thr = store.start_thread(
        "proj-e2e",
        Some("topic_alpha".into()),
        "ws-e2e",
        1,
        PermissionCeiling::TopicBoundedExec,
        true,
        Some("snap_1".into()),
        "v0.9.0",
    );
    let turn = store.start_turn(&thr.thread_id, "handler-server", 1).unwrap();

    // Parent evidence: tool execution raw output
    let raw_out = "flag{verified_chain_123456}";
    let ev_parent = EvidenceRecord {
        evidence_id: "ev_exec_1".into(),
        parent_evidence_id: None,
        thread_id: thr.thread_id.clone(),
        turn_id: turn.turn_id.clone(),
        tool_call_id: "call_1".into(),
        attempt_id: "call_1:att_1".into(),
        producer: "handler-exec".into(),
        policy_revision: 1,
        input_hash: sha256_hex(b"python3 solve.py"),
        raw_output_hash: sha256_hex(raw_out.as_bytes()),
        scope: "topic:topic_alpha".into(),
        cleaned_up: true,
        timestamp: Utc::now().to_rfc3339(),
    };
    store.record_evidence(ev_parent.clone());

    // Derived evidence: JEV confirmation pointing to parent_evidence_id
    let ev_jev = EvidenceRecord {
        evidence_id: "ev_jev_1".into(),
        parent_evidence_id: Some(ev_parent.evidence_id.clone()),
        thread_id: thr.thread_id.clone(),
        turn_id: turn.turn_id.clone(),
        tool_call_id: "call_1".into(),
        attempt_id: "call_1:att_1".into(),
        producer: "handler-judge/jev".into(),
        policy_revision: 1,
        input_hash: ev_parent.raw_output_hash.clone(),
        raw_output_hash: sha256_hex(b"Verdict::Confirmed"),
        scope: "topic:topic_alpha".into(),
        cleaned_up: true,
        timestamp: Utc::now().to_rfc3339(),
    };
    store.record_evidence(ev_jev);

    let chain = store.list_evidence();
    assert_eq!(chain.len(), 2);
    assert_eq!(chain[1].parent_evidence_id.as_deref(), Some("ev_exec_1"));
    assert!(chain.iter().all(|e| e.cleaned_up && !e.raw_output_hash.is_empty()));

    // Negative control: narrative report text alone (`report_finding` meta tool) NEVER proves a Flag!
    let report_only = FlagSourceGuard::evaluate_flag_causal_chain(
        &FlagCandidateInput {
            tool_name: "report_finding",
            args: &json!({ "summary": "I found flag{fake_self_proclaimed_9999}" }),
            exit_code: Some(0),
            timed_out: false,
            output: "flag{fake_self_proclaimed_9999}",
            workspace_root: None,
            current_topic_id: Some("topic_alpha"),
            tool_cwd: None,
        },
        None,
    );
    assert_ne!(report_only.stage, FlagLifecycleStage::Confirmed);
    assert!(!report_only.provenance.eligible_for_jev);
    assert!(!report_only.memory_write_allowed);
}

#[test]
fn t119_license_provenance_manifest_exists_and_zero_unlicensed_sources_in_workspace() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert!(repo_root.join("LICENSE").is_file(), "Root Apache-2.0 LICENSE must exist");
    assert!(repo_root.join("NOTICE").is_file(), "Root NOTICE must exist");
    let manifest_path = repo_root.join("docs/V090_LICENSE_PROVENANCE.md");
    assert!(manifest_path.is_file(), "V090_LICENSE_PROVENANCE.md must exist");
    let manifest = fs::read_to_string(&manifest_path).unwrap();

    for crate_name in [
        "handler-policy",
        "handler-tools",
        "handler-exec",
        "handler-protocol",
        "handler-memory",
    ] {
        assert!(
            manifest.contains(crate_name),
            "License manifest must document `{crate_name}`"
        );
        let cargo_toml = fs::read_to_string(repo_root.join("crates").join(crate_name).join("Cargo.toml")).unwrap();
        assert!(cargo_toml.contains("license.workspace = true"));
    }

    // Verify no unlicensed/proprietary reference code markers were copied into any new crate
    for crate_name in ["handler-policy", "handler-tools", "handler-exec", "handler-protocol", "handler-memory"] {
        let src_dir = repo_root.join("crates").join(crate_name).join("src");
        for ent in fs::read_dir(&src_dir).unwrap().flatten() {
            if ent.path().extension().and_then(|s| s.to_str()) == Some("rs") {
                let code = fs::read_to_string(ent.path()).unwrap();
                assert!(!code.contains("claude-code-analysis"));
                assert!(!code.contains("All rights reserved"));
            }
        }
    }
}

#[tokio::test]
async fn t120_full_end_to_end_pipeline_request_to_subtask_policy_exec_jev_memory_recovery_cleanup() {
    let tmp = TempDir::new().unwrap();
    let ws = Workspace::init_with_mode(
        tmp.path(),
        "t120-e2e",
        None,
        None,
        ProjectMode::Ctf,
    )
    .unwrap();

    // 1. Authoritative single-core AppServer boot
    let cfg = GlobalConfig::load_or_default(&tmp.path().join("global.toml"));
    let runtime = HandlerRuntime::open(cfg, ws.clone(), None, None).unwrap();
    let v080 = V080ControlPlane::open_at(
        tmp.path().join("config.toml"),
        tmp.path().join("handler.db"),
        None,
        None,
    );
    let server = AppServer::new(runtime).with_v080(v080);

    let thr_resp = server
        .dispatch(RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(1)),
            method: "protocol/thread/start".into(),
            params: json!({ "project_id": "ctf-e2e", "workspace_id": "t120", "topic_id": "topic_e2e" }),
        })
        .await;
    let thread_id = thr_resp.result.unwrap()["thread_id"].as_str().unwrap().to_string();

    // 2. Skill exact trigger check (URL negative control -> 0 triggers)
    let skill_plan = plan_skill_router_injection(
        &[],
        "Analyze https://target.local/sqli for topic_e2e",
        &[],
        &[],
        ProjectMode::Ctf,
        1,
        0,
        1,
        &HashSet::new(),
    );
    assert!(skill_plan.selected.is_empty());

    // 3. Policy evaluation + PreToolUse hook (with negative control on cross-topic denied!)
    let cancel = CancellationToken::new();
    let policy = PolicyEngine::new(HookRegistry::new());
    let snap = PermissionSnapshot {
        policy_revision: policy.current_revision(),
        mode: PermissionMode::ScopedAuto,
        ceiling: PermissionCeiling::TopicBoundedExec,
        workspace_id: "t120".into(),
        topic_id: Some("topic_e2e".into()),
        agent_id: "worker_1".into(),
        approval_channel: ApprovalChannelState::InteractiveAvailable,
    };

    // Negative control: cross-topic read denied by PolicyEngine
    let bad_eval = policy
        .evaluate(
            PolicyEvaluationInput {
                thread_id: thread_id.clone(),
                turn_id: "turn_1".into(),
                tool_call_id: "call_bad".into(),
                tool_name: "bash".into(),
                action: PolicyAction::ExecLocal,
                canonical_resource: "challenges/web/other_topic/flag.txt".into(),
                argv: vec!["sh".into(), "-c".into(), "cat ../other_topic/flag.txt".into()],
                args: json!({"command": "cat ../other_topic/flag.txt"}),
                network_destination: None,
                snapshot: snap.clone(),
            },
            &cancel,
        )
        .await;
    assert_eq!(bad_eval.kind, PolicyDecisionKind::Deny);

    // Positive control: in-topic solver allowed
    let ok_eval = policy
        .evaluate(
            PolicyEvaluationInput {
                thread_id: thread_id.clone(),
                turn_id: "turn_1".into(),
                tool_call_id: "call_ok".into(),
                tool_name: "bash".into(),
                action: PolicyAction::ExecLocal,
                canonical_resource: "challenges/web/topic_e2e/work/solve.sh".into(),
                argv: vec!["sh".into(), "-c".into(), "echo flag{e2e_verified_token_7788}".into()],
                args: json!({"command": "echo flag{e2e_verified_token_7788}"}),
                network_destination: None,
                snapshot: snap.clone(),
            },
            &cancel,
        )
        .await;
    assert_eq!(ok_eval.kind, PolicyDecisionKind::Allow);

    // 4. Async subagent + lane isolation + TopicJail execution + Crash journal
    let topic_dir = tmp.path().join("challenges/web/topic_e2e");
    let ro_dir = topic_dir.join("attachments");
    let rw_dir = topic_dir.join("work");
    fs::create_dir_all(&ro_dir).unwrap();
    fs::create_dir_all(&rw_dir).unwrap();

    let mut hub = AsyncOrchestrationHub::new();
    let now = Utc::now();
    hub.start_task(
        "sub_1",
        "call_ok",
        "child_thr_e2e",
        OrchestrationLayer::L1Subagent,
        "solver_agent",
        "lane_1",
        Some(now + Duration::seconds(60)),
    );
    assert!(hub.deliver_parent_start_receipt("sub_1").unwrap());

    let journal = CrashJournal::open(&tmp.path().join(".handler/crash_journal.jsonl")).unwrap();
    journal.append("call_ok", false, CrashPhase::IntentRecorded, "start solve").unwrap();

    let exec = TopicJailExecutor::new();
    let boundary = TopicBoundary {
        workspace_root: tmp.path().to_path_buf(),
        topic_id: "topic_e2e".into(),
        attachments_ro_dir: ro_dir,
        writable_dir: rw_dir.clone(),
        lane_id: Some("1".into()),
    };
    #[cfg(windows)]
    let argv = vec![
        "cmd".into(),
        "/C".into(),
        "echo flag{e2e_verified_token_7788}".into(),
    ];
    #[cfg(not(windows))]
    let argv = vec![
        "sh".into(),
        "-c".into(),
        "echo flag{e2e_verified_token_7788}".into(),
    ];
    let plan = ExecutionPlan {
        call_id: "call_ok".into(),
        attempt_id: "call_ok:att_1".into(),
        canonical_args_digest: ExecutionPlan::compute_digest(&argv, &boundary, 1),
        argv,
        workspace_id: "t120".into(),
        policy_revision: 1,
        permission_snapshot: snap,
        sandbox: SandboxRequest {
            require_hard_isolation: false,
            allow_unisolated_fallback: true,
            topic_boundary: boundary,
        },
        network: NetworkRequest {
            allow_egress: false,
            allowed_targets: vec![],
            requested_urls: vec![],
        },
        timeout_ms: 3_000,
    };
    let attempt = exec.execute(&plan, &cancel).await;
    assert_eq!(attempt.outcome, ExecOutcomeKind::Succeeded);
    assert!(attempt.cleaned_up);
    // Record honest isolation status (never falsify HardOsTopicJail if unisolated)
    let _honest_iso: IsolationLevel = attempt.isolation_level;

    journal.append("call_ok", false, CrashPhase::ReceiptCommitted, &attempt.raw_output_hash).unwrap();

    // 5. FlagSourceGuard + independent JEV confirmation
    let jev = Verdict::Confirmed {
        source: JudgeSource::TypeSafeJev,
        confidence: 0.99,
        summary: "Independent JEV verified flag{e2e_verified_token_7788}".into(),
        evidence_path: "challenges/web/topic_e2e/work/evidence.txt".into(),
    };
    let causal = FlagSourceGuard::evaluate_flag_causal_chain(
        &FlagCandidateInput {
            tool_name: "bash",
            args: &json!({ "command": "echo flag{e2e_verified_token_7788}" }),
            exit_code: attempt.exit_code,
            timed_out: false,
            output: &attempt.stdout,
            workspace_root: Some(tmp.path()),
            current_topic_id: Some("topic_e2e"),
            tool_cwd: Some(&rw_dir),
        },
        Some(&jev),
    );
    assert_eq!(causal.stage, FlagLifecycleStage::Confirmed);
    assert!(causal.memory_write_allowed);

    // 6. Subagent lane write + audited merge + independent JEV task completion
    let mut team = TeamCoordinator::new(rw_dir.clone(), 4);
    let claim = team.claim_task("sub_1", "solver_agent", Duration::seconds(60), now).unwrap();
    team.write_in_lane(&claim, "1", "flag_evidence.txt", attempt.stdout.as_bytes(), now).unwrap();
    let merge = team
        .audited_merge_from_lane(&claim, "1", "flag_evidence.txt", "evidence.txt", "jev_judge", now)
        .unwrap();
    let done_task = hub
        .finish_task("sub_1", "evidence.txt", vec![merge.diff_sha256.clone()], Some("jev_judge"), true)
        .unwrap();
    assert_eq!(done_task.verification, OutcomeVerification::VerifiedByJev);

    // 7. Scoped TopicMemory write + Compaction + Blob externalization + Crash reconciliation
    let mem = TopicMemoryStore::open("topic_e2e", &topic_dir, MemoryIndexBudget::default()).unwrap();
    let mst = mem
        .write_note(
            "topic_e2e",
            "flag_confirmed",
            "Confirmed E2E Flag",
            "Verified by independent JEV",
            attempt.stdout.trim(),
            true,
            Some(attempt.raw_output_hash.clone()),
        )
        .unwrap();
    assert!(matches!(mst, MemoryWriteStatus::Committed { index_updated: true, .. }));
    journal.append("call_ok", false, CrashPhase::MergeCommitted, "e2e complete").unwrap();

    let ext = BlobExternalizer::new(&topic_dir).unwrap();
    assert!(ext.externalize_if_large(&attempt.stdout, Some(0), 20_000).unwrap().is_none());

    let mut comp = ContextCompactor::new(CompactionBudgetConfig::legacy_baseline_preset());
    let cres = comp.compact_with_summarizer(
        &[CompactionInputItem {
            id: "c1".into(),
            kind: CompactionItemKind::ConfirmedEvidence,
            tool_call_id: None,
            content: "Confirmed flag".into(),
            estimated_tokens: 20,
        }],
        |_| Ok("noop".into()),
    );
    assert!(!cres.circuit_breaker_tripped);

    let turn = server.protocol.start_turn(&thread_id, "handler-server", 1).unwrap();
    server
        .protocol
        .append_item(
            &thread_id,
            &turn.turn_id,
            ThreadItemPayload::CommandExecution {
                tool_call_id: "call_ok".into(),
                attempt_id: attempt.attempt_id,
                argv: plan.argv,
                exit_code: attempt.exit_code,
                status: "succeeded".into(),
                raw_output_hash: attempt.raw_output_hash,
                blob_ref: None,
            },
            "completed",
        )
        .unwrap();
    server.protocol.complete_turn(&thread_id, &turn.turn_id, TurnStatus::Completed).unwrap();

    let rec = journal.reconcile_after_crash().unwrap();
    assert_eq!(rec.actions["call_ok"].1, ReconcileAction::AlreadyComplete);
    assert_eq!(rec.duplicate_external_writes, 0);
}
