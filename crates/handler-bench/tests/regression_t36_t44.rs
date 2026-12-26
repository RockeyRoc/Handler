//! Handler v0.7.1 Acceptance & Regression Gates (`T36–T44`).
//!
//! - T36: WSL native path mapping, anti-double-write/nesting, NTFS ADS filtering, and `runs` table reconciliation.
//! - T37: Orthogonal `4 modes × 2 editable profiles` prompt assembly (8 combinations, hot-reload).
//! - T38: Memory hard isolation (`everywhere` forbids `finding/flag`), `FlagSourceGuard` blacklist & empty/fake filter.
//! - T39: Unified `submit_flag()` atomic ledger, 0ms local dedup, `submissions.jsonl`, and `409` auto-close.
//! - T40: Real-data 7-category (including `ai`) CTF board snapshot (no fake green on bare `completed`, dynamic denominator).
//! - T41: `ContestScheduler` dynamic scoring queue, 3-slot hard reservation, floating IP guard, 3x500 rebuild, tiered circuit breaker, AC auto-close, 30s brute timeout.
//! - T42: Destination-aware L2 CFI (authorized lab CIDR allowed; unauthorized external & sensitive paths blocked).
//! - T43: RE 4-primitive pruning (`<=5` tools), `<2ms` Banner→CVE auto-hint hook (`<=3` lines, cached), `memory_upsert` `success=1`.
//! - T44: `SharedMemoryEngine::clean_contaminated_memories()` (`handler doctor --clean-memory`) preserves `lesson_learned`.

use handler_brain::{
    MemoryKind, MemoryScope, MemoryVerdict, SharedMemoryEngine, SharedMemoryWriteRequest,
};
use handler_core::{
    is_ntfs_ads_name, normalize_ctf_category, strip_ntfs_ads_suffix, CtfBoardChallengeStatus,
    CtfChallengeLedgerEntry, CtfContainerState, CtfLedger, EgressPolicy, ExecutionMode,
    FlagSourceGuard, PlatformSubmitResponse, ProjectMode, ScopeGuard, Workspace,
};
use handler_mcp::{BuiltinMcpServer, McpHub, McpToolInfo, MemoryMcpServer};
use handler_runtime::{
    compose_orthogonal_system_prompt, ensure_editable_profile_files, save_profile_overlay,
    CveAutoHintHook, LazyMcpBus, PromptProfile,
};
use handler_store::GraphStore;
use handler_swarm::{
    ChallengeParadigm, ContainerHealthAction, ContestScheduler, EntropyCheckAction,
    ScheduledTaskState,
};
use serde_json::{json, Value};
use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

#[test]
fn t36_wsl_native_path_anti_double_write_ads_filter_and_runs_reconcile() {
    // 1. NTFS ADS detection and stripping
    assert!(is_ntfs_ads_name("slides.pptx:WPSSyncID"));
    assert!(is_ntfs_ads_name("archive.zip:Zone.Identifier"));
    assert!(!is_ntfs_ads_name("normal_file.pptx"));
    assert_eq!(strip_ntfs_ads_suffix("slides.pptx:WPSSyncID"), "slides.pptx");

    // 2. CTF workspace never creates root `run_*` directories or `run_x/run_x` nesting
    let tmp = TempDir::new().unwrap();
    let ws = Workspace::init_with_mode(
        tmp.path(),
        "ctf-v071-layout",
        None,
        None,
        ProjectMode::Ctf,
    )
    .unwrap();
    let work = ws.ensure_task_work_dir("run_abc123").unwrap();
    assert!(
        work.starts_with(ws.handler_dir()),
        "CTF task_work_dir must stay under .handler/runs/, got {}",
        work.display()
    );
    assert!(!ws.root().join("run_abc123").exists());
    let art = ws.run_artifacts_dir("run_abc123");
    assert!(!art.to_string_lossy().contains("run_abc123/run_abc123"));

    // 3. `challenge_dir` maps cleanly into 7 categories including `ai`
    assert_eq!(normalize_ctf_category("LLM Security"), "ai");
    let ch = ws.ensure_challenge_dir("ai", "prompt-maze").unwrap();
    assert!(ch.ends_with("challenges/ai/prompt-maze"));

    // 4. `audit.jsonl` reconciliation restores missing `runs` rows in SQLite `handler.db`
    let db_path = ws.graph_db_path();
    let store = GraphStore::open(&db_path).unwrap();
    let audit = ws.handler_dir().join("audit.jsonl");
    fs::write(
        &audit,
        concat!(
            "{\"timestamp\":\"2026-12-23T00:00:00Z\",\"run_id\":\"run_1\",\"cwd\":\"/tmp/handler-test/w\"}\n",
            "{\"timestamp\":\"2026-12-23T00:01:00Z\",\"run_id\":\"run_2\",\"cwd\":\"/tmp/handler-test/w\"}\n",
            "{\"timestamp\":\"2026-12-23T00:02:00Z\",\"run_id\":\"run_3\",\"cwd\":\"/tmp/handler-test/w\"}\n"
        ),
    )
    .unwrap();
    let restored = store.reconcile_runs_from_audit_jsonl(&audit).unwrap();
    assert_eq!(restored, 3);
    assert_eq!(store.list_runs().unwrap().len(), 3);
}

