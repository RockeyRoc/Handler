//! Authoritative CTF Ledger, Atomic `submit_flag()` Receipt Journal, and `FlagSourceGuard` (v0.7.1).
//!
//! - `FlagSourceGuard`: blocks recursive self-poisoning when reading memory/writeups/reports/ledgers/transcripts,
//!   and rejects empty `flag{}`, placeholder strings (`example_flag_value`, `your_flag_here`, `xxx`, `test_flag`),
//!   and low-entropy strings.
//! - `CtfLedger` (`.handler/ctf_ledger.json`) + append-only `.handler/submissions.jsonl`:
//!   0ms local dedup (eliminating cross-challenge replays), atomic receipt persistence,
//!   automatic `closed` marking on `409 invalid_state`, and 7-category real-data CTF board source.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::workspace::{normalize_ctf_category, Workspace, CTF_STANDARD_CATEGORIES};

/// Result of scanning a tool output through `FlagSourceGuard`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagScanVerdict {
    pub flag: Option<String>,
    pub skipped_reason: Option<String>,
}

/// Deterministic guard preventing false-positive and recursive-memory Flag captures.
pub struct FlagSourceGuard;

impl FlagSourceGuard {
    /// Returns `true` when `path` points to memory files, writeups, reports, ledgers, or transcripts
    /// that must NEVER trigger automatic Flag capture (prevents recursive self-poisoning).
    pub fn is_blocked_source_path(path: &str) -> bool {
        let norm = path.trim().replace('\\', "/").to_ascii_lowercase();
        if norm.is_empty() {
            return false;
        }
        let blocked_substrings = [
            "/.handler/memory/",
            ".handler/memory/",
            "/memory/everywhere/",
            "/memory/projects/",
            "/memory/agents/",
            "/memory/sessions/",
            "global_assets.md",
            "/writeups/",
            "writeups/",
            "/reports/",
            "reports/",
            "ctf_ledger.json",
            "submissions.jsonl",
            "shared_memory.db",
        ];
        if blocked_substrings.iter().any(|pat| norm.contains(pat)) {
            return true;
        }
        // Any `runs/**/transcript*` or `transcript*.jsonl`
        if (norm.contains("/runs/") || norm.starts_with("runs/")) && norm.contains("transcript") {
            return true;
        }
        if norm.ends_with("transcript.jsonl") || norm.ends_with("transcript_full.jsonl") {
            return true;
        }
        false
    }

    /// Returns `true` if `tool_name` is a file-read/search tool that needs path blacklist checking.
    pub fn is_file_inspection_tool(tool_name: &str) -> bool {
        matches!(
            tool_name.trim().to_ascii_lowercase().as_str(),
            "read" | "read_file" | "grep" | "grep_files" | "glob_grep" | "memory_read" | "memory_search"
        )
    }

    /// Validates whether `inner` (text inside `{...}`) looks like a genuine non-placeholder flag body.
    pub fn is_valid_flag_inner(inner_raw: &str) -> bool {
        let inner = inner_raw.trim();
        if inner.len() < 4 || inner.len() > 128 {
            return false;
        }
        let low = inner.to_ascii_lowercase();
        // Reject printf format specifiers (e.g. `%016llx`, `%x`, `%p`, `%s`), hex format templates,
        // and template substitutions (`${...}`, `{...}`).
        if looks_like_format_placeholder(inner) {
            return false;
        }
        if low.contains("...")
            || low.contains("example_flag")
            || low.contains("your_flag")
            || low.contains("insert_flag")
            || low.contains("flag_here")
            || low.contains("placeholder")
            || low.contains("replace_me")
            || low.contains("redacted")
            || matches!(
                low.as_str(),
                "xxx"
                    | "xxxx"
                    | "xxxxx"
                    | "example"
                    | "sample"
                    | "test"
                    | "test_flag"
                    | "demo"
                    | "dummy"
                    | "fake"
                    | "fake_flag"
                    | "todo"
                    | "none"
                    | "null"
                    | "empty"
                    | "here"
                    | "1234"
                    | "123456"
                    | "abcd"
            )
        {
            return false;
        }
        // Reject zero-entropy repeated character strings (e.g. `aaaa`, `0000`, `xxxx`)
        let distinct: HashSet<char> = low.chars().collect();
        if distinct.len() < 3 {
            return false;
        }
        true
    }

    /// Extracts the first valid, non-placeholder Flag token from arbitrary text.
    /// Rejects empty `flag{}`, placeholder examples (`flag{example_flag_value}`), and low-entropy tokens.
    pub fn extract_valid_flag(text: &str) -> Option<String> {
        static FLAG_RE: OnceLock<Regex> = OnceLock::new();
        let re = FLAG_RE.get_or_init(|| {
            Regex::new(
                r"(?i)\b(?:flag|ctf\d*|tsec|tsecbench|[a-z0-9]{1,12}ctf|awdp|ctfshow|buuctf|xctf|qwb|ciscn|hgame|picoctf|htb|thm)\{([A-Za-z0-9_\-!@#$%^&*+=:;.,?/]{0,128})\}",
            )
            .expect("valid flag regex")
        });
        for cap in re.captures_iter(text) {
            let Some(full) = cap.get(0) else { continue };
            let inner = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            if !Self::is_valid_flag_inner(inner) {
                continue;
            }
            return Some(full.as_str().to_string());
        }
        None
    }

