use std::sync::Arc;

use handler_brain::SharedMemoryEngine;
use handler_core::Workspace;
use handler_mcp::{McpHub, MemoryMcpServer};
use serde_json::{json, Value};
use tempfile::tempdir;

#[tokio::test]
async fn memory_mcp_server_tools_and_hub_dispatch_work() {
    let dir = tempdir().unwrap();
    let ws = Workspace::init(dir.path(), "mem-ws").unwrap();
    let engine = Arc::new(
        SharedMemoryEngine::open(dir.path().join("memory"), dir.path().join("handler.db")).unwrap(),
    );
    let server = Arc::new(
        MemoryMcpServer::new(engine)
            .with_defaults(Some("proj-1".to_string()), Some("agent-a".to_string())),
    );
    let mut hub = McpHub::empty();
    hub.register_builtin(server);

    for tool in [
        "memory:memory_search",
        "memory:memory_read",
        "memory:memory_write",
        "memory:memory_delete",
        "memory:memory_link",
    ] {
        assert!(hub.get_tool(tool).is_some(), "missing tool {tool}");
    }

    // Write verified finding
    let write_res = hub
        .call_tool(
            "memory:memory_write",
            json!({
                "slug": "idor-orders",
                "scope": "project",
                "kind": "finding",
                "title": "Confirmed IDOR on /orders",
                "body": "User A reads User B order invoice.",
                "verdict": "Confirmed",
                "evidence_path": "artifacts/idor_orders.txt",
                "tags": ["idor", "api"]
            }),
            "run_mem",
            "act_write1",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .unwrap();
    assert!(!write_res.is_error);

    // Write reference note
    hub.call_tool(
        "memory:memory_write",
        json!({
            "slug": "orders-auth-design",
            "scope": "project",
            "kind": "project",
            "title": "Orders Auth Design",
            "body": "Uses numeric IDs without tenant check."
        }),
        "run_mem",
        "act_write2",
        &ws.artifacts_dir(),
        4096,
    )
    .await
    .unwrap();

    // Link them
    let link_res = hub
        .call_tool(
            "memory:memory_link",
            json!({
                "from_slug": "idor-orders",
                "to_slug": "orders-auth-design"
            }),
            "run_mem",
            "act_link",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .unwrap();
    assert!(!link_res.is_error);

    // Search
    let search_res = hub
        .call_tool(
            "memory:memory_search",
            json!({ "query": "IDOR", "limit": 5 }),
            "run_mem",
            "act_search",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .unwrap();
    let search_json: Value = serde_json::from_str(&search_res.inline_text).unwrap();
    assert!(search_json["count"].as_u64().unwrap() >= 1);

    // Read missing slug -> Unknown cleanly
    let read_missing = hub
        .call_tool(
            "memory:memory_read",
            json!({ "slug": "nonexistent-slug" }),
            "run_mem",
            "act_read",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .unwrap();
    let read_json: Value = serde_json::from_str(&read_missing.inline_text).unwrap();
    assert_eq!(read_json["status"], "unknown");

    // Delete
    let del_res = hub
        .call_tool(
            "memory:memory_delete",
            json!({ "slug": "idor-orders" }),
            "run_mem",
            "act_del",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .unwrap();
    let del_json: Value = serde_json::from_str(&del_res.inline_text).unwrap();
    assert_eq!(del_json["deleted"], true);
}
