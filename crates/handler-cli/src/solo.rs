use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use handler_brain::{BrainStore, PostMortemDistiller};
use handler_core::{
    EdgeRelation, ExecutionMode, GraphEdge, GraphNode, LoadedSkill, NodeType, ReasoningEffort,
    RunMode, RunRecord, RunStatus, SkillRegistry, Verdict, Workspace,
};
use handler_judge::{CommandEvidence, DualCoreJudge, HttpDiffEvidence, JudgeEngine, JudgeRequest};
use handler_llm::{
    execute_fast_completion, parse_json_lenient, ChatCompletionRequest, ContextTier, LlmClient,
    MicroTask, Planner, ProbeKind, PromptAssembler,
};
use handler_mcp::McpHub;
use handler_runner::{ExecutionRequest, ShellBackend};
use handler_store::GraphStore;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::report::write_all_reports;

fn flag_regex() -> &'static Regex {
    static FLAG_RE: OnceLock<Regex> = OnceLock::new();
    FLAG_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:flag|ctf|tsec|tsecbench)\{[A-Za-z0-9_\-!@#$%^&*+=.?:/]+\}").unwrap()
    })
}

/// Runtime options controlling a full Handler v0.1 solo autonomous run.
#[derive(Debug, Clone)]
pub struct SoloRunOptions {
    pub target: String,
    pub goal: String,
    pub mode: RunMode,
    pub tier: ContextTier,
    pub max_rounds: usize,
    pub max_active_skills: usize,
    pub timeout_secs: u64,
    pub max_inline_bytes: usize,
    pub stop_on_flag: bool,
    pub direct_exec: bool,
    pub prompts_dir: PathBuf,
    pub existing_run_id: Option<String>,
}

/// Concrete tool/command invocation produced by Solo Operator (or derived directly from a MicroTask).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OperatorAction {
    pub action_kind: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub mcp_tool: Option<String>,
    #[serde(default)]
    pub mcp_args: Value,
    #[serde(default)]
    pub expected_regex: Option<String>,
}

/// Summary produced after completing a solo orchestration run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoloRunReport {
    pub run_id: String,
    pub rounds_executed: usize,
    pub tasks_executed: usize,
    pub confirmed_count: usize,
    pub needs_verify_count: usize,
    pub rejected_count: usize,
    pub found_flags: Vec<String>,
    pub round_prompt_tokens: Vec<usize>,
    pub mermaid_path: PathBuf,
    pub json_path: PathBuf,
    pub writeup_path: PathBuf,
    pub recalled_experience_ids: Vec<String>,
    pub distilled_card_ids: Vec<String>,
}

/// End-to-end solo closed-loop orchestrator:
/// `Plan -> Mount L1 Skill -> Operator -> Shell/MCP Exec -> 4KB Spill -> Judge -> SQLite Graph`.
pub struct SoloEngine<C: LlmClient + Clone + 'static, J: JudgeEngine + 'static = DualCoreJudge> {
    client: C,
    backend: Box<dyn ShellBackend>,
    hub: McpHub,
    judge: J,
    brain_db_path: Option<PathBuf>,
    auto_distill: bool,
    recall_top_k: usize,
    execution_mode: ExecutionMode,
    reasoning_effort: ReasoningEffort,
}

impl<C: LlmClient + Clone + 'static, J: JudgeEngine + 'static> SoloEngine<C, J> {
    pub fn new(
        client: C,
        backend: Box<dyn ShellBackend>,
        hub: McpHub,
        judge: J,
    ) -> Self {
        Self {
            client,
            backend,
            hub,
            judge,
            brain_db_path: None,
            auto_distill: false,
            recall_top_k: 0,
            execution_mode: ExecutionMode::Solo,
            reasoning_effort: ReasoningEffort::High,
        }
    }

    pub fn with_execution_tuning(
        mut self,
        execution_mode: ExecutionMode,
        reasoning_effort: ReasoningEffort,
    ) -> Self {
        self.execution_mode = execution_mode;
        self.reasoning_effort = reasoning_effort;
        self
    }