    /// Scans a tool output with full source-path protection, Shell AST/path extraction, exit-code
    /// gating, format-string rejection, and cross-topic / staged-file provenance checks (v0.9.0 T94).
    pub fn scan_tool_output_with_context(input: &FlagCandidateInput<'_>) -> FlagProvenanceReport {
        let mut reasons = Vec::new();
        let mut source_paths = Vec::new();
        let mut provenance_kind = "direct_command".to_string();

        let tool_low = input.tool_name.trim().to_ascii_lowercase();
        if is_meta_or_memory_tool_name(&tool_low) {
            reasons.push(format!("blocked_memory_or_meta_tool:{}", input.tool_name));
        }

        // Collect explicit path fields + paths parsed from shell command AST/tokens.
        for key in ["file_path", "path", "target_file", "file", "filename", "output_path", "save_to"] {
            if let Some(p) = input.args.get(key).and_then(|v| v.as_str()) {
                if !p.trim().is_empty() {
                    source_paths.push(p.trim().to_string());
                }
            }
        }

        let shell_cmd = extract_shell_command_from_args(input.args);
        if let Some(ref cmd) = shell_cmd {
            let ast_paths = extract_shell_source_and_sink_paths(cmd);
            let has_write_redirect = ast_paths.1;
            let refs_sibling_topic = ast_paths.2;
            for p in ast_paths.0 {
                if !source_paths.contains(&p) {
                    source_paths.push(p);
                }
            }
            if has_write_redirect {
                // Output may have been staged/transferred into or out of a file (`cat x > f`, `... > out.txt`).
                provenance_kind = "staged_or_redirected".to_string();
                reasons.push("staged_or_redirected_shell_output".to_string());
            }
            if refs_sibling_topic {
                provenance_kind = "cross_topic".to_string();
                reasons.push("shell_references_sibling_topic_or_parent_escape".to_string());
            }
        }

        for p in &source_paths {
            if Self::is_blocked_source_path(p) {
                if provenance_kind == "direct_command" {
                    provenance_kind = "blocked_source".to_string();
                }
                reasons.push(format!("blocked_source_path:{p}"));
            }
            if is_staged_temp_path(p) {
                if provenance_kind != "cross_topic" {
                    provenance_kind = "staged_file".to_string();
                }
                reasons.push(format!("staged_or_transferred_file:{p}"));
            }
            if let (Some(ws_root), Some(topic_id)) = (input.workspace_root, input.current_topic_id) {
                if is_path_outside_current_ctf_topic(ws_root, topic_id, p, input.tool_cwd) {
                    provenance_kind = "cross_topic".to_string();
                    reasons.push(format!("cross_topic_path:{p}"));
                }
            }
            // Symlink / canonical target check: resolve symlink if it exists and verify target scope.
            if let Some(resolved_blocked) = check_symlink_escape(p, input.workspace_root, input.current_topic_id, input.tool_cwd) {
                provenance_kind = "cross_topic".to_string();
                reasons.push(resolved_blocked);
            }
        }

        if input.timed_out {
            reasons.push("command_timed_out".to_string());
        }
        if let Some(code) = input.exit_code {
            if code != 0 {
                provenance_kind = "nonzero_exit".to_string();
                reasons.push(format!("nonzero_exit_code:{code}"));
            }
        } else if shell_cmd.is_some() {
            reasons.push("missing_exit_code_for_shell_command".to_string());
        }

        let candidate = Self::extract_valid_flag(input.output);
        if candidate.is_none() && has_flag_like_wrapper(input.output) {
            reasons.push("placeholder_or_format_string_rejected".to_string());
        }

        // Eligible for JEV ONLY when:
        // - regex candidate exists and is not placeholder/format
        // - exit_code == Some(0), not timed out
        // - not blocked source, not cross-topic, not staged/redirected copy
        let hard_block = reasons.iter().any(|r| {
            r.starts_with("blocked_")
                || r.starts_with("cross_topic")
                || r.starts_with("nonzero_exit")
                || r.starts_with("command_timed_out")
                || r.starts_with("missing_exit_code")
                || r.starts_with("staged_or_")
                || r == "shell_references_sibling_topic_or_parent_escape"
                || r == "placeholder_or_format_string_rejected"
        });
        let eligible_for_jev = candidate.is_some() && !hard_block;
        if candidate.is_some() && !eligible_for_jev {
            reasons.push("candidate_only_not_eligible_for_auto_confirm".to_string());
        }

        FlagProvenanceReport {
            candidate,
            eligible_for_jev,
            provenance_kind,
            source_paths,
            reasons,
        }
    }

    /// Evaluates the full causal chain from raw tool output -> FlagSourceGuard -> independent JEV verdict.
    /// Guarantees:
    /// - Raw output is NEVER discarded (captured as hash + provenance).
    /// - `exit_code == 0` alone NEVER produces `Confirmed` without an independent `Verdict::Confirmed`.
    /// - Non-zero exits, format strings, cross-topic paths, and staged transfers NEVER become `Confirmed`.
    pub fn evaluate_flag_causal_chain(
        input: &FlagCandidateInput<'_>,
        jev_verdict: Option<&crate::verdict::Verdict>,
    ) -> FlagCausalEvaluation {
        let provenance = Self::scan_tool_output_with_context(input);
        let raw_output_hash = crate::trust::sha256_hex(input.output.as_bytes());
        let bound_topic_id = input.current_topic_id.map(ToString::to_string);

        let stage = if provenance.candidate.is_none() {
            FlagLifecycleStage::Rejected
        } else if !provenance.eligible_for_jev {
            FlagLifecycleStage::CandidateOnly
        } else {
            match jev_verdict {
                Some(crate::verdict::Verdict::Confirmed { .. }) => FlagLifecycleStage::Confirmed,
                Some(_) => FlagLifecycleStage::Rejected,
                None => FlagLifecycleStage::PendingJev,
            }
        };

        FlagCausalEvaluation {
            stage,
            provenance,
            raw_output_hash,
            bound_topic_id,
            memory_write_allowed: stage == FlagLifecycleStage::Confirmed,
        }
    }

    /// Scans a tool output with full source-path protection and placeholder/empty-flag filtering.
    pub fn scan_tool_output(
        tool_name: &str,
        source_path: Option<&str>,
        output: &str,
    ) -> FlagScanVerdict {
        if let Some(p) = source_path {
            if Self::is_blocked_source_path(p) {
                return FlagScanVerdict {
                    flag: None,
                    skipped_reason: Some(format!("blocked_source_path:{p}")),
                };
            }
        }
        let tool_low = tool_name.trim().to_ascii_lowercase();
        if tool_low == "memory_read" || tool_low == "memory_search" || tool_low == "memory_read_graph"
        {
            return FlagScanVerdict {
                flag: None,
                skipped_reason: Some(format!("blocked_memory_tool:{tool_name}")),
            };
        }
        match Self::extract_valid_flag(output) {
            Some(flag) => FlagScanVerdict {
                flag: Some(flag),
                skipped_reason: None,
            },
            None => FlagScanVerdict {
                flag: None,
                skipped_reason: None,
            },
        }
    }
}

