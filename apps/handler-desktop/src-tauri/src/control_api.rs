use std::collections::BTreeSet;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use handler_core::{ProjectMode, Workspace};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::commands::dispatch_task_with_app;
use crate::state::{DesktopState, LaunchTaskRequest};

#[derive(Clone)]
struct ControlApiState {
    app: AppHandle,
    desktop: DesktopState,
    v080: handler_server::V080ControlPlane,
}

#[derive(Debug, Deserialize)]
struct EnsureWorkspaceBody {
    slug: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    source_dir: Option<String>,
    #[serde(default)]
    default_host: Option<String>,
    #[serde(default)]
    project_mode: Option<String>,
    #[serde(default)]
    workspace_path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiLaunchTaskBody {
    workspace_path: String,
    #[serde(default)]
    run_id: Option<String>,
    #[serde(default)]
    client_run_id: Option<String>,
    #[serde(default)]
    target: String,
    #[serde(default)]
    goal: String,
    prompt: String,
    #[serde(default = "default_group_name")]
    group_name: String,
    #[serde(default = "default_tier")]
    tier: String,
    #[serde(default)]
    execution_mode: Option<String>,
    #[serde(default)]
    reasoning_effort: Option<String>,
    #[serde(default)]
    subagent: Option<String>,
    #[serde(default)]
    context_budget: Option<String>,
    #[serde(default)]
    model_label: Option<String>,
    #[serde(default)]
    host_env: Option<String>,
    #[serde(default)]
    jev_guard_mode: Option<String>,
    #[serde(default = "default_true")]
    goal_auto_active: bool,
    #[serde(default)]
    prompt_profile: Option<String>,
}

fn default_group_name() -> String {
    "deepseek".to_string()
}

fn default_tier() -> String {
    "tier3".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct TaskStatusQuery {
    workspace_path: String,
    run_id: String,
}

#[derive(Debug, Deserialize)]
struct CancelTaskBody {
    run_id: String,
    #[serde(default)]
    workspace_path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UiFocusBody {
    #[serde(default)]
    workspace_path: Option<String>,
    #[serde(default)]
    run_id: Option<String>,
}

#[derive(Debug, Serialize)]
struct TaskStatusResponse {
    run_id: String,
    workspace_path: String,
    task_dir: String,
    status: String,
    running: bool,
    message_count: usize,
    last_assistant_snippet: String,
    captured_flags: Vec<String>,
}

fn flag_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:flag|ctf|tsec|tsecbench)\{[A-Za-z0-9_\-!@#$%^&*+=.?:/]+\}")
            .expect("valid flag regex")
    })
}

fn extract_flags_from_text(text: &str, out: &mut BTreeSet<String>) {
    for m in flag_regex().find_iter(text) {
        let s = m.as_str().trim();
        let low = s.to_ascii_lowercase();
        if low.contains("example") || low.contains("...") || low.ends_with("{}") {
            continue;
        }
        out.insert(s.to_string());
    }
}

fn scan_dir_for_flags(dir: &Path, out: &mut BTreeSet<String>, budget: &mut usize) {
    if *budget == 0 || !dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if *budget == 0 {
            break;
        }
        let path = entry.path();
        if path.is_dir() {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            if name.starts_with('.') || name == "node_modules" || name == "target" {
                continue;
            }
            scan_dir_for_flags(&path, out, budget);
        } else if path.is_file() {
            *budget = budget.saturating_sub(1);
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.len() == 0 || meta.len() > 2 * 1024 * 1024 {
                continue;
            }
            if let Ok(bytes) = fs::read(&path) {
                let text = String::from_utf8_lossy(&bytes);
                extract_flags_from_text(&text, out);
            }
        }
    }
}

async fn handle_health() -> Json<Value> {
    Json(json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "mode": "desktop",
        "api": "handler-desktop-control-v1",
    }))
}

