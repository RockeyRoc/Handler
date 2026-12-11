use std::process::Command;

use serde_json::Value;
use tempfile::tempdir;

fn cli_bin() -> &'static str {
    env!("CARGO_BIN_EXE_handler-cli")
}

#[test]
fn handler_cli_orchestration_e2e_lifecycle_and_gate_auth() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("orch.db");
    let db_str = db.to_string_lossy().to_string();

    // 1. run-create
    let out = Command::new(cli_bin())
        .args([
            "orchestration",
            "run-create",
            "--name",
            "e2e-cluster",
            "--mode",
            "cluster",
            "--db",
            &db_str,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run_val: Value = serde_json::from_slice(&out.stdout).unwrap();
    let run_id = run_val["id"].as_str().unwrap().to_string();

    // 2. task-add t1 -> t2
    let out = Command::new(cli_bin())
        .args([
            "orchestration",
            "task-add",
            "--run-id",
            &run_id,
            "--title",
            "Recon",
            "--spec",
            "Scan routes",
            "--db",
            &db_str,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let t1: Value = serde_json::from_slice(&out.stdout).unwrap();
    let t1_id = t1["id"].as_str().unwrap().to_string();
    assert_eq!(t1["status"], "ready");

    let out = Command::new(cli_bin())
        .args([
            "orchestration",
            "task-add",
            "--run-id",
            &run_id,
            "--title",
            "Exploit",
            "--spec",
            "Exploit SQLi",
            "--depends-on",
            &t1_id,
            "--db",
            &db_str,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let t2: Value = serde_json::from_slice(&out.stdout).unwrap();
    let t2_id = t2["id"].as_str().unwrap().to_string();
    assert_eq!(t2["status"], "pending");

    // 3. dispatch + send + worker-done
    let out = Command::new(cli_bin())
        .args([
            "orchestration",
            "dispatch",
            "--task-id",
            &t1_id,
            "--host-id",
            "host_local",
            "--model-id",
            "mock/m",
            "--effort",
            "high",
            "--db",
            &db_str,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let disp: Value = serde_json::from_slice(&out.stdout).unwrap();
    let disp_id = disp["id"].as_str().unwrap().to_string();

    let out = Command::new(cli_bin())
        .args([
            "orchestration",
            "send",
            "--run-id",
            &run_id,
            "--to-actor",
            "worker-1",
            "--subject",
            "Focus",
            "--body",
            "Check /api/login",
            "--db",
            &db_str,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());

    let out = Command::new(cli_bin())
        .args([
            "orchestration",
            "worker-done",
            "--dispatch-id",
            &disp_id,
            "--status",
            "completed",
            "--summary",
            "Found SQLi candidate",
            "--evidence-path",
            "artifacts/recon.txt",
            "--duration-ms",
            "45",
            "--db",
            &db_str,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());

    // 4. gate-create + reject worker self-approval + accept human approval
    let out = Command::new(cli_bin())
        .args([
            "orchestration",
            "gate-create",
            "--run-id",
            &run_id,
            "--task-id",
            &t2_id,
            "--kind",
            "jev_evidence_gate",
            "--reason",
            "Verify evidence",
            "--db",
            &db_str,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    let gate: Value = serde_json::from_slice(&out.stdout).unwrap();
    let gate_id = gate["id"].as_str().unwrap().to_string();

    let worker_attempt = Command::new(cli_bin())
        .args([
            "orchestration",
            "gate-resolve",
            "--gate-id",
            &gate_id,
            "--decision",
            "approved",
            "--resolver-kind",
            "worker",
            "--resolver-actor",
            "worker-1",
            "--evidence-path",
            "artifacts/sqli.txt",
            "--run-verified",
            "--db",
            &db_str,
        ])
        .output()
        .unwrap();
    assert!(!worker_attempt.status.success());

    let sup_attempt = Command::new(cli_bin())
        .args([
            "orchestration",
            "gate-resolve",
            "--gate-id",
            &gate_id,
            "--decision",
            "approved",
            "--resolver-kind",
            "human",
            "--resolver-actor",
            "secops",
            "--evidence-path",
            "artifacts/sqli.txt",
            "--run-verified",
            "--db",
            &db_str,
            "--json",
        ])
        .output()
        .unwrap();
    assert!(sup_attempt.status.success(), "{}", String::from_utf8_lossy(&sup_attempt.stderr));
    let resolved: Value = serde_json::from_slice(&sup_attempt.stdout).unwrap();
    assert_eq!(resolved["status"], "approved");

    // 5. status compact, --json, and --full --json
    let st_compact = Command::new(cli_bin())
        .args(["status", "--db", &db_str])
        .output()
        .unwrap();
    assert!(st_compact.status.success());
    assert!(String::from_utf8_lossy(&st_compact.stdout).contains("runs=1"));

    let st_full = Command::new(cli_bin())
        .args(["status", "--db", &db_str, "--full", "--json"])
        .output()
        .unwrap();
    assert!(st_full.status.success());
    let st_json: Value = serde_json::from_slice(&st_full.stdout).unwrap();
    assert_eq!(st_json["run_count"], 1);
    assert_eq!(st_json["pending_gate_count"], 0);
}