/// Lifecycle state of a tracked CTF challenge on the real-data board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CtfBoardChallengeStatus {
    Unsolved,
    Solving,
    Partial,
    Solved,
    Closed,
    Stalled,
}

impl Default for CtfBoardChallengeStatus {
    fn default() -> Self {
        Self::Unsolved
    }
}

/// Container runtime status for a challenge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CtfContainerState {
    Stopped,
    Running,
    Closed,
}

impl Default for CtfContainerState {
    fn default() -> Self {
        Self::Stopped
    }
}

/// Authoritative record of a single CTF challenge inside `.handler/ctf_ledger.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtfChallengeLedgerEntry {
    pub challenge_id: String,
    pub title: String,
    /// Normalized to one of the 7 standard categories (`web`/`pwn`/`reverse`/`crypto`/`misc`/`ai`/`other`).
    pub category: String,
    #[serde(default)]
    pub score: u32,
    #[serde(default = "default_one_flag")]
    pub total_flags: usize,
    #[serde(default)]
    pub verified_flags: Vec<String>,
    #[serde(default)]
    pub submitted_flags: Vec<String>,
    #[serde(default)]
    pub status: CtfBoardChallengeStatus,
    #[serde(default)]
    pub container_state: CtfContainerState,
    #[serde(default)]
    pub container_addr: Option<String>,
    #[serde(default)]
    pub challenge_dir: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub updated_at: String,
}

fn default_one_flag() -> usize {
    1
}

/// Append-only submission receipt persisted to `.handler/submissions.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlagSubmissionReceipt {
    pub timestamp: String,
    pub challenge_id: String,
    pub flag: String,
    pub correct: bool,
    pub duplicate_blocked: bool,
    pub http_status: u16,
    #[serde(default)]
    pub platform_message: String,
    #[serde(default)]
    pub score_awarded: u32,
    #[serde(default)]
    pub auto_closed: bool,
}

/// Outcome returned by `CtfLedger::submit_flag_with(...)`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmitFlagOutcome {
    pub accepted_by_platform: bool,
    pub duplicate_blocked_locally: bool,
    pub marked_closed: bool,
    pub jev_confirmed: bool,
    pub receipt: FlagSubmissionReceipt,
}

/// Per-category summary for the 7-category CTF board.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtfCategorySummary {
    pub category: String,
    pub label: String,
    pub solved: usize,
    pub recorded: usize,
    /// Present only when the contest API or user explicitly configured category totals (never fabricated).
    pub known_total: Option<usize>,
    pub earned_score: u32,
    pub max_score: Option<u32>,
}

/// Aggregated snapshot served directly to `ProjectOverview.tsx` / `CtfBoardPanel.tsx`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtfBoardSnapshot {
    pub solved_count: usize,
    pub recorded_count: usize,
    pub known_total_challenges: Option<usize>,
    pub earned_score: u32,
    pub known_max_score: Option<u32>,
    pub active_containers: usize,
    pub max_containers: usize,
    pub total_verified_flags: usize,
    pub categories: Vec<CtfCategorySummary>,
    pub challenges: Vec<CtfChallengeLedgerEntry>,
}

/// Authoritative CTF ledger stored at `<workspace>/.handler/ctf_ledger.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CtfLedger {
    pub version: String,
    #[serde(default)]
    pub known_total_challenges: Option<usize>,
    #[serde(default)]
    pub known_max_score: Option<u32>,
    #[serde(default)]
    pub known_category_totals: BTreeMap<String, usize>,
    #[serde(default = "default_max_containers")]
    pub max_containers: usize,
    #[serde(default)]
    pub challenges: BTreeMap<String, CtfChallengeLedgerEntry>,
    /// Normalized lowercase flags already submitted (prevents cross-challenge duplicate replay in 0ms).
    #[serde(default)]
    pub global_submitted_flags: HashSet<String>,
    /// Normalized lowercase flags verified `correct: true` by the contest platform.
    #[serde(default)]
    pub global_verified_flags: HashSet<String>,
}

fn default_max_containers() -> usize {
    3
}

