use handler_core::{
    CapabilityCheckpoint, EdgeRelation, GraphEdge, GraphNode, NodeType, ReasoningEffort, RunMode,
    RunRecord, SkillRegistry,
};
use handler_store::GraphStore;

use crate::client::LlmClient;
use crate::error::{LlmError, LlmResult};
use crate::json_extract::parse_micro_task_plan;
use crate::prompt::PromptAssembler;
use crate::types::{ChatCompletionRequest, ChatMessage, ContextTier, MicroTaskPlan, PlannerMemoryHint};

/// Executes **Fast (`快速`)** mode: direct zero-tool completion respecting `ReasoningEffort` token budget.
pub async fn execute_fast_completion<C: LlmClient>(
    client: &C,
    system_hint: Option<&str>,
    prompt: &str,
    effort: ReasoningEffort,
) -> LlmResult<String> {
    if prompt.trim().is_empty() {
        return Err(LlmError::Validation("fast prompt cannot be empty".to_string()));
    }
    let sys = system_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("你是 Handler 快速推理助手。在当前「快速」模式下禁止调用外部工具，请直接给出清晰、准确、可执行的专业回答。");
    let max_tokens = effort.max_output_tokens().min(client.max_output_tokens().max(2048));
    let req = ChatCompletionRequest {
        model: client.model_name().to_string(),
        messages: vec![ChatMessage::system(sys), ChatMessage::user(prompt.trim())],
        temperature: Some(0.3),
        max_tokens: Some(max_tokens as u32),
        response_format: None,
    };
    let resp = client.chat(&req).await?;
    resp.first_content()
        .map(|s| s.trim().to_string())
        .ok_or(LlmError::EmptyResponse)
}

/// Result of running the Planner and persisting nodes/edges into SQLite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedGraphResult {
    pub run_id: String,
    pub plan: MicroTaskPlan,
    pub created_hypothesis_ids: Vec<String>,
    pub created_task_ids: Vec<String>,
    pub estimated_prompt_tokens: usize,
    pub prompt_truncated: bool,
}

/// Decomposes `(target, goal)` into atomic micro-tasks and writes them to `GraphStore`.
#[derive(Debug, Clone)]
pub struct Planner<C: LlmClient> {
    client: C,
    assembler: PromptAssembler,
    offline_only: bool,
    reserve_output_tokens: usize,
    recalled_memories: Vec<PlannerMemoryHint>,
    stale_nodes: Vec<GraphNode>,
    checkpoint: Option<CapabilityCheckpoint>,
}

impl<C: LlmClient> Planner<C> {
    pub fn new(client: C, assembler: PromptAssembler, offline_only: bool) -> Self {
        let reserve_output_tokens = client.max_output_tokens();
        Self {
            client,
            assembler,
            offline_only,
            reserve_output_tokens,
            recalled_memories: Vec::new(),
            stale_nodes: Vec::new(),
            checkpoint: None,
        }
    }

    pub fn with_recalled_memories(mut self, memories: Vec<PlannerMemoryHint>) -> Self {
        self.recalled_memories = memories;
        self
    }

    pub fn with_stale_nodes(mut self, stale: Vec<GraphNode>) -> Self {
        self.stale_nodes = stale;
        self
    }

    pub fn with_checkpoint(mut self, checkpoint: Option<CapabilityCheckpoint>) -> Self {
        self.checkpoint = checkpoint;
        self
    }

    pub fn with_reserve_output_tokens(mut self, tokens: usize) -> Self {
        self.reserve_output_tokens = tokens;
        self
    }

    pub fn client(&self) -> &C {
        &self.client
    }

