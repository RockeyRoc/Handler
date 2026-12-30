use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use dashmap::{DashMap, DashSet};
use handler_core::{
    CapabilityCheckpoint, EdgeRelation, GraphEdge, GraphNode, NodeType, RunRecord, RunStatus,
    Verdict, Workspace,
};
use handler_judge::{CommandEvidence, JudgeEngine, JudgeRequest};
use handler_runner::spill_if_needed;
use handler_store::GraphStore;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, Mutex, Semaphore};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::adapter::AgentAdapter;
use crate::error::{SwarmError, SwarmResult};
use crate::types::{ExecEnv, SwarmEvent, SwarmTask, VisitedSurfaceKey, WorkerHeartbeat};
use crate::watchdog::{WatchdogConfig, ZeroStrategyWatchdog};

/// Global thread-safe deduplication cache shared across Speculative Fan-Out branches.
#[derive(Debug, Default)]
pub struct VisitedSurfaceCache {
    seen: DashSet<VisitedSurfaceKey>,
}

impl VisitedSurfaceCache {
    pub fn new() -> Self {
        Self {
            seen: DashSet::new(),
        }
    }

    /// Returns `true` if the surface was newly inserted (should be explored),
    /// or `false` if another worker already claimed/visited it.
    pub fn try_claim(&self, method: &str, endpoint: &str, hypothesis: &str) -> bool {
        self.seen
            .insert(VisitedSurfaceKey::new(method, endpoint, hypothesis))
    }

    pub fn contains(&self, method: &str, endpoint: &str, hypothesis: &str) -> bool {
        self.seen
            .contains(&VisitedSurfaceKey::new(method, endpoint, hypothesis))
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}

/// Configuration for Master-Worker (`主从`) execution mode.
#[derive(Debug, Clone, Default)]
pub struct MasterWorkerConfig {
    /// Selected sub-agent adapter id/kind (`"follow"` / `None` uses the group's primary native/default worker).
    pub subagent: Option<String>,
    /// Optional structured capability checkpoint injected into each worker's `handoff_context`.
    pub checkpoint: Option<CapabilityCheckpoint>,
}

/// Configuration for `SwarmScheduler`.
#[derive(Debug, Clone)]
pub struct SwarmSchedulerConfig {
    pub max_concurrency: usize,
    pub max_inline_bytes: usize,
    pub watchdog: WatchdogConfig,
    /// When `true`, the first Confirmed verdict triggers `early_wrap_up` to stop redundant exploration branches.
    pub early_wrap_up_on_confirmed: bool,
}

impl Default for SwarmSchedulerConfig {
    fn default() -> Self {
        Self {
            max_concurrency: crate::orchestrator::MAX_SUBAGENT_CONCURRENCY,
            max_inline_bytes: 4096,
            watchdog: WatchdogConfig::default(),
            early_wrap_up_on_confirmed: false,
        }
    }
}

/// Per-task report produced by `SwarmScheduler::run_tasks`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmTaskReport {
    pub task_id: String,
    pub group_name: String,
    pub final_adapter: String,
    pub exec_env: ExecEnv,
    pub verdict: Verdict,
    pub evidence_path: PathBuf,
    pub restarts: u32,
    pub handoffs: u32,
    pub rate_limit_switches: u32,
    pub recovery_latencies_ms: Vec<u64>,
    pub handoff_files: Vec<PathBuf>,
}

/// Aggregated report across all concurrently executed Swarm tasks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmRunReport {
    pub run_id: String,
    pub tasks_total: usize,
    pub tasks_succeeded: usize,
    pub confirmed_count: usize,
    pub needs_verify_count: usize,
    pub rejected_count: usize,
    pub total_restarts: u32,
    pub total_handoffs: u32,
    pub total_rate_limit_switches: u32,
    pub task_results: Vec<SwarmTaskReport>,
}

/// Concurrent Agent-group scheduler writing all verified results into a shared SQLite `GraphStore`.
pub struct SwarmScheduler {
    groups: HashMap<String, Vec<Arc<dyn AgentAdapter>>>,
    judge: Arc<dyn JudgeEngine>,
    config: SwarmSchedulerConfig,
    event_tx: broadcast::Sender<SwarmEvent>,
    heartbeats: Arc<DashMap<String, WorkerHeartbeat>>,
    cancel: CancellationToken,
}

