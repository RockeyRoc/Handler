//! `handler-server` — Duplex JSON-RPC 2.0 App Server (Codex Paradigm, Handler v0.7.1).
//!
//! Exposes the standard lifecycle over `stdio`, `WebSocket` (`/ws/rpc`), HTTP (`/rpc`),
//! and local socket IPC:
//! `initialize` -> `thread/start|resume|list` -> `turn/start|interrupt` ->
//! `item/started|delta|completed` -> `approval/request|respond`.

use anyhow::Result;
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use handler_runtime::{
    ApprovalDecision, HandlerRuntime, PromptProfile, RuntimeClientSurface, TurnRequest,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

/// JSON-RPC 2.0 incoming request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    #[serde(default = "default_jsonrpc")]
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

fn default_jsonrpc() -> String {
    "2.0".to_string()
}

/// JSON-RPC 2.0 response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

/// JSON-RPC 2.0 error object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcResponse {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Value, code: i64, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(RpcError {
                code,
                message: message.into(),
                data: None,
            }),
        }
    }
}

/// Core JSON-RPC 2.0 dispatcher shared across stdio, WebSocket, HTTP, and local IPC transports.
#[derive(Clone)]
pub struct AppServer {
    pub runtime: Arc<HandlerRuntime>,
}

impl AppServer {
    pub fn new(runtime: Arc<HandlerRuntime>) -> Self {
        Self { runtime }
    }

    /// Dispatches a single JSON-RPC 2.0 request to `HandlerRuntime`.
    pub async fn dispatch(&self, req: RpcRequest) -> RpcResponse {
        let id = req.id.clone().unwrap_or(Value::Null);
        match req.method.as_str() {
            "initialize" => {
                let surface = parse_surface(
                    req.params
                        .get("surface")
                        .and_then(|v| v.as_str())
                        .unwrap_or("cli_tui"),
                );
                let manifest = self.runtime.capability_manifest(surface);
                RpcResponse::ok(
                    id,
                    json!({
                        "protocol": "handler-app-server/2.0",
                        "server_version": env!("CARGO_PKG_VERSION"),
                        "capabilities": manifest,
                    }),
                )
            }
            "runtime/capabilities" => {
                let surface = parse_surface(
                    req.params
                        .get("surface")
                        .and_then(|v| v.as_str())
                        .unwrap_or("desktop"),
                );
                RpcResponse::ok(
                    id,
                    serde_json::to_value(self.runtime.capability_manifest(surface))
                        .unwrap_or(Value::Null),
                )
            }
            "thread/start" => {
                let target = req
                    .params
                    .get("target")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let goal = req
                    .params
                    .get("goal")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Interactive Session");
                match self.runtime.start_thread(target, goal) {
                    Ok(summary) => RpcResponse::ok(
                        id,
                        serde_json::to_value(summary).unwrap_or(Value::Null),
                    ),
                    Err(e) => RpcResponse::err(id, -32000, e.to_string()),
                }
            }
            "thread/resume" => {
                let Some(thread_id) = req.params.get("thread_id").and_then(|v| v.as_str()) else {
                    return RpcResponse::err(id, -32602, "missing params.thread_id");
                };
                match self.runtime.resume_thread(thread_id) {
                    Ok(summary) => RpcResponse::ok(
                        id,
                        serde_json::to_value(summary).unwrap_or(Value::Null),
                    ),
                    Err(e) => RpcResponse::err(id, -32004, e.to_string()),
                }
            }
            "thread/list" => match self.runtime.list_threads() {
                Ok(list) => RpcResponse::ok(id, json!({ "threads": list })),
                Err(e) => RpcResponse::err(id, -32000, e.to_string()),
            },
            "turn/start" => {
                let thread_id = req
                    .params
                    .get("thread_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let prompt = req
                    .params
                    .get("prompt")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if thread_id.is_empty() {
                    return RpcResponse::err(id, -32602, "missing params.thread_id");
                }
                let profile = match req.params.get("prompt_profile").and_then(|v| v.as_str()) {
                    Some("guided") => PromptProfile::Guided,
                    _ => PromptProfile::Minimal,
                };
                let turn_req = TurnRequest {
                    thread_id,
                    prompt,
                    target: req
                        .params
                        .get("target")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    execution_mode: None,
                    reasoning_effort: None,
                    prompt_profile: profile,
                    evidence_path: req
                        .params
                        .get("evidence_path")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    expected_regex: req
                        .params
                        .get("expected_regex")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    model: req
                        .params
                        .get("model")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    max_steps: req
                        .params
                        .get("max_steps")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as usize),
                };
                match self.runtime.run_turn(turn_req).await {
                    Ok(outcome) => RpcResponse::ok(
                        id,
                        serde_json::to_value(outcome).unwrap_or(Value::Null),
                    ),
                    Err(e) => RpcResponse::err(id, -32000, e.to_string()),
                }
            }
            "turn/interrupt" => {
                let thread_id = req
                    .params
                    .get("thread_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let reason = req
                    .params
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("user_requested");
                let interrupted = self.runtime.interrupt_turn(thread_id, reason);
                RpcResponse::ok(id, json!({ "interrupted": interrupted }))
            }
            "approval/respond" => {
                let approval_id = req
                    .params
                    .get("approval_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let decision = match req.params.get("decision").and_then(|v| v.as_str()) {
                    Some("approve") => ApprovalDecision::Approve,
                    Some("approve_for_session") => ApprovalDecision::ApproveForSession,
                    _ => ApprovalDecision::Deny,
                };
                let applied = self.runtime.respond_approval(approval_id, decision);
                RpcResponse::ok(id, json!({ "applied": applied }))
            }
            "mcp/search_schema" => {
                let query = req
                    .params
                    .get("query")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let limit = req
                    .params
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(8) as usize;
                let hits = self.runtime.lazy_mcp.search_schema(query, limit);
                RpcResponse::ok(
                    id,
                    json!({
                        "hits": hits,
                        "metrics": self.runtime.lazy_mcp.metrics(),
                    }),
                )
            }
            "mcp/status" => RpcResponse::ok(
                id,
                json!({
                    "statuses": self.runtime.lazy_mcp.statuses(),
                    "metrics": self.runtime.lazy_mcp.metrics(),
                }),
            ),
            other => RpcResponse::err(id, -32601, format!("method not found: {other}")),
        }
    }

    /// Builds an Axum router serving `/health`, HTTP JSON-RPC `/rpc`, and duplex WebSocket `/ws/rpc`.
    pub fn router(self) -> Router {
        Router::new()
            .route("/health", get(handle_health))
            .route("/rpc", post(handle_http_rpc))
            .route("/ws/rpc", get(handle_ws_upgrade))
            .with_state(self)
    }

    /// Starts the HTTP + WebSocket App Server on `bind_addr` (e.g. `127.0.0.1:0` or `127.0.0.1:6525`).
    pub async fn start_tcp(self, bind_addr: &str) -> Result<(String, CancellationToken)> {
        let listener = TcpListener::bind(bind_addr).await?;
        let addr = listener.local_addr()?.to_string();
        let cancel = CancellationToken::new();
        let cancel_bg = cancel.clone();
        let router = self.router();
        tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async move {
                    cancel_bg.cancelled().await;
                })
                .await;
        });
        Ok((addr, cancel))
    }

    /// Runs newline-delimited JSON-RPC 2.0 over stdio (stdin/stdout) with async server notifications.
    pub async fn serve_stdio(self) -> Result<()> {
        let stdin = tokio::io::stdin();
        let stdout = Arc::new(tokio::sync::Mutex::new(tokio::io::stdout()));
        let mut rx = self.runtime.subscribe();
        let stdout_notif = stdout.clone();
        let notif_task = tokio::spawn(async move {
            while let Ok(ev) = rx.recv().await {
                if let Ok(mut val) = serde_json::to_value(&ev) {
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert("jsonrpc".to_string(), json!("2.0"));
                    }
                    if let Ok(mut line) = serde_json::to_string(&val) {
                        line.push('\n');
                        let mut guard = stdout_notif.lock().await;
                        if guard.write_all(line.as_bytes()).await.is_err() {
                            break;
                        }
                        let _ = guard.flush().await;
                    }
                }
            }
        });

        let mut reader = BufReader::new(stdin);
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).await? == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let resp = match serde_json::from_str::<RpcRequest>(trimmed) {
                Ok(req) => self.dispatch(req).await,
                Err(e) => RpcResponse::err(Value::Null, -32700, format!("parse error: {e}")),
            };
            let mut out = serde_json::to_string(&resp)?;
            out.push('\n');
            let mut guard = stdout.lock().await;
            guard.write_all(out.as_bytes()).await?;
            guard.flush().await?;
        }
        notif_task.abort();
        Ok(())
    }
}

