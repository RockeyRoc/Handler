use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use handler_core::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::error::{RunnerError, RunnerResult};

/// Default threshold (`4 KB`) above which `ToolOutputCompactor` spills full output to
/// `runs/<run_id>/blobs/<sha256>.txt` and returns a high-SNR compact summary (`design-v0-6-8.md` §4.1).
pub const DEFAULT_COMPACT_THRESHOLD_BYTES: usize = 4096;

/// Configuration for `ToolOutputCompactor`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactOutputConfig {
    pub threshold_bytes: usize,
    pub head_lines: usize,
    pub tail_lines: usize,
    pub max_keyword_hits: usize,
    pub keywords: Vec<String>,
}

impl Default for CompactOutputConfig {
    fn default() -> Self {
        Self {
            threshold_bytes: DEFAULT_COMPACT_THRESHOLD_BYTES,
            head_lines: 12,
            tail_lines: 10,
            max_keyword_hits: 10,
            keywords: vec![
                "error".to_string(),
                "fail".to_string(),
                "exception".to_string(),
                "denied".to_string(),
                "forbidden".to_string(),
                "unauthorized".to_string(),
                "200 ok".to_string(),
                "302 found".to_string(),
                "403".to_string(),
                "500".to_string(),
                "sql".to_string(),
                "syntax".to_string(),
                "root:".to_string(),
                "uid=".to_string(),
                "flag{".to_string(),
                "ctf{".to_string(),
                "cve-".to_string(),
                "vuln".to_string(),
                "critical".to_string(),
                "high".to_string(),
                "token".to_string(),
                "secret".to_string(),
                "password".to_string(),
                "admin".to_string(),
            ],
        }
    }
}

/// Output produced by `ToolOutputCompactor::compact`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactedToolOutput {
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob_path: Option<PathBuf>,
    pub sha256: String,
    pub total_bytes: usize,
    pub total_lines: usize,
    pub spilled: bool,
    pub keyword_hit_count: usize,
}

/// Deterministic `>4KB` tool/MCP output compactor (`design-v0-6-8.md` §4.1).
/// Spills full content to `<runs_dir>/<run_id>/blobs/<sha256>.txt` and returns
/// status header + head/tail lines + keyword-hit summary + local blob path.
#[derive(Debug, Clone)]
pub struct ToolOutputCompactor {
    pub config: CompactOutputConfig,
}

impl Default for ToolOutputCompactor {
    fn default() -> Self {
        Self::default_compactor()
    }
}

impl ToolOutputCompactor {
    pub fn new(config: CompactOutputConfig) -> Self {
        Self { config }
    }

    pub fn default_compactor() -> Self {
        Self {
            config: CompactOutputConfig::default(),
        }
    }

