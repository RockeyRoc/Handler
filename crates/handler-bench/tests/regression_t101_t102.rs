//! Handler v0.9.0 Phase 2 Part A Acceptance Suite (T101, T102, T111, T113, T114, T116).

use std::collections::BTreeMap;
use std::fs;

use chrono::{Duration, Utc};
use handler_memory::{
    AgentMemoryScope, AgentMemoryStore, BlobExternalizer, CompactionBudgetConfig,
    CompactionInputItem, ContextCompactor, CrashJournal, CrashPhase, FileCheckpointStore,
    MemoryIndexBudget, MemoryWriteStatus, ReconcileAction, TopicMemoryStore,
    TwoPhaseMemoryConsolidator,
};
use handler_memory::compaction::CompactionItemKind;
use handler_policy::PermissionCeiling;
use handler_protocol::{
    methods, normalize_rpc_method, ProtocolError, ProtocolSessionStore, ThreadItemPayload,
    TurnStatus,
};
use tempfile::TempDir;

#[test]
fn t101_and_t114_scoped_memory_budget_fault_rebuild_leases_and_revocation() {
    let tmp = TempDir::new().unwrap();
    let topic_dir = tmp.path().join("topic_a");

    // 1. Tight budget test (max 8 lines, 2048 bytes) — verifies truncation without injecting bodies
    let mut store = TopicMemoryStore::open(
        "topic_a",
        &topic_dir,
        MemoryIndexBudget {
            max_lines: 8,
            max_bytes: 2048,
        },
    )
    .unwrap();

    for i in 0..12 {
        let body = format!("SECRET_FULL_BODY_{i}_SHOULD_NOT_BE_IN_INDEX");
        let st = store
            .write_note(
                "topic_a",
                &format!("note_{i:02}"),
                &format!("Note {i}"),
                &format!("Short summary {i}"),
                &body,
                true,
                Some(format!("ev_hash_{i}")),
            )
            .unwrap();
        assert!(matches!(st, MemoryWriteStatus::Committed { index_updated: true, .. }));
    }

    let idx = store.load_startup_index("topic_a").unwrap();
    assert!(idx.lines().count() <= 8, "Index must obey max_lines budget");
    assert!(idx.len() <= 2048, "Index must obey max_bytes budget");
    assert!(!idx.contains("SECRET_FULL_BODY_"), "Topic bodies must NOT be dumped into startup index");

    // On-demand read retrieves full body for authorized scope, rejects unauthorized scope
    let full = store.read_topic_note("topic_a", "note_00").unwrap().unwrap();
    assert!(full.body.contains("SECRET_FULL_BODY_0"));
    assert!(store.read_topic_note("topic_b", "note_00").is_err());
    assert!(store.load_startup_index("topic_b").is_err());
    assert!(store.write_note("topic_b", "x", "t", "s", "b", false, None).is_err());

    // Verified/Confirmed note without evidence_hash must fail
    assert!(store.write_note("topic_a", "bad", "t", "s", "b", true, None).is_err());

    // 2. T114 Fault injection: body succeeds while index update fails -> IndexNotUpdated -> rebuild recovers!
    store.inject_index_write_failure_once();
    let partial = store
        .write_note(
            "topic_a",
            "note_fault",
            "Fault Note",
            "Written before index failed",
            "Full fault body",
            true,
            Some("ev_fault".into()),
        )
        .unwrap();
    assert!(matches!(partial, MemoryWriteStatus::IndexNotUpdated { .. }));
    // Note file actually exists on disk (not misrepresented as no side effect)
    assert!(store.read_topic_note("topic_a", "note_fault").unwrap().is_some());
    // Rebuilding index deterministically includes note_fault
    let rebuilt = store.rebuild_index_from_topics().unwrap();
    assert!(rebuilt.contains("note_fault"));

    // 3. Deletion & share revocation immediately propagate out of index & cache
    assert!(store.revoke_sharing("topic_a", "note_fault").unwrap());
    assert!(store.read_topic_note("topic_a", "note_fault").unwrap().is_none());
    assert!(!store.load_startup_index("topic_a").unwrap().contains("note_fault"));
    assert!(store.delete_note("topic_a", "note_11").unwrap());
    assert!(!store.load_startup_index("topic_a").unwrap().contains("note_11"));

    // Disabled store returns empty index & blocks writes
    store.set_enabled(false);
    assert!(store.load_startup_index("topic_a").unwrap().is_empty());
    assert!(store.write_note("topic_a", "n", "t", "s", "b", false, None).is_err());

    // 4. AgentMemory rejects flags and raw credentials
    let mut amem = AgentMemoryStore::new("recon-specialist", AgentMemoryScope::Project);
    assert!(amem.write_reusable_experience("tip", "Check /robots.txt first").is_ok());
    assert!(amem.write_reusable_experience("bad1", "flag{do_not_leak_to_agent_mem}").is_err());
    let fake_pem_header = concat!("-----BEGIN ", "PRIVATE KEY-----");
    assert!(amem.write_reusable_experience("bad2", fake_pem_header).is_err());

    // 5. Two-phase consolidation: lock contention + expired lease fence rejection + clean commit
    let lock_dir = tmp.path().join("external_locks");
    let mem_ws = tmp.path().join("mem_ws");
    let mut cons = TwoPhaseMemoryConsolidator::new(&lock_dir, &mem_ws).unwrap();
    let now = Utc::now();
    let lease1 = cons.acquire_lease("worker-1", Duration::seconds(60), now).unwrap();
    // Concurrent worker blocked by active lease
    assert!(cons.acquire_lease("worker-2", Duration::seconds(60), now).is_err());
    // Expired lease commit rejected
    let mut diff = BTreeMap::new();
    diff.insert("lesson_1".into(), "Use parameterized probes".into());
    assert!(cons.commit_candidate_diff(&lease1, &diff, now + Duration::seconds(120)).is_err());
    // New worker takes over after expiry with higher fence; old lease1 still rejected even if time rewound
    let lease2 = cons.acquire_lease("worker-2", Duration::seconds(60), now + Duration::seconds(120)).unwrap();
    assert!(lease2.fence_token > lease1.fence_token);
    assert!(cons.commit_candidate_diff(&lease1, &diff, now + Duration::seconds(10)).is_err());
    let rcpt = cons.commit_candidate_diff(&lease2, &diff, now + Duration::seconds(130)).unwrap();
    assert_eq!(rcpt.baseline_revision, lease2.fence_token);
    assert_eq!(rcpt.merged_keys, vec!["lesson_1"]);
}

