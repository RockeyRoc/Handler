//! M5 §6.5: Persistent Scheduled Jobs Store (`scheduled_jobs` in `<HANDLER_HOME>/handler.db`).
//!
//! Supports Cron / interval-based recurring security checks (asset delta retests, daily host
//! liveness checks, periodic KB sync) running with restricted default permissions and
//! suspending to the approval queue if a sensitive redline is encountered.

use std::path::Path;

use chrono::{Duration, Utc};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::StoreResult;

const SCHEDULER_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS scheduled_jobs (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    project_id TEXT NOT NULL,
    workspace_path TEXT NOT NULL DEFAULT '',
    prompt TEXT NOT NULL,
    cron_expr TEXT NOT NULL DEFAULT '',
    interval_secs INTEGER NOT NULL DEFAULT 86400,
    permission_policy TEXT NOT NULL DEFAULT 'restricted_ask',
    enabled INTEGER NOT NULL DEFAULT 1,
    last_run_at TEXT,
    next_run_at TEXT,
    last_status TEXT NOT NULL DEFAULT 'idle',
    last_summary TEXT NOT NULL DEFAULT '',
    run_count INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_sched_enabled_next ON scheduled_jobs(enabled, next_run_at);
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledJob {
    pub id: String,
    pub name: String,
    pub project_id: String,
    pub workspace_path: String,
    pub prompt: String,
    pub cron_expr: String,
    pub interval_secs: i64,
    pub permission_policy: String,
    pub enabled: bool,
    pub last_run_at: Option<String>,
    pub next_run_at: Option<String>,
    pub last_status: String,
    pub last_summary: String,
    pub run_count: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateScheduledJobInput {
    pub name: String,
    pub project_id: String,
    #[serde(default)]
    pub workspace_path: String,
    pub prompt: String,
    #[serde(default)]
    pub cron_expr: String,
    #[serde(default)]
    pub interval_secs: Option<i64>,
    #[serde(default)]
    pub permission_policy: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

pub struct ScheduledJobsStore {
    conn: Connection,
}

impl ScheduledJobsStore {
    pub fn open(db_path: &Path) -> StoreResult<Self> {
        if let Some(parent) = db_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(db_path)?;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 5000;")?;
        conn.execute_batch(SCHEDULER_SCHEMA_SQL)?;
        Ok(Self { conn })
    }

    pub fn open_default() -> StoreResult<Self> {
        Self::open(&handler_core::paths::db_path())
    }

    /// Infers interval seconds from a simple cron expression when explicit `interval_secs` is not set.
    fn infer_interval_secs(cron_expr: &str, explicit: Option<i64>) -> i64 {
        if let Some(v) = explicit.filter(|s| *s >= 60) {
            return v;
        }
        let trimmed = cron_expr.trim();
        if let Some(rest) = trimmed.strip_prefix("*/") {
            if let Some(mins) = rest.split_whitespace().next().and_then(|n| n.parse::<i64>().ok()) {
                return (mins * 60).max(60);
            }
        }
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        if fields.len() == 5 {
            if fields[1].starts_with("*/") {
                if let Ok(hrs) = fields[1][2..].parse::<i64>() {
                    return (hrs * 3600).max(3600);
                }
            }
            if fields[1] == "*" && fields[2] == "*" {
                return 3600;
            }
            if fields[4] != "*" {
                return 7 * 86400;
            }
        }
        86400
    }

    pub fn list(&self) -> StoreResult<Vec<ScheduledJob>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, project_id, workspace_path, prompt, cron_expr, interval_secs,
                    permission_policy, enabled, last_run_at, next_run_at, last_status,
                    last_summary, run_count, created_at, updated_at
             FROM scheduled_jobs
             ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ScheduledJob {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    project_id: r.get(2)?,
                    workspace_path: r.get(3)?,
                    prompt: r.get(4)?,
                    cron_expr: r.get(5)?,
                    interval_secs: r.get(6)?,
                    permission_policy: r.get(7)?,
                    enabled: r.get::<_, i64>(8)? != 0,
                    last_run_at: r.get(9)?,
                    next_run_at: r.get(10)?,
                    last_status: r.get(11)?,
                    last_summary: r.get(12)?,
                    run_count: r.get(13)?,
                    created_at: r.get(14)?,
                    updated_at: r.get(15)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn create(&self, input: CreateScheduledJobInput) -> StoreResult<ScheduledJob> {
        let now = Utc::now();
        let interval = Self::infer_interval_secs(&input.cron_expr, input.interval_secs);
        let enabled = input.enabled.unwrap_or(true);
        let next_run_at = if enabled {
            Some((now + Duration::seconds(interval)).to_rfc3339())
        } else {
            None
        };
        let job = ScheduledJob {
            id: format!("sched_{}", &Uuid::new_v4().simple().to_string()[..10]),
            name: input.name.trim().to_string(),
            project_id: input.project_id.trim().to_string(),
            workspace_path: input.workspace_path.trim().to_string(),
            prompt: input.prompt.trim().to_string(),
            cron_expr: input.cron_expr.trim().to_string(),
            interval_secs: interval,
            permission_policy: input
                .permission_policy
                .unwrap_or_else(|| "restricted_ask".to_string()),
            enabled,
            last_run_at: None,
            next_run_at,
            last_status: "idle".to_string(),
            last_summary: String::new(),
            run_count: 0,
            created_at: now.to_rfc3339(),
            updated_at: now.to_rfc3339(),
        };

        self.conn.execute(
            "INSERT INTO scheduled_jobs (
                id, name, project_id, workspace_path, prompt, cron_expr, interval_secs,
                permission_policy, enabled, last_run_at, next_run_at, last_status,
                last_summary, run_count, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                job.id,
                job.name,
                job.project_id,
                job.workspace_path,
                job.prompt,
                job.cron_expr,
                job.interval_secs,
                job.permission_policy,
                if job.enabled { 1 } else { 0 },
                job.last_run_at,
                job.next_run_at,
                job.last_status,
                job.last_summary,
                job.run_count,
                job.created_at,
                job.updated_at,
            ],
        )?;
        Ok(job)
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> StoreResult<bool> {
        let now = Utc::now();
        let interval: i64 = self
            .conn
            .query_row(
                "SELECT interval_secs FROM scheduled_jobs WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap_or(86400);
        let next_run = if enabled {
            Some((now + Duration::seconds(interval)).to_rfc3339())
        } else {
            None
        };
        let changed = self.conn.execute(
            "UPDATE scheduled_jobs SET enabled = ?1, next_run_at = ?2, updated_at = ?3 WHERE id = ?4",
            params![if enabled { 1 } else { 0 }, next_run, now.to_rfc3339(), id],
        )?;
        Ok(changed > 0)
    }

    pub fn record_execution(&self, id: &str, status: &str, summary: &str) -> StoreResult<bool> {
        let now = Utc::now();
        let interval: i64 = self
            .conn
            .query_row(
                "SELECT interval_secs FROM scheduled_jobs WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .unwrap_or(86400);
        let next_run = (now + Duration::seconds(interval)).to_rfc3339();
        let changed = self.conn.execute(
            "UPDATE scheduled_jobs
             SET last_run_at = ?1, next_run_at = ?2, last_status = ?3, last_summary = ?4,
                 run_count = run_count + 1, updated_at = ?1
             WHERE id = ?5",
            params![now.to_rfc3339(), next_run, status, summary, id],
        )?;
        Ok(changed > 0)
    }

    pub fn delete(&self, id: &str) -> StoreResult<bool> {
        let changed = self
            .conn
            .execute("DELETE FROM scheduled_jobs WHERE id = ?1", params![id])?;
        Ok(changed > 0)
    }

    pub fn due_jobs(&self) -> StoreResult<Vec<ScheduledJob>> {
        let now = Utc::now().to_rfc3339();
        Ok(self
            .list()?
            .into_iter()
            .filter(|j| {
                j.enabled
                    && j.next_run_at
                        .as_deref()
                        .map(|n| n <= now.as_str())
                        .unwrap_or(false)
            })
            .collect())
    }
}
