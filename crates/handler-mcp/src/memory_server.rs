use std::sync::Arc;

use async_trait::async_trait;
use handler_brain::{
    extract_query_terms, MemoryKind, MemoryReadStatus, MemoryScope, MemoryVerdict,
    SharedMemoryEngine, SharedMemoryWriteRequest,
};
use serde_json::{json, Value};

use crate::builtin::{text_err, text_ok, BuiltinMcpServer};
use crate::error::McpResult;
use crate::kb_server::KnowledgeBaseEngine;
use crate::protocol::{McpCallResult, McpToolInfo};

/// Built-in Rust native Multi-Agent Shared Memory MCP Server (`builtin://memory`).
/// Replaces legacy `npx @modelcontextprotocol/server-memory` with SQLite FTS5 + 3-stage
/// relaxed hybrid search + `[[slug]]` graph spreading + optional `/v1/embeddings` RRF + KB fallback.
pub struct MemoryMcpServer {
    engine: Arc<SharedMemoryEngine>,
    kb_fallback: Option<Arc<KnowledgeBaseEngine>>,
    default_project_id: Option<String>,
    default_agent_id: Option<String>,
}

impl MemoryMcpServer {
    pub fn new(engine: Arc<SharedMemoryEngine>) -> Self {
        Self {
            engine,
            kb_fallback: None,
            default_project_id: None,
            default_agent_id: None,
        }
    }

