use std::sync::{Arc, Mutex as StdMutex};

use async_trait::async_trait;
use handler_brain::{BrainStore, PostMortemDistiller};
use handler_cli::{SoloEngine, SoloRunOptions};
use handler_core::{
    ExecutionMode, GlobalConfig, GraphEdge, GraphNode, NodeType, ReasoningEffort, RunMode,
    RunRecord, SkillRegistry, Verdict, VerdictStatus, Workspace,
};
use handler_gateway::{bind_gateway_with_probe, build_router, build_secret_store, GatewayState};
use handler_judge::{
    DualCoreJudge, JudgeEngine, JudgeRequest, JudgeResult, OfflineLocalJudge,
};
use handler_llm::{ContextTier, OpenAiCompatClient};
use handler_mcp::McpHub;
use handler_runner::select_backend;
use handler_store::GraphStore;
use handler_swarm::{
    AdapterExecContext, AgentAdapter, AgentTaskOutcome, CliAgentKind, ExecEnv, MasterWorkerConfig,
    SwarmResult, SwarmScheduler, SwarmSchedulerConfig, SwarmTask, WorkerLifecycleState,
};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex as AsyncMutex;

fn repo_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

async fn read_http_body(stream: &mut TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break buf.len();
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let headers = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut len = 0usize;
    for line in headers.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    while buf.len() < header_end + len {
        let n = stream.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    String::from_utf8_lossy(&buf[header_end..]).to_string()
}

async fn spawn_fast_llm_mock() -> (String, Arc<StdMutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(StdMutex::new(Vec::new()));
    let requests_bg = Arc::clone(&requests);

    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let rec = Arc::clone(&requests_bg);
            tokio::spawn(async move {
                let body = read_http_body(&mut stream).await;
                if let Ok(parsed) = serde_json::from_str::<Value>(&body) {
                    rec.lock().unwrap().push(parsed);
                }
                let payload = json!({
                    "id": "fast-mock",
                    "model": "qwen3.8-flash-next-gyro-m",
                    "choices": [{
                        "index": 0,
                        "message": {
                            "role": "assistant",
                            "content": "Fast Mode Diagnostic Answer: Port 6520 is isolated from legacy port 3425."
                        },
                        "finish_reason": "stop"
                    }]
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    (format!("http://127.0.0.1:{port}/v1"), requests)
}

struct MockCapabilityWorkerAdapter {
    id: String,
    specialties: Vec<String>,
}

#[async_trait]
impl AgentAdapter for MockCapabilityWorkerAdapter {
    fn adapter_id(&self) -> &str {
        &self.id
    }
    fn kind(&self) -> CliAgentKind {
        CliAgentKind::Codex
    }
    fn exec_env(&self) -> ExecEnv {
        ExecEnv::Host
    }
    fn max_ctx(&self) -> usize {
        128_000
    }
    fn specialties(&self) -> &[String] {
        &self.specialties
    }
    async fn execute_task(&self, ctx: AdapterExecContext) -> SwarmResult<AgentTaskOutcome> {
        let mut beat = ctx.heartbeat_tx.borrow().clone();
        beat.state = WorkerLifecycleState::Completed;
        let _ = ctx.heartbeat_tx.send(beat);

        // Echo prompt snippet so tests can confirm checkpoint injection
        let out = format!(
            "CONFIRMED BY {}: {}\nPROMPT_SEEN: {}",
            self.id, ctx.task.title, ctx.task.prompt
        );
        Ok(AgentTaskOutcome {
            worker_id: ctx.worker_id,
            task_id: ctx.task.task_id,
            adapter: self.id.clone(),
            exec_env: ExecEnv::Host,
            exit_code: Some(0),
            timed_out: false,
            rate_limited: false,
            context_saturated: false,
            output_text: out,
            evidence_path: None,
            estimated_tokens: 140,
            duration_ms: 12,
        })
    }
}

struct MockConfirmJudge;

#[async_trait]
impl JudgeEngine for MockConfirmJudge {
    async fn evaluate(&self, req: JudgeRequest) -> JudgeResult<Verdict> {
        Ok(Verdict::Confirmed {
            confidence: 0.94,
            source: handler_core::JudgeSource::HardGate,
            summary: format!("Confirmed: {}", req.hypothesis),
            evidence_path: req.evidence_path.clone(),
        })
    }
}

#[tokio::test]
async fn e2e_v03_port_probe_fast_mode_master_worker_gatyusha_and_brain_retract() {
    let root = repo_root();
    let cfg = GlobalConfig::load(&root.join("handler.toml")).expect("load handler.toml");
    assert_eq!(cfg.gateway.listen, "127.0.0.1:6520");

    // 1. Gateway port probing on occupied port (simulates Magpie/service port conflict)
    let occupied = TcpListener::bind("127.0.0.1:0").await.expect("bind occupied");
    let occupied_port = occupied.local_addr().unwrap().port();
    let preferred_addr = format!("127.0.0.1:{occupied_port}");
    let gw_state = Arc::new(
        GatewayState::from_config(cfg.clone(), Some(build_secret_store("memory"))).expect("gw"),
    );
    let bound = bind_gateway_with_probe(&preferred_addr)
        .await
        .expect("probe fallback bind");
    assert!(bound.port_shifted);
    let bound_port: u16 = bound
        .actual_addr
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .expect("parsed bound port");
    assert!(bound_port > occupied_port);
    let bound_addr = bound.actual_addr.clone();
    let app = build_router(Arc::clone(&gw_state));
    tokio::spawn(async move {
        let _ = axum::serve(bound.listener, app).await;
    });
    let health_resp: Value = reqwest::get(format!("http://{bound_addr}/health"))
        .await
        .expect("GET /health")
        .json()
        .await
        .expect("health json");
    assert_eq!(health_resp["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(health_resp["status"], "ok");
    drop(occupied);

    // 2. Fast zero-tool mode + ReasoningEffort::Low / XHigh token budgeting
    let temp = TempDir::new().expect("tempdir");
    let ws = Workspace::init(temp.path(), "v03-ws").expect("workspace");
    let store = Arc::new(AsyncMutex::new(
        GraphStore::open(&ws.graph_db_path()).expect("open graph.db"),
    ));
    let (mock_url, recorded_reqs) = spawn_fast_llm_mock().await;
    let client = OpenAiCompatClient::new(&mock_url, "", "qwen3.8-flash-next-gyro-m", 24576, 10)
        .expect("client");
    let judge = DualCoreJudge::new(
        true,
        Box::new(OfflineLocalJudge::new(
            client.clone(),
            root.join("prompts"),
            0.8,
            0.4,
        )),
    );
    let empty_hub = McpHub::connect_from_configs(&[], RunMode::OfflineSolo, 5, None)
        .await
        .expect("empty hub");
    let engine = SoloEngine::new(
        client.clone(),
        select_backend(&cfg.shell).expect("shell"),
        empty_hub,
        judge,
    )
    .with_execution_tuning(ExecutionMode::Fast, ReasoningEffort::Low);

    let skills = SkillRegistry::scan_dirs(&[root.join("skills")]).expect("skills");
    let fast_report = engine
        .run(
            &ws,
            Arc::clone(&store),
            &skills,
            &SoloRunOptions {
                target: "127.0.0.1".to_string(),
                goal: "Explain Handler port 6520 vs 3425".to_string(),
                mode: RunMode::OfflineSolo,
                tier: ContextTier::Tier1,
                max_rounds: 3,
                max_active_skills: 2,
                timeout_secs: 15,
                max_inline_bytes: 4096,
                stop_on_flag: true,
                direct_exec: false,
                prompts_dir: root.join("prompts"),
                existing_run_id: None,
            },
        )
        .await
        .expect("fast mode run");
    assert_eq!(fast_report.rounds_executed, 1);
    assert_eq!(fast_report.tasks_executed, 1);
    assert_eq!(fast_report.confirmed_count, 0);
    assert_eq!(recorded_reqs.lock().unwrap().len(), 1);
    assert_eq!(
        recorded_reqs.lock().unwrap()[0]["max_tokens"],
        ReasoningEffort::Low.max_output_tokens()
    );
    let fast_graph = store.lock().await.load_graph(&fast_report.run_id).expect("fast graph");
    assert!(!fast_graph.nodes.iter().any(|n| n.node_type == NodeType::Action));
    assert!(fast_graph.nodes.iter().any(|n| n.node_type == NodeType::Lesson && n.title.contains("Fast Direct Answer")));

    // 3. Gatyusha revision + stale propagation + CapabilityCheckpoint + MissingSkill
    let parent = GraphNode::new(&fast_report.run_id, NodeType::Hypothesis, "Root Scope", "Init check");
    let child = GraphNode::new(&fast_report.run_id, NodeType::Action, "Followup Action", "Depends on scope");
    {
        let guard = store.lock().await;
        guard.insert_node(&parent).expect("insert parent");
        guard.insert_node(&child).expect("insert child");
        guard
            .insert_edge(&GraphEdge::new(
                &fast_report.run_id,
                &parent.id,
                &child.id,
                handler_core::EdgeRelation::Tests,
            ))
            .expect("insert edge");
        let stale = guard
            .revise_node_and_propagate(
                &parent.id,
                &Verdict::Rejected {
                    reason: "Scope narrowed".to_string(),
                },
                "Scope narrowed by operator",
            )
            .expect("revise and propagate");
        assert!(stale.contains(&child.id));
        assert_eq!(guard.list_stale_nodes(&fast_report.run_id).unwrap().len(), 1);

        guard
            .record_missing_skill("Cloud Config Audit", &fast_report.run_id)
            .expect("record missing skill");
        assert_eq!(guard.list_missing_skills().unwrap().len(), 1);
    }

    let checkpoint = store
        .lock()
        .await
        .build_checkpoint(&fast_report.run_id)
        .expect("build checkpoint");

    // 4. Master-Worker mode injects CapabilityCheckpoint + creates NodeType::Capability
    let mut adapters: std::collections::HashMap<String, Vec<Arc<dyn AgentAdapter>>> =
        std::collections::HashMap::new();
    adapters.insert(
        "offline_solo".to_string(),
        vec![Arc::new(MockCapabilityWorkerAdapter {
            id: "codex-worker".to_string(),
            specialties: vec!["codex".to_string()],
        })],
    );
    let judge_mw: Arc<dyn JudgeEngine> = Arc::new(MockConfirmJudge);
    let scheduler = SwarmScheduler::new(adapters, judge_mw, SwarmSchedulerConfig::default());
    let mw_run = RunRecord::new("127.0.0.1", "Master-Worker verification", RunMode::OfflineSolo, "offline_solo");
    let mw_task = SwarmTask::new(
        &mw_run.id,
        "offline_solo",
        "Verify checkpoint handoff",
        "Verify capability preservation",
        "Check diagnostic endpoint",
        "CONFIRMED BY codex-worker",
    );
    let mw_report = scheduler
        .run_master_worker(
            &ws,
            Arc::clone(&store),
            mw_run,
            vec![mw_task],
            MasterWorkerConfig {
                subagent: Some("codex".to_string()),
                checkpoint: Some(checkpoint),
            },
        )
        .await
        .expect("master worker run");
    assert_eq!(mw_report.tasks_succeeded, 1);

    let mw_graph = store.lock().await.load_graph(&mw_report.run_id).expect("load mw graph");
    assert!(mw_graph
        .nodes
        .iter()
        .any(|n| n.node_type == NodeType::Capability));
    assert!(mw_graph
        .nodes
        .iter()
        .any(|n| n.verdict_status == Some(VerdictStatus::Confirmed)));

    // 5. Brain retract & restore lifecycle
    let brain_path = temp.path().join("brain.db");
    let brain = BrainStore::open(&brain_path).expect("brain open");
    let summary = PostMortemDistiller::distill_graph_deterministic(&brain, &mw_graph, "ws-test")
        .expect("distill");
    if let Some(card) = summary.cards_distilled.first() {
        brain
            .retract_card(&card.id, "Deprecated assumption")
            .expect("retract");
        assert!(brain.list_cards(None, 20).unwrap().is_empty());
        brain.restore_card(&card.id).expect("restore");
        assert_eq!(brain.list_cards(None, 20).unwrap().len(), 1);
    }
}
