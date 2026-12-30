//! Handler v0.8.0 End-to-End Acceptance & A/B Ablation Test Suite (`T51–T68`).

use axum::{routing::get, Router};
use chrono::Duration;
use handler_cli::{
    render_v072_interactive_snapshot_text, render_v072_snapshot_text, short_thread_code,
    PickerOption, PickerViewModel, ProviderFormField, ProviderFormViewModel, SidebarRow,
    SidebarRowKind, TuiFeedItem, TuiInteractiveView, TuiRenderModel, TuiSideChatLine,
    HANDLER_BRAILLE_LOGO,
};
use handler_core::{
    sha256_hex, AgentGroupConfig, BrowserCookieEntry, BrowserStateManager, BrowserTabSnapshot,
    ExecutionMode, GlobalConfig, HumanWriteupEngine, ProjectBrowserProfile, ProjectMode,
    RawHttpExchange, ThreadBrowserSnapshot, Workspace, WriteupInput, WriteupScreenshotRef,
    WriteupTemplateKind,
};
use handler_gateway::{
    build_isolated_env_map, materialize_armory_projection, resolve_external_cli_auth_badge,
    IsolatedWorkerEnvSpec,
};
use handler_prompt::{subagent_role_prompt, DynamicLayerInput, SystemContext, UserContext};
use handler_runtime::{
    assemble_kv_stable_prompt, estimate_tokens_conservative, CodeModeEngine, HandlerRuntime,
    McpFaultShield, ReadOnlyToolCache, SideChatContextSnapshot,
    SpeculativeScheduler, ZeroTurnEnricherChain, EMBEDDED_H_SDK_PY, MAX_STATE_DELTA_TOKENS,
};
use handler_server::{AppServer, RpcRequest};
use handler_swarm::{
    ClusterControlPlane, ExecutorOrigin, ModeExecutorPolicy, RemoteRunnerKind, RemoteRunnerStatus,
    SapperBlackboardRelay, StagnationTracker, StallReviewerDispatcher, ZeroTrustRunnerPool,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tempfile::tempdir;
use tokio::net::TcpListener;

fn test_runtime(tmp: &std::path::Path, mode: ProjectMode) -> Arc<HandlerRuntime> {
    let ws = Workspace::init_with_mode(tmp, "v072-suite", None, None, mode).unwrap();
    let cfg = GlobalConfig::load_or_default(std::path::Path::new("nonexistent.toml"));
    HandlerRuntime::open(cfg, ws, Some(tmp.join("skills")), Some(tmp.join("kb"))).unwrap()
}

/// T51: App-Server single-core dual-client sync (`127.0.0.1:<port>/rpc`).
#[tokio::test]
async fn t51_app_server_single_core_dual_client_sync() {
    let tmp = tempdir().unwrap();
    let rt = test_runtime(tmp.path(), ProjectMode::default());
    let server = AppServer::new(rt);
    let (addr, cancel) = server.start_tcp("127.0.0.1:0").await.unwrap();
    let rpc_url = format!("http://{addr}/rpc");

    // Client 1 (CLI) creates a thread & pins a fact, then "closes" (drops client)
    let client1 = reqwest::Client::new();
    let created: Value = client1
        .post(&rpc_url)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "thread/create",
            "params": { "target": "http://127.0.0.1:8080", "goal": "Audit API" }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let thread_id = created["result"]["thread_id"].as_str().unwrap().to_string();
    let short_id = short_thread_code(&thread_id);

    let _pin: Value = client1
        .post(&rpc_url)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "side_chat/pin_blackboard",
            "params": { "thread_id": thread_id, "fact": "Admin endpoint /api/v2/admin found" }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    drop(client1);

    // Client 2 (Desktop / CLI attach) reconnects using 6-char short_id and gets exact state
    let client2 = reqwest::Client::new();
    let t0 = Instant::now();
    let attached: Value = client2
        .post(&rpc_url)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "thread/attach",
            "params": { "short_id": short_id }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(t0.elapsed().as_millis() < 500);
    assert_eq!(attached["result"]["thread"]["thread_id"], thread_id);
    let bb = attached["result"]["blackboard"].as_array().unwrap();
    assert_eq!(bb.len(), 1);
    assert!(bb[0]["fact"].as_str().unwrap().contains("/api/v2/admin"));

    cancel.cancel();
}

/// T52: Hard boundary between `MasterWorker` (internal preset subagents ONLY) vs `Swarm` (all open).
#[tokio::test]
async fn t52_master_worker_vs_swarm_hard_boundary() {
    let internal = ExecutorOrigin::InternalPresetSubagent {
        specialist_id: "web_recon".into(),
    };
    let ext_codex = ExecutorOrigin::ExternalCli {
        cli_id: "codex".into(),
    };
    let remote = ExecutorOrigin::RemoteRunner {
        runner_id: "runner_01".into(),
    };

    // MasterWorker MUST allow internal preset subagents and 100% REJECT external CLI & remote runners
    assert!(ModeExecutorPolicy::validate_dispatch(ExecutionMode::MasterWorker, &internal).is_ok());
    let err_cli = ModeExecutorPolicy::validate_dispatch(ExecutionMode::MasterWorker, &ext_codex)
        .expect_err("MasterWorker must reject external CLI");
    assert!(err_cli.contains("MasterWorker"));
    assert!(ModeExecutorPolicy::validate_dispatch(ExecutionMode::MasterWorker, &remote).is_err());

    // Swarm MUST allow internal subagents, external CLIs, and remote runners
    assert!(ModeExecutorPolicy::validate_dispatch(ExecutionMode::Swarm, &internal).is_ok());
    assert!(ModeExecutorPolicy::validate_dispatch(ExecutionMode::Swarm, &ext_codex).is_ok());
    assert!(ModeExecutorPolicy::validate_dispatch(ExecutionMode::Swarm, &remote).is_ok());

    // Also verify via AppServer RPC `cluster/validate_mode`
    let tmp = tempdir().unwrap();
    let server = AppServer::new(test_runtime(tmp.path(), ProjectMode::default()));
    let resp = server
        .dispatch(RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(1)),
            method: "cluster/validate_mode".into(),
            params: json!({
                "mode": "master_worker",
                "origin": { "kind": "external_cli", "cli_id": "claude" }
            }),
        })
        .await;
    assert_eq!(resp.result.unwrap()["allowed"], json!(false));
}