async fn handle_health() -> impl IntoResponse {
    Json(json!({
        "ok": true,
        "protocol": "handler-app-server/2.0",
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

async fn handle_http_rpc(
    State(server): State<AppServer>,
    Json(req): Json<RpcRequest>,
) -> impl IntoResponse {
    Json(server.dispatch(req).await)
}

async fn handle_ws_upgrade(
    ws: WebSocketUpgrade,
    State(server): State<AppServer>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_ws_session(socket, server))
}

async fn handle_ws_session(mut socket: WebSocket, server: AppServer) {
    let mut rx = server.runtime.subscribe();
    loop {
        tokio::select! {
            ev = rx.recv() => {
                let Ok(ev) = ev else { break; };
                if let Ok(mut val) = serde_json::to_value(&ev) {
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert("jsonrpc".to_string(), json!("2.0"));
                    }
                    if let Ok(txt) = serde_json::to_string(&val) {
                        if socket.send(Message::Text(txt.into())).await.is_err() {
                            break;
                        }
                    }
                }
            }
            msg = socket.recv() => {
                let Some(Ok(frame)) = msg else { break; };
                match frame {
                    Message::Text(txt) => {
                        let resp = match serde_json::from_str::<RpcRequest>(txt.as_str()) {
                            Ok(req) => server.dispatch(req).await,
                            Err(e) => RpcResponse::err(Value::Null, -32700, format!("parse error: {e}")),
                        };
                        if let Ok(out) = serde_json::to_string(&resp) {
                            if socket.send(Message::Text(out.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
        }
    }
}

fn parse_surface(raw: &str) -> RuntimeClientSurface {
    match raw.to_ascii_lowercase().as_str() {
        "desktop" => RuntimeClientSurface::Desktop,
        "cli_exec" | "exec" => RuntimeClientSurface::CliExec,
        "docker_bench" | "docker" => RuntimeClientSurface::DockerBench,
        _ => RuntimeClientSurface::CliTui,
    }
}
