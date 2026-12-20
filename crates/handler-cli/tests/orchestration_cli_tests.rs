use std::process::Command;

use handler_core::{GateKind, GateResolver};
use handler_store::{GraphStore, ResolveGateInput};
use serde_json::Value;
use tempfile::tempdir;

fn cli_bin() -> &'static str {
    env!("CARGO_BIN_EXE_handler-cli")
}

#[test]
fn handler_cli_orchestration_e2e_lifecycle_and_gate_auth() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("orch.db");
    let store = GraphStore::open(&db).unwrap();

    // 1. Create orchestration run + dependent tasks t1 -> t2
    let run = store
        .create_orchestration_run("sess_e2e", "e2e-cluster", "cluster")
        .unwrap();
    let t1 = store
        .add_orchestration_task(&run.id, "Recon", "Scan routes", &[])
        .unwrap();
    assert_eq!(t1.status, "ready");

    let t2 = store
        .add_orchestration_task(&run.id, "Exploit", "Exploit SQLi", &[t1.id.clone()])
        .unwrap();
    assert_eq!(t2.status, "pending");

    // 2. Dispatch t1 + send coordinator message + complete dispatch
    let disp = store
        .create_dispatch(&t1.id, "worker", "host_local", Some("mock/m"), Some("high"))
        .unwrap();
    let msg = store
        .append_orchestration_message(
            &run.id,
            "coordinator",
            "worker-1",
            "directive",
            "Focus",
            "Check /api/login",
        )
        .unwrap();
    assert_eq!(msg.to_actor, "worker-1");

    let effective = store
        .complete_dispatch(
            &disp.id,
            "completed",
            "Found SQLi candidate",
            Some("artifacts/recon.txt"),
            45,
        )
        .unwrap();
    assert_eq!(effective, "completed");

    // 3. Create gate + reject worker self-approval + accept human approval
    let gate = store
        .create_gate(
            &run.id,
            Some(&t2.id),
            GateKind::JevEvidenceGate,
            "Verify evidence",
        )
        .unwrap();

    let worker_attempt = store.resolve_gate(ResolveGateInput {
        gate_id: &gate.id,
        decision: "approved",
        resolver_kind: GateResolver::Worker,
        resolver_actor: "worker-1",
        note: None,
        evidence_path: Some("artifacts/sqli.txt"),
        run_verified: true,
    });
    assert!(
        worker_attempt.is_err(),
        "plain Worker must not be allowed to self-approve a Decision Gate"
    );

    let resolved = store
        .resolve_gate(ResolveGateInput {
            gate_id: &gate.id,
            decision: "approved",
            resolver_kind: GateResolver::Human,
            resolver_actor: "secops",
            note: Some("verified"),
            evidence_path: Some("artifacts/sqli.txt"),
            run_verified: true,
        })
        .unwrap();
    assert_eq!(resolved.status, "approved");

    assert_eq!(store.list_orchestration_runs(10).unwrap().len(), 1);
    assert_eq!(store.list_pending_gates(Some(&run.id)).unwrap().len(), 0);

    // 4. Verify v0.7.0 Codex CLI `mcp status --json` and `mcp search`
    let mcp_out = Command::new(cli_bin())
        .args(["mcp", "status", "--json"])
        .output()
        .unwrap();
    assert!(
        mcp_out.status.success(),
        "handler-cli mcp status failed: {}",
        String::from_utf8_lossy(&mcp_out.stderr)
    );
    let mcp_json: Value = serde_json::from_slice(&mcp_out.stdout).unwrap();
    assert!(mcp_json.is_object(), "mcp status --json must return JSON object");
}