#[test]
fn t37_orthogonal_4_modes_x_2_editable_profiles() {
    let tmp = TempDir::new().unwrap();
    let profiles_dir = tmp.path().join("profiles");
    ensure_editable_profile_files(&profiles_dir).unwrap();

    let modes = [
        ExecutionMode::Fast,
        ExecutionMode::Solo,
        ExecutionMode::MasterWorker,
        ExecutionMode::Swarm,
    ];
    let profiles = [PromptProfile::Minimal, PromptProfile::Guided];
    let mut rendered = Vec::new();
    for mode in modes {
        for profile in profiles {
            let p = compose_orthogonal_system_prompt(mode, None, profile, &profiles_dir);
            assert!(p.contains("## Mode:"));
            rendered.push(p);
        }
    }
    assert_eq!(rendered.len(), 8);

    // Editing overlay takes effect immediately (hot reload)
    save_profile_overlay(&profiles_dir, PromptProfile::Minimal, "CUSTOM_MINIMAL_MARKER_V071")
        .unwrap();
    let updated =
        compose_orthogonal_system_prompt(ExecutionMode::Solo, None, PromptProfile::Minimal, &profiles_dir);
    assert!(updated.contains("CUSTOM_MINIMAL_MARKER_V071"));
    assert!(updated.contains("## Mode: Solo"));
}

#[test]
fn t38_memory_isolation_and_flag_source_guard() {
    let tmp = TempDir::new().unwrap();
    let engine = SharedMemoryEngine::open(
        tmp.path().join("memory"),
        tmp.path().join("shared_memory.db"),
    )
    .unwrap();

    // `everywhere` MUST reject `finding` or `flag`
    let err_finding = engine.write(SharedMemoryWriteRequest {
        slug: Some("leak-1".into()),
        scope: MemoryScope::Everywhere,
        project_id: None,
        agent_id: Some("a".into()),
        kind: MemoryKind::Finding,
        title: "B站 SRC 越权".into(),
        body: "details".into(),
        tags: vec![],
        verdict: Some(MemoryVerdict::Confirmed),
        evidence_path: Some("artifacts/p.txt".into()),
        pinned: false,
        human_confirmed: true,
        strict_gate: true,
    });
    assert!(err_finding.is_err());

    // `everywhere` allows general `lesson_learned`
    let ok_lesson = engine.write(SharedMemoryWriteRequest {
        slug: Some("lesson-general".into()),
        scope: MemoryScope::Everywhere,
        project_id: None,
        agent_id: Some("main".into()),
        kind: MemoryKind::LessonLearned,
        title: "优先核验响应差分".into(),
        body: "始终记录基线响应长度与状态码".into(),
        tags: vec!["method".into()],
        verdict: None,
        evidence_path: None,
        pinned: false,
        human_confirmed: false,
        strict_gate: false,
    });
    assert!(ok_lesson.is_ok());

    // `FlagSourceGuard` blocks memory/writeup/report/ledger/transcript reads and empty/fake flags
    assert!(FlagSourceGuard::scan_tool_output(
        "Read",
        Some(".handler/memory/sessions/r1.md"),
        "flag{real_lookalike_9f8a7b}"
    )
    .flag
    .is_none());
    assert!(FlagSourceGuard::scan_tool_output(
        "Read",
        Some("runs/r1/transcript.jsonl"),
        "flag{real_lookalike_9f8a7b}"
    )
    .flag
    .is_none());
    assert!(FlagSourceGuard::extract_valid_flag("empty flag{}").is_none());
    assert!(FlagSourceGuard::extract_valid_flag("doc flag{example_flag_value}").is_none());
    assert!(FlagSourceGuard::extract_valid_flag("sample flag{your_flag_here}").is_none());
    assert!(FlagSourceGuard::extract_valid_flag("fake flag{test_flag}").is_none());
    assert_eq!(
        FlagSourceGuard::extract_valid_flag("HIT: flag{v071_verified_7c91a4}").as_deref(),
        Some("flag{v071_verified_7c91a4}")
    );
}

