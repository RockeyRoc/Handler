//! Codex-paradigm high-performance streaming ReAct engine for `HandlerRuntime`.
//!
//! Unifies CLI TUI, headless `handler exec`, `handler-server`, and Docker `handler-docker`
//! with Handler Desktop's exact core semantics:
//! - Resolves credentials identically to Desktop (`secret://` DPAPI/OS keyring, `env://`, local)
//! - Loads Desktop's dual-profile prompts (`Minimal` / `Guided`), `AGENTS.md`, `scope.md`
//! - Streams OpenAI-compatible SSE (`reasoning_content` + `content` + `tool_calls`) over a
//!   persistent HTTP/2 keep-alive connection pool
//! - Executes independent read-only tool calls in parallel (`JoinSet`), backed by `handler-execd`
//!   warm shells (<2ms), native Rust FS tools (<0.5ms), and `ReadOnlyToolCache` (0ms hits)
//! - Persists `ChatMessageRecord` + `GraphNode` into the shared SQLite `GraphStore` so CLI and
//!   Handler Desktop stay 100% live-linked.

use crate::engine::{HandlerRuntime, RuntimeEvent, TurnOutcome, TurnRequest};
use crate::tool_cache::is_pure_readonly_shell_command;
use anyhow::{anyhow, Result};
use handler_core::{
    handler_home_dir, ChatMessageRecord, ExecutionMode, JevVerdictBinding, RunStatus,
};
use handler_gateway::{build_secret_store, resolve_secret_ref};
use handler_llm::split_think_and_content;
use handler_prompt::{
    maybe_dump_prompt, subagent_role_prompt, AssembledSystemPrompt, DynamicLayerInput,
    EffectivePromptRequest, SessionPromptCache, SystemContext, UserContext,
};
use handler_store::TokenUsageEntry;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct ResolvedLlmEndpoint {
    pub provider_name: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

#[derive(Debug, Clone, Default)]
struct StreamedToolCall {
    id: String,
    name: String,
    arguments: String,
}

#[derive(Debug, Clone, Default)]
struct CapturedLlmUsage {
    input_tokens: i64,
    output_tokens: i64,
    cache_read_tokens: i64,
    cache_write_tokens: i64,
    reasoning_tokens: i64,
    total_tokens: i64,
}

impl CapturedLlmUsage {
    fn from_value(v: &Value) -> Option<Self> {
        let input = v
            .get("prompt_tokens")
            .or_else(|| v.get("input_tokens"))
            .and_then(|n| n.as_i64())
            .unwrap_or(0);
        let output = v
            .get("completion_tokens")
            .or_else(|| v.get("output_tokens"))
            .and_then(|n| n.as_i64())
            .unwrap_or(0);
        let cache_read = v
            .pointer("/prompt_tokens_details/cached_tokens")
            .or_else(|| v.get("cache_read_input_tokens"))
            .and_then(|n| n.as_i64())
            .unwrap_or(0);
        let cache_write = v
            .get("cache_creation_input_tokens")
            .and_then(|n| n.as_i64())
            .unwrap_or(0);
        let reasoning = v
            .pointer("/completion_tokens_details/reasoning_tokens")
            .or_else(|| v.get("reasoning_tokens"))
            .and_then(|n| n.as_i64())
            .unwrap_or(0);
        let total = v
            .get("total_tokens")
            .and_then(|n| n.as_i64())
            .unwrap_or(input + output + cache_read + cache_write);
        if input == 0 && output == 0 && total == 0 && cache_read == 0 {
            return None;
        }
        Some(Self {
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: cache_read,
            cache_write_tokens: cache_write,
            reasoning_tokens: reasoning,
            total_tokens: total,
        })
    }
}

/// Resolves the active LLM endpoint using Desktop's exact resolution order:
/// 1. `HANDLER_LLM_BASE_URL` / `HANDLER_LLM_API_KEY` / `HANDLER_LLM_MODEL` env overrides
/// 2. Explicit `req.model` matched against `config.providers` (decrypting `secret://` via OS store)
/// 3. First configured provider with models in `config.providers`
pub fn resolve_llm_endpoint(
    runtime: &HandlerRuntime,
    requested_model: Option<&str>,
) -> Option<ResolvedLlmEndpoint> {
    let env_url = std::env::var("HANDLER_LLM_BASE_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let env_key = std::env::var("HANDLER_LLM_API_KEY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let env_model = std::env::var("HANDLER_LLM_MODEL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(base_url) = env_url {
        let model = requested_model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .or(env_model)
            .unwrap_or_else(|| "default".to_string());
        return Some(ResolvedLlmEndpoint {
            provider_name: "env_override".to_string(),
            base_url,
            api_key: env_key.unwrap_or_default(),
            model,
        });
    }

    let secret_store = build_secret_store(&runtime.config.gateway.secret_store);
    let resolve_key = |api_key: &str, api_key_ref: Option<&str>| -> String {
        if let Some(r) = api_key_ref.map(str::trim).filter(|s| !s.is_empty()) {
            if r == "local-no-key" {
                return String::new();
            }
            if let Ok(val) = resolve_secret_ref(r, secret_store.as_ref()) {
                if !val.trim().is_empty() {
                    return val;
                }
            }
        }
        let raw = api_key.trim();
        if raw.is_empty() || raw == "local-no-key" {
            String::new()
        } else {
            raw.to_string()
        }
    };

    let wanted = requested_model
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or(env_model);

    // 1. Exact provider/model match if caller requested a model
    if let Some(ref target_model) = wanted {
        if let Some((pname, mname)) = target_model.split_once(':') {
            if let Some(p) = runtime.config.providers.get(pname) {
                return Some(ResolvedLlmEndpoint {
                    provider_name: pname.to_string(),
                    base_url: p.base_url.clone(),
                    api_key: resolve_key(&p.api_key, p.api_key_ref.as_deref()),
                    model: mname.to_string(),
                });
            }
        }
        for (pname, p) in &runtime.config.providers {
            if p.models.iter().any(|m| m == target_model) {
                return Some(ResolvedLlmEndpoint {
                    provider_name: pname.clone(),
                    base_url: p.base_url.clone(),
                    api_key: resolve_key(&p.api_key, p.api_key_ref.as_deref()),
                    model: target_model.clone(),
                });
            }
        }
    }

    // 2. Prioritize providers that have both models and usable credentials (skip remote providers with missing keys)
    for (pname, p) in &runtime.config.providers {
        if let Some(first_model) = p.models.first() {
            let key = resolve_key(&p.api_key, p.api_key_ref.as_deref());
            let is_local = p.is_local.unwrap_or(false)
                || p.base_url.contains("127.0.0.1")
                || p.base_url.contains("localhost");
            if !is_local && key.is_empty() {
                continue;
            }
            let chosen = wanted.clone().unwrap_or_else(|| first_model.clone());
            return Some(ResolvedLlmEndpoint {
                provider_name: pname.clone(),
                base_url: p.base_url.clone(),
                api_key: key,
                model: chosen,
            });
        }
    }

    // 3. Fallback to any configured provider if user specified a model explicitly
    if let Some(chosen) = wanted {
        if let Some((pname, p)) = runtime.config.providers.iter().next() {
            return Some(ResolvedLlmEndpoint {
                provider_name: pname.clone(),
                base_url: p.base_url.clone(),
                api_key: resolve_key(&p.api_key, p.api_key_ref.as_deref()),
                model: chosen,
            });
        }
    }

    None
}

/// Builds the OpenAI tool schema array for Turn-0 core primitives (Lazy MCP Bus: <=12 tools, ~860 tok).
pub fn build_core_tool_definitions() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": "run_shell",
                "description": "Execute a shell command inside the persistent warm handler-execd worker (<2ms dispatch). Prefer native FS tools for simple reads/searches.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "Shell command to execute" },
                        "cwd": { "type": "string", "description": "Optional working directory override" }
                    },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Zero-subprocess native file read inside the workspace (cached when unchanged).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Relative or workspace-scoped file path" },
                        "start_line": { "type": "integer", "description": "Optional 1-based start line" },
                        "end_line": { "type": "integer", "description": "Optional 1-based end line" }
                    },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "write_file",
                "description": "Atomically write or create a file inside the workspace (invalidates read cache).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "content": { "type": "string" }
                    },
                    "required": ["path", "content"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "edit_file",
                "description": "Exact target->replacement edit inside a workspace file.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "target": { "type": "string" },
                        "replacement": { "type": "string" }
                    },
                    "required": ["path", "target", "replacement"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_dir",
                "description": "Zero-subprocess directory listing inside the workspace.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "Relative directory path (default '.')" }
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "grep_files",
                "description": "Zero-subprocess fast recursive substring search across workspace files.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string" },
                        "path": { "type": "string", "description": "Optional subdirectory to restrict search" },
                        "max_hits": { "type": "integer", "description": "Max matches (default 40)" }
                    },
                    "required": ["pattern"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "mcp_search_schema",
                "description": "On-demand Lazy MCP Bus search across 75+ mounted tools (KB, CVE, CyberChef, Kali, Semgrep, Trivy, JADX, Memory, Docker, OSINT, Cloud).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "limit": { "type": "integer", "default": 6 }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "mcp_call",
                "description": "Invoke a mounted MCP tool discovered via mcp_search_schema.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "qualified_name": { "type": "string", "description": "server:tool qualified name" },
                        "arguments": { "type": "object" }
                    },
                    "required": ["qualified_name"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "code_mode",
                "description": "Execute a bounded Python script using the h.py SDK inside the task work directory for deterministic batching (>3 probes), parsing, or hashing.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "code": { "type": "string", "description": "Python source code to execute" },
                        "timeout_secs": { "type": "integer", "default": 30 }
                    },
                    "required": ["code"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "find_skill",
                "description": "On-demand search across the real installed Handler skills catalog. Returns compact slug/title/summary entries without modifying the system prompt.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Search keyword or topic" },
                        "category": { "type": "string", "description": "Optional category filter" },
                        "limit": { "type": "integer", "default": 12 }
                    },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "load_skill",
                "description": "On-demand load of a specific skill SKILL.md body (or section) returned as a standard tool_result.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "slug": { "type": "string", "description": "Exact skill slug from find_skill" },
                        "section": { "type": "string", "description": "Optional markdown heading filter" }
                    },
                    "required": ["slug"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "verify_evidence",
                "description": "Run deterministic JEV dual-lock verification (SHA-256 disk binding + L1 Anti-Honeypot + HardGate) on an evidence file.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "evidence_path": { "type": "string" },
                        "expected_regex": { "type": "string" }
                    },
                    "required": ["evidence_path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "record_finding",
                "description": "Persist a verified security finding or milestone into the shared SQLite GraphStore (synced live with Handler Desktop).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "summary": { "type": "string" },
                        "evidence_path": { "type": "string" }
                    },
                    "required": ["title", "summary"]
                }
            }
        }
    ])
}

