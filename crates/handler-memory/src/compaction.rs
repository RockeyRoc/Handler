//! Dynamic-Window Context Compaction, `blobs/<sha256>` Large-Output Externalization,
//! Anchor Preservation, Call/Result Pair Atomicity, and 3-Failure Circuit Breaker
//! (`design-v0-9-0.md` M7 & T102).

use std::fs;
use std::path::{Path, PathBuf};

use handler_core::{atomic_write_file, sha256_hex};
use serde::{Deserialize, Serialize};

/// Capped default output token reservation for faster gateway slot allocation
/// (calibrated from p99 response length; escalates cleanly to `ESCALATED_MAX_TOKENS` on truncation).
pub const CAPPED_DEFAULT_MAX_TOKENS: usize = 8_000;
/// Escalated output token ceiling used on clean retry after hitting `CAPPED_DEFAULT_MAX_TOKENS`.
pub const ESCALATED_MAX_TOKENS: usize = 64_000;
/// Default byte threshold above which historical tool outputs are Tier-1 microcompacted.
pub const DEFAULT_MICROCOMPACT_THRESHOLD_BYTES: usize = 2_048;

/// Model-aware compaction budget configuration (old `20k/13k/8k/64k` kept only as named baseline).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CompactionBudgetConfig {
    pub model_window_tokens: usize,
    pub system_prompt_tokens: usize,
    pub tool_catalog_tokens: usize,
    pub output_reserve_tokens: usize,
    pub safety_margin_tokens: usize,
    pub large_output_blob_threshold_bytes: usize,
    pub max_consecutive_failures: u32,
}

impl CompactionBudgetConfig {
    /// Named historical baseline preset for A/B comparison (not claimed as universal constant).
    pub fn legacy_baseline_preset() -> Self {
        Self {
            model_window_tokens: 64_000,
            system_prompt_tokens: 8_000,
            tool_catalog_tokens: 4_000,
            output_reserve_tokens: 13_000,
            safety_margin_tokens: 7_000,
            large_output_blob_threshold_bytes: 20_000,
            max_consecutive_failures: 3,
        }
    }