#[test]
fn t39_and_t40_unified_submit_flag_ledger_and_7_category_board() {
    let tmp = TempDir::new().unwrap();
    let mut ledger = CtfLedger::default();
    ledger.upsert_challenge(CtfChallengeLedgerEntry {
        challenge_id: "b-02".into(),
        title: "Multi-Flag Intranet Chain".into(),
        category: "web".into(),
        score: 1800,
        total_flags: 2,
        verified_flags: vec![],
        submitted_flags: vec![],
        status: CtfBoardChallengeStatus::Solving,
        container_state: CtfContainerState::Running,
        container_addr: Some("10.0.175.10:8080".into()),
        challenge_dir: Some("challenges/web/b-02".into()),
        run_id: Some("run_b02".into()),
        updated_at: String::new(),
    });
    ledger.upsert_challenge(CtfChallengeLedgerEntry {
        challenge_id: "ai-01".into(),
        title: "LLM Guard".into(),
        category: "AI".into(),
        score: 500,
        total_flags: 1,
        verified_flags: vec![],
        submitted_flags: vec![],
        status: CtfBoardChallengeStatus::Unsolved,
        container_state: CtfContainerState::Stopped,
        container_addr: None,
        challenge_dir: Some("challenges/ai/ai-01".into()),
        run_id: None,
        updated_at: String::new(),
    });

    // First submission accepted
    let o1 = ledger
        .submit_flag_with(tmp.path(), "b-02", "flag{part1_82a91c}", |_, _| {
            PlatformSubmitResponse {
                correct: true,
                http_status: 200,
                message: "accepted".into(),
                score_awarded: 1800,
            }
        })
        .unwrap();
    assert!(o1.accepted_by_platform && o1.jev_confirmed);

    // Cross-challenge replay blocked in 0ms locally
    let t0 = Instant::now();
    let o_dup = ledger
        .submit_flag_with(tmp.path(), "ai-01", "flag{part1_82a91c}", |_, _| {
            panic!("duplicate flag must never hit platform callback")
        })
        .unwrap();
    assert!(o_dup.duplicate_blocked_locally);
    assert!(t0.elapsed().as_millis() < 5);

    // 409 invalid_state automatically marks closed
    let o_409 = ledger
        .submit_flag_with(tmp.path(), "ai-01", "flag{late_9911aa}", |_, _| {
            PlatformSubmitResponse {
                correct: false,
                http_status: 409,
                message: "invalid_state".into(),
                score_awarded: 0,
            }
        })
        .unwrap();
    assert!(o_409.marked_closed);
    assert_eq!(ledger.challenges["ai-01"].status, CtfBoardChallengeStatus::Closed);

    // Receipt journal reconciles cleanly
    let receipts = CtfLedger::read_submission_receipts(tmp.path());
    assert_eq!(receipts.len(), 2);

    // 7-category board snapshot never fabricates denominator when unknown
    let snap = ledger.build_board_snapshot();
    assert_eq!(snap.categories.len(), 7);
    assert!(snap.categories.iter().any(|c| c.category == "ai"));
    assert!(snap.known_total_challenges.is_none());
    assert_eq!(snap.solved_count, 0); // b-02 is 1/2 partial, ai-01 is closed
    assert_eq!(snap.total_verified_flags, 1);
}

