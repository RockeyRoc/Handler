//! Orthogonal 4-Mode × 2-Profile Prompt Assembler with Byte-Level Frozen KV-Cache Prefix (v0.8.0).
//!
//! Computes:
//! `FrozenPrefix = ModePrompt(Fast | Solo | MasterWorker | Swarm) ⊕ ProfileOverlay(Minimal | Guided) ⊕ FrozenBaseTools`
//! `FinalContext = FrozenPrefix ⊕ DynamicTailInjection(BlackboardDelta | [AUTO-HINT] | [REVIEWER] | /btw Steering)`
//!
//! - Byte-identical `FrozenPrefix` across turns guarantees maximum LLM KV-Cache hits.
//! - All dynamic increments strictly append at the tail and are compacted to stay `< 16K` tokens.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use handler_core::{handler_home_dir, sha256_hex, ExecutionMode};
use serde::{Deserialize, Serialize};

use crate::engine::PromptProfile;

/// Maximum token budget for the compacted State-Delta context window (`v0.8.0`).
pub const MAX_STATE_DELTA_TOKENS: usize = 15_500;

/// KV-Cache stable prompt assembly separating the byte-frozen prefix from dynamic tail deltas.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KvStablePromptAssembly {
    pub profile: PromptProfile,
    pub mode: ExecutionMode,
    pub frozen_prefix: String,
    pub frozen_prefix_sha256: String,
    pub dynamic_tail: String,
    pub estimated_total_tokens: usize,
}

pub const DEFAULT_MINIMAL_OVERLAY: &str = include_str!("../../../prompts/profiles/minimal.md");
pub const DEFAULT_GUIDED_OVERLAY: &str = include_str!("../../../prompts/profiles/guided.md");

/// Returns the user-editable profiles directory (`~/.handler/prompts/profiles/`).
pub fn user_prompt_profiles_dir() -> PathBuf {
    handler_home_dir().join("prompts").join("profiles")
}

/// Returns the editable overlay file path for `profile` under `profiles_dir`.
pub fn profile_overlay_path(profiles_dir: &Path, profile: PromptProfile) -> PathBuf {
    let filename = match profile {
        PromptProfile::Minimal => "minimal.md",
        PromptProfile::Guided => "guided.md",
    };
    profiles_dir.join(filename)
}

/// Ensures both editable overlay files (`minimal.md`, `guided.md`) exist under `profiles_dir`.
pub fn ensure_editable_profile_files(profiles_dir: &Path) -> Result<()> {
    fs::create_dir_all(profiles_dir)?;
    for (profile, default_body) in [
        (PromptProfile::Minimal, DEFAULT_MINIMAL_OVERLAY),
        (PromptProfile::Guided, DEFAULT_GUIDED_OVERLAY),
    ] {
        let p = profile_overlay_path(profiles_dir, profile);
        if !p.is_file() {
            fs::write(&p, default_body)?;
        }
    }
    Ok(())
}

/// Loads the editable overlay text for `profile` from `profiles_dir` (falling back to built-in default).
pub fn load_profile_overlay(profiles_dir: &Path, profile: PromptProfile) -> String {
    let p = profile_overlay_path(profiles_dir, profile);
    if let Ok(raw) = fs::read_to_string(&p) {
        if !raw.trim().is_empty() {
            return raw;
        }
    }
    match profile {
        PromptProfile::Minimal => DEFAULT_MINIMAL_OVERLAY.to_string(),
        PromptProfile::Guided => DEFAULT_GUIDED_OVERLAY.to_string(),
    }
}