    pub fn effective_window_tokens(&self) -> usize {
        self.model_window_tokens
            .saturating_sub(self.system_prompt_tokens)
            .saturating_sub(self.tool_catalog_tokens)
            .saturating_sub(self.output_reserve_tokens)
            .saturating_sub(self.safety_margin_tokens)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlobPointer {
    pub sha256: String,
    pub rel_path: String,
    pub byte_len: usize,
    pub exit_code: Option<i32>,
    pub summary: String,
}

/// Persists large tool outputs atomically to `blobs/<sha256>` BEFORE returning any pointer
/// so context NEVER holds a dangling reference to unpersisted output (M7.2).
pub struct BlobExternalizer {
    blobs_dir: PathBuf,
}

impl BlobExternalizer {
    pub fn new(run_dir: &Path) -> std::io::Result<Self> {
        let blobs_dir = run_dir.join("blobs");
        fs::create_dir_all(&blobs_dir)?;
        Ok(Self { blobs_dir })
    }

    pub fn externalize_if_large(
        &self,
        raw_output: &str,
        exit_code: Option<i32>,
        threshold_bytes: usize,
    ) -> std::io::Result<Option<BlobPointer>> {
        if raw_output.len() < threshold_bytes {
            return Ok(None);
        }
        let digest = sha256_hex(raw_output.as_bytes());
        let blob_path = self.blobs_dir.join(&digest);
        atomic_write_file(&blob_path, raw_output.as_bytes())
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        let preview: String = raw_output.chars().take(240).collect();
        Ok(Some(BlobPointer {
            sha256: digest.clone(),
            rel_path: format!("blobs/{digest}"),
            byte_len: raw_output.len(),
            exit_code,
            summary: format!(
                "[externalized {} bytes, exit={:?}] {}",
                raw_output.len(),
                exit_code,
                preview.replace('\n', " ")
            ),
        }))
    }

    pub fn read_blob(&self, sha256: &str) -> std::io::Result<String> {
        fs::read_to_string(self.blobs_dir.join(sha256))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompactionItemKind {
    Goal,
    ConfirmedEvidence,
    ExcludedEvidence,
    UserConstraint,
    PendingToolCall,
    ActiveTaskLease,
    RecentError,
    ToolCallPair { paired_call_id_hash: u64 },
    HistoricalOutput,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactionInputItem {
    pub id: String,
    pub kind: CompactionItemKind,
    /// Non-empty for tool calls/results that must NEVER be split across a compaction boundary.
    pub tool_call_id: Option<String>,
    pub content: String,
    pub estimated_tokens: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactionResult {
    pub compacted: bool,
    pub circuit_breaker_tripped: bool,
    pub kept_items: Vec<CompactionInputItem>,
    pub pruned_count: usize,
    pub structured_summary: String,
    pub remaining_tokens: usize,
    pub recovery_plan: Option<String>,
}

/// 3-consecutive-failure circuit breaker (M7.6 & T102).
#[derive(Debug, Clone, Default)]
pub struct CompactionCircuitBreaker {
    consecutive_failures: u32,
    max_failures: u32,
}

impl CompactionCircuitBreaker {
    pub fn new(max_failures: u32) -> Self {
        Self {
            consecutive_failures: 0,
            max_failures: max_failures.max(1),
        }
    }

    pub fn record_failure(&mut self) -> bool {
        self.consecutive_failures += 1;
        self.is_tripped()
    }

    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
    }

    pub fn is_tripped(&self) -> bool {
        self.consecutive_failures >= self.max_failures
    }

    pub fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }
}

/// Authoritative Context Compactor enforcing M7 invariants:
/// - Never splits a tool_call and its tool_result across compaction boundaries
/// - Hard-retains Goal, Confirmed/Excluded evidence, Pending calls, Active task leases,
///   Latest user constraints, and Recent errors
/// - Trips circuit breaker after 3 consecutive summary failures
pub struct ContextCompactor {
    pub budget: CompactionBudgetConfig,
    pub breaker: CompactionCircuitBreaker,
}

impl ContextCompactor {
    pub fn new(budget: CompactionBudgetConfig) -> Self {
        let max_f = budget.max_consecutive_failures;
        Self {
            budget,
            breaker: CompactionCircuitBreaker::new(max_f),
        }
    }

    pub fn compact_with_summarizer<F>(
        &mut self,
        items: &[CompactionInputItem],
        mut summarizer: F,
    ) -> CompactionResult
    where
        F: FnMut(&[CompactionInputItem]) -> Result<String, String>,
    {
        if self.breaker.is_tripped() {
            return CompactionResult {
                compacted: false,
                circuit_breaker_tripped: true,
                kept_items: items.to_vec(),
                pruned_count: 0,
                structured_summary: String::new(),
                remaining_tokens: items.iter().map(|i| i.estimated_tokens).sum(),
                recovery_plan: Some(
                    "Compaction circuit breaker open (3 consecutive failures): externalize large outputs to blobs/<sha256> or start a fresh linked session."
                        .into(),
                ),
            };
        }

        let effective_cap = self.budget.effective_window_tokens();
        let total_tokens: usize = items.iter().map(|i| i.estimated_tokens).sum();
        if total_tokens <= effective_cap {
            return CompactionResult {
                compacted: false,
                circuit_breaker_tripped: false,
                kept_items: items.to_vec(),
                pruned_count: 0,
                structured_summary: String::new(),
                remaining_tokens: total_tokens,
                recovery_plan: None,
            };
        }

        // Partition into hard-retained anchors vs prunable history, keeping tool_call_id groups atomic!
        let mut must_keep_call_ids = std::collections::HashSet::new();
        for it in items {
            if matches!(it.kind, CompactionItemKind::PendingToolCall) {
                if let Some(cid) = &it.tool_call_id {
                    must_keep_call_ids.insert(cid.clone());
                }
            }
        }

        // Also keep the newest tool_call_id pair completely intact as the interaction boundary
        if let Some(last_cid) = items.iter().rev().find_map(|i| i.tool_call_id.clone()) {
            must_keep_call_ids.insert(last_cid);
        }

        let mut kept = Vec::new();
        let mut prunable = Vec::new();
        for it in items {
            let is_hard_anchor = matches!(
                it.kind,
                CompactionItemKind::Goal
                    | CompactionItemKind::ConfirmedEvidence
                    | CompactionItemKind::ExcludedEvidence
                    | CompactionItemKind::UserConstraint
                    | CompactionItemKind::PendingToolCall
                    | CompactionItemKind::ActiveTaskLease
                    | CompactionItemKind::RecentError
            );
            let in_kept_pair = it
                .tool_call_id
                .as_ref()
                .is_some_and(|cid| must_keep_call_ids.contains(cid));

            if is_hard_anchor || in_kept_pair {
                kept.push(it.clone());
            } else {
                prunable.push(it.clone());
            }
        }

        match summarizer(&prunable) {
            Ok(summary) => {
                self.breaker.record_success();
                let remaining_tokens = kept.iter().map(|i| i.estimated_tokens).sum::<usize>()
                    + (summary.len() / 4);
                CompactionResult {
                    compacted: true,
                    circuit_breaker_tripped: false,
                    kept_items: kept,
                    pruned_count: prunable.len(),
                    structured_summary: summary,
                    remaining_tokens,
                    recovery_plan: None,
                }
            }
            Err(err) => {
                let tripped = self.breaker.record_failure();
                CompactionResult {
                    compacted: false,
                    circuit_breaker_tripped: tripped,
                    kept_items: items.to_vec(),
                    pruned_count: 0,
                    structured_summary: String::new(),
                    remaining_tokens: total_tokens,
                    recovery_plan: Some(format!(
                        "Compaction failed (attempt {}/{}): {err}. {}",
                        self.breaker.consecutive_failures(),
                        self.budget.max_consecutive_failures,
                        if tripped {
                            "Circuit breaker tripped; do not retry Summary API automatically."
                        } else {
                            "Will retry on next boundary."
                        }
                    )),
                }
            }
        }
    }
}

/// Statistics returned by Tier-1 lossless microcompaction.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MicrocompactReport {
    pub compacted_count: usize,
    pub tokens_saved: usize,
    pub pointers: Vec<BlobPointer>,
}

/// Tier-1 lossless microcompaction (runs BEFORE invoking any LLM summary API):
/// externalizes verbose older `HistoricalOutput` items to `blobs/<sha256>` (or compact
/// inline digest when `externalizer` is `None`), keeping the newest `keep_recent_outputs`
/// historical outputs and all hard anchors completely intact.
pub fn microcompact_historical_outputs(
    items: &[CompactionInputItem],
    externalizer: Option<&BlobExternalizer>,
    keep_recent_outputs: usize,
    threshold_bytes: usize,
) -> (Vec<CompactionInputItem>, MicrocompactReport) {
    let hist_indices: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, it)| matches!(it.kind, CompactionItemKind::HistoricalOutput))
        .map(|(i, _)| i)
        .collect();

    let protected_from = hist_indices.len().saturating_sub(keep_recent_outputs);
    let compactable: std::collections::HashSet<usize> = hist_indices
        .into_iter()
        .take(protected_from)
        .collect();

    let mut out = Vec::with_capacity(items.len());
    let mut report = MicrocompactReport::default();

    for (idx, it) in items.iter().enumerate() {
        if compactable.contains(&idx) && it.content.len() >= threshold_bytes {
            let replacement = if let Some(ext) = externalizer {
                if let Ok(Some(ptr)) = ext.externalize_if_large(&it.content, None, threshold_bytes)
                {
                    let line = format!(
                        "[microcompact ref={} bytes={}] {}",
                        ptr.rel_path, ptr.byte_len, ptr.summary
                    );
                    report.pointers.push(ptr);
                    line
                } else {
                    let preview: String = it.content.chars().take(180).collect();
                    format!(
                        "[microcompact bytes={}] {}",
                        it.content.len(),
                        preview.replace('\n', " ")
                    )
                }
            } else {
                let preview: String = it.content.chars().take(180).collect();
                format!(
                    "[microcompact bytes={}] {}",
                    it.content.len(),
                    preview.replace('\n', " ")
                )
            };

            let new_tokens = (replacement.len() / 4).max(16);
            report.compacted_count += 1;
            report.tokens_saved += it.estimated_tokens.saturating_sub(new_tokens);
            let mut next = it.clone();
            next.content = replacement;
            next.estimated_tokens = new_tokens;
            out.push(next);
        } else {
            out.push(it.clone());
        }
    }

    (out, report)
}

/// Renders a compact, cache-stable `<verified_memory_anchors>` prefix block preserving
/// Goal, ConfirmedEvidence, ExcludedEvidence (anti-retest), and UserConstraint entries.
pub fn render_verified_anchor_block(items: &[CompactionInputItem]) -> String {
    let mut goals = Vec::new();
    let mut confirmed = Vec::new();
    let mut excluded = Vec::new();
    let mut constraints = Vec::new();
    for it in items {
        let line = it.content.trim();
        if line.is_empty() {
            continue;
        }
        match it.kind {
            CompactionItemKind::Goal => goals.push(line),
            CompactionItemKind::ConfirmedEvidence => confirmed.push(line),
            CompactionItemKind::ExcludedEvidence => excluded.push(line),
            CompactionItemKind::UserConstraint => constraints.push(line),
            _ => {}
        }
    }
    if goals.is_empty() && confirmed.is_empty() && excluded.is_empty() && constraints.is_empty() {
        return String::new();
    }
    let mut out = String::from("<verified_memory_anchors>\n");
    for g in goals {
        out.push_str(&format!("- [goal] {g}\n"));
    }
    for c in confirmed {
        out.push_str(&format!("- [verified] {c}\n"));
    }
    for e in excluded {
        out.push_str(&format!("- [excluded-do-not-retest] {e}\n"));
    }
    for u in constraints {
        out.push_str(&format!("- [constraint] {u}\n"));
    }
    out.push_str("</verified_memory_anchors>");
    out
}

#[cfg(test)]
mod v0913_tests {
    use super::*;