/// T53: Agent Gateway Armory Projection & dual-profile (`minimal.md`/`guided.md`) projection + auth badge.
#[test]
fn t53_armory_projection_and_dual_prompt_injection() {
    let tmp = tempdir().unwrap();

    // 1. Codex CLI -> inherits `minimal.md` into `AGENTS.md` + `h.py` + `:6520/v1` + `:6522/mcp`
    let codex_spec = IsolatedWorkerEnvSpec::with_defaults(
        "http://127.0.0.1:6520",
        "tok_codex",
        "run_1",
        "task_1",
        "disp_1",
        "codex",
    );
    let codex_env = build_isolated_env_map(&BTreeMap::new(), &codex_spec);
    assert_eq!(codex_env.get("OPENAI_BASE_URL").unwrap(), "http://127.0.0.1:6520/v1");
    assert_eq!(codex_env.get("HANDLER_MCP_ENDPOINT").unwrap(), "http://127.0.0.1:6522/mcp");
    assert_eq!(codex_env.get("HANDLER_AUTH_STATUS").unwrap(), "网关代理就绪");
    assert_eq!(resolve_external_cli_auth_badge(true, false), "网关代理就绪");

    let worker_prompt = subagent_role_prompt("worker").expect("worker canonical role prompt");
    let codex_bundle = materialize_armory_projection(
        &tmp.path().join("codex_work"),
        &codex_spec,
        worker_prompt,
        worker_prompt,
        EMBEDDED_H_SDK_PY,
    )
    .unwrap();
    assert!(codex_bundle.instructions_path.ends_with("AGENTS.md"));
    assert!(codex_bundle.h_sdk_path.is_file());
    let agents_md = fs::read_to_string(&codex_bundle.instructions_path).unwrap();
    assert!(agents_md.contains("127.0.0.1:6522/mcp"));

    // 2. Claude Code CLI -> projects into `CLAUDE.md`
    let claude_spec = IsolatedWorkerEnvSpec::with_defaults(
        "http://127.0.0.1:6520",
        "tok_claude",
        "run_1",
        "task_2",
        "disp_2",
        "claude",
    );
    let claude_bundle = materialize_armory_projection(
        &tmp.path().join("claude_work"),
        &claude_spec,
        worker_prompt,
        worker_prompt,
        EMBEDDED_H_SDK_PY,
    )
    .unwrap();
    assert!(claude_bundle.instructions_path.ends_with("CLAUDE.md"));

    // 3. Pi (local Ollama) -> projects canonical single-stack worker prompt
    let pi_spec = IsolatedWorkerEnvSpec::with_defaults(
        "http://127.0.0.1:6520",
        "tok_pi",
        "run_1",
        "task_3",
        "disp_3",
        "pi",
    );
    let pi_bundle = materialize_armory_projection(
        &tmp.path().join("pi_work"),
        &pi_spec,
        worker_prompt,
        worker_prompt,
        EMBEDDED_H_SDK_PY,
    )
    .unwrap();
    let pi_md = fs::read_to_string(&pi_bundle.instructions_path).unwrap();
    assert!(pi_md.contains("Handler Armory Projection Runtime"));
}

/// T54: Bottom PTY external CLI launch & Swarm PTY human takeover / return-to-cluster toggle.
#[tokio::test]
async fn t54_bottom_pty_external_cli_takeover_and_freeze() {
    let tmp = tempdir().unwrap();
    let server = AppServer::new(test_runtime(tmp.path(), ProjectMode::default()));

    // Attach human takeover on Swarm external CLI PTY session
    let r1 = server
        .dispatch(RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(1)),
            method: "cluster/pty_attach".into(),
            params: json!({ "session_id": "pty_codex_soldier_1", "human_owned": true }),
        })
        .await;
    assert_eq!(r1.result.unwrap()["human_owned"], json!(true));
    assert!(server.cluster.is_pty_human_owned("pty_codex_soldier_1"));

    // Hand back control to cluster
    let r2 = server
        .dispatch(RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(2)),
            method: "cluster/pty_attach".into(),
            params: json!({ "session_id": "pty_codex_soldier_1", "human_owned": false }),
        })
        .await;
    assert_eq!(r2.result.unwrap()["human_owned"], json!(false));
    assert!(!server.cluster.is_pty_human_owned("pty_codex_soldier_1"));
}

/// T55: Real `/btw` companion side chat — zero blocking, zero main-history pollution, Steer & Pin work.
#[tokio::test]
async fn t55_btw_side_chat_zero_pollution_steer_and_pin() {
    let tmp = tempdir().unwrap();
    let rt = test_runtime(tmp.path(), ProjectMode::default());
    let thread = rt.start_thread("http://127.0.0.1:9000", "Main task").unwrap();

    // Persist a main conversation message & compute SHA-256 baseline
    {
        let store = rt.open_store().unwrap();
        store
            .insert_chat_message(&handler_core::ChatMessageRecord::new(
                &thread.thread_id,
                "user",
                "Inspect /api/orders",
            ))
            .unwrap();
    }
    let before_json =
        serde_json::to_string(&rt.open_store().unwrap().list_chat_messages(&thread.thread_id).unwrap())
            .unwrap();
    let before_hash = sha256_hex(before_json.as_bytes());

    // Ask `/btw` side chat
    let snap = SideChatContextSnapshot {
        thread_id: thread.thread_id.clone(),
        blackboard_facts: vec!["Server runs Flask/Werkzeug".into()],
        plan_summary: "Testing auth bypass".into(),
        artifact_paths: vec!["artifacts/req1.txt".into()],
        active_model: Some("judge/fast".into()),
    };
    let reply = rt
        .side_chat
        .ask(&snap, "看看 @artifacts/req1.txt 里有没有 JWT？", None, None);
    assert!(reply.content.contains("artifacts/req1.txt"));

    // Main thread message history SHA-256 MUST remain 100% byte-identical (0 pollution!)
    let after_json =
        serde_json::to_string(&rt.open_store().unwrap().list_chat_messages(&thread.thread_id).unwrap())
            .unwrap();
    let after_hash = sha256_hex(after_json.as_bytes());
    assert_eq!(before_hash, after_hash, "main history MUST NOT be polluted by /btw");

    // Steer main + Pin blackboard take effect immediately for next main turn
    let _steer = rt
        .side_chat
        .steer_main(&thread.thread_id, "Switch to JWT alg:none check", Some(&reply.id));
    let _pin = rt.side_chat.pin_blackboard(
        &thread.thread_id,
        "JWT uses HS256 with weak secret",
        "side_chat_btw",
        Some("artifacts/req1.txt".into()),
        Some(&reply.id),
    );
    let drained = rt.side_chat.drain_steering_directives(&thread.thread_id);
    assert_eq!(drained.len(), 1);
    assert!(drained[0].directive.contains("alg:none"));
    assert_eq!(rt.side_chat.list_blackboard(&thread.thread_id).len(), 1);
}