async fn handle_ensure_workspace(
    State(st): State<ControlApiState>,
    Json(body): Json<EnsureWorkspaceBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if let Some(ref ws_path_str) = body.workspace_path {
        let trimmed = ws_path_str.trim();
        if !trimmed.is_empty() {
            let ws_path = PathBuf::from(trimmed);
            if ws_path.is_dir() {
                if let Ok(mut ws) = Workspace::open(&ws_path) {
                    if let Some(ref pm) = body.project_mode {
                        let desired = ProjectMode::parse(pm);
                        if ws.config().project_mode != desired {
                            let _ = ws.set_project_mode(desired);
                        }
                    }
                    let summary = st
                        .desktop
                        .list_workspaces()
                        .unwrap_or_default()
                        .into_iter()
                        .find(|w| w.path.eq_ignore_ascii_case(trimmed));
                    if summary.is_none() {
                        // Ensure registered in workspace_registry.json
                        let _ = st.desktop.create_workspace_with_options(
                            &body.slug,
                            body.display_name.clone(),
                            body.source_dir.clone(),
                            body.default_host.clone(),
                            body.project_mode.clone(),
                        );
                    }
                    let _ = st.app.emit("handler://workspaces-updated", json!({ "path": trimmed }));
                    return Ok(Json(json!({
                        "ok": true,
                        "workspace": {
                            "slug": ws.config().project_slug,
                            "display_name": ws.config().effective_display_name(),
                            "path": ws.root().display().to_string(),
                            "project_mode": ws.config().project_mode.as_str(),
                            "default_host": ws.config().default_host,
                        }
                    })));
                }
            }
        }
    }

    match st.desktop.create_workspace_with_options(
        &body.slug,
        body.display_name,
        body.source_dir,
        body.default_host,
        body.project_mode,
    ) {
        Ok(dto) => {
            let _ = st
                .app
                .emit("handler://workspaces-updated", json!({ "path": dto.path }));
            Ok(Json(json!({ "ok": true, "workspace": dto })))
        }
        Err(err) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": err.to_string() })),
        )),
    }
}

async fn handle_launch_task(
    State(st): State<ControlApiState>,
    Json(body): Json<ApiLaunchTaskBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let ws_path = body.workspace_path.trim().to_string();
    if ws_path.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "workspace_path is required" })),
        ));
    }

    let run_id = body
        .client_run_id
        .clone()
        .or_else(|| body.run_id.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("run_{}", uuid::Uuid::new_v4().simple()));

    let task_dir = if let Ok(ws) = Workspace::open(Path::new(&ws_path)) {
        ws.ensure_task_work_dir(&run_id)
            .unwrap_or_else(|_| ws.task_work_dir(&run_id))
            .display()
            .to_string()
    } else {
        ws_path.clone()
    };

    let req = LaunchTaskRequest {
        workspace_path: ws_path.clone(),
        run_id: body.run_id,
        target: body.target,
        goal: body.goal.clone(),
        prompt: body.prompt,
        group_name: body.group_name,
        tier: body.tier,
        simulate: false,
        execution_mode: body.execution_mode.or_else(|| Some("master_worker".to_string())),
        reasoning_effort: body.reasoning_effort.or_else(|| Some("high".to_string())),
        subagent: body.subagent,
        context_budget: body.context_budget.or_else(|| Some("128K".to_string())),
        is_standalone: false,
        client_run_id: Some(run_id.clone()),
        model_label: body.model_label,
        host_env: body.host_env.or_else(|| Some("wsl_kali".to_string())),
        jev_guard_mode: body.jev_guard_mode,
        attachments: Vec::new(),
        goal_auto_active: body.goal_auto_active,
        prompt_profile: body.prompt_profile,
        mounted_mcp_servers: Vec::new(),
        plan_first: false,
    };

    let _ = st.app.emit(
        "handler://runs-updated",
        json!({
            "workspace_path": ws_path,
            "run_id": run_id,
            "running": true,
            "title": body.goal,
        }),
    );

    let app_bg = st.app.clone();
    let desktop_bg = st.desktop.clone();
    let ws_bg = ws_path.clone();
    let rid_bg = run_id.clone();
    tokio::spawn(async move {
        let res = dispatch_task_with_app(app_bg.clone(), desktop_bg, req).await;
        if let Err(ref e) = res {
            tracing::warn!(run_id = %rid_bg, error = %e, "control API background task ended with error");
        }
        let _ = app_bg.emit(
            "handler://runs-updated",
            json!({
                "workspace_path": ws_bg,
                "run_id": rid_bg,
                "running": false,
                "error": res.err(),
            }),
        );
    });

    Ok(Json(json!({
        "ok": true,
        "accepted": true,
        "run_id": run_id,
        "workspace_path": ws_path,
        "task_dir": task_dir,
    })))
}