/// Missing board components are normal for new projects. Other errors must be
/// surfaced, and a link must not silently import data from another project.
fn board_path_exists(path: &Path, expected: fn(&fs::Metadata) -> bool) -> CoreResult<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if expected(&meta) && !meta.is_symlink() => Ok(true),
        Ok(_) => Err(CoreError::InvalidConfig(format!(
            "赛题路径类型无效或为链接：{}",
            path.display()
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(CoreError::Io {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Optional local conversation binding, not a source of titles or completion.
fn board_topic_run(dir: &Path, slug: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Topic {
        id: String,
    }
    if !slug.starts_with("run_")
        || slug.len() <= 4
        || !slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return None;
    }
    let path = dir.join(".topic.json");
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return None;
    }
    let topic: Topic = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    (topic.id == slug).then_some(topic.id)
}

impl Default for CtfLedger {
    fn default() -> Self {
        Self {
            version: crate::workspace::CURRENT_LAYOUT_VERSION.to_string(),
            known_total_challenges: None,
            known_max_score: None,
            known_category_totals: BTreeMap::new(),
            max_containers: 3,
            challenges: BTreeMap::new(),
            global_submitted_flags: HashSet::new(),
            global_verified_flags: HashSet::new(),
        }
    }
}

/// Response from the external contest platform submitter callback.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformSubmitResponse {
    pub correct: bool,
    pub http_status: u16,
    pub message: String,
    pub score_awarded: u32,
}

impl CtfLedger {
    pub fn load_or_default(workspace_root: &Path) -> Self {
        let path = workspace_root.join(".handler").join("ctf_ledger.json");
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut parsed) = serde_json::from_str::<Self>(&raw) {
                for entry in parsed.challenges.values_mut() {
                    entry.category = normalize_ctf_category(&entry.category).to_string();
                }
                return parsed;
            }
        }
        Self::default()
    }

    pub fn save_atomic(&self, workspace_root: &Path) -> CoreResult<PathBuf> {
        let handler_dir = workspace_root.join(".handler");
        fs::create_dir_all(&handler_dir).map_err(|source| CoreError::Io {
            path: handler_dir.clone(),
            source,
        })?;
        let target = handler_dir.join("ctf_ledger.json");
        let tmp = handler_dir.join(format!("ctf_ledger.{}.tmp", uuid::Uuid::new_v4().simple()));
        let serialized = serde_json::to_string_pretty(self)
            .map_err(|e| CoreError::InvalidConfig(format!("serialize ctf_ledger: {e}")))?;
        fs::write(&tmp, serialized).map_err(|source| CoreError::Io {
            path: tmp.clone(),
            source,
        })?;
        if let Err(_e) = fs::rename(&tmp, &target) {
            fs::copy(&tmp, &target).map_err(|source| CoreError::Io {
                path: target.clone(),
                source,
            })?;
            let _ = fs::remove_file(&tmp);
        }
        Ok(target)
    }

    pub fn append_submission_receipt(
        workspace_root: &Path,
        receipt: &FlagSubmissionReceipt,
    ) -> CoreResult<PathBuf> {
        let handler_dir = workspace_root.join(".handler");
        fs::create_dir_all(&handler_dir).map_err(|source| CoreError::Io {
            path: handler_dir.clone(),
            source,
        })?;
        let path = handler_dir.join("submissions.jsonl");
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|source| CoreError::Io {
                path: path.clone(),
                source,
            })?;
        let line = serde_json::to_string(receipt)
            .map_err(|e| CoreError::InvalidConfig(format!("serialize receipt: {e}")))?;
        writeln!(f, "{line}").map_err(|source| CoreError::Io {
            path: path.clone(),
            source,
        })?;
        let _ = f.sync_data();
        Ok(path)
    }

    /// Registers or updates a challenge entry (normalizing category into the 7 standard buckets).
    pub fn upsert_challenge(&mut self, mut entry: CtfChallengeLedgerEntry) {
        entry.category = normalize_ctf_category(&entry.category).to_string();
        entry.updated_at = Utc::now().to_rfc3339();
        if entry.total_flags == 0 {
            entry.total_flags = 1;
        }
        self.challenges.insert(entry.challenge_id.clone(), entry);
    }

    /// Removes all CTF ledger entries and submission receipts associated with `run_id`
    /// so deleting a CTF task synchronously removes its board/ledger footprint.
    pub fn remove_run_records(workspace_root: &Path, run_id: &str) -> CoreResult<usize> {
        let rid = run_id.trim();
        if rid.is_empty() {
            return Ok(0);
        }
        let mut removed = 0usize;
        let handler_dir = workspace_root.join(".handler");
        let ledger_path = handler_dir.join("ctf_ledger.json");
        if ledger_path.is_file() {
            let mut ledger = Self::load_or_default(workspace_root);
            let suffix = format!("/{rid}");
            let before = ledger.challenges.len();
            ledger.challenges.retain(|k, entry| {
                let key_match = k == rid || k.ends_with(&suffix);
                let run_match = entry.run_id.as_deref() == Some(rid);
                let id_match = entry.challenge_id == rid || entry.challenge_id.ends_with(&suffix);
                let dir_match = entry.challenge_dir.as_deref().is_some_and(|d| {
                    let norm = d.replace('\\', "/");
                    norm == rid || norm.ends_with(&suffix)
                });
                !(key_match || run_match || id_match || dir_match)
            });
            let delta = before.saturating_sub(ledger.challenges.len());
            if delta > 0 {
                ledger.save_atomic(workspace_root)?;
                removed += delta;
            }
        }
        let receipts_path = handler_dir.join("submissions.jsonl");
        if receipts_path.is_file() {
            if let Ok(raw) = fs::read_to_string(&receipts_path) {
                let mut kept = Vec::new();
                let mut dropped = 0usize;
                for line in raw.lines() {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let matches = serde_json::from_str::<serde_json::Value>(trimmed)
                        .ok()
                        .and_then(|v| {
                            v.get("run_id")
                                .and_then(|x| x.as_str())
                                .map(|s| s.trim() == rid)
                        })
                        .unwrap_or(false);
                    if matches {
                        dropped += 1;
                    } else {
                        kept.push(line);
                    }
                }
                if dropped > 0 {
                    let body = if kept.is_empty() {
                        String::new()
                    } else {
                        format!("{}\n", kept.join("\n"))
                    };
                    let tmp = handler_dir.join(format!(
                        "submissions.{}.tmp",
                        uuid::Uuid::new_v4().simple()
                    ));
                    if fs::write(&tmp, body).is_ok() {
                        let _ = fs::rename(&tmp, &receipts_path);
                    }
                    removed += dropped;
                }
            }
        }
        Ok(removed)
    }

    /// Returns `true` in O(1) (`0ms`) if `flag` was already submitted (anywhere in the contest)
    /// or already accepted for `challenge_id`.
    pub fn is_duplicate_flag(&self, challenge_id: &str, flag: &str) -> bool {
        let norm = flag.trim().to_ascii_lowercase();
        if norm.is_empty() {
            return true;
        }
        if self.global_submitted_flags.contains(&norm) || self.global_verified_flags.contains(&norm)
        {
            return true;
        }
        if let Some(ch) = self.challenges.get(challenge_id) {
            if ch
                .submitted_flags
                .iter()
                .any(|f| f.trim().eq_ignore_ascii_case(&norm))
                || ch
                    .verified_flags
                    .iter()
                    .any(|f| f.trim().eq_ignore_ascii_case(&norm))
            {
                return true;
            }
        }
        false
    }

    /// Unified atomic `submit_flag()` primitive:
    /// 1. `0ms` local dedup against `ctf_ledger.json` (eliminates `68 × 17` cross-challenge replays).
    /// 2. Invokes the platform submitter closure ONLY for unseen, valid flags.
    /// 3. Atomically appends the real receipt to `.handler/submissions.jsonl` + updates `.handler/ctf_ledger.json`.
    /// 4. Marks challenge `closed` automatically on `409` or `invalid_state`.
    /// 5. Sets `jev_confirmed = true` ONLY when `resp.correct == true`.
    pub fn submit_flag_with<F>(
        &mut self,
        workspace_root: &Path,
        challenge_id: &str,
        flag: &str,
        submitter: F,
    ) -> CoreResult<SubmitFlagOutcome>
    where
        F: FnOnce(&str, &str) -> PlatformSubmitResponse,
    {
        let trimmed_flag = flag.trim();
        let norm_flag = trimmed_flag.to_ascii_lowercase();
        let now = Utc::now().to_rfc3339();

        // 0ms local dedup check
        if self.is_duplicate_flag(challenge_id, trimmed_flag) {
            let receipt = FlagSubmissionReceipt {
                timestamp: now,
                challenge_id: challenge_id.to_string(),
                flag: trimmed_flag.to_string(),
                correct: false,
                duplicate_blocked: true,
                http_status: 0,
                platform_message: "duplicate_flag_blocked_locally".to_string(),
                score_awarded: 0,
                auto_closed: false,
            };
            return Ok(SubmitFlagOutcome {
                accepted_by_platform: false,
                duplicate_blocked_locally: true,
                marked_closed: false,
                jev_confirmed: false,
                receipt,
            });
        }

        let resp = submitter(challenge_id, trimmed_flag);
        let msg_low = resp.message.to_ascii_lowercase();
        let auto_closed = resp.http_status == 409 || msg_low.contains("invalid_state");

        self.global_submitted_flags.insert(norm_flag.clone());
        if resp.correct {
            self.global_verified_flags.insert(norm_flag.clone());
        }

        let entry = self
            .challenges
            .entry(challenge_id.to_string())
            .or_insert_with(|| CtfChallengeLedgerEntry {
                challenge_id: challenge_id.to_string(),
                title: challenge_id.to_string(),
                category: "other".to_string(),
                score: resp.score_awarded,
                total_flags: 1,
                verified_flags: Vec::new(),
                submitted_flags: Vec::new(),
                status: CtfBoardChallengeStatus::Solving,
                container_state: CtfContainerState::Running,
                container_addr: None,
                challenge_dir: None,
                run_id: None,
                updated_at: now.clone(),
            });

        if !entry
            .submitted_flags
            .iter()
            .any(|f| f.eq_ignore_ascii_case(trimmed_flag))
        {
            entry.submitted_flags.push(trimmed_flag.to_string());
        }
        if resp.correct {
            if !entry
                .verified_flags
                .iter()
                .any(|f| f.eq_ignore_ascii_case(trimmed_flag))
            {
                entry.verified_flags.push(trimmed_flag.to_string());
            }
            if resp.score_awarded > entry.score {
                entry.score = resp.score_awarded;
            }
            if entry.verified_flags.len() >= entry.total_flags.max(1) {
                entry.status = CtfBoardChallengeStatus::Solved;
                entry.container_state = CtfContainerState::Stopped;
            } else {
                entry.status = CtfBoardChallengeStatus::Partial;
            }
        } else if auto_closed {
            entry.status = CtfBoardChallengeStatus::Closed;
            entry.container_state = CtfContainerState::Closed;
        }
        entry.updated_at = now.clone();

        let receipt = FlagSubmissionReceipt {
            timestamp: now,
            challenge_id: challenge_id.to_string(),
            flag: trimmed_flag.to_string(),
            correct: resp.correct,
            duplicate_blocked: false,
            http_status: resp.http_status,
            platform_message: resp.message,
            score_awarded: resp.score_awarded,
            auto_closed,
        };

        // Atomically persist journal + ledger immediately
        Self::append_submission_receipt(workspace_root, &receipt)?;
        self.save_atomic(workspace_root)?;

        Ok(SubmitFlagOutcome {
            accepted_by_platform: resp.correct,
            duplicate_blocked_locally: false,
            marked_closed: auto_closed,
            jev_confirmed: resp.correct,
            receipt,
        })
    }

    /// Shared CLI / desktop read model. Never opens (or migrates) a Workspace,
    /// rewrites the ledger, or treats an unreadable project as an empty contest.
    pub fn read_board_snapshot(workspace_root: &Path) -> CoreResult<CtfBoardSnapshot> {
        if !workspace_root.is_dir() {
            return Err(CoreError::WorkspaceNotFound(workspace_root.to_owned()));
        }
        let internal = workspace_root.join(".handler");
        let path = internal.join("ctf_ledger.json");
        let mut ledger = if board_path_exists(&internal, fs::Metadata::is_dir)?
            && board_path_exists(&path, fs::Metadata::is_file)?
        {
            let raw = fs::read(&path).map_err(|source| CoreError::Io { path, source })?;
            // Do not echo an invalid field's raw value (possibly a secret) to the UI.
            serde_json::from_slice::<Self>(&raw).map_err(|err| {
                CoreError::InvalidConfig(format!(
                    "赛题账本 ctf_ledger.json 格式无效（第 {} 行，第 {} 列）",
                    err.line(),
                    err.column()
                ))
            })?
        } else {
            Self::default()
        };
        for entry in ledger.challenges.values_mut() {
            entry.category = normalize_ctf_category(&entry.category).to_owned();
        }
        let visible_dirs = ledger.merge_board_directories(workspace_root)?;
        for entry in ledger.challenges.values_mut() {
            // Keep array lengths for existing consumers, never their contents.
            for secret in entry
                .verified_flags
                .iter()
                .chain(&entry.submitted_flags)
                .chain(entry.container_addr.iter())
            {
                if !secret.is_empty() && entry.title.contains(secret) {
                    entry.title = entry.title.replace(secret, "[已隐藏]");
                }
            }
            entry.container_addr = None;
            entry.verified_flags.fill("[已隐藏]".into());
            entry.submitted_flags.fill("[已隐藏]".into());
            // Only allow the UI to open relative directories actually enumerated below.
            entry.challenge_dir = entry
                .challenge_dir
                .take()
                .map(|dir| dir.replace('\\', "/"))
                .filter(|dir| visible_dirs.contains(dir));
        }
        Ok(ledger.build_board_snapshot())
    }

    /// Backward-compatible best-effort, in-memory merge for existing callers.
    pub fn sync_from_challenges_dir(&mut self, workspace_root: &Path) {
        let _ = self.merge_board_directories(workspace_root);
    }

    fn merge_board_directories(&mut self, workspace_root: &Path) -> CoreResult<HashSet<String>> {
        let mut visible_dirs = HashSet::new();
        let root = workspace_root.join("challenges");
        if !board_path_exists(&root, fs::Metadata::is_dir)? {
            return Ok(visible_dirs);
        }
        // A legacy platform ID need not equal its folder name. Existing explicit
        // bindings have priority over category + ID matching.
        let mut claimed = HashSet::new();
        let mut unbound = BTreeMap::new();
        let mut reserved = HashSet::new();
        for (key, entry) in &self.challenges {
            reserved.insert(entry.challenge_id.clone());
            if let Some(dir) = &entry.challenge_dir {
                claimed.insert(dir.replace('\\', "/"));
            } else {
                let cat = normalize_ctf_category(&entry.category);
                unbound.insert(
                    format!("challenges/{cat}/{}", entry.challenge_id),
                    key.clone(),
                );
            }
        }
        for &cat in &CTF_STANDARD_CATEGORIES {
            let cat_dir = root.join(cat);
            if !board_path_exists(&cat_dir, fs::Metadata::is_dir)? {
                continue;
            }
            let io_error = |source| CoreError::Io {
                path: cat_dir.clone(),
                source,
            };
            for item in fs::read_dir(&cat_dir).map_err(io_error)? {
                let ent = item.map_err(io_error)?;
                if !ent.file_type().map_err(io_error)?.is_dir() {
                    continue;
                }
                let Ok(slug) = ent.file_name().into_string() else {
                    continue;
                };
                if slug.starts_with('.') || slug.contains(['\\', ':']) {
                    continue;
                }
                let rel_dir = format!("challenges/{cat}/{slug}");
                visible_dirs.insert(rel_dir.clone());
                if claimed.contains(&rel_dir) {
                    continue;
                }
                if let Some(existing) = unbound
                    .get(&rel_dir)
                    .and_then(|key| self.challenges.get_mut(key))
                {
                    existing.challenge_dir = Some(rel_dir);
                    continue;
                }
                let mut id = format!("local:{cat}/{slug}");
                while self.challenges.contains_key(&id) || reserved.contains(&id) {
                    id.insert_str(0, "local:");
                }
                let run_id = board_topic_run(&ent.path(), &slug);
                self.challenges.insert(
                    id.clone(),
                    CtfChallengeLedgerEntry {
                        challenge_id: id,
                        title: slug,
                        category: cat.to_string(),
                        score: 0,
                        total_flags: 1,
                        verified_flags: Vec::new(),
                        submitted_flags: Vec::new(),
                        status: CtfBoardChallengeStatus::Unsolved,
                        container_state: CtfContainerState::Stopped,
                        container_addr: None,
                        challenge_dir: Some(rel_dir),
                        run_id,
                        // Do not fabricate a new update on every refresh.
                        updated_at: String::new(),
                    },
                );
            }
        }
        Ok(visible_dirs)
    }

    /// Produces a real-data-driven 7-category CTF board snapshot (never fabricates denominator,
    /// never marks a challenge solved without verified flags).
    pub fn build_board_snapshot(&self) -> CtfBoardSnapshot {
        let mut challenges: Vec<CtfChallengeLedgerEntry> = self.challenges.values().cloned().collect();
        challenges.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.challenge_id.cmp(&b.challenge_id))
        });

        let labels = [
            ("web", "Web"),
            ("pwn", "Pwn"),
            ("reverse", "Reverse"),
            ("crypto", "Crypto"),
            ("misc", "Misc"),
            ("ai", "AI"),
            ("other", "其他"),
        ];

        let mut categories = Vec::with_capacity(7);
        for (cat, label) in labels {
            let items: Vec<&CtfChallengeLedgerEntry> = challenges
                .iter()
                .filter(|c| normalize_ctf_category(&c.category) == cat)
                .collect();
            let solved = items
                .iter()
                .filter(|c| !c.verified_flags.is_empty() && c.verified_flags.len() >= c.total_flags.max(1))
                .count();
            let earned_score: u32 = items
                .iter()
                .map(|c| {
                    if c.verified_flags.is_empty() {
                        0
                    } else {
                        let ratio = (c.verified_flags.len().min(c.total_flags.max(1)) as f64)
                            / (c.total_flags.max(1) as f64);
                        (c.score as f64 * ratio).round() as u32
                    }
                })
                .sum();
            let cat_max: u32 = items.iter().map(|c| c.score).sum();
            categories.push(CtfCategorySummary {
                category: cat.to_string(),
                label: label.to_string(),
                solved,
                recorded: items.len(),
                known_total: self.known_category_totals.get(cat).copied(),
                earned_score,
                max_score: (cat_max > 0).then_some(cat_max),
            });
        }

        let solved_count = challenges
            .iter()
            .filter(|c| !c.verified_flags.is_empty() && c.verified_flags.len() >= c.total_flags.max(1))
            .count();
        let total_verified_flags: usize = challenges.iter().map(|c| c.verified_flags.len()).sum();
        let earned_score: u32 = categories.iter().map(|c| c.earned_score).sum();
        let active_containers = challenges
            .iter()
            .filter(|c| c.container_state == CtfContainerState::Running)
            .count();

        CtfBoardSnapshot {
            solved_count,
            recorded_count: challenges.len(),
            known_total_challenges: self.known_total_challenges,
            earned_score,
            known_max_score: self.known_max_score,
            active_containers,
            max_containers: self.max_containers.max(1),
            total_verified_flags,
            categories,
            challenges,
        }
    }

    /// Reads all persisted submission receipts from `.handler/submissions.jsonl`.
    pub fn read_submission_receipts(workspace_root: &Path) -> Vec<FlagSubmissionReceipt> {
        let path = Workspace::open(workspace_root)
            .map(|w| w.ctf_submissions_path())
            .unwrap_or_else(|_| workspace_root.join(".handler").join("submissions.jsonl"));
        let Ok(raw) = fs::read_to_string(&path) else {
            return Vec::new();
        };
        raw.lines()
            .filter_map(|line| serde_json::from_str::<FlagSubmissionReceipt>(line.trim()).ok())
            .collect()
    }
}

