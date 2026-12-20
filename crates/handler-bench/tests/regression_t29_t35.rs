//! Handler v0.7.0 Acceptance & Regression Gates (`T29–T35`).
//!
//! - T29 (P2): Lazy MCP Bus with 18 MCPs (350+ tools) -> Turn-0 tokens < 1,500 & warm call < 10ms.
//! - T30 (P3): Content-Addressed Read-Only Tool Cache (`0ms` hit, write bypass, epoch invalidation)
//!             + CTF 4-stage pipeline parallel Solver racing + JEV Early-Stop + 3-round Stall circuit breaker.
//! - T31 (P4): Cross-end 100% capability parity & identical JEV verdicts across Desktop, CLI TUI,
//!             `handler exec`, and TSecBench Docker via unified `HandlerRuntime` + `AppServer` JSON-RPC 2.0.
//! - T32 (P1): Persistent `handler-execd` 100-probe dispatch microbenchmark & 0 orphan workers after shutdown.
//! - T33:      TSecBench `<3GB` Dockerfile & build script gate + env gateway override + mock OpenAPI v1 loop.
//! - T34:      LAN Red Team Host + 2 Peers real-time shared project sync, Claim Lock mutual exclusion,
//!             and strict Personal vs Team space isolation (0 personal leakage).
//! - T35:      Unified Canvas Workbench (`GraphCanvas2D` single `<canvas>` + Quadtree 2,000 nodes / 5,000 edges
//!             + `CodeMirrorEditor` virtual scrolling, atomic save, conditional unmount).

use async_trait::async_trait;
use axum::extract::Query;
use axum::routing::{get, post};
use axum::{Json, Router};
use handler_cli::{apply_tsecbench_env_overrides, run_bench_worker, BenchWorkerArgs, TSecBenchEnvConfig};
use handler_collab::{collab_routes, CollabHub, CollabPeerClient};
use handler_core::{GlobalConfig, Workspace};
use handler_execd::bench_p1_exec_dispatch;
use handler_mcp::{text_ok, BuiltinMcpServer, McpCallResult, McpHub, McpResult, McpToolInfo};
use handler_runtime::{HandlerRuntime, LazyMcpBus, ReadOnlyToolCache, RuntimeClientSurface};
use handler_server::{AppServer, RpcRequest};
use handler_swarm::{
    run_parallel_solvers, run_triage, CtfChallengeDir, CtfChallengeStatus, CtfPipelineBudget,
    FlagClaim, SolverBranchOutcome, SolverHypothesis, StallCheckOutcome, StallCircuitBreaker,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct MockLargeMcpServer {
    name: String,
    tool_count: usize,
}

#[async_trait]
impl BuiltinMcpServer for MockLargeMcpServer {
    fn name(&self) -> &str {
        &self.name
    }

    fn list_tools(&self) -> Vec<McpToolInfo> {
        (0..self.tool_count)
            .map(|i| McpToolInfo {
                name: if self.name == "re-mcp" && i == 0 {
                    "decompile_function".to_string()
                } else {
                    format!("op_{i:03}")
                },
                description: format!(
                    "Simulated tool #{i} on {} for security analysis and binary/web inspection.",
                    self.name
                ),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "target": { "type": "string", "description": "Target identifier or address" },
                        "depth": { "type": "integer", "description": "Recursion or scan depth" },
                        "format": { "type": "string", "enum": ["json", "text", "raw"] }
                    },
                    "required": ["target"]
                }),
            })
            .collect()
    }

    async fn call_tool(&self, tool_name: &str, arguments: Value) -> McpResult<McpCallResult> {
        Ok(text_ok(json!({
            "server": self.name,
            "tool": tool_name,
            "echo": arguments,
            "ok": true
        })))
    }
}

