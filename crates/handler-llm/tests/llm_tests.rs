use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use handler_core::{
    GlobalConfig, GraphNode, JudgeSource, NodeType, RunMode, SkillRegistry, Verdict, Workspace,
};
use handler_llm::{
    estimate_tokens, parse_micro_task_plan, run_preflight_checks, truncate_to_token_budget,
    ContextTier, LlmError, MicroTask, MicroTaskPlan, OpenAiCompatClient, Planner,
    PreflightEndpoint, ProbeKind, PromptAssembler,
};
use handler_store::{export_mermaid, GraphStore};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root should resolve")
}

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    path: String,
    auth: Option<String>,
    body: String,
}

async fn spawn_mock_strata(
    responses: Vec<(u16, String)>,
) -> (String, Arc<Mutex<Vec<RecordedRequest>>>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback mock server");
    let addr = listener.local_addr().expect("mock server addr");
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let queue = Arc::new(Mutex::new(responses.into_iter().collect::<Vec<_>>()));

    let recorded_bg = Arc::clone(&recorded);
    let queue_bg = Arc::clone(&queue);

    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let recorded_req = Arc::clone(&recorded_bg);
            let queue_req = Arc::clone(&queue_bg);
            tokio::spawn(async move {
                let req = read_http_request(&mut stream).await;
                let path = req.path.clone();
                recorded_req.lock().unwrap().push(req);

                let (status, resp_body) = if path.ends_with("/models") {
                    (
                        200u16,
                        json!({
                            "object": "list",
                            "data": [
                                {"id": "groy-m"},
                                {"id": "coder-q1"}
                            ]
                        })
                        .to_string(),
                    )
                } else {
                    let mut q = queue_req.lock().unwrap();
                    if q.is_empty() {
                        (500u16, r#"{"error":"no more mock responses"}"#.to_string())
                    } else {
                        q.remove(0)
                    }
                };

                let status_text = if status == 200 { "OK" } else { "Error" };
                let header = format!(
                    "HTTP/1.1 {status} {status_text}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resp_body.len()
                );
                let _ = stream.write_all(header.as_bytes()).await;
                let _ = stream.write_all(resp_body.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    (format!("http://{addr}/v1"), recorded)
}

async fn read_http_request(stream: &mut TcpStream) -> RecordedRequest {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];

    let header_end = loop {
        let n = stream.read(&mut tmp).await.expect("read request headers");
        if n == 0 {
            break buf.len();
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };

    let headers_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = headers_str.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();

    let mut content_length = 0usize;
    let mut auth = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            } else if key == "authorization" {
                auth = Some(val);
            }
        }
    }

    while buf.len() < header_end + content_length {
        let n = stream.read(&mut tmp).await.expect("read request body");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }

    let body_end = (header_end + content_length).min(buf.len());
    let body = String::from_utf8_lossy(&buf[header_end..body_end]).to_string();

    RecordedRequest {
        method,
        path,
        auth,
        body,
    }
}

#[test]
fn json_extraction_handles_fences_think_blocks_and_arrays() {
    let raw_direct = r#"{
        "tasks": [
            {
                "title": "Fast TCP port scan",
                "hypothesis": "Target exposes HTTP/SSH ports",
                "probe_kind": "skill",
                "skill_name": "kali-fast-enum",
                "command_or_tool": "bash scripts/fast_scan.sh 10.10.10.1",
                "success_criteria": "OPEN_PORTS= appears in stdout",
                "tier": "tier1"
            }
        ]
    }"#;
    let plan1 = parse_micro_task_plan(raw_direct).expect("direct json");
    plan1.validate().expect("valid direct plan");
    assert_eq!(plan1.tasks.len(), 1);
    assert_eq!(plan1.tasks[0].probe_kind, ProbeKind::Skill);

    let raw_think_fenced = r#"<think>
Let's inspect the target and construct a valid JSON plan with braces {ignored}.
</think>
Sure, here is the plan:
```json
{
  "tasks": [
    {
      "title": "SQLi three-gate probe",
      "hypothesis": "Search parameter q is injectable",
      "probe_kind": "skill",
      "skill_name": "sqli-three-gate",
      "command_or_tool": "python3 http_diff.py http://127.0.0.1:8000/search",
      "success_criteria": "Deterministic length diff between 1=1 and 1=2"
    }
  ]
}
```
"#;
    let plan2 = parse_micro_task_plan(raw_think_fenced).expect("think + fenced json");
    plan2.validate().expect("valid think+fenced plan");
    assert_eq!(plan2.tasks[0].tier, ContextTier::Tier1);

    let raw_bare_array = r#"Here are your tasks:
[
  {
    "title": "ELF triage",
    "hypothesis": "Binary lacks PIE and NX",
    "probe_kind": "bash",
    "command_or_tool": "checksec --file=./vuln",
    "success_criteria": "Exit code 0 and checksec table output"
  }
]
Done."#;
    let plan3 = parse_micro_task_plan(raw_bare_array).expect("bare array fallback");
    plan3.validate().expect("valid bare array plan");
    assert_eq!(plan3.tasks[0].title, "ELF triage");

    // Invalid backslash escapes inside shell/regex commands (e.g. \w, \|, \{, \', \u0041 preserved).
    let raw_bad_escapes = r#"{"tasks":[{"title":"Regex scan \u0041","hypothesis":"Find endpoints with \w+","probe_kind":"bash","command_or_tool":"grep -oP 'data-\w+' | grep -E 'a\|b' | grep 'flag\{[a-z]+\}' && echo \"ok\"\\n","success_criteria":"match\'s found"}]}"#;
    let plan4 = parse_micro_task_plan(raw_bad_escapes).expect("repair invalid json escapes");
    plan4.validate().expect("valid repaired plan");
    assert_eq!(plan4.tasks[0].title, "Regex scan A");
    assert!(plan4.tasks[0].command_or_tool.contains(r"\w+"));
    assert!(plan4.tasks[0].command_or_tool.contains(r"a\|b"));
    assert!(plan4.tasks[0].command_or_tool.contains(r"flag\{[a-z]+\}"));

    // Malformed output
    assert!(matches!(
        parse_micro_task_plan("no json anywhere here"),
        Err(LlmError::JsonExtractFailed { .. })
    ));

    // Empty tasks rejected
    let empty_plan = MicroTaskPlan { tasks: vec![] };
    assert!(matches!(
        empty_plan.validate(),
        Err(LlmError::Validation(_))
    ));

    // >5 tasks rejected
    let sample_task = MicroTask {
        title: "t".to_string(),
        hypothesis: "h".to_string(),
        probe_kind: ProbeKind::Bash,
        skill_name: None,
        command_or_tool: "id".to_string(),
        success_criteria: "exit 0".to_string(),
        tier: ContextTier::Tier1,
    };
    let too_many = MicroTaskPlan {
        tasks: vec![sample_task; 6],
    };
    assert!(matches!(too_many.validate(), Err(LlmError::Validation(_))));
}

