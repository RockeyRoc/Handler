use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::{routing::post, Json, Router};
use handler_core::{
    AgentGroupConfig, AgentMemberConfig, GlobalConfig, ProviderConfig,
};
use handler_gateway::{
    anthropic_request_to_openai, build_isolated_env_map, build_router,
    openai_response_to_anthropic, GatewayState, IsolatedWorkerEnvSpec, MemorySecretStore,
};
use serde_json::{json, Value};
use tokio::net::TcpListener;

#[test]
fn anthropic_openai_translation_round_trip_and_env_isolation() {
    let anth_req = json!({
        "model": "claude-sonnet-test",
        "max_tokens": 1024,
        "system": [{ "type": "text", "text": "Only verify confirmed findings." }],
        "messages": [
            { "role": "user", "content": "Check /api/users" },
            {
                "role": "assistant",
                "content": [
                    { "type": "tool_use", "id": "tu_1", "name": "Read", "input": { "path": "app.py" } }
                ]
            },
            {
                "role": "user",
                "content": [
                    { "type": "tool_result", "tool_use_id": "tu_1", "content": "def get_user(): pass" }
                ]
            }
        ],
        "tools": [
            {
                "name": "Read",
                "description": "Read a file",
                "input_schema": { "type": "object", "properties": { "path": { "type": "string" } } }
            }
        ]
    });

    let oai_req = anthropic_request_to_openai(&anth_req);
    assert_eq!(oai_req["messages"][0]["role"], "system");
    assert_eq!(oai_req["messages"][2]["tool_calls"][0]["function"]["name"], "Read");
    assert_eq!(oai_req["messages"][3]["role"], "tool");
    assert_eq!(oai_req["tools"][0]["function"]["name"], "Read");

    let oai_resp = json!({
        "id": "chatcmpl_99",
        "choices": [{
            "message": {
                "role": "assistant",
                "content": "Verified.",
                "tool_calls": [{
                    "id": "call_2",
                    "type": "function",
                    "function": { "name": "Read", "arguments": "{\"path\":\"main.rs\"}" }
                }]
            },
            "finish_reason": "tool_calls"
        }],
        "usage": { "prompt_tokens": 120, "completion_tokens": 35 }
    });
    let anth_resp = openai_response_to_anthropic(&oai_resp, "claude-sonnet-test");
    assert_eq!(anth_resp["type"], "message");
    assert_eq!(anth_resp["stop_reason"], "tool_use");
    assert_eq!(anth_resp["content"][0]["text"], "Verified.");
    assert_eq!(anth_resp["content"][1]["name"], "Read");

    let mut inherited = BTreeMap::new();
    inherited.insert("ANTHROPIC_API_KEY".to_string(), "sk-real-secret-leak".to_string());
    inherited.insert("CLAUDE_CODE_USE_BEDROCK".to_string(), "1".to_string());
    inherited.insert("OPENAI_ORG_ID".to_string(), "org-leak".to_string());
    inherited.insert("PATH".to_string(), "/usr/bin".to_string());

    let clean = build_isolated_env_map(
        &inherited,
        &IsolatedWorkerEnvSpec {
            gateway_base_url: "http://127.0.0.1:6520".to_string(),
            gateway_token: "handler-local-token".to_string(),
            run_id: "orch_1".to_string(),
            task_id: "task_1".to_string(),
            dispatch_id: "disp_1".to_string(),
            cli_command: "handler-cli".to_string(),
        },
    );
    assert!(!clean.contains_key("CLAUDE_CODE_USE_BEDROCK"));
    assert!(!clean.contains_key("OPENAI_ORG_ID"));
    assert_eq!(clean.get("ANTHROPIC_BASE_URL").unwrap(), "http://127.0.0.1:6520");
    assert_eq!(clean.get("OPENAI_BASE_URL").unwrap(), "http://127.0.0.1:6520/v1");
    assert_eq!(clean.get("ANTHROPIC_API_KEY").unwrap(), "handler-local-token");
    assert_eq!(clean.get("HANDLER_DISPATCH_ID").unwrap(), "disp_1");
    assert_eq!(clean.get("PATH").unwrap(), "/usr/bin");
}

#[tokio::test]
async fn sapper_v2_post_v1_messages_bridges_and_masks_private_ips() {
    let mock_upstream = Router::new().route(
        "/v1/chat/completions",
        post(|Json(body): Json<Value>| async move {
            // Confirm private IP in user prompt was masked before leaving gateway!
            let sent = body.to_string();
            assert!(!sent.contains("10.10.20.30"), "IP should have been masked: {sent}");
            Json(json!({
                "id": "chatcmpl_mock",
                "choices": [{
                    "message": { "role": "assistant", "content": format!("Echoed ok: {}", body["messages"][0]["content"].as_str().unwrap_or("")) },
                    "finish_reason": "stop"
                }],
                "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
            }))
        }),
    );
    let up_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up_addr = up_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(up_listener, mock_upstream).await;
    });

    let cfg_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../handler.toml");
    let mut cfg = GlobalConfig::load(&cfg_path).unwrap();
    cfg.gateway.privacy_masking = true;
    cfg.gateway.block_all_egress_in_offline = false;
    cfg.providers.insert(
        "mock_up".to_string(),
        ProviderConfig {
            display_name: Some("Mock Upstream".to_string()),
            base_url: format!("http://{up_addr}/v1"),
            api_key: String::new(),
            api_key_ref: Some("local-no-key".to_string()),
            is_local: Some(false), // Force PrivacyMasker active!
            models: vec!["gpt-mock".to_string()],
            protocol: Some("openai_compat".to_string()),
        },
    );
    cfg.agent_groups.insert(
        "grp_bridge".to_string(),
        AgentGroupConfig {
            strategy: "fallback".to_string(),
            members: vec![AgentMemberConfig {
                kind: "native_llm".to_string(),
                id: Some("m1".to_string()),
                provider: "mock_up".to_string(),
                model: "gpt-mock".to_string(),
                max_ctx: 128000,
                max_output_tokens: 4096,
                adapter: None,
                exec_env: None,
                max_concurrency: None,
                specialties: vec![],
                quota_limit: None,
                priority: Some(1),
                api_key_ref: None,
            }],
        },
    );

    let gw_state = Arc::new(
        GatewayState::from_config(cfg, Some(Arc::new(MemorySecretStore::default()))).unwrap(),
    );
    let gw_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gw_addr = gw_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(gw_listener, build_router(gw_state)).await;
    });

    let resp = reqwest::Client::new()
        .post(format!("http://{gw_addr}/v1/messages"))
        .header("x-handler-group", "grp_bridge")
        .json(&json!({
            "model": "claude-sonnet-4-6",
            "max_tokens": 512,
            "messages": [{ "role": "user", "content": "Scan internal target 10.10.20.30" }]
        }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["type"], "message");
    // Unmasked cleanly back to caller
    assert!(body["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("10.10.20.30"));
}