/// Generates a clean `<challenge_switch>` boundary marker for single-session multi-challenge compatibility.
pub fn format_challenge_switch_boundary(
    prev_challenge_id: Option<&str>,
    next_challenge_id: &str,
    next_category: &str,
    next_cwd: &str,
) -> String {
    let prev = prev_challenge_id.unwrap_or("none");
    format!(
        "<challenge_switch from=\"{prev}\" to=\"{next_challenge_id}\" category=\"{}\" cwd=\"{next_cwd}\">\n\
         已结算上一题账本并切换工作目录至 `{next_cwd}`；请勿沿用上一题的动态靶机 IP、Cookie 或历史 Flag。\n\
         </challenge_switch>",
        normalize_ctf_category(next_category)
    )
}


/// Full context for provenance-aware Flag candidate evaluation (`design-v0-9-0.md` T94).
#[derive(Debug, Clone)]
pub struct FlagCandidateInput<'a> {
    pub tool_name: &'a str,
    pub args: &'a serde_json::Value,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub output: &'a str,
    pub workspace_root: Option<&'a Path>,
    pub current_topic_id: Option<&'a str>,
    pub tool_cwd: Option<&'a Path>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagProvenanceReport {
    pub candidate: Option<String>,
    /// True only when candidate may be *submitted* to independent JEV — never sufficient alone to Confirm.
    pub eligible_for_jev: bool,
    pub provenance_kind: String,
    pub source_paths: Vec<String>,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlagLifecycleStage {
    CandidateOnly,
    PendingJev,
    Confirmed,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagCausalEvaluation {
    pub stage: FlagLifecycleStage,
    pub provenance: FlagProvenanceReport,
    pub raw_output_hash: String,
    pub bound_topic_id: Option<String>,
    pub memory_write_allowed: bool,
}

fn has_flag_like_wrapper(text: &str) -> bool {
    static WRAPPER_RE: OnceLock<Regex> = OnceLock::new();
    let re = WRAPPER_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:flag|ctf\d*|tsec|tsecbench|[a-z0-9]{1,12}ctf|awdp|picoctf|htb|thm)\{[^}\r\n]{0,160}\}")
            .expect("valid wrapper regex")
    });
    re.is_match(text)
}