    pub fn compact(
        &self,
        tool_name: &str,
        status_label: &str,
        raw_output: &str,
        runs_dir: &Path,
        run_id: &str,
    ) -> RunnerResult<CompactedToolOutput> {
        let total_bytes = raw_output.len();
        let lines: Vec<&str> = raw_output.lines().collect();
        let total_lines = lines.len();
        let sha256 = sha256_hex(raw_output.as_bytes());

        if total_bytes <= self.config.threshold_bytes {
            return Ok(CompactedToolOutput {
                summary: raw_output.to_string(),
                blob_path: None,
                sha256,
                total_bytes,
                total_lines,
                spilled: false,
                keyword_hit_count: 0,
            });
        }

        let blobs_dir = runs_dir.join(run_id).join("blobs");
        fs::create_dir_all(&blobs_dir).map_err(|source| RunnerError::Io {
            path: blobs_dir.clone(),
            source,
        })?;
        let blob_path = blobs_dir.join(format!("{sha256}.txt"));
        fs::write(&blob_path, raw_output.as_bytes()).map_err(|source| RunnerError::Io {
            path: blob_path.clone(),
            source,
        })?;

        let head_n = self.config.head_lines.min(total_lines);
        let tail_start = total_lines.saturating_sub(self.config.tail_lines).max(head_n);

        // Scan middle (or full) lines for keyword hits without duplicating head/tail lines
        let lower_keywords: Vec<String> = self
            .config
            .keywords
            .iter()
            .map(|k| k.to_ascii_lowercase())
            .collect();
        let mut keyword_hits: Vec<(usize, String)> = Vec::new();
        for (idx, line) in lines.iter().enumerate() {
            if idx < head_n || idx >= tail_start {
                continue;
            }
            let low = line.to_ascii_lowercase();
            if lower_keywords.iter().any(|kw| low.contains(kw)) {
                let compact_line = truncate_line(line.trim(), 160);
                keyword_hits.push((idx + 1, compact_line));
                if keyword_hits.len() >= self.config.max_keyword_hits {
                    break;
                }
            }
        }
        let keyword_hit_count = keyword_hits.len();

        let short_sha = &sha256[..16];
        let mut out = String::new();
        out.push_str(&format!(
            "[ToolOutputCompactor] tool={tool_name} status={status_label} bytes={total_bytes} lines={total_lines} sha256={short_sha}\n"
        ));
        out.push_str(&format!(
            "Full output saved: {} (use Read with line offsets to inspect details)\n",
            blob_path.display()
        ));

        if head_n > 0 {
            out.push_str(&format!("--- HEAD (L1..L{head_n}) ---\n"));
            for line in &lines[..head_n] {
                out.push_str(&truncate_line(line, 220));
                out.push('\n');
            }
        }

        if !keyword_hits.is_empty() {
            out.push_str(&format!("--- KEYWORD HITS ({keyword_hit_count}) ---\n"));
            for (lineno, text) in &keyword_hits {
                out.push_str(&format!("L{lineno}: {text}\n"));
            }
        }

        if tail_start < total_lines {
            out.push_str(&format!(
                "--- TAIL (L{}..L{total_lines}) ---\n",
                tail_start + 1
            ));
            for line in &lines[tail_start..] {
                out.push_str(&truncate_line(line, 220));
                out.push('\n');
            }
        }

        Ok(CompactedToolOutput {
            summary: out,
            blob_path: Some(blob_path),
            sha256,
            total_bytes,
            total_lines,
            spilled: true,
            keyword_hit_count,
        })
    }
}

fn truncate_line(line: &str, max_chars: usize) -> String {
    if line.chars().count() <= max_chars {
        line.to_string()
    } else {
        let mut s: String = line.chars().take(max_chars).collect();
        s.push_str("...");
        s
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn compactor_spills_over_4kb_to_run_blobs_and_returns_compact_summary() {
        let tmp = TempDir::new().unwrap();
        let compactor = ToolOutputCompactor::default_compactor();

        // Under 4KB stays inline
        let small = "HTTP/1.1 200 OK\nok\n";
        let r_small = compactor
            .compact("curl", "exit=0", small, tmp.path(), "run-1")
            .unwrap();
        assert!(!r_small.spilled);
        assert!(r_small.blob_path.is_none());
        assert_eq!(r_small.summary, small);

        // Over 4KB spills to runs/<run_id>/blobs/<sha256>.txt
        let mut big = String::new();
        for i in 1..=200 {
            if i == 100 {
                big.push_str("LINE 100: SQL syntax error near 'admin' — HIGH VULN\n");
            } else {
                big.push_str(&format!(
                    "LINE {i:03}: normal response payload padding data 0123456789abcdef\n"
                ));
            }
        }
        assert!(big.len() > DEFAULT_COMPACT_THRESHOLD_BYTES);

        let r_big = compactor
            .compact("httpx", "exit=0", &big, tmp.path(), "run-42")
            .unwrap();
        assert!(r_big.spilled);
        let blob = r_big.blob_path.as_ref().expect("blob_path");
        assert!(blob.is_file());
        assert!(blob
            .to_string_lossy()
            .replace('\\', "/")
            .ends_with(&format!("run-42/blobs/{}.txt", r_big.sha256)));
        assert_eq!(fs::read_to_string(blob).unwrap(), big);
        assert!(r_big.summary.len() < big.len() / 2);
        assert!(r_big.summary.contains("[ToolOutputCompactor]"));
        assert!(r_big.summary.contains("KEYWORD HITS"));
        assert!(r_big.summary.contains("L100:"));
        assert!(r_big.keyword_hit_count >= 1);
    }
}