#[test]
fn prompt_assembler_filters_confirmed_only_and_enforces_token_budget() {
    let root = repo_root();
    let skills = SkillRegistry::scan_dirs(&[root.join("skills")]).expect("scan repo skills");
    let assembler = PromptAssembler::new(root.join("prompts"));

    // Verify tier + profile cap behavior (5060 = 16K, 5080 = 24K/256K).
    assert_eq!(ContextTier::Tier1.effective_limit(16_384), 16_384);
    assert_eq!(ContextTier::Tier2.effective_limit(24_576), 24_576);
    assert_eq!(ContextTier::Tier3.effective_limit(262_144), 262_144);
    assert_eq!(ContextTier::Tier1.input_budget(262_144, 32_768), 16_384);
    assert_eq!(ContextTier::Tier2.input_budget(262_144, 32_768), 48_000);
    assert_eq!(ContextTier::Tier3.input_budget(262_144, 32_768), 229_376);
    assert_eq!(ContextTier::Tier1.input_budget(16_384, 2_048), 14_336);

    // UTF-8 CJK truncation safety check.
    let chinese = "渗透测试已确认证据：目标开放 8080 端口并存在管理后台。\n".repeat(30);
    let (truncated_zh, was_cut) = truncate_to_token_budget(&chinese, 40);
    assert!(was_cut);
    assert!(estimate_tokens(&truncated_zh) <= 40);

    let confirmed = GraphNode::new(
        "run_1",
        NodeType::Verdict,
        "CONFIRMED_PORT_8080",
        "Nginx 1.24 confirmed via banner.",
    )
    .with_verdict(&Verdict::Confirmed {
        confidence: 1.0,
        source: JudgeSource::HardGate,
        summary: "Nginx 1.24 confirmed via banner.".to_string(),
        evidence_path: "artifacts/run_1/nmap.log".to_string(),
    });

    let needs_verify = GraphNode::new(
        "run_1",
        NodeType::Verdict,
        "LEAK_NEEDS_VERIFY",
        "Unverified suspected RCE",
    )
    .with_verdict(&Verdict::NeedsVerify {
        confidence: 0.55,
        next_probe_hint: "Re-test".to_string(),
    });

    let rejected = GraphNode::new(
        "run_1",
        NodeType::Verdict,
        "LEAK_REJECTED",
        "False positive 500 error",
    )
    .with_verdict(&Verdict::Rejected {
        reason: "No diff".to_string(),
    });

    let unjudged = GraphNode::new(
        "run_1",
        NodeType::Hypothesis,
        "LEAK_UNJUDGED",
        "Pure guess",
    );

    let nodes = vec![confirmed, needs_verify, rejected, unjudged];
    let assembled = assembler
        .assemble_planner_prompt(
            "http://127.0.0.1:8080",
            "Find flag",
            &skills,
            true,
            &nodes,
            ContextTier::Tier1,
            24_576,
            2048,
        )
        .expect("assemble prompt");

    assert_eq!(assembled.confirmed_facts_included, 1);
    assert_eq!(assembled.confirmed_facts_omitted, 0);
    let user_msg = &assembled.messages[1].content;
    assert!(user_msg.contains("CONFIRMED_PORT_8080"));
    assert!(!user_msg.contains("LEAK_NEEDS_VERIFY"));
    assert!(!user_msg.contains("LEAK_REJECTED"));
    assert!(!user_msg.contains("LEAK_UNJUDGED"));

    // Tight budget truncation test with many confirmed nodes.
    let mut many_confirmed = Vec::new();
    for i in 0..25 {
        many_confirmed.push(
            GraphNode::new(
                "run_tight",
                NodeType::Verdict,
                format!("Confirmed Fact #{i}"),
                "Detailed confirmed summary describing service banner and HTTP behavior across endpoints.",
            )
            .with_verdict(&Verdict::Confirmed {
                confidence: 0.95,
                source: JudgeSource::HardGate,
                summary: "Detailed confirmed summary".to_string(),
                evidence_path: format!("artifacts/run_tight/act_{i}.log"),
            }),
        );
    }

    let tight = assembler
        .assemble_planner_prompt(
            "10.10.10.5",
            "Budget check",
            &skills,
            true,
            &many_confirmed,
            ContextTier::Tier1,
            600,
            150,
        )
        .expect("tight budget prompt");

    assert_eq!(tight.token_budget, 450);
    assert!(
        tight.estimated_tokens <= 450,
        "estimated={} exceeded budget 450",
        tight.estimated_tokens
    );
    assert!(tight.truncated);
    assert!(tight.confirmed_facts_omitted > 0);
}