fn assemble_system_prompt(runtime: &HandlerRuntime, req: &TurnRequest) -> AssembledSystemPrompt {
    let mode = req.execution_mode.unwrap_or(ExecutionMode::Solo);
    let role_prompt = req
        .agent_slug
        .as_deref()
        .and_then(subagent_role_prompt)
        .unwrap_or_else(|| crate::prompt_assembler::mode_base_prompt(mode));

    let enabled_tools: Vec<String> = build_core_tool_definitions()
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.pointer("/function/name").and_then(|s| s.as_str()))
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();

    let mut agents_md_instructions = Vec::new();
    for cand in [
        runtime.workspace.agents_md_path(),
        runtime.workspace.root().join("AGENTS.md"),
    ] {
        if let Ok(raw) = std::fs::read_to_string(&cand) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                agents_md_instructions.push(trimmed.chars().take(4096).collect());
                break;
            }
        }
    }

    let policy_redlines = std::fs::read_to_string(runtime.workspace.root().join("policy.json"))
        .ok()
        .filter(|s| !s.trim().is_empty());

    let memory_index = if runtime.workspace.is_ctf_project() {
        let topic_mem = runtime.workspace.task_work_dir(&req.thread_id).join("memory").join("MEMORY.md");
        std::fs::read_to_string(&topic_mem).ok()
    } else {
        let proj_mem = runtime.workspace.root().join("memory").join("MEMORY.md");
        std::fs::read_to_string(&proj_mem).ok()
    };

    let mut dynamic_deltas: Vec<String> = Vec::new();
    for fact in runtime.side_chat.list_blackboard(&req.thread_id) {
        dynamic_deltas.push(format!("[BLACKBOARD][{}] {}", fact.source, fact.fact));
    }
    for steer in runtime.side_chat.drain_steering_directives(&req.thread_id) {
        dynamic_deltas.push(format!("[STEERING][HIGH-PRIORITY] {}", steer.directive));
    }
    if let Some(ref target) = req.target {
        if !target.trim().is_empty() {
            dynamic_deltas.push(format!("Active Target: `{}`", target.trim()));
        }
    }
    let scope_path = runtime.workspace.scope_md_path();
    if let Ok(raw) = std::fs::read_to_string(&scope_path) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let capped: String = trimmed.chars().take(2048).collect();
            dynamic_deltas.push(format!("Target Scope (scope.md):\n{capped}"));
        }
    }

    let connected_mcps: Vec<String> = runtime
        .lazy_mcp
        .statuses()
        .iter()
        .filter(|s| s.state == handler_mcp::McpServerState::Active)
        .map(|s| format!("{} ({} tools)", s.name, s.tool_count))
        .collect();
    let mcp_instructions = if connected_mcps.is_empty() && dynamic_deltas.is_empty() {
        None
    } else {
        let mut parts = Vec::new();
        if !connected_mcps.is_empty() {
            parts.push(format!(
                "Connected MCP servers (call `mcp_search_schema` before `mcp_call`): {}",
                connected_mcps.join(", ")
            ));
        }
        if !dynamic_deltas.is_empty() {
            parts.push(dynamic_deltas.join("\n"));
        }
        Some(parts.join("\n\n"))
    };

    let mut prompt_req = EffectivePromptRequest {
        enabled_tools,
        dynamic: DynamicLayerInput {
            host_label: "local".to_string(),
            work_dir: runtime.workspace.root().display().to_string(),
            isolation_level: format!("{:?}", runtime.platform_isolation.isolation_level),
            policy_redlines,
            memory_index,
            language_preference: None,
            mcp_instructions,
            docker_workbench_summary: None,
        },
        user_context: UserContext {
            agents_md_instructions,
            current_date: chrono::Utc::now().format("%Y-%m-%d").to_string(),
        },
        system_context: SystemContext {
            git_status_snapshot: None,
            workspace_mode: Some(runtime.workspace.config().project_mode.as_str().to_string()),
            src_coverage_frontier: None,
        },
        ..Default::default()
    };

    match mode {
        ExecutionMode::MasterWorker | ExecutionMode::Swarm => {
            prompt_req.coordinator_prompt = Some(role_prompt.to_string());
        }
        ExecutionMode::Fast | ExecutionMode::Solo => {
            prompt_req.agent_definition_prompt = Some(role_prompt.to_string());
        }
    }

    let mut cache_entry = runtime
        .prompt_caches
        .entry(req.thread_id.clone())
        .or_insert_with(SessionPromptCache::new);
    cache_entry.assemble_turn(prompt_req)
}