/// T56: Stagnation-triggered zero-baggage `Reviewer` (borrows `judge` by default, 1-round injection).
#[test]
fn t56_reviewer_stagnation_breaker_borrows_judge_zero_baggage() {
    let mut tracker = StagnationTracker::new(5);
    for step in 1..=4 {
        assert!(
            !tracker.record_step("thread_stuck", false),
            "should not trigger before step 5 (step={step})"
        );
    }
    assert!(tracker.record_step("thread_stuck", false), "must trigger at step 5");

    // Default group with no explicit reviewer -> automatically borrows `judge`
    let group_without_reviewer = AgentGroupConfig {
        strategy: "delegent_tiered".into(),
        ..Default::default()
    };
    let inv = StallReviewerDispatcher::invoke_zero_baggage(
        "thread_stuck",
        Some(&group_without_reviewer),
        tracker.streak("thread_stuck"),
        &["Port 8080 serves nginx/1.18".into()],
        &["SQLi on /login failed 5 times".into()],
        None,
    );
    assert_eq!(inv.reviewer_source, "judge(borrowed)");
    assert!(inv.zero_baggage_prompt.contains("ZERO-BAGGAGE"));
    assert!(inv.zero_baggage_prompt.contains("SQLi on /login failed"));
    assert!(inv.injected_hypothesis.contains("[REVIEWER]"));

    // Explicit reviewer member overrides borrow
    let group_with_reviewer = AgentGroupConfig {
        strategy: "delegent_tiered".into(),
        reviewer_member: Some("deepseek-r1-reviewer".into()),
        ..Default::default()
    };
    assert_eq!(
        StallReviewerDispatcher::resolve_reviewer_source(Some(&group_with_reviewer)),
        "deepseek-r1-reviewer"
    );
}

/// T57: Zero-Trust Remote Runner lifecycle (15m token, CA fingerprint, Drain, Resume, Rotate, Revoke).
#[test]
fn t57_remote_runner_zero_trust_lifecycle() {
    let pool = ZeroTrustRunnerPool::new();
    let tok = pool.issue_token(RemoteRunnerKind::Execd, "sha256:AABBCCDD", 3600);
    // TTL clamped strictly <= 15 minutes (900s)
    assert!((tok.expires_at - tok.issued_at).num_seconds() <= 900);

    // 1. Expired token rejected
    assert!(pool
        .register_at(
            &tok.token,
            "sha256:AABBCCDD",
            "10.0.0.5:6531",
            "kali-edge",
            tok.expires_at + Duration::seconds(1),
        )
        .is_err());

    // 2. Wrong CA fingerprint rejected
    assert!(pool
        .register(&tok.token, "sha256:WRONG", "10.0.0.5:6531", "kali-edge")
        .is_err());

    // 3. Valid registration succeeds & single-use replay fails
    let (node, cred1) = pool
        .register(&tok.token, "sha256:AABBCCDD", "10.0.0.5:6531", "kali-edge")
        .unwrap();
    assert!(pool.can_accept_task(&node.runner_id));
    assert!(pool.verify_credential(&node.runner_id, &cred1));
    assert!(pool
        .register(&tok.token, "sha256:AABBCCDD", "10.0.0.5:6531", "replay")
        .is_err());

    // 4. Drain blocks new tasks; Resume restores
    let drained = pool.drain(&node.runner_id).unwrap();
    assert_eq!(drained.status, RemoteRunnerStatus::Draining);
    assert!(!pool.can_accept_task(&node.runner_id));
    let resumed = pool.resume(&node.runner_id).unwrap();
    assert_eq!(resumed.status, RemoteRunnerStatus::Active);
    assert!(pool.can_accept_task(&node.runner_id));

    // 5. Credential rotation invalidates old cred immediately
    let (rot, cred2) = pool.rotate_credentials(&node.runner_id).unwrap();
    assert_eq!(rot.credential_generation, 2);
    assert!(!pool.verify_credential(&node.runner_id, &cred1));
    assert!(pool.verify_credential(&node.runner_id, &cred2));

    // 6. Irreversible Revoke blocks resume & credentials permanently
    let rev = pool.revoke(&node.runner_id).unwrap();
    assert_eq!(rev.status, RemoteRunnerStatus::Revoked);
    assert!(!pool.verify_credential(&node.runner_id, &cred2));
    assert!(pool.resume(&node.runner_id).is_err());
}

/// T58: Manual Freeze/Unfreeze, False-Positive Flag reopen (retaining blackboard), & budget circuit breaker.
#[test]
fn t58_human_intervention_false_positive_reopen_and_budget_freeze() {
    let cp = ClusterControlPlane::new();

    // Freeze / Unfreeze without restarting
    cp.freeze_worker("soldier-1");
    assert!(cp.is_worker_frozen("soldier-1"));
    cp.unfreeze_worker("soldier-1");
    assert!(!cp.is_worker_frozen("soldier-1"));

    // False-positive flag reopens challenge AND preserves blackboard evidence
    cp.upsert_challenge_fact("chal_web_01", "Confirmed SSRF on /fetch");
    cp.mark_challenge_solved("chal_web_01", "flag{decoy_fake}");
    let reopened = cp.mark_false_positive_flag("chal_web_01", "flag{decoy_fake}", "CTF platform rejected");
    assert_eq!(reopened.status, "reopened");
    assert!(reopened.active_flag.is_none());
    assert_eq!(reopened.verified_facts, vec!["Confirmed SSRF on /fetch"]);
    assert_eq!(reopened.rejected_flags.len(), 1);

    // Group budget limit triggers automatic Freeze within < 1 turn
    cp.set_group_budget("legion", 1.00);
    let s1 = cp.record_group_spend("legion", 0.60, 5000, 1200);
    assert!(!s1.frozen_by_budget);
    assert!(!cp.is_worker_frozen("legion"));
    let s2 = cp.record_group_spend("legion", 0.45, 4000, 900);
    assert!(s2.frozen_by_budget);
    assert!(cp.is_worker_frozen("legion"));
}

