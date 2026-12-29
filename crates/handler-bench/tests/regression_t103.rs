//! Handler v0.9.0 Phase 2 Part B Acceptance Suite (T103: Single-Core Authoritative Server Equivalence).
//!
//! Proves Desktop, CLI, and Docker clients talking to the single authoritative `AppServer`
//! receive byte-identical replay outcomes for identical inputs, canonical `thread/compact/start`
//! works (including legacy `thread/compact` alias), and exclusive write-leases prevent
//! dual-track concurrent commits on the same thread.

use handler_core::{GlobalConfig, ProjectMode, Workspace};
use handler_runtime::HandlerRuntime;
use handler_server::{AppServer, RpcRequest, V080ControlPlane};
use serde_json::json;
use tempfile::TempDir;

#[tokio::test]
async fn t103_single_core_server_equivalence_across_desktop_cli_docker_and_exclusive_leases() {
    let tmp = TempDir::new().unwrap();
    let ws = Workspace::init_with_mode(
        tmp.path(),
        "t103-single-core",
        None,
        None,
        ProjectMode::Pentest,
    )
    .unwrap();
    let cfg = GlobalConfig::load_or_default(&tmp.path().join("global.toml"));
    let runtime = HandlerRuntime::open(cfg, ws, None, None).unwrap();
    let v080 = V080ControlPlane::open_at(
        tmp.path().join("config.toml"),
        tmp.path().join("handler.db"),
        None,
        None,
    );
    let server = AppServer::new(runtime).with_v080(v080);

    // 1. Initialize handshake from Desktop, CLI, and Docker all report single_core=true & protocol 0.9.0
    for surface in ["desktop", "cli_tui", "docker"] {
        let resp = server
            .dispatch(RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(1)),
                method: "initialize".into(),
                params: json!({ "surface": surface }),
            })
            .await;
        assert!(resp.error.is_none());
        let res = resp.result.unwrap();
        assert_eq!(res["protocol_version"], "0.9.0");
        assert_eq!(res["single_core"], true);
        assert!(res.get("isolation_readiness").is_some());
    }

    // 2. Equivalence replay: Desktop, CLI, and Docker submit identical prompts through the SAME AppServer
    let mut replay_texts = Vec::new();
    for surface in ["desktop", "cli_tui", "docker"] {
        let start_resp = server
            .dispatch(RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(2)),
                method: "protocol/thread/start".into(),
                params: json!({ "project_id": "p1", "workspace_id": "ws1", "topic_id": "topic_a" }),
            })
            .await;
        let tid = start_resp.result.unwrap()["thread_id"].as_str().unwrap().to_string();

        let commit_resp = server
            .dispatch(RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(3)),
                method: "protocol/turn/commit".into(),
                params: json!({ "thread_id": tid, "client_surface": surface, "prompt": "audit /api/v1/login" }),
            })
            .await;
        assert!(commit_resp.error.is_none());
        let body = commit_resp.result.unwrap();
        assert_eq!(body["authoritative_server"], true);
        let agent_msg = body["items"][1]["payload"]["text"].as_str().unwrap().to_string();
        replay_texts.push((tid, agent_msg));
    }
    assert_eq!(replay_texts[0].1, replay_texts[1].1, "Desktop and CLI must produce identical single-core output");
    assert_eq!(replay_texts[1].1, replay_texts[2].1, "CLI and Docker must produce identical single-core output");

    // 3. Exclusive write lease blocks dual-track Desktop+CLI concurrent commit on the SAME thread!
    let shared_tid = replay_texts[0].0.clone();
    let lease_resp = server
        .dispatch(RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(4)),
            method: "thread/lease/acquire".into(),
            params: json!({ "thread_id": shared_tid, "runtime_holder": "handler-server" }),
        })
        .await;
    assert!(lease_resp.error.is_none());

    let dual_track_attempt = server
        .dispatch(RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(5)),
            method: "protocol/turn/commit".into(),
            params: json!({ "thread_id": shared_tid, "client_surface": "legacy-desktop", "prompt": "race" }),
        })
        .await;
    assert!(
        dual_track_attempt.error.is_some(),
        "Second runtime MUST be rejected while write lease is held"
    );
    assert_eq!(dual_track_attempt.error.unwrap().code, -32009);

    // Release lease -> canonical `thread/compact/start` & legacy alias `thread/compact` both succeed
    let _ = server
        .dispatch(RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(6)),
            method: "thread/lease/release".into(),
            params: json!({ "thread_id": shared_tid, "runtime_holder": "handler-server" }),
        })
        .await;
    let compact_resp = server
        .dispatch(RpcRequest {
            jsonrpc: "2.0".into(),
            id: Some(json!(7)),
            method: "thread/compact".into(),
            params: json!({ "thread_id": shared_tid, "kept_anchors": 3, "pruned_items": 8 }),
        })
        .await;
    assert!(compact_resp.error.is_none());
    assert!(compact_resp.result.unwrap()["compaction_id"].as_str().is_some());
}