impl SwarmScheduler {
    pub fn new(
        groups: HashMap<String, Vec<Arc<dyn AgentAdapter>>>,
        judge: Arc<dyn JudgeEngine>,
        config: SwarmSchedulerConfig,
    ) -> Self {
        let (event_tx, _) = broadcast::channel(512);
        Self {
            groups,
            judge,
            config,
            event_tx,
            heartbeats: Arc::new(DashMap::new()),
            cancel: CancellationToken::new(),
        }
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<SwarmEvent> {
        self.event_tx.subscribe()
    }

    pub fn live_heartbeats(&self) -> Arc<DashMap<String, WorkerHeartbeat>> {
        Arc::clone(&self.heartbeats)
    }

    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    pub fn shutdown(&self) {
        self.cancel.cancel();
    }

    /// Concurrently dispatches `tasks` across expert routing groups and persists the DAG into `GraphStore`.
    pub async fn run_tasks(
        &self,
        ws: &Workspace,
        store: Arc<Mutex<GraphStore>>,
        run_record: RunRecord,
        tasks: Vec<SwarmTask>,
    ) -> SwarmResult<SwarmRunReport> {
        let run_id = run_record.id.clone();
        {
            let guard = store.lock().await;
            if guard.get_run(&run_id).is_err() {
                guard.create_run(&run_record)?;
            }
        }

        let semaphore = Arc::new(Semaphore::new(self.config.max_concurrency.max(1)));
        let wave_cancel = self.cancel.child_token();
        let early_wrap_up = self.config.early_wrap_up_on_confirmed;
        let mut join_set = JoinSet::new();
        let tasks_total = tasks.len();

        for task in tasks {
            let candidates = select_group_candidates(&self.groups, &task)?;
            let sem = Arc::clone(&semaphore);
            let store_ref = Arc::clone(&store);
            let judge_ref = Arc::clone(&self.judge);
            let event_tx = self.event_tx.clone();
            let heartbeats = Arc::clone(&self.heartbeats);
            let cancel = wave_cancel.child_token();
            let watchdog = ZeroStrategyWatchdog::new(self.config.watchdog.clone());
            let scratch_dir = ws.scratch_dir();
            let artifacts_dir = ws.artifacts_dir();
            let run_artifacts_dir = ws.run_artifacts_dir(&run_id);
            let max_inline_bytes = self.config.max_inline_bytes;

            join_set.spawn(async move {
                let _permit = sem
                    .acquire_owned()
                    .await
                    .map_err(|_| SwarmError::Cancelled)?;

                // 1. Insert Hypothesis + MicroTask nodes into shared SQLite graph.
                let task_node_id = {
                    let guard = store_ref.lock().await;
                    let hyp = GraphNode::new(
                        &task.run_id,
                        NodeType::Hypothesis,
                        format!("[{}] {}", task.group_name, task.title),
                        &task.hypothesis,
                    );
                    guard.insert_node(&hyp)?;
                    if let Some(ref parent_id) = task.parent_node_id {
                        guard.insert_edge(&GraphEdge::new(
                            &task.run_id,
                            parent_id,
                            &hyp.id,
                            EdgeRelation::BranchesTo,
                        ))?;
                    }

                    let micro = GraphNode::new(
                        &task.run_id,
                        NodeType::MicroTask,
                        &task.title,
                        &task.prompt,
                    );
                    guard.insert_node(&micro)?;
                    guard.insert_edge(&GraphEdge::new(
                        &task.run_id,
                        &hyp.id,
                        &micro.id,
                        EdgeRelation::Derives,
                    ))?;
                    micro.id
                };

                // 2. Execute under deterministic zero-strategy Watchdog supervision.
                let supervision_res = watchdog
                    .supervise_task(
                        task.clone(),
                        candidates,
                        &scratch_dir,
                        &artifacts_dir,
                        max_inline_bytes,
                        cancel,
                        &event_tx,
                        &heartbeats,
                    )
                    .await;

                let (
                    final_adapter,
                    exec_env,
                    raw_output,
                    exit_code,
                    timed_out,
                    restarts,
                    handoffs,
                    rate_limit_switches,
                    recovery_latencies_ms,
                    handoff_files,
                ) = match supervision_res {
                    Ok(sup) => (
                        sup.final_adapter,
                        sup.outcome.exec_env,
                        sup.outcome.output_text,
                        sup.outcome.exit_code,
                        sup.outcome.timed_out,
                        sup.restarts,
                        sup.handoffs,
                        sup.rate_limit_switches,
                        sup.recovery_latencies_ms,
                        sup.handoff_files,
                    ),
                    Err(SwarmError::Cancelled) => return Err(SwarmError::Cancelled),
                    Err(err) => {
                        let msg = format!("Swarm worker failed after supervision: {err}");
                        (
                            "supervisor".to_string(),
                            ExecEnv::Host,
                            msg,
                            Some(1),
                            false,
                            0,
                            0,
                            0,
                            Vec::new(),
                            Vec::new(),
                        )
                    }
                };

                // 3. Persist full raw output (>4KB spill + guaranteed evidence_path file).
                let safe_name = sanitize_filename(&task.task_id);
                let spill = spill_if_needed(
                    &raw_output,
                    max_inline_bytes,
                    &run_artifacts_dir,
                    &format!("{safe_name}.log"),
                )?;
                let evidence_path = match spill.full_output_path {
                    Some(p) => p,
                    None => {
                        fs::create_dir_all(&run_artifacts_dir)?;
                        let p = run_artifacts_dir.join(format!("{safe_name}.log"));
                        let disk_body = if raw_output.is_empty() {
                            "(empty output)\n"
                        } else {
                            raw_output.as_str()
                        };
                        fs::write(&p, disk_body)?;
                        p
                    }
                };
                let evidence_path_str = evidence_path.display().to_string();

                // 4. Insert Action & Evidence nodes.
                let evid_node_id = {
                    let guard = store_ref.lock().await;
                    let action_node = GraphNode::new(
                        &task.run_id,
                        NodeType::Action,
                        format!("Action ({}): {}", final_adapter, task.title),
                        format!("Executed via {} ({})", exec_env.as_str(), final_adapter),
                    )
                    .with_evidence_path(&evidence_path_str);
                    guard.insert_node(&action_node)?;
                    guard.insert_edge(&GraphEdge::new(
                        &task.run_id,
                        &task_node_id,
                        &action_node.id,
                        EdgeRelation::Tests,
                    ))?;

                    let evid_node = GraphNode::new(
                        &task.run_id,
                        NodeType::Evidence,
                        format!("Evidence: {}", task.task_id),
                        truncate_preview(&spill.inline_output, 240),
                    )
                    .with_evidence_path(&evidence_path_str);
                    guard.insert_node(&evid_node)?;
                    guard.insert_edge(&GraphEdge::new(
                        &task.run_id,
                        &action_node.id,
                        &evid_node.id,
                        EdgeRelation::Produces,
                    ))?;
                    evid_node.id
                };

                // 5. Evaluate via JudgeEngine (Zero-Schrödinger gate).
                let judge_req = JudgeRequest {
                    hypothesis: task.hypothesis.clone(),
                    success_criteria: task.success_criteria.clone(),
                    evidence_path: evidence_path_str.clone(),
                    http_diff: None,
                    command_evidence: Some(CommandEvidence {
                        command: format!("swarm:{}:{}", task.group_name, final_adapter),
                        exit_code,
                        timed_out,
                        output_preview: raw_output,
                        expected_regex: task.expected_regex.clone(),
                    }),
                };
                let verdict = match judge_ref.evaluate(judge_req).await {
                    Ok(v) => v,
                    Err(err) => Verdict::NeedsVerify {
                        confidence: 0.45,
                        next_probe_hint: format!(
                            "Judge error ({err}); verify artifact at {evidence_path_str}"
                        ),
                    },
                };

                // 6. Persist Verdict node & JudgedBy edge.
                {
                    let guard = store_ref.lock().await;
                    let verdict_node = GraphNode::new(
                        &task.run_id,
                        NodeType::Verdict,
                        format!("Verdict ({}): {}", verdict.status().as_str(), task.title),
                        verdict_summary(&verdict),
                    )
                    .with_verdict(&verdict);
                    guard.insert_node(&verdict_node)?;
                    guard.insert_edge(&GraphEdge::new(
                        &task.run_id,
                        &evid_node_id,
                        &verdict_node.id,
                        EdgeRelation::JudgedBy,
                    ))?;
                }

                let _ = event_tx.send(SwarmEvent::TaskJudged {
                    task_id: task.task_id.clone(),
                    run_id: task.run_id.clone(),
                    verdict: verdict.clone(),
                    evidence_path: evidence_path_str,
                });

                Ok::<SwarmTaskReport, SwarmError>(SwarmTaskReport {
                    task_id: task.task_id,
                    group_name: task.group_name,
                    final_adapter,
                    exec_env,
                    verdict,
                    evidence_path,
                    restarts,
                    handoffs,
                    rate_limit_switches,
                    recovery_latencies_ms,
                    handoff_files,
                })
            });
        }

        let mut task_results = Vec::with_capacity(tasks_total);
        let mut any_cancelled = false;
        let mut early_stopped = false;
        while let Some(joined) = join_set.join_next().await {
            match joined {
                Ok(Ok(report)) => {
                    if early_wrap_up && !early_stopped && report.verdict.is_confirmed() {
                        early_stopped = true;
                        let _ = self.event_tx.send(SwarmEvent::EarlyWrapUpBroadcast {
                            run_id: run_id.clone(),
                            winning_worker_id: report.task_id.clone(),
                            reason: "首胜早停：已有分支获得 JEV Confirmed 结论，通知其余冗余分支收尾".to_string(),
                        });
                        wave_cancel.cancel();
                    }
                    task_results.push(report);
                }
                Ok(Err(SwarmError::Cancelled)) => {
                    if !early_stopped {
                        any_cancelled = true;
                    }
                }
                Ok(Err(err)) => return Err(err),
                Err(join_err) => {
                    return Err(SwarmError::WorkerCrashed {
                        worker_id: "scheduler_task".to_string(),
                        exit_code: None,
                        partial_output: join_err.to_string(),
                    });
                }
            }
        }

        {
            let guard = store.lock().await;
            let status = if any_cancelled || self.cancel.is_cancelled() {
                RunStatus::Aborted
            } else {
                RunStatus::Completed
            };
            guard.update_run_status(&run_id, status)?;
        }

        let confirmed_count = task_results.iter().filter(|r| r.verdict.is_confirmed()).count();
        let needs_verify_count = task_results
            .iter()
            .filter(|r| matches!(r.verdict, Verdict::NeedsVerify { .. }))
            .count();
        let rejected_count = task_results
            .iter()
            .filter(|r| matches!(r.verdict, Verdict::Rejected { .. }))
            .count();
        let total_restarts = task_results.iter().map(|r| r.restarts).sum();
        let total_handoffs = task_results.iter().map(|r| r.handoffs).sum();
        let total_rate_limit_switches = task_results.iter().map(|r| r.rate_limit_switches).sum();

        Ok(SwarmRunReport {
            run_id,
            tasks_total,
            tasks_succeeded: task_results.len(),
            confirmed_count,
            needs_verify_count,
            rejected_count,
            total_restarts,
            total_handoffs,
            total_rate_limit_switches,
            task_results,
        })
    }

    /// Executes Master-Worker (`主从`) mode: injects `CapabilityCheckpoint` context into tasks,
    /// routes to the chosen sub-agent (or `"follow"`), and records a `NodeType::Capability` node
    /// when a confirmed task establishes a reusable access/finding.
    pub async fn run_master_worker(
        &self,
        ws: &Workspace,
        store: Arc<Mutex<GraphStore>>,
        run_record: RunRecord,
        mut tasks: Vec<SwarmTask>,
        mw_cfg: MasterWorkerConfig,
    ) -> SwarmResult<SwarmRunReport> {
        let checkpoint_md = mw_cfg
            .checkpoint
            .as_ref()
            .map(CapabilityCheckpoint::render_handoff_markdown);
        let subagent_pref = mw_cfg
            .subagent
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("follow"))
            .map(ToString::to_string);

        for task in &mut tasks {
            if let Some(ref md) = checkpoint_md {
                let merged = match task.handoff_context {
                    Some(ref existing) if !existing.trim().is_empty() => {
                        format!("{existing}\n\n{md}")
                    }
                    _ => md.clone(),
                };
                task.handoff_context = Some(merged);
            }
            if let Some(ref sub) = subagent_pref {
                if task.specialty.is_none() {
                    task.specialty = Some(sub.clone());
                }
            }
        }

        let report = self.run_tasks(ws, Arc::clone(&store), run_record, tasks).await?;

        let confirmed_reports: Vec<&SwarmTaskReport> = report
            .task_results
            .iter()
            .filter(|r| r.verdict.is_confirmed())
            .collect();
        if !confirmed_reports.is_empty() {
            let guard = store.lock().await;
            for item in confirmed_reports {
                let cap_node = GraphNode::new(
                    &report.run_id,
                    NodeType::Capability,
                    format!("Capability via {}", item.final_adapter),
                    format!(
                        "Verified by {} ({}); evidence: {}",
                        item.final_adapter,
                        item.exec_env.as_str(),
                        item.evidence_path.display()
                    ),
                )
                .with_evidence_path(item.evidence_path.display().to_string());
                let _ = guard.insert_node(&cap_node);
            }
        }

        Ok(report)
    }
}

fn select_group_candidates(
    groups: &HashMap<String, Vec<Arc<dyn AgentAdapter>>>,
    task: &SwarmTask,
) -> SwarmResult<Vec<Arc<dyn AgentAdapter>>> {
    let list = groups
        .get(&task.group_name)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| SwarmError::AdapterNotFound(task.group_name.clone()))?;

    let mut ordered = list.clone();
    if let Some(ref spec) = task.specialty {
        let target = spec.trim().to_ascii_lowercase();
        ordered.sort_by_key(|a| {
            let matches = a.specialties().iter().any(|s| s.eq_ignore_ascii_case(&target));
            if matches { 0 } else { 1 }
        });
    }
    Ok(ordered)
}

fn sanitize_filename(raw: &str) -> String {
    let out: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        "task".to_string()
    } else {
        out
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