#[test]
fn t41_contest_scheduler_slots_rebuild_identity_circuit_breaker_and_timeout() {
    let mut sched = ContestScheduler::new(3);
    sched.register_challenge("b-02", "Chain B02", "web", 1800, 3, 5, "multi-hop intranet pivot");
    sched.register_challenge("b-01", "Chain B01", "web", 1200, 2, 4, "multi-hop intranet");
    sched.register_challenge("f2-01", "MCU FW", "reverse", 900, 1, 4, "stm32 firmware");
    sched.register_challenge("w-easy", "Easy Web", "web", 100, 1, 1, "basic web");

    assert_eq!(
        sched.get("b-02").unwrap().paradigm,
        ChallengeParadigm::MultiHopNetwork
    );
    assert_eq!(
        sched.get("f2-01").unwrap().paradigm,
        ChallengeParadigm::FirmwareMcuReverse
    );

    // >=45min locks 2 slots for multi-flag chains + 1 slot for reverse/firmware
    let plan = sched.plan_slots(46 * 60);
    assert_eq!(plan, vec!["b-02", "b-01", "f2-01"]);

    // Identity guard catches floating IP collision & title hash mismatch
    assert!(sched.bind_instance("b-02", "10.0.175.10", "Chain B02").is_ok());
    assert!(!sched.verify_instance_identity("b-02", "10.0.175.10", "Wrong Title"));
    assert!(sched.bind_instance("w-easy", "10.0.175.10", "Easy Web").is_err());

    // 3 consecutive 500s trigger container rebuild
    assert_eq!(
        sched.record_container_health("b-02", Some(500), false),
        ContainerHealthAction::Healthy
    );
    assert_eq!(
        sched.record_container_health("b-02", Some(500), false),
        ContainerHealthAction::Healthy
    );
    assert!(matches!(
        sched.record_container_health("b-02", Some(500), false),
        ContainerHealthAction::RebuildRequired { .. }
    ));

    // 15 zero-entropy probes suspend `w-easy` and queue close_container
    for i in 1..=14 {
        assert!(matches!(
            sched.record_probe_entropy("w-easy", false, false),
            EntropyCheckAction::Continue { consecutive_no_entropy } if consecutive_no_entropy == i
        ));
    }
    assert!(matches!(
        sched.record_probe_entropy("w-easy", false, false),
        EntropyCheckAction::CircuitBreakSuspend { close_container: true, .. }
    ));
    assert_eq!(sched.get("w-easy").unwrap().state, ScheduledTaskState::Suspended);

    // Local brute-force timeout capped strictly at <= 30s
    assert_eq!(
        ContestScheduler::effective_command_timeout("hydra -P rockyou.txt target", 300),
        30
    );

    // AC closes container slot automatically
    assert!(sched.record_flag_accepted("f2-01").is_some());
    assert!(sched.drain_pending_closes().len() >= 2);
}

#[test]
fn t42_destination_aware_l2_cfi() {
    let scope = ScopeGuard::from_markdown("## In-Scope\n- 10.0.175.0/24\n");
    let policy = EgressPolicy::new(ProjectMode::Ctf, scope);

    // Authorized lab CIDR connectivity checks pass in CTF mode
    let ok_lab = policy.check_command("timeout 2 bash -c 'cat < /dev/tcp/10.0.175.32/8080'");
    assert!(ok_lab.is_allowed(), "authorized lab check blocked: {:?}", ok_lab);

    // Unauthorized external destination MUST still be hard-blocked
    let blocked_ext = policy.check_command("bash -c 'cat < /dev/tcp/8.8.8.8/4444'");
    assert!(!blocked_ext.is_allowed());
}

