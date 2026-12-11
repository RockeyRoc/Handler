use std::fs;
use std::path::PathBuf;

use handler_core::{GlobalConfig, RunMode, Workspace};
use handler_mcp::{McpHub, McpServerState};
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root should resolve")
}

async fn spawn_http_target() -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback target");
    let addr = listener.local_addr().expect("target addr");

    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                let (status, body) = if path.contains("attack") {
                    (
                        500u16,
                        "Fatal error: You have an error in your SQL syntax near '''",
                    )
                } else {
                    (200u16, "Welcome guest user")
                };

                let status_text = if status == 200 { "OK" } else { "Internal Error" };
                let resp = format!(
                    "HTTP/1.1 {status} {status_text}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    format!("http://{addr}")
}

#[tokio::test]
async fn multi_mcp_hub_connects_two_stdio_servers_filters_offline_and_calls_tools() {
    let root = repo_root();
    let cfg = GlobalConfig::load(&root.join("handler.toml")).expect("load handler.toml");
    let temp = TempDir::new().expect("create temp dir");
    let ws = Workspace::init(temp.path(), "mcp-smoke").expect("init workspace");

    let hub = McpHub::connect_from_configs(
        &cfg.mcp_servers,
        RunMode::OfflineSolo,
        15,
        Some(&root),
    )
    .await
    .expect("connect mcp hub");

    // Verify 2 active stdio servers and 1 skipped online HTTP server.
    let statuses = hub.statuses();
    assert_eq!(statuses.len(), 3);
    assert_eq!(
        statuses
            .iter()
            .filter(|s| s.state == McpServerState::Active)
            .count(),
        2
    );
    let skipped = statuses
        .iter()
        .find(|s| s.name == "cve_intel")
        .expect("cve_intel status");
    assert_eq!(skipped.state, McpServerState::SkippedOffline);

    // Verify namespaced tool discovery across both servers.
    let tools = hub.list_tools();
    assert!(tools.len() >= 5);
    assert!(hub.get_tool("kali_tools:kali_echo_probe").is_some());
    assert!(hub.get_tool("kali_tools:http_three_gate_diff").is_some());
    assert!(hub.get_tool("triage_tools:jwt_decode").is_some());
    assert!(hub.get_tool("triage_tools:flag_scan").is_some());

    // 1. Call triage_tools:jwt_decode with an alg=none forged JWT.
    // header: {"alg":"none","typ":"JWT"} -> eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0
    // payload: {"sub":"alice","admin":true} -> eyJzdWIiOiJhbGljZSIsImFkbWluIjp0cnVlfQ
    let jwt_out = hub
        .call_tool(
            "triage_tools:jwt_decode",
            json!({
                "token": "eyJhbGciOiJub25lIiwidHlwIjoiSldUIn0.eyJzdWIiOiJhbGljZSIsImFkbWluIjp0cnVlfQ."
            }),
            "run_mcp",
            "act_jwt",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .expect("call jwt_decode");
    assert!(!jwt_out.is_error);
    let jwt_json: Value = serde_json::from_str(&jwt_out.inline_text).expect("parse jwt output");
    assert_eq!(jwt_json["header"]["alg"], "none");
    assert_eq!(jwt_json["payload"]["admin"], true);

    // 2. Call triage_tools:flag_scan.
    let flag_out = hub
        .call_tool(
            "triage_tools:flag_scan",
            json!({"text": "Response body contained flag{mcp_offline_bus_ok} in footer"}),
            "run_mcp",
            "act_flag",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .expect("call flag_scan");
    let flag_json: Value = serde_json::from_str(&flag_out.inline_text).expect("parse flag output");
    assert_eq!(flag_json["count"], 1);
    assert_eq!(flag_json["matches"][0], "flag{mcp_offline_bus_ok}");

    // 3. Call kali_tools:kali_echo_probe with >4KB payload to verify spilling.
    let big_out = hub
        .call_tool(
            "kali_tools:kali_echo_probe",
            json!({"message": "KALI_MCP_PROBE_DATA_BLOCK_0123456789", "repeat": 200}),
            "run_mcp",
            "act_big_mcp",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .expect("call kali_echo_probe");
    assert!(big_out.truncated);
    assert!(big_out.total_bytes > 4096);
    let spilled_path = big_out.artifact_path.expect("spilled mcp artifact path");
    assert!(spilled_path.is_file());
    assert_eq!(
        fs::read_to_string(&spilled_path).unwrap().len(),
        big_out.total_bytes
    );

    // 4. Call kali_tools:http_three_gate_diff against local HTTP target.
    let target_base = spawn_http_target().await;
    let diff_out = hub
        .call_tool(
            "kali_tools:http_three_gate_diff",
            json!({
                "baseline_url": format!("{target_base}/normal"),
                "attack_url": format!("{target_base}/attack"),
                "expect_regex": "SQL syntax"
            }),
            "run_mcp",
            "act_http_diff",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .expect("call http_three_gate_diff");
    let diff_json: Value = serde_json::from_str(&diff_out.inline_text).expect("parse diff output");
    assert_eq!(diff_json["status_changed"], true);
    assert_eq!(diff_json["attack"]["regex_matched"], true);
    assert_eq!(diff_json["baseline"]["regex_matched"], false);
    assert_eq!(diff_json["gate_hint"], "strong_diff");

    // 5. Missing required args returns tool-level isError=true instead of JSON-RPC -32602.
    let bad_args_out = hub
        .call_tool(
            "kali_tools:http_three_gate_diff",
            json!({}),
            "run_mcp",
            "act_http_diff_bad",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .expect("missing args should return tool error result");
    assert!(bad_args_out.is_error);
    assert!(bad_args_out.inline_text.contains("baseline_url"));

    hub.shutdown_all().await.expect("shutdown mcp hub");
}
