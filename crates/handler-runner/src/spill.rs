use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{RunnerError, RunnerResult};

/// Outcome of checking inline size and spilling oversized outputs to `artifacts/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpillResult {
    pub inline_output: String,
    pub full_output_path: Option<PathBuf>,
    pub total_bytes: usize,
    pub truncated: bool,
}

/// Immutable JSONL audit entry written per executed shell action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLogEntry {
    pub timestamp: String,
    pub run_id: String,
    pub action_id: String,
    pub backend: String,
    pub cwd: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub total_bytes: usize,
    pub truncated: bool,
    pub artifact_path: Option<String>,
}

/// Spills `raw_output` to `artifacts_run_dir/<filename>` when exceeding `max_inline_bytes`,
/// returning a head+tail preview safe for local model context windows.
pub fn spill_if_needed(
    raw_output: &str,
    max_inline_bytes: usize,
    artifacts_run_dir: &Path,
    filename: &str,
) -> RunnerResult<SpillResult> {
    let total_bytes = raw_output.len();
    if total_bytes <= max_inline_bytes {
        return Ok(SpillResult {
            inline_output: raw_output.to_string(),
            full_output_path: None,
            total_bytes,
            truncated: false,
        });
    }

    fs::create_dir_all(artifacts_run_dir).map_err(|source| RunnerError::Io {
        path: artifacts_run_dir.to_path_buf(),
        source,
    })?;

    let artifact_path = artifacts_run_dir.join(filename);
    fs::write(&artifact_path, raw_output.as_bytes()).map_err(|source| RunnerError::Io {
        path: artifact_path.clone(),
        source,
    })?;

    let preview_budget = max_inline_bytes.max(512);
    let head_budget = (preview_budget * 45) / 100;
    let tail_budget = (preview_budget * 45) / 100;

    let head_end = floor_char_boundary(raw_output, head_budget.min(total_bytes));
    let tail_start = ceil_char_boundary(raw_output, total_bytes.saturating_sub(tail_budget));

    let inline_output = if head_end >= tail_start {
        raw_output[..head_end].to_string()
    } else {
        format!(
            "{}\n\n...[OUTPUT TRUNCATED: {} total bytes; full log saved to {}]...\n\n{}",
            &raw_output[..head_end],
            total_bytes,
            artifact_path.display(),
            &raw_output[tail_start..]
        )
    };

    Ok(SpillResult {
        inline_output,
        full_output_path: Some(artifact_path),
        total_bytes,
        truncated: true,
    })
}

/// Appends an immutable audit entry line to `<artifacts_dir>/audit.jsonl`.
pub fn append_audit_log(artifacts_dir: &Path, entry: &AuditLogEntry) -> RunnerResult<PathBuf> {
    fs::create_dir_all(artifacts_dir).map_err(|source| RunnerError::Io {
        path: artifacts_dir.to_path_buf(),
        source,
    })?;
    let log_path = artifacts_dir.join("audit.jsonl");
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|source| RunnerError::Io {
            path: log_path.clone(),
            source,
        })?;
    let line = serde_json::to_string(entry)?;
    writeln!(file, "{line}").map_err(|source| RunnerError::Io {
        path: log_path.clone(),
        source,
    })?;
    Ok(log_path)
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}
