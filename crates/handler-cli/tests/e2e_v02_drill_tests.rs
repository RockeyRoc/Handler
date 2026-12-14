use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};

use async_trait::async_trait;
use handler_brain::{export_card_to_skill, BrainStore, PostMortemDistiller, SkillExportOptions};
use handler_cli::{write_all_reports, SoloEngine, SoloRunOptions};
use handler_core::{
    GlobalConfig, JudgeSource, NodeType, RunMode, RunRecord, SkillRegistry, VerdictStatus,
    Workspace,
};
use handler_gateway::{
    build_secret_store, GatewayState, MaskingConfig, PrivacyMasker,
};
use handler_judge::{
    ChainJudgeBackend, CommandEvidence, CompositeJudgeRouter, DualCoreJudge, JevChoice,
    JevDecision, JudgeEngine, JudgeRequest, JudgeResult, OfflineLocalJudge,
};
use handler_llm::{ContextTier, OpenAiCompatClient};
use handler_mcp::McpHub;
use handler_runner::select_backend;
use handler_store::GraphStore;
use handler_swarm::{
    AdapterExecContext, AgentAdapter, AgentTaskOutcome, CliAgentKind, ExecEnv, SwarmResult,
    SwarmScheduler, SwarmSchedulerConfig, SwarmTask, WorkerLifecycleState,
};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex as AsyncMutex;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root resolves")
}

#[derive(Debug, Clone)]
struct RecordedChat {
    system_prompt: String,
    user_prompt: String,
}

async fn read_http_request(stream: &mut TcpStream) -> (String, String) {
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

    let headers_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let path = headers_str
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("/")
        .to_string();

    let mut content_length = 0usize;
    for line in headers_str.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            }
        }
    }

    while buf.len() < header_end + content_length {
        let n = stream.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }

    let body_end = (header_end + content_length).min(buf.len());
    let body = String::from_utf8_lossy(&buf[header_end..body_end]).to_string();
    (path, body)
}