    pub fn with_brain(
        mut self,
        db_path: PathBuf,
        auto_distill: bool,
        recall_top_k: usize,
    ) -> Self {
        self.brain_db_path = Some(db_path);
        self.auto_distill = auto_distill;
        self.recall_top_k = recall_top_k;
        self
    }

    pub fn hub(&self) -> &McpHub {
        &self.hub
    }

    pub async fn shutdown(&self) -> anyhow::Result<()> {
        self.hub.shutdown_all().await?;
        Ok(())
    }

    /// Executes the full solo loop against an isolated `Workspace` and `GraphStore`.
    pub async fn run(
        &self,
        ws: &Workspace,
        store: Arc<Mutex<GraphStore>>,
        skills: &SkillRegistry,
        opts: &SoloRunOptions,
    ) -> anyhow::Result<SoloRunReport> {
        if self.execution_mode == ExecutionMode::Fast {
            return self.run_fast_mode(ws, store, opts).await;
        }

        let offline_only = opts.mode == RunMode::OfflineSolo;
        let assembler = PromptAssembler::new(&opts.prompts_dir);

        let mut active_run_id = opts.existing_run_id.clone();
        let mut rounds_executed = 0usize;
        let mut tasks_executed = 0usize;
        let mut confirmed_count = 0usize;
        let mut needs_verify_count = 0usize;
        let mut rejected_count = 0usize;
        let mut found_flags: Vec<String> = Vec::new();
        let mut round_prompt_tokens: Vec<usize> = Vec::new();
        let mut recalled_experience_ids: Vec<String> = Vec::new();

        for round in 1..=opts.max_rounds.max(1) {
            rounds_executed = round;

            let recalled_hints = if let Some(ref brain_path) = self.brain_db_path {
                if self.recall_top_k > 0 {
                    let extra_ctx = if let Some(ref run_id) = active_run_id {
                        let store_guard = store.lock().await;
                        store_guard
                            .list_confirmed_nodes(run_id)
                            .unwrap_or_default()
                            .into_iter()
                            .map(|n| n.title)
                            .collect::<Vec<_>>()
                    } else {
                        Vec::new()
                    };
                    match BrainStore::open(brain_path) {
                        Ok(brain) => match brain.recall_planner_hints(
                            &opts.target,
                            &opts.goal,
                            &extra_ctx,
                            self.recall_top_k,
                        ) {
                            Ok(recalled) => {
                                let mut hints = Vec::with_capacity(recalled.len());
                                for item in recalled {
                                    if !recalled_experience_ids.contains(&item.card.id) {
                                        recalled_experience_ids.push(item.card.id.clone());
                                    }
                                    hints.push(item.card.to_planner_memory_hint());
                                }
                                hints
                            }
                            Err(err) => {
                                tracing::warn!(error = %err, "second-brain recall failed; continuing without hints");
                                Vec::new()
                            }
                        },
                        Err(err) => {
                            tracing::warn!(error = %err, "failed to open brain.db for recall");
                            Vec::new()
                        }
                    }
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };

            let (stale_nodes, checkpoint) = if let Some(ref run_id) = active_run_id {
                let store_guard = store.lock().await;
                let stale = store_guard.list_stale_nodes(run_id).unwrap_or_default();
                let cp = store_guard.build_checkpoint(run_id).ok();
                (stale, cp)
            } else {
                (Vec::new(), None)
            };

            // Curated local skill recall over loaded registries (zero FTS5 dependency):
            // always retain all core/custom/hot-plugged skills + Top-16 matching CyberStrike skills.
            let recalled_skills_storage: Option<SkillRegistry> = if skills.len() > 24 {
                let query_lower = format!("{} {}", opts.target, opts.goal).to_ascii_lowercase();
                let tokens: Vec<&str> = query_lower
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                    .filter(|t| t.len() >= 2)
                    .collect();
                let mut always_include: Vec<handler_core::SkillIndexEntry> = Vec::new();
                let mut cyber_scored: Vec<(usize, handler_core::SkillIndexEntry)> = Vec::new();
                for s in skills.list() {
                    if offline_only && !s.meta.offline_ready {
                        continue;
                    }
                    let path_str = s.skill_md_path.to_string_lossy().to_ascii_lowercase();
                    if !path_str.contains("cyberstrike") {
                        always_include.push(s.clone());
                    } else {
                        let hay = format!(
                            "{} {} {} {}",
                            s.meta.name,
                            s.meta.category,
                            s.meta.summary,
                            s.meta.triggers.join(" ")
                        )
                        .to_ascii_lowercase();
                        let score = tokens
                            .iter()
                            .filter(|tok| hay.contains(**tok))
                            .count()
                            + if s.meta.category.eq_ignore_ascii_case("web")
                                || s.meta.category.eq_ignore_ascii_case("recon")
                            {
                                1
                            } else {
                                0
                            };
                        cyber_scored.push((score, s.clone()));
                    }
                }
                cyber_scored
                    .sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.meta.name.cmp(&b.1.meta.name)));
                always_include.extend(cyber_scored.into_iter().take(16).map(|(_, e)| e));
                if always_include.is_empty() {
                    None
                } else {
                    Some(SkillRegistry::from_entries(always_include))
                }
            } else {
                None
            };
            let active_skill_registry = recalled_skills_storage.as_ref().unwrap_or(skills);

            let planner = Planner::new(self.client.clone(), assembler.clone(), offline_only)
                .with_recalled_memories(recalled_hints)
                .with_stale_nodes(stale_nodes)
                .with_checkpoint(checkpoint);

            let planned = {
                let store_guard = store.lock().await;
                planner
                    .plan_into_graph(
                        &store_guard,
                        active_skill_registry,
                        active_run_id.as_deref(),
                        &opts.target,
                        &opts.goal,
                        opts.mode,
                        opts.tier,
                    )
                    .await?
            };

            let run_id = planned.run_id.clone();
            active_run_id = Some(run_id.clone());
            round_prompt_tokens.push(planned.estimated_prompt_tokens);

            tracing::info!(
                round,
                run_id = %run_id,
                tasks = planned.plan.tasks.len(),
                prompt_tokens = planned.estimated_prompt_tokens,
                "solo loop planned round"
            );

            for (task_idx, (task, task_node_id)) in planned
                .plan
                .tasks
                .iter()
                .zip(planned.created_task_ids.iter())
                .enumerate()
            {
                tasks_executed += 1;
                let action_id = format!("r{:02}_t{:02}", round, task_idx + 1);

                // Stage 1: Mount L1 skill(s) strictly within lexical scope, track missing skills, then unload.
                let operator_action = {
                    if let Some(ref skill_name) = task.skill_name {
                        if active_skill_registry.get_index(skill_name).is_none()
                            && skills.get_index(skill_name).is_none()
                        {
                            let store_guard = store.lock().await;
                            let _ = store_guard.record_missing_skill(skill_name, &run_id);
                        }
                    }
                    let mut active_skills =
                        load_active_skills(active_skill_registry, task, opts.max_active_skills);
                    if active_skills.is_empty() && !std::ptr::eq(active_skill_registry, skills) {
                        active_skills = load_active_skills(skills, task, opts.max_active_skills);
                    }
                    if opts.direct_exec {
                        derive_action_from_task(task, &self.hub)
                    } else {
                        let confirmed_nodes = {
                            let store_guard = store.lock().await;
                            store_guard.list_confirmed_nodes(&run_id)?
                        };
                        self.resolve_operator_action(
                            &assembler,
                            task,
                            &active_skills,
                            &confirmed_nodes,
                            opts,
                        )
                        .await
                    }
                };

                // Stage 2: Execute via Multi-MCP Hub or ShellBackend (Linux Bash / WSL2 Kali).
                let exec_outcome = match self
                    .execute_action(&operator_action, ws, &run_id, &action_id, opts)
                    .await
                {
                    Ok(outcome) => outcome,
                    Err(err) => {
                        tracing::warn!(
                            action_id = %action_id,
                            error = %err,
                            "action execution failed; recording error evidence instead of aborting run"
                        );
                        let msg = format!("Action execution error: {err}");
                        ExecOutcome {
                            channel: "error".to_string(),
                            command_label: operator_action
                                .mcp_tool
                                .clone()
                                .or_else(|| operator_action.command.clone())
                                .unwrap_or_else(|| task.command_or_tool.clone()),
                            exit_code: Some(1),
                            timed_out: false,
                            inline_preview: msg.clone(),
                            raw_for_disk: msg,
                            artifact_path: None,
                        }
                    }
                };

                // Guarantee an on-disk evidence file exists even for <= 4KB outputs (DoD #4).
                let evidence_path = match exec_outcome.artifact_path {
                    Some(path) => path,
                    None => {
                        let run_art_dir = ws.run_artifacts_dir(&run_id);
                        fs::create_dir_all(&run_art_dir)?;
                        let log_path = run_art_dir.join(format!("{action_id}.log"));
                        let body = if exec_outcome.raw_for_disk.is_empty() {
                            "(empty output)\n"
                        } else {
                            exec_outcome.raw_for_disk.as_str()
                        };
                        fs::write(&log_path, body)?;
                        log_path
                    }
                };
                let evidence_path_str = evidence_path.display().to_string();

                // Stage 3: Record Action & Evidence nodes in SQLite.
                let (action_node_id, evid_node_id) = {
                    let store_guard = store.lock().await;

                    let action_node = GraphNode::new(
                        &run_id,
                        NodeType::Action,
                        format!("Action: {}", task.title),
                        format!("Executed `{}` via {}", exec_outcome.command_label, exec_outcome.channel),
                    )
                    .with_evidence_path(&evidence_path_str);
                    store_guard.insert_node(&action_node)?;
                    store_guard.insert_edge(&GraphEdge::new(
                        &run_id,
                        task_node_id,
                        &action_node.id,
                        EdgeRelation::Tests,
                    ))?;

                    let evid_node = GraphNode::new(
                        &run_id,
                        NodeType::Evidence,
                        format!("Evidence: {action_id}"),
                        truncate_preview(&exec_outcome.inline_preview, 240),
                    )
                    .with_evidence_path(&evidence_path_str);
                    store_guard.insert_node(&evid_node)?;
                    store_guard.insert_edge(&GraphEdge::new(
                        &run_id,
                        &action_node.id,
                        &evid_node.id,
                        EdgeRelation::Produces,
                    ))?;

                    (action_node.id, evid_node.id)
                };
                let _ = action_node_id;

                // Stage 4: Submit to DualCoreJudge (HardGate -> JEV arbiter on Ambiguous).
                let full_text = fs::read_to_string(&evidence_path)
                    .unwrap_or_else(|_| exec_outcome.inline_preview.clone());
                let parsed_http_diff = serde_json::from_str::<HttpDiffEvidence>(&full_text).ok();

                let judge_req = JudgeRequest {
                    hypothesis: task.hypothesis.clone(),
                    success_criteria: task.success_criteria.clone(),
                    evidence_path: evidence_path_str.clone(),
                    http_diff: parsed_http_diff,
                    command_evidence: Some(CommandEvidence {
                        command: exec_outcome.command_label.clone(),
                        exit_code: exec_outcome.exit_code,
                        timed_out: exec_outcome.timed_out,
                        output_preview: full_text.clone(),
                        expected_regex: operator_action.expected_regex.clone(),
                    }),
                };

                let verdict = match self.judge.evaluate(judge_req).await {
                    Ok(v) => v,
                    Err(err) => {
                        tracing::warn!(error = %err, "JEV arbiter failed; downgrading finding to needs_verify");
                        Verdict::NeedsVerify {
                            confidence: 0.5,
                            next_probe_hint: format!(
                                "JEV arbiter error ({err}); verify manually or retry"
                            ),
                        }
                    }
                };

                // Scan every real command/tool evidence immediately so valid flags are surfaced even if Judge is ambiguous
                for mat in flag_regex().find_iter(&full_text) {
                    let flag = mat.as_str().to_string();
                    if !found_flags.contains(&flag) {
                        println!("CAPTURED_FLAG: {flag}");
                        found_flags.push(flag);
                    }
                }

                match &verdict {
                    Verdict::Confirmed { .. } => {
                        confirmed_count += 1;
                    }
                    Verdict::NeedsVerify { .. } => needs_verify_count += 1,
                    Verdict::Rejected { .. } => rejected_count += 1,
                }

                // Stage 5: Persist Verdict node & JudgedBy edge into SQLite.
                {
                    let store_guard = store.lock().await;
                    let verdict_node = GraphNode::new(
                        &run_id,
                        NodeType::Verdict,
                        format!("Verdict ({}): {}", verdict.status().as_str(), task.title),
                        verdict_summary(&verdict),
                    )
                    .with_verdict(&verdict);
                    store_guard.insert_node(&verdict_node)?;
                    store_guard.insert_edge(&GraphEdge::new(
                        &run_id,
                        &evid_node_id,
                        &verdict_node.id,
                        EdgeRelation::JudgedBy,
                    ))?;
                }
            }

            if opts.stop_on_flag && !found_flags.is_empty() {
                tracing::info!(
                    round,
                    flags = ?found_flags,
                    "confirmed flag captured; stopping solo loop early"
                );
                break;
            }
        }