#[tokio::test]
async fn t43_re_pruning_cve_auto_hint_and_memory_upsert() {
    // 1. RE tool pruning returns <= 5 high-leverage primitives
    struct DummyRe;
    #[async_trait::async_trait]
    impl BuiltinMcpServer for DummyRe {
        fn name(&self) -> &str {
            "rea-mcp"
        }
        fn list_tools(&self) -> Vec<McpToolInfo> {
            (0..229)
                .map(|i| McpToolInfo {
                    name: match i {
                        0 => "list_functions".into(),
                        1 => "decompile_func".into(),
                        2 => "get_xrefs".into(),
                        3 => "find_strings".into(),
                        _ => format!("misc_op_{i}"),
                    },
                    description: "re op".into(),
                    input_schema: json!({"type":"object"}),
                })
                .collect()
        }
        async fn call_tool(
            &self,
            _: &str,
            _: Value,
        ) -> handler_mcp::McpResult<handler_mcp::McpCallResult> {
            Ok(handler_mcp::text_ok(json!({"ok": true})))
        }
    }
    let mut hub = McpHub::empty();
    hub.register_builtin(Arc::new(DummyRe));
    let bus = LazyMcpBus::new(Arc::new(hub));
    assert!(bus.prune_re_tools().len() <= 5);
    assert_eq!(LazyMcpBus::re_core_primitives().len(), 4);

    // 2. `<2ms` Banner -> CVE auto-hint with <= 3 lines and TTL cache
    let hook = CveAutoHintHook::new(Duration::from_secs(60));
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let h1 = hook.build_hint_lines("Server: Apache OFBiz 18.12", |b| {
        calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        vec![format!("{} -> check CVE advisories", b.display_label())]
    });
    assert!(h1.len() <= 3 && !h1.is_empty());
    let _h2 = hook.build_hint_lines("Server: Apache OFBiz 18.12", |_| {
        calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        vec!["should be cached".into()]
    });
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);

    // 3. `memory_upsert` returns success=1
    let tmp = TempDir::new().unwrap();
    let mem = Arc::new(
        SharedMemoryEngine::open(tmp.path().join("mem"), tmp.path().join("mem.db")).unwrap(),
    );
    let srv = MemoryMcpServer::new(mem).with_defaults(Some("proj-test".into()), Some("main".into()));
    let res = srv
        .call_tool(
            "memory_upsert",
            json!({
                "title": "Service baseline note",
                "body": "Verified endpoint returns JSON."
            }),
        )
        .await
        .unwrap();
    assert!(!res.is_error);
    let txt = res.content[0].text.as_deref().unwrap_or("");
    assert!(txt.contains("\"success\":1") || txt.contains("\"success\": 1"));
}

#[test]
fn t44_clean_contaminated_memories_preserves_lessons() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("shared_memory.db");
    let mem_dir = tmp.path().join("memory");
    let engine = SharedMemoryEngine::open(mem_dir.clone(), db_path.clone()).unwrap();

    // Seed a valid lesson_learned via public API
    engine
        .write(SharedMemoryWriteRequest {
            slug: Some("valid-lesson".into()),
            scope: MemoryScope::Everywhere,
            project_id: None,
            agent_id: Some("main".into()),
            kind: MemoryKind::LessonLearned,
            title: "Always verify baselines".into(),
            body: "Compare status codes and response lengths.".into(),
            tags: vec!["general".into()],
            verdict: None,
            evidence_path: None,
            pinned: false,
            human_confirmed: false,
            strict_gate: false,
        })
        .unwrap();

    // Inject a legacy contaminated `everywhere` finding directly into SQLite (simulating pre-v0.7.1 DB)
    let dirty_md = mem_dir.join("everywhere").join("dirty-finding.md");
    fs::create_dir_all(dirty_md.parent().unwrap()).unwrap();
    fs::write(&dirty_md, "---\nslug: dirty-finding\n---\nCTF2{}\n").unwrap();
    let store = GraphStore::open(&db_path).unwrap();
    store
        .conn()
        .execute(
            "INSERT INTO shared_memories (slug, scope, project_id, agent_id, kind, title, description, file_path, tags_json, verdict, evidence_path, pinned, strength, access_count, updated_at, last_accessed_at)
             VALUES ('dirty-finding', 'everywhere', NULL, 'main', 'finding', 'Dirty CTF2{}', 'dirty', ?1, '[]', 'Confirmed', 'a', 0, 1.0, 1, 1, 1)",
            rusqlite::params![dirty_md.to_string_lossy().to_string()],
        )
        .unwrap();
    drop(store);

    let report = engine.clean_contaminated_memories().unwrap();
    assert_eq!(report.removed_everywhere_findings, 1);
    assert_eq!(report.preserved_lessons, 1);
    assert_eq!(report.total_remaining, 1);
}
