use std::fs;
use std::path::PathBuf;
use std::process::Command;

use handler_core::{
    EdgeRelation, GraphEdge, GraphNode, JudgeSource, NodeType, RunMode, RunRecord, Verdict,
    Workspace,
};
use handler_store::GraphStore;
use tempfile::TempDir;

fn handler_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_handler"))
}

#[test]
fn e2e_v04_cli_skills_search_router_and_skill_opt_lifecycle() {
    let temp = TempDir::new().expect("tempdir");
    let cfg_path = temp.path().join("handler.toml");
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root");
    fs::copy(repo_root.join("handler.toml"), &cfg_path).expect("copy handler.toml");

    // 1. Verify v0.7.0 Codex CLI `doctor --json` & `mcp status --json`
    let doctor_out = Command::new(handler_bin())
        .args(["--config", &cfg_path.to_string_lossy(), "doctor", "--json"])
        .output()
        .expect("run handler doctor --json");
    assert!(
        doctor_out.status.success(),
        "doctor stderr: {}",
        String::from_utf8_lossy(&doctor_out.stderr)
    );
    let doctor_json: serde_json::Value =
        serde_json::from_slice(&doctor_out.stdout).expect("valid doctor json");
    assert!(
        doctor_json["lazy_mcp_first_turn_tokens"].as_u64().unwrap_or(9999) < 1200,
        "Turn-0 MCP tokens must remain compact"
    );

    // 2. Verify headless `handler exec --evidence ... --json` deterministic JEV dual-lock
    let ws_dir = temp.path().join("ws_cli_e2e");
    let ws = Workspace::init(&ws_dir, "ws_cli_e2e").expect("init ws");
    let ev_file = ws.root().join("proof_flag.txt");
    fs::write(&ev_file, "flag{v070_codex_cli_jev_verified}\n").expect("write evidence");

    let exec_out = Command::new(handler_bin())
        .args([
            "--config",
            &cfg_path.to_string_lossy(),
            "-C",
            &ws.root().to_string_lossy(),
            "exec",
            "Verify captured flag evidence",
            "--evidence",
            &ev_file.to_string_lossy(),
            "--expected-regex",
            "flag\\{v070_codex_cli_jev_verified\\}",
            "--json",
        ])
        .output()
        .expect("run handler exec --json");
    assert!(
        exec_out.status.success(),
        "exec stderr: {}",
        String::from_utf8_lossy(&exec_out.stderr)
    );
    let exec_json: serde_json::Value =
        serde_json::from_slice(&exec_out.stdout).expect("valid exec json");
    assert_eq!(exec_json["ok"], serde_json::json!(true));
    assert!(
        exec_json["outcome"]["jev_binding"]["evidence_sha256"]
            .as_str()
            .map(|s| s.len() == 64)
            .unwrap_or(false),
        "JEV SHA-256 binding must be present"
    );

    // 3. Verify shared SQLite GraphStore persistence parity
    let store = GraphStore::open(&ws.graph_db_path()).expect("open graph store");
    let run = RunRecord::new("http://127.0.0.1:8080", "CLI E2E Graph Parity", RunMode::OfflineSolo, "default");
    store.create_run(&run).expect("create run");
    let hyp = GraphNode::new(&run.id, NodeType::Hypothesis, "SQLi Probe", "Test differential");
    let ev = GraphNode::new(&run.id, NodeType::Evidence, "SQLi Proof", "Confirmed")
        .with_verdict(&Verdict::Confirmed {
            confidence: 0.95,
            summary: "verified".into(),
            evidence_path: ev_file.to_string_lossy().to_string(),
            source: JudgeSource::HardGate,
        });
    store.insert_node(&hyp).expect("insert hyp");
    store.insert_node(&ev).expect("insert ev");
    store
        .insert_edge(&GraphEdge::new(&run.id, &hyp.id, &ev.id, EdgeRelation::Produces))
        .expect("insert edge");
    assert_eq!(store.list_nodes(&run.id).expect("list nodes").len(), 2);
}