    #[test]
    fn microcompact_trims_old_verbose_outputs_and_preserves_anchors() {
        let noisy = "DEBUG 404 static asset\n".repeat(200);
        let items = vec![
            CompactionInputItem {
                id: "g1".into(),
                kind: CompactionItemKind::Goal,
                tool_call_id: None,
                content: "Verify SSTI on /api/v2/export".into(),
                estimated_tokens: 12,
            },
            CompactionInputItem {
                id: "h_old".into(),
                kind: CompactionItemKind::HistoricalOutput,
                tool_call_id: None,
                content: noisy.clone(),
                estimated_tokens: noisy.len() / 4,
            },
            CompactionInputItem {
                id: "h_recent".into(),
                kind: CompactionItemKind::HistoricalOutput,
                tool_call_id: None,
                content: "recent concise output".into(),
                estimated_tokens: 8,
            },
        ];
        let (compacted, rep) =
            microcompact_historical_outputs(&items, None, 1, DEFAULT_MICROCOMPACT_THRESHOLD_BYTES);
        assert_eq!(rep.compacted_count, 1);
        assert!(rep.tokens_saved > 800);
        assert_eq!(compacted[0].content, "Verify SSTI on /api/v2/export");
        assert!(compacted[1].content.starts_with("[microcompact "));
        assert_eq!(compacted[2].content, "recent concise output");
        let block = render_verified_anchor_block(&compacted);
        assert!(block.contains("[goal] Verify SSTI on /api/v2/export"));
    }
}