        let run_id = active_run_id.ok_or_else(|| anyhow::anyhow!("solo loop did not create a run"))?;
        let mut graph = {
            let store_guard = store.lock().await;
            store_guard.update_run_status(&run_id, RunStatus::Completed)?;
            store_guard.load_graph(&run_id)?
        };
        let mut distilled_card_ids: Vec<String> = Vec::new();
        if let Some(ref brain_path) = self.brain_db_path {
            if self.auto_distill {
                match BrainStore::open(brain_path) {
                    Ok(brain) => {
                        match PostMortemDistiller::distill_graph_deterministic(
                            &brain,
                            &graph,
                            &ws.root().display().to_string(),
                        ) {
                            Ok(summary) => {
                                if !summary.cards_distilled.is_empty() {
                                    let store_guard = store.lock().await;
                                    let _ = PostMortemDistiller::record_lesson_nodes(
                                        &store_guard,
                                        &run_id,
                                        &summary.cards_distilled,
                                    );
                                    if let Ok(updated_graph) = store_guard.load_graph(&run_id) {
                                        graph = updated_graph;
                                    }
                                    distilled_card_ids = summary
                                        .cards_distilled
                                        .into_iter()
                                        .map(|c| c.id)
                                        .collect();
                                }
                            }
                            Err(err) => {
                                tracing::warn!(error = %err, "post-mortem brain distillation failed");
                            }
                        }
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "failed to open brain.db for auto-distill");
                    }
                }
            }
        }
        let reports = write_all_reports(&graph, &ws.reports_dir())?;

        Ok(SoloRunReport {
            run_id,
            rounds_executed,
            tasks_executed,
            confirmed_count,
            needs_verify_count,
            rejected_count,
            found_flags,
            round_prompt_tokens,
            mermaid_path: reports.mermaid_path,
            json_path: reports.json_path,
            writeup_path: reports.writeup_path,
            recalled_experience_ids,
            distilled_card_ids,
        })
    }

    /// Fast (`快速`) mode: zero-tool, zero-sandbox direct answer persisted as a clean completed run.
    async fn run_fast_mode(
        &self,
        ws: &Workspace,
        store: Arc<Mutex<GraphStore>>,
        opts: &SoloRunOptions,
    ) -> anyhow::Result<SoloRunReport> {
        let run_id = match opts.existing_run_id.as_deref() {
            Some(id) => id.to_string(),
            None => {
                let rec = RunRecord::new(
                    &opts.target,
                    &opts.goal,
                    opts.mode,
                    format!("{}:fast", self.client.model_name()),
                );
                let id = rec.id.clone();
                store.lock().await.create_run(&rec)?;
                id
            }
        };

        let answer = execute_fast_completion(
            &self.client,
            None,
            &format!("Target: {}\nGoal: {}", opts.target, opts.goal),
            self.reasoning_effort,
        )
        .await?;

        let run_art_dir = ws.run_artifacts_dir(&run_id);
        fs::create_dir_all(&run_art_dir)?;
        let ans_path = run_art_dir.join("fast_reply.md");
        fs::write(&ans_path, &answer)?;

        let graph = {
            let store_guard = store.lock().await;
            let note = GraphNode::new(
                &run_id,
                NodeType::Lesson,
                "Fast Direct Answer (No Tools)",
                truncate_preview(&answer, 400),
            )
            .with_evidence_path(ans_path.display().to_string());
            store_guard.insert_node(&note)?;
            store_guard.update_run_status(&run_id, RunStatus::Completed)?;
            store_guard.load_graph(&run_id)?
        };
        let reports = write_all_reports(&graph, &ws.reports_dir())?;

        Ok(SoloRunReport {
            run_id,
            rounds_executed: 1,
            tasks_executed: 1,
            confirmed_count: 0,
            needs_verify_count: 0,
            rejected_count: 0,
            found_flags: Vec::new(),
            round_prompt_tokens: vec![0],
            mermaid_path: reports.mermaid_path,
            json_path: reports.json_path,
            writeup_path: reports.writeup_path,
            recalled_experience_ids: Vec::new(),
            distilled_card_ids: Vec::new(),
        })
    }

    async fn resolve_operator_action(
        &self,
        assembler: &PromptAssembler,
        task: &MicroTask,
        active_skills: &[LoadedSkill],
        confirmed_nodes: &[GraphNode],
        opts: &SoloRunOptions,
    ) -> OperatorAction {
        let out_budget = self.client.max_output_tokens();
        let Ok(mut assembled) = assembler.assemble_operator_prompt(
            task,
            active_skills,
            opts.max_active_skills,
            confirmed_nodes,
            opts.tier,
            self.client.max_ctx(),
            out_budget,
        ) else {
            return derive_action_from_task(task, &self.hub);
        };

        let linked_mcp_tools: Vec<&str> = active_skills
            .iter()
            .flat_map(|s| s.entry.meta.required_mcp_tools.iter().map(String::as_str))
            .collect();

        let tools_summary = self
            .hub
            .list_tools()
            .into_iter()
            .map(|t| {
                let schema_str = serde_json::to_string(&t.input_schema)
                    .unwrap_or_else(|_| "{}".to_string());
                let linked_tag = if linked_mcp_tools.contains(&t.qualified_name.as_str()) {
                    " [Skill 联动推荐]"
                } else {
                    ""
                };
                format!(
                    "- {}{}: {} | inputSchema: {}",
                    t.qualified_name, linked_tag, t.description, schema_str
                )
            })
            .collect::<Vec<_>>()
            .join("\n");

        let schema_note = format!(
            "\n\n## 可用 MCP 工具\n{}\n\n请严格输出以下 JSON（不加 Markdown 围栏）：\n{{\"action_kind\":\"bash\"|\"mcp\",\"command\":\"shell 命令或 null\",\"mcp_tool\":\"server:tool 或 null\",\"mcp_args\":{{}},\"expected_regex\":\"可选正则或 null\"}}",
            if tools_summary.is_empty() { "(none)" } else { &tools_summary }
        );
        if let Some(last_user) = assembled.messages.last_mut() {
            last_user.content.push_str(&schema_note);
        }

        let req = ChatCompletionRequest {
            model: self.client.model_name().to_string(),
            messages: assembled.messages,
            temperature: Some(0.1),
            max_tokens: Some(out_budget as u32),
            response_format: None,
        };

        match self.client.chat(&req).await {
            Ok(resp) => {
                if let Some(raw) = resp.first_content() {
                    if let Ok(parsed) = parse_json_lenient::<OperatorAction>(raw) {
                        return parsed;
                    }
                }
                derive_action_from_task(task, &self.hub)
            }
            Err(err) => {
                tracing::warn!(error = %err, "operator LLM call failed; falling back to task command_or_tool");
                derive_action_from_task(task, &self.hub)
            }
        }
    }

    async fn execute_action(
        &self,
        action: &OperatorAction,
        ws: &Workspace,
        run_id: &str,
        action_id: &str,
        opts: &SoloRunOptions,
    ) -> anyhow::Result<ExecOutcome> {
        if action.action_kind == "mcp" {
            if let Some(ref tool_name) = action.mcp_tool {
                if self.hub.get_tool(tool_name).is_some() {
                    let out = self
                        .hub
                        .call_tool(
                            tool_name,
                            action.mcp_args.clone(),
                            run_id,
                            action_id,
                            &ws.artifacts_dir(),
                            opts.max_inline_bytes,
                        )
                        .await?;
                    return Ok(ExecOutcome {
                        channel: "mcp".to_string(),
                        command_label: format!("{tool_name} {}", action.mcp_args),
                        exit_code: Some(if out.is_error { 1 } else { 0 }),
                        timed_out: false,
                        inline_preview: out.inline_text.clone(),
                        raw_for_disk: out.inline_text,
                        artifact_path: out.artifact_path,
                    });
                }
            }
        }

        let cmd = action
            .command
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "echo NO_COMMAND_PROVIDED".to_string());

        let out = self
            .backend
            .execute(&ExecutionRequest {
                run_id: run_id.to_string(),
                action_id: action_id.to_string(),
                command: cmd.clone(),
                scratch_dir: ws.scratch_dir(),
                artifacts_dir: ws.artifacts_dir(),
                timeout_secs: opts.timeout_secs,
                max_inline_bytes: opts.max_inline_bytes,
            })
            .await?;

        Ok(ExecOutcome {
            channel: out.backend,
            command_label: cmd,
            exit_code: out.exit_code,
            timed_out: out.timed_out,
            inline_preview: out.inline_stdout_stderr.clone(),
            raw_for_disk: out.inline_stdout_stderr,
            artifact_path: out.artifact_path,
        })
    }
}