#[tokio::test]
async fn planner_end_to_end_with_mock_strata_server_and_sqlite_graph() {
    let root = repo_root();
    let cfg = GlobalConfig::load(&root.join("handler.toml")).expect("load handler.toml");
    let skills = SkillRegistry::scan_dirs(&[root.join("skills")]).expect("scan repo skills");

    let turn1_content = json!({
        "tasks": [
            {
                "title": "Enumerate open ports on target",
                "hypothesis": "Target runs web and SSH services on standard ports",
                "probe_kind": "skill",
                "skill_name": "kali-fast-enum",
                "command_or_tool": "bash skills/recon/kali-fast-enum/scripts/fast_scan.sh 127.0.0.1",
                "success_criteria": "OPEN_PORTS= line reported",
                "tier": "tier1"
            },
            {
                "title": "Probe /login for SQLi",
                "hypothesis": "Login username field is vulnerable to boolean SQLi",
                "probe_kind": "skill",
                "skill_name": "sqli-three-gate",
                "command_or_tool": "python3 weapons/http_diff.py http://127.0.0.1:8000/login",
                "success_criteria": "Consistent boolean response diff",
                "tier": "tier1"
            }
        ]
    })
    .to_string();

    let turn2_content = format!(
        "<think>Found confirmed port 8000, now test JWT.</think>\n```json\n{}\n```",
        json!({
            "tasks": [
                {
                    "title": "Audit JWT alg=none bypass",
                    "hypothesis": "Endpoint accepts unsigned JWT tokens",
                    "probe_kind": "skill",
                    "skill_name": "jwt-crypto-attack",
                    "command_or_tool": "python3 scratch/jwt_probe.py",
                    "success_criteria": "HTTP 200 on /admin with alg=none token",
                    "tier": "tier2"
                }
            ]
        })
    );

    let mock_turn1_resp = json!({
        "id": "chatcmpl-1",
        "model": "groy-m",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": turn1_content}, "finish_reason": "stop"}]
    })
    .to_string();

    let mock_turn2_resp = json!({
        "id": "chatcmpl-2",
        "model": "groy-m",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": turn2_content}, "finish_reason": "stop"}]
    })
    .to_string();

    let mock_err_resp = r#"{"error":"internal strata failure"}"#.to_string();

    let (base_url, recorded) = spawn_mock_strata(vec![
        (200, mock_turn1_resp),
        (200, mock_turn2_resp),
        (500, mock_err_resp),
    ])
    .await;

    let profile = &cfg.agent_groups["offline_solo"].members[0];
    let client = OpenAiCompatClient::new(
        &base_url,
        &cfg.providers[&profile.provider].api_key,
        &profile.model,
        profile.max_ctx,
        30,
    )
    .expect("create mock client");

    let models = client.list_models().await.expect("list models");
    assert_eq!(models, vec!["groy-m", "coder-q1"]);

    let temp = TempDir::new().expect("create temp workspace");
    let ws = Workspace::init(temp.path(), "mock-strata-ctf").expect("init workspace");
    let store = GraphStore::open(&ws.graph_db_path()).expect("open workspace db");

    let assembler = PromptAssembler::new(root.join("prompts"));
    let planner = Planner::new(client.clone(), assembler, true);

    // Turn 1: Initial plan creates run, hypotheses, micro_tasks, and derives edges.
    let res1 = planner
        .plan_into_graph(
            &store,
            &skills,
            None,
            "http://127.0.0.1:8000",
            "Gain admin access",
            RunMode::OfflineSolo,
            ContextTier::Tier1,
        )
        .await
        .expect("turn 1 plan");

    assert_eq!(res1.plan.tasks.len(), 2);
    assert_eq!(res1.created_hypothesis_ids.len(), 2);
    assert_eq!(res1.created_task_ids.len(), 2);

    let graph1 = store.load_graph(&res1.run_id).expect("load turn 1 graph");
    assert_eq!(graph1.nodes.len(), 4);
    assert_eq!(graph1.edges.len(), 2);
    let mmd = export_mermaid(&graph1);
    assert!(mmd.contains("flowchart TD"));
    assert!(mmd.contains("derives"));

    // Simulate HardGate confirming an intermediate finding.
    let confirmed = GraphNode::new(
        &res1.run_id,
        NodeType::Verdict,
        "Confirmed JWT endpoint on /api/auth",
        "Endpoint issues HS256 JWT token in Authorization header.",
    )
    .with_id("verdict_jwt_found")
    .with_verdict(&Verdict::Confirmed {
        confidence: 1.0,
        source: JudgeSource::HardGate,
        summary: "Observed Bearer JWT on /api/auth".to_string(),
        evidence_path: "artifacts/run_1/auth.log".to_string(),
    });
    store.insert_node(&confirmed).expect("insert confirmed node");

    // Turn 2: Re-plan on same run_id -> prompt receives confirmed fact, edges branch from it.
    let res2 = planner
        .plan_into_graph(
            &store,
            &skills,
            Some(&res1.run_id),
            "http://127.0.0.1:8000",
            "Escalate to admin",
            RunMode::OfflineSolo,
            ContextTier::Tier2,
        )
        .await
        .expect("turn 2 plan");

    assert_eq!(res2.run_id, res1.run_id);
    assert_eq!(res2.plan.tasks.len(), 1);

    let graph2 = store.load_graph(&res1.run_id).expect("load turn 2 graph");
    assert_eq!(graph2.nodes.len(), 7);
    assert!(graph2
        .edges
        .iter()
        .any(|e| e.from_node == "verdict_jwt_found"
            && e.to_node == res2.created_hypothesis_ids[0]));

    // Inspect recorded HTTP requests to verify auth header, model, and confirmed injection.
    {
        let reqs = recorded.lock().unwrap();
        let chat_reqs: Vec<&RecordedRequest> = reqs
            .iter()
            .filter(|r| r.method == "POST" && r.path.ends_with("/chat/completions"))
            .collect();
        assert_eq!(chat_reqs.len(), 2);
        assert_eq!(
            chat_reqs[0].auth.as_deref(),
            Some("Bearer local-no-key")
        );

        let body1: Value = serde_json::from_str(&chat_reqs[0].body).expect("parse turn1 body");
        assert_eq!(body1["model"], profile.model.as_str());
        assert!(body1["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("kali-fast-enum"));

        let body2: Value = serde_json::from_str(&chat_reqs[1].body).expect("parse turn2 body");
        assert!(body2["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("Confirmed JWT endpoint on /api/auth"));
    }

    // Turn 3: HTTP 500 surfaces as LlmError::ApiError { status: 500, .. }.
    let err_res = planner
        .plan_into_graph(
            &store,
            &skills,
            Some(&res1.run_id),
            "http://127.0.0.1:8000",
            "Trigger error",
            RunMode::OfflineSolo,
            ContextTier::Tier1,
        )
        .await;
    assert!(matches!(
        err_res,
        Err(LlmError::ApiError { status: 500, .. })
    ));
}

#[tokio::test]
async fn preflight_check_verifies_loaded_models_and_diagnoses_missing_or_unreachable() {
    let (base_url, _) = spawn_mock_strata(vec![]).await;

    // Pick an unused loopback port that immediately refuses connections.
    let closed_port = {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind port");
        listener.local_addr().unwrap().port()
    };

    // 1. Loaded model passes.
    let ok_report = run_preflight_checks(
        vec![PreflightEndpoint {
            name: "strata_local".to_string(),
            base_url: base_url.clone(),
            api_key: "local-no-key".to_string(),
            expected_model: Some("groy-m".to_string()),
            required: true,
        }],
        3,
    )
    .await;
    assert!(ok_report.all_required_ok);
    assert!(ok_report.first_failure_diagnostic().is_none());
    assert!(ok_report.results[0].reachable);
    assert!(ok_report.results[0].model_loaded);

    // 2. Missing model fails fast with available models listed; unreachable port fails fast.
    let fail_report = run_preflight_checks(
        vec![
            PreflightEndpoint {
                name: "strata_wrong_model".to_string(),
                base_url: base_url.clone(),
                api_key: String::new(),
                expected_model: Some("nonexistent-model-v9".to_string()),
                required: true,
            },
            PreflightEndpoint {
                name: "dead_gateway".to_string(),
                base_url: format!("http://127.0.0.1:{closed_port}/v1"),
                api_key: String::new(),
                expected_model: Some("gpt-5".to_string()),
                required: false,
            },
        ],
        2,
    )
    .await;

    assert!(!fail_report.all_required_ok);
    assert!(fail_report.results[0].reachable);
    assert!(!fail_report.results[0].model_loaded);
    let diag = fail_report
        .first_failure_diagnostic()
        .expect("should report missing model diagnostic");
    assert!(diag.contains("nonexistent-model-v9"));
    assert!(diag.contains("groy-m"));
    assert!(!fail_report.results[1].reachable);
    assert!(fail_report.results[1].error.is_some());
}

#[test]
fn v05_split_think_and_content_handles_multi_unclosed_and_plain() {
    use handler_llm::split_think_and_content;

    let multi = "<think>First thought.</think>Hello <THINK>Second\nthought.</THINK>world!";
    let out1 = split_think_and_content(multi);
    assert_eq!(out1.thinking, "First thought.\n\nSecond\nthought.");
    assert_eq!(out1.content, "Hello world!");

    let unclosed = "Prefix answer.\n<think>Streaming unfinished reasoning...";
    let out2 = split_think_and_content(unclosed);
    assert_eq!(out2.thinking, "Streaming unfinished reasoning...");
    assert_eq!(out2.content, "Prefix answer.");

    let plain = "Just clean markdown response.";
    let out3 = split_think_and_content(plain);
    assert!(out3.thinking.is_empty());
    assert_eq!(out3.content, "Just clean markdown response.");
}