fn is_tool_call_parallel_safe(name: &str, args: &Value) -> bool {
    match name {
        "read_file" | "Read" | "list_dir" | "grep_files" | "mcp_search_schema"
        | "verify_evidence" | "find_skill" | "load_skill" => true,
        "run_shell" => args
            .get("command")
            .and_then(|v| v.as_str())
            .map(is_pure_readonly_shell_command)
            .unwrap_or(false),
        _ => false,
    }
}

/// Runs a full Codex-paradigm streaming ReAct turn against the resolved LLM + unified tools.
pub async fn run_streaming_react_turn(
    runtime: &HandlerRuntime,
    req: &TurnRequest,
    turn_id: &str,
    cancel: CancellationToken,
) -> Result<TurnOutcome> {
    let started = Instant::now();
    let target_scope = req
        .target
        .clone()
        .unwrap_or_else(|| runtime.workspace.config().project_slug.clone());

    // Persist user prompt immediately into shared SQLite GraphStore (visible to Desktop!)
    if let Ok(store) = runtime.open_store() {
        let _ = store.insert_chat_message(&ChatMessageRecord::new(
            &req.thread_id,
            "user",
            &req.prompt,
        ));
    }

    // Fast-path deterministic JEV evidence check (100% compatible with T31 & offline gates)
    if let Some(ref ev_path) = req.evidence_path {
        let item_id = format!("item_{}", &Uuid::new_v4().simple().to_string()[..8]);
        runtime.emit(RuntimeEvent::ItemStarted {
            thread_id: req.thread_id.clone(),
            turn_id: turn_id.to_string(),
            item_id: item_id.clone(),
            kind: "jev".to_string(),
            title: format!("JEV Dual-Lock Verify: {ev_path}"),
        });
        let report = runtime.verify_evidence_jev(Path::new(ev_path), req.expected_regex.as_deref())?;
        runtime.emit(RuntimeEvent::JevVerdictIssued {
            thread_id: req.thread_id.clone(),
            turn_id: turn_id.to_string(),
            verified: report.verified,
            evidence_path: report.evidence_path.clone(),
            evidence_sha256: report.evidence_sha256.clone(),
            summary: report.reason.clone(),
        });
        let final_text = format!(
            "JEV dual-lock verdict: verified={} sha256={} ({})",
            report.verified, report.evidence_sha256, report.reason
        );
        runtime.emit(RuntimeEvent::ItemDelta {
            thread_id: req.thread_id.clone(),
            turn_id: turn_id.to_string(),
            item_id: item_id.clone(),
            delta: final_text.clone(),
        });
        runtime.emit(RuntimeEvent::ItemCompleted {
            thread_id: req.thread_id.clone(),
            turn_id: turn_id.to_string(),
            item_id,
            status: "completed".to_string(),
            summary: final_text.clone(),
        });
        return finalize_turn(
            runtime,
            &req.thread_id,
            turn_id,
            final_text,
            String::new(),
            Vec::new(),
            report.binding,
            "jev-hard-gate",
            started.elapsed().as_millis() as u64,
        );
    }

    // Resolve live LLM endpoint (shared with Desktop's handler.toml & DPAPI/OS secret store)
    let Some(endpoint) = resolve_llm_endpoint(runtime, req.model.as_deref()) else {
        let msg = format!(
            "No LLM provider configured in `{}`.\n\
             Configure one with `/model add <provider> <base_url> <model> [env://KEY|secret://name|local-no-key]` \
             or set `HANDLER_LLM_BASE_URL` / `HANDLER_LLM_MODEL`.",
            runtime.workspace.root().display()
        );
        return finalize_turn(
            runtime,
            &req.thread_id,
            turn_id,
            msg,
            String::new(),
            Vec::new(),
            None,
            "none",
            started.elapsed().as_millis() as u64,
        );
    };

    // Assemble unified Claude 6-layer system prompt (clean cache-boundary split — zero sentinel leak!)
    let assembled_sys = assemble_system_prompt(runtime, req);
    let (static_sys, dynamic_sys) = assembled_sys.split_for_cache_control();
    let sys_prompt = if dynamic_sys.trim().is_empty() {
        static_sys.to_string()
    } else {
        format!("{static_sys}\n\n{dynamic_sys}")
    };
    let mut messages: Vec<Value> = vec![json!({ "role": "system", "content": sys_prompt })];
    if let Ok(store) = runtime.open_store() {
        if let Ok(hist) = store.list_chat_messages(&req.thread_id) {
            // Epoch-80 history window (aligned with Desktop v0.9.15/16 — preserves KV-Cache prefix!)
            let keep_from = hist.len().saturating_sub(80);
            for m in &hist[keep_from..] {
                let role = match m.role.as_str() {
                    "assistant" => "assistant",
                    "system" => "system",
                    _ => "user",
                };
                if !m.content.trim().is_empty() {
                    messages.push(json!({ "role": role, "content": m.content }));
                }
            }
        }
    }
    if messages.last().and_then(|v| v.get("role")).and_then(|v| v.as_str()) != Some("user") {
        messages.push(json!({ "role": "user", "content": req.prompt }));
    }

    let tools_schema = build_core_tool_definitions();
    let _ = maybe_dump_prompt(
        &handler_home_dir(),
        false,
        &req.thread_id,
        0,
        &endpoint.model,
        &assembled_sys,
        messages.clone(),
        tools_schema.as_array().cloned().unwrap_or_default(),
    );
    let max_steps = req.max_steps.unwrap_or_else(|| match req.execution_mode {
        Some(ExecutionMode::Fast) => 4,
        Some(ExecutionMode::MasterWorker | ExecutionMode::Swarm) => 20,
        _ => 12,
    });

    let mut all_thinking = String::new();
    let mut final_answer = String::new();
    let mut step_records: Vec<Value> = Vec::new();
    let mut last_jev_binding: Option<JevVerdictBinding> = None;

    for step_idx in 0..max_steps {
        if cancel.is_cancelled() {
            return Ok(TurnOutcome {
                thread_id: req.thread_id.clone(),
                turn_id: turn_id.to_string(),
                status: "interrupted".to_string(),
                final_text: if final_answer.is_empty() {
                    "Turn interrupted by user.".to_string()
                } else {
                    final_answer
                },
                jev_binding: last_jev_binding,
                cache_hits: runtime.tool_cache.stats().hits,
                mcp_metrics: runtime.lazy_mcp.metrics(),
                steps_executed: step_records.len(),
                elapsed_ms: started.elapsed().as_millis() as u64,
            });
        }

        let item_id = format!("item_{}_{}", step_idx, &Uuid::new_v4().simple().to_string()[..6]);
        runtime.emit(RuntimeEvent::ItemStarted {
            thread_id: req.thread_id.clone(),
            turn_id: turn_id.to_string(),
            item_id: item_id.clone(),
            kind: "assistant".to_string(),
            title: format!("{} (step {})", endpoint.model, step_idx + 1),
        });

        let (step_content, step_thinking, tool_calls, step_usage) = stream_chat_completion(
            runtime,
            &endpoint,
            &messages,
            &tools_schema,
            &req.thread_id,
            turn_id,
            &item_id,
            &cancel,
        )
        .await?;

        if let Some(usage) = step_usage {
            let project_id = runtime.workspace.config().project_slug.clone();
            let call_kind = if req.subagent_id.is_some() {
                "subagent"
            } else {
                "main_turn"
            };
            // Truthful OpenAI-compat cache accounting (matches Desktop v0.9.15/16 — never double-counts cache_read!)
            let uncached_input = if usage.cache_read_tokens > 0
                && usage.cache_write_tokens == 0
                && usage.input_tokens >= usage.cache_read_tokens
            {
                usage.input_tokens - usage.cache_read_tokens
            } else {
                usage.input_tokens
            };
            let total_tokens = if usage.total_tokens > 0 {
                usage.total_tokens
            } else {
                uncached_input + usage.output_tokens + usage.cache_read_tokens + usage.cache_write_tokens
            };
            runtime.record_token_usage(TokenUsageEntry {
                id: String::new(),
                project_id,
                run_id: req.thread_id.clone(),
                subagent_id: req.subagent_id.clone(),
                call_kind: call_kind.to_string(),
                provider: endpoint.provider_name.clone(),
                model: endpoint.model.clone(),
                input_tokens: uncached_input,
                output_tokens: usage.output_tokens,
                cache_read_tokens: usage.cache_read_tokens,
                cache_write_tokens: usage.cache_write_tokens,
                reasoning_tokens: usage.reasoning_tokens,
                total_tokens,
                estimated_cost_usd: None,
                created_at: String::new(),
            });
        }

        if !step_thinking.is_empty() {
            if !all_thinking.is_empty() {
                all_thinking.push('\n');
            }
            all_thinking.push_str(&step_thinking);
        }

        runtime.emit(RuntimeEvent::ItemCompleted {
            thread_id: req.thread_id.clone(),
            turn_id: turn_id.to_string(),
            item_id,
            status: "completed".to_string(),
            summary: if tool_calls.is_empty() {
                format!("{} chars", step_content.len())
            } else {
                format!("{} tool call(s)", tool_calls.len())
            },
        });

        if tool_calls.is_empty() {
            final_answer = step_content;
            break;
        }

        // Append assistant tool_calls message
        let tc_json: Vec<Value> = tool_calls
            .iter()
            .map(|tc| {
                json!({
                    "id": tc.id,
                    "type": "function",
                    "function": {
                        "name": tc.name,
                        "arguments": tc.arguments,
                    }
                })
            })
            .collect();
        messages.push(json!({
            "role": "assistant",
            "content": if step_content.is_empty() { Value::Null } else { Value::String(step_content.clone()) },
            "tool_calls": tc_json,
        }));

        // Partition into parallel-safe read-only calls vs sequential mutating calls (Codex/100x batching)
        let mut parsed_calls: Vec<(usize, StreamedToolCall, Value, bool)> = Vec::with_capacity(tool_calls.len());
        for (idx, tc) in tool_calls.into_iter().enumerate() {
            let args: Value = serde_json::from_str(&tc.arguments).unwrap_or_else(|_| json!({}));
            let parallel = is_tool_call_parallel_safe(&tc.name, &args);
            parsed_calls.push((idx, tc, args, parallel));
        }

        let mut results_by_idx: BTreeMap<usize, (String, String, String, bool, u64)> = BTreeMap::new();

        // 1. Run all parallel-safe read-only tool calls concurrently, deduplicating identical
        //    in-batch read-only calls (prevents redundant duplicate probes observed in live A/B).
        let mut join_set: JoinSet<(usize, String, String, String, bool, u64)> = JoinSet::new();
        let mut sequential_calls = Vec::new();
        let mut ro_dedup_owner: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        let mut ro_dedup_mirrors: Vec<(usize, String, String, usize)> = Vec::new();
        for (idx, tc, args, parallel) in parsed_calls {
            let tool_item_id = format!("tool_{}_{}", step_idx, idx);
            runtime.emit(RuntimeEvent::ItemStarted {
                thread_id: req.thread_id.clone(),
                turn_id: turn_id.to_string(),
                item_id: tool_item_id.clone(),
                kind: "tool".to_string(),
                title: format!(
                    "{} {}",
                    tc.name,
                    args.to_string().chars().take(72).collect::<String>()
                ),
            });
            if parallel {
                let dedup_key = format!("{}::{}", tc.name, args);
                if let Some(&owner_idx) = ro_dedup_owner.get(&dedup_key) {
                    ro_dedup_mirrors.push((idx, tc.id.clone(), tc.name.clone(), owner_idx));
                    continue;
                }
                ro_dedup_owner.insert(dedup_key, idx);
                let run_id_c = req.thread_id.clone();
                let scope_c = target_scope.clone();
                let tc_id = tc.id.clone();
                let tc_name = tc.name.clone();
                let rt_ptr = runtime.clone_lightweight_handles();
                join_set.spawn(async move {
                    let t0 = Instant::now();
                    let (out, cached) = match rt_ptr
                        .execute_tool_unified(&run_id_c, &tc_name, args, &scope_c)
                        .await
                    {
                        Ok((o, c)) => (o, c),
                        Err(e) => (format!("ERROR: {e}"), false),
                    };
                    (idx, tc_id, tc_name, out, cached, t0.elapsed().as_millis() as u64)
                });
            } else {
                sequential_calls.push((idx, tc, args, tool_item_id));
            }
        }

        while let Some(joined) = join_set.join_next().await {
            if let Ok((idx, tc_id, tc_name, out, cached, ms)) = joined {
                let tool_item_id = format!("tool_{}_{}", step_idx, idx);
                runtime.emit(RuntimeEvent::ItemCompleted {
                    thread_id: req.thread_id.clone(),
                    turn_id: turn_id.to_string(),
                    item_id: tool_item_id,
                    status: "completed".to_string(),
                    summary: format!(
                        "{tc_name} ({ms}ms{})",
                        if cached { ", cache=HIT" } else { "" }
                    ),
                });
                results_by_idx.insert(idx, (tc_id, tc_name, out, cached, ms));
            }
        }

        for (dup_idx, tc_id, tc_name, owner_idx) in ro_dedup_mirrors {
            if let Some((_, _, owner_out, _, _)) = results_by_idx.get(&owner_idx).cloned() {
                let tool_item_id = format!("tool_{}_{}", step_idx, dup_idx);
                runtime.emit(RuntimeEvent::ItemCompleted {
                    thread_id: req.thread_id.clone(),
                    turn_id: turn_id.to_string(),
                    item_id: tool_item_id,
                    status: "completed".to_string(),
                    summary: format!("{tc_name} (0ms, cache=DEDUP)"),
                });
                results_by_idx.insert(dup_idx, (tc_id, tc_name, owner_out, true, 0));
            }
        }

        // 2. Run mutating tool calls sequentially in deterministic order
        for (idx, tc, args, tool_item_id) in sequential_calls {
            let t0 = Instant::now();
            let (out, cached) = match runtime
                .execute_tool_unified(&req.thread_id, &tc.name, args.clone(), &target_scope)
                .await
            {
                Ok((o, c)) => (o, c),
                Err(e) => (format!("ERROR: {e}"), false),
            };
            let ms = t0.elapsed().as_millis() as u64;
            if tc.name == "verify_evidence" {
                if let Ok(parsed) = serde_json::from_str::<Value>(&out) {
                    let verified = parsed.get("verified").and_then(|v| v.as_bool()).unwrap_or(false);
                    if verified {
                        if let Ok(b) = serde_json::from_value::<JevVerdictBinding>(
                            parsed.get("binding").cloned().unwrap_or(Value::Null),
                        ) {
                            runtime.emit(RuntimeEvent::JevVerdictIssued {
                                thread_id: req.thread_id.clone(),
                                turn_id: turn_id.to_string(),
                                verified: true,
                                evidence_path: b.evidence_path.clone(),
                                evidence_sha256: b.evidence_sha256.clone(),
                                summary: b.summary.clone(),
                            });
                            last_jev_binding = Some(b);
                        }
                    }
                }
            }
            runtime.emit(RuntimeEvent::ItemCompleted {
                thread_id: req.thread_id.clone(),
                turn_id: turn_id.to_string(),
                item_id: tool_item_id,
                status: "completed".to_string(),
                summary: format!(
                    "{} ({ms}ms{})",
                    tc.name,
                    if cached { ", cache=HIT" } else { "" }
                ),
            });
            results_by_idx.insert(idx, (tc.id, tc.name, out, cached, ms));
        }

        // Append tool results in exact call order (compacting oversized outputs > 12KB)
        for (_idx, (tc_id, tc_name, out, cached, ms)) in results_by_idx {
            let compact_out = if out.len() > 12_288 {
                let head: String = out.chars().take(10_000).collect();
                format!("{head}\n... [truncated {} bytes]", out.len() - head.len())
            } else {
                out
            };
            step_records.push(json!({
                "tool": tc_name,
                "cached": cached,
                "elapsed_ms": ms,
                "preview": compact_out.chars().take(200).collect::<String>(),
            }));
            messages.push(json!({
                "role": "tool",
                "tool_call_id": tc_id,
                "content": compact_out,
            }));
        }

        if step_idx + 1 == max_steps {
            // Final LLM synthesis pass without tool calls so CLI always yields a crisp grounded conclusion
            messages.push(json!({
                "role": "user",
                "content": "Maximum tool steps reached for this turn. Synthesize all verified findings, command evidence, and concrete next steps concisely without calling further tools.",
            }));
            let synth_item = format!("item_synth_{}", &Uuid::new_v4().simple().to_string()[..6]);
            if let Ok((synth_text, _, _, _)) = stream_chat_completion(
                runtime,
                &endpoint,
                &messages,
                &json!([]),
                &req.thread_id,
                turn_id,
                &synth_item,
                &cancel,
            )
            .await
            {
                if !synth_text.trim().is_empty() {
                    final_answer = synth_text;
                }
            }
            if final_answer.trim().is_empty() {
                final_answer = "Reached maximum tool steps for this turn. Use follow-up prompt or `/goal` to continue.".to_string();
            }
        }
    }

    finalize_turn(
        runtime,
        &req.thread_id,
        turn_id,
        final_answer,
        all_thinking,
        step_records,
        last_jev_binding,
        &endpoint.model,
        started.elapsed().as_millis() as u64,
    )
}