struct ExecOutcome {
    channel: String,
    command_label: String,
    exit_code: Option<i32>,
    timed_out: bool,
    inline_preview: String,
    raw_for_disk: String,
    artifact_path: Option<PathBuf>,
}

fn load_active_skills(
    registry: &SkillRegistry,
    task: &MicroTask,
    max_active_skills: usize,
) -> Vec<LoadedSkill> {
    if max_active_skills == 0 {
        return Vec::new();
    }
    let mut loaded = Vec::new();
    if let Some(ref skill_name) = task.skill_name {
        if let Ok(skill) = registry.load_body(skill_name) {
            loaded.push(skill);
        }
    }
    loaded.truncate(max_active_skills);
    loaded
}

fn derive_action_from_task(task: &MicroTask, hub: &McpHub) -> OperatorAction {
    if task.probe_kind == ProbeKind::Mcp {
        let trimmed = task.command_or_tool.trim();
        let (tool_name, args) = match trimmed.split_once(char::is_whitespace) {
            Some((name, rest)) => {
                let parsed = serde_json::from_str::<Value>(rest.trim()).unwrap_or_else(|_| json!({}));
                (name.trim(), parsed)
            }
            None => (trimmed, json!({})),
        };
        if hub.get_tool(tool_name).is_some() {
            return OperatorAction {
                action_kind: "mcp".to_string(),
                command: None,
                mcp_tool: Some(tool_name.to_string()),
                mcp_args: args,
                expected_regex: None,
            };
        }
    }

    OperatorAction {
        action_kind: "bash".to_string(),
        command: Some(task.command_or_tool.clone()),
        mcp_tool: None,
        mcp_args: json!({}),
        expected_regex: None,
    }
}

fn verdict_summary(verdict: &Verdict) -> String {
    match verdict {
        Verdict::Confirmed {
            summary,
            evidence_path,
            ..
        } => format!("{summary} (evidence: {evidence_path})"),
        Verdict::NeedsVerify {
            next_probe_hint, ..
        } => format!("Needs verification: {next_probe_hint}"),
        Verdict::Rejected { reason } => format!("Rejected: {reason}"),
    }
}

fn truncate_preview(raw: &str, max_chars: usize) -> String {
    let single_line = raw.replace(['\r', '\n'], " ");
    let mut chars = single_line.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}...")
    } else {
        collected
    }
}
