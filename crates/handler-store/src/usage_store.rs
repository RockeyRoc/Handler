//! M8: Unified persistent Token Usage Ledger (`token_usage_ledger` in `<HANDLER_HOME>/handler.db`).
//!
//! Records every LLM call across main turns, subagents, side chat (`/btw`), compaction,
//! JEV adjudication, and memory extraction, and computes accurate KV-Cache hit rates and
//! project/run/global rollups with automatic synchronization to `pt_tasks`.

use std::path::Path;

use chrono::{Duration, Utc};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::StoreResult;

const USAGE_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS token_usage_ledger (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    subagent_id TEXT,
    call_kind TEXT NOT NULL,
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    input_tokens INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0,
    cache_read_tokens INTEGER NOT NULL DEFAULT 0,
    cache_write_tokens INTEGER NOT NULL DEFAULT 0,
    reasoning_tokens INTEGER NOT NULL DEFAULT 0,
    total_tokens INTEGER NOT NULL DEFAULT 0,
    estimated_cost_usd REAL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_usage_project ON token_usage_ledger(project_id, created_at);
CREATE INDEX IF NOT EXISTS idx_usage_run ON token_usage_ledger(run_id, subagent_id);
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenUsageEntry {
    #[serde(default)]
    pub id: String,
    pub project_id: String,
    pub run_id: String,
    #[serde(default)]
    pub subagent_id: Option<String>,
    /// `main_turn | subagent | side_chat | compact | jev_judge | memory_extract`
    pub call_kind: String,
    pub provider: String,
    pub model: String,
    #[serde(default)]
    pub input_tokens: i64,
    #[serde(default)]
    pub output_tokens: i64,
    #[serde(default)]
    pub cache_read_tokens: i64,
    #[serde(default)]
    pub cache_write_tokens: i64,
    #[serde(default)]
    pub reasoning_tokens: i64,
    #[serde(default)]
    pub total_tokens: i64,
    #[serde(default)]
    pub estimated_cost_usd: Option<f64>,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelUsageRow {
    pub provider: String,
    pub model: String,
    pub calls: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    #[serde(default)]
    pub cache_write_tokens: i64,
    #[serde(default)]
    pub cache_hit_pct: f64,
    pub total_tokens: i64,
    pub estimated_cost_usd: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunUsageRow {
    pub run_id: String,
    pub project_id: String,
    pub calls: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub total_tokens: i64,
    pub cache_hit_pct: f64,
    pub subagent_count: i64,
    pub last_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DailyUsagePoint {
    pub day: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub total_tokens: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectUsageSummary {
    pub project_id: String,
    pub range: String,
    pub calls: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub reasoning_tokens: i64,
    pub total_tokens: i64,
    pub cache_hit_pct: f64,
    pub estimated_cost_usd: f64,
    pub main_tokens: i64,
    pub subagent_tokens: i64,
    pub other_tokens: i64,
    pub by_model: Vec<ModelUsageRow>,
    pub by_run: Vec<RunUsageRow>,
    pub daily_series: Vec<DailyUsagePoint>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubagentUsageBreakdown {
    pub subagent_id: String,
    pub calls: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub total_tokens: i64,
    pub cache_hit_pct: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunUsageSummary {
    pub run_id: String,
    pub calls: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub reasoning_tokens: i64,
    pub total_tokens: i64,
    pub cache_hit_pct: f64,
    pub estimated_cost_usd: f64,
    pub main_tokens: i64,
    pub subagent_tokens: i64,
    pub subagents: Vec<SubagentUsageBreakdown>,
}

pub struct TokenUsageStore {
    conn: Connection,
}

impl TokenUsageStore {
    pub fn open(db_path: &Path) -> StoreResult<Self> {
        if let Some(parent) = db_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(db_path)?;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 5000;")?;
        conn.execute_batch(USAGE_SCHEMA_SQL)?;
        Ok(Self { conn })
    }

    pub fn open_default() -> StoreResult<Self> {
        Self::open(&handler_core::paths::db_path())
    }

    /// Inserts a usage ledger entry and syncs aggregate `pt_tasks` counters if present.
    pub fn record(&self, entry: &TokenUsageEntry) -> StoreResult<String> {
        let id = if entry.id.trim().is_empty() {
            format!("usg_{}", &Uuid::new_v4().simple().to_string()[..12])
        } else {
            entry.id.clone()
        };
        let created_at = if entry.created_at.trim().is_empty() {
            Utc::now().to_rfc3339()
        } else {
            entry.created_at.clone()
        };
        let total_tokens = if entry.total_tokens > 0 {
            entry.total_tokens
        } else {
            entry.input_tokens + entry.output_tokens + entry.cache_read_tokens + entry.cache_write_tokens
        };
        self.conn.execute(
            "INSERT INTO token_usage_ledger (
                id, project_id, run_id, subagent_id, call_kind, provider, model,
                input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
                reasoning_tokens, total_tokens, estimated_cost_usd, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                id,
                entry.project_id,
                entry.run_id,
                entry.subagent_id,
                entry.call_kind,
                entry.provider,
                entry.model,
                entry.input_tokens,
                entry.output_tokens,
                entry.cache_read_tokens,
                entry.cache_write_tokens,
                entry.reasoning_tokens,
                total_tokens,
                entry.estimated_cost_usd,
                created_at,
            ],
        )?;

        // Best-effort sync to `pt_tasks` when the pentest table exists in the same handler.db
        if let Ok(run_sum) = self.run_summary(&entry.run_id) {
            let _ = self.conn.execute(
                "UPDATE pt_tasks SET token_usage = ?1, cache_hit_pct = ?2, updated_at = ?3 WHERE id = ?4",
                params![
                    run_sum.total_tokens,
                    run_sum.cache_hit_pct,
                    Utc::now().to_rfc3339(),
                    entry.run_id,
                ],
            );
        }

        Ok(id)
    }

    /// Computes exact cache hit percentage across BOTH Anthropic semantics (`input` excludes `cache_read`)
    /// and OpenAI-compat / DeepSeek semantics (legacy rows where `input + output == total` so `input`
    /// already includes `cache_read`, avoiding the 50% double-counting denominator cap).
    fn calc_cache_hit_pct(input: i64, cache_read: i64, cache_write: i64) -> f64 {
        let denom = (input + cache_read + cache_write).max(0);
        if denom == 0 || cache_read <= 0 {
            0.0
        } else {
            let raw = (cache_read as f64 / denom as f64) * 100.0;
            (raw * 10.0).round() / 10.0
        }
    }

    fn normalize_uncached_input(input: i64, output: i64, cache_read: i64, total: i64) -> i64 {
        if cache_read > 0 && input >= cache_read && (input + output) >= total && total > 0 {
            input - cache_read
        } else {
            input.max(0)
        }
    }

    fn calc_truthful_cache_hit_pct(
        input: i64,
        output: i64,
        cache_read: i64,
        cache_write: i64,
        total: i64,
    ) -> f64 {
        let uncached = Self::normalize_uncached_input(input, output, cache_read, total);
        Self::calc_cache_hit_pct(uncached, cache_read, cache_write)
    }

    fn cutoff_for_range_tz(range: Option<&str>, tz_offset_minutes: i32) -> (String, Option<String>) {
        let now_utc = Utc::now();
        let tz_delta = Duration::minutes(tz_offset_minutes as i64);
        let local_today_start_utc = |days_back: i64| -> String {
            let local_now = now_utc + tz_delta;
            let target_date = local_now.date_naive() - Duration::days(days_back);
            let local_midnight = target_date
                .and_hms_opt(0, 0, 0)
                .unwrap_or_else(|| local_now.naive_utc());
            let utc_dt = chrono::DateTime::<Utc>::from_naive_utc_and_offset(local_midnight, Utc)
                - tz_delta;
            utc_dt.to_rfc3339()
        };
        match range.unwrap_or("all").trim().to_ascii_lowercase().as_str() {
            "today" | "1d" => ("today".into(), Some(local_today_start_utc(0))),
            "7d" | "week" => ("7d".into(), Some(local_today_start_utc(6))),
            "30d" | "month" => ("30d".into(), Some(local_today_start_utc(29))),
            "90d" | "3m" => ("90d".into(), Some(local_today_start_utc(89))),
            "180d" | "6m" => ("180d".into(), Some(local_today_start_utc(179))),
            "365d" | "1y" | "year" => ("365d".into(), Some(local_today_start_utc(364))),
            _ => ("all".into(), None),
        }
    }

    /// Aggregates project-wide (or global when `project_id` is empty or `"*"`) token usage.
    pub fn project_summary(
        &self,
        project_id: &str,
        range: Option<&str>,
    ) -> StoreResult<ProjectUsageSummary> {
        self.project_summary_with_bounds_tz(project_id, range, None, None, 0)
    }

    /// Aggregates project-wide token usage with optional explicit `start_date` / `end_date` ISO bounds.
    pub fn project_summary_with_bounds(
        &self,
        project_id: &str,
        range: Option<&str>,
        start_date: Option<&str>,
        end_date: Option<&str>,
    ) -> StoreResult<ProjectUsageSummary> {
        self.project_summary_with_bounds_tz(project_id, range, start_date, end_date, 0)
    }

    /// Aggregates project-wide token usage with explicit UTC ISO bounds and local timezone offset (minutes).
    pub fn project_summary_with_bounds_tz(
        &self,
        project_id: &str,
        range: Option<&str>,
        start_date: Option<&str>,
        end_date: Option<&str>,
        tz_offset_minutes: i32,
    ) -> StoreResult<ProjectUsageSummary> {
        let tz_clamped = tz_offset_minutes.clamp(-720, 840);
        let (range_label, preset_cutoff) = Self::cutoff_for_range_tz(range, tz_clamped);
        let is_global = project_id.trim().is_empty() || project_id == "*";
        let start_val = start_date
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .or(preset_cutoff)
            .unwrap_or_default();
        let end_val = end_date
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                if s.len() == 10 {
                    format!("{s}T23:59:59.999Z")
                } else {
                    s.to_string()
                }
            })
            .unwrap_or_default();
        let tz_mod = format!("{tz_clamped:+} minutes");

        let (calls, raw_input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, reasoning_tokens, total_tokens, estimated_cost_usd): (i64, i64, i64, i64, i64, i64, i64, f64) = self.conn.query_row(
            "SELECT
                COUNT(*),
                COALESCE(SUM(input_tokens), 0),
                COALESCE(SUM(output_tokens), 0),
                COALESCE(SUM(cache_read_tokens), 0),
                COALESCE(SUM(cache_write_tokens), 0),
                COALESCE(SUM(reasoning_tokens), 0),
                COALESCE(SUM(total_tokens), 0),
                COALESCE(SUM(COALESCE(estimated_cost_usd, 0.0)), 0.0)
             FROM token_usage_ledger
             WHERE (?1 = 1 OR project_id = ?2)
               AND (?3 = '' OR created_at >= ?3)
               AND (?4 = '' OR created_at <= ?4)",
            params![if is_global { 1 } else { 0 }, project_id, start_val, end_val],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        )?;
        let input_tokens = Self::normalize_uncached_input(
            raw_input_tokens,
            output_tokens,
            cache_read_tokens,
            total_tokens,
        );

        let (main_tokens, subagent_tokens, other_tokens): (i64, i64, i64) = self.conn.query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN call_kind = 'main_turn' THEN total_tokens ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN call_kind = 'subagent' OR subagent_id IS NOT NULL THEN total_tokens ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN call_kind NOT IN ('main_turn', 'subagent') AND subagent_id IS NULL THEN total_tokens ELSE 0 END), 0)
             FROM token_usage_ledger
             WHERE (?1 = 1 OR project_id = ?2)
               AND (?3 = '' OR created_at >= ?3)
               AND (?4 = '' OR created_at <= ?4)",
            params![if is_global { 1 } else { 0 }, project_id, start_val, end_val],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;

        let mut stmt_model = self.conn.prepare(
            "SELECT provider, model, COUNT(*),
                    COALESCE(SUM(input_tokens), 0),
                    COALESCE(SUM(output_tokens), 0),
                    COALESCE(SUM(cache_read_tokens), 0),
                    COALESCE(SUM(cache_write_tokens), 0),
                    COALESCE(SUM(total_tokens), 0),
                    COALESCE(SUM(COALESCE(estimated_cost_usd, 0.0)), 0.0)
             FROM token_usage_ledger
             WHERE (?1 = 1 OR project_id = ?2)
               AND (?3 = '' OR created_at >= ?3)
               AND (?4 = '' OR created_at <= ?4)
             GROUP BY provider, model
             ORDER BY SUM(total_tokens) DESC
             LIMIT 20",
        )?;
        let by_model = stmt_model
            .query_map(
                params![if is_global { 1 } else { 0 }, project_id, start_val, end_val],
                |row| {
                    let raw_inp: i64 = row.get(3)?;
                    let out_tok: i64 = row.get(4)?;
                    let cr: i64 = row.get(5)?;
                    let cw: i64 = row.get(6)?;
                    let tot: i64 = row.get(7)?;
                    let uncached = Self::normalize_uncached_input(raw_inp, out_tok, cr, tot);
                    Ok(ModelUsageRow {
                        provider: row.get(0)?,
                        model: row.get(1)?,
                        calls: row.get(2)?,
                        input_tokens: uncached,
                        output_tokens: out_tok,
                        cache_read_tokens: cr,
                        cache_write_tokens: cw,
                        cache_hit_pct: Self::calc_cache_hit_pct(uncached, cr, cw),
                        total_tokens: tot,
                        estimated_cost_usd: row.get(8)?,
                    })
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;

        let mut stmt_run = self.conn.prepare(
            "SELECT run_id, MIN(project_id), COUNT(*),
                    COALESCE(SUM(input_tokens), 0),
                    COALESCE(SUM(output_tokens), 0),
                    COALESCE(SUM(cache_read_tokens), 0),
                    COALESCE(SUM(cache_write_tokens), 0),
                    COALESCE(SUM(total_tokens), 0),
                    COUNT(DISTINCT subagent_id),
                    MAX(created_at)
             FROM token_usage_ledger
             WHERE (?1 = 1 OR project_id = ?2)
               AND (?3 = '' OR created_at >= ?3)
               AND (?4 = '' OR created_at <= ?4)
             GROUP BY run_id
             ORDER BY SUM(total_tokens) DESC
             LIMIT 30",
        )?;
        let by_run = stmt_run
            .query_map(
                params![if is_global { 1 } else { 0 }, project_id, start_val, end_val],
                |row| {
                    let raw_inp: i64 = row.get(3)?;
                    let out_tok: i64 = row.get(4)?;
                    let cr: i64 = row.get(5)?;
                    let cw: i64 = row.get(6)?;
                    let tot: i64 = row.get(7)?;
                    let uncached = Self::normalize_uncached_input(raw_inp, out_tok, cr, tot);
                    Ok(RunUsageRow {
                        run_id: row.get(0)?,
                        project_id: row.get(1)?,
                        calls: row.get(2)?,
                        input_tokens: uncached,
                        output_tokens: out_tok,
                        cache_read_tokens: cr,
                        total_tokens: tot,
                        cache_hit_pct: Self::calc_cache_hit_pct(uncached, cr, cw),
                        subagent_count: row.get(8)?,
                        last_at: row.get(9)?,
                    })
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;

        let bucket_sql = if range_label == "today" {
            "SELECT strftime('%Y-%m-%d %H:00', datetime(substr(created_at, 1, 19), ?5)) AS day,
                    COALESCE(SUM(input_tokens), 0),
                    COALESCE(SUM(output_tokens), 0),
                    COALESCE(SUM(cache_read_tokens), 0),
                    COALESCE(SUM(total_tokens), 0)
             FROM token_usage_ledger
             WHERE (?1 = 1 OR project_id = ?2)
               AND (?3 = '' OR created_at >= ?3)
               AND (?4 = '' OR created_at <= ?4)
             GROUP BY day
             ORDER BY day DESC
             LIMIT 48"
        } else {
            "SELECT strftime('%Y-%m-%d', datetime(substr(created_at, 1, 19), ?5)) AS day,
                    COALESCE(SUM(input_tokens), 0),
                    COALESCE(SUM(output_tokens), 0),
                    COALESCE(SUM(cache_read_tokens), 0),
                    COALESCE(SUM(total_tokens), 0)
             FROM token_usage_ledger
             WHERE (?1 = 1 OR project_id = ?2)
               AND (?3 = '' OR created_at >= ?3)
               AND (?4 = '' OR created_at <= ?4)
             GROUP BY day
             ORDER BY day DESC
             LIMIT 366"
        };
        let mut stmt_day = self.conn.prepare(bucket_sql)?;
        let mut daily_series = stmt_day
            .query_map(
                params![if is_global { 1 } else { 0 }, project_id, start_val, end_val, tz_mod],
                |row| {
                    let raw_inp: i64 = row.get(1)?;
                    let out_tok: i64 = row.get(2)?;
                    let cr: i64 = row.get(3)?;
                    let tot: i64 = row.get(4)?;
                    let uncached = Self::normalize_uncached_input(raw_inp, out_tok, cr, tot);
                    Ok(DailyUsagePoint {
                        day: row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                        input_tokens: uncached,
                        output_tokens: out_tok,
                        cache_read_tokens: cr,
                        total_tokens: tot,
                    })
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        daily_series.reverse();

        Ok(ProjectUsageSummary {
            project_id: if is_global { "*".into() } else { project_id.into() },
            range: range_label,
            calls,
            input_tokens,
            output_tokens,
            cache_read_tokens,
            cache_write_tokens,
            reasoning_tokens,
            total_tokens,
            cache_hit_pct: Self::calc_truthful_cache_hit_pct(
                raw_input_tokens,
                output_tokens,
                cache_read_tokens,
                cache_write_tokens,
                total_tokens,
            ),
            estimated_cost_usd,
            main_tokens,
            subagent_tokens,
            other_tokens,
            by_model,
            by_run,
            daily_series,
        })
    }

    /// Aggregates exact token usage for a single session (`run_id`) including per-subagent rows.
    pub fn run_summary(&self, run_id: &str) -> StoreResult<RunUsageSummary> {
        let (calls, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, reasoning_tokens, total_tokens, estimated_cost_usd): (i64, i64, i64, i64, i64, i64, i64, f64) = self.conn.query_row(
            "SELECT
                COUNT(*),
                COALESCE(SUM(input_tokens), 0),
                COALESCE(SUM(output_tokens), 0),
                COALESCE(SUM(cache_read_tokens), 0),
                COALESCE(SUM(cache_write_tokens), 0),
                COALESCE(SUM(reasoning_tokens), 0),
                COALESCE(SUM(total_tokens), 0),
                COALESCE(SUM(COALESCE(estimated_cost_usd, 0.0)), 0.0)
             FROM token_usage_ledger
             WHERE run_id = ?1",
            params![run_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        )?;

        let (main_tokens, subagent_tokens): (i64, i64) = self.conn.query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN subagent_id IS NULL THEN total_tokens ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN subagent_id IS NOT NULL THEN total_tokens ELSE 0 END), 0)
             FROM token_usage_ledger
             WHERE run_id = ?1",
            params![run_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;

        let mut stmt_sub = self.conn.prepare(
            "SELECT subagent_id, COUNT(*),
                    COALESCE(SUM(input_tokens), 0),
                    COALESCE(SUM(output_tokens), 0),
                    COALESCE(SUM(cache_read_tokens), 0),
                    COALESCE(SUM(cache_write_tokens), 0),
                    COALESCE(SUM(total_tokens), 0)
             FROM token_usage_ledger
             WHERE run_id = ?1 AND subagent_id IS NOT NULL
             GROUP BY subagent_id
             ORDER BY SUM(total_tokens) DESC",
        )?;
        let subagents = stmt_sub
            .query_map(params![run_id], |row| {
                let inp: i64 = row.get(2)?;
                let cr: i64 = row.get(4)?;
                let cw: i64 = row.get(5)?;
                Ok(SubagentUsageBreakdown {
                    subagent_id: row.get(0)?,
                    calls: row.get(1)?,
                    input_tokens: inp,
                    output_tokens: row.get(3)?,
                    cache_read_tokens: cr,
                    total_tokens: row.get(6)?,
                    cache_hit_pct: Self::calc_cache_hit_pct(inp, cr, cw),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(RunUsageSummary {
            run_id: run_id.to_string(),
            calls,
            input_tokens,
            output_tokens,
            cache_read_tokens,
            cache_write_tokens,
            reasoning_tokens,
            total_tokens,
            cache_hit_pct: Self::calc_cache_hit_pct(
                input_tokens,
                cache_read_tokens,
                cache_write_tokens,
            ),
            estimated_cost_usd,
            main_tokens,
            subagent_tokens,
            subagents,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t127_token_usage_ledger_exact_rollup() {
        let dir = tempfile::tempdir().unwrap();
        let store = TokenUsageStore::open(&dir.path().join("handler.db")).unwrap();

        store
            .record(&TokenUsageEntry {
                id: String::new(),
                project_id: "proj_alpha".into(),
                run_id: "run_1".into(),
                subagent_id: None,
                call_kind: "main_turn".into(),
                provider: "anthropic".into(),
                model: "claude-sonnet".into(),
                input_tokens: 1000,
                output_tokens: 400,
                cache_read_tokens: 9000,
                cache_write_tokens: 0,
                reasoning_tokens: 200,
                total_tokens: 10400,
                estimated_cost_usd: Some(0.02),
                created_at: String::new(),
            })
            .unwrap();

        store
            .record(&TokenUsageEntry {
                id: String::new(),
                project_id: "proj_alpha".into(),
                run_id: "run_1".into(),
                subagent_id: Some("sub_recon_1".into()),
                call_kind: "subagent".into(),
                provider: "anthropic".into(),
                model: "claude-sonnet".into(),
                input_tokens: 500,
                output_tokens: 200,
                cache_read_tokens: 4500,
                cache_write_tokens: 0,
                reasoning_tokens: 0,
                total_tokens: 5200,
                estimated_cost_usd: Some(0.01),
                created_at: String::new(),
            })
            .unwrap();

        store
            .record(&TokenUsageEntry {
                id: String::new(),
                project_id: "proj_alpha".into(),
                run_id: "run_1".into(),
                subagent_id: None,
                call_kind: "compact".into(),
                provider: "anthropic".into(),
                model: "claude-sonnet".into(),
                input_tokens: 800,
                output_tokens: 300,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                reasoning_tokens: 0,
                total_tokens: 1100,
                estimated_cost_usd: Some(0.003),
                created_at: String::new(),
            })
            .unwrap();

        let proj = store.project_summary("proj_alpha", Some("all")).unwrap();
        assert_eq!(proj.total_tokens, 10400 + 5200 + 1100);
        assert_eq!(proj.main_tokens, 10400);
        assert_eq!(proj.subagent_tokens, 5200);
        assert_eq!(proj.other_tokens, 1100);
        assert!(proj.cache_hit_pct > 80.0);

        let run = store.run_summary("run_1").unwrap();
        assert_eq!(run.total_tokens, 16700);
        assert_eq!(run.subagents.len(), 1);
        assert_eq!(run.subagents[0].total_tokens, 5200);
    }
}
