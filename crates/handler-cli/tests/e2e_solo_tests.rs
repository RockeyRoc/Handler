use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};

use handler_cli::{SoloEngine, SoloRunOptions};
use handler_core::{GlobalConfig, RunMode, SkillRegistry, VerdictStatus, Workspace};
use handler_judge::{DualCoreJudge, OfflineLocalJudge};
use handler_llm::{ContextTier, OpenAiCompatClient};
use handler_mcp::McpHub;
use handler_runner::select_backend;
use handler_store::GraphStore;
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex as AsyncMutex;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root should resolve")
}

#[derive(Debug, Clone)]
struct RecordedChat {
    model: String,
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

async fn spawn_scripted_strata<F>(handler: F) -> (String, Arc<StdMutex<Vec<RecordedChat>>>)
where
    F: Fn(&RecordedChat, usize) -> String + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind scripted strata");
    let addr = listener.local_addr().expect("strata addr");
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
                let model = parsed["model"].as_str().unwrap_or("").to_string();
                let sys = parsed["messages"][0]["content"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                let usr = parsed["messages"][1]["content"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();

                let chat = RecordedChat {
                    model: model.clone(),
                    system_prompt: sys,
                    user_prompt: usr,
                };

                let call_idx = {
                    let mut guard = rec.lock().unwrap();
                    let idx = guard.len();
                    guard.push(chat.clone());
                    idx
                };

                let reply_content = h(&chat, call_idx);
                let resp_json = json!({
                    "id": format!("chatcmpl-{call_idx}"),
                    "model": model,
                    "choices": [{
                        "index": 0,
                        "message": {"role": "assistant", "content": reply_content},
                        "finish_reason": "stop"
                    }]
                })
                .to_string();

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_json}",
                    resp_json.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    (format!("http://{addr}/v1"), recorded)
}

async fn spawn_vulnerable_web_ctf() -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ctf web server");
    let addr = listener.local_addr().expect("ctf web addr");

    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let (path, _body) = read_http_request(&mut stream).await;
                let (status, resp_body) = if path.starts_with("/search") {
                    if path.contains("attack") || path.contains("'") || path.contains("%27") {
                        (
                            500u16,
                            "Database error: You have an error in your SQL syntax near '''",
                        )
                    } else {
                        (200u16, "Search results: 0 matching rows")
                    }
                } else if path.starts_with("/admin") {
                    // Accepts alg=none JWT: header={"alg":"none","typ":"JWT"}, payload={"sub":"alice","admin":true}
                    if path.contains("eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJzdWIiOiJhbGljZSIsImFkbWluIjp0cnVlfQ.") {
                        (200u16, "ADMIN PANEL: flag{handler_web_ctf_e2e_ok}")
                    } else {
                        (401u16, "Unauthorized: invalid admin token")
                    }
                } else {
                    (404u16, "Not Found")
                };

