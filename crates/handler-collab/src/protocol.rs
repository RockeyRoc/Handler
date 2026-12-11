use handler_core::{GraphEdge, GraphNode, RunRecord, Verdict};
use serde::{Deserialize, Serialize};

/// Connected member inside an active LAN collaboration room.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMember {
    pub member_id: String,
    pub name: String,
    pub role: String,
    pub joined_at: String,
}

/// Active target/node claim lock preventing duplicate exploitation across LAN teammates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeClaimLock {
    pub node_id: String,
    pub member_name: String,
    pub locked_at: String,
}

/// Authoritative sequenced envelope broadcast from Host to Peers over `/ws/team`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamSyncEnvelope {
    pub seq: u64,
    pub room_id: String,
    pub actor: String,
    pub timestamp: String,
    pub event: TeamSyncEvent,
}

/// Minimal incremental synchronization events (`design_v0_3.md` §3.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TeamSyncEvent {
    Snapshot {
        runs: Vec<RunRecord>,
        nodes: Vec<GraphNode>,
        edges: Vec<GraphEdge>,
        claims: Vec<NodeClaimLock>,
        members: Vec<TeamMember>,
    },
    RunUpserted {
        run: RunRecord,
    },
    NodeUpserted {
        node: GraphNode,
    },
    EdgeInserted {
        edge: GraphEdge,
    },
    VerdictUpdated {
        run_id: String,
        node_id: String,
        verdict: Verdict,
    },
    NodeRevisedStale {
        run_id: String,
        root_node_id: String,
        new_revision: u32,
        stale_node_ids: Vec<String>,
        reason: String,
    },
    ClaimLocked {
        node_id: String,
        member_name: String,
        locked_at: String,
    },
    ClaimReleased {
        node_id: String,
        member_name: String,
    },
    ArtifactSummaryShared {
        artifact_id: String,
        run_id: String,
        node_id: String,
        title: String,
        summary: String,
        byte_len: usize,
    },
    MemberJoined {
        member: TeamMember,
    },
    MemberLeft {
        member_id: String,
        name: String,
    },
}

/// Messages sent from a Peer client to the Host over `/ws/team`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PeerClientMessage {
    PushRun {
        run: RunRecord,
    },
    PushNode {
        node: GraphNode,
    },
    PushEdge {
        edge: GraphEdge,
    },
    ReviseNode {
        node_id: String,
        verdict: Verdict,
        reason: String,
    },
    ClaimNode {
        node_id: String,
    },
    ReleaseNode {
        node_id: String,
    },
    ShareArtifactSummary {
        artifact_id: String,
        run_id: String,
        node_id: String,
        title: String,
        summary: String,
        byte_len: usize,
    },
    SyncSince {
        since_seq: u64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomHostInfo {
    pub room_id: String,
    pub project_slug: String,
    pub listen_addr: String,
    pub invite_code: String,
    pub host_token: String,
    pub host_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinRoomRequest {
    pub invite_code: String,
    pub member_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinRoomResponse {
    pub room_id: String,
    pub project_slug: String,
    pub session_token: String,
    pub member_id: String,
    pub current_seq: u64,
    pub members: Vec<TeamMember>,
    pub claims: Vec<NodeClaimLock>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimNodeRequest {
    pub node_id: String,
    #[serde(default)]
    pub member_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamRoomStatus {
    pub active: bool,
    pub room_id: Option<String>,
    pub project_slug: Option<String>,
    pub listen_addr: Option<String>,
    pub invite_code: Option<String>,
    pub host_name: Option<String>,
    pub current_seq: u64,
    pub members: Vec<TeamMember>,
    pub claims: Vec<NodeClaimLock>,
}