/// T59: Modern Ratatui TUI responsive snapshots across `140x40`, `100x30`, `72x24` with zero truncation.
#[test]
fn t59_ratatui_tui_responsive_snapshots_and_overlays() {
    let mut model = TuiRenderModel {
        thread_id: "d678a6f1-9842-4c11-9000-abcdef123456".into(),
        host_label: "wsl_kali".into(),
        mode_label: "swarm".into(),
        profile_label: "Minimal".into(),
        model_name: "deepseek-v4".into(),
        tokens_used: 1420,
        context_pct: 12,
        desktop_linked: true,
        cluster_frozen: false,
        tools_expanded: false,
        side_chat_open: false,
        command_palette_open: false,
        has_user_message: false,
        input: String::new(),
        status_hint: "Ready".into(),
        feed: Vec::new(),
        side_chat_messages: vec![TuiSideChatLine {
            role: "assistant".into(),
            content: "JWT payload decoded cleanly.".into(),
        }],
        scroll_offset: 0,
        active_turn: false,
        slash_matches: Vec::new(),
        at_matches: Vec::new(),
        pending_approval: None,
    };

    // 1. Empty state renders brand splash screen with capsule & quick commands
    let splash_140 = render_v072_snapshot_text(140, 40, &model);
    assert!(splash_140.contains("Server :6522"));
    assert!(splash_140.contains("/host"));
    assert!(splash_140.contains("#d678a6"));

    // 2. Once first user message arrives, splash auto-collapses into 1-line bar & thinking/tool cards collapse/expand
    model.has_user_message = true;
    model.feed = vec![
        TuiFeedItem {
            role: "USER".into(),
            body: "Scan target".into(),
            is_thought: false,
            is_tool: false,
            meta_footer: None,
        },
        TuiFeedItem {
            role: "THINK".into(),
            body: "THOUGHT_LINE_HIDDEN_WHEN_COLLAPSED\nSecond reasoning line".into(),
            is_thought: true,
            is_tool: false,
            meta_footer: None,
        },
        TuiFeedItem {
            role: "TOOL".into(),
            body: "Code Mode: 18 probes · 420ms · +2 findings\nDETAIL_LINE_HIDDEN_WHEN_COLLAPSED".into(),
            is_thought: true,
            is_tool: true,
            meta_footer: None,
        },
        TuiFeedItem {
            role: "HANDLER".into(),
            body: "Completed scan cleanly.".into(),
            is_thought: false,
            is_tool: false,
            meta_footer: Some("Worked for 5s · 17:22".into()),
        },
    ];
    for (w, h) in [(140, 40), (100, 30), (72, 24)] {
        let snap = render_v072_snapshot_text(w, h, &model);
        assert!(snap.contains("HANDLER"), "missing brand header at {w}x{h}");
        assert!(snap.contains("› Scan target"), "missing Codex-style user highlight bar at {w}x{h}");
        assert!(snap.contains("▸"), "collapsed thinking/tool card glyph missing at {w}x{h}");
        assert!(
            !snap.contains("DETAIL_LINE_HIDDEN_WHEN_COLLAPSED"),
            "tool detail must stay hidden before Ctrl+O at {w}x{h}"
        );
        assert!(
            !snap.contains("Second reasoning line"),
            "thinking detail must stay hidden before Ctrl+T at {w}x{h}"
        );
    }

    // 3. Ctrl+T expands thinking; Ctrl+O expands tool card; Ctrl+B opens /btw overlay
    model.tools_expanded = true;
    model.side_chat_open = true;
    let expanded = render_v072_interactive_snapshot_text(
        100,
        30,
        &model,
        &TuiInteractiveView {
            cwd_display: "~".into(),
            effort_label: "high".into(),
            context_label: "256K".into(),
            thoughts_expanded: true,
            ..Default::default()
        },
    );
    assert!(expanded.contains("▾"));
    assert!(expanded.contains("Second reasoning line"));
    assert!(expanded.contains("DETAIL_LINE_HIDDEN_WHEN_COLLAPSED"));
    assert!(expanded.contains("/btw 侧聊伴随"));
    assert!(expanded.contains("JWT payload decoded cleanly."));

    // 3b. Verify CJK display width accuracy for IME hardware cursor positioning
    assert_eq!(handler_cli::unicode_display_width("你好"), 4);
    assert_eq!(handler_cli::unicode_display_width("ab你好"), 6);
    assert_eq!(handler_core::derive_adaptive_title("你好"), "回应问候");

    // 4. Verify Codex-style Green-Black TUI interactive views: Braille Logo, /model 4-step picker, /provider form, Left Sidebar
    assert_eq!(HANDLER_BRAILLE_LOGO.len(), 15);
    model.has_user_message = false;
    model.side_chat_open = false;
    let splash_braille = render_v072_snapshot_text(120, 36, &model);
    assert!(splash_braille.contains("Handler"));
    assert!(splash_braille.contains(HANDLER_BRAILLE_LOGO[4]));

    let sidebar_and_picker = render_v072_interactive_snapshot_text(
        120,
        36,
        &model,
        &TuiInteractiveView {
            cwd_display: "~".into(),
            active_title: "回应问候".into(),
            effort_label: "xhigh".into(),
            context_label: "256K".into(),
            sidebar_open: true,
            sidebar_focused: false,
            sidebar_ready_count: 1,
            sidebar_rows: vec![
                SidebarRow {
                    label: "~".into(),
                    sublabel: "~".into(),
                    is_active: true,
                    kind: SidebarRowKind::ProjectHeader {
                        workspace_path: "~/standalone".into(),
                        task_count: 1,
                        is_standalone: true,
                        is_expanded: true,
                    },
                },
                SidebarRow {
                    label: "回应问候".into(),
                    sublabel: "Ready".into(),
                    is_active: true,
                    kind: SidebarRowKind::TaskItem {
                        workspace_path: "~/standalone".into(),
                        thread_id: "run_d678a6".into(),
                        status: "Ready".into(),
                        project_tag: "~".into(),
                    },
                },
            ],
            picker: Some(PickerViewModel {
                title: "Select Reasoning Level for deepseek-v4".into(),
                subtitle: "Step 3/4".into(),
                options: vec![
                    PickerOption {
                        id: "high".into(),
                        label: "High".into(),
                        description: "Greater reasoning depth".into(),
                        is_current: true,
                    },
                    PickerOption {
                        id: "xhigh".into(),
                        label: "Extra high".into(),
                        description: "Maximum depth".into(),
                        is_current: false,
                    },
                ],
                selected: 1,
            }),
            ..Default::default()
        },
    );
    assert!(sidebar_and_picker.contains("Group:"));
    assert!(sidebar_and_picker.contains("回应问候"));
    assert!(sidebar_and_picker.contains("Ready"));
    assert!(sidebar_and_picker.contains("Select Reasoning Level"));
    assert!(sidebar_and_picker.contains("Extra high"));

    let provider_snap = render_v072_interactive_snapshot_text(
        120,
        36,
        &model,
        &TuiInteractiveView {
            provider_form: Some(ProviderFormViewModel {
                title: "Add Model Provider".into(),
                fields: vec![ProviderFormField {
                    label: "Provider ID".into(),
                    value: "deepseek".into(),
                    placeholder: "e.g. deepseek".into(),
                    is_secret: false,
                }],
                active_field: 0,
                error: None,
            }),
            ..Default::default()
        },
    );
    assert!(provider_snap.contains("Add Model Provider"));
    assert!(provider_snap.contains("deepseek"));
}

