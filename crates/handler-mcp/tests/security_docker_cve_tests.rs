use std::fs;
use std::sync::Arc;

use handler_mcp::{
    build_ephemeral_run_argv, compute_priority_score, extract_markdown_images,
    is_secret_blacklisted_rel, map_cwes_to_attack, parse_cvss_vector, resolve_safe_docker_workdir,
    resolve_safe_kb_asset, validate_exec_args, validate_network_mode, validate_sse_endpoint_origin,
    BuiltinMcpServer, CveCredentialsConfig, CveMcpServer, KnowledgeBaseEngine, McpHub,
    GLOBAL_MCP_CAPTURE_GUARD_BYTES,
};
use serde_json::json;
use tempfile::TempDir;

#[test]
fn docker_workdir_rejects_traversal_and_absolute_paths() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().join("ctf_work");
    fs::create_dir_all(&root).unwrap();

    // Safe relative path succeeds & creates dir inside root without Windows \\?\ UNC prefix
    let ok = resolve_safe_docker_workdir(&root, "pwn/challenge1").expect("safe relative path");
    assert!(ok.starts_with(handler_mcp::canonicalize_clean(&root).unwrap()));
    assert!(!ok.to_string_lossy().starts_with(r"\\?\"));

    // Parent traversal must be rejected
    assert!(resolve_safe_docker_workdir(&root, "../escape").is_err());
    assert!(resolve_safe_docker_workdir(&root, "pwn/../../escape").is_err());

    // Absolute path must be rejected
    let abs = tmp.path().to_string_lossy().to_string();
    assert!(resolve_safe_docker_workdir(&root, &abs).is_err());
}

#[test]
fn docker_network_and_argv_guardrails() {
    let (mode, gate) = validate_network_mode(None).unwrap();
    assert_eq!(mode, "none");
    assert!(!gate);

    let (mode_b, gate_b) = validate_network_mode(Some("bridge")).unwrap();
    assert_eq!(mode_b, "bridge");
    assert!(gate_b);

    assert!(validate_network_mode(Some("custom_net")).is_err());
    assert!(validate_exec_args(&[]).is_err());

    let args = validate_exec_args(&["checksec".into(), "--file=/work/pwn".into()]).unwrap();
    let argv = build_ephemeral_run_argv(
        "handler_test",
        "skysider/pwndocker:latest",
        std::path::Path::new("/tmp/work"),
        "none",
        &args,
    );
    assert!(argv.contains(&"--rm".to_string()));
    assert!(argv.contains(&"--network".to_string()));
    assert!(argv.contains(&"none".to_string()));
    assert!(argv.contains(&"handler.managed=true".to_string()));

    // Shell invocation resets custom image ENTRYPOINT and normalizes Windows slashes
    let sh_args = validate_exec_args(&["sh".into(), "-lc".into(), "java -version".into()]).unwrap();
    let sh_argv = build_ephemeral_run_argv(
        "handler_java8",
        "eclipse-temurin:8-jdk",
        std::path::Path::new(r"C:\Users\demo\.handler\ctf_work\ws_01"),
        "none",
        &sh_args,
    );
    assert!(sh_argv.contains(&"--entrypoint".to_string()));
    assert!(sh_argv.contains(&"C:/Users/demo/.handler/ctf_work/ws_01:/work".to_string()));

    // Built-in slots include java8 and python
    let slots = handler_store::default_docker_tool_slots();
    assert!(slots.iter().any(|s| s.slot_id == "java8" && s.image_ref.contains("8-jdk")));
    assert!(slots.iter().any(|s| s.slot_id == "python"));
}

#[test]
fn artex_cve_2026_145660_sse_same_origin_ssrf_guard() {
    // Same-origin relative and absolute endpoints succeed
    let ok_rel = validate_sse_endpoint_origin("https://mcp.example.com/sse", "/messages?session=1")
        .expect("same-origin relative");
    assert_eq!(ok_rel, "https://mcp.example.com/messages?session=1");

    // Cross-origin redirect must be blocked
    assert!(validate_sse_endpoint_origin(
        "https://mcp.example.com/sse",
        "https://evil.attacker.tld/steal"
    )
    .is_err());

    // Cross-port redirect must be blocked
    assert!(validate_sse_endpoint_origin(
        "https://mcp.example.com:8443/sse",
        "https://mcp.example.com:9443/messages"
    )
    .is_err());

    // Cloud metadata SSRF attempt must be blocked
    assert!(validate_sse_endpoint_origin(
        "https://mcp.example.com/sse",
        "http://169.254.169.254/latest/meta-data/"
    )
    .is_err());
}

#[test]
fn artex_cve_2026_145661_kb_asset_blacklist_and_kbignore_tree() {
    let tmp = TempDir::new().unwrap();
    let kb_root = tmp.path().join("kb");
    let db_path = tmp.path().join("kb.db");
    fs::create_dir_all(kb_root.join("01-Web/assets")).unwrap();
    fs::create_dir_all(kb_root.join("mcp")).unwrap();
    fs::create_dir_all(kb_root.join(".handler")).unwrap();

    fs::write(
        kb_root.join("01-Web/note.md"),
        "# SQLi\n\n![shot](assets/pic.png)\n\n![[pic2.png]]\n",
    )
    .unwrap();
    fs::write(kb_root.join("01-Web/assets/pic.png"), b"PNGDATA").unwrap();
    fs::write(kb_root.join("mcp/server.py"), b"secret").unwrap();
    fs::write(kb_root.join(".handler/secrets.json"), b"{\"token\":\"x\"}").unwrap();
    fs::write(kb_root.join(".env"), b"API_KEY=123").unwrap();

    // Asset resolution succeeds for legitimate image
    let asset = resolve_safe_kb_asset(&kb_root, "01-Web/note.md", "assets/pic.png")
        .expect("valid image asset");
    assert!(asset.ends_with("pic.png"));

    // Blacklist rejects .env, .handler, mcp, .pem, .key
    assert!(is_secret_blacklisted_rel(".env"));
    assert!(is_secret_blacklisted_rel(".handler/secrets.json"));
    assert!(is_secret_blacklisted_rel("mcp/server.py"));
    assert!(is_secret_blacklisted_rel("certs/private.pem"));
    assert!(resolve_safe_kb_asset(&kb_root, "01-Web/note.md", "../.env").is_err());
    assert!(resolve_safe_kb_asset(&kb_root, "01-Web/note.md", "../mcp/server.py").is_err());

    // Image extraction finds both Markdown & Obsidian wikilink images
    let imgs = extract_markdown_images("![a](assets/pic.png) and ![[pic2.png|300]]");
    assert_eq!(imgs, vec!["assets/pic.png".to_string(), "pic2.png".to_string()]);

    // Tree hides mcp/ and .handler/
    let engine = KnowledgeBaseEngine::open(kb_root, db_path).unwrap();
    let tree = engine.list_tree(None, 4).unwrap();
    assert!(tree.iter().any(|n| n.name == "01-Web"));
    assert!(!tree.iter().any(|n| n.name == "mcp" || n.name == ".handler"));
}

#[tokio::test]
async fn cve_mcp_offline_tools_and_capture_guard_16kb() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("cve.db");
    let srv = Arc::new(CveMcpServer::new(db_path, None, CveCredentialsConfig::default()));

    // Offline CVSS v3.1 calculation
    let cvss = parse_cvss_vector("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H").unwrap();
    assert_eq!(cvss["base_score"].as_f64().unwrap(), 9.8);
    assert_eq!(cvss["severity"].as_str().unwrap(), "CRITICAL");

    // Offline CWE -> MITRE ATT&CK
    let mappings = map_cwes_to_attack(&["CWE-89".to_string(), "CWE-918".to_string()]);
    assert_eq!(mappings.len(), 2);
    assert_eq!(mappings[0]["technique_id"].as_str().unwrap(), "T1190");

    // Priority scoring formula
    let high = compute_priority_score(9.8, 0.9, true, true);
    let low = compute_priority_score(5.0, 0.01, false, false);
    assert!(high > low * 10.0);

    // Register into McpHub and verify tool call works
    let mut hub = McpHub::empty();
    hub.register_builtin(srv);
    let out = hub
        .call_tool(
            "cve:cvss_parse",
            json!({ "vector": "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H" }),
            "run_cve",
            "act_1",
            tmp.path(),
            64 * 1024, // caller asks for 64KB, hub caps at GLOBAL_MCP_CAPTURE_GUARD_BYTES (16KB)
        )
        .await
        .unwrap();
    assert!(!out.is_error);
    assert!(out.inline_text.contains("9.8"));
    assert_eq!(GLOBAL_MCP_CAPTURE_GUARD_BYTES, 16 * 1024);

    // Dummy huge builtin server to verify 16KB Capture Guard truncation + disk spill
    struct HugeServer;
    #[async_trait::async_trait]
    impl BuiltinMcpServer for HugeServer {
        fn name(&self) -> &str {
            "huge"
        }
        fn list_tools(&self) -> Vec<handler_mcp::McpToolInfo> {
            vec![handler_mcp::McpToolInfo {
                name: "dump".to_string(),
                description: "huge output".to_string(),
                input_schema: json!({ "type": "object" }),
            }]
        }
        async fn call_tool(
            &self,
            _tool_name: &str,
            _arguments: serde_json::Value,
        ) -> handler_mcp::McpResult<handler_mcp::McpCallResult> {
            Ok(handler_mcp::text_ok(json!({ "blob": "A".repeat(40_000) })))
        }
    }
    hub.register_builtin(Arc::new(HugeServer));
    let spilled = hub
        .call_tool("huge:dump", json!({}), "run_huge", "act_huge", tmp.path(), 100_000)
        .await
        .unwrap();
    assert!(spilled.truncated);
    assert!(spilled.artifact_path.is_some());
    assert!(spilled.inline_text.len() <= GLOBAL_MCP_CAPTURE_GUARD_BYTES + 256);
}
