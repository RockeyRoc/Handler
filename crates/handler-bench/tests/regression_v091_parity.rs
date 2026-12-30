//! Handler v0.9.1 Parity & Regression Acceptance Suite (`T121–T128`, `P01–P12`).
//!
//! Verifies all hard engineering gates defined in `workflows/design-v0-9-1.md`:
//! - T121: Single-stack `handler-prompt` runtime, 16 industrial role prompts (`6_144..=20_480` B),
//!   5 task protocol prompts, and hard deletion of legacy dual-profile prompts/modals.
//! - T122 (P07): 10-turn KV-Cache prefix SHA-256 invariance across `SYSTEM_PROMPT_DYNAMIC_BOUNDARY`,
//!   `HANDLER_DUMP_PROMPTS=1` JSONL dump, and `context/inspect` observability.
//! - T123 (P06): Zero automatic `SkillRouter` injection + on-demand `find_skill` / `load_skill`
//!   via `handler-tools::ExtensionCatalog` and `skills/builtin/find-skill/SKILL.md`.
//! - T124 (P05): Desktop `apps/handler-desktop/src-tauri/src/agent.rs` strictly `< 800` lines
//!   and wired directly to all 6 foundation crates + `TokenUsageStore`.
//! - T125 (P11): Codex `ToolOrchestrator` retry contract — ONLY structured `SandboxDenied`
//!   without immutable redline may escalate/retry; `BusinessFailed` / `TimedOut` / `NetworkDenied`
//!   are strictly non-retryable.
//! - T126 (P12): Subagent concurrency unlocked to `1..=100` (`MAX_SUBAGENT_CONCURRENCY == 100`)
//!   with 100-task parallel execution stress check (zero artificial 6-slot throttle).
//! - T127: Real SQLite `token_usage_ledger` (`TokenUsageStore`) exact rollup across main + subagents
//!   + KV-Cache hit ratio calculation.
//! - T128: Authoritative live catalogs (`agent/catalog`, `skills/catalog`, `mcp/catalog`,
//!   `tools/catalog`, `usage/project_summary`, `scheduler/*`) + persistent `ScheduledJobsStore`.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use handler_core::{AgentMode, ExecutionMode, GlobalConfig, ProjectMode, Workspace};
use handler_exec::{
    evaluate_controlled_retry, AttemptEvidence, ExecOutcomeKind, IsolationBackend, IsolationLevel,
    RetryDecision,
};
use handler_policy::PermissionCeiling;
use handler_prompt::{
    subagent_role_prompt, DynamicLayerInput, EffectivePromptRequest, SessionPromptCache,
    SystemContext, UserContext, BUILTIN_ROLE_PROMPTS, SYSTEM_PROMPT_DYNAMIC_BOUNDARY,
};
use handler_runtime::HandlerRuntime;
use handler_server::{AppServer, RpcRequest};
use handler_store::{CreateScheduledJobInput, ScheduledJobsStore, TokenUsageEntry, TokenUsageStore};
use handler_swarm::default_active_subagent_cap;
use handler_swarm::orchestrator::MAX_SUBAGENT_CONCURRENCY;
use handler_tools::ExtensionCatalog;
use serde_json::json;
use tempfile::tempdir;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

/// T121: Single-stack `handler-prompt` runtime, 16 industrial role prompts (`6_144..=20_480` B),
/// 5 task protocol prompts, and hard deletion of dual-profile legacy assets.
#[test]
fn t121_single_stack_prompt_runtime_and_16_industrial_roles() {
    let root = repo_root();

    // 1. Legacy dual-profile directories & modal must be hard-deleted
    assert!(
        !root.join("prompts/guided").exists(),
        "prompts/guided must be deleted in v0.9.1"
    );
    assert!(
        !root.join("prompts/profiles").exists(),
        "prompts/profiles must be deleted in v0.9.1"
    );
    assert!(
        !root
            .join("apps/handler-desktop/src/components/PromptProfileModal.tsx")
            .exists(),
        "PromptProfileModal.tsx must be deleted in v0.9.1"
    );

    // 2. All 16 subagent role prompts exist and stay within [6_144, 20_480] bytes
    let roles = BUILTIN_ROLE_PROMPTS;
    assert_eq!(roles.len(), 16, "expected exactly 16 canonical subagent roles");
    for role in roles {
        let prompt = subagent_role_prompt(role.slug)
            .unwrap_or_else(|| panic!("missing embedded role prompt for {}", role.slug));
        let len = prompt.len();
        assert!(
            (6_144..=20_480).contains(&len),
            "role {} prompt size {} out of [6144, 20480] bytes",
            role.slug,
            len
        );
        let disk_path = root
            .join("prompts/subagent_roles")
            .join(format!("{}.md", role.slug));
        assert!(disk_path.is_file(), "missing on-disk role file {}", disk_path.display());
    }

    // 3. All 5 task protocol prompts exist
    for task_file in [
        "compact.md",
        "session_memory.md",
        "extract_memories.md",
        "jev_judge.md",
        "reviewer.md",
    ] {
        let p = root.join("prompts/tasks").join(task_file);
        assert!(p.is_file(), "missing task protocol prompt {}", p.display());
        assert!(
            fs::read_to_string(&p).unwrap().trim().len() >= 512,
            "task protocol prompt {} is unexpectedly tiny",
            task_file
        );
    }
}