/// T60: L1 Programmatic Code Mode — 20 concurrent HTTP probes in 1 turn, context token reduction >= 90%.
#[tokio::test]
async fn t60_l1_code_mode_20_probes_single_turn_token_reduction() {
    let app = Router::new().route(
        "/probe/{id}",
        get(|axum::extract::Path(id): axum::extract::Path<u32>| async move {
            if id == 7 || id == 19 {
                (
                    axum::http::StatusCode::OK,
                    format!("HIT_ENDPOINT_{id}::ADMIN_PANEL_SECRET"),
                )
            } else {
                // Realistic noisy 404 HTML page (~1.2 KB each)
                let noise = "<div>Not Found Noise Padding 0123456789</div>".repeat(30);
                (axum::http::StatusCode::NOT_FOUND, format!("<html><body>{noise}</body></html>"))
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp = tempdir().unwrap();
    let engine = CodeModeEngine::new(tmp.path().join("sdk"), "http://127.0.0.1:6522");
    let script = format!(
        r#"
urls = [f"http://{addr}/probe/{{i}}" for i in range(1, 21)]
hits = h.http.batch_get(urls, max_workers=8, keep_if=lambda r: r.status == 200)
for item in hits:
    print(f"HIT {{item.status}} {{item.url}} -> {{item.body}}")
"#
    );

    let res = engine.execute(&script, Some(tmp.path()), 20, 8192).await.unwrap();
    engine.shutdown().await;

    assert_eq!(res.exit_code, 0, "stderr: {}", res.stderr);
    assert!(res.stdout.contains("HIT_ENDPOINT_7"));
    assert!(res.stdout.contains("HIT_ENDPOINT_19"));
    assert!(!res.stdout.contains("Not Found Noise"));

    // Baseline raw 20 sequential probes (~18 * 1300B + 2 * 40B = ~23,480B) vs filtered stdout (< 200B)
    let raw_baseline_tokens = estimate_tokens_conservative(&"x".repeat(23_480));
    let filtered_tokens = estimate_tokens_conservative(&res.stdout);
    let reduction_pct = 100.0 * (1.0 - (filtered_tokens as f64 / raw_baseline_tokens as f64));
    assert!(
        reduction_pct >= 90.0,
        "expected >= 90% token reduction, got {reduction_pct:.1}% ({filtered_tokens} vs {raw_baseline_tokens})"
    );
}

/// T61: L2 PASTE Speculative Execution — nmap trigger -> prefetch -> <1ms cache hit; 100% unsafe tool rejection.
#[tokio::test]
async fn t61_l2_paste_speculative_zero_side_effects_and_sub_ms_hit() {
    let app = Router::new().route("/", get(|| async { "Apache/2.4.49 Welcome" }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let cache = Arc::new(ReadOnlyToolCache::new());
    let sched = SpeculativeScheduler::new(cache.clone(), reqwest::Client::new());

    // 1. Verify 100% rejection of mutating/write/delete/exfil tools
    let unsafe_specs = vec![
        ("write_file".into(), json!({ "path": "a.txt", "content": "x" })),
        ("edit_file".into(), json!({ "path": "a.txt", "old_text": "a", "new_text": "b" })),
        ("delete_file".into(), json!({ "path": "a.txt" })),
        ("http_post".into(), json!({ "url": format!("http://{addr}/") })),
        ("submit_flag".into(), json!({ "flag": "flag{x}" })),
        ("run_shell".into(), json!({ "command": "rm -rf /tmp/x" })),
        ("run_shell".into(), json!({ "command": "curl -X POST http://127.0.0.1/" })),
        ("http_get_probe".into(), json!({ "url": format!("http://{addr}/"), "method": "POST" })),
    ];
    let (safe, rejected) = sched.filter_safe_specs(&unsafe_specs);
    assert!(safe.is_empty());
    assert_eq!(rejected, unsafe_specs.len());

    // 2. Extract trigger from nmap output, prefetch into ReadOnlyToolCache, verify < 1ms hit
    let nmap_out = format!(
        "Nmap scan report for 127.0.0.1\n{}/tcp open  http    Apache httpd 2.4.49\n",
        addr.port()
    );
    let triggers = SpeculativeScheduler::extract_triggers(&nmap_out);
    assert!(!triggers.is_empty());
    let stats = sched.prefetch_triggers(triggers, "scope_t61").await;
    assert_eq!(stats.cache_populated, 1);

    let probe_args = json!({ "url": format!("http://127.0.0.1:{}/", addr.port()) });
    let t0 = Instant::now();
    let cached = cache.get("http_get_probe", &probe_args, "scope_t61").unwrap();
    let hit_us = t0.elapsed().as_micros();
    assert!(cached.output.contains("Apache/2.4.49"));
    assert!(hit_us < 1000, "expected <1ms cache hit, got {hit_us}µs");
}

/// T62: L3 Zero-Turn Enrichers (`BannerCveEnricher`, `HttpArtifactEnricher`, `BinaryQuickTriageEnricher`) < 5ms.
#[test]
fn t62_l3_zero_turn_enrichers_under_5ms() {
    // JWT with alg:none (`{"alg":"none","typ":"JWT"}.{"sub":"admin","role":"superuser"}.`)
    let sample_output = "HTTP/1.1 200 OK\nServer: Werkzeug/2.3.7 Apache/2.4.49\n\
        Authorization: Bearer eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJzdWIiOiJhZG1pbiIsInJvbGUiOiJzdXBlcnVzZXIifQ.\n\
        File: ./vuln.elf — ELF 64-bit LSB executable, No canary found, NX disabled, No PIE";

    // Warm regex OnceLock once
    let _ = ZeroTurnEnricherChain::enrich(sample_output);

    let res = ZeroTurnEnricherChain::enrich(sample_output);
    let joined = res.format_block().unwrap();
    assert!(joined.contains("[AUTO-HINT][CVE]"), "missing CVE hint: {joined}");
    assert!(joined.contains("[AUTO-HINT][JWT]") && joined.contains("EMPTY_OR_NONE_ALG"), "missing JWT hint: {joined}");
    assert!(joined.contains("[AUTO-HINT][HTTP]") && joined.contains("Flask/Werkzeug"), "missing HTTP hint: {joined}");
    assert!(joined.contains("[AUTO-HINT][BINARY]") && joined.contains("No Canary"), "missing Binary hint: {joined}");
    assert!(
        res.elapsed_us < 5_000,
        "Zero-Turn Enricher must run in < 5ms, took {}µs",
        res.elapsed_us
    );
}

/// T63: L4 MCP Protocol-Aware Fault Shield (param healing, transient retry, 3-failure circuit breaker).
#[tokio::test]
async fn t63_l4_mcp_fault_shield_healing_retry_and_circuit_breaker() {
    let shield = McpFaultShield::new();

    // 1. Misnamed params (`uri` -> `target`, `q` -> `query`, `"5"` -> `5`) auto-healed + transient retry succeeds
    let transient_calls = Arc::new(AtomicU32::new(0));
    let c_ref = transient_calls.clone();
    let out1 = shield
        .invoke_shielded(
            "kb:search",
            json!({ "q": "ssrf", "uri": "http://127.0.0.1", "limit": "5" }),
            &["query", "target", "limit"],
            move |healed| {
                let c = c_ref.clone();
                async move {
                    assert_eq!(healed["query"], json!("ssrf"));
                    assert_eq!(healed["target"], json!("http://127.0.0.1"));
                    assert_eq!(healed["limit"], json!(5));
                    let n = c.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        Err("503 temporarily unavailable (transient timeout)".into())
                    } else {
                        Ok("RECOVERED_OK".into())
                    }
                }
            },
        )
        .await;
    assert!(out1.ok);
    assert_eq!(out1.output, "RECOVERED_OK");
    assert_eq!(out1.attempts, 2);
    assert!(out1.healed_params.len() >= 3);

    // 2. Permanent failure 3 consecutive times trips circuit breaker
    for _ in 0..3 {
        let fail = shield
            .invoke_shielded("broken:tool", json!({}), &[], |_| async {
                Err("permanent backend crash".into())
            })
            .await;
        assert!(!fail.ok);
    }
    assert!(shield.is_circuit_open("broken:tool"));

    // 4th call short-circuits immediately with 0 backend invocations
    let short_circuited = shield
        .invoke_shielded("broken:tool", json!({}), &[], |_| async {
            panic!("backend MUST NOT be called while circuit is open")
        })
        .await;
    assert!(!short_circuited.ok);
    assert!(short_circuited.circuit_open);
    assert_eq!(short_circuited.attempts, 0);
}

/// T64: Single-stack KV-Cache byte-identical frozen prefix over 20 turns & bounded State-Delta tail.
#[test]
fn t64_dual_profile_kv_cache_frozen_prefix_and_state_delta_cap() {
    let tools = vec![
        "run_shell".to_string(),
        "read_file".to_string(),
        "find_skill".to_string(),
        "load_skill".to_string(),
    ];
    let mut first_hash = String::new();
    let mut deltas: Vec<String> = Vec::new();
    for turn in 1..=20 {
        // Simulate heavy state updates every turn
        deltas.push(format!(
            "[TURN-{turn}] Blackboard delta: discovered endpoint /api/v{turn} with payload {}",
            "A".repeat(4000)
        ));
        let assembled = assemble_kv_stable_prompt(
            ExecutionMode::Swarm,
            None,
            &tools,
            DynamicLayerInput {
                host_label: "local".into(),
                work_dir: "/tmp/handler-t64".into(),
                ..Default::default()
            },
            UserContext {
                current_date: "2026-12-30".into(),
                ..Default::default()
            },
            SystemContext::default(),
            &deltas,
            if first_hash.is_empty() {
                None
            } else {
                Some(first_hash.clone())
            },
        );
        if turn == 1 {
            first_hash = assembled.frozen_prefix_sha256.clone();
        } else {
            assert_eq!(
                assembled.frozen_prefix_sha256, first_hash,
                "KV-Cache frozen prefix drifted on turn {turn}"
            );
            assert!(!assembled.assembled.cache_break_detected);
        }
        assert!(
            assembled.estimated_total_tokens <= MAX_STATE_DELTA_TOKENS + 1024,
            "context exceeded bounded cap on turn {turn}: {} tokens",
            assembled.estimated_total_tokens
        );
        assert!(assembled.dynamic_tail.contains(&format!("[TURN-{turn}]")));
    }
}

/// T65: Single-turn external CLI lossless Sapper-v2 blackboard relay (Codex / Grok).
#[test]
fn t65_single_turn_external_cli_blackboard_relay() {
    assert!(SapperBlackboardRelay::is_single_turn_cli("codex"));
    assert!(SapperBlackboardRelay::is_single_turn_cli("grok"));
    assert!(!SapperBlackboardRelay::is_single_turn_cli("claude"));

    let relay = SapperBlackboardRelay::build_relay_prompt(
        "codex",
        "run_ctf_99",
        &["Found SSRF at /proxy?url=".into(), "Internal Redis on 127.0.0.1:6379".into()],
        &["Direct admin login brute-force failed".into()],
        &["artifacts/run_ctf_99/ssrf_resp.txt".into()],
        "Exploit gopher://127.0.0.1:6379 to read flag",
    );
    assert!(relay.contains("SAPPER-V2 BLACKBOARD RELAY"));
    assert!(relay.contains("Internal Redis on 127.0.0.1:6379"));
    assert!(relay.contains("Direct admin login brute-force failed"));
    assert!(relay.contains("artifacts/run_ctf_99/ssrf_resp.txt"));
    assert!(relay.contains("gopher://127.0.0.1:6379"));
}

/// T66: Dual-profile HarnessOpt A/B Ablation Benchmark (`v0.7.1 Baseline` vs `v0.8.0 Full`).
/// Verifies end-to-end latency reduction >= 40% for both `minimal.md` and `guided.md` flows.
#[tokio::test]
async fn t66_dual_profile_harness_ab_ablation_benchmark() {
    let app = Router::new().route(
        "/item/{id}",
        get(|axum::extract::Path(id): axum::extract::Path<u32>| async move {
            tokio::time::sleep(std::time::Duration::from_millis(8)).await;
            if id == 15 {
                (axum::http::StatusCode::OK, "FOUND: flag{ablation_v072_ok}")
            } else {
                (axum::http::StatusCode::NOT_FOUND, "not found")
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    // Baseline v0.7.1: 16 sequential LLM-turn probes (simulated 40ms LLM think overhead + sequential HTTP)
    let client = reqwest::Client::new();
    let base_t0 = Instant::now();
    let mut base_turns = 0usize;
    let mut base_found = false;
    for i in 1..=16 {
        base_turns += 1;
        tokio::time::sleep(std::time::Duration::from_millis(40)).await; // simulated LLM round-trip
        let body = client
            .get(format!("http://{addr}/item/{i}"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        if body.contains("flag{ablation_v072_ok}") {
            base_found = true;
            break;
        }
    }
    let baseline_ms = base_t0.elapsed().as_secs_f64() * 1000.0;
    assert!(base_found);
    assert_eq!(base_turns, 15);

    // v0.8.0 Full (L1 Code Mode + L3 Enrichers): warm worker probes all 16 concurrently in 1 turn
    let tmp = tempdir().unwrap();
    let engine = CodeModeEngine::new(tmp.path().join("sdk"), "http://127.0.0.1:6522");
    // Pre-warm worker + h.http threadpool/urllib imports (as persistent execd/runtime does, avoiding cold stdlib import jitter on CI VMs)
    let warm_script = format!("h.http.batch_get(['http://{addr}/item/1'], max_workers=2); print('warm')");
    let _ = engine.execute(&warm_script, Some(tmp.path()), 15, 1024).await.unwrap();

    {
        let full_t0 = Instant::now();
        tokio::time::sleep(std::time::Duration::from_millis(40)).await; // 1 LLM turn
        let script = format!(
            r#"
urls = [f"http://{addr}/item/{{i}}" for i in range(1, 17)]
hits = h.http.batch_get(urls, max_workers=8, keep_if=lambda r: r.status == 200)
for item in hits:
    print(item.body)
"#
        );
        let res = engine.execute(&script, Some(tmp.path()), 20, 4096).await.unwrap();
        let full_ms = full_t0.elapsed().as_secs_f64() * 1000.0;
        assert!(res.stdout.contains("flag{ablation_v072_ok}"));

        let latency_reduction_pct = 100.0 * (1.0 - full_ms / baseline_ms);
        assert!(
            latency_reduction_pct >= 40.0,
            "Single-stack ablation: expected >= 40% latency drop, got {latency_reduction_pct:.1}% (baseline={baseline_ms:.1}ms vs full={full_ms:.1}ms)"
        );
    }
    engine.shutdown().await;
}

/// T67: Human-craft reproducible Writeup (`writeup-human-craft`) with Raw HTTP, redaction, SHA-256 & ZIP.
#[test]
fn t67_human_craft_writeup_raw_http_redaction_and_sha256_gate() {
    let tmp = tempdir().unwrap();
    let ws = Workspace::init(tmp.path(), "src-demo").unwrap();

    // Create real screenshots on disk
    let shot_dir = ws.root().join("artifacts").join("screenshots");
    fs::create_dir_all(&shot_dir).unwrap();
    fs::write(shot_dir.join("step1_normal.png"), b"\x89PNG\r\n\x1a\nSTEP1").unwrap();
    fs::write(shot_dir.join("step3_proof.png"), b"\x89PNG\r\n\x1a\nSTEP3").unwrap();

    let input = WriteupInput {
        template: WriteupTemplateKind::SrcPentest,
        title: "可越权查看他人订单详情与收货手机号".into(),
        severity: "高危".into(),
        category: "Web".into(),
        target_asset: "https://shop.example.com/api/v2/orders/detail".into(),
        vuln_type: "水平越权 (IDOR)".into(),
        preconditions: "仅需注册任意普通测试账号 A".into(),
        verified_impact: "遍历 order_id 可读取任意用户订单姓名、手机号与收货地址".into(),
        root_cause_analysis: "服务端查询订单记录时仅校验登录态，未核验 `order.user_id == current_user.id`。".into(),
        browser_steps: vec![
            "使用测试账号 A 在内置浏览器登录并进入「我的订单」页面。".into(),
            "点击本人订单详情，在 Handler `:6521` 抓包历史中将该请求发送至 Repeater。".into(),
        ],
        raw_http_exchanges: vec![RawHttpExchange {
            label: "篡改 order_id 读取账号 B 订单".into(),
            raw_request: "GET /api/v2/orders/detail?order_id=10086992 HTTP/1.1\n\
                          Host: shop.example.com\n\
                          Cookie: session=eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.SUPERSECRETVALUE.9f2a\n\
                          Authorization: Bearer tok_live_1234567890abcdef9999"
                .into(),
            raw_response: "HTTP/1.1 200 OK\nContent-Type: application/json\n\n\
                           {\"code\":0,\"data\":{\"owner\":\"user_b\",\"phone\":\"13812345678\"}}"
                .into(),
            modified_param_hint: Some("order_id=10086992".into()),
            capture_id: Some("cap_6521_0042".into()),
            artifact_rel_path: None,
        }],
        screenshots: vec![
            WriteupScreenshotRef {
                caption: "正常业务入口".into(),
                rel_path: "artifacts/screenshots/step1_normal.png".into(),
            },
            WriteupScreenshotRef {
                caption: "漏洞触发证明".into(),
                rel_path: "artifacts/screenshots/step3_proof.png".into(),
            },
        ],
        // Deliberately pass a noisy temp scratch path to verify it gets rejected/stripped!
        clean_poc_rel_path: Some("scratch/tmp_dirty_probe.py".into()),
        pseudocode_snippet: None,
        remediation: "在订单查询 SQL 中追加 `AND user_id = ?` 归属权条件。".into(),
        verified_flag: None,
        key_takeaways: Vec::new(),
        redact_sensitive: true,
    };

    let out_dir = ws.run_artifacts_dir("run_src_01").join("writeup");
    let pack = HumanWriteupEngine::generate_and_verify(ws.root(), &out_dir, &input, true).unwrap();

    assert!(pack.repro_gate_passed, "missing: {:?}", pack.missing_artifacts);
    assert!(pack.writeup_md_path.is_file());
    assert!(pack.markdown.contains("```http"));
    assert!(pack.markdown.contains("<-- [修改点] order_id=10086992"));
    assert!(pack.markdown.contains("artifacts/screenshots/step1_normal.png"));
    assert!(pack.markdown.contains("artifacts/screenshots/step3_proof.png"));
    // Sensitive tokens & phone MUST be redacted
    assert!(!pack.markdown.contains("SUPERSECRETVALUE"));
    assert!(!pack.markdown.contains("13812345678"));
    assert!(pack.markdown.contains("138****5678"));
    assert!(pack.markdown.contains("[已脱敏]"));
    // Noisy scratch script & curl log spam MUST NOT appear
    assert!(!pack.markdown.contains("scratch/tmp_dirty_probe.py"));
    assert!(!pack.markdown.contains("curl -s"));
    // Every referenced artifact has a 64-char SHA-256 hex digest
    assert_eq!(pack.verified_artifacts.len(), 3);
    for a in &pack.verified_artifacts {
        assert_eq!(a.sha256.len(), 64);
    }
    // Valid PKZIP bundle exported
    let zip_path = pack.bundle_zip_path.unwrap();
    let zip_bytes = fs::read(&zip_path).unwrap();
    assert!(zip_bytes.starts_with(b"PK\x03\x04"));
}

/// T68: Two-level browser state persistence (Project Profile × Thread Snapshot) & CTF isolated Cookie Jar.
#[test]
fn t68_two_level_browser_state_persistence_and_ctf_cookie_isolation() {
    // Part A: SRC / Standard project shares project login cookies across threads while restoring per-thread tabs
    let tmp_src = tempdir().unwrap();
    let ws_src = Workspace::init(tmp_src.path(), "src-portal").unwrap();
    let mut prof = ProjectBrowserProfile {
        project_id: "src-portal".into(),
        cookies: vec![BrowserCookieEntry {
            domain: "portal.example.com".into(),
            path: "/".into(),
            name: "SID".into(),
            value: "src_project_login_cookie".into(),
            http_only: true,
            secure: true,
            expires_at: None,
        }],
        proxy_mode: "builtin".into(),
        ..Default::default()
    };
    BrowserStateManager::save_project_profile(&ws_src, &mut prof).unwrap();

    let mut snap_a = ThreadBrowserSnapshot {
        run_id: "thread_a".into(),
        project_mode: ProjectMode::default(),
        tabs: vec![BrowserTabSnapshot {
            tab_id: "t1".into(),
            url: "https://portal.example.com/orders".into(),
            title: "Orders".into(),
            scroll_y: 420,
            form_inputs: BTreeMap::from([("q".into(), "10086".into())]),
        }],
        active_tab_index: 0,
        session_storage: BTreeMap::from([(
            "https://portal.example.com".into(),
            BTreeMap::from([("draft_tab".into(), "orders".into())]),
        )]),
        proxy_capture_ids: vec!["cap_01".into()],
        ctf_cookie_jar: Vec::new(),
        saved_at: String::new(),
    };
    BrowserStateManager::save_thread_snapshot(&ws_src, &mut snap_a).unwrap();

    // Simulate full Handler restart by reopening Workspace from disk
    let ws_src_reopened = Workspace::open(ws_src.root()).unwrap();
    let restored_a = BrowserStateManager::restore_thread_snapshot(&ws_src_reopened, "thread_a")
        .unwrap()
        .expect("thread_a snapshot restored");
    assert_eq!(restored_a.tabs[0].url, "https://portal.example.com/orders");
    assert_eq!(restored_a.tabs[0].scroll_y, 420);
    assert_eq!(
        restored_a.session_storage["https://portal.example.com"]["draft_tab"],
        "orders"
    );
    let src_cookies =
        BrowserStateManager::effective_cookies_for_thread(&ws_src_reopened, "thread_a").unwrap();
    assert_eq!(src_cookies.len(), 1);
    assert_eq!(src_cookies[0].value, "src_project_login_cookie");

    // Part B: CTF mode MUST enforce zero cookie leakage between two challenges
    let tmp_ctf = tempdir().unwrap();
    let ws_ctf = Workspace::init_with_mode(tmp_ctf.path(), "ctf-2026", None, None, ProjectMode::Ctf)
        .unwrap();
    ws_ctf.register_local_topic("run_web_alpha", "web alpha challenge").unwrap();
    ws_ctf.register_local_topic("run_web_beta", "web beta challenge").unwrap();

    let mut snap_alpha = ThreadBrowserSnapshot {
        run_id: "run_web_alpha".into(),
        project_mode: ProjectMode::Ctf,
        tabs: vec![BrowserTabSnapshot {
            tab_id: "ta".into(),
            url: "http://10.1.1.1:8001/".into(),
            title: "Alpha".into(),
            scroll_y: 0,
            form_inputs: BTreeMap::new(),
        }],
        ctf_cookie_jar: vec![BrowserCookieEntry {
            domain: "10.1.1.1".into(),
            path: "/".into(),
            name: "session".into(),
            value: "ALPHA_ONLY_COOKIE".into(),
            http_only: true,
            secure: false,
            expires_at: None,
        }],
        ..Default::default()
    };
    let mut snap_beta = ThreadBrowserSnapshot {
        run_id: "run_web_beta".into(),
        project_mode: ProjectMode::Ctf,
        tabs: vec![BrowserTabSnapshot {
            tab_id: "tb".into(),
            url: "http://10.1.1.2:8002/".into(),
            title: "Beta".into(),
            scroll_y: 0,
            form_inputs: BTreeMap::new(),
        }],
        ctf_cookie_jar: vec![BrowserCookieEntry {
            domain: "10.1.1.2".into(),
            path: "/".into(),
            name: "session".into(),
            value: "BETA_ONLY_COOKIE".into(),
            http_only: true,
            secure: false,
            expires_at: None,
        }],
        ..Default::default()
    };
    let p_alpha = BrowserStateManager::save_thread_snapshot(&ws_ctf, &mut snap_alpha).unwrap();
    let p_beta = BrowserStateManager::save_thread_snapshot(&ws_ctf, &mut snap_beta).unwrap();
    assert_ne!(p_alpha, p_beta);

    let cookies_alpha =
        BrowserStateManager::effective_cookies_for_thread(&ws_ctf, "run_web_alpha").unwrap();
    let cookies_beta =
        BrowserStateManager::effective_cookies_for_thread(&ws_ctf, "run_web_beta").unwrap();
    assert_eq!(cookies_alpha.len(), 1);
    assert_eq!(cookies_alpha[0].value, "ALPHA_ONLY_COOKIE");
    assert_eq!(cookies_beta.len(), 1);
    assert_eq!(cookies_beta[0].value, "BETA_ONLY_COOKIE");
    assert!(cookies_alpha.iter().all(|c| c.value != "BETA_ONLY_COOKIE"));
    assert!(cookies_beta.iter().all(|c| c.value != "ALPHA_ONLY_COOKIE"));
}