#[test]
fn t102_compaction_blob_externalization_anchors_atomic_pairs_and_circuit_breaker() {
    let tmp = TempDir::new().unwrap();

    // 1. Large output externalized to blobs/<sha256> BEFORE pointer returned
    let ext = BlobExternalizer::new(tmp.path()).unwrap();
    let big_output = "A".repeat(25_000);
    let ptr = ext.externalize_if_large(&big_output, Some(0), 20_000).unwrap().unwrap();
    assert_eq!(ptr.byte_len, 25_000);
    assert_eq!(ext.read_blob(&ptr.sha256).unwrap(), big_output);

    // 2. Compactor retains all required anchors & atomic call/result pairs
    let budget = CompactionBudgetConfig {
        model_window_tokens: 1_000,
        system_prompt_tokens: 200,
        tool_catalog_tokens: 100,
        output_reserve_tokens: 200,
        safety_margin_tokens: 100, // effective = 400
        large_output_blob_threshold_bytes: 20_000,
        max_consecutive_failures: 3,
    };
    assert_eq!(budget.effective_window_tokens(), 400);

    let items = vec![
        CompactionInputItem { id: "g1".into(), kind: CompactionItemKind::Goal, tool_call_id: None, content: "Audit login".into(), estimated_tokens: 50 },
        CompactionInputItem { id: "c1".into(), kind: CompactionItemKind::ConfirmedEvidence, tool_call_id: None, content: "SQLi confirmed".into(), estimated_tokens: 50 },
        CompactionInputItem { id: "e1".into(), kind: CompactionItemKind::ExcludedEvidence, tool_call_id: None, content: "XSS false positive".into(), estimated_tokens: 50 },
        CompactionInputItem { id: "u1".into(), kind: CompactionItemKind::UserConstraint, tool_call_id: None, content: "Do not touch prod DB".into(), estimated_tokens: 50 },
        CompactionInputItem { id: "h1".into(), kind: CompactionItemKind::HistoricalOutput, tool_call_id: Some("old_call".into()), content: "old call".into(), estimated_tokens: 150 },
        CompactionInputItem { id: "h2".into(), kind: CompactionItemKind::HistoricalOutput, tool_call_id: Some("old_call".into()), content: "old result".into(), estimated_tokens: 150 },
        CompactionInputItem { id: "p1".into(), kind: CompactionItemKind::PendingToolCall, tool_call_id: Some("pending_call".into()), content: "pending call".into(), estimated_tokens: 60 },
        CompactionInputItem { id: "l1".into(), kind: CompactionItemKind::ActiveTaskLease, tool_call_id: None, content: "lane_1 lease".into(), estimated_tokens: 40 },
        CompactionInputItem { id: "err1".into(), kind: CompactionItemKind::RecentError, tool_call_id: None, content: "429 throttled".into(), estimated_tokens: 40 },
        CompactionInputItem { id: "last_call".into(), kind: CompactionItemKind::HistoricalOutput, tool_call_id: Some("latest_pair".into()), content: "latest call".into(), estimated_tokens: 40 },
        CompactionInputItem { id: "last_res".into(), kind: CompactionItemKind::HistoricalOutput, tool_call_id: Some("latest_pair".into()), content: "latest result".into(), estimated_tokens: 40 },
    ];

    let mut compactor = ContextCompactor::new(budget);
    let res = compactor.compact_with_summarizer(&items, |pruned| {
        Ok(format!("Compacted {} historical items", pruned.len()))
    });
    assert!(res.compacted);
    assert_eq!(res.pruned_count, 2); // old_call pair pruned cleanly together
    let kept_ids: Vec<&str> = res.kept_items.iter().map(|i| i.id.as_str()).collect();
    for must_have in ["g1", "c1", "e1", "u1", "p1", "l1", "err1", "last_call", "last_res"] {
        assert!(kept_ids.contains(&must_have), "Must retain anchor/pair {must_have}");
    }

    // 3. 3-consecutive-failure circuit breaker trips cleanly & refuses infinite retries
    let mut failing_compactor = ContextCompactor::new(budget);
    let r1 = failing_compactor.compact_with_summarizer(&items, |_| Err("api 503".into()));
    assert!(!r1.circuit_breaker_tripped);
    let r2 = failing_compactor.compact_with_summarizer(&items, |_| Err("api 503".into()));
    assert!(!r2.circuit_breaker_tripped);
    let r3 = failing_compactor.compact_with_summarizer(&items, |_| Err("api 503".into()));
    assert!(r3.circuit_breaker_tripped);
    let mut called_after_trip = false;
    let r4 = failing_compactor.compact_with_summarizer(&items, |_| {
        called_after_trip = true;
        Ok("should not run".into())
    });
    assert!(r4.circuit_breaker_tripped);
    assert!(!called_after_trip, "Circuit breaker must stop calling Summary API once tripped");
}

