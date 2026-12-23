//! P2: Zero-Preload Dynamic Tool Bus (Lazy MCP Bus + Warm Connection Pool).
//!
//! Eliminates Context Rot when 18+ MCP servers (350+ tools) are mounted:
//! - Turn 0 exposes `<= 12` compact core primitives + `mcp_search_schema(query)` (`< 1,500` tokens).
//! - Full MCP tool schemas are fetched on demand via BM25/keyword search against the warm `McpHub`.
//! - Supports `legacy_eager_schema` fallback toggle for non-standard 3rd-party MCP servers.

use anyhow::{anyhow, Result};
use handler_mcp::{McpCallOutput, McpHub, McpServerStatus, NamespacedTool};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

/// Search result returned by `mcp_search_schema`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaSearchHit {
    pub qualified_name: String,
    pub server_name: String,
    pub tool_name: String,
    pub description: String,
    pub input_schema: Value,
    pub score: f64,
}

/// Telemetry snapshot for Lazy MCP Bus efficiency checks (T29).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LazyMcpMetrics {
    pub total_mounted_servers: usize,
    pub total_registered_tools: usize,
    pub first_turn_tool_count: usize,
    pub first_turn_estimated_tokens: usize,
    pub eager_estimated_tokens: usize,
    pub token_reduction_ratio: f64,
    pub legacy_eager_fallback: bool,
}

/// Warm-pool Lazy MCP Bus wrapping `McpHub`.
pub struct LazyMcpBus {
    hub: Arc<McpHub>,
    legacy_eager_fallback: bool,
}

impl LazyMcpBus {
    pub fn new(hub: Arc<McpHub>) -> Self {
        Self {
            hub,
            legacy_eager_fallback: false,
        }
    }

    pub fn with_legacy_eager_fallback(mut self, enabled: bool) -> Self {
        self.legacy_eager_fallback = enabled;
        self
    }

    pub fn hub(&self) -> &Arc<McpHub> {
        &self.hub
    }

    pub fn statuses(&self) -> &[McpServerStatus] {
        self.hub.statuses()
    }

    pub fn total_tools(&self) -> usize {
        self.hub.list_tools().len()
    }

    /// Returns the compact Turn-0 tool definitions (`<= 12` core primitives including `mcp_search_schema`).
    /// Keeps Turn-0 tool schema budget strictly under `1,500` tokens even with 350+ MCP tools mounted.
    pub fn first_turn_tools_schema(&self) -> Vec<Value> {
        if self.legacy_eager_fallback {
            let mut all = Self::core_first_turn_tools();
            for tool in self.hub.list_tools() {
                all.push(namespaced_to_openai_tool(tool));
            }
            return all;
        }
        Self::core_first_turn_tools()
    }