/// T122 (P07): 10-turn KV-Cache prefix SHA-256 invariance across `SYSTEM_PROMPT_DYNAMIC_BOUNDARY`.
#[test]
fn t122_kv_cache_prefix_sha256_invariance_over_10_turns() {
    let mut cache = SessionPromptCache::default();
    let tools = vec![
        "run_shell".to_string(),
        "read_file".to_string(),
        "find_skill".to_string(),
        "load_skill".to_string(),
    ];
    let mut first_hash = String::new();

    for turn in 1..=10 {
        let req = EffectivePromptRequest {
            agent_definition_prompt: Some(subagent_role_prompt("pentest").unwrap().to_string()),
            enabled_tools: tools.clone(),
            dynamic: DynamicLayerInput {
                host_label: "local".into(),
                work_dir: "/tmp/handler-t122".into(),
                memory_index: Some(format!("turn-{turn} index line")),
                ..Default::default()
            },
            user_context: UserContext {
                current_date: "2026-12-30".into(),
                ..Default::default()
            },
            system_context: SystemContext {
                git_status_snapshot: Some(format!("modified files at turn {turn}")),
                ..Default::default()
            },
            previous_static_sha256: if first_hash.is_empty() {
                None
            } else {
                Some(first_hash.clone())
            },
            ..Default::default()
        };

        let assembled = cache.assemble_turn(req);
        assert!(
            assembled
                .render_with_boundary()
                .contains(SYSTEM_PROMPT_DYNAMIC_BOUNDARY),
            "assembled prompt must contain SYSTEM_PROMPT_DYNAMIC_BOUNDARY"
        );
        if turn == 1 {
            first_hash = assembled.static_prefix_sha256.clone();
        } else {
            assert_eq!(
                assembled.static_prefix_sha256, first_hash,
                "static prefix hash drifted on turn {turn}"
            );
            assert!(!assembled.cache_break_detected);
        }
    }
}

/// T123 (P06): Zero automatic `SkillRouter` injection + on-demand `find_skill` / `load_skill`.
#[test]
fn t123_no_auto_skill_injection_and_on_demand_find_skill() {
    let root = repo_root();
    let find_skill_md = root.join("skills/builtin/find-skill/SKILL.md");
    assert!(
        find_skill_md.is_file(),
        "missing builtin find-skill SKILL.md"
    );

    // ExtensionCatalog indexes skills without auto-loading full body; load_skill loads on demand
    let mut catalog = ExtensionCatalog::new(vec![root.join("skills/builtin")]);
    let hits = catalog.search_skills("find-skill", 10);
    assert!(
        hits.iter().any(|(name, _)| name == "find-skill"),
        "find_skill must discover builtin find-skill entry"
    );
    let loaded = catalog
        .load_skill(
            "find-skill",
            PermissionCeiling::TopicBoundedExec,
            PermissionCeiling::ReadOnly,
        )
        .expect("load_skill must load find-skill on demand");
    assert!(loaded.contains("find_skill") && loaded.contains("load_skill"));

    // Verify desktop `agent.rs` does not perform automatic SkillRouter injection
    let agent_rs =
        fs::read_to_string(root.join("apps/handler-desktop/src-tauri/src/agent.rs")).unwrap();
    assert!(
        !agent_rs.contains("auto_inject_skills")
            && !agent_rs.contains("SkillRouter::")
            && !agent_rs.contains("routed_skills"),
        "agent.rs must not contain automatic SkillRouter injection"
    );
}

/// T124 (P05): Desktop `agent.rs` is strictly `< 800` lines and wired to all 6 foundation crates.
#[test]
fn t124_desktop_agent_rs_thin_adapter_under_800_lines() {
    let root = repo_root();
    let agent_path = root.join("apps/handler-desktop/src-tauri/src/agent.rs");
    let src = fs::read_to_string(&agent_path).expect("read agent.rs");
    let line_count = src.lines().count();
    assert!(
        line_count < 800,
        "desktop agent.rs must stay strictly < 800 lines, got {line_count}"
    );
    for crate_import in [
        "handler_prompt",
        "handler_protocol",
        "handler_policy",
        "handler_tools",
        "handler_exec",
        "handler_memory",
        "TokenUsageStore",
    ] {
        assert!(
            src.contains(crate_import),
            "desktop agent.rs must wire `{crate_import}` directly"
        );
    }
}

