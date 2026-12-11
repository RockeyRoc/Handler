use std::sync::Arc;

use async_trait::async_trait;
use handler_brain::{
    MemoryKind, MemoryReadStatus, MemoryScope, MemoryVerdict, SharedMemoryEngine,
    SharedMemoryWriteRequest,
};
use serde_json::{json, Value};

use crate::builtin::{text_err, text_ok, BuiltinMcpServer};
use crate::error::McpResult;
use crate::protocol::{McpCallResult, McpToolInfo};

/// Built-in Rust native Multi-Agent Shared Memory MCP Server (`memory_*` tools).
pub struct MemoryMcpServer {
    engine: Arc<SharedMemoryEngine>,
    default_project_id: Option<String>,
    default_agent_id: Option<String>,
}

impl MemoryMcpServer {
    pub fn new(engine: Arc<SharedMemoryEngine>) -> Self {
        Self {
            engine,
            default_project_id: None,
            default_agent_id: None,
        }
    }

    pub fn with_defaults(
        mut self,
        project_id: Option<String>,
        agent_id: Option<String>,
    ) -> Self {
        self.default_project_id = project_id;
        self.default_agent_id = agent_id;
        self
    }

    pub fn engine(&self) -> &Arc<SharedMemoryEngine> {
        &self.engine
    }
}

#[async_trait]
impl BuiltinMcpServer for MemoryMcpServer {
    fn name(&self) -> &str {
        "memory"
    }

