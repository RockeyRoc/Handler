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

    let index_db = temp.path().join("skills_index.db");
    let brain_db = temp.path().join("brain.db");
    let skills_lib = temp.path().join("user_skills");
    fs::create_dir_all(&skills_lib).unwrap();

    // 1. Seed a custom skill under a temp cyberstrike-like pack dir & run `handler skills sync-cyberstrike`
    let pack_dir = temp.path().join("pack/web-xss");
    fs::create_dir_all(&pack_dir).unwrap();
    let skill_md = pack_dir.join("SKILL.md");
    fs::write(
        &skill_md,
        "---\nname: xss-dom-sink\ncategory: web\ntriggers:\n  - xss\n  - dom\nsummary: Verify DOM XSS sinks with headless proof.\noffline_ready: true\n---\n\n# DOM XSS SOP\n\nCheck innerHTML vs eval sinks.\n",
    )
    .unwrap();

    let sync_out = Command::new(handler_bin())
        .args([
            "skills",
            "sync-cyberstrike",
            "--source",
            &temp.path().join("pack").to_string_lossy(),
            "--index-db",
            &index_db.to_string_lossy(),
        ])
        .output()
        .expect("run skills sync-cyberstrike");
    assert!(
        sync_out.status.success(),
        "sync stderr: {}",
        String::from_utf8_lossy(&sync_out.stderr)
    );
    assert!(String::from_utf8_lossy(&sync_out.stdout).contains("Indexed    : 1"));

    // 2. `handler skills search`
    let search_out = Command::new(handler_bin())
        .args([
            "skills",
            "search",
            "dom xss",
            "--index-db",
            &index_db.to_string_lossy(),
            "--limit",
            "5",
        ])
        .output()
        .expect("run skills search");
    assert!(search_out.status.success());
    assert!(String::from_utf8_lossy(&search_out.stdout).contains("xss-dom-sink"));

    // 3. `handler skills router --enable`
    let router_out = Command::new(handler_bin())
        .args([
            "skills",
            "router",
            "--enable",
            "--skills-dir",
            &skills_lib.to_string_lossy(),
            "--index-db",
            &index_db.to_string_lossy(),
        ])
        .output()
        .expect("run skills router --enable");
    assert!(router_out.status.success());
    assert!(String::from_utf8_lossy(&router_out.stdout).contains("ENABLED"));

    // 4. `handler brain skill-opt propose / list / approve`
    let ws = Workspace::init(temp.path(), "opt-cli-ws").expect("init ws");
    let gstore = GraphStore::open(&ws.graph_db_path()).unwrap();
    let run = RunRecord::new("http://127.0.0.1:8080", "DOM XSS", RunMode::OfflineSolo, "m")
        .with_id("run_cli_opt");
    gstore.create_run(&run).unwrap();
    let ev_path = temp.path().join("xss.log");
    fs::write(&ev_path, "confirmed").unwrap();
    let n1 = GraphNode::new(&run.id, NodeType::Action, "Probe sink", "ran DOM probe");
    let n2 = GraphNode::new(&run.id, NodeType::Verdict, "Confirmed DOM XSS", "alert verified")
        .with_verdict(&Verdict::Confirmed {
            confidence: 0.9,
            source: JudgeSource::HardGate,
            summary: "Verified DOM XSS sink".to_string(),
            evidence_path: ev_path.display().to_string(),
        });
    gstore.insert_node(&n1).unwrap();
    gstore.insert_node(&n2).unwrap();
    gstore
        .insert_edge(&GraphEdge::new(&run.id, &n1.id, &n2.id, EdgeRelation::Produces))
        .unwrap();

    let prop_out = Command::new(handler_bin())
        .args([
            "brain",
            "skill-opt",
            "propose",
            "--workspace",
            &ws.root().to_string_lossy(),
            "--skill-name",
            "xss-dom-sink",
            "--skill-md",
            &skill_md.to_string_lossy(),
            "--config",
            &cfg_path.to_string_lossy(),
            "--brain-db",
            &brain_db.to_string_lossy(),
        ])
        .output()
        .expect("run brain skill-opt propose");
    assert!(
        prop_out.status.success(),
        "propose stderr: {}",
        String::from_utf8_lossy(&prop_out.stderr)
    );
    let prop_stdout = String::from_utf8_lossy(&prop_out.stdout);
    let prop_id = prop_stdout
        .lines()
        .find_map(|l| l.strip_prefix("SkillOpt Proposal Staged: "))
        .expect("proposal id")
        .trim();

    let app_out = Command::new(handler_bin())
        .args([
            "brain",
            "skill-opt",
            "approve",
            prop_id,
            "--config",
            &cfg_path.to_string_lossy(),
            "--brain-db",
            &brain_db.to_string_lossy(),
        ])
        .output()
        .expect("run brain skill-opt approve");
    assert!(
        app_out.status.success(),
        "approve stderr: {}",
        String::from_utf8_lossy(&app_out.stderr)
    );
    assert!(String::from_utf8_lossy(&app_out.stdout).contains("Approved SkillOpt proposal"));
}
