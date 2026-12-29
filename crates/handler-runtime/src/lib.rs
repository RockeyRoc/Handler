//! `handler-runtime` — Unified Codex-Paradigm Single-Core Runtime for Handler v0.8.0.

pub mod code_mode;
pub mod cve_auto_hint;
pub mod engine;
pub mod enrichers;
pub mod lazy_mcp;
pub mod mcp_shield;
pub mod prompt_assembler;
pub mod react;
pub mod side_chat;
pub mod speculative;
pub mod tool_cache;

pub use code_mode::{ensure_h_sdk_materialized, CodeModeEngine, CodeModeResult, EMBEDDED_H_SDK_PY};
pub use cve_auto_hint::{
    global_cve_auto_hint, CveAutoHintHook, DetectedServiceVersion, CVE_HINT_CACHE_TTL_SECS,
    MAX_HINT_LINES,
};
pub use engine::{
    normalize_runtime_tool_name, ApprovalDecision, HandlerRuntime, JevCheckReport, PromptProfile,
    RuntimeCapabilityManifest, RuntimeClientSurface, RuntimeEvent, ThreadSummary, TurnOutcome,
    TurnRequest,
};
pub use enrichers::{
    AgenticPlanCache, AssetHitTracker, AssetUsageRecord, CachedMacroTool, EnrichmentResult,
    ZeroTurnEnricherChain,
};
pub use lazy_mcp::{estimate_schema_tokens, LazyMcpBus, LazyMcpMetrics, SchemaSearchHit};
pub use mcp_shield::{
    is_transient_mcp_error, CircuitState, McpFaultShield, ShieldedMcpOutcome,
    CIRCUIT_BREAKER_THRESHOLD, MAX_TRANSIENT_RETRIES,
};
pub use prompt_assembler::{
    assemble_kv_stable_prompt, compact_state_delta_context, compose_orthogonal_system_prompt,
    ensure_editable_profile_files, estimate_tokens_conservative, load_profile_overlay,
    mode_base_prompt, profile_overlay_path, save_profile_overlay, user_prompt_profiles_dir,
    KvStablePromptAssembly, DEFAULT_GUIDED_OVERLAY, DEFAULT_MINIMAL_OVERLAY,
    MAX_STATE_DELTA_TOKENS,
};
pub use react::{build_core_tool_definitions, resolve_llm_endpoint, ResolvedLlmEndpoint};
pub use side_chat::{
    BlackboardFact, SideChatContextSnapshot, SideChatEngine, SideChatMessage, SteeringDirective,
};
pub use speculative::{
    SpeculativeScheduler, SpeculativeStats, SpeculativeTrigger, SPECULATIVE_SAFE_TOOLS,
    SPECULATIVE_TTL_SECS,
};
pub use tool_cache::{
    canonicalize_json, is_pure_readonly_shell_command, CachedToolResult, ReadOnlyToolCache,
    ToolCacheStats, READ_ONLY_TOOL_ALLOWLIST,
};