    fn list_tools(&self) -> Vec<McpToolInfo> {
        vec![
            McpToolInfo {
                name: "memory_search".to_string(),
                description:
                    "Search Handler Shared Memory (FTS5 + 2-hop [[wikilink]] spreading + optional embedding RRF)."
                        .to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Search query keywords" },
                        "scope": { "type": "string", "enum": ["everywhere", "project", "agent"] },
                        "kind": { "type": "string", "enum": ["user", "feedback", "project", "reference", "finding"] },
                        "project_id": { "type": "string" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                    },
                    "required": ["query"]
                }),
            },
            McpToolInfo {
                name: "memory_read".to_string(),
                description:
                    "Read a Shared Memory note by slug. Returns Unknown if missing or corrupted instead of guessing."
                        .to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "slug": { "type": "string", "description": "Unique memory slug" }
                    },
                    "required": ["slug"]
                }),
            },
            McpToolInfo {
                name: "memory_write".to_string(),
                description:
                    "Write or update an atomic Shared Memory note. Findings targeting shared project/everywhere scope require Confirmed verdict + non-empty evidence_path or human_confirmed; otherwise anti-hallucination gate downgrades to agent scope."
                        .to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "slug": { "type": "string" },
                        "scope": { "type": "string", "enum": ["everywhere", "project", "agent"] },
                        "kind": { "type": "string", "enum": ["user", "feedback", "project", "reference", "finding"] },
                        "title": { "type": "string" },
                        "body": { "type": "string" },
                        "project_id": { "type": "string" },
                        "agent_id": { "type": "string" },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "verdict": { "type": "string", "enum": ["Confirmed", "Draft"] },
                        "evidence_path": { "type": "string" },
                        "pinned": { "type": "boolean" },
                        "human_confirmed": { "type": "boolean" },
                        "strict_gate": { "type": "boolean" }
                    },
                    "required": ["scope", "kind", "title", "body"]
                }),
            },
            McpToolInfo {
                name: "memory_delete".to_string(),
                description: "Delete a Shared Memory note by slug.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "slug": { "type": "string" }
                    },
                    "required": ["slug"]
                }),
            },
            McpToolInfo {
                name: "memory_link".to_string(),
                description:
                    "Create a bidirectional [[slug]] graph link between two memory notes."
                        .to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "from_slug": { "type": "string" },
                        "to_slug": { "type": "string" }
                    },
                    "required": ["from_slug", "to_slug"]
                }),
            },
        ]
    }

    async fn call_tool(&self, tool_name: &str, arguments: Value) -> McpResult<McpCallResult> {
        let local = tool_name
            .strip_prefix("memory::")
            .or_else(|| tool_name.strip_prefix("memory:"))
            .unwrap_or(tool_name)
            .to_string();

        match local.as_str() {
            "memory_search" => {
                let query = arguments
                    .get("query")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let scope = arguments
                    .get("scope")
                    .and_then(|v| v.as_str())
                    .and_then(MemoryScope::parse);
                let kind = arguments
                    .get("kind")
                    .and_then(|v| v.as_str())
                    .and_then(MemoryKind::parse);
                let project_id = arguments
                    .get("project_id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| self.default_project_id.clone());
                let limit = arguments
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(10) as usize;

                match self
                    .engine
                    .search_hybrid(&query, scope, kind, project_id.as_deref(), limit)
                    .await
                {
                    Ok(hits) => Ok(text_ok(json!({
                        "count": hits.len(),
                        "hits": hits
                    }))),
                    Err(e) => Ok(text_err(format!("memory_search error: {e}"))),
                }
            }
            "memory_read" => {
                let Some(slug) = arguments.get("slug").and_then(|v| v.as_str()) else {
                    return Ok(text_err("missing required field `slug`"));
                };
                match self.engine.read(slug) {
                    Ok(MemoryReadStatus::Ok { record, body }) => Ok(text_ok(json!({
                        "status": "ok",
                        "record": record,
                        "body": body
                    }))),
                    Ok(MemoryReadStatus::Unknown { slug, reason }) => Ok(text_ok(json!({
                        "status": "unknown",
                        "slug": slug,
                        "reason": reason
                    }))),
                    Err(e) => Ok(text_err(format!("memory_read error: {e}"))),
                }
            }
            "memory_write" => {
                let Some(scope_str) = arguments.get("scope").and_then(|v| v.as_str()) else {
                    return Ok(text_err("missing required field `scope`"));
                };
                let Some(scope) = MemoryScope::parse(scope_str) else {
                    return Ok(text_err(format!("invalid memory scope: {scope_str}")));
                };
                let Some(kind_str) = arguments.get("kind").and_then(|v| v.as_str()) else {
                    return Ok(text_err("missing required field `kind`"));
                };
                let Some(kind) = MemoryKind::parse(kind_str) else {
                    return Ok(text_err(format!("invalid memory kind: {kind_str}")));
                };
                let Some(title) = arguments.get("title").and_then(|v| v.as_str()) else {
                    return Ok(text_err("missing required field `title`"));
                };
                let Some(body) = arguments.get("body").and_then(|v| v.as_str()) else {
                    return Ok(text_err("missing required field `body`"));
                };

                let tags = arguments
                    .get("tags")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();

                let verdict = arguments
                    .get("verdict")
                    .and_then(|v| v.as_str())
                    .and_then(MemoryVerdict::parse);

                let req = SharedMemoryWriteRequest {
                    slug: arguments
                        .get("slug")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    scope,
                    project_id: arguments
                        .get("project_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| self.default_project_id.clone()),
                    agent_id: arguments
                        .get("agent_id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                        .or_else(|| self.default_agent_id.clone()),
                    kind,
                    title: title.to_string(),
                    body: body.to_string(),
                    tags,
                    verdict,
                    evidence_path: arguments
                        .get("evidence_path")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    pinned: arguments
                        .get("pinned")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    human_confirmed: arguments
                        .get("human_confirmed")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    strict_gate: arguments
                        .get("strict_gate")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                };

                match self.engine.write(req) {
                    Ok(rec) => Ok(text_ok(json!(rec))),
                    Err(e) => Ok(text_err(format!("memory_write error: {e}"))),
                }
            }
            "memory_delete" => {
                let Some(slug) = arguments.get("slug").and_then(|v| v.as_str()) else {
                    return Ok(text_err("missing required field `slug`"));
                };
                match self.engine.delete(slug) {
                    Ok(deleted) => Ok(text_ok(json!({ "slug": slug, "deleted": deleted }))),
                    Err(e) => Ok(text_err(format!("memory_delete error: {e}"))),
                }
            }
            "memory_link" => {
                let Some(from_slug) = arguments.get("from_slug").and_then(|v| v.as_str()) else {
                    return Ok(text_err("missing required field `from_slug`"));
                };
                let Some(to_slug) = arguments.get("to_slug").and_then(|v| v.as_str()) else {
                    return Ok(text_err("missing required field `to_slug`"));
                };
                match self.engine.link(from_slug, to_slug) {
                    Ok(links) => Ok(text_ok(json!({
                        "from_slug": from_slug,
                        "to_slug": to_slug,
                        "links": links
                    }))),
                    Err(e) => Ok(text_err(format!("memory_link error: {e}"))),
                }
            }
            _ => Ok(text_err(format!("unknown memory tool: {local}"))),
        }
    }
}
