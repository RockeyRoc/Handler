use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use handler_collab::{collab_routes, CollabError, CollabHub, CollabPeerClient};
use handler_core::{
    EdgeRelation, GraphEdge, GraphNode, JudgeSource, NodeType, RunMode, RunRecord, Verdict,
    Workspace,
};
use handler_store::GraphStore;
use tempfile::TempDir;
use tokio::net::TcpListener;

async fn spawn_collab_server(hub: Arc<CollabHub>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, collab_routes(hub)).await;
    });
    format!("127.0.0.1:{}", addr.port())
}

#[tokio::test]
async fn lan_collab_auth_sync_claims_stale_propagation_and_artifact_pull() {
    let temp = TempDir::new().expect("tempdir");
    let host_ws = Workspace::init(temp.path(), "host-ws").expect("init host ws");
    let peer_a_ws = Workspace::init(temp.path(), "peer-a-ws").expect("init peer a ws");
    let peer_b_ws = Workspace::init(temp.path(), "peer-b-ws").expect("init peer b ws");

    // Seed Host GraphStore with Run + Root Hypothesis + Action + Evidence + Artifact > 4KB
    let host_store = GraphStore::open(&host_ws.graph_db_path()).expect("open host db");
    let run = RunRecord::new(
        "http://lab.local:8000",
        "Audit health and config diagnostics",
        RunMode::ClusterSrc,
        "offline_solo",
    );
    host_store.create_run(&run).expect("create run");

    let root = GraphNode::new(
        &run.id,
        NodeType::Hypothesis,
        "H1: Configuration drift check",
        "Inspect gateway port binding",
    )
    .with_verdict(&Verdict::Confirmed {
        confidence: 0.9,
        source: JudgeSource::HardGate,
        summary: "Verified baseline hypothesis".to_string(),
        evidence_path: "artifacts/root.log".to_string(),
    });
    let child = GraphNode::new(
        &run.id,
        NodeType::Action,
        "A1: Secondary probe task",
        "Depends on H1 validity",
    );
    let edge = GraphEdge::new(&run.id, &root.id, &child.id, EdgeRelation::Tests);
    host_store.insert_node(&root).expect("insert root");
    host_store.insert_node(&child).expect("insert child");
    host_store.insert_edge(&edge).expect("insert edge");

    let artifact_path = host_ws.root().join("artifacts").join("large_output.log");
    fs::create_dir_all(artifact_path.parent().unwrap()).expect("artifacts dir");
    let artifact_bytes = b"HANDLER_V03_ARTIFACT_LINE\n".repeat(250);
    fs::write(&artifact_path, &artifact_bytes).expect("write artifact");

    // Open Host Team Room and serve routes
    let hub = Arc::new(CollabHub::new());
    let room_info = hub
        .open_room("demo-project", host_ws.root(), "Captain", "127.0.0.1:0")
        .expect("open room");
    let artifact_id = hub
        .register_artifact_file(&artifact_path)
        .expect("register artifact");
    let host_addr = spawn_collab_server(Arc::clone(&hub)).await;

    // 1. Invalid invite code must be rejected with Unauthorized
    let bad_join = CollabPeerClient::connect(
        &host_addr,
        "WRONG0",
        "Intruder",
        peer_a_ws.root().to_path_buf(),
    )
    .await;
    assert!(
        matches!(bad_join, Err(CollabError::Unauthorized)),
        "invalid invite code must fail with Unauthorized"
    );

    // 2. Peer A & Peer B join with valid invite code and mirror initial snapshot (<500ms)
    let started = Instant::now();
    let peer_a = CollabPeerClient::connect(
        &host_addr,
        &room_info.invite_code,
        "PeerAlpha",
        peer_a_ws.root().to_path_buf(),
    )
    .await
    .expect("peer A connect");
    let peer_b = CollabPeerClient::connect(
        &host_addr,
        &room_info.invite_code,
        "PeerBravo",
        peer_b_ws.root().to_path_buf(),
    )
    .await
    .expect("peer B connect");

    let peer_a_store = GraphStore::open(&peer_a_ws.graph_db_path()).expect("peer A store");
    let mut synced_snapshot = false;
    while started.elapsed() < Duration::from_millis(500) {
        if let Ok(g) = peer_a_store.load_graph(&run.id) {
            if g.nodes.len() >= 2 && g.edges.len() >= 1 {
                synced_snapshot = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(synced_snapshot, "Peer A must mirror initial graph snapshot within 500ms");

    // 3. Atomic Claim Lock: Peer A claims child node -> Peer B must get ClaimConflict -> Release unlocks
    let lock = peer_a.claim_node(&child.id).await.expect("peer A claims node");
    assert_eq!(lock.member_name, "PeerAlpha");

    let conflict = peer_b.claim_node(&child.id).await;
    assert!(
        matches!(conflict, Err(CollabError::ClaimConflict { .. })),
        "second peer claiming locked node must receive ClaimConflict"
    );

    peer_a.release_node(&child.id).await.expect("peer A releases node");
    let lock_b = peer_b
        .claim_node(&child.id)
        .await
        .expect("peer B can claim after release");
    assert_eq!(lock_b.member_name, "PeerBravo");

    // 4. Bidirectional Sync: Peer B pushes a Confirmed node -> Host graph.db updates < 500ms
    let peer_finding = GraphNode::new(
        &run.id,
        NodeType::Evidence,
        "PeerBravo confirmed baseline check",
        "Diagnostic output attached",
    )
    .with_verdict(&Verdict::Confirmed {
        confidence: 0.95,
        source: JudgeSource::HardGate,
        summary: "Confirmed by PeerBravo".to_string(),
        evidence_path: "artifacts/peer.log".to_string(),
    });
    peer_b
        .push_node(peer_finding.clone())
        .await
        .expect("peer B push node");

    let mut host_received_peer_node = false;
    let push_start = Instant::now();
    while push_start.elapsed() < Duration::from_millis(500) {
        if host_store.get_node(&peer_finding.id).is_ok() {
            host_received_peer_node = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(host_received_peer_node, "Host must persist Peer pushed node within 500ms");

    // 5. Gatyusha revision stale propagation across Host -> Peer A
    hub.publish_revision(
        "Captain",
        &root.id,
        &Verdict::Rejected {
            reason: "Root hypothesis invalidated by follow-up check".to_string(),
        },
        "Root hypothesis revised",
    )
    .expect("host publish revision");

    let mut peer_a_saw_stale = false;
    let rev_start = Instant::now();
    while rev_start.elapsed() < Duration::from_millis(500) {
        if let Ok(n) = peer_a_store.get_node(&child.id) {
            if n.is_stale {
                peer_a_saw_stale = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(
        peer_a_saw_stale,
        "Peer A downstream node must be marked is_stale within 500ms of Host revision"
    );

    // 6. On-demand artifact pull from Host over HTTP
    let downloaded = peer_a
        .fetch_artifact_bytes(&artifact_id)
        .await
        .expect("fetch artifact bytes");
    assert_eq!(downloaded, artifact_bytes);
}
