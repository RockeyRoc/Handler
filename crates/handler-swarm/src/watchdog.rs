use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use handler_llm::estimate_tokens;
use tokio::sync::{broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::adapter::{AdapterExecContext, AgentAdapter};
use crate::error::{SwarmError, SwarmResult};
use crate::types::{
    now_epoch_ms, AgentTaskOutcome, HandoffSummary, SwarmEvent, SwarmTask, WorkerHeartbeat,
    WorkerLifecycleState, WorkerOutputChunk,
};

/// Configuration for the deterministic zero-token Watchdog (`sapper-v2` guardian model).
#[derive(Debug, Clone)]
pub struct WatchdogConfig {
    pub max_restarts: u32,
    pub restart_backoff_ms: u64,
    pub heartbeat_poll_ms: u64,
    pub stall_timeout_secs: u64,
    pub context_saturation_ratio: f32,
    pub max_handoffs: u32,
    pub max_rate_limit_switches: u32,
}

impl Default for WatchdogConfig {
    fn default() -> Self {
        Self {
            max_restarts: 3,
            restart_backoff_ms: 150,
            heartbeat_poll_ms: 120,
            stall_timeout_secs: 120,
            context_saturation_ratio: 0.85,
            max_handoffs: 2,
            max_rate_limit_switches: 3,
        }
    }
}

/// Final outcome and supervision telemetry returned by `ZeroStrategyWatchdog::supervise_task`.
#[derive(Debug, Clone)]
pub struct SupervisionReport {
    pub outcome: AgentTaskOutcome,
    pub restarts: u32,
    pub handoffs: u32,
    pub rate_limit_switches: u32,
    pub recovery_latencies_ms: Vec<u64>,
    pub handoff_files: Vec<std::path::PathBuf>,
    pub final_adapter: String,
}

/// Deterministic zero-token background guardian handling crash auto-restart, heartbeat stalls,
/// context-saturation handoffs, and 429 rate-limit member rotation.
#[derive(Debug, Clone)]
pub struct ZeroStrategyWatchdog {
    config: WatchdogConfig,
}

impl ZeroStrategyWatchdog {
    pub fn new(config: WatchdogConfig) -> Self {
        Self { config }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn supervise_task(
        &self,
        mut task: SwarmTask,
        candidates: Vec<Arc<dyn AgentAdapter>>,
        scratch_dir: &Path,
        artifacts_dir: &Path,
        max_inline_bytes: usize,
        parent_cancel: CancellationToken,
        event_tx: &broadcast::Sender<SwarmEvent>,
        live_heartbeats: &Arc<DashMap<String, WorkerHeartbeat>>,
    ) -> SwarmResult<SupervisionReport> {
        if candidates.is_empty() {
            return Err(SwarmError::AdapterNotFound(task.group_name.clone()));
        }

        let mut candidate_idx = 0usize;
        let mut restarts = 0u32;
        let mut handoffs = 0u32;
        let mut rate_limit_switches = 0u32;
        let mut attempt_seq = 0u32;
        let mut recovery_latencies_ms = Vec::new();
        let mut handoff_files = Vec::new();
        let mut pending_crash_instant: Option<Instant> = None;

        loop {
            if parent_cancel.is_cancelled() {
                return Err(SwarmError::Cancelled);
            }

            attempt_seq += 1;
            let adapter = Arc::clone(&candidates[candidate_idx]);
            let worker_id = format!("{}-w{attempt_seq}", task.task_id);
            let max_ctx = adapter.max_ctx();
            let now = now_epoch_ms();

            let initial_hb = WorkerHeartbeat {
                worker_id: worker_id.clone(),
                adapter: adapter.adapter_id().to_string(),
                exec_env: adapter.exec_env(),
                state: if restarts > 0 {
                    WorkerLifecycleState::Restarting { attempt: restarts }
                } else {
                    WorkerLifecycleState::Starting
                },
                pid: None,
                tmux_session: None,
                estimated_tokens: estimate_tokens(&task.prompt),
                max_ctx,
                restart_count: restarts,
                handoff_count: handoffs,
                last_output_at_ms: now,
                last_beat_at_ms: now,
            };
            live_heartbeats.insert(worker_id.clone(), initial_hb.clone());

            let (heartbeat_tx, mut heartbeat_rx) = watch::channel(initial_hb);
            let (output_tx, mut output_rx) = mpsc::channel::<WorkerOutputChunk>(256);
            let attempt_cancel = parent_cancel.child_token();

            let _ = event_tx.send(SwarmEvent::WorkerStarted {
                worker_id: worker_id.clone(),
                task_id: task.task_id.clone(),
                adapter: adapter.adapter_id().to_string(),
                exec_env: adapter.exec_env(),
            });

            if let Some(crash_t) = pending_crash_instant.take() {
                let rec_ms = crash_t.elapsed().as_millis() as u64;
                recovery_latencies_ms.push(rec_ms);
                let _ = event_tx.send(SwarmEvent::WorkerRestarted {
                    worker_id: worker_id.clone(),
                    task_id: task.task_id.clone(),
                    attempt: restarts,
                    recovery_ms: rec_ms,
                });
            }

            let exec_ctx = AdapterExecContext {
                worker_id: worker_id.clone(),
                task: task.clone(),
                scratch_dir: scratch_dir.to_path_buf(),
                artifacts_dir: artifacts_dir.to_path_buf(),
                max_inline_bytes,
                cancel: attempt_cancel.clone(),
                output_tx,
                heartbeat_tx,
                env_overrides: HashMap::new(),
            };

            let adapter_run = Arc::clone(&adapter);
            let mut worker_handle = tokio::spawn(async move { adapter_run.execute_task(exec_ctx).await });

            let mut collected_output = String::new();
            let mut last_output_ms = now_epoch_ms();
            let mut handoff_triggered = false;
            let mut stall_triggered = false;
            let mut tick =
                tokio::time::interval(Duration::from_millis(self.config.heartbeat_poll_ms.max(40)));

            let attempt_result = loop {
                tokio::select! {
                    _ = parent_cancel.cancelled() => {
                        attempt_cancel.cancel();
                        let _ = worker_handle.await;
                        live_heartbeats.entry(worker_id.clone()).and_modify(|hb| {
                            hb.state = WorkerLifecycleState::Cancelled;
                            hb.last_beat_at_ms = now_epoch_ms();
                        });
                        return Err(SwarmError::Cancelled);
                    }
                    changed = heartbeat_rx.changed() => {
                        if changed.is_ok() {
                            let hb = heartbeat_rx.borrow().clone();
                            if hb.last_output_at_ms > last_output_ms {
                                last_output_ms = hb.last_output_at_ms;
                            }
                            let saturated = is_context_saturated(
                                hb.estimated_tokens,
                                max_ctx,
                                self.config.context_saturation_ratio,
                            );
                            live_heartbeats.insert(worker_id.clone(), hb);
                            if saturated && !handoff_triggered && handoffs < self.config.max_handoffs {
                                handoff_triggered = true;
                                attempt_cancel.cancel();
                            }
                        }
                    }
                    maybe_chunk = output_rx.recv() => {
                        if let Some(chunk) = maybe_chunk {
                            last_output_ms = chunk.timestamp_ms;
                            collected_output.push_str(&chunk.text);
                            let _ = event_tx.send(SwarmEvent::WorkerOutput {
                                worker_id: worker_id.clone(),
                                task_id: task.task_id.clone(),
                                chunk: chunk.text,
                            });
                            let used_tokens = heartbeat_rx
                                .borrow()
                                .estimated_tokens
                                .max(estimate_tokens(&collected_output));
                            if is_context_saturated(
                                used_tokens,
                                max_ctx,
                                self.config.context_saturation_ratio,
                            ) && !handoff_triggered && handoffs < self.config.max_handoffs {
                                handoff_triggered = true;
                                attempt_cancel.cancel();
                            }
                        }
                    }
                    _ = tick.tick() => {
                        let mut hb = heartbeat_rx.borrow().clone();
                        hb.last_beat_at_ms = now_epoch_ms();
                        let used_tokens = hb.estimated_tokens.max(estimate_tokens(&collected_output));
                        hb.estimated_tokens = used_tokens;
                        live_heartbeats.insert(worker_id.clone(), hb.clone());

                        if is_context_saturated(
                            used_tokens,
                            max_ctx,
                            self.config.context_saturation_ratio,
                        ) && !handoff_triggered && handoffs < self.config.max_handoffs {
                            handoff_triggered = true;
                            attempt_cancel.cancel();
                        } else if self.config.stall_timeout_secs > 0
                            && !stall_triggered
                            && now_epoch_ms().saturating_sub(last_output_ms)
                                > self.config.stall_timeout_secs * 1000
                        {
                            stall_triggered = true;
                            attempt_cancel.cancel();
                        }
                    }
                    join_res = &mut worker_handle => {
                        match join_res {
                            Ok(res) => break res,
                            Err(join_err) => {
                                break Err(SwarmError::WorkerCrashed {
                                    worker_id: worker_id.clone(),
                                    exit_code: None,
                                    partial_output: format!("worker task panicked: {join_err}"),
                                });
                            }
                        }
                    }
                }
            };

            // Drain any remaining buffered output chunks so handoff/evidence captures full tail.
            while let Ok(chunk) = output_rx.try_recv() {
                collected_output.push_str(&chunk.text);
            }

            if handoff_triggered {
                handoffs += 1;
                let used_tokens = heartbeat_rx
                    .borrow()
                    .estimated_tokens
                    .max(estimate_tokens(&collected_output));
                let summary = HandoffSummary {
                    previous_worker_id: worker_id.clone(),
                    task_id: task.task_id.clone(),
                    reason: format!(
                        "Context saturation reached ({used_tokens}/{max_ctx} tokens >= {:.0}%)",
                        self.config.context_saturation_ratio * 100.0
                    ),
                    used_tokens,
                    max_ctx,
                    output_tail: tail_chars(&collected_output, 1500),
                    created_at_ms: now_epoch_ms(),
                };
                let handoff_path =
                    scratch_dir.join(format!("handoff_{}_{handoffs}.md", task.task_id));
                summary.write_to_file(&handoff_path)?;
                handoff_files.push(handoff_path.clone());
                task.handoff_context = Some(summary.to_markdown());

                live_heartbeats.entry(worker_id.clone()).and_modify(|hb| {
                    hb.state = WorkerLifecycleState::HandingOff;
                    hb.handoff_count = handoffs;
                });

                let _ = event_tx.send(SwarmEvent::WorkerHandoffTriggered {
                    worker_id: worker_id.clone(),
                    task_id: task.task_id.clone(),
                    used_tokens,
                    max_ctx,
                    handoff_path: handoff_path.display().to_string(),
                });
                continue;
            }

            match attempt_result {
                Ok(outcome) => {
                    if outcome.rate_limited {
                        live_heartbeats.entry(worker_id.clone()).and_modify(|hb| {
                            hb.state = WorkerLifecycleState::RateLimited;
                        });
                        if candidates.len() > 1
                            && rate_limit_switches < self.config.max_rate_limit_switches
                        {
                            let prev_id = adapter.adapter_id().to_string();
                            candidate_idx = (candidate_idx + 1) % candidates.len();
                            rate_limit_switches += 1;
                            let next_id = candidates[candidate_idx].adapter_id().to_string();
                            let _ = event_tx.send(SwarmEvent::WorkerRateLimited {
                                worker_id: worker_id.clone(),
                                task_id: task.task_id.clone(),
                                from_adapter: prev_id,
                                to_adapter: next_id,
                            });
                            continue;
                        }
                    }

                    live_heartbeats.entry(worker_id.clone()).and_modify(|hb| {
                        hb.state = WorkerLifecycleState::Completed;
                        hb.last_beat_at_ms = now_epoch_ms();
                    });

                    return Ok(SupervisionReport {
                        final_adapter: outcome.adapter.clone(),
                        outcome,
                        restarts,
                        handoffs,
                        rate_limit_switches,
                        recovery_latencies_ms,
                        handoff_files,
                    });
                }
                Err(SwarmError::Cancelled) if !stall_triggered => {
                    return Err(SwarmError::Cancelled);
                }
                Err(err) => {
                    let reason = if stall_triggered {
                        format!(
                            "worker stalled without output for >{}s",
                            self.config.stall_timeout_secs
                        )
                    } else {
                        err.to_string()
                    };

                    live_heartbeats.entry(worker_id.clone()).and_modify(|hb| {
                        hb.state = WorkerLifecycleState::Failed {
                            reason: reason.clone(),
                        };
                        hb.last_beat_at_ms = now_epoch_ms();
                    });

                    let _ = event_tx.send(SwarmEvent::WorkerCrashed {
                        worker_id: worker_id.clone(),
                        task_id: task.task_id.clone(),
                        reason: reason.clone(),
                    });

                    if restarts < self.config.max_restarts {
                        pending_crash_instant = Some(Instant::now());
                        restarts += 1;

                        let used_tokens = estimate_tokens(&collected_output);
                        let summary = HandoffSummary {
                            previous_worker_id: worker_id.clone(),
                            task_id: task.task_id.clone(),
                            reason: format!("Crash recovery #{restarts}: {reason}"),
                            used_tokens,
                            max_ctx,
                            output_tail: tail_chars(&collected_output, 1500),
                            created_at_ms: now_epoch_ms(),
                        };
                        let handoff_path = scratch_dir
                            .join(format!("handoff_{}_crash_{restarts}.md", task.task_id));
                        summary.write_to_file(&handoff_path)?;
                        handoff_files.push(handoff_path);
                        task.handoff_context = Some(summary.to_markdown());

                        let backoff = Duration::from_millis(self.config.restart_backoff_ms);
                        tokio::select! {
                            _ = parent_cancel.cancelled() => return Err(SwarmError::Cancelled),
                            _ = tokio::time::sleep(backoff) => {}
                        }
                        continue;
                    }

                    return Err(err);
                }
            }
        }
    }
}

fn is_context_saturated(used_tokens: usize, max_ctx: usize, ratio: f32) -> bool {
    if max_ctx == 0 {
        return false;
    }
    (used_tokens as f32 / max_ctx as f32) >= ratio
}

fn tail_chars(raw: &str, max_chars: usize) -> String {
    let total = raw.chars().count();
    if total <= max_chars {
        return raw.to_string();
    }
    raw.chars().skip(total - max_chars).collect()
}
