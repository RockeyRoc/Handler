//! Orthogonal 4-Mode × 2-Profile Prompt Assembler (v0.7.1).
//!
//! Computes:
//! `FinalSystemPrompt = ModePrompt(Fast | Solo | MasterWorker | Swarm) ⊕ ProfileOverlay(Minimal | Guided)`
//!
//! - Zero modification to any of the 4 existing execution mode schedulers (`Fast`, `Solo`, `MasterWorker`, `Swarm`).
//! - Editable overlay files live in `~/.handler/prompts/profiles/{minimal,guided}.md` (seeded from repo `prompts/profiles/`),
//!   appended at the tail of the mode prompt to preserve KV-Cache prefix stability.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use handler_core::{handler_home_dir, ExecutionMode};

use crate::engine::PromptProfile;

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