    /// Generates an atomic `MicroTaskPlan` via Strata and persists it into SQLite.
    #[allow(clippy::too_many_arguments)]
    pub async fn plan_into_graph(
        &self,
        store: &GraphStore,
        skills: &SkillRegistry,
        run_id: Option<&str>,
        target: &str,
        goal: &str,
        mode: RunMode,
        tier: ContextTier,
    ) -> LlmResult<PlannedGraphResult> {
        if target.trim().is_empty() {
            return Err(LlmError::Validation("target cannot be empty".to_string()));
        }
        if goal.trim().is_empty() {
            return Err(LlmError::Validation("goal cannot be empty".to_string()));
        }

        let active_run_id = match run_id {
            Some(existing_id) => {
                let _ = store.get_run(existing_id)?;
                existing_id.to_string()
            }
            None => {
                let run = RunRecord::new(target, goal, mode, self.client.model_name());
                store.create_run(&run)?;
                run.id
            }
        };

        let confirmed_nodes = store.list_confirmed_nodes(&active_run_id)?;
        let latest_confirmed_id = confirmed_nodes.last().map(|n| n.id.clone());

        let mut assembled = self.assembler.assemble_planner_prompt_with_memories(
            target,
            goal,
            skills,
            self.offline_only,
            &confirmed_nodes,
            &self.recalled_memories,
            tier,
            self.client.max_ctx(),
            self.reserve_output_tokens,
        )?;

        if !self.stale_nodes.is_empty() || self.checkpoint.is_some() {
            let mut addendum = String::new();
            if !self.stale_nodes.is_empty() {
                addendum.push_str("\n## 需要复核/剪枝的 Stale 节点\n");
                for st in self.stale_nodes.iter().take(6) {
                    addendum.push_str(&format!(
                        "- [{} | rev {}] {}: {}\n",
                        st.id,
                        st.revision,
                        st.title,
                        st.stale_reason.as_deref().unwrap_or("upstream revised")
                    ));
                }
            }
            if let Some(ref cp) = self.checkpoint {
                addendum.push('\n');
                addendum.push_str(&cp.render_handoff_markdown());
            }
            if let Some(last_user) = assembled.messages.last_mut() {
                last_user.content.push_str(&addendum);
            }
        }

        let request = ChatCompletionRequest {
            model: self.client.model_name().to_string(),
            messages: assembled.messages.clone(),
            temperature: Some(0.2),
            max_tokens: Some(self.reserve_output_tokens as u32),
            response_format: None,
        };

        let response = self.client.chat(&request).await?;
        let raw_content = response.first_content().ok_or(LlmError::EmptyResponse)?;

        let plan = parse_micro_task_plan(raw_content)?;
        plan.validate()?;

        let mut created_hypothesis_ids = Vec::with_capacity(plan.tasks.len());
        let mut created_task_ids = Vec::with_capacity(plan.tasks.len());

        for task in &plan.tasks {
            let hyp = GraphNode::new(
                &active_run_id,
                NodeType::Hypothesis,
                format!("Hypothesis: {}", task.title),
                task.hypothesis.clone(),
            );
            store.insert_node(&hyp)?;

            let meta_json =
                serde_json::to_string(task).map_err(|source| LlmError::JsonParse {
                    source,
                    raw: task.title.clone(),
                })?;

            let skill_info = task
                .skill_name
                .as_deref()
                .map(|s| format!(" | skill={s}"))
                .unwrap_or_default();
            let mt_summary = format!(
                "probe={}{} | tool={} | criteria={}",
                task.probe_kind.as_str(),
                skill_info,
                task.command_or_tool,
                task.success_criteria
            );

            let mt = GraphNode::new(&active_run_id, NodeType::MicroTask, &task.title, mt_summary)
                .with_metadata_json(meta_json);
            store.insert_node(&mt)?;

            let derives = GraphEdge::new(&active_run_id, &hyp.id, &mt.id, EdgeRelation::Derives);
            store.insert_edge(&derives)?;

            if let Some(ref parent_id) = latest_confirmed_id {
                let branch = GraphEdge::new(
                    &active_run_id,
                    parent_id,
                    &hyp.id,
                    EdgeRelation::BranchesTo,
                );
                store.insert_edge(&branch)?;
            }

            created_hypothesis_ids.push(hyp.id);
            created_task_ids.push(mt.id);
        }

        tracing::info!(
            run_id = %active_run_id,
            tasks = created_task_ids.len(),
            prompt_tokens = assembled.estimated_tokens,
            "planner persisted micro-tasks into graph"
        );

        Ok(PlannedGraphResult {
            run_id: active_run_id,
            plan,
            created_hypothesis_ids,
            created_task_ids,
            estimated_prompt_tokens: assembled.estimated_tokens,
            prompt_truncated: assembled.truncated,
        })
    }
}