/// Saves an edited overlay for `profile` into `profiles_dir` for immediate hot-reload on the next turn.
pub fn save_profile_overlay(
    profiles_dir: &Path,
    profile: PromptProfile,
    content: &str,
) -> Result<PathBuf> {
    fs::create_dir_all(profiles_dir)?;
    let path = profile_overlay_path(profiles_dir, profile);
    let tmp = profiles_dir.join(format!(".profile.{}.tmp", uuid::Uuid::new_v4().simple()));
    fs::write(&tmp, content)?;
    if fs::rename(&tmp, &path).is_err() {
        fs::copy(&tmp, &path)?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(path)
}

/// Returns the canonical mode base prompt section for one of the 4 unchanged execution modes.
pub fn mode_base_prompt(mode: ExecutionMode) -> &'static str {
    match mode {
        ExecutionMode::Fast => {
            "## Mode: Fast\nRespond concisely with direct answers or single-step local verification. Do not spawn subagents."
        }
        ExecutionMode::Solo => {
            "## Mode: Solo\nOperate autonomously in a single focused thread until the objective is verified with artifacts or exhausted."
        }
        ExecutionMode::MasterWorker => {
            "## Mode: MasterWorker\nCoordinate scoped parallel workers for independent sub-surfaces, synthesize verified results, and maintain global state."
        }
        ExecutionMode::Swarm => {
            "## Mode: Swarm\nOrchestrate multi-agent DAG lanes across independent targets with strict boundary isolation and verification gates."
        }
    }
}

/// Orthogonally composes `ModePrompt(mode) ⊕ ProfileOverlay(profile)` without mutating mode semantics.
/// Appending the overlay at the end keeps the mode prefix byte-identical for KV-Cache hits.
pub fn compose_orthogonal_system_prompt(
    mode: ExecutionMode,
    mode_prompt_override: Option<&str>,
    profile: PromptProfile,
    profiles_dir: &Path,
) -> String {
    let base = mode_prompt_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| mode_base_prompt(mode));
    let overlay = load_profile_overlay(profiles_dir, profile);
    format!("{base}\n\n{}\n", overlay.trim())
}

/// Estimates token count conservatively (~3.5 chars per token for mixed Chinese/English technical text).
pub fn estimate_tokens_conservative(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    ((text.chars().count() as f64) / 3.2).ceil() as usize
}

/// Compacts dynamic State-Delta entries (blackboard updates, enricher hints, reviewer hypotheses,
/// `/btw` steering directives) to fit strictly within `max_tokens` while keeping newest & highest-priority items.
pub fn compact_state_delta_context(deltas: &[String], max_tokens: usize) -> String {
    if deltas.is_empty() || max_tokens == 0 {
        return String::new();
    }
    let char_budget = (max_tokens as f64 * 3.0) as usize;
    let mut kept: Vec<String> = Vec::new();
    let mut used = 0usize;

    // Walk newest-first so latest verified state & steering directives always survive.
    for raw in deltas.iter().rev() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let item_len = trimmed.chars().count() + 4;
        if used + item_len > char_budget {
            let remaining = char_budget.saturating_sub(used);
            if remaining > 64 {
                let clipped: String = trimmed.chars().take(remaining.saturating_sub(24)).collect();
                kept.push(format!("{clipped}...[delta_compacted]"));
            }
            break;
        }
        used += item_len;
        kept.push(trimmed.to_string());
    }
    kept.reverse();
    kept.join("\n")
}

/// Assembles a byte-frozen KV-Cache prefix (`ModePrompt ⊕ ProfileOverlay ⊕ FrozenBaseTools`)
/// paired with a strictly tail-injected `< 16K` State-Delta suffix.
pub fn assemble_kv_stable_prompt(
    mode: ExecutionMode,
    mode_prompt_override: Option<&str>,
    profile: PromptProfile,
    profiles_dir: &Path,
    frozen_tool_contract: &str,
    dynamic_deltas: &[String],
) -> KvStablePromptAssembly {
    let sys = compose_orthogonal_system_prompt(mode, mode_prompt_override, profile, profiles_dir);
    let frozen_prefix = if frozen_tool_contract.trim().is_empty() {
        sys
    } else {
        format!("{}\n## Base Tool Contract\n{}\n", sys.trim_end(), frozen_tool_contract.trim())
    };
    let frozen_prefix_sha256 = sha256_hex(frozen_prefix.as_bytes());
    let prefix_tokens = estimate_tokens_conservative(&frozen_prefix);
    let tail_budget = MAX_STATE_DELTA_TOKENS.saturating_sub(prefix_tokens).max(512);
    let dynamic_tail = compact_state_delta_context(dynamic_deltas, tail_budget);
    let estimated_total_tokens = prefix_tokens + estimate_tokens_conservative(&dynamic_tail);

    KvStablePromptAssembly {
        profile,
        mode,
        frozen_prefix,
        frozen_prefix_sha256,
        dynamic_tail,
        estimated_total_tokens,
    }
}