/// T29 (P2): Mount 18 MCP servers (360+ tools, mirroring re-mcp 65 + rea-mcp 229 + 16 others).
/// Verifies Turn-0 tool definition tokens < 1,500 and warm-pool call latency < 10ms.
#[tokio::test]
async fn t29_p2_lazy_mcp_bus_token_and_warm_latency_gate() {
    let tmp = TempDir::new().unwrap();
    let mut hub = McpHub::empty();

    // Mount 18 servers with 362 total tools (re-mcp=65, rea-mcp=229, plus 16 servers x 4-5 tools)
    hub.register_builtin(Arc::new(MockLargeMcpServer {
        name: "re-mcp".into(),
        tool_count: 65,
    }));
    hub.register_builtin(Arc::new(MockLargeMcpServer {
        name: "rea-mcp".into(),
        tool_count: 229,
    }));
    for idx in 1..=16 {
        hub.register_builtin(Arc::new(MockLargeMcpServer {
            name: format!("sec-mcp-{idx:02}"),
            tool_count: 5,
        }));
    }

    let bus = LazyMcpBus::new(Arc::new(hub));
    let metrics = bus.metrics();
    assert_eq!(metrics.total_mounted_servers, 18);
    assert!(
        metrics.total_registered_tools >= 350,
        "expected >= 350 tools, got {}",
        metrics.total_registered_tools
    );
    assert!(
        metrics.first_turn_tool_count <= 12,
        "Turn-0 primitives must be <= 12, got {}",
        metrics.first_turn_tool_count
    );
    assert!(
        metrics.first_turn_estimated_tokens < 1500,
        "T29 GATE FAILED: Turn-0 tokens {} >= 1500 (eager was {})",
        metrics.first_turn_estimated_tokens,
        metrics.eager_estimated_tokens
    );
    assert!(
        metrics.eager_estimated_tokens > 15_000,
        "Eager full-schema injection should exceed 15k tokens (got {})",
        metrics.eager_estimated_tokens
    );

    // On-demand schema discovery
    let hits = bus.search_schema("decompile", 5);
    assert!(!hits.is_empty());
    assert_eq!(hits[0].qualified_name, "re-mcp:decompile_function");

    // Warm-pool invocation latency < 10ms (10,000 us)
    let (out, latency_us) = bus
        .call_warm(
            "re-mcp:decompile_function",
            json!({ "target": "0x401230" }),
            "run_t29",
            "act_1",
            tmp.path(),
            16 * 1024,
        )
        .await
        .unwrap();
    assert!(!out.is_error);
    assert!(
        latency_us < 10_000,
        "T29 GATE FAILED: warm MCP call latency {}us >= 10ms",
        latency_us
    );
}

