//! `handler-server` — Authoritative Single-Core Codex App Server (Handler v0.9.0).
//!
//! Default bind: `127.0.0.1:6522`
//! - `GET  /health`  — liveness & protocol version
//! - `POST /rpc`     — HTTP JSON-RPC 2.0
//! - `GET  /ws/rpc`  — Duplex WebSocket JSON-RPC 2.0 (live event broadcast + commands)
//! - `POST /mcp`     — L4 Fault-Shielded Aggregated MCP Gateway (consumed by `h.mcp.*` & Armory Projection)
//!
//! Full v0.9.0 JSON-RPC 2.0 protocol family:
//! - `thread/{create, start, list, attach, resume}`
//! - `turn/{submit, start, cancel, interrupt, steer}`
//! - `side_chat/{ask, list, steer_main, pin_blackboard}`
//! - `cluster/{freeze, unfreeze, pty_attach, runner_issue_token, runner_register, runner_drain, runner_resume, runner_revoke, budget_status, validate_mode}`
//! - `browser/{snapshot_save, snapshot_restore}`
//! - `writeup/generate`
//! - `flag/mark_false_positive`

pub mod v080_rpc;

use anyhow::Result;
pub use v080_rpc::{UnifiedV080Config, V080ControlPlane};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use handler_core::{
    BrowserStateManager, ExecutionMode, HumanWriteupEngine, ThreadBrowserSnapshot, WriteupInput,
};
use handler_exec::probe_platform_isolation;
use handler_policy::{PermissionCeiling, PolicyEngine};
use handler_protocol::{
    normalize_rpc_method, ProtocolSessionStore, ThreadItemPayload, TurnStatus, PROTOCOL_VERSION,
};
use handler_runtime::{
    ApprovalDecision, HandlerRuntime, RuntimeClientSurface,
    SideChatContextSnapshot, TurnRequest,
};
use handler_swarm::{
    ClusterControlPlane, ExecutorOrigin, ModeExecutorPolicy, RemoteRunnerKind,
    ZeroTrustRunnerPool,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const DEFAULT_APP_SERVER_ADDR: &str = "127.0.0.1:6522";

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

/// Authoritative single-core JSON-RPC 2.0 dispatcher shared across stdio, WebSocket, HTTP, and MCP.
#[derive(Clone)]
pub struct AppServer {
    pub runtime: Arc<HandlerRuntime>,
    pub cluster: Arc<ClusterControlPlane>,
    pub runners: Arc<ZeroTrustRunnerPool>,
    pub v080: V080ControlPlane,
    /// v0.9.0 authoritative session protocol store (exclusive write leases, fork/archive/compact/steer, typed items).
    pub protocol: ProtocolSessionStore,
    /// v0.9.0 authoritative policy & hook engine.
    pub policy: PolicyEngine,
}

impl AppServer {
    pub fn new(runtime: Arc<HandlerRuntime>) -> Self {
        Self {
            runtime,
            cluster: Arc::new(ClusterControlPlane::new()),
            runners: Arc::new(ZeroTrustRunnerPool::new()),
            v080: V080ControlPlane::open_default(),
            protocol: ProtocolSessionStore::new(),
            policy: PolicyEngine::default(),
        }
    }

    pub fn with_v080(mut self, v080: V080ControlPlane) -> Self {
        self.v080 = v080;
        self
    }

    fn resolve_thread_id(&self, id_or_short: &str) -> Result<String, String> {
        let needle = id_or_short.trim().trim_start_matches('#');
        if needle.is_empty() {
            return Err("missing params.thread_id".to_string());
        }
        let threads = self.runtime.list_threads().map_err(|e| e.to_string())?;
        if let Some(exact) = threads.iter().find(|t| t.thread_id == needle) {
            return Ok(exact.thread_id.clone());
        }
        if let Some(prefixed) = threads.iter().find(|t| {
            let stripped = t
                .thread_id
                .strip_prefix("run_")
                .or_else(|| t.thread_id.strip_prefix("thread_"))
                .unwrap_or(&t.thread_id);
            t.thread_id.starts_with(needle)
                || stripped.starts_with(needle)
                || t.thread_id.ends_with(needle)
        }) {
            return Ok(prefixed.thread_id.clone());
        }
        Err(format!("thread `{id_or_short}` not found"))
    }

    /// Dispatches a single JSON-RPC 2.0 request to the authoritative `HandlerRuntime` + Cluster plane.
    pub async fn dispatch(&self, req: RpcRequest) -> RpcResponse {
        let id = req.id.clone().unwrap_or(Value::Null);
        let canonical_method = normalize_rpc_method(&req.method).to_string();
        match canonical_method.as_str() {
            "initialize" => {
                let surface = parse_surface(
                    req.params
                        .get("surface")
                        .and_then(|v| v.as_str())
                        .unwrap_or("cli_tui"),
                );
                let manifest = self.runtime.capability_manifest(surface);
                let isolation = probe_platform_isolation();
                RpcResponse::ok(
                    id,
                    json!({
                        "protocol": "handler-app-server/2.0",
                        "protocol_version": PROTOCOL_VERSION,
                        "server_version": env!("CARGO_PKG_VERSION"),
                        "default_addr": DEFAULT_APP_SERVER_ADDR,
                        "single_core": true,
                        "policy_revision": self.policy.current_revision(),
                        "isolation_readiness": isolation,
                        "capabilities": manifest,
                    }),
                )
            }
            "isolation/readiness" => {
                let isolation = probe_platform_isolation();
                RpcResponse::ok(id, serde_json::to_value(isolation).unwrap_or(Value::Null))
            }
            "policy/revision" => {
                RpcResponse::ok(id, json!({ "policy_revision": self.policy.current_revision() }))
            }
            "thread/lease/acquire" => {
                let thread_id = req.params.get("thread_id").and_then(|v| v.as_str()).unwrap_or("");
                let holder = req.params.get("runtime_holder").and_then(|v| v.as_str()).unwrap_or("unknown");
                match self.protocol.acquire_write_lease(thread_id, holder) {
                    Ok(lease) => RpcResponse::ok(id, serde_json::to_value(lease).unwrap_or(Value::Null)),
                    Err(e) => RpcResponse::err(id, -32009, e.to_string()),
                }
            }
            "thread/lease/release" => {
                let thread_id = req.params.get("thread_id").and_then(|v| v.as_str()).unwrap_or("");
                let holder = req.params.get("runtime_holder").and_then(|v| v.as_str()).unwrap_or("unknown");
                self.protocol.release_write_lease(thread_id, holder);
                RpcResponse::ok(id, json!({ "released": true, "thread_id": thread_id }))
            }
            "thread/fork" => {
                let parent_id = req.params.get("thread_id").and_then(|v| v.as_str()).unwrap_or("");
                let pin = req.params.get("pin_prompt_snapshot").and_then(|v| v.as_bool()).unwrap_or(true);
                match self.protocol.fork_thread(parent_id, PermissionCeiling::TopicBoundedExec, pin) {
                    Ok(child) => RpcResponse::ok(id, serde_json::to_value(child).unwrap_or(Value::Null)),
                    Err(e) => RpcResponse::err(id, -32004, e.to_string()),
                }
            }
            "thread/archive" => {
                let tid = req.params.get("thread_id").and_then(|v| v.as_str()).unwrap_or("");
                match self.protocol.archive_thread(tid) {
                    Ok(thr) => RpcResponse::ok(id, serde_json::to_value(thr).unwrap_or(Value::Null)),
                    Err(e) => RpcResponse::err(id, -32004, e.to_string()),
                }
            }
            "thread/compact/start" => {
                let tid = req.params.get("thread_id").and_then(|v| v.as_str()).unwrap_or("");
                let turn_id = req.params.get("turn_id").and_then(|v| v.as_str()).unwrap_or("compact_turn");
                let summary = req.params.get("summary").and_then(|v| v.as_str()).unwrap_or("Context compacted preserving verified anchors.");
                let kept_anchors = req.params.get("kept_anchors").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let pruned_items = req.params.get("pruned_items").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let compaction_id = format!("cmp_{}", &Uuid::new_v4().simple().to_string()[..10]);
                match self.protocol.append_item(
                    tid,
                    turn_id,
                    ThreadItemPayload::ContextCompaction {
                        compaction_id: compaction_id.clone(),
                        kept_anchors,
                        pruned_items,
                        summary: summary.to_string(),
                    },
                    "completed",
                ) {
                    Ok(item) => RpcResponse::ok(id, json!({ "compaction_id": compaction_id, "item": item })),
                    Err(e) => RpcResponse::err(id, -32004, e.to_string()),
                }
            }
            "protocol/items" => {
                let tid = req.params.get("thread_id").and_then(|v| v.as_str()).unwrap_or("");
                RpcResponse::ok(id, json!({ "items": self.protocol.list_items(tid) }))
            }
            "protocol/thread/start" => {
                let project_id = req.params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                let topic_id = req.params.get("topic_id").and_then(|v| v.as_str()).map(ToString::to_string);
                let workspace_id = req.params.get("workspace_id").and_then(|v| v.as_str()).unwrap_or("default");
                let pin = req.params.get("prompt_snapshot_pinned").and_then(|v| v.as_bool()).unwrap_or(true);
                let thr = self.protocol.start_thread(
                    project_id,
                    topic_id,
                    workspace_id,
                    self.policy.current_revision(),
                    PermissionCeiling::TopicBoundedExec,
                    pin,
                    req.params.get("prompt_snapshot_sha256").and_then(|v| v.as_str()).map(ToString::to_string),
                    "v0.9.0",
                );
                RpcResponse::ok(id, serde_json::to_value(thr).unwrap_or(Value::Null))
            }
            "protocol/turn/commit" => {
                let tid = req.params.get("thread_id").and_then(|v| v.as_str()).unwrap_or("");
                let holder = req.params.get("client_surface").and_then(|v| v.as_str()).unwrap_or("desktop");
                let prompt = req.params.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
                match self.protocol.start_turn(tid, holder, 1) {
                    Ok(turn) => {
                        let _ = self.protocol.append_item(
                            tid,
                            &turn.turn_id,
                            ThreadItemPayload::UserMessage { text: prompt.to_string() },
                            "completed",
                        );
                        let _ = self.protocol.append_item(
                            tid,
                            &turn.turn_id,
                            ThreadItemPayload::AgentMessage {
                                text: format!("single_core_ack:{}:{prompt}", self.policy.current_revision()),
                            },
                            "completed",
                        );
                        let done = self.protocol.complete_turn(tid, &turn.turn_id, TurnStatus::Completed).ok();
                        self.protocol.release_write_lease(tid, holder);
                        RpcResponse::ok(
                            id,
                            json!({
                                "turn": done,
                                "items": self.protocol.list_items(tid),
                                "authoritative_server": true,
                            }),
                        )
                    }
                    Err(e) => RpcResponse::err(id, -32009, e.to_string()),
                }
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
            "thread/create" | "thread/start" => {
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
            "thread/attach" | "thread/resume" => {
                let raw = req
                    .params
                    .get("thread_id")
                    .or_else(|| req.params.get("short_id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let resolved = match self.resolve_thread_id(raw) {
                    Ok(tid) => tid,
                    Err(e) => return RpcResponse::err(id, -32004, e),
                };
                match self.runtime.resume_thread(&resolved) {
                    Ok(summary) => {
                        let messages = self
                            .runtime
                            .open_store()
                            .ok()
                            .and_then(|s| s.list_chat_messages(&resolved).ok())
                            .unwrap_or_default();
                        let blackboard = self.runtime.side_chat.list_blackboard(&resolved);
                        let side_chat = self.runtime.side_chat.list_messages(&resolved);
                        RpcResponse::ok(
                            id,
                            json!({
                                "thread": summary,
                                "messages": messages,
                                "blackboard": blackboard,
                                "side_chat": side_chat,
                            }),
                        )
                    }
                    Err(e) => RpcResponse::err(id, -32004, e.to_string()),
                }
            }
            "thread/list" => match self.runtime.list_threads() {
                Ok(list) => RpcResponse::ok(id, json!({ "threads": list })),
                Err(e) => RpcResponse::err(id, -32000, e.to_string()),
            },
            "turn/submit" | "turn/start" => {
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
                let execution_mode = req
                    .params
                    .get("execution_mode")
                    .and_then(|v| v.as_str())
                    .and_then(ExecutionMode::parse);
                let turn_req = TurnRequest {
                    thread_id,
                    prompt,
                    target: req
                        .params
                        .get("target")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    execution_mode,
                    reasoning_effort: None,
                    agent_slug: req
                        .params
                        .get("agent_slug")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    subagent_id: req
                        .params
                        .get("subagent_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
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
            "turn/cancel" | "turn/interrupt" => {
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
            "turn/steer" | "side_chat/steer_main" => {
                let thread_id = req
                    .params
                    .get("thread_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let directive = req
                    .params
                    .get("directive")
                    .or_else(|| req.params.get("message"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if thread_id.is_empty() || directive.trim().is_empty() {
                    return RpcResponse::err(id, -32602, "missing thread_id or directive");
                }
                let msg_id = req.params.get("message_id").and_then(|v| v.as_str());
                let steered = self
                    .runtime
                    .side_chat
                    .steer_main(thread_id, directive, msg_id);
                RpcResponse::ok(id, serde_json::to_value(steered).unwrap_or(Value::Null))
            }
            "side_chat/ask" => {
                let thread_id = req
                    .params
                    .get("thread_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("default");
                let question = req
                    .params
                    .get("question")
                    .or_else(|| req.params.get("prompt"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if question.trim().is_empty() {
                    return RpcResponse::err(id, -32602, "missing params.question");
                }
                let model = req.params.get("model").and_then(|v| v.as_str());
                let plan_summary = req
                    .params
                    .get("plan_summary")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let artifact_paths = collect_run_artifacts(&self.runtime, thread_id);
                let blackboard_facts = self
                    .runtime
                    .side_chat
                    .list_blackboard(thread_id)
                    .into_iter()
                    .map(|f| f.fact)
                    .collect();
                let snap = SideChatContextSnapshot {
                    thread_id: thread_id.to_string(),
                    blackboard_facts,
                    plan_summary,
                    artifact_paths,
                    active_model: model.map(str::to_string),
                };
                let reply = self.runtime.side_chat.ask(&snap, question, model, None);
                RpcResponse::ok(id, serde_json::to_value(reply).unwrap_or(Value::Null))
            }
            "side_chat/list" => {
                let thread_id = req
                    .params
                    .get("thread_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("default");
                RpcResponse::ok(
                    id,
                    json!({
                        "messages": self.runtime.side_chat.list_messages(thread_id),
                        "blackboard": self.runtime.side_chat.list_blackboard(thread_id),
                        "pending_steering": self.runtime.side_chat.pending_steering_directives(thread_id),
                    }),
                )
            }
            "side_chat/pin_blackboard" => {
                let thread_id = req
                    .params
                    .get("thread_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let fact = req
                    .params
                    .get("fact")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if thread_id.is_empty() || fact.trim().is_empty() {
                    return RpcResponse::err(id, -32602, "missing thread_id or fact");
                }
                let evidence_path = req
                    .params
                    .get("evidence_path")
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let msg_id = req.params.get("message_id").and_then(|v| v.as_str());
                let pinned = self.runtime.side_chat.pin_blackboard(
                    thread_id,
                    fact,
                    "side_chat_btw",
                    evidence_path,
                    msg_id,
                );
                self.cluster.upsert_challenge_fact(thread_id, fact);
                RpcResponse::ok(id, serde_json::to_value(pinned).unwrap_or(Value::Null))
            }
            "cluster/freeze" => {
                let worker_id = req
                    .params
                    .get("worker_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("all");
                self.cluster.freeze_worker(worker_id);
                RpcResponse::ok(id, json!({ "worker_id": worker_id, "frozen": true }))
            }
            "cluster/unfreeze" => {
                let worker_id = req
                    .params
                    .get("worker_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("all");
                self.cluster.unfreeze_worker(worker_id);
                RpcResponse::ok(id, json!({ "worker_id": worker_id, "frozen": false }))
            }
            "cluster/pty_attach" => {
                let session_id = req
                    .params
                    .get("session_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("default");
                let human_owned = req
                    .params
                    .get("human_owned")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                self.cluster.set_pty_takeover(session_id, human_owned);
                RpcResponse::ok(
                    id,
                    json!({ "session_id": session_id, "human_owned": human_owned }),
                )
            }
            "cluster/runner_issue_token" => {
                let kind = match req.params.get("kind").and_then(|v| v.as_str()) {
                    Some("ssh") => RemoteRunnerKind::Ssh,
                    Some("wsl") => RemoteRunnerKind::Wsl,
                    Some("docker") => RemoteRunnerKind::Docker,
                    _ => RemoteRunnerKind::Execd,
                };
                let ca_fp = req
                    .params
                    .get("ca_fingerprint")
                    .and_then(|v| v.as_str())
                    .unwrap_or("sha256:handler-local-ca");
                let ttl = req
                    .params
                    .get("ttl_secs")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(900);
                let tok = self.runners.issue_token(kind, ca_fp, ttl);
                RpcResponse::ok(id, serde_json::to_value(tok).unwrap_or(Value::Null))
            }
            "cluster/runner_register" => {
                let token = req
                    .params
                    .get("token")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let ca_fp = req
                    .params
                    .get("ca_fingerprint")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let endpoint = req
                    .params
                    .get("endpoint")
                    .and_then(|v| v.as_str())
                    .unwrap_or("127.0.0.1:6531");
                let label = req
                    .params
                    .get("label")
                    .and_then(|v| v.as_str())
                    .unwrap_or("remote-runner");
                match self.runners.register(token, ca_fp, endpoint, label) {
                    Ok((node, cred)) => {
                        RpcResponse::ok(id, json!({ "runner": node, "credential": cred }))
                    }
                    Err(e) => RpcResponse::err(id, -32003, e),
                }
            }
            "cluster/runner_drain" => {
                let runner_id = req
                    .params
                    .get("runner_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match self.runners.drain(runner_id) {
                    Ok(node) => RpcResponse::ok(id, serde_json::to_value(node).unwrap_or(Value::Null)),
                    Err(e) => RpcResponse::err(id, -32004, e),
                }
            }
            "cluster/runner_resume" => {
                let runner_id = req
                    .params
                    .get("runner_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match self.runners.resume(runner_id) {
                    Ok(node) => RpcResponse::ok(id, serde_json::to_value(node).unwrap_or(Value::Null)),
                    Err(e) => RpcResponse::err(id, -32004, e),
                }
            }
            "cluster/runner_revoke" => {
                let runner_id = req
                    .params
                    .get("runner_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                match self.runners.revoke(runner_id) {
                    Ok(node) => RpcResponse::ok(id, serde_json::to_value(node).unwrap_or(Value::Null)),
                    Err(e) => RpcResponse::err(id, -32004, e),
                }
            }
            "cluster/budget_status" => {
                let group_id = req
                    .params
                    .get("group_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("legion");
                RpcResponse::ok(
                    id,
                    json!({
                        "group_id": group_id,
                        "budget": self.cluster.budget_status(group_id),
                        "frozen": self.cluster.is_worker_frozen(group_id),
                    }),
                )
            }
            "cluster/validate_mode" => {
                let mode = req
                    .params
                    .get("mode")
                    .and_then(|v| v.as_str())
                    .and_then(ExecutionMode::parse)
                    .unwrap_or(ExecutionMode::MasterWorker);
                let origin: ExecutorOrigin = match serde_json::from_value(
                    req.params.get("origin").cloned().unwrap_or(Value::Null),
                ) {
                    Ok(o) => o,
                    Err(e) => return RpcResponse::err(id, -32602, format!("invalid origin: {e}")),
                };
                match ModeExecutorPolicy::validate_dispatch(mode, &origin) {
                    Ok(()) => RpcResponse::ok(id, json!({ "allowed": true })),
                    Err(reason) => RpcResponse::ok(id, json!({ "allowed": false, "reason": reason })),
                }
            }
            "browser/snapshot_save" => {
                let mut snap: ThreadBrowserSnapshot = match serde_json::from_value(req.params) {
                    Ok(s) => s,
                    Err(e) => return RpcResponse::err(id, -32602, format!("invalid snapshot: {e}")),
                };
                match BrowserStateManager::save_thread_snapshot(&self.runtime.workspace, &mut snap) {
                    Ok(path) => RpcResponse::ok(
                        id,
                        json!({
                            "saved": true,
                            "path": path.display().to_string(),
                            "snapshot": snap,
                        }),
                    ),
                    Err(e) => RpcResponse::err(id, -32000, e.to_string()),
                }
            }
            "browser/snapshot_restore" => {
                let run_id = req
                    .params
                    .get("run_id")
                    .or_else(|| req.params.get("thread_id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if run_id.is_empty() {
                    return RpcResponse::err(id, -32602, "missing params.run_id");
                }
                match BrowserStateManager::restore_thread_snapshot(&self.runtime.workspace, run_id) {
                    Ok(snap) => {
                        let cookies = BrowserStateManager::effective_cookies_for_thread(
                            &self.runtime.workspace,
                            run_id,
                        )
                        .unwrap_or_default();
                        RpcResponse::ok(
                            id,
                            json!({
                                "snapshot": snap,
                                "effective_cookies": cookies,
                            }),
                        )
                    }
                    Err(e) => RpcResponse::err(id, -32000, e.to_string()),
                }
            }
            "writeup/generate" => {
                let run_id = req
                    .params
                    .get("run_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("default");
                let export_zip = req
                    .params
                    .get("export_zip")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let input: WriteupInput = match serde_json::from_value(
                    req.params
                        .get("input")
                        .cloned()
                        .unwrap_or_else(|| req.params.clone()),
                ) {
                    Ok(v) => v,
                    Err(e) => return RpcResponse::err(id, -32602, format!("invalid writeup input: {e}")),
                };
                let out_dir = self.runtime.workspace.run_artifacts_dir(run_id).join("writeup");
                match HumanWriteupEngine::generate_and_verify(
                    self.runtime.workspace.root(),
                    &out_dir,
                    &input,
                    export_zip,
                ) {
                    Ok(pack) => RpcResponse::ok(id, serde_json::to_value(pack).unwrap_or(Value::Null)),
                    Err(e) => RpcResponse::err(id, -32000, e.to_string()),
                }
            }
            "flag/mark_false_positive" => {
                let challenge_id = req
                    .params
                    .get("challenge_id")
                    .or_else(|| req.params.get("thread_id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let flag = req
                    .params
                    .get("flag")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let reason = req
                    .params
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("platform_rejected_false_positive");
                if challenge_id.is_empty() || flag.is_empty() {
                    return RpcResponse::err(id, -32602, "missing challenge_id or flag");
                }
                let state = self
                    .cluster
                    .mark_false_positive_flag(challenge_id, flag, reason);
                RpcResponse::ok(id, serde_json::to_value(state).unwrap_or(Value::Null))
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
            "skills/catalog" => {
                let q = req.params.get("query").and_then(|v| v.as_str());
                let cat = req.params.get("category").and_then(|v| v.as_str());
                let lim = req.params.get("limit").and_then(|v| v.as_u64()).map(|n| n as usize);
                let items = self.runtime.skills_catalog(q, cat, lim);
                RpcResponse::ok(id, json!({ "total": items.len(), "skills": items }))
            }
            "mcp/catalog" => {
                let items = self.runtime.mcp_catalog();
                RpcResponse::ok(id, json!({ "total": items.len(), "servers": items }))
            }
            "tools/catalog" => {
                let items = self.runtime.tools_catalog();
                RpcResponse::ok(id, json!({ "total": items.len(), "tools": items }))
            }
            "context/inspect" => {
                let tid = req.params.get("thread_id").and_then(|v| v.as_str()).unwrap_or("default");
                let snap = self.runtime.context_snapshot(tid);
                RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or(Value::Null))
            }
            "tools/list" => {
                let hits = self.runtime.lazy_mcp.search_schema("", 64);
                RpcResponse::ok(id, json!({ "tools": hits }))
            }
            "tools/call" | "mcp/call_shielded" => {
                let qn = req
                    .params
                    .get("name")
                    .or_else(|| req.params.get("qualified_name"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if qn.is_empty() {
                    return RpcResponse::err(id, -32602, "missing params.name");
                }
                let args = req
                    .params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let run_id = req
                    .params
                    .get("run_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("mcp_gw")
                    .to_string();
                let lazy_mcp = self.runtime.lazy_mcp.clone();
                let artifacts_dir = self.runtime.workspace.run_artifacts_dir(&run_id);
                let _ = std::fs::create_dir_all(&artifacts_dir);
                let qn_owned = qn.to_string();
                let outcome = self
                    .runtime
                    .mcp_shield
                    .invoke_shielded(qn, args, &[], move |healed_args| {
                        let lazy = lazy_mcp.clone();
                        let q = qn_owned.clone();
                        let r = run_id.clone();
                        let art = artifacts_dir.clone();
                        async move {
                            let aid = format!("mcp_{}", &Uuid::new_v4().simple().to_string()[..8]);
                            lazy.call_warm(&q, healed_args, &r, &aid, &art, 16 * 1024)
                                .await
                                .map(|(res, _)| res.inline_text)
                                .map_err(|e| e.to_string())
                        }
                    })
                    .await;
                RpcResponse::ok(id, serde_json::to_value(outcome).unwrap_or(Value::Null))
            }
            other => {
                if let Some(res) = self.v080.dispatch_v080(other, &req.params).await {
                    match res {
                        Ok(val) => RpcResponse::ok(id, val),
                        Err(msg) => RpcResponse::err(id, -32000, msg),
                    }
                } else {
                    RpcResponse::err(id, -32601, format!("method not found: {other}"))
                }
            }
        }
    }

    /// Builds an Axum router serving `/health`, HTTP JSON-RPC `/rpc`, duplex WS `/ws/rpc`,
    /// and L4 fault-shielded aggregated MCP gateway `/mcp`.
    pub fn router(self) -> Router {
        Router::new()
            .route("/health", get(handle_health))
            .route("/rpc", post(handle_http_rpc))
            .route("/ws/rpc", get(handle_ws_upgrade))
            .route("/mcp", post(handle_http_rpc))
            .with_state(self)
    }

    /// Starts the HTTP + WebSocket + MCP App Server on `bind_addr` (default `127.0.0.1:6522`).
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

fn collect_run_artifacts(runtime: &HandlerRuntime, run_id: &str) -> Vec<String> {
    let dir = runtime.workspace.run_artifacts_dir(run_id);
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten().take(24) {
            if entry.path().is_file() {
                if let Ok(rel) = entry.path().strip_prefix(runtime.workspace.root()) {
                    out.push(rel.to_string_lossy().replace('\\', "/"));
                }
            }
        }
    }
    out.sort();
    out
}

async fn handle_health() -> impl IntoResponse {
    Json(json!({
        "ok": true,
        "protocol": "handler-app-server/2.0",
        "version": env!("CARGO_PKG_VERSION"),
        "endpoints": ["/rpc", "/ws/rpc", "/mcp"],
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
