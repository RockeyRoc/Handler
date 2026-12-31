use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use handler_brain::{
    ExperienceCard, ExportedSkillResult, IndexedSkillRecord, RecalledExperience, SkillLibraryState,
    SkillOptProposal, SkillSearchResult, SkillSyncReport, SyncPackSummary,
};
use handler_collab::{NodeClaimLock, RoomHostInfo, TeamRoomStatus};
use handler_core::{
    CapabilityCheckpoint, ChatMessageRecord, GraphNode, LoadedSkill, McpServerConfig, ResearchGraph,
    RunContextUsage, RunMode, RunRecord, SkillIndexEntry,
};
use handler_gateway::{GroupTelemetry, PortProbeResult};
use handler_llm::PreflightReport;
use handler_runner::{SecurityToolSpec, SecurityToolStatus};
use handler_store::MissingSkillRecord;
use handler_swarm::{SwarmEvent, TaskStreamEvent};
use tauri::{AppHandle, Emitter, State, WebviewWindow};

use crate::state::{
    AboutInfoDto, AgentDispatchResultDto, BranchHypothesisRequest, BranchHypothesisResponse,
    CompactRunResultDto, ConfigureAgentGatewayRequest, CreateCustomSkillRequest,
    DesktopBootstrapState, DesktopState, DistillRunResultDto, EvidencePreviewDto, ExportWriteupDto,
    ExternalAgentStatusDto, FetchProviderModelsResult, GatewayStatusDto, GeneralSettingsDto,
    HostDirEntryDto, JevConfigDto, JudgeChainItemDto, JudgeConnectivityResultDto,
    LaunchTaskRequest, LaunchTaskResultDto, McpProbeResultDto, OnlineSkillCandidateDto, OverrideVerdictRequest, PrivacyConfigDto,
    PrivacyPreviewDto, ProjectMetaDto, ProviderSummaryDto, ReviseNodeRequest, ReviseNodeResultDto,
    RunObservabilityDto, SecretAssetDto, UpdateCheckResultDto, UpdateJevConfigRequest,
    UpdateSessionModelStateRequest, UpdateSkillLibraryConfigRequest,
    UpdaterSettingsDto, UpsertCustomExternalAgentRequest, UpsertJudgeEntryRequest,
    UpsertProviderRequest, UpsertRoutingGroupRequest, WorkspaceFileDto, WorkspaceSummaryDto,
};