    /// The exact 12 high-SNR core primitives exposed on Turn 0 (Guided / full profile).
    pub fn core_first_turn_tools() -> Vec<Value> {
        vec![
            fn_tool(
                "run_shell",
                "Execute a command in the scoped workspace/host via warm handler-execd.",
                json!({"type":"object","properties":{"command":{"type":"string"},"cwd":{"type":"string"},"timeout_secs":{"type":"integer"}},"required":["command"]}),
            ),
            fn_tool(
                "read_file",
                "Read a file inside the workspace (line range optional).",
                json!({"type":"object","properties":{"path":{"type":"string"},"start_line":{"type":"integer"},"end_line":{"type":"integer"}},"required":["path"]}),
            ),
            fn_tool(
                "write_file",
                "Atomically write a file inside the scoped workspace.",
                json!({"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"]}),
            ),
            fn_tool(
                "edit_file",
                "Replace exact target text inside a workspace file.",
                json!({"type":"object","properties":{"path":{"type":"string"},"old_text":{"type":"string"},"new_text":{"type":"string"}},"required":["path","old_text","new_text"]}),
            ),
            fn_tool(
                "glob_grep",
                "Search filenames (glob) or file contents (regex) inside workspace.",
                json!({"type":"object","properties":{"pattern":{"type":"string"},"mode":{"type":"string","enum":["glob","grep"]},"path":{"type":"string"}},"required":["pattern"]}),
            ),
            fn_tool(
                "canvas_upsert_node",
                "Upsert a node on the shared Research/Motivation Canvas.",
                json!({"type":"object","properties":{"node_id":{"type":"string"},"title":{"type":"string"},"kind":{"type":"string"},"parent_ids":{"type":"array","items":{"type":"string"}}},"required":["node_id","title"]}),
            ),
            fn_tool(
                "report_finding",
                "Submit a JEV-verifiable finding or Flag with disk evidence path.",
                json!({"type":"object","properties":{"title":{"type":"string"},"severity":{"type":"string"},"evidence_path":{"type":"string"},"summary":{"type":"string"}},"required":["title","evidence_path"]}),
            ),
            fn_tool(
                "skill_load",
                "Load a built-in offensive/RE/PWN/Web skill playbook by slug or query.",
                json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}),
            ),
            fn_tool(
                "kb_search",
                "Search the 5 local FTS5 knowledge bases & past CTF writeups.",
                json!({"type":"object","properties":{"query":{"type":"string"},"limit":{"type":"integer"}},"required":["query"]}),
            ),
            fn_tool(
                "memory_query",
                "Read or write workspace blackboard memory.",
                json!({"type":"object","properties":{"op":{"type":"string","enum":["read","write"]},"key":{"type":"string"},"value":{"type":"string"}},"required":["op","key"]}),
            ),
            fn_tool(
                "mcp_search_schema",
                "Search mounted MCP servers (350+ tools) and fetch exact JSON schemas on demand.",
                json!({"type":"object","properties":{"query":{"type":"string"},"limit":{"type":"integer"}},"required":["query"]}),
            ),
            fn_tool(
                "mcp_call",
                "Invoke any discovered MCP tool (`server:tool`) over the warm persistent pool.",
                json!({"type":"object","properties":{"qualified_name":{"type":"string"},"arguments":{"type":"object"}},"required":["qualified_name","arguments"]}),
            ),
        ]
    }

    /// Minimal-profile Turn-0 tools (compact surface: `run_shell`, `submit_flag`, `kb_search`,
    /// plus optional 4 high-leverage RE inspection primitives when `include_re_primitives = true`).
    pub fn minimal_first_turn_tools(include_re_primitives: bool) -> Vec<Value> {
        let mut tools = vec![
            fn_tool(
                "run_shell",
                "Execute a command in the native workspace/host shell (h.py preinstalled for multi-step HTTP).",
                json!({"type":"object","properties":{"command":{"type":"string"},"cwd":{"type":"string"},"timeout_secs":{"type":"integer"}},"required":["command"]}),
            ),
            fn_tool(
                "submit_flag",
                "Atomically deduplicate and submit a verified flag, recording receipts to .handler/submissions.jsonl.",
                json!({"type":"object","properties":{"challenge_id":{"type":"string"},"flag":{"type":"string"}},"required":["challenge_id","flag"]}),
            ),
            fn_tool(
                "lookup_kb",
                "Search local knowledge bases and prior writeups on demand.",
                json!({"type":"object","properties":{"query":{"type":"string"},"limit":{"type":"integer"}},"required":["query"]}),
            ),
        ];
        if include_re_primitives {
            tools.extend(Self::re_core_primitives());
        }
        tools
    }

    /// Pruned 4 core RE inspection primitives (replaces 229-tool eager RE schema dumps).
    /// Exposes strictly `<= 5` tools (`list_functions`, `decompile_func`, `get_xrefs`, `find_strings`).
    pub fn re_core_primitives() -> Vec<Value> {
        vec![
            fn_tool(
                "list_functions",
                "List functions (address, name, size) in the loaded binary.",
                json!({"type":"object","properties":{"binary":{"type":"string"},"filter":{"type":"string"},"limit":{"type":"integer"}},"required":["binary"]}),
            ),
            fn_tool(
                "decompile_func",
                "Decompile a specific function by name or hex address into pseudocode.",
                json!({"type":"object","properties":{"binary":{"type":"string"},"target":{"type":"string"}},"required":["binary","target"]}),
            ),
            fn_tool(
                "get_xrefs",
                "Retrieve cross-references (callers/callees/data refs) for a symbol or address.",
                json!({"type":"object","properties":{"binary":{"type":"string"},"target":{"type":"string"}},"required":["binary","target"]}),
            ),
            fn_tool(
                "find_strings",
                "Search printable ASCII/UTF-16 strings and their addresses inside the binary.",
                json!({"type":"object","properties":{"binary":{"type":"string"},"pattern":{"type":"string"},"limit":{"type":"integer"}},"required":["binary"]}),
            ),
        ]
    }

    /// Prunes any raw RE MCP tool list (e.g. 229 tools) down to strictly `<= 5` high-leverage primitives.
    pub fn prune_re_tools(&self) -> Vec<Value> {
        let allowed = [
            "list_functions",
            "decompile_func",
            "decompile_function",
            "get_xrefs",
            "find_strings",
            "gdb",
        ];
        let mut matched: Vec<Value> = self
            .hub
            .list_tools()
            .into_iter()
            .filter(|t| {
                let tn = t.tool_name.to_ascii_lowercase();
                allowed.iter().any(|a| tn == *a || tn.contains(a))
            })
            .take(5)
            .map(namespaced_to_openai_tool)
            .collect();
        if matched.is_empty() {
            matched = Self::re_core_primitives();
        }
        matched.truncate(5);
        matched
    }

    /// Searches all connected MCP tools by keyword relevance and returns full schemas for top-k hits.
    pub fn search_schema(&self, query: &str, limit: usize) -> Vec<SchemaSearchHit> {
        let cap = limit.clamp(1, 20);
        let q_lower = query.to_lowercase();
        let tokens: Vec<&str> = q_lower
            .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
            .filter(|s| !s.is_empty())
            .collect();

        let mut scored: Vec<SchemaSearchHit> = self
            .hub
            .list_tools()
            .into_iter()
            .filter_map(|t| {
                let score = score_tool(t, &q_lower, &tokens);
                if score > 0.0 || tokens.is_empty() {
                    Some(SchemaSearchHit {
                        qualified_name: t.qualified_name.clone(),
                        server_name: t.server_name.clone(),
                        tool_name: t.tool_name.clone(),
                        description: t.description.clone(),
                        input_schema: t.input_schema.clone(),
                        score: if tokens.is_empty() { 1.0 } else { score },
                    })
                } else {
                    None
                }
            })
            .collect();

        scored.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.qualified_name.cmp(&b.qualified_name))
        });
        scored.truncate(cap);
        scored
    }

    /// Calls a tool via the warm persistent connection pool and measures latency in microseconds.
    pub async fn call_warm(
        &self,
        qualified_name: &str,
        arguments: Value,
        run_id: &str,
        action_id: &str,
        artifacts_dir: &Path,
        max_inline_bytes: usize,
    ) -> Result<(McpCallOutput, u64)> {
        let t0 = Instant::now();
        let out = self
            .hub
            .call_tool(
                qualified_name,
                arguments,
                run_id,
                action_id,
                artifacts_dir,
                max_inline_bytes,
            )
            .await
            .map_err(|e| anyhow!("warm mcp call `{qualified_name}` failed: {e}"))?;
        let elapsed_us = t0.elapsed().as_micros() as u64;
        Ok((out, elapsed_us))
    }

    /// Computes first-turn vs eager token budget metrics.
    pub fn metrics(&self) -> LazyMcpMetrics {
        let first_turn = self.first_turn_tools_schema();
        let first_turn_tokens = estimate_schema_tokens(&first_turn);

        let mut eager_all = Self::core_first_turn_tools();
        for t in self.hub.list_tools() {
            eager_all.push(namespaced_to_openai_tool(t));
        }
        let eager_tokens = estimate_schema_tokens(&eager_all);
        let ratio = if first_turn_tokens > 0 {
            eager_tokens as f64 / first_turn_tokens as f64
        } else {
            1.0
        };

        LazyMcpMetrics {
            total_mounted_servers: self.hub.statuses().len(),
            total_registered_tools: self.hub.list_tools().len(),
            first_turn_tool_count: first_turn.len(),
            first_turn_estimated_tokens: first_turn_tokens,
            eager_estimated_tokens: eager_tokens,
            token_reduction_ratio: ratio,
            legacy_eager_fallback: self.legacy_eager_fallback,
        }
    }
}