#[test]
fn t111_crash_consistency_six_fault_points_no_duplicate_external_writes() {
    let tmp = TempDir::new().unwrap();
    let jpath = tmp.path().join("crash_journal.jsonl");
    let journal = CrashJournal::open(&jpath).unwrap();

    // Fault Point 1: crashed right after IntentRecorded
    journal.append("op1_intent", true, CrashPhase::IntentRecorded, "planned POST /submit").unwrap();
    // Fault Point 2: crashed after ExecutionStarted on an external side effect -> MUST query, NOT blind-replay!
    journal.append("op2_exec", true, CrashPhase::ExecutionStarted, "sent POST /submit").unwrap();
    // Fault Point 3: crashed after ReceiptCommitted
    journal.append("op3_rcpt", true, CrashPhase::ReceiptCommitted, "got 200 OK").unwrap();
    // Fault Point 4: crashed after IndexUpdated
    journal.append("op4_idx", false, CrashPhase::IndexUpdated, "MEMORY.md updated").unwrap();
    // Fault Point 5: crashed after ConsolidationCommitted
    journal.append("op5_cons", false, CrashPhase::ConsolidationCommitted, "baseline diff written").unwrap();
    // Fault Point 6: completed MergeCommitted
    journal.append("op6_merge", false, CrashPhase::MergeCommitted, "lane merged").unwrap();

    // Restart & reconcile from persisted journal
    let restarted = CrashJournal::open(&jpath).unwrap();
    let rep = restarted.reconcile_after_crash().unwrap();
    assert_eq!(rep.duplicate_external_writes, 0);
    assert_eq!(rep.forged_completions, 0);
    assert_eq!(rep.actions["op1_intent"].1, ReconcileAction::AbortOrRetrySafeIntent);
    assert_eq!(rep.actions["op2_exec"].1, ReconcileAction::QueryExternalStateDoNotBlindReplay);
    assert_eq!(rep.actions["op3_rcpt"].1, ReconcileAction::ResumeDerivedStagesIdempotently);
    assert_eq!(rep.actions["op4_idx"].1, ReconcileAction::ResumeDerivedStagesIdempotently);
    assert_eq!(rep.actions["op5_cons"].1, ReconcileAction::ResumeDerivedStagesIdempotently);
    assert_eq!(rep.actions["op6_merge"].1, ReconcileAction::AlreadyComplete);
}