#[allow(clippy::too_many_arguments)]
async fn stream_chat_completion(
    runtime: &HandlerRuntime,
    endpoint: &ResolvedLlmEndpoint,
    messages: &[Value],
    tools_schema: &Value,
    thread_id: &str,
    turn_id: &str,
    item_id: &str,
    cancel: &CancellationToken,
) -> Result<(String, String, Vec<StreamedToolCall>, Option<CapturedLlmUsage>)> {
    let url = format!("{}/chat/completions", endpoint.base_url.trim_end_matches('/'));
    let has_tools = tools_schema.as_array().map(|a| !a.is_empty()).unwrap_or(false);
    let mut payload = json!({
        "model": endpoint.model,
        "messages": messages,
        "stream": true,
        "stream_options": { "include_usage": true },
        "prompt_cache_key": format!("handler:{thread_id}"),
    });
    if has_tools {
        payload["tools"] = tools_schema.clone();
        payload["tool_choice"] = json!("auto");
    }

    let mut req_builder = runtime
        .http
        .post(&url)
        .header("x-session-id", thread_id)
        .timeout(Duration::from_secs(180))
        .json(&payload);
    if !endpoint.api_key.is_empty() {
        req_builder = req_builder.bearer_auth(&endpoint.api_key);
    }

    let resp = tokio::select! {
        _ = cancel.cancelled() => return Ok((String::new(), String::new(), Vec::new(), None)),
        r = req_builder.send() => r.map_err(|e| anyhow!("LLM request to {url} failed: {e}"))?,
    };

    if !resp.status().is_success() {
        let code = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(anyhow!(
            "LLM endpoint `{url}` (model `{}`) returned HTTP {code}: {}",
            endpoint.model,
            body.chars().take(400).collect::<String>()
        ));
    }

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    // Non-SSE JSON response fallback
    if content_type.contains("application/json") && !content_type.contains("text/event-stream") {
        let body: Value = resp.json().await?;
        let captured_usage = body.get("usage").and_then(CapturedLlmUsage::from_value);
        let msg = body
            .pointer("/choices/0/message")
            .cloned()
            .unwrap_or(Value::Null);
        let raw_content = msg
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let separated = split_think_and_content(&raw_content);
        let reasoning = msg
            .get("reasoning_content")
            .and_then(|v| v.as_str())
            .map(ToString::to_string)
            .unwrap_or(separated.thinking);
        let clean = separated.content;
        if !clean.is_empty() {
            runtime.emit(RuntimeEvent::ItemDelta {
                thread_id: thread_id.to_string(),
                turn_id: turn_id.to_string(),
                item_id: item_id.to_string(),
                delta: clean.clone(),
            });
        }
        let mut calls = Vec::new();
        if let Some(arr) = msg.get("tool_calls").and_then(|v| v.as_array()) {
            for (idx, tc) in arr.iter().enumerate() {
                calls.push(StreamedToolCall {
                    id: tc
                        .get("id")
                        .and_then(|v| v.as_str())
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("call_{idx}")),
                    name: tc
                        .pointer("/function/name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    arguments: tc
                        .pointer("/function/arguments")
                        .and_then(|v| v.as_str())
                        .unwrap_or("{}")
                        .to_string(),
                });
            }
        }
        return Ok((clean, reasoning, calls, captured_usage));
    }

    // Zero-overhead incremental SSE stream reader
    let mut resp = resp;
    let mut buf = String::new();
    let mut full_content = String::new();
    let mut full_thinking = String::new();
    let mut calls_map: BTreeMap<usize, StreamedToolCall> = BTreeMap::new();
    let mut captured_usage: Option<CapturedLlmUsage> = None;

    loop {
        let chunk_opt = tokio::select! {
            _ = cancel.cancelled() => return Ok((full_content, full_thinking, Vec::new(), captured_usage)),
            c = resp.chunk() => c?,
        };
        let Some(bytes) = chunk_opt else {
            break;
        };
        buf.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(nl) = buf.find('\n') {
            let line = buf[..nl].trim().to_string();
            buf.drain(..=nl);
            if line.is_empty() || !line.starts_with("data:") {
                continue;
            }
            let data = line.trim_start_matches("data:").trim();
            if data == "[DONE]" {
                break;
            }
            let Ok(ev) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            if let Some(u) = ev.get("usage").and_then(CapturedLlmUsage::from_value) {
                captured_usage = Some(u);
            }
            let Some(delta) = ev.pointer("/choices/0/delta") else {
                continue;
            };
            if let Some(r) = delta
                .get("reasoning_content")
                .or_else(|| delta.get("reasoning"))
                .and_then(|v| v.as_str())
            {
                if !r.is_empty() {
                    full_thinking.push_str(r);
                }
            }
            if let Some(c) = delta.get("content").and_then(|v| v.as_str()) {
                if !c.is_empty() {
                    full_content.push_str(c);
                    runtime.emit(RuntimeEvent::ItemDelta {
                        thread_id: thread_id.to_string(),
                        turn_id: turn_id.to_string(),
                        item_id: item_id.to_string(),
                        delta: c.to_string(),
                    });
                }
            }
            if let Some(tc_arr) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                for tc in tc_arr {
                    let idx = tc.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    let entry = calls_map.entry(idx).or_default();
                    if let Some(id) = tc.get("id").and_then(|v| v.as_str()) {
                        if !id.is_empty() {
                            entry.id = id.to_string();
                        }
                    }
                    if let Some(name) = tc.pointer("/function/name").and_then(|v| v.as_str()) {
                        entry.name.push_str(name);
                    }
                    if let Some(args) = tc.pointer("/function/arguments").and_then(|v| v.as_str()) {
                        entry.arguments.push_str(args);
                    }
                }
            }
        }
    }

    let separated = split_think_and_content(&full_content);
    if !separated.thinking.is_empty() {
        if !full_thinking.is_empty() {
            full_thinking.push('\n');
        }
        full_thinking.push_str(&separated.thinking);
    }
    let tool_calls: Vec<StreamedToolCall> = calls_map
        .into_values()
        .enumerate()
        .map(|(i, mut tc)| {
            if tc.id.is_empty() {
                tc.id = format!("call_{i}");
            }
            if tc.arguments.trim().is_empty() {
                tc.arguments = "{}".to_string();
            }
            tc
        })
        .filter(|tc| !tc.name.is_empty())
        .collect();

    Ok((separated.content, full_thinking, tool_calls, captured_usage))
}