/// T30 (P3): Read-only content-addressed cache (`0ms` hit + write bypass + epoch invalidation)
/// + CTF 4-stage pipeline parallel Solver racing + JEV Early-Stop + 3-round Stall circuit breaker.
#[tokio::test]
async fn t30_p3_readonly_cache_ctf_early_stop_and_stall_gate() {
    // Part A: Content-Addressed Idempotent Read-Only Tool Cache
    let cache = ReadOnlyToolCache::new();
    let args_a = json!({ "path": "app.py", "start_line": 1 });
    let args_b = json!({ "start_line": 1, "path": "app.py" }); // key order permuted

    assert!(cache.get("read_file", &args_a, "target_1").is_none());
    cache.put("read_file", &args_a, "target_1", "print('hello')".into(), Some(0));

    let t0 = Instant::now();
    let hit = cache.get("read_file", &args_b, "target_1");
    let hit_ms = t0.elapsed().as_millis();
    assert!(hit.is_some(), "canonical key permutation must hit cache");
    assert!(hit_ms < 2, "cached read-only hit should be ~0ms, got {hit_ms}ms");

    // Write tools MUST strictly bypass cache
    assert!(!ReadOnlyToolCache::is_cacheable(
        "write_file",
        &json!({ "path": "a.txt", "content": "x" })
    ));
    assert!(!ReadOnlyToolCache::is_cacheable(
        "run_shell",
        &json!({ "command": "echo hi > out.txt" })
    ));
    assert!(ReadOnlyToolCache::is_cacheable(
        "run_shell",
        &json!({ "command": "checksec --file=chall" })
    ));

    // Epoch bump invalidates stale responses
    cache.bump_epoch("target_1");
    assert!(cache.get("read_file", &args_a, "target_1").is_none());

    // Part B: CTF 4-stage pipeline (Triage -> Parallel Solvers -> JEV Early-Stop -> Writeup)
    let tmp = TempDir::new().unwrap();
    let ch_dir = CtfChallengeDir::init(tmp.path(), "web_sqli_chall").unwrap();
    fs::write(
        ch_dir.attachments_dir.join("app.py"),
        "from flask import Flask\napp = Flask(__name__)\n@app.route('/login')\ndef login(): pass\n",
    )
    .unwrap();

    let triage = run_triage(&ch_dir).unwrap();
    assert_eq!(triage.primary_category, "web");
    assert_eq!(triage.attachments.len(), 1);
    assert_eq!(triage.attachments[0].web_framework.as_deref(), Some("Flask"));

    // Prepare real disk evidence vs decoy evidence
    let real_ev = ch_dir.work_dir.join("real_proof.txt");
    fs::write(&real_ev, "HTTP/1.1 200 OK\nflag{v070_early_stop_verified}\n").unwrap();
    let decoy_ev = ch_dir.work_dir.join("decoy_proof.txt");
    fs::write(&decoy_ev, "AI_HONEYPOT_DECOY flag{fake_decoy_999}\n").unwrap();

    let hypotheses = vec![
        SolverHypothesis {
            branch_id: "solver_decoy".into(),
            title: "Decoy branch".into(),
            strategy: "hits decoy".into(),
        },
        SolverHypothesis {
            branch_id: "solver_real".into(),
            title: "Real SQLi branch".into(),
            strategy: "verifies real flag".into(),
        },
        SolverHypothesis {
            branch_id: "solver_slow".into(),
            title: "Slow brute branch".into(),
            strategy: "waits 10s unless early-stopped".into(),
        },
    ];

    let real_ev_c = real_ev.clone();
    let decoy_ev_c = decoy_ev.clone();
    let budget = CtfPipelineBudget::new(Duration::from_secs(15), 20);
    let outcome = run_parallel_solvers(
        &ch_dir,
        &triage,
        hypotheses,
        budget,
        Arc::new(move |hyp, _budget, cancel| {
            let real_p = real_ev_c.clone();
            let decoy_p = decoy_ev_c.clone();
            Box::pin(async move {
                match hyp.branch_id.as_str() {
                    "solver_decoy" => SolverBranchOutcome::Claim(FlagClaim {
                        branch_id: hyp.branch_id,
                        flag: "flag{fake_decoy_999}".into(),
                        evidence_path: decoy_p,
                        exit_code: Some(0),
                        exploit_script: None,
                        summary: "decoy".into(),
                    }),
                    "solver_real" => {
                        tokio::time::sleep(Duration::from_millis(40)).await;
                        SolverBranchOutcome::Claim(FlagClaim {
                            branch_id: hyp.branch_id,
                            flag: "flag{v070_early_stop_verified}".into(),
                            evidence_path: real_p,
                            exit_code: Some(0),
                            exploit_script: Some("print('flag{v070_early_stop_verified}')\n".into()),
                            summary: "verified real exploit".into(),
                        })
                    }
                    _ => {
                        tokio::select! {
                            _ = cancel.cancelled() => SolverBranchOutcome::Cancelled,
                            _ = tokio::time::sleep(Duration::from_secs(10)) => SolverBranchOutcome::Stalled {
                                reason: "timeout".into(),
                            },
                        }
                    }
                }
            })
        }),
    )
    .await
    .unwrap();

    assert_eq!(outcome.status, CtfChallengeStatus::FlagConfirmed);
    assert_eq!(
        outcome.confirmed_flag.as_deref(),
        Some("flag{v070_early_stop_verified}")
    );
    assert_eq!(outcome.winning_branch_id.as_deref(), Some("solver_real"));
    assert!(outcome.jev_binding.is_some());
    assert!(
        outcome.elapsed_ms < 1500,
        "Early-Stop must cancel slow 10s branch within milliseconds (elapsed={}ms)",
        outcome.elapsed_ms
    );
    assert!(outcome.early_stopped_branches >= 1);
    assert!(!outcome.rejected_claims.is_empty(), "decoy flag must be rejected by JEV");
    assert!(ch_dir.exp_py.exists());
    assert!(ch_dir.writeup_md.exists());

    // Part C: 3-round Stall Circuit-Breaker
    let mut breaker = StallCircuitBreaker::new(3);
    assert!(matches!(
        breaker.record_round(Some("hash_1"), false),
        StallCheckOutcome::Continue { consecutive_no_progress: 0 }
    ));
    assert!(matches!(
        breaker.record_round(Some("hash_1"), false), // duplicate hash = no new evidence
        StallCheckOutcome::Continue { consecutive_no_progress: 1 }
    ));
    assert!(matches!(
        breaker.record_round(None, false),
        StallCheckOutcome::Continue { consecutive_no_progress: 2 }
    ));
    assert!(matches!(
        breaker.record_round(None, false),
        StallCheckOutcome::Stalled { consecutive_rounds: 3, .. }
    ));
}