    pub fn with_kb_fallback(mut self, kb: Arc<KnowledgeBaseEngine>) -> Self {
        self.kb_fallback = Some(kb);
        self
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
                    "Search Handler Shared Memory with 3-stage relaxed hybrid retrieval (CN/EN entity extraction, FTS5 exact->OR BM25, optional embedding RRF, [[slug]] graph expansion, and offline KB fallback)."
                        .to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Search query keywords or natural sentence" },
                        "scope": { "type": "string", "enum": ["everywhere", "project", "agent"] },
                        "kind": { "type": "string", "enum": ["user", "feedback", "project", "reference", "finding"] },
                        "project_id": { "type": "string" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 50 }
                    },
                    "required": ["query"]
                }),
            },
            McpToolInfo {
                name: "memory_upsert".to_string(),
                description:
                    "Create or update a Shared Memory note (canonical alias for memory_upsert_entity / memory_write). Accepts title/name/key and body/content/text/value."
                        .to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "slug": { "type": "string" },
                        "scope": { "type": "string", "enum": ["everywhere", "project", "agent"] },
                        "kind": { "type": "string", "enum": ["user", "feedback", "project", "reference", "finding", "lesson_learned"] },
                        "title": { "type": "string" },
                        "name": { "type": "string" },
                        "body": { "type": "string" },
                        "content": { "type": "string" },
                        "project_id": { "type": "string" },
                        "agent_id": { "type": "string" },
                        "tags": { "type": "array", "items": { "type": "string" } },
                        "verdict": { "type": "string", "enum": ["Confirmed", "Draft"] },
                        "evidence_path": { "type": "string" },
                        "pinned": { "type": "boolean" },
                        "human_confirmed": { "type": "boolean" }
                    },
                    "required": ["title", "body"]
                }),
            },
            McpToolInfo {
                name: "memory_upsert_entity".to_string(),
                description:
                    "Create or update a Shared Memory entity/note (also aliased as memory_write). Confirmed findings targeting shared scope require Confirmed verdict + evidence_path."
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
                    "required": ["title", "body"]
                }),
            },
            McpToolInfo {
                name: "memory_link_relation".to_string(),
                description:
                    "Create a bidirectional [[slug]] graph relation between two memory entities (also aliased as memory_link)."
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
            McpToolInfo {
                name: "memory_read_graph".to_string(),
                description:
                    "Read the current Shared Memory knowledge graph (entities and bidirectional [[slug]] relations)."
                        .to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "project_id": { "type": "string" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 200 }
                    }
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
            .or_else(|| tool_name.strip_prefix("memory-mcp__"))
            .or_else(|| tool_name.strip_prefix("memory__"))
            .unwrap_or(tool_name)
            .to_string();

        match local.as_str() {
            "memory_search" | "search_nodes" => {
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

                let extracted_terms = extract_query_terms(&query);
                match self
                    .engine
                    .search_hybrid(&query, scope, kind, project_id.as_deref(), limit)
                    .await
                {
                    Ok(hits) => {
                        let total_records = self.engine.total_records();
                        let memory_store_empty = total_records == 0;
                        let mut fallback_kb_candidates: Vec<Value> = Vec::new();
                        if hits.is_empty() {
                            if let Some(kb) = &self.kb_fallback {
                                // Try extracted technical terms first, then raw query
                                let kb_q = if extracted_terms.is_empty() {
                                    query.clone()
                                } else {
                                    extracted_terms.iter().take(4).cloned().collect::<Vec<_>>().join(" ")
                                };
                                if let Ok(kb_hits) = kb.search(&kb_q, None, None, 3) {
                                    for h in kb_hits {
                                        fallback_kb_candidates.push(json!({
                                            "path": h.path,
                                            "title": h.title,
                                            "category": h.category,
                                            "snippet": h.snippet,
                                            "score": h.score,
                                        }));
                                    }
                                }
                            }
                        }

                        let mut payload = json!({
                            "count": hits.len(),
                            "hits": hits,
                            "memory_store_empty": memory_store_empty,
                            "total_memory_records": total_records,
                            "extracted_terms": extracted_terms,
                            "fallback_kb_hits": fallback_kb_candidates.len(),
                        });
                        if !fallback_kb_candidates.is_empty() {
                            payload["kb_candidates"] = json!(fallback_kb_candidates);
                        }
                        if hits.is_empty() {
                            payload["note"] = json!(if memory_store_empty {
                                format!(
                                    "memory_store_empty: 0 records; fallback_kb_hits: {}",
                                    fallback_kb_candidates.len()
                                )
                            } else {
                                format!(
                                    "no matching memory records out of {total_records}; fallback_kb_hits: {}",
                                    fallback_kb_candidates.len()
                                )
                            });
                        }
                        Ok(text_ok(payload))
                    }
                    Err(e) => Ok(text_err(format!("memory_search error: {e}"))),
                }
            }
            "memory_read_graph" | "read_graph" => {
                let project_id = arguments
                    .get("project_id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| self.default_project_id.clone());
                let limit = arguments
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(50) as usize;
                match self.engine.read_graph(project_id.as_deref(), limit) {
                    Ok((entities, relations)) => {
                        let rel_json: Vec<Value> = relations
                            .into_iter()
                            .map(|(a, b)| json!({ "from": a, "to": b }))
                            .collect();
                        Ok(text_ok(json!({
                            "entity_count": entities.len(),
                            "relation_count": rel_json.len(),
                            "entities": entities,
                            "relations": rel_json
                        })))
                    }
                    Err(e) => Ok(text_err(format!("memory_read_graph error: {e}"))),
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
            "memory_write" | "memory_upsert" | "memory_upsert_entity" | "create_entities" => {
                // Support standard graph-memory batch format `entities: [{name, entityType, observations}]`
                if let Some(arr) = arguments.get("entities").and_then(|v| v.as_array()) {
                    let mut created = Vec::new();
                    for item in arr {
                        let title = item
                            .get("name")
                            .or_else(|| item.get("title"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim();
                        if title.is_empty() {
                            continue;
                        }
                        let obs = item
                            .get("observations")
                            .and_then(|v| v.as_array())
                            .map(|o| {
                                o.iter()
                                    .filter_map(|x| x.as_str())
                                    .collect::<Vec<_>>()
                                    .join("\n- ")
                            })
                            .unwrap_or_default();
                        let body = item
                            .get("body")
                            .or_else(|| item.get("content"))
                            .and_then(|v| v.as_str())
                            .map(ToString::to_string)
                            .unwrap_or_else(|| {
                                if obs.is_empty() {
                                    title.to_string()
                                } else {
                                    format!("- {obs}")
                                }
                            });
                        let req = SharedMemoryWriteRequest {
                            slug: None,
                            scope: MemoryScope::Project,
                            project_id: self.default_project_id.clone(),
                            agent_id: self.default_agent_id.clone(),
                            kind: MemoryKind::Project,
                            title: title.to_string(),
                            body,
                            tags: item
                                .get("entityType")
                                .and_then(|v| v.as_str())
                                .map(|s| vec![s.to_string()])
                                .unwrap_or_default(),
                            verdict: None,
                            evidence_path: None,
                            pinned: false,
                            human_confirmed: false,
                            strict_gate: false,
                        };
                        if let Ok(rec) = self.engine.write(req) {
                            created.push(rec);
                        }
                    }
                    return Ok(text_ok(json!({ "success": 1, "count": created.len(), "entities": created })));
                }

                let resolved_project_id = arguments
                    .get("project_id")
                    .or_else(|| arguments.get("project"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .or_else(|| self.default_project_id.clone());

                let scope = match arguments.get("scope").and_then(|v| v.as_str()) {
                    Some(s) => match MemoryScope::parse(s) {
                        Some(v) => v,
                        None => return Ok(text_err(format!("invalid memory scope: {s}"))),
                    },
                    None if matches!(local.as_str(), "memory_upsert" | "memory_upsert_entity") => {
                        if resolved_project_id.is_some() {
                            MemoryScope::Project
                        } else {
                            MemoryScope::Agent
                        }
                    }
                    None => return Ok(text_err("missing required field `scope`")),
                };
                let kind = match arguments
                    .get("kind")
                    .or_else(|| arguments.get("type"))
                    .or_else(|| arguments.get("entity_type"))
                    .and_then(|v| v.as_str())
                {
                    Some(s) => match MemoryKind::parse(s) {
                        Some(v) => v,
                        None => return Ok(text_err(format!("invalid memory kind: {s}"))),
                    },
                    None if matches!(local.as_str(), "memory_upsert" | "memory_upsert_entity") => {
                        if scope == MemoryScope::Everywhere {
                            MemoryKind::LessonLearned
                        } else {
                            MemoryKind::Project
                        }
                    }
                    None => return Ok(text_err("missing required field `kind`")),
                };
                let Some(title) = arguments
                    .get("title")
                    .or_else(|| arguments.get("name"))
                    .or_else(|| arguments.get("key"))
                    .or_else(|| arguments.get("slug"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("missing required field `title` (aliases: name, key, slug)"));
                };
                let Some(body) = arguments
                    .get("body")
                    .or_else(|| arguments.get("content"))
                    .or_else(|| arguments.get("text"))
                    .or_else(|| arguments.get("value"))
                    .or_else(|| arguments.get("summary"))
                    .and_then(|v| v.as_str())
                else {
                    return Ok(text_err("missing required field `body` (aliases: content, text, value, summary)"));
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
                    project_id: resolved_project_id,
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
                    Ok(rec) => Ok(text_ok(json!({
                        "success": 1,
                        "ok": true,
                        "slug": rec.slug,
                        "scope": rec.scope,
                        "kind": rec.kind,
                        "record": rec,
                    }))),
                    Err(e) => Ok(text_err(format!("memory_upsert/write error: {e}"))),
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
            "memory_link" | "memory_link_relation" | "create_relations" => {
                if let Some(arr) = arguments.get("relations").and_then(|v| v.as_array()) {
                    let mut linked = Vec::new();
                    for item in arr {
                        let f = item.get("from").or_else(|| item.get("from_slug")).and_then(|v| v.as_str());
                        let t = item.get("to").or_else(|| item.get("to_slug")).and_then(|v| v.as_str());
                        if let (Some(from_s), Some(to_s)) = (f, t) {
                            if let Ok(links) = self.engine.link(from_s, to_s) {
                                linked.push(json!({ "from_slug": from_s, "to_slug": to_s, "links": links }));
                            }
                        }
                    }
                    return Ok(text_ok(json!({ "count": linked.len(), "relations": linked })));
                }
                let Some(from_slug) = arguments
                    .get("from_slug")
                    .or_else(|| arguments.get("from"))
                    .and_then(|v| v.as_str())
                else {
                    return Ok(text_err("missing required field `from_slug`"));
                };
                let Some(to_slug) = arguments
                    .get("to_slug")
                    .or_else(|| arguments.get("to"))
                    .and_then(|v| v.as_str())
                else {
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
