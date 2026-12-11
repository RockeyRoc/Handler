use std::fs;
use std::sync::Arc;

use handler_core::Workspace;
use handler_mcp::{
    bootstrap_default_kb, KnowledgeBaseEngine, KnowledgeBaseMcpServer, McpHub, KB_CATEGORIES,
};
use serde_json::{json, Value};
use tempfile::TempDir;

#[tokio::test]
async fn kb_native_mcp_all_six_tools_and_fault_tolerant_offline_rebuild() {
    let temp = TempDir::new().expect("temp dir");
    let kb_root = temp.path().join("kb");
    let db_path = temp.path().join("kb_index.db");
    let ws = Workspace::init(temp.path(), "kb-ws").expect("init ws");

    bootstrap_default_kb(&kb_root).expect("bootstrap 13-direction kb");
    for cat in KB_CATEGORIES {
        assert!(kb_root.join(cat).is_dir(), "missing category dir {cat}");
    }
    assert!(kb_root.join(".obsidian/app.json").is_file());

    let engine = Arc::new(KnowledgeBaseEngine::open(kb_root.clone(), db_path).expect("open kb engine"));
    let mut hub = McpHub::empty();
    hub.register_builtin(Arc::new(KnowledgeBaseMcpServer::new(Arc::clone(&engine))));

    for tool in [
        "knowledge_base:kb_search",
        "knowledge_base:kb_read",
        "knowledge_base:kb_create",
        "knowledge_base:kb_update",
        "knowledge_base:kb_delete",
        "knowledge_base:kb_rebuild_index",
        "knowledge_base:kb_lookup",
    ] {
        assert!(hub.get_tool(tool).is_some(), "missing tool {tool}");
    }

    // 1. kb_search with security synonym & FTS5
    let search_out = hub
        .call_tool(
            "knowledge_base:kb_search",
            json!({ "query": "sql注入", "category": "01-Web" }),
            "run_kb",
            "act_search",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .expect("kb_search");
    assert!(!search_out.is_error);
    let search_val: Value = serde_json::from_str(&search_out.inline_text).unwrap();
    let results = search_val["results"].as_array().unwrap();
    assert!(!results.is_empty());
    assert!(results.iter().any(|r| r["path"].as_str().unwrap().contains("sqli-three-gate.md")));

    // 2. kb_create + sibling assets simulation
    let create_out = hub
        .call_tool(
            "knowledge_base:kb_create",
            json!({
                "category": "01-Web",
                "title": "WMCTF PaluSimulator 复现",
                "tags": ["ssti", "wmctf"],
                "content": "# PaluSimulator\n\nInitial finding body.\n",
                "subpath": "WMCTF-2025/PaluSimulator/rockey"
            }),
            "run_kb",
            "act_create",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .expect("kb_create");
    assert!(!create_out.is_error);
    let created: Value = serde_json::from_str(&create_out.inline_text).unwrap();
    let created_rel = created["path"].as_str().unwrap().to_string();

    // Place a sibling assets/keep.png and source.json with a MISSING image reference
    let topic_dir = kb_root.join(&created_rel).parent().unwrap().to_path_buf();
    fs::create_dir_all(topic_dir.join("assets")).unwrap();
    fs::write(topic_dir.join("assets/keep.png"), b"PNGDATA").unwrap();
    fs::write(topic_dir.join("原文.md"), "# 原文\n").unwrap();
    fs::write(topic_dir.join("中文.md"), "# 中文\n").unwrap();
    fs::write(
        topic_dir.join("source.json"),
        serde_json::to_string_pretty(&json!({
            "id": "wmctf-2025-palusimulator",
            "track": "Web",
            "event": "WMCTF-2025",
            "challenge": "PaluSimulator",
            "assets": {
                "existing": { "path": "assets/keep.png", "sha256": handler_mcp::sha256_hex(b"PNGDATA") },
                "missing": { "path": "assets/missing_image.png", "sha256": "deadbeef" }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    // 3. kb_update preserves sibling assets/
    let update_out = hub
        .call_tool(
            "knowledge_base:kb_update",
            json!({
                "path": created_rel,
                "patch": { "target": "Initial finding body.", "replacement": "Updated verified exploit notes." },
                "tags": ["ssti", "wmctf", "verified"]
            }),
            "run_kb",
            "act_update",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .expect("kb_update");
    assert!(!update_out.is_error);
    assert!(topic_dir.join("assets/keep.png").is_file());

    // 4. kb_read with chunking & path traversal block
    let read_out = hub
        .call_tool(
            "knowledge_base:kb_read",
            json!({ "path": created_rel, "offset": 0, "limit": 500 }),
            "run_kb",
            "act_read",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .expect("kb_read");
    assert!(!read_out.is_error);
    assert!(read_out.inline_text.contains("Updated verified exploit notes."));

    let traversal_out = hub
        .call_tool(
            "knowledge_base:kb_read",
            json!({ "path": "../outside.txt" }),
            "run_kb",
            "act_traversal",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .expect("kb_read traversal check");
    assert!(traversal_out.is_error);

    // 5. kb_rebuild_index with rebuild_offline_html=true survives missing PNG with warning
    let rebuild_out = hub
        .call_tool(
            "knowledge_base:kb_rebuild_index",
            json!({ "rebuild_offline_html": true }),
            "run_kb",
            "act_rebuild",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .expect("kb_rebuild_index");
    assert!(!rebuild_out.is_error);
    let rep: Value = serde_json::from_str(&rebuild_out.inline_text).unwrap();
    assert_eq!(rep["offline_html_rebuilt"], true);
    assert_eq!(rep["writeups_exported"], 1);
    let warns = rep["warnings"].as_array().unwrap();
    assert!(warns.iter().any(|w| w.as_str().unwrap().contains("missing_image.png")));
    assert!(kb_root.join("离线检索/data.js").is_file());

    // 6. kb_delete soft-deletes to .trash/ and removes from search
    let del_out = hub
        .call_tool(
            "knowledge_base:kb_delete",
            json!({ "path": created_rel, "soft_delete": true }),
            "run_kb",
            "act_delete",
            &ws.artifacts_dir(),
            4096,
        )
        .await
        .expect("kb_delete");
    assert!(!del_out.is_error);
    assert!(!kb_root.join(&created_rel).exists());
    assert!(kb_root.join(".trash").join(&created_rel).is_file());
}
