//! Persistent Tool Execution Log & Global Traffic / Tamper Hooks Store (v0.9.11).
//!
//! Backs Pentest mode's `>_ 工具执行` table (Image 12) and `流量` global recording proxy
//! (`请求记录` + `篡改钩子 (Hooks)` + HAR import/export + finding linking, Image 13)
//! inside `<HANDLER_HOME>/handler.db`.

use std::path::Path;

use chrono::Utc;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::error::StoreResult;

const OPS_TELEMETRY_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS pt_tool_executions (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL DEFAULT '',
    task_id TEXT NOT NULL DEFAULT '',
    executor TEXT NOT NULL DEFAULT 'handler-local',
    tool_name TEXT NOT NULL,
    input_preview TEXT NOT NULL DEFAULT '',
    output_preview TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'succeeded',
    exit_code INTEGER,
    elapsed_ms INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_pt_tool_exec_time ON pt_tool_executions(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_pt_tool_exec_task ON pt_tool_executions(task_id, created_at DESC);

CREATE TABLE IF NOT EXISTS pt_traffic_records (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL DEFAULT '',
    task_id TEXT NOT NULL DEFAULT '',
    host TEXT NOT NULL,
    method TEXT NOT NULL,
    url TEXT NOT NULL,
    path TEXT NOT NULL DEFAULT '',
    status_code INTEGER NOT NULL DEFAULT 0,
    content_type TEXT NOT NULL DEFAULT '',
    response_length INTEGER NOT NULL DEFAULT 0,
    traffic_type TEXT NOT NULL DEFAULT 'proxy',
    request_raw TEXT NOT NULL DEFAULT '',
    response_raw TEXT NOT NULL DEFAULT '',
    linked_finding_id TEXT,
    captured_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_pt_traffic_time ON pt_traffic_records(captured_at DESC);
CREATE INDEX IF NOT EXISTS idx_pt_traffic_host ON pt_traffic_records(host, captured_at DESC);

CREATE TABLE IF NOT EXISTS pt_traffic_hooks (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    scope_host TEXT NOT NULL DEFAULT '*',
    path_pattern TEXT NOT NULL DEFAULT '*',
    phase TEXT NOT NULL DEFAULT 'request',
    action_kind TEXT NOT NULL DEFAULT 'replace_header',
    match_expr TEXT NOT NULL DEFAULT '',
    replace_value TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolExecutionRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub task_id: String,
    #[serde(default)]
    pub executor: String,
    pub tool_name: String,
    #[serde(default)]
    pub input_preview: String,
    #[serde(default)]
    pub output_preview: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub elapsed_ms: i64,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolExecutionQuery {
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub page: usize,
    #[serde(default)]
    pub page_size: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrafficRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub project_id: String,
    #[serde(default)]
    pub task_id: String,
    pub host: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub status_code: i64,
    #[serde(default)]
    pub content_type: String,
    #[serde(default)]
    pub response_length: i64,
    #[serde(default)]
    pub traffic_type: String,
    #[serde(default)]
    pub request_raw: String,
    #[serde(default)]
    pub response_raw: String,
    #[serde(default)]
    pub linked_finding_id: Option<String>,
    #[serde(default)]
    pub captured_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrafficQuery {
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub status_group: Option<String>,
    #[serde(default)]
    pub traffic_type: Option<String>,
    #[serde(default)]
    pub response_keyword: Option<String>,
    #[serde(default)]
    pub path_filter: Option<String>,
    #[serde(default)]
    pub min_len: Option<i64>,
    #[serde(default)]
    pub max_len: Option<i64>,
    #[serde(default)]
    pub start_time: Option<String>,
    #[serde(default)]
    pub end_time: Option<String>,
    #[serde(default)]
    pub page: usize,
    #[serde(default)]
    pub page_size: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrafficHookRecord {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub scope_host: String,
    #[serde(default)]
    pub path_pattern: String,
    #[serde(default)]
    pub phase: String,
    #[serde(default)]
    pub action_kind: String,
    #[serde(default)]
    pub match_expr: String,
    #[serde(default)]
    pub replace_value: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

fn default_true() -> bool {
    true
}

fn parse_url_host_path(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let (host_port, path_part) = match without_scheme.find('/') {
        Some(idx) => (&without_scheme[..idx], &without_scheme[idx..]),
        None => (without_scheme, "/"),
    };
    let host = host_port.split(':').next().unwrap_or("unknown").to_string();
    let path = path_part.split('?').next().unwrap_or("/").to_string();
    (if host.is_empty() { "unknown".into() } else { host }, if path.is_empty() { "/".into() } else { path })
}

pub struct OpsTelemetryStore {
    conn: Connection,
}

impl OpsTelemetryStore {
    pub fn open(db_path: &Path) -> StoreResult<Self> {
        if let Some(parent) = db_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(db_path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.busy_timeout(std::time::Duration::from_millis(5000))?;
        conn.execute_batch(OPS_TELEMETRY_SCHEMA_SQL)?;
        Ok(Self { conn })
    }

    pub fn open_default() -> StoreResult<Self> {
        let db = handler_core::paths::db_path();
        Self::open(&db)
    }

    pub fn record_tool_execution(&self, rec: &ToolExecutionRecord) -> StoreResult<String> {
        let id = if rec.id.trim().is_empty() {
            format!("tex_{}", &Uuid::new_v4().simple().to_string()[..12])
        } else {
            rec.id.clone()
        };
        let created_at = if rec.created_at.trim().is_empty() {
            Utc::now().to_rfc3339()
        } else {
            rec.created_at.clone()
        };
        let executor = if rec.executor.trim().is_empty() {
            "handler-local"
        } else {
            rec.executor.as_str()
        };
        let status = if rec.status.trim().is_empty() {
            "succeeded"
        } else {
            rec.status.as_str()
        };
        self.conn.execute(
            "INSERT OR REPLACE INTO pt_tool_executions
             (id, project_id, task_id, executor, tool_name, input_preview, output_preview, status, exit_code, elapsed_ms, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                id,
                rec.project_id,
                rec.task_id,
                executor,
                rec.tool_name,
                rec.input_preview.chars().take(1200).collect::<String>(),
                rec.output_preview.chars().take(2400).collect::<String>(),
                status,
                rec.exit_code,
                rec.elapsed_ms,
                created_at
            ],
        )?;
        Ok(id)
    }

    pub fn list_tool_executions(
        &self,
        q: &ToolExecutionQuery,
    ) -> StoreResult<(Vec<ToolExecutionRecord>, usize)> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, task_id, executor, tool_name, input_preview, output_preview, status, exit_code, elapsed_ms, created_at
             FROM pt_tool_executions
             ORDER BY created_at DESC
             LIMIT 2000",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ToolExecutionRecord {
                    id: r.get(0)?,
                    project_id: r.get(1)?,
                    task_id: r.get(2)?,
                    executor: r.get(3)?,
                    tool_name: r.get(4)?,
                    input_preview: r.get(5)?,
                    output_preview: r.get(6)?,
                    status: r.get(7)?,
                    exit_code: r.get(8)?,
                    elapsed_ms: r.get(9)?,
                    created_at: r.get(10)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let proj_f = q.project_id.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        let task_f = q.task_id.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        let text_f = q.query.as_deref().unwrap_or("").trim().to_ascii_lowercase();

        let filtered: Vec<ToolExecutionRecord> = rows
            .into_iter()
            .filter(|r| {
                if !proj_f.is_empty() && proj_f != "*" && r.project_id.to_ascii_lowercase() != proj_f {
                    return false;
                }
                if !task_f.is_empty() && !r.task_id.to_ascii_lowercase().contains(&task_f) {
                    return false;
                }
                if !text_f.is_empty() {
                    let hay = format!(
                        "{} {} {} {} {}",
                        r.tool_name, r.executor, r.input_preview, r.output_preview, r.status
                    )
                    .to_ascii_lowercase();
                    if !hay.contains(&text_f) {
                        return false;
                    }
                }
                true
            })
            .collect();

        let total = filtered.len();
        let page_size = if q.page_size == 0 { 50 } else { q.page_size.min(200) };
        let page = q.page.max(1);
        let start = (page - 1).saturating_mul(page_size);
        let items = filtered.into_iter().skip(start).take(page_size).collect();
        Ok((items, total))
    }

    pub fn tool_execution_stats(&self) -> StoreResult<Value> {
        let total: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM pt_tool_executions", [], |r| r.get(0))?;
        let succeeded: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM pt_tool_executions WHERE status IN ('succeeded', 'done', 'ok')",
            [],
            |r| r.get(0),
        )?;
        let failed: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM pt_tool_executions WHERE status IN ('failed', 'error', 'denied', 'timed_out')",
            [],
            |r| r.get(0),
        )?;
        let mut by_tool_stmt = self.conn.prepare(
            "SELECT tool_name, COUNT(*) as cnt, AVG(elapsed_ms) as avg_ms
             FROM pt_tool_executions
             GROUP BY tool_name
             ORDER BY cnt DESC
             LIMIT 20",
        )?;
        let by_tool: Vec<Value> = by_tool_stmt
            .query_map([], |r| {
                Ok(json!({
                    "tool_name": r.get::<_, String>(0)?,
                    "count": r.get::<_, i64>(1)?,
                    "avg_ms": r.get::<_, f64>(2).unwrap_or(0.0).round() as i64,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(json!({
            "total": total,
            "succeeded": succeeded,
            "failed": failed,
            "by_tool": by_tool,
        }))
    }

    pub fn record_traffic(&self, rec: &TrafficRecord) -> StoreResult<String> {
        let id = if rec.id.trim().is_empty() {
            format!("trf_{}", &Uuid::new_v4().simple().to_string()[..12])
        } else {
            rec.id.clone()
        };
        let captured_at = if rec.captured_at.trim().is_empty() {
            Utc::now().to_rfc3339()
        } else {
            rec.captured_at.clone()
        };
        let path = if rec.path.trim().is_empty() {
            parse_url_host_path(&rec.url).1
        } else {
            rec.path.clone()
        };
        let ttype = if rec.traffic_type.trim().is_empty() {
            "proxy"
        } else {
            rec.traffic_type.as_str()
        };
        self.conn.execute(
            "INSERT OR REPLACE INTO pt_traffic_records
             (id, project_id, task_id, host, method, url, path, status_code, content_type, response_length, traffic_type, request_raw, response_raw, linked_finding_id, captured_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                id,
                rec.project_id,
                rec.task_id,
                rec.host,
                rec.method.to_ascii_uppercase(),
                rec.url,
                path,
                rec.status_code,
                rec.content_type,
                rec.response_length,
                ttype,
                rec.request_raw,
                rec.response_raw,
                rec.linked_finding_id,
                captured_at
            ],
        )?;
        Ok(id)
    }

    pub fn list_traffic(&self, q: &TrafficQuery) -> StoreResult<(Vec<TrafficRecord>, usize, Vec<String>)> {
        let mut stmt = self.conn.prepare(
            "SELECT id, project_id, task_id, host, method, url, path, status_code, content_type, response_length, traffic_type, request_raw, response_raw, linked_finding_id, captured_at
             FROM pt_traffic_records
             ORDER BY captured_at DESC
             LIMIT 3000",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(TrafficRecord {
                    id: r.get(0)?,
                    project_id: r.get(1)?,
                    task_id: r.get(2)?,
                    host: r.get(3)?,
                    method: r.get(4)?,
                    url: r.get(5)?,
                    path: r.get(6)?,
                    status_code: r.get(7)?,
                    content_type: r.get(8)?,
                    response_length: r.get(9)?,
                    traffic_type: r.get(10)?,
                    request_raw: r.get(11)?,
                    response_raw: r.get(12)?,
                    linked_finding_id: r.get(13)?,
                    captured_at: r.get(14)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut host_set = std::collections::BTreeSet::new();
        for r in &rows {
            if !r.host.trim().is_empty() {
                host_set.insert(r.host.clone());
            }
        }
        let hosts: Vec<String> = host_set.into_iter().collect();

        let host_f = q.host.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        let text_f = q.query.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        let method_f = q.method.as_deref().unwrap_or("").trim().to_ascii_uppercase();
        let status_f = q.status_group.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        let type_f = q.traffic_type.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        let resp_kw = q.response_keyword.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        let path_f = q.path_filter.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        let start_f = q.start_time.as_deref().unwrap_or("").trim();
        let end_f = q.end_time.as_deref().unwrap_or("").trim();

        let filtered: Vec<TrafficRecord> = rows
            .into_iter()
            .filter(|r| {
                if !host_f.is_empty() && !r.host.to_ascii_lowercase().contains(&host_f) {
                    return false;
                }
                if !method_f.is_empty() && method_f != "ALL" && r.method.to_ascii_uppercase() != method_f {
                    return false;
                }
                if !status_f.is_empty() && status_f != "all" {
                    let s = r.status_code;
                    let ok = match status_f.as_str() {
                        "2xx" => (200..300).contains(&s),
                        "3xx" => (300..400).contains(&s),
                        "4xx" => (400..500).contains(&s),
                        "5xx" => (500..600).contains(&s),
                        _ => s.to_string() == status_f,
                    };
                    if !ok {
                        return false;
                    }
                }
                if !type_f.is_empty() && type_f != "all" && r.traffic_type.to_ascii_lowercase() != type_f {
                    return false;
                }
                if !path_f.is_empty() && !r.path.to_ascii_lowercase().contains(&path_f) && !r.url.to_ascii_lowercase().contains(&path_f) {
                    return false;
                }
                if resp_kw.len() >= 3 && !r.response_raw.to_ascii_lowercase().contains(&resp_kw) {
                    return false;
                }
                if let Some(min_l) = q.min_len {
                    if r.response_length < min_l {
                        return false;
                    }
                }
                if let Some(max_l) = q.max_len {
                    if r.response_length > max_l {
                        return false;
                    }
                }
                if !start_f.is_empty() && r.captured_at.as_str() < start_f {
                    return false;
                }
                if !end_f.is_empty() && r.captured_at.as_str() > end_f {
                    return false;
                }
                if !text_f.is_empty() {
                    let hay = format!(
                        "{} {} {} {} {}",
                        r.url, r.method, r.content_type, r.status_code, r.host
                    )
                    .to_ascii_lowercase();
                    if !hay.contains(&text_f) {
                        return false;
                    }
                }
                true
            })
            .collect();

        let total = filtered.len();
        let page_size = if q.page_size == 0 { 50 } else { q.page_size.min(200) };
        let page = q.page.max(1);
        let start = (page - 1).saturating_mul(page_size);
        let items = filtered.into_iter().skip(start).take(page_size).collect();
        Ok((items, total, hosts))
    }

    pub fn delete_traffic_host(&self, host: &str) -> StoreResult<usize> {
        let n = self.conn.execute(
            "DELETE FROM pt_traffic_records WHERE lower(host) = lower(?1)",
            params![host.trim()],
        )?;
        Ok(n)
    }

    pub fn clear_traffic(&self) -> StoreResult<usize> {
        let n = self.conn.execute("DELETE FROM pt_traffic_records", [])?;
        Ok(n)
    }

    pub fn link_traffic_to_finding(&self, ids: &[String], finding_id: &str) -> StoreResult<usize> {
        let mut updated = 0usize;
        for id in ids {
            updated += self.conn.execute(
                "UPDATE pt_traffic_records SET linked_finding_id = ?1 WHERE id = ?2",
                params![finding_id, id],
            )?;
        }
        Ok(updated)
    }

    pub fn import_har_json(&self, har_json: &str, project_id: &str) -> StoreResult<usize> {
        let val: Value = serde_json::from_str(har_json).unwrap_or_else(|_| json!({}));
        let entries = val
            .pointer("/log/entries")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut imported = 0usize;
        for ent in entries {
            let url = ent.pointer("/request/url").and_then(Value::as_str).unwrap_or("").to_string();
            if url.is_empty() {
                continue;
            }
            let (host, path) = parse_url_host_path(&url);
            let method = ent.pointer("/request/method").and_then(Value::as_str).unwrap_or("GET").to_string();
            let status_code = ent.pointer("/response/status").and_then(Value::as_i64).unwrap_or(0);
            let content_type = ent
                .pointer("/response/content/mimeType")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let resp_text = ent
                .pointer("/response/content/text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let resp_len = ent
                .pointer("/response/content/size")
                .and_then(Value::as_i64)
                .unwrap_or(resp_text.len() as i64);
            let captured_at = ent
                .get("startedDateTime")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let _ = self.record_traffic(&TrafficRecord {
                id: String::new(),
                project_id: project_id.to_string(),
                task_id: String::new(),
                host,
                method,
                url,
                path,
                status_code,
                content_type,
                response_length: resp_len,
                traffic_type: "har_import".to_string(),
                request_raw: ent.get("request").map(|v| v.to_string()).unwrap_or_default(),
                response_raw: resp_text,
                linked_finding_id: None,
                captured_at,
            })?;
            imported += 1;
        }
        Ok(imported)
    }

    pub fn export_har_json(&self, q: &TrafficQuery) -> StoreResult<Value> {
        let mut all_q = q.clone();
        all_q.page = 1;
        all_q.page_size = 500;
        let (items, _, _) = self.list_traffic(&all_q)?;
        let entries: Vec<Value> = items
            .into_iter()
            .map(|r| {
                json!({
                    "startedDateTime": r.captured_at,
                    "request": {
                        "method": r.method,
                        "url": r.url,
                    },
                    "response": {
                        "status": r.status_code,
                        "content": {
                            "size": r.response_length,
                            "mimeType": r.content_type,
                            "text": r.response_raw,
                        }
                    }
                })
            })
            .collect();
        Ok(json!({
            "log": {
                "version": "1.2",
                "creator": { "name": "Handler", "version": "0.9.11" },
                "entries": entries
            }
        }))
    }

    pub fn list_hooks(&self) -> StoreResult<Vec<TrafficHookRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, enabled, scope_host, path_pattern, phase, action_kind, match_expr, replace_value, created_at, updated_at
             FROM pt_traffic_hooks
             ORDER BY updated_at DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(TrafficHookRecord {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    enabled: r.get::<_, i64>(2)? != 0,
                    scope_host: r.get(3)?,
                    path_pattern: r.get(4)?,
                    phase: r.get(5)?,
                    action_kind: r.get(6)?,
                    match_expr: r.get(7)?,
                    replace_value: r.get(8)?,
                    created_at: r.get(9)?,
                    updated_at: r.get(10)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn upsert_hook(&self, hook: &TrafficHookRecord) -> StoreResult<TrafficHookRecord> {
        let now = Utc::now().to_rfc3339();
        let id = if hook.id.trim().is_empty() {
            format!("hk_{}", &Uuid::new_v4().simple().to_string()[..10])
        } else {
            hook.id.clone()
        };
        let created_at = if hook.created_at.trim().is_empty() {
            now.clone()
        } else {
            hook.created_at.clone()
        };
        self.conn.execute(
            "INSERT OR REPLACE INTO pt_traffic_hooks
             (id, name, enabled, scope_host, path_pattern, phase, action_kind, match_expr, replace_value, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                id,
                hook.name,
                if hook.enabled { 1 } else { 0 },
                if hook.scope_host.trim().is_empty() { "*" } else { hook.scope_host.as_str() },
                if hook.path_pattern.trim().is_empty() { "*" } else { hook.path_pattern.as_str() },
                if hook.phase.trim().is_empty() { "request" } else { hook.phase.as_str() },
                if hook.action_kind.trim().is_empty() { "replace_header" } else { hook.action_kind.as_str() },
                hook.match_expr,
                hook.replace_value,
                created_at,
                now
            ],
        )?;
        Ok(TrafficHookRecord {
            id,
            created_at,
            updated_at: now,
            ..hook.clone()
        })
    }

    pub fn delete_hook(&self, id: &str) -> StoreResult<bool> {
        let n = self
            .conn
            .execute("DELETE FROM pt_traffic_hooks WHERE id = ?1", params![id])?;
        Ok(n > 0)
    }
}
