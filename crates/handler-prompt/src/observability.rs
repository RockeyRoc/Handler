//! Layer 6: Session Prompt Cache lifecycle & `HANDLER_DUMP_PROMPTS=1` JSONL observability.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::layers::{build_effective_system_prompt, EffectivePromptRequest};
use crate::section::AssembledSystemPrompt;

/// Caches the session's static prefix SHA-256 and rendered `SessionCached` prompt
/// until explicitly invalidated on `/clear`, `/compact`, or workspace switch.
#[derive(Debug, Default, Clone)]
pub struct SessionPromptCache {
    last_static_sha256: Option<String>,
    cached_snapshot: Option<AssembledSystemPrompt>,
    invalidation_count: u64,
}

impl SessionPromptCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Assembles (or validates against) the current session prompt, tracking static prefix stability.
    pub fn assemble_turn(&mut self, mut req: EffectivePromptRequest) -> AssembledSystemPrompt {
        if req.previous_static_sha256.is_none() {
            req.previous_static_sha256 = self.last_static_sha256.clone();
        }
        let assembled = build_effective_system_prompt(&req);
        if self.last_static_sha256.is_none() {
            self.last_static_sha256 = Some(assembled.static_prefix_sha256.clone());
        } else if assembled.cache_break_detected {
            self.last_static_sha256 = Some(assembled.static_prefix_sha256.clone());
        }
        self.cached_snapshot = Some(assembled.clone());
        assembled
    }

    /// Explicitly invalidates cached sections on `/clear`, `/compact`, or workspace/worktree switch.
    pub fn clear(&mut self) {
        self.cached_snapshot = None;
        self.last_static_sha256 = None;
        self.invalidation_count = self.invalidation_count.saturating_add(1);
    }

    pub fn last_static_sha256(&self) -> Option<&str> {
        self.last_static_sha256.as_deref()
    }

    pub fn last_assembled(&self) -> Option<&AssembledSystemPrompt> {
        self.cached_snapshot.as_ref()
    }

    pub fn invalidation_count(&self) -> u64 {
        self.invalidation_count
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptDumpRecord {
    pub timestamp: String,
    pub thread_id: String,
    pub turn_index: u64,
    pub model: String,
    pub static_prefix_sha256: String,
    pub cache_break_detected: bool,
    pub system: Vec<String>,
    pub messages: Vec<Value>,
    pub tools: Vec<Value>,
}

/// Checks whether `HANDLER_DUMP_PROMPTS=1` (or `true`) is enabled in the process environment.
pub fn dump_prompts_env_enabled() -> bool {
    std::env::var("HANDLER_DUMP_PROMPTS")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
        .unwrap_or(false)
}

/// Writes a single prompt dump JSONL line to `<dump_dir>/<thread_id>.jsonl`.
pub fn write_prompt_dump_jsonl(
    dump_dir: &Path,
    record: &PromptDumpRecord,
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dump_dir)?;
    let safe_id: String = record
        .thread_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let filename = if safe_id.is_empty() {
        "default.jsonl".to_string()
    } else {
        format!("{safe_id}.jsonl")
    };
    let path = dump_dir.join(filename);
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    let line = serde_json::to_string(record).unwrap_or_else(|_| "{}".to_string());
    writeln!(file, "{line}")?;
    Ok(path)
}

/// Convenience helper: dumps prompt payload when `force` or `HANDLER_DUMP_PROMPTS=1` is active.
pub fn maybe_dump_prompt(
    handler_home: &Path,
    force: bool,
    thread_id: &str,
    turn_index: u64,
    model: &str,
    assembled: &AssembledSystemPrompt,
    messages: Vec<Value>,
    tools: Vec<Value>,
) -> Option<PathBuf> {
    if !force && !dump_prompts_env_enabled() {
        return None;
    }
    let (static_part, dynamic_part) = assembled.split_for_cache_control();
    let mut system = vec![static_part.to_string()];
    if !dynamic_part.is_empty() {
        system.push(dynamic_part.to_string());
    }
    let rec = PromptDumpRecord {
        timestamp: Utc::now().to_rfc3339(),
        thread_id: thread_id.to_string(),
        turn_index,
        model: model.to_string(),
        static_prefix_sha256: assembled.static_prefix_sha256.clone(),
        cache_break_detected: assembled.cache_break_detected,
        system,
        messages,
        tools,
    };
    write_prompt_dump_jsonl(&handler_home.join("dump-prompts"), &rec).ok()
}