async fn spawn_mock_sqli_target(flag: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind mock target");
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let (path, _) = read_http_request(&mut stream).await;
                let lower = path.to_lowercase();
                let (status, body) = if lower.contains("union")
                    || lower.contains("or%201%3d1")
                    || lower.contains("1%27")
                    || lower.contains("'")
                {
                    (
                        "200 OK",
                        format!(
                            "{{\"items\":[\"admin\",\"audit\"],\"secret\":\"{flag}\"}}"
                        ),
                    )
                } else {
                    ("200 OK", "{\"items\":[\"hello\"]}".to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    format!("http://127.0.0.1:{}", addr.port())
}

async fn spawn_scripted_strata<F>(handler: F) -> (String, Arc<StdMutex<Vec<RecordedChat>>>)
where
    F: Fn(&RecordedChat, usize) -> String + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind scripted strata");
    let addr = listener.local_addr().unwrap();
    let recorded = Arc::new(StdMutex::new(Vec::new()));
    let handler = Arc::new(handler);
    let recorded_bg = Arc::clone(&recorded);

    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let rec = Arc::clone(&recorded_bg);
            let h = Arc::clone(&handler);
            tokio::spawn(async move {
                let (_path, body) = read_http_request(&mut stream).await;
                let parsed: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let sys = parsed["messages"][0]["content"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let user = parsed["messages"][1]["content"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let chat = RecordedChat {
                    system_prompt: sys,
                    user_prompt: user,
                };
                let reply = {
                    let mut guard = rec.lock().unwrap();
                    let idx = guard.len();
                    guard.push(chat.clone());
                    h(&chat, idx)
                };
                let payload = json!({
                    "id": "drill-mock",
                    "model": "qwen3.8-flash-next-gyro-m",
                    "choices": [{
                        "index": 0,
                        "message": { "role": "assistant", "content": reply },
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

    (format!("http://127.0.0.1:{}/v1", addr.port()), recorded)
}

struct MockDoubleSignBackend {
    name: &'static str,
    online: bool,
    score: f32,
}

#[async_trait]
impl ChainJudgeBackend for MockDoubleSignBackend {
    fn name(&self) -> &str {
        self.name
    }

    fn is_online(&self) -> bool {
        self.online
    }

    async fn evaluate_decision(&self, _req: &JudgeRequest) -> JudgeResult<(JevDecision, JudgeSource)> {
        let source = if self.online {
            JudgeSource::OnlineGeneralLlm {
                provider: "cloud_arbiter".to_string(),
                model: self.name.to_string(),
            }
        } else {
            JudgeSource::LocalModel {
                backend: "strata_local".to_string(),
                model: self.name.to_string(),
            }
        };
        Ok((
            JevDecision {
                noul: 0.93,
                score: self.score,
                choice: JevChoice::Confirm,
                next_probe_hint: String::new(),
                reason: format!("Verified high-severity exploitation by {}", self.name),
                evidence_quotes: Vec::new(),
            },
            source,
        ))
    }
}

struct MockSwarmExpertAdapter {
    id: String,
    exec_env: ExecEnv,
    kind: CliAgentKind,
    finding_text: String,
}

#[async_trait]
impl AgentAdapter for MockSwarmExpertAdapter {
    fn adapter_id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> CliAgentKind {
        self.kind.clone()
    }

    fn exec_env(&self) -> ExecEnv {
        self.exec_env
    }

    fn max_ctx(&self) -> usize {
        128_000
    }

    fn specialties(&self) -> &[String] {
        &[]
    }

    async fn execute_task(&self, ctx: AdapterExecContext) -> SwarmResult<AgentTaskOutcome> {
        let mut beat = ctx.heartbeat_tx.borrow().clone();
        beat.state = WorkerLifecycleState::Completed;
        let _ = ctx.heartbeat_tx.send(beat);

        Ok(AgentTaskOutcome {
            worker_id: ctx.worker_id,
            task_id: ctx.task.task_id,
            adapter: self.id.clone(),
            exec_env: self.exec_env,
            exit_code: Some(0),
            timed_out: false,
            rate_limited: false,
            context_saturated: false,
            output_text: self.finding_text.clone(),
            evidence_path: None,
            estimated_tokens: 180,
            duration_ms: 15,
        })
    }
}

#[tokio::test]
async fn e2e_phase8_full_v02_drill_offline_switch_swarm_double_sign_brain_recall_and_skill_flywheel() {
    let root = repo_root();
    let cfg = GlobalConfig::load(&root.join("handler.toml")).expect("load handler.toml");
    let temp = TempDir::new().expect("temp dir");
    let brain_db = temp.path().join("brain.db");
    let user_skills_dir = temp.path().join("user_skills");

    // =========================================================================
    // STAGE A: Offline Solo Mode + Egress Lock + Target A + Post-Mortem Distill
    // =========================================================================
    let secret_store = build_secret_store("memory");
    let gw_state = Arc::new(
        GatewayState::from_config(cfg.clone(), Some(secret_store)).expect("gateway state"),
    );
    assert!(
        gw_state.is_egress_blocked(),
        "offline_solo must start with block_all_egress=true"
    );

    let target_a_url = spawn_mock_sqli_target("flag{phase8_target_a_sqli}").await;
    let target_a_clone = target_a_url.clone();

    let (strata_a_url, _) = spawn_scripted_strata(move |chat, _| {
        if chat.system_prompt.contains("Planner") || chat.system_prompt.contains("拆解中枢") {
            json!({
                "tasks": [{
                    "title": "Boolean SQLi Differential Probe on /search?q=",
                    "hypothesis": "Query parameter q is vulnerable to boolean SQL injection",
                    "probe_kind": "mcp",
                    "skill_name": "sqli-three-gate",
                    "command_or_tool": format!(
                        "kali_tools:http_three_gate_diff {{\"baseline_url\":\"{target_a_clone}/search?q=normal\",\"attack_url\":\"{target_a_clone}/search?q=1%27%20OR%201%3D1--\",\"expect_regex\":\"flag\\\\{{phase8_target_a_sqli\\\\}}\"}}"
                    ),
                    "success_criteria": "Captured secret flag in JSON items output",
                    "tier": "tier1"
                }]
            })
            .to_string()
        } else {
            json!({
                "noul": 0.96,
                "score": 8.2,
                "choice": "confirm",
                "next_probe_hint": "",
                "reason": "Mock SQLi response leaked flag{phase8_target_a_sqli}"
            })
            .to_string()
        }
    })
    .await;

    let ws_a = Workspace::init(temp.path(), "drill-target-a").expect("init ws_a");
    let store_a = Arc::new(AsyncMutex::new(
        GraphStore::open(&ws_a.graph_db_path()).expect("open ws_a graph"),
    ));
    let skills_a = SkillRegistry::scan_dirs(&[root.join("skills")]).expect("scan repo skills");

    let client_a = OpenAiCompatClient::new(
        &strata_a_url,
        "local-no-key",
        "qwen3.8-flash-next-gyro-m",
        65_536,
        30,
    )
    .unwrap();
    let backend_a = select_backend(&cfg.shell).unwrap();
    let hub_a = McpHub::connect_from_configs(&cfg.mcp_servers, RunMode::OfflineSolo, 15, Some(&root))
        .await
        .unwrap();
    let judge_a = DualCoreJudge::new(
        true,
        Box::new(OfflineLocalJudge::new(
            client_a.clone(),
            root.join("prompts"),
            0.85,
            0.40,
        )),
    );

    let engine_a = SoloEngine::new(client_a, backend_a, hub_a, judge_a)
        .with_brain(brain_db.clone(), true, 3);
    let report_a = engine_a
        .run(
            &ws_a,
            Arc::clone(&store_a),
            &skills_a,
            &SoloRunOptions {
                target: format!("{target_a_url}/search"),
                goal: "Discover boolean SQLi in /search?q= parameter".to_string(),
                mode: RunMode::OfflineSolo,
                tier: ContextTier::Tier1,
                max_rounds: 2,
                max_active_skills: 2,
                timeout_secs: 20,
                max_inline_bytes: 4096,
                stop_on_flag: true,
                direct_exec: true,
                prompts_dir: root.join("prompts"),
                existing_run_id: None,
            },
        )
        .await
        .expect("Stage A run succeeds");
    engine_a.shutdown().await.unwrap();

    assert_eq!(
        report_a.found_flags,
        vec!["flag{phase8_target_a_sqli}".to_string()]
    );
    assert!(report_a.mermaid_path.is_file());
    assert!(report_a.json_path.is_file());
    assert!(report_a.writeup_path.is_file());
    assert!(
        !report_a.distilled_card_ids.is_empty(),
        "Stage A must auto-distill Confirmed finding into brain.db"
    );
    let graph_a = store_a.lock().await.load_graph(&report_a.run_id).unwrap();
    assert!(graph_a.nodes.iter().any(|n| n.node_type == NodeType::Lesson));

    // =========================================================================
    // STAGE B: Switch to Cluster SRC + Privacy Masking + Parallel Swarm + High-Severity Double-Sign
    // =========================================================================
    gw_state.set_egress_blocked(false);
    assert!(!gw_state.is_egress_blocked());

    let masker = PrivacyMasker::new(MaskingConfig::default());
    let mut mask_sess = masker.new_session();
    let sensitive_prompt =
        "Target internal host 10.10.20.30 with header Cookie: session=src_secret_token";
    let masked_outbound = mask_sess.mask_str(sensitive_prompt).into_owned();
    assert!(!masked_outbound.contains("10.10.20.30"));
    assert!(!masked_outbound.contains("src_secret_token"));
    assert_eq!(mask_sess.unmask_str(&masked_outbound), sensitive_prompt);

    // Verify single-signer high-severity finding downgrades to NeedsVerify.
    let single_signer_router = CompositeJudgeRouter::new(true, 0.85, 0.40)
        .with_double_sign(true, 7.0)
        .add_backend(Box::new(MockDoubleSignBackend {
            name: "cloud_arbiter_only",
            online: true,
            score: 8.8,
        }));
    let single_req = JudgeRequest {
        hypothesis: "Unauthorized admin export IDOR".to_string(),
        success_criteria: "Score >= 7.0 requires cosign".to_string(),
        evidence_path: report_a.writeup_path.display().to_string(),
        http_diff: None,
        command_evidence: Some(CommandEvidence {
            command: "idor_probe".to_string(),
            exit_code: Some(0),
            timed_out: false,
            output_preview: "Unauthorized tenant export returned HTTP 200".to_string(),
            expected_regex: None,
        }),
    };
    let single_outcome = single_signer_router
        .evaluate_detailed(single_req)
        .await
        .expect("single-signer eval");
    assert_eq!(
        single_outcome.verdict.status(),
        VerdictStatus::NeedsVerify,
        "High-severity finding with only 1 backend must downgrade to NeedsVerify"
    );

    // Dual-signer router used by parallel SwarmScheduler across 2 multi-target experts.
    let dual_signer_judge: Arc<dyn JudgeEngine> = Arc::new(
        CompositeJudgeRouter::new(true, 0.85, 0.40)
            .with_double_sign(true, 7.0)
            .add_backend(Box::new(MockDoubleSignBackend {
                name: "online_general_arbiter",
                online: true,
                score: 8.8,
            }))
            .add_backend(Box::new(MockDoubleSignBackend {
                name: "local_strata_cosigner",
                online: false,
                score: 8.6,
            })),
    );

    let ws_b = Workspace::init(temp.path(), "drill-cluster-swarm").expect("init ws_b");
    let store_b = Arc::new(AsyncMutex::new(
        GraphStore::open(&ws_b.graph_db_path()).expect("open ws_b graph"),
    ));

    let mut groups: HashMap<String, Vec<Arc<dyn AgentAdapter>>> = HashMap::new();
    groups.insert(
        "web_assault".to_string(),
        vec![Arc::new(MockSwarmExpertAdapter {
            id: "cyberstrike_wsl".to_string(),
            exec_env: ExecEnv::WslKali,
            kind: CliAgentKind::CyberStrike,
            finding_text: "Confirmed IDOR on /api/v2/admin/export exposing cross-tenant PII"
                .to_string(),
        })],
    );
    groups.insert(
        "deep_audit".to_string(),
        vec![Arc::new(MockSwarmExpertAdapter {
            id: "codex_host".to_string(),
            exec_env: ExecEnv::Host,
            kind: CliAgentKind::Codex,
            finding_text: "Confirmed SSRF in /webhook/preview reaching metadata service"
                .to_string(),
        })],
    );

    let swarm_run = RunRecord::new(
        "https://src-program.example.com",
        "Parallel SRC audit across IDOR + SSRF targets",
        RunMode::ClusterSrc,
        "swarm:web_assault+deep_audit",
    );
    let swarm_tasks = vec![
        SwarmTask::new(
            &swarm_run.id,
            "web_assault",
            "Swarm IDOR Audit on /api/v2/admin/export",
            "Cross-tenant tenant_id enumeration succeeds without ownership check",
            "Probe tenant_id=1002",
            "Cross-tenant record returned",
        ),
        SwarmTask::new(
            &swarm_run.id,
            "deep_audit",
            "Swarm SSRF Code Audit on /webhook/preview",
            "Webhook URL fetcher follows unvalidated internal targets",
            "Audit webhook fetch pipeline",
            "SSRF primitive confirmed",
        ),
    ];

    let scheduler = SwarmScheduler::new(groups, dual_signer_judge, SwarmSchedulerConfig::default());
    let swarm_report = scheduler
        .run_tasks(&ws_b, Arc::clone(&store_b), swarm_run, swarm_tasks)
        .await
        .expect("Stage B swarm run succeeds");
    assert_eq!(swarm_report.tasks_succeeded, 2);
    assert_eq!(swarm_report.confirmed_count, 2);

    let graph_b = store_b.lock().await.load_graph(&swarm_report.run_id).unwrap();
    let swarm_artifacts = write_all_reports(&graph_b, &ws_b.reports_dir()).unwrap();
    assert!(swarm_artifacts.writeup_path.is_file());

    let brain_store = BrainStore::open(&brain_db).expect("open shared brain.db");
    let swarm_distill = PostMortemDistiller::distill_graph_deterministic(
        &brain_store,
        &graph_b,
        &ws_b.root().display().to_string(),
    )
    .expect("distill swarm confirmed nodes");
    assert_eq!(swarm_distill.cards_distilled.len(), 2);

    // =========================================================================
    // STAGE C: Second-Brain Recall on Similar Target B + One-Click SKILL.md Flywheel
    // =========================================================================
    let target_b_url = spawn_mock_sqli_target("flag{phase8_target_b_recalled}").await;
    let target_b_clone = target_b_url.clone();

    let (strata_b_url, recorded_b) = spawn_scripted_strata(move |chat, _| {
        if chat.system_prompt.contains("Planner") || chat.system_prompt.contains("拆解中枢") {
            // Planner MUST receive Target A's recalled experience from brain.db before Round 1!
            assert!(
                chat.user_prompt.contains("第二大脑历史召回经验"),
                "Planner prompt did not contain Brain FTS5 Recall section!\nPrompt:\n{}",
                chat.user_prompt
            );
            assert!(
                chat.user_prompt.contains("search")
                    || chat.user_prompt.contains("SQLi")
                    || chat.user_prompt.contains("1%27%20OR%201%3D1"),
                "Planner recall did not include Target A's SQLi experience!"
            );

            json!({
                "tasks": [{
                    "title": "Recalled 1-Shot Boolean SQLi on Target B /search?q=",
                    "hypothesis": "Reuse recalled SQLi payload pattern on Target B",
                    "probe_kind": "mcp",
                    "skill_name": "sqli-three-gate",
                    "command_or_tool": format!(
                        "kali_tools:http_three_gate_diff {{\"baseline_url\":\"{target_b_clone}/search?q=normal\",\"attack_url\":\"{target_b_clone}/search?q=1%27%20OR%201%3D1--\",\"expect_regex\":\"flag\\\\{{phase8_target_b_recalled\\\\}}\"}}"
                    ),
                    "success_criteria": "Immediate single-round flag extraction",
                    "tier": "tier1"
                }]
            })
            .to_string()
        } else {
            json!({
                "noul": 0.97,
                "score": 8.4,
                "choice": "confirm",
                "next_probe_hint": "",
                "reason": "Recalled SQLi hit flag{phase8_target_b_recalled}"
            })
            .to_string()
        }
    })
    .await;

    let ws_c = Workspace::init(temp.path(), "drill-target-b-recall").expect("init ws_c");
    let store_c = Arc::new(AsyncMutex::new(
        GraphStore::open(&ws_c.graph_db_path()).expect("open ws_c graph"),
    ));
    let client_b = OpenAiCompatClient::new(
        &strata_b_url,
        "local-no-key",
        "qwen3.8-flash-next-gyro-m",
        65_536,
        30,
    )
    .unwrap();
    let backend_b = select_backend(&cfg.shell).unwrap();
    let hub_b = McpHub::connect_from_configs(&cfg.mcp_servers, RunMode::OfflineSolo, 15, Some(&root))
        .await
        .unwrap();
    let judge_b = DualCoreJudge::new(
        true,
        Box::new(OfflineLocalJudge::new(
            client_b.clone(),
            root.join("prompts"),
            0.85,
            0.40,
        )),
    );

    let engine_c = SoloEngine::new(client_b, backend_b, hub_b, judge_b)
        .with_brain(brain_db.clone(), true, 3);
    let report_c = engine_c
        .run(
            &ws_c,
            Arc::clone(&store_c),
            &skills_a,
            &SoloRunOptions {
                target: format!("{target_b_url}/search"),
                goal: "Find SQL injection in /search?q= parameter".to_string(),
                mode: RunMode::OfflineSolo,
                tier: ContextTier::Tier1,
                max_rounds: 3,
                max_active_skills: 2,
                timeout_secs: 20,
                max_inline_bytes: 4096,
                stop_on_flag: true,
                direct_exec: true,
                prompts_dir: root.join("prompts"),
                existing_run_id: None,
            },
        )
        .await
        .expect("Stage C recalled run succeeds");
    engine_c.shutdown().await.unwrap();

    assert_eq!(report_c.rounds_executed, 1);
    assert_eq!(
        report_c.found_flags,
        vec!["flag{phase8_target_b_recalled}".to_string()]
    );
    assert!(report_c
        .recalled_experience_ids
        .contains(&report_a.distilled_card_ids[0]));
    assert!(!recorded_b.lock().unwrap().is_empty());

    // Confirm recall_count was incremented on Target A's experience card and export to SKILL.md.
    let target_a_card = brain_store
        .get_card(&report_a.distilled_card_ids[0])
        .expect("reload Target A card");
    assert!(target_a_card.recall_count >= 1);

    let exported = export_card_to_skill(
        &brain_store,
        &target_a_card.id,
        &SkillExportOptions {
            skill_name: Some("drill-recalled-sqli-search".to_string()),
            category: Some("web".to_string()),
            offline_ready: true,
            overwrite: false,
            output_root: user_skills_dir.clone(),
        },
    )
    .expect("export recalled card to SKILL.md");
    assert!(exported.skill_md_path.is_file());

    let user_registry =
        SkillRegistry::scan_dirs(std::slice::from_ref(&user_skills_dir)).expect("scan user skills");
    let loaded_weapon = user_registry
        .load_body("drill-recalled-sqli-search")
        .expect("load newly distilled weapon");
    assert_eq!(loaded_weapon.entry.meta.category, "web");
    assert!(loaded_weapon.body.contains("Payload Template"));
}