async fn handle_task_status(
    State(st): State<ControlApiState>,
    Query(q): Query<TaskStatusQuery>,
) -> Result<Json<TaskStatusResponse>, (StatusCode, Json<Value>)> {
    let ws_path = PathBuf::from(q.workspace_path.trim());
    let running = st.desktop.is_run_active(&q.run_id);

    let run_status = st
        .desktop
        .list_runs(&ws_path)
        .ok()
        .and_then(|list| list.into_iter().find(|r| r.id == q.run_id))
        .map(|r| format!("{:?}", r.status).to_lowercase())
        .unwrap_or_else(|| {
            if running {
                "running".to_string()
            } else {
                "pending".to_string()
            }
        });

    let messages = st
        .desktop
        .list_chat_messages(&ws_path, &q.run_id)
        .unwrap_or_default();
    let message_count = messages.len();
    let mut flags = BTreeSet::new();
    let mut last_assistant_snippet = String::new();
    for m in &messages {
        extract_flags_from_text(&m.content, &mut flags);
        if let Some(ref th) = m.thinking {
            extract_flags_from_text(th, &mut flags);
        }
        if m.role == "assistant" && !m.content.trim().is_empty() {
            last_assistant_snippet = m.content.chars().take(280).collect();
        }
    }

    let task_dir_path = if let Ok(ws) = Workspace::open(&ws_path) {
        let dir = ws.task_work_dir(&q.run_id);
        let mut budget = 64usize;
        scan_dir_for_flags(&dir, &mut flags, &mut budget);
        let art = ws.run_artifacts_dir(&q.run_id);
        if art != dir {
            let mut art_budget = 64usize;
            scan_dir_for_flags(&art, &mut flags, &mut art_budget);
        }
        dir
    } else {
        ws_path.clone()
    };

    Ok(Json(TaskStatusResponse {
        run_id: q.run_id,
        workspace_path: q.workspace_path,
        task_dir: task_dir_path.display().to_string(),
        status: if running {
            "running".to_string()
        } else {
            run_status
        },
        running,
        message_count,
        last_assistant_snippet,
        captured_flags: flags.into_iter().collect(),
    }))
}

async fn handle_list_workspaces(
    State(st): State<ControlApiState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    match st.desktop.list_workspaces() {
        Ok(list) => Ok(Json(json!({ "ok": true, "workspaces": list }))),
        Err(err) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": err.to_string() })),
        )),
    }
}

async fn handle_ui_focus(
    State(st): State<ControlApiState>,
    Json(body): Json<UiFocusBody>,
) -> Json<Value> {
    if let Some(win) = st.app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
    if let Some(ref ws) = body.workspace_path {
        if !ws.trim().is_empty() {
            let _ = st.app.emit("handler://workspaces-updated", json!({ "path": ws }));
        }
    }
    let _ = st.app.emit(
        "handler://cli-focus-session",
        json!({
            "workspace_path": body.workspace_path,
            "run_id": body.run_id,
        }),
    );
    Json(json!({
        "ok": true,
        "focused": true,
        "workspace_path": body.workspace_path,
        "run_id": body.run_id,
    }))
}

async fn handle_cancel_task(
    State(st): State<ControlApiState>,
    Json(body): Json<CancelTaskBody>,
) -> Json<Value> {
    let cancelled = st.desktop.cancel_active_task(Some(&body.run_id)).await;
    let _ = st.app.emit(
        "handler://runs-updated",
        json!({
            "workspace_path": body.workspace_path.unwrap_or_default(),
            "run_id": body.run_id,
            "running": false,
            "cancelled": cancelled,
        }),
    );
    Json(json!({ "ok": true, "cancelled": cancelled }))
}

async fn handle_json_rpc(
    State(st): State<ControlApiState>,
    Json(body): Json<Value>,
) -> Json<Value> {
    let id = body.get("id").cloned().unwrap_or(Value::Null);
    let method = body
        .get("method")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let params = body.get("params").cloned().unwrap_or_else(|| json!({}));
    match st.v080.dispatch_v080(method, &params).await {
        Some(Ok(result)) => Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })),
        Some(Err(msg)) => Json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": msg } })),
        None => Json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("method not found: {method}") } })),
    }
}

/// Starts a strictly loopback-only (`127.0.0.1:6522`) HTTP Control + JSON-RPC 2.0 API for local CLI/benchmark runners
/// and unified single-core RPC traffic.
pub fn spawn_control_api(app: AppHandle, desktop: DesktopState, v080: handler_server::V080ControlPlane) {
    let port: u16 = std::env::var("HANDLER_CONTROL_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(6522);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let api_state = ControlApiState { app, desktop, v080 };

    tauri::async_runtime::spawn(async move {
        let router = Router::new()
            .route("/health", get(handle_health))
            .route("/rpc", post(handle_json_rpc))
            .route("/api/workspaces", get(handle_list_workspaces))
            .route("/api/workspaces/ensure", post(handle_ensure_workspace))
            .route("/api/tasks/launch", post(handle_launch_task))
            .route("/api/tasks/status", get(handle_task_status))
            .route("/api/tasks/cancel", post(handle_cancel_task))
            .route("/api/ui/focus", post(handle_ui_focus))
            .with_state(api_state);

        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => {
                tracing::info!(%addr, "Handler Desktop loopback Control API listening");
                if let Err(err) = axum::serve(listener, router).await {
                    tracing::warn!(error = %err, "Handler Desktop Control API exited");
                }
            }
            Err(err) => {
                tracing::warn!(%addr, error = %err, "Failed to bind Handler Desktop Control API");
            }
        }
    });
}