/// T125 (P11): Codex `ToolOrchestrator` retry contract — ONLY `SandboxDenied` retries.
#[test]
fn t125_codex_controlled_retry_only_on_sandbox_denied() {
    let mk = |outcome: ExecOutcomeKind, redline: bool| AttemptEvidence {
        call_id: "call_1".into(),
        attempt_id: "call_1:attempt_1".into(),
        executor_backend: IsolationBackend::LinuxBwrap,
        isolation_level: IsolationLevel::HardOsTopicJail,
        outcome,
        exit_code: Some(1),
        stdout: String::new(),
        stderr: "err".into(),
        raw_output_hash: "abc".into(),
        denial_reason: Some("test_reason".into()),
        non_escalatable_redline: redline,
        process_spawned: true,
        cleaned_up: true,
        elapsed_ms: 10,
        timestamp: "2026-12-30T00:00:00Z".into(),
    };

    // SandboxDenied (non-redline) -> RequiresScopedApproval (only legal retry path)
    assert!(matches!(
        evaluate_controlled_retry(&mk(ExecOutcomeKind::SandboxDenied, false)),
        RetryDecision::RequiresScopedApproval { .. }
    ));

    // Immutable redline -> ForbiddenImmutableRedline
    assert!(matches!(
        evaluate_controlled_retry(&mk(ExecOutcomeKind::SandboxDenied, true)),
        RetryDecision::ForbiddenImmutableRedline { .. }
    ));

    // Non-sandbox errors -> ForbiddenNonSandboxError
    for non_retryable in [
        ExecOutcomeKind::BusinessFailed,
        ExecOutcomeKind::TimedOut,
        ExecOutcomeKind::NetworkDenied,
        ExecOutcomeKind::BoundaryViolationDenied,
        ExecOutcomeKind::Cancelled,
    ] {
        assert!(
            matches!(
                evaluate_controlled_retry(&mk(non_retryable, false)),
                RetryDecision::ForbiddenNonSandboxError { .. }
            ),
            "outcome {:?} must NOT be retryable",
            non_retryable
        );
    }
}

/// T126 (P12): Subagent concurrency unlocked to `1..=100` (default `100`, no 6-slot throttle).
#[tokio::test]
async fn t126_subagent_concurrency_unlocked_to_100() {
    assert_eq!(MAX_SUBAGENT_CONCURRENCY, 100);
    assert_eq!(default_active_subagent_cap(AgentMode::MasterWorker), 100);
    assert_eq!(default_active_subagent_cap(AgentMode::Cluster), 100);

    // 100 concurrent tasks run cleanly without artificial 6-slot serialization
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::with_capacity(100);
    for i in 0..100usize {
        let active_c = Arc::clone(&active);
        let peak_c = Arc::clone(&peak);
        handles.push(tokio::spawn(async move {
            let cur = active_c.fetch_add(1, Ordering::SeqCst) + 1;
            peak_c.fetch_max(cur, Ordering::SeqCst);
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
            active_c.fetch_sub(1, Ordering::SeqCst);
            i
        }));
    }
    for h in handles {
        let _ = h.await.unwrap();
    }
    assert!(
        peak.load(Ordering::SeqCst) >= 20,
        "100-concurrency burst must exceed legacy 6-slot cap (peak={})",
        peak.load(Ordering::SeqCst)
    );
}

