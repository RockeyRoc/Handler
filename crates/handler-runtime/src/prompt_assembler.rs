//! Single-Stack Claude-Paradigm Prompt Assembler for `handler-runtime` (v0.9.1).
//!
//! Replaces the legacy v0.6.8–v0.9.0 dual-profile (`Minimal` / `Guided`) overlays with
//! the unified 6-layer `handler-prompt` runtime and `SYSTEM_PROMPT_DYNAMIC_BOUNDARY`.

use handler_core::ExecutionMode;
use handler_prompt::{
    build_effective_system_prompt, estimate_tokens, subagent_role_prompt, AssembledSystemPrompt,
    DynamicLayerInput, EffectivePromptRequest, SystemContext, UserContext,
};
use serde::{Deserialize, Serialize};

/// Maximum token budget for the compacted State-Delta tail.
pub const MAX_STATE_DELTA_TOKENS: usize = 15_500;

/// KV-Cache stable prompt assembly backed by `handler-prompt`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KvStablePromptAssembly {
    pub mode: ExecutionMode,
    pub frozen_prefix: String,
    pub frozen_prefix_sha256: String,
    pub dynamic_tail: String,
    pub estimated_total_tokens: usize,
    pub assembled: AssembledSystemPrompt,
}

/// Returns the canonical role prompt contract for each execution mode.
pub fn mode_base_prompt(mode: ExecutionMode) -> &'static str {
    match mode {
        ExecutionMode::Fast => subagent_role_prompt("auto").unwrap_or(
            "## Mode: Fast\nRespond concisely with direct answers or single-step local verification. Do not spawn subagents.",
        ),
        ExecutionMode::Solo => subagent_role_prompt("pentest").unwrap_or(
            "## Mode: Solo\nOperate autonomously in a single focused thread until verified with artifacts or exhausted.",
        ),
        ExecutionMode::MasterWorker => subagent_role_prompt("coordinator").unwrap_or(
            "## Mode: MasterWorker\nCoordinate scoped parallel workers for independent sub-surfaces, synthesize verified results, and maintain global state.",
        ),
        ExecutionMode::Swarm => subagent_role_prompt("mainagent").unwrap_or(
            "## Mode: Swarm\nOrchestrate multi-agent DAG lanes across independent targets with strict boundary isolation and verification gates.",
        ),
    }
}

/// Estimates token count conservatively using `handler-prompt`.
pub fn estimate_tokens_conservative(text: &str) -> usize {
    estimate_tokens(text)
}

/// Compacts dynamic State-Delta entries (blackboard updates, enricher hints, `/btw` steering)
/// to fit strictly within `max_tokens` while keeping newest & highest-priority items.
pub fn compact_state_delta_context(deltas: &[String], max_tokens: usize) -> String {
    if deltas.is_empty() || max_tokens == 0 {
        return String::new();
    }
    let char_budget = (max_tokens as f64 * 3.0) as usize;
    let mut kept: Vec<String> = Vec::new();
    let mut used = 0usize;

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

/// Assembles a byte-frozen KV-Cache prefix separated by `SYSTEM_PROMPT_DYNAMIC_BOUNDARY`
/// from session-dynamic context and tail deltas.
#[allow(clippy::too_many_arguments)]
pub fn assemble_kv_stable_prompt(
    mode: ExecutionMode,
    mode_prompt_override: Option<&str>,
    enabled_tools: &[String],
    dynamic: DynamicLayerInput,
    user_context: UserContext,
    system_context: SystemContext,
    dynamic_deltas: &[String],
    previous_static_sha256: Option<String>,
) -> KvStablePromptAssembly {
    let base = mode_prompt_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| mode_base_prompt(mode).to_string());

    let mut req = EffectivePromptRequest {
        enabled_tools: enabled_tools.to_vec(),
        dynamic,
        user_context,
        system_context,
        previous_static_sha256,
        ..Default::default()
    };

    match mode {
        ExecutionMode::MasterWorker | ExecutionMode::Swarm => {
            req.coordinator_prompt = Some(base);
        }
        ExecutionMode::Fast | ExecutionMode::Solo => {
            req.agent_definition_prompt = Some(base);
        }
    }

    let assembled = build_effective_system_prompt(&req);
    let prefix_tokens = estimate_tokens_conservative(&assembled.static_prefix);
    let tail_budget = MAX_STATE_DELTA_TOKENS.saturating_sub(prefix_tokens).max(512);
    let delta_block = compact_state_delta_context(dynamic_deltas, tail_budget);

    let mut dynamic_tail = assembled.dynamic_tail.clone();
    if !delta_block.trim().is_empty() {
        if !dynamic_tail.is_empty() {
            dynamic_tail.push_str("\n\n");
        }
        dynamic_tail.push_str("## Dynamic State-Delta & Steering Tail\n");
        dynamic_tail.push_str(&delta_block);
    }

    let estimated_total_tokens = prefix_tokens + estimate_tokens_conservative(&dynamic_tail);

    KvStablePromptAssembly {
        mode,
        frozen_prefix: assembled.static_prefix.clone(),
        frozen_prefix_sha256: assembled.static_prefix_sha256.clone(),
        dynamic_tail,
        estimated_total_tokens,
        assembled,
    }
}