#[allow(clippy::too_many_arguments)]
fn finalize_turn(
    runtime: &HandlerRuntime,
    thread_id: &str,
    turn_id: &str,
    final_text: String,
    thinking: String,
    steps: Vec<Value>,
    jev_binding: Option<JevVerdictBinding>,
    model_used: &str,
    elapsed_ms: u64,
) -> Result<TurnOutcome> {
    if let Ok(store) = runtime.open_store() {
        let mut msg = ChatMessageRecord::new(thread_id, "assistant", &final_text);
        if !thinking.trim().is_empty() {
            msg.thinking = Some(thinking);
        }
        if !steps.is_empty() {
            msg.steps_json = serde_json::to_string(&steps).ok();
        }
        msg.model_used = Some(model_used.to_string());
        msg.elapsed_ms = Some(elapsed_ms);
        let _ = store.insert_chat_message(&msg);
        let _ = store.update_run_status(thread_id, RunStatus::Completed);
    }

    let jev_verified = jev_binding.is_some();
    runtime.emit(RuntimeEvent::TurnCompleted {
        thread_id: thread_id.to_string(),
        turn_id: turn_id.to_string(),
        status: "completed".to_string(),
        final_text: final_text.clone(),
        jev_verified,
    });

    Ok(TurnOutcome {
        thread_id: thread_id.to_string(),
        turn_id: turn_id.to_string(),
        status: "completed".to_string(),
        final_text,
        jev_binding,
        cache_hits: runtime.tool_cache.stats().hits,
        mcp_metrics: runtime.lazy_mcp.metrics(),
        steps_executed: steps.len(),
        elapsed_ms,
    })
}