/// Deterministic token estimator (~4 UTF-8 chars per token for JSON schemas).
pub fn estimate_schema_tokens(tools: &[Value]) -> usize {
    let serialized = serde_json::to_string(tools).unwrap_or_default();
    (serialized.len() + 3) / 4
}

fn fn_tool(name: &str, description: &str, parameters: Value) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": parameters
        }
    })
}

fn namespaced_to_openai_tool(t: &NamespacedTool) -> Value {
    fn_tool(&t.qualified_name, &t.description, t.input_schema.clone())
}

fn score_tool(tool: &NamespacedTool, full_q: &str, tokens: &[&str]) -> f64 {
    let qn = tool.qualified_name.to_lowercase();
    let sn = tool.server_name.to_lowercase();
    let tn = tool.tool_name.to_lowercase();
    let desc = tool.description.to_lowercase();

    let mut score = 0.0;
    if qn == full_q || tn == full_q {
        score += 100.0;
    } else if qn.contains(full_q) {
        score += 40.0;
    }

    for tok in tokens {
        if tn == *tok {
            score += 30.0;
        } else if tn.contains(tok) {
            score += 15.0;
        }
        if sn == *tok || sn.contains(tok) {
            score += 12.0;
        }
        if desc.contains(tok) {
            score += 6.0;
        }
    }
    score
}
