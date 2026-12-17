use std::path::PathBuf;

use handler_core::GraphNode;
use handler_llm::PlannerMemoryHint;
use serde::{Deserialize, Serialize};

/// Distilled, reusable security experience stored in `~/.handler/brain.db`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExperienceCard {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub category: String,
    pub target_fingerprint: String,
    pub trigger_condition: String,
    pub payload_template: String,
    #[serde(default)]
    pub pitfalls: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub confidence: f32,
    #[serde(default)]
    pub severity: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    pub source_workspace: String,
    pub source_run_id: String,
    pub source_node_id: String,
    pub evidence_path: String,
    pub causal_chain_summary: String,
    #[serde(default)]
    pub exported_skill_name: Option<String>,
    #[serde(default)]
    pub recall_count: u64,
    #[serde(default)]
    pub retracted: bool,
    #[serde(default)]
    pub retracted_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl ExperienceCard {
    pub fn to_planner_memory_hint(&self) -> PlannerMemoryHint {
        PlannerMemoryHint {
            card_id: self.id.clone(),
            title: self.title.clone(),
            category: self.category.clone(),
            target_fingerprint: self.target_fingerprint.clone(),
            trigger_condition: self.trigger_condition.clone(),
            payload_template: self.payload_template.clone(),
            pitfalls: self.pitfalls.clone(),
            confidence: self.confidence,
        }
    }
}

/// Result returned from FTS5 recall queries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecalledExperience {
    pub card: ExperienceCard,
    pub score: f64,
    pub matched_via: String,
}

/// Traced causal chain culminating in a `Confirmed` node backed by on-disk evidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfirmedCausalChain {
    pub run_id: String,
    pub target: String,
    pub goal: String,
    pub verdict_node: GraphNode,
    pub evidence_node: Option<GraphNode>,
    pub action_node: Option<GraphNode>,
    pub micro_task_node: Option<GraphNode>,
    pub hypothesis_node: Option<GraphNode>,
    pub evidence_excerpt: String,
    pub pitfall_nodes: Vec<GraphNode>,
}

/// Summary produced after post-mortem distillation of a completed run graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DistillSummary {
    pub run_id: String,
    pub confirmed_chains_found: usize,
    pub cards_distilled: Vec<ExperienceCard>,
    pub skipped_without_evidence: usize,
    pub used_llm: bool,
    pub lesson_node_ids: Vec<String>,
}

/// Options controlling one-click export of an `ExperienceCard` into a reusable `SKILL.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillExportOptions {
    pub skill_name: Option<String>,
    pub category: Option<String>,
    pub offline_ready: bool,
    pub overwrite: bool,
    pub output_root: PathBuf,
}

/// Outcome of exporting an experience card to `<output_root>/<skill_name>/SKILL.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedSkillResult {
    pub card_id: String,
    pub skill_name: String,
    pub skill_dir: PathBuf,
    pub skill_md_path: PathBuf,
    pub category: String,
    pub triggers: Vec<String>,
}