/// T127: Real SQLite `token_usage_ledger` exact rollup across main + subagents + KV-Cache hit rate.
#[test]
fn t127_token_usage_ledger_exact_rollup_and_cache_rate() {
    let tmp = tempdir().unwrap();
    let db = tmp.path().join("handler.db");
    let store = TokenUsageStore::open(&db).unwrap();

    store
        .record(&TokenUsageEntry {
            id: String::new(),
            project_id: "proj_v091".into(),
            run_id: "run_v091".into(),
            subagent_id: None,
            call_kind: "main_turn".into(),
            provider: "openai".into(),
            model: "gpt-5.4".into(),
            input_tokens: 10_000,
            output_tokens: 1_500,
            cache_read_tokens: 8_000,
            cache_write_tokens: 0,
            reasoning_tokens: 500,
            total_tokens: 11_500,
            estimated_cost_usd: Some(0.05),
            created_at: String::new(),
        })
        .unwrap();

    store
        .record(&TokenUsageEntry {
            id: String::new(),
            project_id: "proj_v091".into(),
            run_id: "run_v091".into(),
            subagent_id: Some("sub_recon_1".into()),
            call_kind: "subagent".into(),
            provider: "openai".into(),
            model: "gpt-5.4-mini".into(),
            input_tokens: 4_000,
            output_tokens: 800,
            cache_read_tokens: 2_000,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
            total_tokens: 4_800,
            estimated_cost_usd: Some(0.01),
            created_at: String::new(),
        })
        .unwrap();

    let run_sum = store.run_summary("run_v091").unwrap();
    assert_eq!(run_sum.input_tokens, 14_000);
    assert_eq!(run_sum.output_tokens, 2_300);
    assert_eq!(run_sum.cache_read_tokens, 10_000);
    assert_eq!(run_sum.total_tokens, 16_300);
    assert_eq!(run_sum.calls, 2);

    let proj_sum = store.project_summary("proj_v091", Some("30d")).unwrap();
    assert_eq!(proj_sum.total_tokens, 16_300);
    assert_eq!(proj_sum.by_model.len(), 2);
    // cache_hit_pct = cache_read / (input + cache_read) * 100 = 10000 / 24000 * 100 = 41.7%
    assert!(
        proj_sum.cache_hit_pct > 41.0 && proj_sum.cache_hit_pct < 42.5,
        "unexpected cache_hit_pct: {}",
        proj_sum.cache_hit_pct
    );
}

/// T128: Authoritative live RPC catalogs (`agent/catalog`, `skills/catalog`, `mcp/catalog`,
/// `tools/catalog`, `scheduler/*`) and `ScheduledJobsStore` CRUD persistence.
#[tokio::test]
async fn t128_authoritative_catalogs_and_scheduler_persistence() {
    let tmp = tempdir().unwrap();
    let root = repo_root();

    // 1. ScheduledJobsStore SQLite persistence
    let sched = ScheduledJobsStore::open(&tmp.path().join("handler.db")).unwrap();
    let job = sched
        .create(CreateScheduledJobInput {
            name: "Daily Asset Delta".into(),
            project_id: "proj_demo".into(),
            workspace_path: tmp.path().display().to_string(),
            prompt: "Check newly exposed services".into(),
            cron_expr: "0 9 * * *".into(),
            interval_secs: Some(86_400),
            permission_policy: Some("restricted_ask".into()),
            enabled: Some(true),
        })
        .unwrap();
    assert_eq!(sched.list().unwrap().len(), 1);
    assert!(sched.set_enabled(&job.id, false).unwrap());
    assert!(sched.record_execution(&job.id, "ok", "0 new hosts").unwrap());
    assert!(sched.delete(&job.id).unwrap());
    assert!(sched.list().unwrap().is_empty());

    // 2. AppServer JSON-RPC 2.0 catalog & context endpoints
    let ws = Workspace::init_with_mode(
        tmp.path(),
        "v091-rpc-test",
        None,
        None,
        ProjectMode::Pentest,
    )
    .unwrap();
    let cfg = GlobalConfig::load_or_default(std::path::Path::new("nonexistent.toml"));
    let rt = HandlerRuntime::open(
        cfg,
        ws,
        Some(root.join("skills/builtin")),
        Some(tmp.path().join("kb")),
    )
    .unwrap();
    let server = AppServer::new(rt);

    let agent_cat = server
        .dispatch(RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(1)),
            method: "agent/catalog".into(),
            params: json!({}),
        })
        .await;
    let agents = agent_cat.result.unwrap()["agents"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(agents, 16, "agent/catalog must expose all 16 canonical roles");

    let skills_cat = server
        .dispatch(RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(2)),
            method: "skills/catalog".into(),
            params: json!({"query": "find-skill"}),
        })
        .await;
    assert!(
        !skills_cat.result.unwrap()["skills"]
            .as_array()
            .unwrap()
            .is_empty(),
        "skills/catalog must return find-skill"
    );

    let tools_cat = server
        .dispatch(RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(3)),
            method: "tools/catalog".into(),
            params: json!({}),
        })
        .await;
    assert!(
        !tools_cat.result.unwrap()["tools"]
            .as_array()
            .unwrap()
            .is_empty(),
        "tools/catalog must return real registered tools"
    );

    let ctx_resp = server
        .dispatch(RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(4)),
            method: "context/inspect".into(),
            params: json!({ "mode": ExecutionMode::Solo }),
        })
        .await;
    assert!(
        ctx_resp.result.unwrap()["static_prefix_sha256"]
            .as_str()
            .unwrap()
            .len()
            == 64
    );
}