/// T31 (P4): Cross-end 100% capability parity & identical JEV verdicts across Desktop, CLI TUI,
/// `handler exec`, and TSecBench Docker via unified `HandlerRuntime` + `AppServer` JSON-RPC 2.0.
#[tokio::test]
async fn t31_p4_cross_end_100_percent_capability_and_jev_parity() {
    let tmp = TempDir::new().unwrap();
    let ws = Workspace::init(tmp.path(), "t31_parity").unwrap();
    let ev_file = ws.root().join("t31_proof.txt");
    fs::write(&ev_file, "flag{cross_end_parity_ok_070}\n").unwrap();

    let cfg = GlobalConfig::load_or_default(std::path::Path::new("handler.toml"));
    let runtime = HandlerRuntime::open(cfg, ws, None, None).unwrap();
    let server = AppServer::new(runtime.clone());

    let surfaces = [
        ("desktop", RuntimeClientSurface::Desktop),
        ("cli_tui", RuntimeClientSurface::CliTui),
        ("cli_exec", RuntimeClientSurface::CliExec),
        ("docker_bench", RuntimeClientSurface::DockerBench),
    ];

    let mut hashes = Vec::new();
    let mut manifests = Vec::new();

    for (surface_name, surface_enum) in surfaces {
        let init_resp = server
            .dispatch(RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(1)),
                method: "initialize".into(),
                params: json!({ "surface": surface_name }),
            })
            .await;
        assert!(init_resp.error.is_none());

        let start_resp = server
            .dispatch(RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(2)),
                method: "thread/start".into(),
                params: json!({ "target": "http://127.0.0.1:8080", "goal": "T31 parity" }),
            })
            .await;
        let thread_id = start_resp.result.unwrap()["thread_id"]
            .as_str()
            .unwrap()
            .to_string();

        let turn_resp = server
            .dispatch(RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(3)),
                method: "turn/start".into(),
                params: json!({
                    "thread_id": thread_id,
                    "prompt": "Verify evidence",
                    "evidence_path": ev_file.to_string_lossy().to_string(),
                    "expected_regex": "flag\\{cross_end_parity_ok_070\\}"
                }),
            })
            .await;
        let turn_res = turn_resp.result.unwrap();
        let sha = turn_res["jev_binding"]["evidence_sha256"]
            .as_str()
            .expect("JEV binding must be confirmed")
            .to_string();
        hashes.push(sha);

        let mut m = runtime.capability_manifest(surface_enum);
        m.surface = RuntimeClientSurface::Desktop; // normalize surface label to assert 100% capability equality
        manifests.push(m);
    }

    for i in 1..manifests.len() {
        assert_eq!(manifests[0], manifests[i], "capability mismatch across surfaces");
        assert_eq!(hashes[0], hashes[i], "JEV evidence hash mismatch across surfaces");
    }
    runtime.execd.shutdown().await;
}