#[test]
fn t113_protocol_session_resume_fork_compact_steer_and_snapshot_toggle() {
    // Canonical compact method mapping
    assert_eq!(normalize_rpc_method("thread/compact"), methods::THREAD_COMPACT_START);
    assert_eq!(normalize_rpc_method("thread/compact/start"), "thread/compact/start");

    let store = ProtocolSessionStore::new();
    let pinned_thr = store.start_thread(
        "proj-1",
        Some("topic_a".into()),
        "ws-1",
        1,
        PermissionCeiling::TopicBoundedExec,
        true,
        Some("snap_v1".into()),
        "catalog_v1",
    );

    // Pinned prompt snapshot survives resume unchanged
    let resumed = store.resume_thread(&pinned_thr.thread_id, Some("snap_v2".into())).unwrap();
    assert_eq!(resumed.prompt_snapshot_sha256.as_deref(), Some("snap_v1"));

    // Unpinned prompt snapshot updates on resume
    let unpinned_thr = store.start_thread(
        "proj-1",
        Some("topic_a".into()),
        "ws-1",
        1,
        PermissionCeiling::TopicBoundedExec,
        false,
        Some("snap_v1".into()),
        "catalog_v1",
    );
    let resumed_u = store.resume_thread(&unpinned_thr.thread_id, Some("snap_v2".into())).unwrap();
    assert_eq!(resumed_u.prompt_snapshot_sha256.as_deref(), Some("snap_v2"));

    // Exclusive write lease blocks dual-track concurrent turn commit
    let turn = store.start_turn(&pinned_thr.thread_id, "handler-server", 1).unwrap();
    let conflict = store.start_turn(&pinned_thr.thread_id, "legacy-desktop", 1);
    assert!(matches!(conflict, Err(ProtocolError::WriteLeaseConflict { .. })));

    // Steer validates expected_turn_id and persists in turn history
    assert!(store.steer_turn(&pinned_thr.thread_id, "wrong_turn", "user", "hi").is_err());
    let steer = store.steer_turn(&pinned_thr.thread_id, &turn.turn_id, "side_chat", "focus on /admin").unwrap();
    assert_eq!(steer.expected_turn_id, turn.turn_id);
    assert_eq!(store.list_turns(&pinned_thr.thread_id)[0].steer_history.len(), 1);

    // Concrete ThreadItemPayload variants preserved
    store
        .append_item(
            &pinned_thr.thread_id,
            &turn.turn_id,
            ThreadItemPayload::ContextCompaction {
                compaction_id: "cmp-1".into(),
                kept_anchors: 5,
                pruned_items: 12,
                summary: "Compacted".into(),
            },
            "completed",
        )
        .unwrap();
    store.complete_turn(&pinned_thr.thread_id, &turn.turn_id, TurnStatus::Completed).unwrap();

    // Fork creates distinct thread_id, copies history, NEVER escalates ceiling, and sets workspace_isolated = false!
    let forked = store
        .fork_thread(&pinned_thr.thread_id, PermissionCeiling::HostAdmin, true)
        .unwrap();
    assert_ne!(forked.thread_id, pinned_thr.thread_id);
    assert_eq!(forked.parent_thread_id.as_deref(), Some(pinned_thr.thread_id.as_str()));
    assert_eq!(forked.permission_ceiling, PermissionCeiling::TopicBoundedExec);
    assert!(!forked.workspace_isolated, "Session fork must NOT be treated as workspace isolation");
    assert_eq!(store.list_items(&forked.thread_id).len(), 1);

    let archived = store.archive_thread(&forked.thread_id).unwrap();
    assert!(archived.archived);
}

