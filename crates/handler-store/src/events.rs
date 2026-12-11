use handler_core::{GraphEdge, GraphNode, RunRecord, RunStatus, Verdict};
use serde::{Deserialize, Serialize};

/// Real-time graph mutation events broadcast by `GraphStore` for Swarm monitors and live UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum GraphEvent {
    RunCreated {
        run: RunRecord,
    },
    RunStatusUpdated {
        run_id: String,
        status: RunStatus,
    },
    NodeInserted {
        node: GraphNode,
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
    EdgeInserted {
        edge: GraphEdge,
    },
}