                let status_text = match status {
                    200 => "OK",
                    401 => "Unauthorized",
                    500 => "Internal Error",
                    _ => "Not Found",
                };
                let resp = format!(
                    "HTTP/1.1 {status} {status_text}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    format!("http://{addr}")
}

#[tokio::test]
async fn e2e_offline_ctf_1_web_sqli_and_jwt_under_5080_profile() {
    let root = repo_root();
    let cfg = GlobalConfig::load(&root.join("handler.toml")).expect("load handler.toml");
    let skills = SkillRegistry::scan_dirs(&[root.join("skills")]).expect("scan skills");
    let web_base = spawn_vulnerable_web_ctf().await;

    let forged_jwt = "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJzdWIiOiJhbGljZSIsImFkbWluIjp0cnVlfQ.";
    let web_base_clone = web_base.clone();

    let (strata_url, recorded) = spawn_scripted_strata(move |chat, _idx| {
        if chat.system_prompt.contains("Planner") {
            if !chat.user_prompt.contains("SQL syntax") {
                // Round 1 Planner: SQLi three-gate probe via kali_tools MCP.
                json!({
                    "tasks": [{
                        "title": "Three-gate SQLi probe on /search",
                        "hypothesis": "Search parameter triggers SQL syntax error on quote payload",
                        "probe_kind": "mcp",
                        "skill_name": "sqli-three-gate",
                        "command_or_tool": format!(
                            "kali_tools:http_three_gate_diff {{\"baseline_url\":\"{web_base_clone}/search?q=normal\",\"attack_url\":\"{web_base_clone}/search?q=attack\",\"expect_regex\":\"SQL syntax\"}}"
                        ),
                        "success_criteria": "Attack response matches SQL syntax differential regex",
                        "tier": "tier1"
                    }]
                })
                .to_string()
            } else {
                // Round 2 Planner (only after Round 1 confirmed): JWT decode + WSL2 Kali decode + /admin flag capture.
                json!({
                    "tasks": [
                        {
                            "title": "Decode JWT token offline",
                            "hypothesis": "Captured token uses alg=none and admin claim",
                            "probe_kind": "mcp",
                            "skill_name": "jwt-crypto-attack",
                            "command_or_tool": format!(
                                "triage_tools:jwt_decode {{\"token\":\"{forged_jwt}\"}}"
                            ),
                            "success_criteria": "Header alg is none and payload admin is true",
                            "tier": "tier1"
                        },
                        {
                            "title": "Verify WSL2 Kali workspace artifact tool",
                            "hypothesis": "Local WSL2 Kali python3 environment is operational for payload scripts",
                            "probe_kind": "bash",
                            "skill_name": "jwt-crypto-attack",
                            "command_or_tool": "python3 -c \"print('WSL_PAYLOAD_READY')\"",
                            "success_criteria": "WSL_PAYLOAD_READY printed",
                            "tier": "tier1"
                        },
                        {
                            "title": "Probe /admin with alg=none token",
                            "hypothesis": "Admin endpoint accepts forged alg=none JWT and leaks flag",
                            "probe_kind": "mcp",
                            "skill_name": "jwt-crypto-attack",
                            "command_or_tool": format!(
                                "kali_tools:http_three_gate_diff {{\"baseline_url\":\"{web_base_clone}/admin?token=bad\",\"attack_url\":\"{web_base_clone}/admin?token={forged_jwt}\",\"expect_regex\":\"flag\\\\{{handler_web_ctf_e2e_ok\\\\}}\"}}"
                            ),
                            "success_criteria": "flag{handler_web_ctf_e2e_ok} appears in /admin response",
                            "tier": "tier2"
                        }
                    ]
                })
                .to_string()
            }
        } else if chat.system_prompt.contains("Solo Operator") {
            if chat.user_prompt.contains("- Title: Three-gate SQLi probe") {
                json!({
                    "action_kind": "mcp",
                    "command": null,
                    "mcp_tool": "kali_tools:http_three_gate_diff",
                    "mcp_args": {
                        "baseline_url": format!("{web_base_clone}/search?q=normal"),
                        "attack_url": format!("{web_base_clone}/search?q=attack"),
                        "expect_regex": "SQL syntax"
                    },
                    "expected_regex": "SQL syntax"
                })
                .to_string()
            } else if chat.user_prompt.contains("- Title: Decode JWT token offline") {
                json!({
                    "action_kind": "mcp",
                    "command": null,
                    "mcp_tool": "triage_tools:jwt_decode",
                    "mcp_args": {"token": forged_jwt},
                    "expected_regex": "\"alg\": \"none\""
                })
                .to_string()
            } else if chat.user_prompt.contains("- Title: Verify WSL2 Kali") {
                json!({
                    "action_kind": "bash",
                    "command": "python3 -c \"print('WSL_PAYLOAD_READY')\"",
                    "mcp_tool": null,
                    "mcp_args": {},
                    "expected_regex": "WSL_PAYLOAD_READY"
                })
                .to_string()
            } else {
                json!({
                    "action_kind": "mcp",
                    "command": null,
                    "mcp_tool": "kali_tools:http_three_gate_diff",
                    "mcp_args": {
                        "baseline_url": format!("{web_base_clone}/admin?token=bad"),
                        "attack_url": format!("{web_base_clone}/admin?token={forged_jwt}"),
                        "expect_regex": "flag\\{handler_web_ctf_e2e_ok\\}"
                    },
                    "expected_regex": "flag\\{handler_web_ctf_e2e_ok\\}"
                })
                .to_string()
            }
        } else {
            json!({
                "noul": 0.90,
                "score": 8.0,
                "choice": "confirm",
                "next_probe_hint": "",
                "reason": "Verified by offline arbiter"
            })
            .to_string()
        }
    })
    .await;

    let temp = TempDir::new().expect("temp dir");
    let ws = Workspace::init(temp.path(), "ctf-web-offline").expect("init web workspace");
    let store = Arc::new(AsyncMutex::new(
        GraphStore::open(&ws.graph_db_path()).expect("open db"),
    ));

    let profile_5080 = &cfg.agent_groups["profile_5080_groy_m"].members[0];
    let client = OpenAiCompatClient::new(
        &strata_url,
        "local-no-key",
        &profile_5080.model,
        profile_5080.max_ctx,
        30,
    )
    .expect("create 5080 client");

    let backend = select_backend(&cfg.shell).expect("select backend");
    let hub = McpHub::connect_from_configs(&cfg.mcp_servers, RunMode::OfflineSolo, 15, Some(&root))
        .await
        .expect("connect mcp hub");
    let arbiter = Box::new(OfflineLocalJudge::new(
        client.clone(),
        root.join("prompts"),
        cfg.judge.confirm_threshold,
        cfg.judge.verify_threshold,
    ));
    let judge = DualCoreJudge::new(true, arbiter);

    let engine = SoloEngine::new(client, backend, hub, judge);
    let opts = SoloRunOptions {
        target: web_base.clone(),
        goal: "Exploit SQLi and JWT alg=none to capture flag".to_string(),
        mode: RunMode::OfflineSolo,
        tier: ContextTier::Tier1,
        max_rounds: 3,
        max_active_skills: cfg.skills.max_active_per_task,
        timeout_secs: 20,
        max_inline_bytes: 4096,
        stop_on_flag: true,
        direct_exec: false,
        prompts_dir: root.join("prompts"),
        existing_run_id: None,
    };

    let report = engine
        .run(&ws, Arc::clone(&store), &skills, &opts)
        .await
        .expect("run web ctf");
    engine.shutdown().await.expect("shutdown hub");

    assert_eq!(report.rounds_executed, 2);
    assert_eq!(report.confirmed_count, 4);
    assert_eq!(
        report.found_flags,
        vec!["flag{handler_web_ctf_e2e_ok}".to_string()]
    );
    assert!(report.mermaid_path.is_file());
    assert!(report.json_path.is_file());
    assert!(report.writeup_path.is_file());

    let writeup = fs::read_to_string(&report.writeup_path).expect("read writeup");
    assert!(writeup.contains("Confirmed Findings"));
    assert!(writeup.contains("```mermaid"));

    // Verify zero-Schrödinger: every confirmed node in SQLite points to an existing file on disk.
    let graph = store
        .lock()
        .await
        .load_graph(&report.run_id)
        .expect("load graph");
    for node in graph.confirmed_nodes() {
        let ev_path = node
            .evidence_path
            .as_deref()
            .expect("confirmed node must carry evidence_path");
        assert!(
            PathBuf::from(ev_path).is_file(),
            "missing evidence file on disk: {ev_path}"
        );
    }

    // Verify 5080 model name was sent and Round 2 Planner received Round 1's confirmed SQLi fact.
    let chats = recorded.lock().unwrap();
    assert!(chats.iter().all(|c| c.model == profile_5080.model));
    let planner_calls: Vec<&RecordedChat> = chats
        .iter()
        .filter(|c| c.system_prompt.contains("攻防任务拆解中枢（Planner）"))
        .collect();
    assert_eq!(planner_calls.len(), 2);
    assert!(planner_calls[1].user_prompt.contains("SQL syntax"));
}

#[tokio::test]
async fn e2e_offline_ctf_2_script_binary_triage_under_5060_profile_and_workspace_isolation() {
    let root = repo_root();
    let cfg = GlobalConfig::load(&root.join("handler.toml")).expect("load handler.toml");
    let skills = SkillRegistry::scan_dirs(&[root.join("skills")]).expect("scan skills");

    let temp = TempDir::new().expect("temp dir");
    let ws_bin = Workspace::init(temp.path(), "ctf-bin-offline").expect("init ws_bin");
    let ws_isolated = Workspace::init(temp.path(), "ctf-other-isolated").expect("init ws_other");

    // Place a local offline challenge script inside ws_bin/scratch/.
    fs::write(
        ws_bin.scratch_dir().join("vault_check.py"),
        r#"import base64, sys
SECRET = "ZmxhZ3toYW5kbGVyX2Jpbl9jdGZfZTJlX29rfQ=="
if "--triage" in sys.argv:
    print("TRIAGE_DECODED:", base64.b64decode(SECRET).decode())
else:
    print("NORMAL_LOCKED_OUTPUT")
"#,
    )
    .expect("write challenge artifact");

    let (strata_url, recorded) = spawn_scripted_strata(|chat, _idx| {
        if chat.system_prompt.contains("Planner") {
            json!({
                "tasks": [
                    {
                        "title": "Decoy false-positive check",
                        "hypothesis": "Running without args prints flag",
                        "probe_kind": "bash",
                        "skill_name": "elf-triage",
                        "command_or_tool": "python3 vault_check.py",
                        "success_criteria": "flag{...} printed",
                        "tier": "tier1"
                    },
                    {
                        "title": "Triage vault_check.py secret",
                        "hypothesis": "Triage flag reveals embedded base64 secret",
                        "probe_kind": "skill",
                        "skill_name": "elf-triage",
                        "command_or_tool": "python3 vault_check.py --triage",
                        "success_criteria": "flag{handler_bin_ctf_e2e_ok} printed",
                        "tier": "tier1"
                    }
                ]
            })
            .to_string()
        } else {
            // OfflineLocalJudge rejects the decoy (NORMAL_LOCKED_OUTPUT without flag).
            json!({
                "noul": 0.12,
                "score": 1.0,
                "choice": "reject",
                "next_probe_hint": "",
                "reason": "Decoy output lacks any flag or exploit proof"
            })
            .to_string()
        }
    })
    .await;

    let store_bin = Arc::new(AsyncMutex::new(
        GraphStore::open(&ws_bin.graph_db_path()).expect("open ws_bin db"),
    ));
    let profile_5060 = &cfg.agent_groups["profile_5060_coder_q1"].members[0];
    let client = OpenAiCompatClient::new(
        &strata_url,
        "local-no-key",
        &profile_5060.model,
        profile_5060.max_ctx,
        30,
    )
    .expect("create 5060 client");

    let backend = select_backend(&cfg.shell).expect("select backend");
    let hub = McpHub::connect_from_configs(&cfg.mcp_servers, RunMode::OfflineSolo, 15, Some(&root))
        .await
        .expect("connect mcp hub");
    let arbiter = Box::new(OfflineLocalJudge::new(
        client.clone(),
        root.join("prompts"),
        cfg.judge.confirm_threshold,
        cfg.judge.verify_threshold,
    ));
    let judge = DualCoreJudge::new(true, arbiter);

    let engine = SoloEngine::new(client, backend, hub, judge);
    let opts = SoloRunOptions {
        target: "vault_check.py".to_string(),
        goal: "Triage local binary/script challenge and extract flag".to_string(),
        mode: RunMode::OfflineSolo,
        tier: ContextTier::Tier1,
        max_rounds: 3,
        max_active_skills: cfg.skills.max_active_per_task,
        timeout_secs: 20,
        max_inline_bytes: 4096,
        stop_on_flag: true,
        direct_exec: true,
        prompts_dir: root.join("prompts"),
        existing_run_id: None,
    };

    let report = engine
        .run(&ws_bin, Arc::clone(&store_bin), &skills, &opts)
        .await
        .expect("run bin ctf");
    engine.shutdown().await.expect("shutdown hub");

    assert_eq!(report.rounds_executed, 1);
    assert_eq!(report.rejected_count, 1);
    assert_eq!(report.confirmed_count, 1);
    assert_eq!(
        report.found_flags,
        vec!["flag{handler_bin_ctf_e2e_ok}".to_string()]
    );

    // Verify 5060 model profile was used.
    {
        let chats = recorded.lock().unwrap();
        assert!(chats.iter().all(|c| c.model == "coder-q1"));
    }

    // Verify workspace isolation: ws_isolated has zero runs, zero artifacts, zero reports.
    let store_iso = GraphStore::open(&ws_isolated.graph_db_path()).expect("open isolated db");
    assert!(store_iso.list_runs().expect("list runs").is_empty());
    assert!(fs::read_dir(ws_isolated.artifacts_dir()).unwrap().next().is_none());
    assert!(fs::read_dir(ws_isolated.reports_dir()).unwrap().next().is_none());
}

#[tokio::test]
async fn e2e_hotplug_skill_and_15_round_5060_budget_stability() {
    let root = repo_root();
    let cfg = GlobalConfig::load(&root.join("handler.toml")).expect("load handler.toml");

    // Dynamically create a brand-new SKILL.md directory without recompiling Rust.
    let temp = TempDir::new().expect("temp dir");
    let extra_skill_dir = temp.path().join("extra_skills/custom/hotplug-probe");
    fs::create_dir_all(&extra_skill_dir).expect("create hotplug skill dir");
    fs::write(
        extra_skill_dir.join("SKILL.md"),
        "---\nname: hotplug-probe\ncategory: custom\ntriggers:\n  - hotplug\nsummary: Dynamically hot-plugged offline probe skill.\noffline_ready: true\n---\n\n# Hotplug Probe\nEcho deterministic marker.\n",
    )
    .expect("write hotplug SKILL.md");

    let skills = SkillRegistry::scan_dirs(&[
        root.join("skills"),
        temp.path().join("extra_skills"),
    ])
    .expect("scan hotplug skills");
    assert!(skills.get_index("hotplug-probe").is_some());

    let (strata_url, recorded) = spawn_scripted_strata(|chat, call_idx| {
        if chat.system_prompt.contains("Planner") {
            // Confirm hot-plugged skill is visible in Planner L0 catalog!
            assert!(
                chat.user_prompt.contains("hotplug-probe"),
                "Planner prompt did not discover hot-plugged skill"
            );
            // Zero hallucination leakage check across all 15 rounds:
            assert!(
                !chat.user_prompt.contains("DECOY_REJECTED_MARKER"),
                "Rejected decoy leaked into Planner prompt!"
            );
            assert!(
                !chat.user_prompt.contains("AMBIGUOUS_NEEDS_VERIFY_MARKER"),
                "NeedsVerify finding leaked into Planner prompt!"
            );

            let task = match call_idx % 3 {
                0 => json!({
                    "title": format!("Round probe >4KB spill #{call_idx}"),
                    "hypothesis": "Target emits large structured log with confirmed flag",
                    "probe_kind": "skill",
                    "skill_name": "hotplug-probe",
                    "command_or_tool": format!("python3 -c \"print('BULK_LOG_' * 600 + ' flag{{round_{call_idx}_ok}}')\""),
                    "success_criteria": "Spilled log with flag",
                    "tier": "tier1"
                }),
                1 => json!({
                    "title": format!("Decoy rejected probe #{call_idx}"),
                    "hypothesis": "False positive check",
                    "probe_kind": "bash",
                    "skill_name": null,
                    "command_or_tool": "python3 -c \"import sys; print('DECOY_REJECTED_MARKER'); sys.exit(1)\"",
                    "success_criteria": "flag{...}",
                    "tier": "tier1"
                }),
                _ => json!({
                    "title": format!("Ambiguous needs_verify probe #{call_idx}"),
                    "hypothesis": "Partial signal requires verification",
                    "probe_kind": "bash",
                    "skill_name": null,
                    "command_or_tool": "python3 -c \"print('AMBIGUOUS_NEEDS_VERIFY_MARKER')\"",
                    "success_criteria": "Need further proof",
                    "tier": "tier1"
                }),
            };
            json!({ "tasks": [task] }).to_string()
        } else {
            json!({
                "noul": 0.55,
                "score": 5.0,
                "choice": "probe_again",
                "next_probe_hint": "Run differential probe",
                "reason": "AMBIGUOUS_NEEDS_VERIFY_MARKER requires secondary check"
            })
            .to_string()
        }
    })
    .await;

    let ws = Workspace::init(temp.path(), "stress-5060-15r").expect("init stress workspace");
    let store = Arc::new(AsyncMutex::new(
        GraphStore::open(&ws.graph_db_path()).expect("open stress db"),
    ));

    let profile_5060 = &cfg.agent_groups["profile_5060_linking_mini"].members[0];
    let client = OpenAiCompatClient::new(
        &strata_url,
        "local-no-key",
        &profile_5060.model,
        profile_5060.max_ctx,
        30,
    )
    .expect("create 5060 linking-mini client");

    let backend = select_backend(&cfg.shell).expect("select backend");
    // Connect without MCP servers here to keep 15-round loop ultra-fast while testing full shell/judge/graph cycle.
    let hub = McpHub::connect_from_configs(&[], RunMode::OfflineSolo, 10, Some(&root))
        .await
        .expect("empty hub");
    let arbiter = Box::new(OfflineLocalJudge::new(
        client.clone(),
        root.join("prompts"),
        cfg.judge.confirm_threshold,
        cfg.judge.verify_threshold,
    ));
    let judge = DualCoreJudge::new(true, arbiter);

    let engine = SoloEngine::new(client, backend, hub, judge);
    let opts = SoloRunOptions {
        target: "127.0.0.1:9999".to_string(),
        goal: "15-round 5060 8GB context stability & zero-schrodinger verification".to_string(),
        mode: RunMode::OfflineSolo,
        tier: ContextTier::Tier1,
        max_rounds: 15,
        max_active_skills: cfg.skills.max_active_per_task,
        timeout_secs: 15,
        max_inline_bytes: 4096,
        stop_on_flag: false,
        direct_exec: true,
        prompts_dir: root.join("prompts"),
        existing_run_id: None,
    };

    let report = engine
        .run(&ws, Arc::clone(&store), &skills, &opts)
        .await
        .expect("run 15-round stability");
    engine.shutdown().await.expect("shutdown");

    assert_eq!(report.rounds_executed, 15);
    assert_eq!(report.tasks_executed, 15);
    assert_eq!(report.round_prompt_tokens.len(), 15);

    // Every round stays strictly inside 5060 input budget (16384 - 2048 = 14336).
    for (idx, &toks) in report.round_prompt_tokens.iter().enumerate() {
        assert!(
            toks <= 14_336,
            "round {} prompt tokens {} exceeded 5060 budget 14336",
            idx + 1,
            toks
        );
    }

    assert!(report.confirmed_count >= 1);
    assert!(report.rejected_count >= 1);
    assert!(report.needs_verify_count >= 1);

    // Every single confirmed node in SQLite must have a real existing evidence_path on disk.
    let graph = store
        .lock()
        .await
        .load_graph(&report.run_id)
        .expect("load 15-round graph");
    let confirmed_in_db: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.verdict_status == Some(VerdictStatus::Confirmed))
        .collect();
    assert_eq!(confirmed_in_db.len(), report.confirmed_count);
    for node in confirmed_in_db {
        let ev = node
            .evidence_path
            .as_deref()
            .expect("confirmed node must carry evidence_path");
        assert!(
            PathBuf::from(ev).is_file(),
            "missing evidence file on disk: {ev}"
        );
    }

    // Verify 5060 linking-mini-v2 profile was used.
    let chats = recorded.lock().unwrap();
    assert!(chats.iter().all(|c| c.model == "linking-mini-v2"));
}