#[test]
fn t116_file_rewind_restores_tracked_only_and_reports_untracked_lane_and_external_boundaries() {
    let tmp = TempDir::new().unwrap();
    let tracked_a = tmp.path().join("src/exploit.py");
    let untracked = tmp.path().join("scratch.log");
    let lane_file = tmp.path().join("work/lane_1/findings.md");
    fs::create_dir_all(tracked_a.parent().unwrap()).unwrap();
    fs::create_dir_all(lane_file.parent().unwrap()).unwrap();

    fs::write(&tracked_a, b"v1_original").unwrap();
    fs::write(&untracked, b"untracked_keep").unwrap();
    fs::write(&lane_file, b"subagent_lane_output").unwrap();

    let mut cp_store = FileCheckpointStore::new(tmp.path().to_path_buf());
    cp_store
        .capture(
            "cp-1",
            &["src/exploit.py", "src/new_helper.py"],
            vec!["POST https://api.target.local/submit_flag (external API — irreversible)".into()],
        )
        .unwrap();

    // Mutate tracked file and create a newly tracked file
    fs::write(&tracked_a, b"v2_mutated").unwrap();
    fs::write(tmp.path().join("src/new_helper.py"), b"created_later").unwrap();

    let report = cp_store
        .rewind("cp-1", &["scratch.log"], &["work/lane_1/findings.md"])
        .unwrap();

    assert_eq!(fs::read(&tracked_a).unwrap(), b"v1_original");
    assert!(!tmp.path().join("src/new_helper.py").exists());
    assert_eq!(fs::read(&untracked).unwrap(), b"untracked_keep");
    assert_eq!(fs::read(&lane_file).unwrap(), b"subagent_lane_output");
    assert_eq!(report.restored_tracked_files, vec!["src/exploit.py"]);
    assert_eq!(report.removed_newly_created_tracked_files, vec!["src/new_helper.py"]);
    assert_eq!(report.untouched_untracked_files, vec!["scratch.log"]);
    assert_eq!(report.subagent_lane_artifacts_preserved, vec!["work/lane_1/findings.md"]);
    assert_eq!(report.external_side_effects_not_rolled_back.len(), 1);
}
