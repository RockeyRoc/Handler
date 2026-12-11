use handler_core::{GateKind, GateResolver};
use handler_store::{GraphStore, ResolveGateInput};
use tempfile::tempdir;

#[test]
fn orchestration_dag_advances_and_gates_enforce_strict_auth() {
    let dir = tempdir().unwrap();
    let store = GraphStore::open(&dir.path().join("orch.db")).unwrap();

    let run = store
        .create_orchestration_run("sess-1", "Cluster Pentest", "cluster")
        .unwrap();

    let t1 = store
        .add_orchestration_task(&run.id, "Recon", "Map endpoints", &[])
        .unwrap();
    assert_eq!(t1.status, "ready");

    let t2 = store
        .add_orchestration_task(&run.id, "Exploit", "Verify SQLi", &[t1.id.clone()])
        .unwrap();
    assert_eq!(t2.status, "pending");

    // Dispatch t1 and complete -> t2 automatically advances to ready
    let disp1 = store
        .create_dispatch(&t1.id, "worker", "host_local", Some("mock/m"), Some("high"))
        .unwrap();
    let st1 = store
        .complete_dispatch(&disp1.id, "completed", "Found /login", Some("artifacts/recon.txt"), 120)
        .unwrap();
    assert_eq!(st1, "completed");

    let ready = store.compute_ready_tasks(&run.id).unwrap();
    assert_eq!(ready.len(), 1);
    assert_eq!(ready[0].id, t2.id);

    // Enriched dispatch listing must return real task spec (objective), title (worker_id), and session_id.
    let enriched_by_sess = store.list_dispatches_enriched(Some("sess-1")).unwrap();
    assert_eq!(enriched_by_sess.len(), 1);
    assert_eq!(enriched_by_sess[0].0.id, disp1.id);
    assert_eq!(enriched_by_sess[0].1, "Map endpoints");
    assert_eq!(enriched_by_sess[0].2, "Recon");
    assert_eq!(enriched_by_sess[0].3, "sess-1");
    let enriched_all = store.list_dispatches_enriched(None).unwrap();
    assert_eq!(enriched_all.len(), 1);

    // Decision Gate: plain Worker cannot self-approve
    let gate = store
        .create_gate(
            &run.id,
            Some(&t2.id),
            GateKind::JevEvidenceGate,
            "Verify PoC evidence before promoting finding",
        )
        .unwrap();
    let worker_err = store.resolve_gate(ResolveGateInput {
        gate_id: &gate.id,
        decision: "approved",
        resolver_kind: GateResolver::Worker,
        resolver_actor: "worker-1",
        note: Some("self-approve attempt"),
        evidence_path: Some("artifacts/sqli.txt"),
        run_verified: true,
    });
    assert!(worker_err.is_err());

    // JevVerifier without evidence_path is rejected
    let missing_ev_err = store.resolve_gate(ResolveGateInput {
        gate_id: &gate.id,
        decision: "approved",
        resolver_kind: GateResolver::JevVerifier,
        resolver_actor: "jev-bot",
        note: None,
        evidence_path: None,
        run_verified: true,
    });
    assert!(missing_ev_err.is_err());

    // JevVerifier with real evidence_path succeeds and unblocks t2 -> ready
    let ok = store
        .resolve_gate(ResolveGateInput {
            gate_id: &gate.id,
            decision: "approved",
            resolver_kind: GateResolver::JevVerifier,
            resolver_actor: "jev-bot",
            note: Some("Verified HTTP 500 + boolean oracle"),
            evidence_path: Some("artifacts/sqli.txt"),
            run_verified: true,
        })
        .unwrap();
    assert_eq!(ok.status, "approved");

    // RunRequiredGate rejects when run_verified == false
    let run_gate = store
        .create_gate(
            &run.id,
            Some(&t2.id),
            GateKind::RunRequiredGate,
            "Must execute test suite before merge",
        )
        .unwrap();
    assert!(store
        .resolve_gate(ResolveGateInput {
            gate_id: &run_gate.id,
            decision: "approved",
            resolver_kind: GateResolver::Human,
            resolver_actor: "operator",
            note: None,
            evidence_path: None,
            run_verified: false,
        })
        .is_err());
    assert!(store
        .resolve_gate(ResolveGateInput {
            gate_id: &run_gate.id,
            decision: "approved",
            resolver_kind: GateResolver::Human,
            resolver_actor: "operator",
            note: Some("tests executed & verified"),
            evidence_path: None,
            run_verified: true,
        })
        .is_ok());

    // Duplicate resolution fails with CONFLICT
    assert!(store
        .resolve_gate(ResolveGateInput {
            gate_id: &run_gate.id,
            decision: "approved",
            resolver_kind: GateResolver::Human,
            resolver_actor: "operator",
            note: None,
            evidence_path: None,
            run_verified: true,
        })
        .is_err());
}