fn err_str(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
pub async fn get_bootstrap_state(
    state: State<'_, DesktopState>,
) -> Result<DesktopBootstrapState, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.bootstrap_state())
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn list_workspaces(
    state: State<'_, DesktopState>,
) -> Result<Vec<WorkspaceSummaryDto>, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.list_workspaces())
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn create_workspace(
    state: State<'_, DesktopState>,
    slug: String,
    display_name: Option<String>,
    source_dir: Option<String>,
    default_host: Option<String>,
    project_mode: Option<String>,
) -> Result<WorkspaceSummaryDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .create_workspace_with_options(
                &slug,
                display_name,
                source_dir,
                default_host,
                project_mode,
            )
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn rename_workspace(
    state: State<'_, DesktopState>,
    workspace_path: String,
    display_name: String,
) -> Result<WorkspaceSummaryDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<WorkspaceSummaryDto, String> {
    state
        .rename_workspace(&PathBuf::from(workspace_path), &display_name)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn update_workspace_basics(
    state: State<'_, DesktopState>,
    workspace_path: String,
    display_name: Option<String>,
    default_host: Option<String>,
    project_mode: Option<String>,
) -> Result<WorkspaceSummaryDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<WorkspaceSummaryDto, String> {
    state
        .update_workspace_basics(
            &PathBuf::from(workspace_path),
            display_name,
            default_host,
            project_mode,
        )
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn set_workspace_hidden(
    state: State<'_, DesktopState>,
    workspace_path: String,
    hidden: bool,
) -> Result<Vec<WorkspaceSummaryDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<WorkspaceSummaryDto>, String> {
    state
        .set_workspace_hidden(&PathBuf::from(workspace_path), hidden)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn delete_workspace(
    state: State<'_, DesktopState>,
    workspace_path: String,
    remove_files: bool,
) -> Result<Vec<WorkspaceSummaryDto>, String> {
    state
        .delete_workspace_async(PathBuf::from(workspace_path), remove_files)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn pick_local_directory(
    state: State<'_, DesktopState>,
    host_id: Option<String>,
    initial_dir: Option<String>,
) -> Result<Option<String>, String> {
    state
        .pick_local_directory_async(host_id, initial_dir)
        .await
        .map_err(err_str)
}

#[derive(Debug, serde::Serialize)]
pub struct HostDirListingDto {
    pub current_path: String,
    pub entries: Vec<HostDirEntryDto>,
}

#[tauri::command]
pub async fn list_host_directories(
    state: State<'_, DesktopState>,
    host_id: Option<String>,
    path: Option<String>,
) -> Result<HostDirListingDto, String> {
    let (current_path, entries) = state
        .list_host_directories_async(host_id, path)
        .await
        .map_err(err_str)?;
    Ok(HostDirListingDto {
        current_path,
        entries,
    })
}

#[tauri::command]
pub async fn create_host_directory(
    state: State<'_, DesktopState>,
    host_id: Option<String>,
    path: String,
) -> Result<String, String> {
    state
        .create_host_directory_async(host_id, path)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn list_chat_messages(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
) -> Result<Vec<ChatMessageRecord>, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.list_chat_messages(&PathBuf::from(workspace_path), &run_id))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn list_runs(
    state: State<'_, DesktopState>,
    workspace_path: String,
) -> Result<Vec<RunRecord>, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.list_runs(&PathBuf::from(workspace_path)))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn reorder_workspaces(
    state: State<'_, DesktopState>,
    ordered_paths: Vec<String>,
) -> Result<Vec<WorkspaceSummaryDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<WorkspaceSummaryDto>, String> {
    state.reorder_workspaces(ordered_paths).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn rename_run(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
    title: String,
) -> Result<Vec<RunRecord>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<RunRecord>, String> {
    state
        .rename_run(&PathBuf::from(workspace_path), &run_id, &title)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn set_run_pinned(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
    pinned: bool,
) -> Result<Vec<RunRecord>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<RunRecord>, String> {
    state
        .set_run_pinned(&PathBuf::from(workspace_path), &run_id, pinned)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn delete_run(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
) -> Result<Vec<RunRecord>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<RunRecord>, String> {
    state
        .delete_run(&PathBuf::from(workspace_path), &run_id)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn move_run_workspace(
    state: State<'_, DesktopState>,
    from_workspace_path: String,
    to_workspace_path: String,
    run_id: String,
) -> Result<RunRecord, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<RunRecord, String> {
        state
            .move_run_workspace(
                &PathBuf::from(from_workspace_path),
                &PathBuf::from(to_workspace_path),
                &run_id,
            )
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn reorder_runs(
    state: State<'_, DesktopState>,
    workspace_path: String,
    ordered_ids: Vec<String>,
) -> Result<Vec<RunRecord>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<RunRecord>, String> {
    state
        .reorder_runs(&PathBuf::from(workspace_path), ordered_ids)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn get_graph(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
) -> Result<ResearchGraph, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.get_graph(&PathBuf::from(workspace_path), &run_id))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn read_evidence_file(
    state: State<'_, DesktopState>,
    evidence_path: String,
    max_bytes: Option<usize>,
) -> Result<EvidencePreviewDto, String> {
    let st = state.clone_lightweight_for_swarm();
    let max_b = max_bytes.unwrap_or(65_536);
    tokio::task::spawn_blocking(move || st.read_evidence_file(&PathBuf::from(evidence_path), max_b))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn toggle_runtime_mode(
    app: AppHandle,
    state: State<'_, DesktopState>,
    mode: RunMode,
) -> Result<GatewayStatusDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<GatewayStatusDto, String> {
    let status = state.set_runtime_mode(mode);
    let _ = app.emit("handler://mode-changed", mode);
    Ok(status)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn toggle_egress_lock(
    state: State<'_, DesktopState>,
    locked: bool,
) -> Result<GatewayStatusDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<GatewayStatusDto, String> {
    Ok(state.set_egress_lock(locked))
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn toggle_privacy_masking(
    state: State<'_, DesktopState>,
    enabled: bool,
) -> Result<GatewayStatusDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<GatewayStatusDto, String> {
    Ok(state.set_privacy_masking(enabled))
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn preview_privacy_masking(
    state: State<'_, DesktopState>,
    text: String,
) -> Result<PrivacyPreviewDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<PrivacyPreviewDto, String> {
    Ok(state.preview_privacy_masking(&text))
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn toggle_judge_chain_entry(
    state: State<'_, DesktopState>,
    name: String,
    enabled: bool,
) -> Result<Vec<JudgeChainItemDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<JudgeChainItemDto>, String> {
    state
        .set_judge_chain_enabled(&name, enabled)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn update_group_strategy(
    state: State<'_, DesktopState>,
    group_name: String,
    strategy: String,
) -> Result<Vec<GroupTelemetry>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<GroupTelemetry>, String> {
    state
        .set_group_strategy(&group_name, &strategy)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn run_preflight(
    state: State<'_, DesktopState>,
    timeout_secs: Option<u64>,
) -> Result<PreflightReport, String> {
    Ok(state.run_preflight(timeout_secs.unwrap_or(3)).await)
}

#[tauri::command]
pub async fn list_skills(
    state: State<'_, DesktopState>,
    offline_only: bool,
) -> Result<Vec<SkillIndexEntry>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<SkillIndexEntry>, String> {
    state.list_skills(offline_only).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn show_skill(
    state: State<'_, DesktopState>,
    name: String,
) -> Result<LoadedSkill, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<LoadedSkill, String> {
    state.show_skill(&name).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn override_node_verdict(
    app: AppHandle,
    state: State<'_, DesktopState>,
    request: OverrideVerdictRequest,
) -> Result<GraphNode, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<GraphNode, String> {
    let (tx, mut rx) = tokio::sync::broadcast::channel(16);
    let updated = state
        .override_node_verdict(&request, Some(&tx))
        .map_err(err_str)?;
    while let Ok(ev) = rx.try_recv() {
        let _ = app.emit("handler://graph-event", ev);
    }
    Ok(updated)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn branch_hypothesis_from_node(
    app: AppHandle,
    state: State<'_, DesktopState>,
    request: BranchHypothesisRequest,
) -> Result<BranchHypothesisResponse, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<BranchHypothesisResponse, String> {
    let (tx, mut rx) = tokio::sync::broadcast::channel(16);
    let created = state
        .branch_hypothesis(&request, Some(&tx))
        .map_err(err_str)?;
    while let Ok(ev) = rx.try_recv() {
        let _ = app.emit("handler://graph-event", ev);
    }
    Ok(created)
})
        .await
        .map_err(err_str)?
}

fn flush_coalesced_swarm_events(app: &AppHandle, pending: &Arc<StdMutex<Vec<SwarmEvent>>>) {
    let batch = {
        let mut guard = pending.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_empty() {
            return;
        }
        std::mem::take(&mut *guard)
    };
    let mut merged: Vec<SwarmEvent> = Vec::with_capacity(batch.len());
    for ev in batch {
        match (merged.last_mut(), ev) {
            (
                Some(SwarmEvent::WorkerOutput {
                    worker_id: w1,
                    task_id: t1,
                    chunk: c1,
                }),
                SwarmEvent::WorkerOutput {
                    worker_id: w2,
                    task_id: t2,
                    chunk: c2,
                },
            ) if *w1 == w2 && *t1 == t2 => {
                c1.push_str(&c2);
            }
            (_, other) => merged.push(other),
        }
    }
    for ev in merged {
        let _ = app.emit("handler://swarm-event", ev);
    }
}

fn flush_coalesced_task_stream_events(
    app: &AppHandle,
    pending: &Arc<StdMutex<Vec<TaskStreamEvent>>>,
    seq_counter: &AtomicU64,
) {
    let batch = {
        let mut guard = pending.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_empty() {
            return;
        }
        std::mem::take(&mut *guard)
    };
    let mut merged: Vec<TaskStreamEvent> = Vec::with_capacity(batch.len());
    for ev in batch {
        match (merged.last_mut(), ev) {
            (
                Some(TaskStreamEvent::ThoughtDelta {
                    run_id: r1,
                    text: t1,
                    elapsed_ms: e1,
                    ..
                }),
                TaskStreamEvent::ThoughtDelta {
                    run_id: r2,
                    text: t2,
                    elapsed_ms: e2,
                    ..
                },
            ) if *r1 == r2 => {
                t1.push_str(&t2);
                *e1 = (*e1).max(e2);
            }
            (
                Some(TaskStreamEvent::ContentDelta {
                    run_id: r1,
                    text: t1,
                    ..
                }),
                TaskStreamEvent::ContentDelta {
                    run_id: r2,
                    text: t2,
                    ..
                },
            ) if *r1 == r2 => {
                t1.push_str(&t2);
            }
            (_, other) => merged.push(other),
        }
    }
    for mut ev in merged {
        let seq = seq_counter.fetch_add(1, Ordering::Relaxed) + 1;
        let eid = format!("ev_{}_{}", ev.run_id(), seq);
        ev.set_meta(seq, eid);
        let _ = app.emit("handler://task-stream", ev);
    }
}

pub async fn dispatch_task_with_app(
    app: AppHandle,
    state: DesktopState,
    request: LaunchTaskRequest,
) -> Result<LaunchTaskResultDto, String> {
    let app_g = app.clone();
    let app_s = app.clone();
    let app_t = app.clone();
    let ctx_budget_tokens = request
        .context_budget
        .as_deref()
        .and_then(handler_core::ContextBudget::parse_context_tokens)
        .unwrap_or(262_144);
    let pending_swarm: Arc<StdMutex<Vec<SwarmEvent>>> = Arc::new(StdMutex::new(Vec::new()));
    let pending_push = Arc::clone(&pending_swarm);
    let pending_flush = Arc::clone(&pending_swarm);
    let pending_stream: Arc<StdMutex<Vec<TaskStreamEvent>>> = Arc::new(StdMutex::new(Vec::new()));
    let stream_push = Arc::clone(&pending_stream);
    let stream_flush = Arc::clone(&pending_stream);
    let stream_seq = Arc::new(AtomicU64::new(0));
    let stream_seq_push = Arc::clone(&stream_seq);
    let stream_seq_flush = Arc::clone(&stream_seq);
    let app_ticker = app.clone();
    let done_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done_ticker = Arc::clone(&done_flag);

    // 30ms IPC coalescing ticker for high-frequency terminal output, swarm & task-stream events
    let flusher = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(30));
        loop {
            interval.tick().await;
            flush_coalesced_swarm_events(&app_ticker, &pending_flush);
            flush_coalesced_task_stream_events(&app_ticker, &stream_flush, &stream_seq_flush);
            if done_ticker.load(Ordering::Relaxed) {
                break;
            }
        }
    });

    let res = state
        .execute_interactive_task_with_result(
            request,
            move |ev| {
                let _ = app_g.emit("handler://graph-event", ev);
            },
            move |ev| {
                if matches!(ev, SwarmEvent::WorkerOutput { .. }) {
                    pending_push.lock().unwrap_or_else(|e| e.into_inner()).push(ev);
                } else {
                    flush_coalesced_swarm_events(&app_s, &pending_push);
                    let _ = app_s.emit("handler://swarm-event", ev);
                }
            },
            move |mut stream_ev| {
                if matches!(
                    stream_ev,
                    TaskStreamEvent::ThoughtDelta { .. } | TaskStreamEvent::ContentDelta { .. }
                ) {
                    stream_push.lock().unwrap_or_else(|e| e.into_inner()).push(stream_ev);
                } else {
                    flush_coalesced_task_stream_events(&app_t, &stream_push, &stream_seq_push);
                    let seq = stream_seq_push.fetch_add(1, Ordering::Relaxed) + 1;
                    let eid = format!("ev_{}_{}", stream_ev.run_id(), seq);
                    stream_ev.set_meta(seq, eid);
                    let _ = app_t.emit("handler://task-stream", stream_ev);
                }
            },
        )
        .await;

    done_flag.store(true, Ordering::Relaxed);
    let _ = flusher.await;
    flush_coalesced_swarm_events(&app, &pending_swarm);
    flush_coalesced_task_stream_events(&app, &pending_stream, &stream_seq);
    if let Ok(ref dto) = res {
        if let Ok(usage) = state.get_run_context_usage(
            &PathBuf::from(&dto.workspace_path),
            &dto.run_id,
            ctx_budget_tokens,
        ) {
            let _ = app.emit("handler://context-updated", usage);
        }
    }
    res.map_err(err_str)
}

#[tauri::command]
pub async fn launch_task(
    app: AppHandle,
    state: State<'_, DesktopState>,
    request: LaunchTaskRequest,
) -> Result<LaunchTaskResultDto, String> {
    dispatch_task_with_app(app, state.inner().clone(), request).await
}

#[tauri::command]
pub async fn cancel_active_task(
    state: State<'_, DesktopState>,
    run_id: Option<String>,
) -> Result<bool, String> {
    Ok(state.cancel_active_task(run_id.as_deref()).await)
}

#[tauri::command]
pub async fn distill_run_to_brain(
    app: AppHandle,
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
) -> Result<DistillRunResultDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<DistillRunResultDto, String> {
    let (tx, mut rx) = tokio::sync::broadcast::channel(32);
    let res = state
        .distill_run(&PathBuf::from(workspace_path), &run_id, Some(&tx))
        .map_err(err_str)?;
    while let Ok(ev) = rx.try_recv() {
        let _ = app.emit("handler://graph-event", ev);
    }
    Ok(res)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn search_brain_experiences(
    state: State<'_, DesktopState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<RecalledExperience>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<RecalledExperience>, String> {
    state
        .search_brain(&query, limit.unwrap_or(20))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn export_experience_to_skill(
    state: State<'_, DesktopState>,
    card_id: String,
    skill_name: Option<String>,
    overwrite: Option<bool>,
) -> Result<ExportedSkillResult, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<ExportedSkillResult, String> {
    state
        .export_brain_card_to_skill(&card_id, skill_name, overwrite.unwrap_or(false))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

// ---- v0.3 Window Controls ----

#[tauri::command]
pub fn window_minimize(window: WebviewWindow) -> Result<(), String> {
    window.minimize().map_err(err_str)
}

#[tauri::command]
pub fn window_toggle_maximize(window: WebviewWindow) -> Result<bool, String> {
    let currently_max = window.is_maximized().map_err(err_str)?;
    if currently_max {
        window.unmaximize().map_err(err_str)?;
        Ok(false)
    } else {
        window.maximize().map_err(err_str)?;
        Ok(true)
    }
}

#[tauri::command]
pub fn window_close(window: WebviewWindow) -> Result<(), String> {
    window.close().map_err(err_str)
}

// ---- v0.3 Gatyusha Graph & Capability Commands ----

#[tauri::command]
pub async fn revise_node_verdict(
    app: AppHandle,
    state: State<'_, DesktopState>,
    request: ReviseNodeRequest,
) -> Result<ReviseNodeResultDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<ReviseNodeResultDto, String> {
    let (tx, mut rx) = tokio::sync::broadcast::channel(32);
    let res = state
        .revise_node_verdict(&request, Some(&tx))
        .map_err(err_str)?;
    while let Ok(ev) = rx.try_recv() {
        let _ = app.emit("handler://graph-event", ev);
    }
    Ok(res)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn mark_node_stale(
    state: State<'_, DesktopState>,
    workspace_path: String,
    node_id: String,
    reason: String,
) -> Result<GraphNode, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<GraphNode, String> {
    state
        .mark_node_stale(&PathBuf::from(workspace_path), &node_id, &reason)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn get_capability_checkpoint(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
) -> Result<CapabilityCheckpoint, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || {
        st.get_capability_checkpoint(&PathBuf::from(workspace_path), &run_id)
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
pub async fn list_missing_skills(
    state: State<'_, DesktopState>,
    workspace_path: Option<String>,
) -> Result<Vec<MissingSkillRecord>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<MissingSkillRecord>, String> {
    let path_buf = workspace_path.map(PathBuf::from);
    state
        .list_missing_skills(path_buf.as_deref())
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

// ---- v0.3 Workspace Files & Project Meta ----

#[tauri::command]
pub async fn list_workspace_files(
    state: State<'_, DesktopState>,
    workspace_path: String,
    show_hidden_handler_dir: Option<bool>,
) -> Result<Vec<WorkspaceFileDto>, String> {
    let st = state.clone_lightweight_for_swarm();
    let show_hidden = show_hidden_handler_dir.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        st.list_workspace_files(&PathBuf::from(workspace_path), show_hidden)
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
pub async fn list_workspace_dir(
    state: State<'_, DesktopState>,
    workspace_path: String,
    rel_dir: String,
    show_hidden_handler_dir: Option<bool>,
) -> Result<Vec<WorkspaceFileDto>, String> {
    let st = state.clone_lightweight_for_swarm();
    let show_hidden = show_hidden_handler_dir.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        st.list_workspace_dir(&PathBuf::from(workspace_path), &rel_dir, show_hidden)
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
pub async fn get_project_meta(
    state: State<'_, DesktopState>,
    workspace_path: String,
) -> Result<ProjectMetaDto, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.get_project_meta(&PathBuf::from(workspace_path)))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn save_project_meta(
    state: State<'_, DesktopState>,
    workspace_path: String,
    meta: ProjectMetaDto,
) -> Result<ProjectMetaDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<ProjectMetaDto, String> {
    state
        .save_project_meta(&PathBuf::from(workspace_path), meta)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

// ---- v0.3 Brain Retract / Restore & External Agents ----

#[tauri::command]
pub async fn list_brain_cards(
    state: State<'_, DesktopState>,
    include_retracted: Option<bool>,
    limit: Option<usize>,
) -> Result<Vec<ExperienceCard>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<ExperienceCard>, String> {
    state
        .list_brain_cards(include_retracted.unwrap_or(true), limit.unwrap_or(50))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn retract_brain_experience(
    state: State<'_, DesktopState>,
    card_id: String,
    reason: String,
) -> Result<ExperienceCard, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<ExperienceCard, String> {
    state
        .retract_brain_experience(&card_id, &reason)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn restore_brain_experience(
    state: State<'_, DesktopState>,
    card_id: String,
) -> Result<ExperienceCard, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<ExperienceCard, String> {
    state.restore_brain_experience(&card_id).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn toggle_external_agent(
    state: State<'_, DesktopState>,
    agent_id: String,
    enabled: bool,
) -> Result<Vec<ExternalAgentStatusDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Vec<ExternalAgentStatusDto> {
    state.toggle_external_agent(&agent_id, enabled)
})
        .await
        .map_err(err_str)
}

// ---- v0.3 Control Plane Settings & Secret Vault ----

#[tauri::command]
pub async fn save_secret_key(
    state: State<'_, DesktopState>,
    name: String,
    value: String,
) -> Result<String, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<String, String> {
    state.save_secret_key(&name, &value).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn probe_gateway_port(
    state: State<'_, DesktopState>,
    port: u16,
) -> Result<PortProbeResult, String> {
    Ok(state.probe_gateway_port(port).await)
}

#[tauri::command]
pub async fn update_general_settings(
    state: State<'_, DesktopState>,
    settings: GeneralSettingsDto,
) -> Result<GeneralSettingsDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<GeneralSettingsDto, String> {
    state.update_general_settings(settings).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

// ---- v0.3 LAN Team Collaboration ----

#[tauri::command]
pub async fn host_team_room(
    state: State<'_, DesktopState>,
    workspace_path: String,
    host_name: String,
) -> Result<RoomHostInfo, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<RoomHostInfo, String> {
    state
        .host_team_room(&PathBuf::from(workspace_path), &host_name)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn join_team_room(
    app: AppHandle,
    state: State<'_, DesktopState>,
    host_addr: String,
    invite_code: String,
    member_name: String,
    workspace_path: String,
) -> Result<TeamRoomStatus, String> {
    state
        .join_team_room(
            &host_addr,
            &invite_code,
            &member_name,
            &PathBuf::from(workspace_path),
            Some(app),
        )
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn leave_team_room(state: State<'_, DesktopState>) -> Result<TeamRoomStatus, String> {
    Ok(state.leave_team_room().await)
}

#[tauri::command]
pub async fn get_team_status(state: State<'_, DesktopState>) -> Result<TeamRoomStatus, String> {
    Ok(state.get_team_status().await)
}

#[tauri::command]
pub async fn claim_graph_node(
    state: State<'_, DesktopState>,
    node_id: String,
    member_name: String,
) -> Result<NodeClaimLock, String> {
    state
        .claim_graph_node(&node_id, &member_name)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn release_graph_node(
    state: State<'_, DesktopState>,
    node_id: String,
    member_name: String,
) -> Result<bool, String> {
    state
        .release_graph_node(&node_id, &member_name)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn fetch_team_artifact(
    state: State<'_, DesktopState>,
    artifact_id: String,
) -> Result<String, String> {
    state.fetch_team_artifact(&artifact_id).await.map_err(err_str)
}

// ---- v0.7.0 User Profile & Cobalt Strike LAN Red Team Commands ----

#[tauri::command]
pub async fn get_user_profile(
    state: State<'_, DesktopState>,
) -> Result<crate::state::UserProfileDto, String> {
    let home = state.handler_home();
    tokio::task::spawn_blocking(move || crate::state::load_user_profile(&home))
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn save_user_profile(
    state: State<'_, DesktopState>,
    nickname: String,
    avatar_data_url: Option<String>,
) -> Result<crate::state::UserProfileDto, String> {
    let home = state.handler_home();
    tokio::task::spawn_blocking(move || {
        crate::state::save_user_profile(&home, &nickname, avatar_data_url).map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn detect_lan_endpoint(
    state: State<'_, DesktopState>,
) -> Result<crate::state::LanEndpointDto, String> {
    Ok(state.detect_lan_endpoint())
}

#[tauri::command]
pub async fn create_lan_team(
    state: State<'_, DesktopState>,
    req: crate::state::CreateLanTeamRequest,
) -> Result<TeamRoomStatus, String> {
    state.create_lan_team(req).await.map_err(err_str)
}

#[tauri::command]
pub async fn join_lan_team(
    app: AppHandle,
    state: State<'_, DesktopState>,
    req: crate::state::JoinLanTeamRequest,
) -> Result<TeamRoomStatus, String> {
    state.join_lan_team(app, req).await.map_err(err_str)
}

#[tauri::command]
pub async fn reset_team_invite_code(
    state: State<'_, DesktopState>,
) -> Result<TeamRoomStatus, String> {
    state.reset_team_invite_code().await.map_err(err_str)
}

#[tauri::command]
pub async fn update_team_meta(
    state: State<'_, DesktopState>,
    team_name: Option<String>,
    team_icon: Option<String>,
    team_description: Option<String>,
) -> Result<handler_collab::TeamMeta, String> {
    state
        .update_team_meta(team_name, team_icon, team_description)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn list_team_projects(
    state: State<'_, DesktopState>,
) -> Result<Vec<handler_collab::TeamSharedProject>, String> {
    Ok(state.list_team_projects().await)
}

#[tauri::command]
pub async fn publish_project_to_team(
    state: State<'_, DesktopState>,
    workspace_path: String,
) -> Result<handler_collab::TeamSharedProject, String> {
    state
        .publish_project_to_team(&PathBuf::from(workspace_path))
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn create_team_project(
    state: State<'_, DesktopState>,
    display_name: String,
    project_mode: String,
) -> Result<handler_collab::TeamSharedProject, String> {
    state
        .create_team_project(&display_name, &project_mode)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn set_team_project_hidden(
    state: State<'_, DesktopState>,
    slug: String,
    hidden: bool,
) -> Result<bool, String> {
    state
        .set_team_project_hidden(&slug, hidden)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn list_team_event_log(
    state: State<'_, DesktopState>,
) -> Result<Vec<handler_collab::TeamEventLogEntry>, String> {
    Ok(state.list_team_event_log().await)
}

// ---- v0.3 Workspace File Upload, Model Provider Manager & JEV Config ----

#[tauri::command]
pub async fn upload_workspace_file(
    state: State<'_, DesktopState>,
    workspace_path: String,
    file_name: String,
    content_base64: String,
) -> Result<WorkspaceFileDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<WorkspaceFileDto, String> {
    state
        .upload_workspace_file(&PathBuf::from(workspace_path), &file_name, &content_base64)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn upsert_provider(
    state: State<'_, DesktopState>,
    request: UpsertProviderRequest,
) -> Result<Vec<ProviderSummaryDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<ProviderSummaryDto>, String> {
    state.upsert_provider(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn delete_provider(
    state: State<'_, DesktopState>,
    provider_id: String,
) -> Result<Vec<ProviderSummaryDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<ProviderSummaryDto>, String> {
    state.delete_provider(&provider_id).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn fetch_provider_models(
    state: State<'_, DesktopState>,
    provider_id: String,
) -> Result<FetchProviderModelsResult, String> {
    state.fetch_provider_models(&provider_id).await.map_err(err_str)
}

#[tauri::command]
pub async fn update_jev_config(
    state: State<'_, DesktopState>,
    request: UpdateJevConfigRequest,
) -> Result<JevConfigDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<JevConfigDto, String> {
    state.update_jev_config(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

// ---- v0.4 Phase 14-16 Tauri Commands ----

#[tauri::command]
pub async fn upsert_judge_entry(
    state: State<'_, DesktopState>,
    request: UpsertJudgeEntryRequest,
) -> Result<Vec<JudgeChainItemDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<JudgeChainItemDto>, String> {
    state.upsert_judge_entry(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn delete_judge_entry(
    state: State<'_, DesktopState>,
    name: String,
) -> Result<Vec<JudgeChainItemDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<JudgeChainItemDto>, String> {
    state.delete_judge_entry(&name).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn reorder_judge_chain(
    state: State<'_, DesktopState>,
    ordered_names: Vec<String>,
) -> Result<Vec<JudgeChainItemDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<JudgeChainItemDto>, String> {
    state.reorder_judge_chain(ordered_names).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn test_judge_entry(
    state: State<'_, DesktopState>,
    name: String,
) -> Result<JudgeConnectivityResultDto, String> {
    state.test_judge_entry(&name).await.map_err(err_str)
}

#[tauri::command]
pub async fn configure_agent_gateway(
    state: State<'_, DesktopState>,
    request: ConfigureAgentGatewayRequest,
) -> Result<Vec<ExternalAgentStatusDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<ExternalAgentStatusDto>, String> {
    state.configure_agent_gateway(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn upsert_custom_external_agent(
    state: State<'_, DesktopState>,
    request: UpsertCustomExternalAgentRequest,
) -> Result<Vec<ExternalAgentStatusDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<ExternalAgentStatusDto>, String> {
    state.upsert_custom_external_agent(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn search_skills_fts(
    state: State<'_, DesktopState>,
    query: String,
    category: Option<String>,
    offline_only: Option<bool>,
    limit: Option<usize>,
) -> Result<SkillSearchResult, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<SkillSearchResult, String> {
    state
        .search_skills_fts(
            &query,
            category.as_deref(),
            offline_only.unwrap_or(false),
            limit.unwrap_or(80),
        )
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn get_skill_library_state(state: State<'_, DesktopState>) -> Result<SkillLibraryState, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> SkillLibraryState {
    state.get_skill_library_state()
})
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn update_skill_library_config(
    state: State<'_, DesktopState>,
    request: UpdateSkillLibraryConfigRequest,
) -> Result<SkillSyncReport, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<SkillSyncReport, String> {
    state.update_skill_library_config(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn create_custom_skill(
    state: State<'_, DesktopState>,
    request: CreateCustomSkillRequest,
) -> Result<IndexedSkillRecord, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<IndexedSkillRecord, String> {
    state.create_custom_skill(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn import_skill_source(
    state: State<'_, DesktopState>,
    source_spec: String,
    mirror_prefix: Option<String>,
) -> Result<SyncPackSummary, String> {
    state
        .import_skill_source_async(&source_spec, mirror_prefix.as_deref())
        .await
        .map_err(err_str)
}

#[tauri::command]
pub fn cancel_skill_import(state: State<'_, DesktopState>) -> bool {
    state.cancel_skill_import()
}

#[tauri::command]
pub async fn update_session_model_state(
    state: State<'_, DesktopState>,
    request: UpdateSessionModelStateRequest,
) -> Result<RunRecord, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<RunRecord, String> {
    state.update_session_model_state(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn set_default_jev_guard_mode(
    state: State<'_, DesktopState>,
    mode: String,
) -> Result<String, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<String, String> {
    state.set_default_jev_guard_mode(&mode).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn get_run_observability(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
) -> Result<RunObservabilityDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<RunObservabilityDto, String> {
    state
        .get_run_observability(&PathBuf::from(workspace_path), &run_id)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn sync_cyberstrike_pack(
    state: State<'_, DesktopState>,
    source_dir: String,
    link_into_library: Option<bool>,
) -> Result<SyncPackSummary, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<SyncPackSummary, String> {
    state
        .sync_cyberstrike_pack(&source_dir, link_into_library.unwrap_or(false))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub fn list_security_tools(state: State<'_, DesktopState>) -> Vec<SecurityToolStatus> {
    state.list_security_tools()
}

#[tauri::command]
pub async fn refresh_security_tools(
    state: State<'_, DesktopState>,
) -> Result<Vec<SecurityToolStatus>, String> {
    Ok(state.refresh_security_tools().await)
}

#[tauri::command]
pub async fn upsert_custom_tool(
    state: State<'_, DesktopState>,
    spec: SecurityToolSpec,
) -> Result<Vec<SecurityToolStatus>, String> {
    state.upsert_custom_tool(spec).await.map_err(err_str)
}

#[tauri::command]
pub fn list_mcp_templates(state: State<'_, DesktopState>) -> Vec<McpServerConfig> {
    state.list_mcp_templates()
}

#[tauri::command]
pub async fn probe_mcp_server(
    state: State<'_, DesktopState>,
    server: McpServerConfig,
) -> Result<McpProbeResultDto, String> {
    Ok(state.probe_mcp_server(server).await)
}

#[tauri::command]
pub async fn upsert_mcp_server(
    state: State<'_, DesktopState>,
    server: McpServerConfig,
) -> Result<Vec<McpServerConfig>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<McpServerConfig>, String> {
    state.upsert_mcp_server(server).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn delete_mcp_server(
    state: State<'_, DesktopState>,
    name: String,
) -> Result<Vec<McpServerConfig>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<McpServerConfig>, String> {
    state.delete_mcp_server(&name).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn propose_skill_opt(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: Option<String>,
    skill_name: String,
    skill_md_path: Option<String>,
) -> Result<SkillOptProposal, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<SkillOptProposal, String> {
    state
        .propose_skill_opt(
            &PathBuf::from(workspace_path),
            run_id.as_deref(),
            &skill_name,
            skill_md_path.as_deref(),
        )
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn list_skill_opt_proposals(
    state: State<'_, DesktopState>,
    status: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<SkillOptProposal>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<SkillOptProposal>, String> {
    state
        .list_skill_opt_proposals(status.as_deref(), limit.unwrap_or(50))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn approve_skill_opt(
    state: State<'_, DesktopState>,
    proposal_id: String,
) -> Result<SkillOptProposal, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<SkillOptProposal, String> {
    state.approve_skill_opt(&proposal_id).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn reject_skill_opt(
    state: State<'_, DesktopState>,
    proposal_id: String,
    reason: String,
) -> Result<SkillOptProposal, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<SkillOptProposal, String> {
    state.reject_skill_opt(&proposal_id, &reason).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn skillopt_distill_from_run(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: Option<String>,
    skill_name: Option<String>,
    category: Option<String>,
    focus_hint: Option<String>,
) -> Result<SkillOptProposal, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<SkillOptProposal, String> {
        state
            .distill_conversation_to_skill(
                Path::new(&workspace_path),
                run_id.as_deref(),
                skill_name.as_deref(),
                category.as_deref(),
                focus_hint.as_deref(),
            )
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn search_online_skills(
    state: State<'_, DesktopState>,
    query: String,
) -> Result<Vec<OnlineSkillCandidateDto>, String> {
    Ok(state.search_online_skills(&query).await)
}

#[tauri::command]
pub async fn upload_skill_archive(
    state: State<'_, DesktopState>,
    file_name: String,
    content_base64: String,
) -> Result<SyncPackSummary, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<SyncPackSummary, String> {
    state
        .upload_skill_archive(&file_name, &content_base64)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn dispatch_to_agent(
    state: State<'_, DesktopState>,
    agent_id: String,
    prompt: String,
    workspace_path: Option<String>,
    model_override: Option<String>,
) -> Result<AgentDispatchResultDto, String> {
    let ws_pb = workspace_path.map(PathBuf::from);
    state
        .dispatch_to_agent(
            &agent_id,
            &prompt,
            ws_pb.as_deref(),
            model_override.as_deref(),
        )
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn get_run_context_usage(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
    max_ctx: Option<usize>,
) -> Result<RunContextUsage, String> {
    let st = state.clone_lightweight_for_swarm();
    let max_c = max_ctx.unwrap_or(262_144);
    tokio::task::spawn_blocking(move || {
        st.get_run_context_usage(&PathBuf::from(workspace_path), &run_id, max_c)
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
pub async fn compact_run_context(
    app: AppHandle,
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
    max_ctx: Option<usize>,
) -> Result<CompactRunResultDto, String> {
    let st = state.clone_lightweight_for_swarm();
    let max_c = max_ctx.unwrap_or(262_144);
    let res = tokio::task::spawn_blocking(move || {
        st.compact_run_context(&PathBuf::from(workspace_path), &run_id, max_c)
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)?;
    let _ = app.emit("handler://context-updated", &res.usage);
    Ok(res)
}

#[tauri::command]
pub async fn export_run_writeup(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
) -> Result<ExportWriteupDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<ExportWriteupDto, String> {
    state
        .export_run_writeup(&PathBuf::from(workspace_path), &run_id)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn upsert_routing_group(
    state: State<'_, DesktopState>,
    request: UpsertRoutingGroupRequest,
) -> Result<Vec<GroupTelemetry>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<GroupTelemetry>, String> {
    state.upsert_routing_group(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn delete_routing_group(
    state: State<'_, DesktopState>,
    group_name: String,
) -> Result<Vec<GroupTelemetry>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<GroupTelemetry>, String> {
    state.delete_routing_group(&group_name).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn list_secret_assets(state: State<'_, DesktopState>) -> Result<Vec<SecretAssetDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Vec<SecretAssetDto> {
    state.list_secret_assets()
})
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn delete_secret_key(
    state: State<'_, DesktopState>,
    name: String,
) -> Result<Vec<SecretAssetDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<SecretAssetDto>, String> {
    state.delete_secret_key(&name).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub fn get_privacy_config(state: State<'_, DesktopState>) -> PrivacyConfigDto {
    state.get_privacy_config()
}

#[tauri::command]
pub async fn update_privacy_config(
    state: State<'_, DesktopState>,
    config: PrivacyConfigDto,
) -> Result<PrivacyConfigDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<PrivacyConfigDto, String> {
    state.update_privacy_config(config).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn get_about_info(state: State<'_, DesktopState>) -> Result<AboutInfoDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> AboutInfoDto {
    state.get_about_info()
})
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn update_updater_settings(
    state: State<'_, DesktopState>,
    settings: UpdaterSettingsDto,
) -> Result<UpdaterSettingsDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<UpdaterSettingsDto, String> {
    state.update_updater_settings(settings).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn check_for_updates(
    state: State<'_, DesktopState>,
) -> Result<UpdateCheckResultDto, String> {
    Ok(state.check_for_updates().await)
}

#[tauri::command]
pub async fn download_release_update(
    app: AppHandle,
    state: State<'_, DesktopState>,
    download_url: String,
    asset_name: String,
    version: String,
) -> Result<String, String> {
    state
        .download_release_update(Some(app), &download_url, &asset_name, &version)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn open_local_path(state: State<'_, DesktopState>, path: String) -> Result<(), String> {
    state.open_local_path_async(path).await.map_err(err_str)
}

#[tauri::command]
pub async fn open_external_url(state: State<'_, DesktopState>, url: String) -> Result<(), String> {
    state.open_external_url_async(url).await.map_err(err_str)
}

#[tauri::command]
pub async fn disconnect_agent_gateway(
    state: State<'_, DesktopState>,
    agent_id: String,
) -> Result<Vec<ExternalAgentStatusDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<ExternalAgentStatusDto>, String> {
    state.disconnect_agent_gateway(&agent_id).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn list_hosts(state: State<'_, DesktopState>) -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Vec<crate::hosts::HostOverviewDto> {
        let distro = state
            .config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .shell
            .wsl_distro
            .clone();
        crate::hosts::list_hosts_overview_fresh(&state.handler_home(), &distro)
    })
    .await
    .map_err(err_str)
}

#[tauri::command]
pub async fn upsert_ssh_host(
    state: State<'_, DesktopState>,
    request: crate::hosts::UpsertSshHostRequest,
) -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    state.upsert_ssh_host(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn delete_ssh_host(
    state: State<'_, DesktopState>,
    host_id: String,
) -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    state.delete_ssh_host(&host_id).await.map_err(err_str)
}

#[tauri::command]
pub async fn clear_ssh_host_credentials(
    state: State<'_, DesktopState>,
    host_id: String,
) -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    state
        .clear_ssh_host_credentials(&host_id)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn test_ssh_host(
    state: State<'_, DesktopState>,
    request: crate::hosts::UpsertSshHostRequest,
) -> Result<crate::hosts::SshTestResultDto, String> {
    Ok(state.test_ssh_host(request).await)
}

#[tauri::command]
pub async fn set_default_host(
    state: State<'_, DesktopState>,
    host_id: String,
) -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    state.set_default_host(&host_id).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn get_host_telemetry(
    state: State<'_, DesktopState>,
    host_id: String,
) -> Result<crate::hosts::HostTelemetryDto, String> {
    Ok(state.get_host_telemetry(&host_id).await)
}

#[tauri::command]
pub async fn get_host_environment(
    state: State<'_, DesktopState>,
    host_id: String,
    force_refresh: Option<bool>,
) -> Result<crate::hosts::HostEnvironmentDto, String> {
    Ok(state
        .get_host_environment(&host_id, force_refresh.unwrap_or(false))
        .await)
}

#[tauri::command]
pub async fn exec_host_terminal_command(
    state: State<'_, DesktopState>,
    host_id: String,
    command: String,
) -> Result<crate::hosts::HostTerminalExecResultDto, String> {
    state
        .exec_host_terminal_command(&host_id, &command)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn open_host_pty_session(
    app: AppHandle,
    state: State<'_, DesktopState>,
    host_id: String,
    cols: u16,
    rows: u16,
) -> Result<crate::host_pty::HostPtyOpenResultDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::host_pty::HostPtyOpenResultDto, String> {
    let app_out = app.clone();
    let app_exit = app;
    state
        .open_host_pty_session(
            &host_id,
            cols,
            rows,
            move |ev| {
                let _ = app_out.emit("handler://host-pty-output", &ev);
            },
            move |ev| {
                let _ = app_exit.emit("handler://host-pty-exit", &ev);
            },
        )
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn write_host_pty(
    state: State<'_, DesktopState>,
    host_id: String,
    data: String,
) -> Result<(), String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
    state.write_host_pty(&host_id, &data).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn resize_host_pty(
    state: State<'_, DesktopState>,
    host_id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
    state.resize_host_pty(&host_id, cols, rows).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn close_host_pty_session(
    state: State<'_, DesktopState>,
    host_id: String,
) -> Result<(), String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
    state.close_host_pty_session(&host_id).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn detect_windows_shells(
    state: State<'_, DesktopState>,
) -> Result<Vec<handler_runner::WindowsShellAvailability>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Vec<handler_runner::WindowsShellAvailability> {
    state.detect_windows_shells()
})
        .await
        .map_err(err_str)
}

#[tauri::command]
pub fn get_host_pool_config(state: State<'_, DesktopState>) -> crate::state::HostPoolConfigDto {
    state.get_host_pool_config()
}

#[tauri::command]
pub async fn set_windows_shell(
    state: State<'_, DesktopState>,
    shell: String,
) -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    state.set_windows_shell(&shell).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn set_wsl_as_host_enabled(
    state: State<'_, DesktopState>,
    enabled: bool,
) -> Result<crate::state::HostPoolConfigDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::HostPoolConfigDto, String> {
    state.set_wsl_as_host_enabled(enabled).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn list_wsl_distros(state: State<'_, DesktopState>) -> Result<handler_runner::WslProbeReport, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> handler_runner::WslProbeReport {
    state.list_wsl_distros()
})
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn upsert_wsl_host(
    state: State<'_, DesktopState>,
    request: crate::hosts::UpsertWslHostRequest,
) -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    state.upsert_wsl_host(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn delete_wsl_host(
    state: State<'_, DesktopState>,
    host_id: String,
) -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    state.delete_wsl_host(&host_id).await.map_err(err_str)
}

#[tauri::command]
pub async fn start_wsl_host(
    state: State<'_, DesktopState>,
    host_id: String,
) -> Result<Vec<crate::hosts::HostOverviewDto>, String> {
    state.start_wsl_host(&host_id).await.map_err(err_str)
}

#[tauri::command]
pub async fn kb_get_state(state: State<'_, DesktopState>) -> Result<handler_mcp::KbStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_mcp::KbStateDto, String> {
    state.kb_get_state().map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_set_root(
    state: State<'_, DesktopState>,
    root_path: String,
) -> Result<handler_mcp::KbRebuildReport, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_mcp::KbRebuildReport, String> {
    state.kb_set_root(&root_path).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_list_entries(
    state: State<'_, DesktopState>,
    category: Option<String>,
    tag: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<handler_mcp::KbEntrySummary>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<handler_mcp::KbEntrySummary>, String> {
    state
        .kb_list_entries(category.as_deref(), tag.as_deref(), limit.unwrap_or(150))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_search(
    state: State<'_, DesktopState>,
    query: String,
    category: Option<String>,
    tags: Option<Vec<String>>,
    limit: Option<usize>,
) -> Result<Vec<handler_mcp::KbSearchHit>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<handler_mcp::KbSearchHit>, String> {
    state
        .kb_search(&query, category.as_deref(), tags.as_deref(), limit.unwrap_or(20))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_read(
    state: State<'_, DesktopState>,
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Result<handler_mcp::KbReadResult, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_mcp::KbReadResult, String> {
    state
        .kb_read(&path, offset.unwrap_or(0), limit.unwrap_or(24_000))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_create(
    state: State<'_, DesktopState>,
    category: String,
    title: String,
    tags: Vec<String>,
    content: String,
    subpath: Option<String>,
) -> Result<handler_mcp::KbEntrySummary, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_mcp::KbEntrySummary, String> {
    state
        .kb_create(&category, &title, &tags, &content, subpath.as_deref())
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_update(
    state: State<'_, DesktopState>,
    path: String,
    content: Option<String>,
    tags: Option<Vec<String>>,
) -> Result<handler_mcp::KbEntrySummary, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_mcp::KbEntrySummary, String> {
    state
        .kb_update(&path, content.as_deref(), tags.as_deref())
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_delete(
    state: State<'_, DesktopState>,
    path: String,
    soft_delete: Option<bool>,
) -> Result<serde_json::Value, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
    state
        .kb_delete(&path, soft_delete.unwrap_or(true))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_rebuild_index(
    state: State<'_, DesktopState>,
    rebuild_offline_html: Option<bool>,
) -> Result<handler_mcp::KbRebuildReport, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_mcp::KbRebuildReport, String> {
    state
        .kb_rebuild_index(rebuild_offline_html.unwrap_or(false))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn memory_list(
    state: State<'_, DesktopState>,
    scope: Option<String>,
    project_id: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<handler_brain::SharedMemoryRecord>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<handler_brain::SharedMemoryRecord>, String> {
    state
        .memory_list(scope.as_deref(), project_id.as_deref(), limit.unwrap_or(50))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn memory_search(
    state: State<'_, DesktopState>,
    query: String,
    scope: Option<String>,
    kind: Option<String>,
    project_id: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<handler_brain::SharedMemorySearchHit>, String> {
    state
        .memory_search(
            &query,
            scope.as_deref(),
            kind.as_deref(),
            project_id.as_deref(),
            limit.unwrap_or(20),
        )
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn memory_read(
    state: State<'_, DesktopState>,
    slug: String,
) -> Result<handler_brain::MemoryReadStatus, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_brain::MemoryReadStatus, String> {
    state.memory_read(&slug).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn memory_write(
    state: State<'_, DesktopState>,
    request: crate::state::SharedMemoryWriteDto,
) -> Result<handler_brain::SharedMemoryRecord, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_brain::SharedMemoryRecord, String> {
    state.memory_write(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn memory_delete(
    state: State<'_, DesktopState>,
    slug: String,
) -> Result<bool, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<bool, String> {
    state.memory_delete(&slug).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn memory_link(
    state: State<'_, DesktopState>,
    from_slug: String,
    to_slug: String,
) -> Result<Vec<String>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<String>, String> {
    state.memory_link(&from_slug, &to_slug).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn memory_get_embedding_config(
    state: State<'_, DesktopState>,
) -> Result<handler_brain::EmbeddingConfig, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> handler_brain::EmbeddingConfig {
    state.memory_get_embedding_config()
})
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn memory_update_embedding_config(
    state: State<'_, DesktopState>,
    config: handler_brain::EmbeddingConfig,
) -> Result<handler_brain::EmbeddingConfig, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_brain::EmbeddingConfig, String> {
    state.memory_update_embedding_config(config).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn memory_test_and_sync_embeddings(
    state: State<'_, DesktopState>,
    config: Option<handler_brain::EmbeddingConfig>,
) -> Result<handler_brain::EmbeddingSyncReport, String> {
    Ok(state.inner().memory_test_and_sync_embeddings(config).await)
}

#[tauri::command]
pub async fn read_project_instructions(
    state: State<'_, DesktopState>,
    workspace_path: String,
) -> Result<crate::state::ProjectInstructionsDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::ProjectInstructionsDto, String> {
    state
        .read_project_instructions(&workspace_path)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn write_project_instructions(
    state: State<'_, DesktopState>,
    workspace_path: String,
    content: String,
) -> Result<crate::state::ProjectInstructionsDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::ProjectInstructionsDto, String> {
    state
        .write_project_instructions(&workspace_path, &content)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn answer_permission(
    state: State<'_, DesktopState>,
    request_id: String,
    decision: crate::state::PermissionDecisionKind,
) -> Result<(), String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
    state
        .answer_permission(&request_id, decision)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn list_orchestration_runs(
    state: State<'_, DesktopState>,
    limit: Option<usize>,
) -> Result<Vec<handler_core::OrchestrationRun>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<handler_core::OrchestrationRun>, String> {
    state
        .list_orchestration_runs(limit.unwrap_or(50))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn list_subagents(
    state: State<'_, DesktopState>,
    run_id: Option<String>,
) -> Result<Vec<crate::state::SubagentSummaryDto>, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.list_subagents(run_id.as_deref()))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn get_subagent_parts(
    state: State<'_, DesktopState>,
    dispatch_id: String,
) -> Result<crate::state::SubagentPartsDto, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.get_subagent_parts(&dispatch_id))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn list_pending_gates(
    state: State<'_, DesktopState>,
    run_id: Option<String>,
) -> Result<Vec<handler_core::OrchestrationGate>, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.list_pending_gates(run_id.as_deref()))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn read_attachment_data_url(
    workspace_path: Option<String>,
    file_path: String,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        use base64::Engine as _;
        let p = PathBuf::from(file_path.trim());
        let resolved = if p.is_absolute() && p.is_file() {
            p
        } else if let Some(ws_raw) = workspace_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let joined = PathBuf::from(ws_raw).join(&p);
            if joined.is_file() { joined } else { p }
        } else {
            p
        };
        let bytes = std::fs::read(&resolved).map_err(|e| format!("读取附件图片失败: {e}"))?;
        if bytes.len() > 8 * 1024 * 1024 {
            return Err("图片附件超过 8MB 预览限制".to_string());
        }
        let ext = resolved
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mime = match ext.as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "svg" => "image/svg+xml",
            _ => "image/png",
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        Ok(format!("data:{mime};base64,{b64}"))
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn resolve_decision_gate(
    state: State<'_, DesktopState>,
    request: crate::state::ResolveGateRequest,
) -> Result<handler_core::OrchestrationGate, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_core::OrchestrationGate, String> {
    state.resolve_decision_gate(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn list_builtin_skill_catalog(
    state: State<'_, DesktopState>,
) -> Result<Vec<crate::state::BuiltinSkillCatalogItem>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Vec<crate::state::BuiltinSkillCatalogItem> {
    state.list_builtin_skill_catalog()
})
        .await
        .map_err(err_str)
}

#[tauri::command]
pub fn signal_frontend_ready(window: WebviewWindow) -> Result<(), String> {
    let _ = window.show();
    let _ = window.set_focus();
    Ok(())
}

// ---- Scoped PTY (Conversation Workspace Terminal + Docker Container Terminal) ----

#[tauri::command]
pub async fn open_scoped_pty_session(
    app: AppHandle,
    state: State<'_, DesktopState>,
    session_key: String,
    host_id: String,
    cwd: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<crate::host_pty::HostPtyOpenResultDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::host_pty::HostPtyOpenResultDto, String> {
    let wsl_distro = {
        let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.shell.wsl_distro.clone()
    };
    let gw_listen = state
        .gateway_listen
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let cwd_pb = cwd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let app_out = app.clone();
    let app_exit = app;
    state
        .host_pty
        .open_scoped_or_attach_with_gateway(
            &session_key,
            &host_id,
            cwd_pb.as_deref(),
            None,
            cols.unwrap_or(100),
            rows.unwrap_or(28),
            &state.handler_home(),
            state.gateway.secrets.as_ref(),
            &wsl_distro,
            &gw_listen,
            move |ev| {
                let _ = app_out.emit("handler://host-pty-output", ev);
            },
            move |ev| {
                let _ = app_exit.emit("handler://host-pty-exit", ev);
            },
        )
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn read_workspace_file(
    state: State<'_, DesktopState>,
    workspace_path: String,
    rel_path: String,
    max_bytes: Option<usize>,
) -> Result<EvidencePreviewDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<EvidencePreviewDto, String> {
    state
        .read_workspace_file(
            &PathBuf::from(workspace_path),
            &rel_path,
            max_bytes.unwrap_or(131_072),
        )
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn read_workspace_file_binary(
    state: State<'_, DesktopState>,
    workspace_path: String,
    rel_path: String,
    max_bytes: Option<usize>,
) -> Result<crate::state::WorkspaceBinaryPreviewDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::WorkspaceBinaryPreviewDto, String> {
        state
            .read_workspace_file_binary(
                &PathBuf::from(workspace_path),
                &rel_path,
                max_bytes.unwrap_or(24 * 1024 * 1024),
            )
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

// ---- Skills Center v2 Commands ----

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn skills_list(
    state: State<'_, DesktopState>,
    query: Option<String>,
    category: Option<String>,
    stage: Option<String>,
    env_filter: Option<String>,
    installed_only: Option<bool>,
    featured_only: Option<bool>,
    offline_only: Option<bool>,
) -> Result<crate::state::SkillListResponseDto, String> {
    state
        .skills_list_v2(
            query.as_deref(),
            category.as_deref(),
            stage.as_deref(),
            env_filter.as_deref(),
            installed_only.unwrap_or(false),
            featured_only.unwrap_or(false),
            offline_only.unwrap_or(false),
        )
        .map_err(err_str)
}

#[tauri::command]
pub async fn skills_get_detail(
    state: State<'_, DesktopState>,
    slug: String,
) -> Result<crate::state::SkillDetailDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::SkillDetailDto, String> {
    state.skills_get_detail(&slug).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn skills_read_file(
    state: State<'_, DesktopState>,
    slug: String,
    rel_path: String,
) -> Result<crate::state::SkillFileContentDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::SkillFileContentDto, String> {
    state.skills_read_file(&slug, &rel_path).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn skills_install(
    state: State<'_, DesktopState>,
    slug: String,
) -> Result<crate::state::SkillListItemDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::SkillListItemDto, String> {
    state.skills_install_builtin(&slug).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn skills_set_enabled(
    state: State<'_, DesktopState>,
    slug: String,
    enabled: bool,
) -> Result<crate::state::SkillListItemDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::SkillListItemDto, String> {
    state.skills_set_enabled(&slug, enabled).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn skills_uninstall(
    state: State<'_, DesktopState>,
    slug: String,
) -> Result<bool, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<bool, String> {
    state.skills_uninstall(&slug).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn skills_audit_one(
    state: State<'_, DesktopState>,
    slug: String,
) -> Result<crate::state::SkillSecurityAuditDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::SkillSecurityAuditDto, String> {
    state.skills_audit_one(&slug).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn skills_sh_search(
    state: State<'_, DesktopState>,
    query: String,
) -> Result<Vec<crate::state::SkillsShCandidateDto>, String> {
    state.skills_sh_search(&query).await.map_err(err_str)
}

#[tauri::command]
pub async fn skills_sh_install(
    state: State<'_, DesktopState>,
    source: String,
    skill_id: String,
    display_name: Option<String>,
) -> Result<crate::state::SkillDetailDto, String> {
    state
        .skills_sh_install(&source, &skill_id, display_name.as_deref())
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn list_kali_tool_packs(
    state: State<'_, DesktopState>,
) -> Result<Vec<crate::state::KaliToolPackDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Vec<crate::state::KaliToolPackDto> {
    state.list_kali_tool_packs()
})
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn install_security_tool(
    state: State<'_, DesktopState>,
    tool_id: String,
    preferred_channel: Option<String>,
) -> Result<crate::state::ToolInstallResultDto, String> {
    state
        .install_security_tool(&tool_id, preferred_channel.as_deref())
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn install_kali_tool_pack(
    state: State<'_, DesktopState>,
    pack_id: String,
    selected_ids: Vec<String>,
) -> Result<crate::state::ToolInstallResultDto, String> {
    state
        .install_kali_tool_pack(&pack_id, selected_ids)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub fn cancel_tool_install(state: State<'_, DesktopState>) -> bool {
    state.cancel_tool_install()
}

#[tauri::command]
pub async fn mcp_bus_get_state(
    state: State<'_, DesktopState>,
) -> Result<crate::state::McpBusStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::McpBusStateDto, String> {
    state.mcp_bus_get_state().map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn mcp_router_toggle(
    state: State<'_, DesktopState>,
    enabled: bool,
    mode: Option<String>,
) -> Result<crate::state::McpBusStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::McpBusStateDto, String> {
    state
        .mcp_router_toggle(enabled, mode.as_deref())
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn mcp_library_toggle(
    state: State<'_, DesktopState>,
    id: String,
    enabled: bool,
) -> Result<crate::state::McpBusStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::McpBusStateDto, String> {
    state.mcp_library_toggle(&id, enabled).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn mcp_library_set_agents(
    state: State<'_, DesktopState>,
    id: String,
    allowed_agents: Vec<String>,
) -> Result<crate::state::McpBusStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::McpBusStateDto, String> {
    state
        .mcp_library_set_agents(&id, allowed_agents)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn mcp_library_probe(
    state: State<'_, DesktopState>,
    id: String,
) -> Result<crate::state::McpLibraryProbeResultDto, String> {
    state.mcp_library_probe(&id).await.map_err(err_str)
}

#[tauri::command]
pub async fn mcp_library_delete(
    state: State<'_, DesktopState>,
    id: String,
) -> Result<crate::state::McpBusStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::McpBusStateDto, String> {
    state.mcp_library_delete(&id).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn mcp_library_update(
    state: State<'_, DesktopState>,
    req: crate::state::McpLibraryUpdateRequest,
) -> Result<crate::state::McpBusStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::McpBusStateDto, String> {
    state.mcp_library_update(req).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn mcp_library_switch_docker(
    state: State<'_, DesktopState>,
    id: String,
    use_docker: bool,
    pull_image: Option<bool>,
) -> Result<crate::state::McpBusStateDto, String> {
    state
        .mcp_library_switch_docker(&id, use_docker, pull_image.unwrap_or(true))
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn mcp_preflight_discover(
    state: State<'_, DesktopState>,
    id: String,
) -> Result<crate::state::McpPreflightCheckDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::McpPreflightCheckDto, String> {
    state.mcp_preflight_discover(&id).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn mcp_install_discover(
    state: State<'_, DesktopState>,
    req: crate::state::McpInstallDiscoverRequest,
) -> Result<crate::state::McpBusStateDto, String> {
    state.mcp_install_discover(req).await.map_err(err_str)
}

#[tauri::command]
pub async fn skills_trigger_opt(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: Option<String>,
    slug: String,
) -> Result<handler_brain::SkillOptProposal, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_brain::SkillOptProposal, String> {
    let detail = state.skills_get_detail(&slug).map_err(err_str)?;
    state
        .propose_skill_opt(
            &PathBuf::from(workspace_path),
            run_id.as_deref(),
            &detail.item.slug,
            Some(&detail.item.skill_md_path),
        )
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

// ---- Docker Workbench Commands ----

#[tauri::command]
pub async fn docker_get_overview(
    state: State<'_, DesktopState>,
) -> Result<handler_mcp::DockerOverviewDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_mcp::DockerOverviewDto, String> {
    state.docker_get_overview().map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn docker_set_work_root(
    state: State<'_, DesktopState>,
    new_root: String,
) -> Result<String, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<String, String> {
    state.docker_set_work_root(&new_root).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn docker_upsert_slot(
    state: State<'_, DesktopState>,
    request: crate::state::DockerUpsertSlotRequest,
) -> Result<Vec<handler_store::DockerToolSlotRecord>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<handler_store::DockerToolSlotRecord>, String> {
    state.docker_upsert_slot(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn docker_pull_slot_image(
    state: State<'_, DesktopState>,
    image_ref: String,
) -> Result<String, String> {
    state
        .docker_pull_slot_image(&image_ref)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn docker_import_archive(
    app: AppHandle,
    state: State<'_, DesktopState>,
    archive_path: String,
) -> Result<handler_mcp::DockerArchiveImportResult, String> {
    let engine = std::sync::Arc::clone(&state.docker_engine);
    let path_pb = PathBuf::from(archive_path.trim());
    let app_clone = app.clone();
    tokio::task::spawn_blocking(move || {
        engine.import_archive_streaming(&path_pb, move |done, total| {
            let pct = if total > 0 {
                ((done.saturating_mul(100)) / total).min(100) as u8
            } else {
                0
            };
            let _ = app_clone.emit(
                "handler://docker-import-progress",
                serde_json::json!({
                    "done_bytes": done,
                    "total_bytes": total,
                    "percent": pct,
                }),
            );
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn docker_session_start(
    state: State<'_, DesktopState>,
    slot_or_image: String,
    workdir_rel: Option<String>,
    network: Option<String>,
) -> Result<handler_store::DockerSessionRecord, String> {
    state
        .docker_session_start(
            &slot_or_image,
            workdir_rel.as_deref().unwrap_or("."),
            network.as_deref(),
        )
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn docker_session_stop(
    state: State<'_, DesktopState>,
    session_id: String,
) -> Result<serde_json::Value, String> {
    state.docker_session_stop(&session_id).await.map_err(err_str)
}

#[tauri::command]
pub async fn docker_open_pty(
    app: AppHandle,
    state: State<'_, DesktopState>,
    session_key: String,
    container_id: Option<String>,
    slot_or_image: Option<String>,
    workdir_rel: Option<String>,
    shell: Option<String>,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<crate::host_pty::HostPtyOpenResultDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::host_pty::HostPtyOpenResultDto, String> {
    let target_shell = shell
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("sh")
        .to_string();
    let docker_args: Vec<String> = if let Some(cid) = container_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        state
            .docker_engine
            .preflight_for_pty(None)
            .map_err(|e| e.to_string())?;
        vec![
            "exec".to_string(),
            "-it".to_string(),
            cid.to_string(),
            target_shell,
        ]
    } else {
        let slot_str = slot_or_image
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "需要提供 container_id 或 slot_or_image".to_string())?;
        let (_slot_id, image, default_shell) = state
            .docker_engine
            .resolve_slot_or_image(slot_str)
            .map_err(|e| e.to_string())?;
        state
            .docker_engine
            .preflight_for_pty(Some(&image))
            .map_err(|e| e.to_string())?;
        let sh = shell
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&default_shell)
            .to_string();
        let host_work = handler_mcp::resolve_safe_docker_workdir(
            &state.docker_engine.work_root(),
            workdir_rel.as_deref().unwrap_or("."),
        )
        .map_err(|e| e.to_string())?;
        let clean_host = handler_mcp::strip_unc_prefix(&host_work);
        vec![
            "run".to_string(),
            "--rm".to_string(),
            "-it".to_string(),
            "--label".to_string(),
            "handler.managed=true".to_string(),
            "--network".to_string(),
            "none".to_string(),
            "-v".to_string(),
            format!("{}:/work", clean_host.to_string_lossy()),
            "-w".to_string(),
            "/work".to_string(),
            image,
            sh,
        ]
    };

    let wsl_distro = {
        let cfg = state.config.lock().unwrap_or_else(|e| e.into_inner());
        cfg.shell.wsl_distro.clone()
    };
    let app_out = app.clone();
    let app_exit = app;
    state
        .host_pty
        .open_scoped_or_attach(
            &session_key,
            "host_local",
            None,
            Some(docker_args),
            cols.unwrap_or(100),
            rows.unwrap_or(28),
            &state.handler_home(),
            state.gateway.secrets.as_ref(),
            &wsl_distro,
            move |ev| {
                let _ = app_out.emit("handler://host-pty-output", ev);
            },
            move |ev| {
                let _ = app_exit.emit("handler://host-pty-exit", ev);
            },
        )
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn docker_kill_container(
    state: State<'_, DesktopState>,
    container_id: String,
) -> Result<(), String> {
    state
        .docker_kill_container(&container_id)
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn docker_remove_image(
    state: State<'_, DesktopState>,
    image_ref: String,
) -> Result<(), String> {
    state.docker_remove_image(&image_ref).await.map_err(err_str)
}

// ---- KB v2 & CVE MCP Settings Commands ----

#[tauri::command]
pub async fn kb_get_tree(
    state: State<'_, DesktopState>,
    rel_dir: Option<String>,
    depth: Option<usize>,
) -> Result<Vec<handler_mcp::KbTreeNode>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<handler_mcp::KbTreeNode>, String> {
    state
        .kb_get_tree(rel_dir.as_deref(), depth.unwrap_or(4))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_paste_image(
    state: State<'_, DesktopState>,
    doc_rel_path: String,
    ext: Option<String>,
    content_base64: String,
) -> Result<String, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<String, String> {
    state
        .kb_paste_image(&doc_rel_path, ext.as_deref().unwrap_or("png"), &content_base64)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub fn cve_get_settings(state: State<'_, DesktopState>) -> crate::state::CveSettingsDto {
    state.cve_get_settings()
}

#[tauri::command]
pub async fn cve_set_settings(
    state: State<'_, DesktopState>,
    request: crate::state::UpdateCveSettingsRequest,
) -> Result<crate::state::CveSettingsDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::CveSettingsDto, String> {
    state.cve_set_settings(request).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn write_workspace_file(
    state: State<'_, DesktopState>,
    workspace_path: String,
    rel_path: String,
    content: String,
) -> Result<WorkspaceFileDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<WorkspaceFileDto, String> {
    state
        .write_workspace_file(&PathBuf::from(workspace_path), &rel_path, &content)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn create_workspace_entry(
    state: State<'_, DesktopState>,
    workspace_path: String,
    rel_path: String,
    is_dir: bool,
) -> Result<WorkspaceFileDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<WorkspaceFileDto, String> {
    state
        .create_workspace_entry(&PathBuf::from(workspace_path), &rel_path, is_dir)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn read_about_file(
    state: State<'_, DesktopState>,
    kind: String,
) -> Result<(String, String), String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<(String, String), String> {
    state.read_about_file(&kind).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn save_about_file(
    state: State<'_, DesktopState>,
    kind: String,
    content: String,
) -> Result<String, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<String, String> {
    state.save_about_file(&kind, &content).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn update_about_paths(
    state: State<'_, DesktopState>,
    config_dir: Option<String>,
    config_path: Option<String>,
    log_file_path: Option<String>,
) -> Result<AboutInfoDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<AboutInfoDto, String> {
    state
        .update_about_paths(config_dir, config_path, log_file_path)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn list_run_background_tasks(
    state: State<'_, DesktopState>,
    run_id: String,
) -> Result<Vec<crate::state::BackgroundTaskDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<crate::state::BackgroundTaskDto>, String> {
    Ok(state.list_run_background_tasks(&run_id))
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn start_run_background_task(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
    host_env: Option<String>,
    title: Option<String>,
    command: String,
    timeout_secs: Option<u64>,
) -> Result<crate::state::BackgroundTaskDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::BackgroundTaskDto, String> {
    let ws = handler_core::Workspace::open(&PathBuf::from(&workspace_path)).map_err(err_str)?;
    state
        .spawn_background_shell_task(
            &ws,
            &run_id,
            host_env.as_deref().unwrap_or("wsl_kali"),
            title.as_deref(),
            &command,
            timeout_secs,
        )
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn get_background_task_output(
    state: State<'_, DesktopState>,
    task_id: String,
) -> Result<String, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<String, String> {
    state.get_background_task_output(&task_id).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn cancel_background_task(
    state: State<'_, DesktopState>,
    task_id: String,
) -> Result<(), String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
    state.cancel_background_task(&task_id).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn inject_run_user_message(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
    content: String,
) -> Result<crate::state::InjectedUserMessageDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::InjectedUserMessageDto, String> {
    state
        .inject_run_user_message(&PathBuf::from(&workspace_path), &run_id, &content)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn list_pending_user_injections(
    state: State<'_, DesktopState>,
    run_id: String,
) -> Result<Vec<crate::state::InjectedUserMessageDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<crate::state::InjectedUserMessageDto>, String> {
    Ok(state.list_pending_user_injections(&run_id))
})
        .await
        .map_err(err_str)?
}

// ---- v0.6.7 Master Asset Graph, Composer Attachments & KB Self-Evolution Commands ----

#[tauri::command]
pub async fn asset_graph_get(
    state: State<'_, DesktopState>,
    workspace_path: String,
) -> Result<crate::state::AssetGraphViewDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::AssetGraphViewDto, String> {
    state
        .asset_graph_get(&PathBuf::from(workspace_path))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn asset_graph_get_all(
    state: State<'_, DesktopState>,
    mode_filter: Option<String>,
) -> Result<crate::state::AssetGraphViewDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::AssetGraphViewDto, String> {
        state
            .asset_graph_get_all(mode_filter.as_deref())
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn asset_graph_summary(
    state: State<'_, DesktopState>,
    workspace_path: String,
) -> Result<handler_core::AssetGraphSummary, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_core::AssetGraphSummary, String> {
    state
        .asset_graph_summary(&PathBuf::from(workspace_path))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn asset_node_upsert(
    state: State<'_, DesktopState>,
    workspace_path: String,
    request: crate::state::UpsertAssetNodeRequest,
) -> Result<handler_core::AssetNodeRecord, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_core::AssetNodeRecord, String> {
    state
        .asset_node_upsert(&PathBuf::from(workspace_path), request)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn asset_node_update_manual(
    state: State<'_, DesktopState>,
    workspace_path: String,
    request: crate::state::ManualUpdateAssetNodeRequest,
) -> Result<handler_core::AssetNodeRecord, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_core::AssetNodeRecord, String> {
    state
        .asset_node_update_manual(&PathBuf::from(workspace_path), request)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn asset_node_delete(
    state: State<'_, DesktopState>,
    workspace_path: String,
    asset_id: String,
) -> Result<bool, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<bool, String> {
    state
        .asset_node_delete(&PathBuf::from(workspace_path), &asset_id)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn asset_anchor_override_severity(
    state: State<'_, DesktopState>,
    workspace_path: String,
    anchor_id: String,
    severity: String,
) -> Result<bool, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<bool, String> {
    state
        .asset_anchor_override_severity(&PathBuf::from(workspace_path), &anchor_id, &severity)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn asset_import_batch(
    state: State<'_, DesktopState>,
    workspace_path: String,
    format: String,
    content: String,
) -> Result<crate::state::AssetImportResultDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::AssetImportResultDto, String> {
    state
        .asset_import_batch(&PathBuf::from(workspace_path), &format, &content)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn traffic_read_pair(
    state: State<'_, DesktopState>,
    workspace_path: String,
    traffic_id: String,
) -> Result<crate::state::TrafficPairDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::TrafficPairDto, String> {
    state
        .traffic_read_pair(&PathBuf::from(workspace_path), &traffic_id)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn upload_composer_attachment(
    state: State<'_, DesktopState>,
    workspace_path: Option<String>,
    file_name: String,
    content_base64: String,
) -> Result<handler_core::ChatAttachmentItem, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let ws = workspace_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        state
            .upload_composer_attachment(ws.as_deref(), &file_name, &content_base64)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn upload_attachment_chunk(
    state: State<'_, DesktopState>,
    upload_id: String,
    chunk_index: u32,
    content_base64: String,
) -> Result<u64, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .upload_attachment_chunk(&upload_id, chunk_index, &content_base64)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn finalize_chunked_attachment(
    state: State<'_, DesktopState>,
    upload_id: String,
    workspace_path: Option<String>,
    file_name: String,
) -> Result<handler_core::ChatAttachmentItem, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let ws = workspace_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        state
            .finalize_chunked_attachment(&upload_id, ws.as_deref(), &file_name)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn stage_local_attachment_paths(
    state: State<'_, DesktopState>,
    workspace_path: Option<String>,
    source_paths: Vec<String>,
) -> Result<Vec<handler_core::ChatAttachmentItem>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let ws = workspace_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        state
            .stage_local_attachment_paths(ws.as_deref(), source_paths)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn stage_workspace_files_from_paths(
    state: State<'_, DesktopState>,
    workspace_path: String,
    source_paths: Vec<String>,
) -> Result<Vec<WorkspaceFileDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .stage_workspace_files_from_paths(&PathBuf::from(workspace_path), source_paths)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

/// Opens a native OS multi-file picker dialog (zero JS memory copy; supports large CTF/PDF/firmware files).
#[tauri::command]
pub async fn pick_local_files_dialog(title: Option<String>) -> Result<Vec<String>, String> {
    let dialog_title = title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("选择要上传的文件")
        .replace('\'', "");
    tokio::task::spawn_blocking(move || -> Result<Vec<String>, String> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let ps_script = format!(
                "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
                 Add-Type -AssemblyName System.Windows.Forms | Out-Null; \
                 $owner = New-Object System.Windows.Forms.Form; \
                 $owner.TopMost = $true; \
                 $dlg = New-Object System.Windows.Forms.OpenFileDialog; \
                 $dlg.Title = '{dialog_title}'; \
                 $dlg.Filter = 'All Files (*.*)|*.*'; \
                 $dlg.Multiselect = $true; \
                 $dlg.CheckFileExists = $true; \
                 if ($dlg.ShowDialog($owner) -eq [System.Windows.Forms.DialogResult]::OK) {{ \
                   foreach ($f in $dlg.FileNames) {{ [Console]::Out.WriteLine($f) }} \
                 }} \
                 $owner.Dispose()"
            );
            let output = std::process::Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-STA",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    &ps_script,
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .map_err(|e| format!("打开系统文件选择器失败: {e}"))?;
            let stdout = String::from_utf8_lossy(&output.stdout);
            let paths: Vec<String> = stdout
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect();
            Ok(paths)
        }
        #[cfg(not(windows))]
        {
            let output = std::process::Command::new("zenity")
                .args([
                    "--file-selection",
                    "--multiple",
                    "--separator=\n",
                    &format!("--title={dialog_title}"),
                ])
                .output()
                .map_err(|_| "native_dialog_unavailable".to_string())?;
            if !output.status.success() {
                return Ok(Vec::new());
            }
            let stdout = String::from_utf8_lossy(&output.stdout);
            Ok(stdout
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect())
        }
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_evolution_list_proposals(
    state: State<'_, DesktopState>,
    status_filter: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<handler_store::KbEvolutionProposalRecord>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<handler_store::KbEvolutionProposalRecord>, String> {
    state
        .kb_evolution_list_proposals(status_filter.as_deref(), limit.unwrap_or(50))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_evolution_stage_proposal(
    state: State<'_, DesktopState>,
    input: crate::state::StageKbEvolutionInput,
) -> Result<handler_store::KbEvolutionProposalRecord, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_store::KbEvolutionProposalRecord, String> {
    state.kb_evolution_stage_proposal(input).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_evolution_approve(
    state: State<'_, DesktopState>,
    proposal_id: String,
    edited_content: Option<String>,
    workspace_path: Option<String>,
) -> Result<handler_brain::KbApplyResult, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<handler_brain::KbApplyResult, String> {
    let ws = workspace_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    state
        .kb_evolution_approve(&proposal_id, edited_content.as_deref(), ws.as_deref())
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_evolution_reject(
    state: State<'_, DesktopState>,
    proposal_id: String,
    reason: String,
) -> Result<bool, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<bool, String> {
    state
        .kb_evolution_reject(&proposal_id, &reason)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn kb_evolution_rollback(
    state: State<'_, DesktopState>,
    proposal_id: String,
) -> Result<bool, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<bool, String> {
    state.kb_evolution_rollback(&proposal_id).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn evolution_get_skillopt_telemetry(
    state: State<'_, DesktopState>,
    limit: Option<usize>,
) -> Result<Vec<handler_brain::SkillOptTelemetrySummary>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<handler_brain::SkillOptTelemetrySummary>, String> {
    state
        .evolution_get_skillopt_telemetry(limit.unwrap_or(100))
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

// ---- v0.6.8 Asset Graph Extensions, Scoring Policy, Unified Slash Commands, Memory CRUD & Layout ----

#[tauri::command]
pub async fn asset_anchor_human_verify(
    state: State<'_, DesktopState>,
    workspace_path: String,
    anchor_id: String,
    decision: String,
) -> Result<bool, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || {
        st.asset_anchor_human_verify(Path::new(&workspace_path), &anchor_id, &decision)
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
pub async fn set_asset_manual_override(
    state: State<'_, DesktopState>,
    workspace_path: String,
    asset_id: String,
    manual_override: bool,
) -> Result<handler_core::AssetNodeRecord, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || {
        st.set_asset_manual_override(Path::new(&workspace_path), &asset_id, manual_override)
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
pub async fn update_asset_business_tier(
    state: State<'_, DesktopState>,
    workspace_path: String,
    asset_id: String,
    business_tier: String,
) -> Result<handler_core::AssetNodeRecord, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || {
        st.update_asset_business_tier(Path::new(&workspace_path), &asset_id, &business_tier)
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
pub async fn generate_src_report(
    state: State<'_, DesktopState>,
    workspace_path: String,
    asset_id: String,
    anchor_id: Option<String>,
) -> Result<crate::state::GeneratedSrcReportDto, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || {
        st.generate_src_report(Path::new(&workspace_path), &asset_id, anchor_id.as_deref())
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
pub async fn honeypot_action(
    state: State<'_, DesktopState>,
    workspace_path: String,
    asset_id: String,
    action: String,
    run_id: Option<String>,
) -> Result<handler_core::AssetNodeRecord, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || {
        st.honeypot_action(Path::new(&workspace_path), &asset_id, &action, run_id.as_deref())
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
pub async fn import_project_policy_pdf(
    state: State<'_, DesktopState>,
    workspace_path: String,
    file_path: Option<String>,
    file_name: Option<String>,
    content_base64: Option<String>,
) -> Result<crate::state::ImportPolicyResultDto, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || {
        st.import_project_policy_pdf(
            Path::new(&workspace_path),
            file_path.as_deref(),
            file_name.as_deref(),
            content_base64.as_deref(),
        )
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
pub async fn get_project_policy(
    state: State<'_, DesktopState>,
    workspace_path: String,
) -> Result<Option<handler_core::ScoringPolicy>, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.get_project_policy(Path::new(&workspace_path)))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn save_project_policy(
    state: State<'_, DesktopState>,
    workspace_path: String,
    policy: handler_core::ScoringPolicy,
) -> Result<handler_core::ScoringPolicy, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.save_project_policy(Path::new(&workspace_path), policy))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn set_prompt_profile(
    state: State<'_, DesktopState>,
    workspace_path: String,
    profile: String,
    run_id: Option<String>,
) -> Result<String, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<String, String> {
    state
        .set_prompt_profile(Path::new(&workspace_path), &profile, run_id.as_deref())
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub fn get_prompt_profile(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: Option<String>,
) -> String {
    state.get_prompt_profile(Path::new(&workspace_path), run_id.as_deref())
}

#[tauri::command]
pub async fn execute_slash_command(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: Option<String>,
    raw_command: String,
    target: Option<String>,
    goal: Option<String>,
    model_label: Option<String>,
    group_name: Option<String>,
) -> Result<crate::state::SlashCommandResultDto, String> {
    state
        .execute_slash_command(
            Path::new(&workspace_path),
            run_id.as_deref(),
            &raw_command,
            target.as_deref(),
            goal.as_deref(),
            model_label.as_deref(),
            group_name.as_deref(),
        )
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn mount_session_mcp(
    state: State<'_, DesktopState>,
    run_id: String,
    server_name: String,
    workspace_path: Option<String>,
) -> Result<crate::state::SessionMcpMountResultDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::SessionMcpMountResultDto, String> {
    state
        .mount_session_mcp(
            &run_id,
            &server_name,
            workspace_path.as_deref().map(Path::new),
        )
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn unmount_session_mcp(
    state: State<'_, DesktopState>,
    run_id: String,
    server_name: String,
    workspace_path: Option<String>,
) -> Result<Vec<String>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state.unmount_session_mcp(
            &run_id,
            &server_name,
            workspace_path.as_deref().map(Path::new),
        )
    })
    .await
    .map_err(err_str)
}

#[tauri::command]
pub async fn truncate_chat_turn(
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
    message_id: String,
) -> Result<usize, String> {
    let _state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<usize, String> {
        let ws = handler_core::Workspace::open(Path::new(&workspace_path)).map_err(err_str)?;
        let store = handler_store::GraphStore::open(&ws.graph_db_path()).map_err(err_str)?;
        let removed = store
            .truncate_chat_from_message(&run_id, &message_id)
            .map_err(err_str)?;
        Ok(removed)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn stage_workspace_folder_from_path(
    state: State<'_, DesktopState>,
    workspace_path: String,
    subdir: Option<String>,
    source_dir: String,
) -> Result<Vec<crate::state::WorkspaceFileDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<Vec<crate::state::WorkspaceFileDto>, String> {
        state
            .stage_workspace_folder_from_path(
                Path::new(&workspace_path),
                subdir.as_deref(),
                Path::new(&source_dir),
            )
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub fn list_mounted_session_mcps(
    state: State<'_, DesktopState>,
    run_id: String,
) -> Vec<String> {
    state.list_mounted_session_mcps(&run_id)
}

#[tauri::command]
pub async fn update_memory_item(
    state: State<'_, DesktopState>,
    request: crate::state::UpdateMemoryItemRequest,
) -> Result<handler_brain::SharedMemoryRecord, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.update_memory_item(request))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn migrate_project_to_v068(
    state: State<'_, DesktopState>,
    workspace_path: String,
) -> Result<crate::state::ProjectLayoutMigrationResultDto, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.migrate_project_to_v068(Path::new(&workspace_path)))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
pub async fn get_project_layout_status(
    state: State<'_, DesktopState>,
    workspace_path: String,
) -> Result<crate::state::ProjectLayoutStatusDto, String> {
    let st = state.clone_lightweight_for_swarm();
    tokio::task::spawn_blocking(move || st.get_project_layout_status(Path::new(&workspace_path)))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

// ---- Embedded Hacker Browser (Persistent Proxy + WebView2 Cookie Manager) ----

#[tauri::command]
pub async fn hacker_browser_get_state(
    state: State<'_, DesktopState>,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> crate::state::HackerBrowserStateDto {
    state.hacker_browser_state()
})
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn hacker_browser_open_or_sync(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    url: Option<String>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    visible: bool,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::HackerBrowserStateDto, String> {
    state
        .hacker_browser_open_or_sync(&app, url, x, y, width, height, visible)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_hide(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::HackerBrowserStateDto, String> {
    state.hacker_browser_hide(&app).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_navigate(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    url: String,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::HackerBrowserStateDto, String> {
    state.hacker_browser_navigate(&app, &url).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_action(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    action: String,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::HackerBrowserStateDto, String> {
    state.hacker_browser_action(&app, &action).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_set_proxy(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    proxy_mode: String,
    custom_proxy_url: Option<String>,
    upstream_proxy_url: Option<String>,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::HackerBrowserStateDto, String> {
    state
        .hacker_browser_set_proxy(&app, &proxy_mode, custom_proxy_url, upstream_proxy_url)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_get_cookies(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    url: Option<String>,
) -> Result<crate::state::HackerBrowserCookiesResultDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<crate::state::HackerBrowserCookiesResultDto, String> {
    state.hacker_browser_get_cookies(&app, url).map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_sync_cookies_to_workspace(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    workspace_path: String,
    url: Option<String>,
) -> Result<String, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<String, String> {
    state
        .hacker_browser_sync_cookies_to_workspace(&app, Path::new(&workspace_path), url)
        .map_err(err_str)
})
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub fn hacker_browser_get_proxy_log(
    state: State<'_, DesktopState>,
    limit: Option<usize>,
) -> Vec<crate::state::HackerProxyEntryDto> {
    state.hacker_browser_proxy_log(limit.unwrap_or(100))
}

#[tauri::command]
pub fn hacker_browser_clear_proxy_log(state: State<'_, DesktopState>) -> bool {
    state.hacker_browser_clear_proxy_log();
    true
}

#[tauri::command]
pub async fn hacker_browser_set_zoom(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    scale_factor: f64,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || state.hacker_browser_set_zoom(&app, scale_factor).map_err(err_str))
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_find_in_page(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    query: String,
    forward: Option<bool>,
) -> Result<bool, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_find_in_page(&app, &query, forward.unwrap_or(true))
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_set_device_mode(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    preset: String,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state.hacker_browser_set_device_mode(&app, &preset).map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_capture_screenshot(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    workspace_path: Option<String>,
) -> Result<crate::state::BrowserScreenshotResultDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_capture_screenshot(&app, workspace_path)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_clear_browsing_data(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    request: crate::state::ClearBrowsingDataRequestDto,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_clear_browsing_data(&app, request)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_get_settings(
    state: State<'_, DesktopState>,
) -> Result<crate::state::HackerBrowserConfig, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || state.hacker_browser_get_settings())
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn hacker_browser_update_settings(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    settings: crate::state::HackerBrowserConfig,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_update_settings(&app, settings)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_list_history(
    state: State<'_, DesktopState>,
    limit: Option<usize>,
) -> Result<Vec<crate::state::BrowserHistoryEntryDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || state.hacker_browser_list_history(limit.unwrap_or(150)))
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn hacker_browser_delete_history_item(
    state: State<'_, DesktopState>,
    id: String,
) -> Result<Vec<crate::state::BrowserHistoryEntryDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || state.hacker_browser_delete_history_item(&id))
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn hacker_browser_clear_history(state: State<'_, DesktopState>) -> Result<bool, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state.hacker_browser_clear_history();
        true
    })
    .await
    .map_err(err_str)
}

#[tauri::command]
pub async fn hacker_browser_list_downloads(
    state: State<'_, DesktopState>,
    limit: Option<usize>,
) -> Result<Vec<crate::state::BrowserDownloadEntryDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || state.hacker_browser_list_downloads(limit.unwrap_or(100)))
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn hacker_browser_clear_downloads(state: State<'_, DesktopState>) -> Result<bool, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state.hacker_browser_clear_downloads();
        true
    })
    .await
    .map_err(err_str)
}

#[tauri::command]
pub async fn hacker_browser_detect_external_profiles(
    state: State<'_, DesktopState>,
) -> Result<Vec<crate::state::ExternalBrowserProfileDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || state.hacker_browser_detect_external_profiles())
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn hacker_browser_import_browser_data(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    request: crate::state::BrowserImportRequestDto,
) -> Result<crate::state::BrowserImportResultDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_import_browser_data(&app, request)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_import_cookies_raw(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    raw_text: String,
    target_url: Option<String>,
) -> Result<usize, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_import_cookies_raw(&app, &raw_text, target_url)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_cdp_call(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    method: String,
    params_json: Option<String>,
) -> Result<serde_json::Value, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_cdp_call(&app, &method, params_json)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_delete_download_item(
    state: State<'_, DesktopState>,
    id: String,
) -> Result<Vec<crate::state::BrowserDownloadEntryDto>, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || state.hacker_browser_delete_download_item(&id))
        .await
        .map_err(err_str)
}

#[tauri::command]
pub async fn hacker_browser_add_extension(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    dir_path: String,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_add_extension(&app, &dir_path)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_remove_extension(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    id: String,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_remove_extension(&app, &id)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_update_extension(
    state: State<'_, DesktopState>,
    id: String,
    enabled: Option<bool>,
    pinned: Option<bool>,
    shortcut: Option<String>,
) -> Result<crate::state::HackerBrowserStateDto, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_update_extension(&id, enabled, pinned, shortcut)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_devtools_eval(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    expression: String,
) -> Result<serde_json::Value, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_devtools_eval(&app, &expression)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_devtools_snapshot(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
) -> Result<serde_json::Value, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_devtools_snapshot(&app)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_quick_frame(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
) -> Result<String, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || state.hacker_browser_quick_frame(&app).map_err(err_str))
        .await
        .map_err(err_str)?
}

#[tauri::command]
pub async fn hacker_browser_devtools_cdp(
    app: tauri::AppHandle,
    state: State<'_, DesktopState>,
    method: String,
    params_json: Option<String>,
) -> Result<serde_json::Value, String> {
    let state = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        state
            .hacker_browser_devtools_cdp(&app, &method, params_json)
            .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

// ---- v0.7.1 Real-Data 7-Category CTF Board & Editable Prompt Profile Overlays ----

#[tauri::command]
pub async fn get_ctf_board_snapshot(
    workspace_path: String,
) -> Result<handler_core::CtfBoardSnapshot, String> {
    tokio::task::spawn_blocking(move || {
        let root = PathBuf::from(&workspace_path);
        handler_core::CtfLedger::read_board_snapshot(&root).map_err(err_str)
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn get_prompt_profile_overlay(_profile: String) -> Result<String, String> {
    Ok(handler_prompt::subagent_role_prompt("mainagent")
        .unwrap_or("")
        .to_string())
}

#[tauri::command]
pub async fn save_prompt_profile_overlay(_profile: String, _content: String) -> Result<String, String> {
    Err("双档提示词已于 v0.9.1 废弃，请在智能体中心编辑单一 Prompt Runtime 角色提示词。".to_string())
}

// ---- v0.8.0 /btw Companion Side Chat, Cluster Control, Two-Level Browser State & Human Writeup ----

fn truncate_utf8_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars).collect();
    out.push_str("…(truncated)");
    out
}

fn load_matching_skills_for_side_chat(
    state: &DesktopState,
    question: &str,
) -> Vec<(String, String)> {
    let q_low = question.to_ascii_lowercase();
    let mut candidate_dirs: Vec<PathBuf> = vec![
        state.user_skills_dir.clone(),
        state.skills_dir.clone(),
        state.skills_dir.join("builtin"),
        state.handler_home().join("skills"),
        state.handler_home().join("skills").join("builtin"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidate_dirs.push(dir.join("skills"));
            candidate_dirs.push(dir.join("skills").join("builtin"));
        }
    }

    let wants_wp = q_low.contains("wp")
        || q_low.contains("writeup")
        || question.contains("人工")
        || question.contains("报告")
        || question.contains("复现");

    let mut loaded: Vec<(String, String)> = Vec::new();
    let mut seen_slugs = std::collections::HashSet::new();

    for root in candidate_dirs {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for ent in entries.flatten() {
            let path = ent.path();
            if !path.is_dir() {
                continue;
            }
            let slug = ent.file_name().to_string_lossy().to_string();
            let slug_low = slug.to_ascii_lowercase();
            if seen_slugs.contains(&slug_low) {
                continue;
            }
            let skill_md = path.join("SKILL.md");
            if !skill_md.is_file() {
                continue;
            }
            let matched = (wants_wp && slug_low == "writeup-human-craft")
                || q_low.contains(&slug_low)
                || q_low.contains(&slug_low.replace('-', " "));
            if matched {
                if let Ok(text) = std::fs::read_to_string(&skill_md) {
                    seen_slugs.insert(slug_low);
                    loaded.push((slug, truncate_utf8_chars(&text, 10_000)));
                    if loaded.len() >= 2 {
                        return loaded;
                    }
                }
            }
        }
    }
    loaded
}

fn read_mentioned_workspace_files(ws_root: &Path, question: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let Ok(canon_root) = std::fs::canonicalize(ws_root) else {
        return out;
    };
    for token in question.split(|c: char| {
        c.is_whitespace() || matches!(c, ',' | '，' | ']' | ')' | ';' | '"' | '\'')
    }) {
        let Some(raw_rel) = token.strip_prefix('@') else {
            continue;
        };
        let rel = raw_rel.trim_matches(|c: char| matches!(c, '`' | '.' | ':' | '[' | '('));
        if rel.is_empty() || seen.contains(rel) {
            continue;
        }
        let cand = ws_root.join(rel);
        if !cand.is_file() {
            continue;
        }
        if let Ok(canon_file) = std::fs::canonicalize(&cand) {
            if !canon_file.starts_with(&canon_root) {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&canon_file) {
                let text = String::from_utf8_lossy(&bytes);
                seen.insert(rel.to_string());
                out.push((rel.to_string(), truncate_utf8_chars(&text, 14_000)));
                if out.len() >= 4 {
                    break;
                }
            }
        }
    }
    out
}

#[tauri::command]
pub async fn side_chat_ask(
    app: AppHandle,
    state: State<'_, DesktopState>,
    workspace_path: String,
    run_id: String,
    question: String,
    model: Option<String>,
    plan_summary: Option<String>,
    execution_mode: Option<String>,
    reasoning_effort: Option<String>,
    context_budget: Option<String>,
    prompt_profile: Option<String>,
) -> Result<handler_runtime::SideChatMessage, String> {
    let clean_question = question.trim().to_string();
    if clean_question.is_empty() {
        return Err("侧聊问题不能为空".to_string());
    }

    // Strip any accidental metadata suffix like " (solo/xhigh/1M/minimal)" from model label
    let clean_model = model
        .as_deref()
        .map(|s| s.split(" (").next().unwrap_or(s).trim().to_string())
        .filter(|s| !s.is_empty());

    let effort = match reasoning_effort
        .as_deref()
        .unwrap_or("high")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "low" => handler_core::ReasoningEffort::Low,
        "medium" => handler_core::ReasoningEffort::Medium,
        "xhigh" => handler_core::ReasoningEffort::XHigh,
        "max" => handler_core::ReasoningEffort::Max,
        _ => handler_core::ReasoningEffort::High,
    };

    let cfg = state
        .config
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let default_group = cfg
        .agent_groups
        .keys()
        .next()
        .cloned()
        .unwrap_or_else(|| "offline_solo".to_string());
    let req = LaunchTaskRequest {
        workspace_path: workspace_path.clone(),
        group_name: default_group,
        tier: "tier1".to_string(),
        model_label: clean_model.clone(),
        ..Default::default()
    };
    let target = crate::agent::resolve_llm_target(&state, &cfg, &req, effort)?;

    // Gather read-only workspace / main-thread / blackboard / skill / attachment context off the async worker
    let st_bg = state.clone_lightweight_for_swarm();
    let ws_bg = workspace_path.clone();
    let run_bg = run_id.clone();
    let q_bg = clean_question.clone();
    let plan_bg = plan_summary.clone().unwrap_or_default();
    let side_chat = state.side_chat.clone();
    let side_chat_bg = side_chat.clone();

    let (snap, main_transcript, attached_files, matched_skills, prior_side_history) =
        tokio::task::spawn_blocking(move || {
            let mut artifact_paths = Vec::new();
            let mut attached = Vec::new();
            let ws_path_ref = Path::new(&ws_bg);
            if let Ok(ws) = handler_core::Workspace::open(ws_path_ref) {
                let dir = ws.run_artifacts_dir(&run_bg);
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    for entry in rd.flatten().take(24) {
                        if entry.path().is_file() {
                            if let Ok(rel) = entry.path().strip_prefix(ws.root()) {
                                artifact_paths.push(rel.to_string_lossy().replace('\\', "/"));
                            }
                        }
                    }
                }
                attached = read_mentioned_workspace_files(ws.root(), &q_bg);
            }

            let main_msgs = st_bg
                .list_chat_messages(ws_path_ref, &run_bg)
                .unwrap_or_default();
            let mut transcript_parts = Vec::new();
            let mut total_chars = 0usize;
            for m in main_msgs.iter().rev().take(12).rev() {
                if total_chars >= 18_000 {
                    break;
                }
                let role = if m.role == "user" { "用户" } else { "主Agent" };
                let snippet = truncate_utf8_chars(m.content.trim(), 2_200);
                if snippet.is_empty() {
                    continue;
                }
                total_chars += snippet.chars().count();
                transcript_parts.push(format!("[{role}]\n{snippet}"));
            }

            let blackboard_facts: Vec<String> = side_chat_bg
                .list_blackboard(&run_bg)
                .into_iter()
                .map(|f| f.fact)
                .collect();
            let skills = load_matching_skills_for_side_chat(&st_bg, &q_bg);
            let prior = side_chat_bg.list_messages(&run_bg);

            let snap = handler_runtime::SideChatContextSnapshot {
                thread_id: run_bg,
                blackboard_facts,
                plan_summary: plan_bg,
                artifact_paths,
                active_model: clean_model.clone(),
            };
            (snap, transcript_parts.join("\n\n---\n\n"), attached, skills, prior)
        })
        .await
        .map_err(err_str)?;

    // Assemble system prompt with read-only main context + skills + attachments (ZERO main-thread pollution)
    let profile_note = if prompt_profile.as_deref() == Some("guided") {
        "当前提示词档位：引导模式（请分步骤清晰说明推理依据、关键验证点与可执行结论）。"
    } else {
        "当前提示词档位：精简模式（直接切入核心，精准高效、高质量输出，避免废话与模板套话）。"
    };
    let mode_note = execution_mode
        .as_deref()
        .map(|m| format!("侧聊执行模式：{m}"))
        .unwrap_or_else(|| "侧聊执行模式：solo".to_string());
    let ctx_note = context_budget
        .as_deref()
        .map(|c| format!("上下文窗口：{c}"))
        .unwrap_or_default();

    let mut sys_sections = vec![format!(
        "你是 Handler 的独立侧聊伴随助手（/btw Companion），与主对话共享只读上下文但不打断、不污染主对话历史。\n\
        请使用与用户一致的语言直接、专业、完整地回答用户问题或完成写作/分析任务，绝对不要敷衍或返回固定模板。\n\
        {profile_note} {mode_note} {ctx_note}"
    )];

    if !matched_skills.is_empty() {
        let mut sk_block = String::from("## 已自动加载的技能规范（请严格遵循）\n");
        for (slug, body) in &matched_skills {
            sk_block.push_str(&format!("\n### Skill: {slug}\n{body}\n"));
        }
        sys_sections.push(sk_block);
    }

    if !snap.blackboard_facts.is_empty() {
        let mut bb = String::from("## 共享黑板核实事实\n");
        for f in snap.blackboard_facts.iter().take(16) {
            bb.push_str(&format!("- {f}\n"));
        }
        sys_sections.push(bb);
    }

    if !snap.plan_summary.trim().is_empty() {
        sys_sections.push(format!("## 当前主线计划\n{}", snap.plan_summary.trim()));
    }

    if !main_transcript.trim().is_empty() {
        sys_sections.push(format!(
            "## 主对话只读上下文（用于引用事实、漏洞细节、证据与交付物）\n{main_transcript}"
        ));
    }

    if !snap.artifact_paths.is_empty() {
        sys_sections.push(format!(
            "## 当前运行交付物列表\n{}",
            snap.artifact_paths
                .iter()
                .map(|p| format!("- `{p}`"))
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }

    if !attached_files.is_empty() {
        let mut att_block = String::from("## 用户引用的工作区文件内容\n");
        for (path, content) in &attached_files {
            att_block.push_str(&format!("\n### `{path}`\n```\n{content}\n```\n"));
        }
        sys_sections.push(att_block);
    }

    let mut messages: Vec<serde_json::Value> = vec![serde_json::json!({
        "role": "system",
        "content": sys_sections.join("\n\n"),
    })];

    for m in prior_side_history.iter().rev().take(16).rev() {
        messages.push(serde_json::json!({
            "role": if m.role == "user" { "user" } else { "assistant" },
            "content": truncate_utf8_chars(&m.content, 6_000),
        }));
    }

    messages.push(serde_json::json!({
        "role": "user",
        "content": clean_question,
    }));

    let http = state.shared_http.clone();
    let cancel = tokio_util::sync::CancellationToken::new();
    let started = std::time::Instant::now();
    let stream_run_id = format!("sidechat_{run_id}");
    let emit_run_id = run_id.clone();
    let app_for_stream = app.clone();

    let mut on_stream_event = move |ev: TaskStreamEvent| match ev {
        TaskStreamEvent::ContentDelta { text, .. } if !text.is_empty() => {
            let _ = app_for_stream.emit(
                "handler://side-chat-delta",
                serde_json::json!({
                    "run_id": emit_run_id,
                    "kind": "content",
                    "text": text,
                }),
            );
        }
        TaskStreamEvent::ThoughtDelta { text, .. } if !text.is_empty() => {
            let _ = app_for_stream.emit(
                "handler://side-chat-delta",
                serde_json::json!({
                    "run_id": emit_run_id,
                    "kind": "thought",
                    "text": text,
                }),
            );
        }
        _ => {}
    };

    let out = crate::agent::call_openai_compat_stream(
        &http,
        &target,
        &messages,
        None,
        None,
        &stream_run_id,
        started,
        &cancel,
        &mut on_stream_event,
    )
    .await?;

    let final_answer = if !out.content.trim().is_empty() {
        out.content.trim().to_string()
    } else if !out.thinking.trim().is_empty() {
        out.thinking.trim().to_string()
    } else {
        return Err("侧聊模型未返回有效内容，请检查当前所选模型状态或重试。".to_string());
    };

    let used_model_label = format!("{}/{}", target.provider_id, target.model);
    let msg = side_chat.ask(
        &snap,
        &clean_question,
        Some(&used_model_label),
        Some(final_answer),
    );
    Ok(msg)
}

#[tauri::command]
pub async fn side_chat_list(
    state: State<'_, DesktopState>,
    run_id: String,
) -> Result<serde_json::Value, String> {
    Ok(serde_json::json!({
        "messages": state.side_chat.list_messages(&run_id),
        "blackboard": state.side_chat.list_blackboard(&run_id),
        "pending_steering": state.side_chat.pending_steering_directives(&run_id),
    }))
}

#[tauri::command]
pub async fn side_chat_steer_main(
    state: State<'_, DesktopState>,
    run_id: String,
    directive: String,
    message_id: Option<String>,
) -> Result<handler_runtime::SteeringDirective, String> {
    let steered = state
        .side_chat
        .steer_main(&run_id, &directive, message_id.as_deref());
    // Also mirror into Desktop's live user-injection queue if the run is active!
    if let Some(ws_path) = state
        .active_run_workspaces
        .lock()
        .ok()
        .and_then(|g| g.get(&run_id).cloned())
    {
        let _ = state.inject_run_user_message(
            &ws_path,
            &run_id,
            &format!("[/btw STEERING] {directive}"),
        );
    }
    Ok(steered)
}

#[tauri::command]
pub async fn side_chat_pin_blackboard(
    state: State<'_, DesktopState>,
    run_id: String,
    fact: String,
    evidence_path: Option<String>,
    message_id: Option<String>,
) -> Result<handler_runtime::BlackboardFact, String> {
    let pinned = state.side_chat.pin_blackboard(
        &run_id,
        &fact,
        "side_chat_btw",
        evidence_path,
        message_id.as_deref(),
    );
    state.cluster_control.upsert_challenge_fact(&run_id, &fact);
    Ok(pinned)
}

#[tauri::command]
pub async fn cluster_freeze_worker(
    state: State<'_, DesktopState>,
    worker_id: String,
    freeze: bool,
) -> Result<bool, String> {
    if freeze {
        state.cluster_control.freeze_worker(&worker_id);
    } else {
        state.cluster_control.unfreeze_worker(&worker_id);
    }
    Ok(state.cluster_control.is_worker_frozen(&worker_id))
}

#[tauri::command]
pub async fn cluster_pty_takeover_set(
    state: State<'_, DesktopState>,
    session_id: String,
    human_owned: bool,
) -> Result<bool, String> {
    state.cluster_control.set_pty_takeover(&session_id, human_owned);
    Ok(state.cluster_control.is_pty_human_owned(&session_id))
}

#[tauri::command]
pub async fn browser_snapshot_save(
    workspace_path: String,
    mut snapshot: handler_core::ThreadBrowserSnapshot,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let ws = handler_core::Workspace::open(Path::new(&workspace_path)).map_err(err_str)?;
        let saved =
            handler_core::BrowserStateManager::save_thread_snapshot(&ws, &mut snapshot)
                .map_err(err_str)?;
        Ok(saved.display().to_string())
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn browser_snapshot_restore(
    workspace_path: String,
    run_id: String,
) -> Result<serde_json::Value, String> {
    tokio::task::spawn_blocking(move || {
        let ws = handler_core::Workspace::open(Path::new(&workspace_path)).map_err(err_str)?;
        let snapshot =
            handler_core::BrowserStateManager::restore_thread_snapshot(&ws, &run_id)
                .map_err(err_str)?;
        let effective_cookies =
            handler_core::BrowserStateManager::effective_cookies_for_thread(&ws, &run_id)
                .map_err(err_str)?;
        Ok(serde_json::json!({
            "snapshot": snapshot,
            "effective_cookies": effective_cookies,
        }))
    })
    .await
    .map_err(err_str)?
}

#[tauri::command]
pub async fn generate_human_writeup(
    workspace_path: String,
    run_id: String,
    input: handler_core::WriteupInput,
    export_zip: Option<bool>,
) -> Result<handler_core::WriteupReproPack, String> {
    tokio::task::spawn_blocking(move || {
        let ws = handler_core::Workspace::open(Path::new(&workspace_path)).map_err(err_str)?;
        let out_dir = ws.run_artifacts_dir(&run_id).join("writeup");
        handler_core::HumanWriteupEngine::generate_and_verify(
            ws.root(),
            &out_dir,
            &input,
            export_zip.unwrap_or(true),
        )
        .map_err(err_str)
    })
    .await
    .map_err(err_str)?
}