fn is_meta_or_memory_tool_name(tool_low: &str) -> bool {
    matches!(
        tool_low,
        "skill" | "load_skill" | "search_skills" | "kb_search" | "kb_read" | "kb_get" | "kb_list_tree"
            | "memory_read" | "memory_search" | "memory_write" | "memory_edit" | "memory_read_graph"
            | "report_finding" | "record_wp_step" | "report_capability" | "writeup_generate"
    )
}

fn extract_shell_command_from_args(args: &serde_json::Value) -> Option<String> {
    for k in ["command", "cmd", "script"] {
        if let Some(s) = args.get(k).and_then(|v| v.as_str()) {
            if !s.trim().is_empty() {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn looks_like_format_placeholder(inner: &str) -> bool {
    if inner.contains('{') || inner.contains('}') || inner.contains('<') || inner.contains('>') {
        return true;
    }
    let bytes = inner.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'%' {
            let rest = &inner[i + 1..];
            let trimmed = rest.trim_start_matches(|c: char| c.is_ascii_digit() || "$#-+ .*".contains(c));
            if let Some(next) = trimmed.chars().next() {
                if matches!(next, 'x' | 'X' | 's' | 'p' | 'd' | 'i' | 'u' | 'f' | 'l' | 'n' | '%') {
                    return true;
                }
            }
        }
    }
    false
}

fn is_staged_temp_path(p: &str) -> bool {
    let norm = p.replace('\\', "/").to_ascii_lowercase();
    norm.starts_with("/tmp/") || norm.starts_with("/var/tmp/") || norm.starts_with("/dev/shm/") || norm.contains("/tmp/staged")
}

/// Lightweight shell tokenization respecting quotes, command separators, pipes, and redirections.
pub fn tokenize_shell_words(cmd: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_s = false;
    let mut in_d = false;
    let mut chars = cmd.chars().peekable();
    while let Some(c) = chars.next() {
        if in_s {
            if c == '\'' { in_s = false; } else { cur.push(c); }
            continue;
        }
        if in_d {
            match c {
                '"' => in_d = false,
                '\\' => { if let Some(n) = chars.next() { cur.push(n); } }
                _ => cur.push(c),
            }
            continue;
        }
        match c {
            '\'' => in_s = true,
            '"' => in_d = true,
            '\\' => { if let Some(n) = chars.next() { cur.push(n); } }
            c if c.is_whitespace() => {
                if !cur.is_empty() { tokens.push(std::mem::take(&mut cur)); }
            }
            ';' | '|' | '&' | '(' | ')' | '`' => {
                if !cur.is_empty() { tokens.push(std::mem::take(&mut cur)); }
                tokens.push(c.to_string());
            }
            '>' | '<' => {
                if !cur.is_empty() { tokens.push(std::mem::take(&mut cur)); }
                let mut op = c.to_string();
                if chars.peek() == Some(&'>') || (c == '>' && chars.peek() == Some(&'&')) {
                    op.push(chars.next().unwrap());
                }
                tokens.push(op);
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() { tokens.push(cur); }
    tokens
}

/// Extracts (candidate_path_tokens, has_write_redirection, references_parent_or_sibling_topic).
fn extract_shell_source_and_sink_paths(cmd: &str) -> (Vec<String>, bool, bool) {
    let tokens = tokenize_shell_words(cmd);
    let mut paths = Vec::new();
    let mut has_redirect_write = false;
    let mut sibling_escape = false;
    let reader_cmds = [
        "cat", "head", "tail", "grep", "rg", "less", "more", "strings", "xxd", "hexdump", "base64",
        "type", "get-content", "gc", "cp", "mv", "scp", "tee", "dd", "curl", "wget", "python", "python3", "sh", "bash",
    ];
    let mut prev_op: Option<String> = None;
    for (idx, t) in tokens.iter().enumerate() {
        let t_low = t.to_ascii_lowercase();
        if matches!(t.as_str(), ">" | ">>" | ">&") {
            has_redirect_write = true;
            prev_op = Some(t.clone());
            continue;
        }
        if matches!(t.as_str(), "<") {
            prev_op = Some(t.clone());
            continue;
        }
        // Detect staging commands (`cp`, `mv`, `tee`, `dd of=...`)
        let base = program_base(t);
        if matches!(base.as_str(), "cp" | "mv" | "tee") {
            has_redirect_write = true;
        }
        if let Some(of_path) = t.strip_prefix("of=") {
            has_redirect_write = true;
            if !of_path.is_empty() {
                paths.push(of_path.to_string());
            }
        }
        if let Some(if_path) = t.strip_prefix("if=") {
            if !if_path.is_empty() {
                paths.push(if_path.to_string());
                if if_path.contains("..") || if_path.contains("/challenges/") {
                    sibling_escape = true;
                }
            }
        }
        // Inspect inline script bodies (e.g. `python3 -c 'open("../sibling/flag.txt")'`, `bash -c '...'`)
        if t.contains("../") || t.contains("..\\") || t_low.contains("/challenges/") {
            sibling_escape = true;
            if !paths.contains(t) {
                paths.push(t.clone());
            }
        }
        if t_low.contains("/memory/")
            || t_low.contains("shared_memory.db")
            || t_low.contains("ctf_ledger.json")
            || t_low.contains("submissions.jsonl")
            || t_low.contains("transcript.jsonl")
            || t_low.contains("/writeups/")
            || t_low.contains("/tmp/")
            || t_low.contains("/dev/shm/")
        {
            if !paths.contains(t) {
                paths.push(t.clone());
            }
        }
        let is_path_like = (t.contains('/') || t.contains('\\'))
            && !t.starts_with("http://")
            && !t.starts_with("https://")
            && !t.starts_with('-');
        let prev_cmd = idx.checked_sub(1).and_then(|i| tokens.get(i)).map(|s| program_base(s));
        let prev_is_reader = prev_cmd.as_deref().is_some_and(|c| reader_cmds.contains(&c));
        let prev_is_redirect = prev_op.as_deref().is_some_and(|o| matches!(o, ">" | ">>" | "<"));

        if prev_is_redirect || (is_path_like && (prev_is_reader || idx <= 2)) {
            if t.starts_with('-') {
                prev_op = None;
                continue;
            }
            if !paths.contains(t) {
                paths.push(t.clone());
            }
            if t.contains("..") || t.contains("/challenges/") || t.starts_with("../") {
                sibling_escape = true;
            }
        }
        if matches!(t.as_str(), ";" | "|" | "&" | "&&" | "||") {
            prev_op = None;
            continue;
        }
        prev_op = None;
    }
    (paths, has_redirect_write, sibling_escape)
}

fn program_base(s: &str) -> String {
    s.rsplit(['/', '\\']).next().unwrap_or(s).to_ascii_lowercase()
}

fn is_path_outside_current_ctf_topic(
    ws_root: &Path,
    topic_id: &str,
    raw_path: &str,
    cwd: Option<&Path>,
) -> bool {
    if raw_path.starts_with("http://") || raw_path.starts_with("https://") {
        return false;
    }
    let norm_low = raw_path.replace('\\', "/").to_ascii_lowercase();
    // Sibling topic under `challenges/<cat>/<other_id>` or sibling topic root reference
    if let Some(pos) = norm_low.find("/challenges/") {
        let tail = &norm_low[pos + "/challenges/".len()..];
        let mut parts = tail.split('/');
        let _cat = parts.next().unwrap_or("");
        let other_id = parts.next().unwrap_or("");
        if !other_id.is_empty() && other_id != topic_id.to_ascii_lowercase() && !other_id.contains('.') {
            return true;
        }
    }
    if raw_path.contains("..") {
        // Check resolved candidate against topic dir
        let base = cwd.map(Path::to_path_buf).unwrap_or_else(|| ws_root.to_path_buf());
        let cand = if Path::new(raw_path).is_absolute() { PathBuf::from(raw_path) } else { base.join(raw_path) };
        if let Ok(canon) = cand.canonicalize() {
            if let Ok(topic_dir) = ws_root.join("challenges").canonicalize() {
                if canon.starts_with(&topic_dir) {
                    // Inside challenges, must match one of current topic's allowed roots; be conservative:
                    return !canon.to_string_lossy().contains(&topic_id.to_ascii_lowercase());
                }
            }
        }
        return true;
    }
    false
}

fn check_symlink_escape(
    raw_path: &str,
    _ws_root: Option<&Path>,
    _topic_id: Option<&str>,
    cwd: Option<&Path>,
) -> Option<String> {
    let p = Path::new(raw_path);
    if !p.exists() {
        return None;
    }
    let meta = fs::symlink_metadata(p).ok()?;
    if meta.file_type().is_symlink() {
        if let Ok(target) = fs::canonicalize(p) {
            let tnorm = target.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
            if tnorm.contains("memory") || tnorm.contains("writeups") || tnorm.contains("transcript") || tnorm.contains(".handler/") {
                return Some(format!("symlink_escapes_to_blocked_source:{}", target.display()));
            }
        }
    }
    let _ = cwd;
    None
}