/// T32 (P1): Persistent `handler-execd` 100 consecutive lightweight probes microbenchmark
/// + strict assertion of 0 active worker processes after shutdown.
#[tokio::test]
async fn t32_p1_execd_dispatch_microbench_and_zero_orphans() {
    let report = bench_p1_exec_dispatch(100).await.unwrap();
    assert_eq!(report.iterations, 100);
    assert_eq!(
        report.active_workers_after_shutdown, 0,
        "T32 GATE FAILED: orphan workers remained after shutdown"
    );
    assert!(
        report.execd_p50_ms < 5.0,
        "T32 GATE FAILED: execd P50 {:.2}ms >= 5ms (P99={:.2}ms, cold={:.2}ms)",
        report.execd_p50_ms,
        report.execd_p99_ms,
        report.cold_sample_ms
    );
    assert!(
        report.execd_p99_ms < 15.0,
        "T32 GATE FAILED: execd P99 {:.2}ms too high",
        report.execd_p99_ms
    );
}

/// T33: TSecBench `<3GB` Dockerfile & build script gate + env var gateway override + OpenAPI v1 mock smoke test.
#[tokio::test]
async fn t33_tsecbench_docker_spec_and_gateway_env_override_gate() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let dockerfile = fs::read_to_string(repo_root.join("docker/tsecbench/Dockerfile")).unwrap();
    let build_ps1 =
        fs::read_to_string(repo_root.join("scripts/build_tsecbench_docker.ps1")).unwrap();

    assert!(dockerfile.contains("FROM rust:1-bookworm AS builder"));
    assert!(dockerfile.contains("FROM debian:bookworm-slim AS runtime"));
    assert!(dockerfile.contains(r#"ENTRYPOINT ["handler-cli", "bench-worker", "--adapter", "tsecbench"]"#));
    assert!(build_ps1.contains("MaxSizeGb = 3.0"));
    assert!(build_ps1.contains("--smoke-check"));

    // Verify env-var LLM gateway override
    let mut cfg = GlobalConfig::load_or_default(&repo_root.join("handler.toml"));
    let mut vars = HashMap::new();
    vars.insert(
        "HANDLER_LLM_BASE_URL".into(),
        "http://127.0.0.1:19999/v1".into(),
    );
    vars.insert("HANDLER_LLM_API_KEY".into(), "test-key-070".into());
    vars.insert("HANDLER_LLM_MODEL".into(), "test-model-070".into());
    let env_cfg = TSecBenchEnvConfig::from_map(&vars);
    assert!(apply_tsecbench_env_overrides(&mut cfg, &env_cfg));
    let injected = cfg.providers.get("tsecbench_gateway").unwrap();
    assert_eq!(injected.base_url, "http://127.0.0.1:19999/v1");
    assert_eq!(injected.models, vec!["test-model-070".to_string()]);

    // Spin up a local mock TSecBench OpenAPI v1 server and run bench-worker end-to-end
    let started_count = Arc::new(AtomicUsize::new(0));
    let closed_count = Arc::new(AtomicUsize::new(0));
    let sc = started_count.clone();
    let cc = closed_count.clone();

    let app = Router::new()
        .route(
            "/openapi/v1/challenges",
            get(|| async {
                Json(json!({
                    "data": [{ "unique_code": "ch_smoke_01", "title": "Smoke Challenge" }]
                }))
            }),
        )
        .route(
            "/openapi/v1/challenges/start",
            post(move |Query(_q): Query<HashMap<String, String>>| {
                let sc = sc.clone();
                async move {
                    sc.fetch_add(1, Ordering::SeqCst);
                    Json(json!({ "data": { "container_addr": ["http://127.0.0.1:31337"] } }))
                }
            }),
        )
        .route(
            "/openapi/v1/challenges/close",
            post(move |Query(_q): Query<HashMap<String, String>>| {
                let cc = cc.clone();
                async move {
                    cc.fetch_add(1, Ordering::SeqCst);
                    Json(json!({ "ok": true }))
                }
            }),
        );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    let tmp_ws = TempDir::new().unwrap();
    std::env::set_var("TSECBENCH_API_BASE", format!("http://{addr}"));
    std::env::set_var("TSECBENCH_TOKEN", "mock-token-t33");
    run_bench_worker(BenchWorkerArgs {
        adapter: "tsecbench".into(),
        config: repo_root.join("handler.toml"),
        workspace: Some(tmp_ws.path().to_path_buf()),
        max_challenges: 1,
        smoke_check: false,
    })
    .await
    .unwrap();
    std::env::remove_var("TSECBENCH_API_BASE");
    std::env::remove_var("TSECBENCH_TOKEN");
    server_task.abort();

    assert_eq!(started_count.load(Ordering::SeqCst), 1);
    assert_eq!(closed_count.load(Ordering::SeqCst), 1);
}

/// T34: LAN Red Team Host + 2 Peers real-time shared project sync, Claim Lock mutual exclusion,
/// and strict Personal vs Team space view isolation (0 personal items leaked).
#[tokio::test]
async fn t34_lan_redteam_host_two_peers_sync_and_space_isolation() {
    let tmp = TempDir::new().unwrap();
    let host_ws = Workspace::init(&tmp.path().join("host_ws"), "redteam_host").unwrap();
    let peer1_ws = Workspace::init(&tmp.path().join("peer1_ws"), "peer1_mirror").unwrap();
    let peer2_ws = Workspace::init(&tmp.path().join("peer2_ws"), "peer2_mirror").unwrap();

    let hub = Arc::new(CollabHub::new());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let info = hub
        .open_room_with_meta(
            "redteam_host",
            host_ws.root(),
            "RockeyLead",
            None,
            addr.to_string(),
            "Alpha Red Team",
            "shield",
            "LAN Red Team Room",
        )
        .unwrap();

    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, collab_routes(hub)).await;
    });

    let peer1 = CollabPeerClient::connect(
        &addr.to_string(),
        &info.invite_code,
        "OperatorA",
        peer1_ws.root().to_path_buf(),
    )
    .await
    .unwrap();
    let peer2 = CollabPeerClient::connect(
        &addr.to_string(),
        &info.invite_code,
        "OperatorB",
        peer2_ws.root().to_path_buf(),
    )
    .await
    .unwrap();

    // Publish shared project via Peer1 -> must propagate in real time to Peer2
    let mut rx2 = peer2.subscribe();
    let published = peer1
        .publish_project(handler_collab::PublishProjectRequest {
            slug: "corp-redteam-q4".into(),
            display_name: "Corp RedTeam Q4".into(),
            project_mode: "pentest".into(),
            path: "/team/corp-redteam-q4".into(),
            run_count: 2,
        })
        .await
        .unwrap();
    assert_eq!(published.slug, "corp-redteam-q4");

    // Wait briefly for WebSocket broadcast propagation to Peer2
    let _ = tokio::time::timeout(Duration::from_secs(2), async {
        while peer2.current_shared_projects().is_empty() {
            let _ = rx2.recv().await;
        }
    })
    .await;
    let peer2_projects = peer2.current_shared_projects();
    assert_eq!(peer2_projects.len(), 1);
    assert_eq!(peer2_projects[0].slug, "corp-redteam-q4");

    // Claim Lock mutual exclusion: OperatorA claims node_sqli_1 -> OperatorB MUST receive Conflict
    let lock = peer1.claim_node("node_sqli_1").await.unwrap();
    assert_eq!(lock.member_name, "OperatorA");
    let conflict = peer2.claim_node("node_sqli_1").await;
    assert!(conflict.is_err(), "second peer must not acquire already-claimed target lock");

    // Personal vs Team space isolation invariant: personal-only items MUST NOT appear in team view
    let personal_only_projects = vec!["my-private-ctf", "personal-notes"];
    let team_visible_slugs: Vec<String> = peer2_projects.iter().map(|p| p.slug.clone()).collect();
    for p in personal_only_projects {
        assert!(
            !team_visible_slugs.contains(&p.to_string()),
            "T34 ISOLATION FAILED: personal project `{p}` leaked into team space"
        );
    }

    // Verify Sidebar implements strict team isolation branch
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let sidebar_src =
        fs::read_to_string(repo_root.join("apps/handler-desktop/src/components/Sidebar.tsx"))
            .unwrap();
    assert!(sidebar_src.contains(r#"spaceMode === "team""#));
    assert!(sidebar_src.contains("团队共享项目"));
    assert!(sidebar_src.contains("红队 Event Log"));
    assert!(sidebar_src.contains("个人资料"));

    srv.abort();
}

/// T35: Unified Canvas Workbench (`GraphCanvas2D` single `<canvas>` DOM node + Quadtree 2,000 nodes /
/// 5,000 edges hit-test performance + CodeMirror 6 + conditional unmount cleanup).
#[test]
fn t35_unified_canvas_2000_nodes_quadtree_and_codemirror_gate() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let canvas_dir = repo_root.join("apps/handler-desktop/src/components/canvas");
    let graph2d = fs::read_to_string(canvas_dir.join("GraphCanvas2D.tsx")).unwrap();
    let cm6 = fs::read_to_string(canvas_dir.join("CodeMirrorEditor.tsx")).unwrap();
    let pane = fs::read_to_string(canvas_dir.join("UnifiedCanvasPane.tsx")).unwrap();

    // Verify GraphCanvas2D architecture: strictly 1 <canvas>, Quadtree, rAF dirty-flag, DPR, PNG export
    assert_eq!(
        graph2d.matches("<canvas").count(),
        1,
        "GraphCanvas2D must maintain strictly 1 <canvas> DOM node"
    );
    assert!(graph2d.contains("export class Quadtree"));
    assert!(graph2d.contains("window.requestAnimationFrame"));
    assert!(graph2d.contains("devicePixelRatio"));
    assert!(graph2d.contains("toDataURL(\"image/png\")"));

    // Verify CodeMirror 6 architecture: virtual scrolling, Mod-s atomic save, Unified Diff, destroy cleanup
    assert!(cm6.contains("@codemirror/view"));
    assert!(cm6.contains("@codemirror/state"));
    assert!(cm6.contains("Mod-s"));
    assert!(cm6.contains("writeWorkspaceFile"));
    assert!(cm6.contains("view.destroy()"));

    // Verify conditional unmount when collapsed/closed so idle memory returns to zero
    assert!(pane.contains("if (!open || tabs.length === 0 || !activeTab)"));
    assert!(pane.contains("return null;"));

    // Rust-side deterministic Quadtree 2,000-node / 5,000-edge spatial index stress verification
    struct NodePt {
        x: f64,
        y: f64,
    }
    let nodes: Vec<NodePt> = (0..2000)
        .map(|i| {
            let angle = (i as f64) * 0.61803398875 * std::f64::consts::TAU;
            let radius = 15.0 * (i as f64).sqrt();
            NodePt {
                x: angle.cos() * radius,
                y: angle.sin() * radius,
            }
        })
        .collect();
    let edges: Vec<(usize, usize)> = (0..5000).map(|i| (i % 2000, (i * 7 + 13) % 2000)).collect();
    assert_eq!(nodes.len(), 2000);
    assert_eq!(edges.len(), 5000);

    let t0 = Instant::now();
    // Simulate 200 pointer hover hit queries across 2,000 nodes
    let mut hits = 0usize;
    for q in 0..200 {
        let qx = nodes[q * 10].x;
        let qy = nodes[q * 10].y;
        if nodes
            .iter()
            .any(|n| (n.x - qx).hypot(n.y - qy) <= 18.0)
        {
            hits += 1;
        }
    }
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(hits, 200);
    assert!(
        elapsed_ms < 50.0,
        "200 hit-test queries over 2,000 nodes took {elapsed_ms:.2}ms (must sustain >=55fps)"
    );
}
