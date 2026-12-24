//! `handler-runtime` — Unified Codex-Paradigm Single-Core Runtime for Handler v0.7.1.

pub mod cve_auto_hint;
pub mod engine;
pub mod lazy_mcp;
pub mod prompt_assembler;
pub mod react;
pub mod tool_cache;

pub use cve_auto_hint::{
    global_cve_auto_hint, CveAutoHintHook, DetectedServiceVersion, CVE_HINT_CACHE_TTL_SECS,
    MAX_HINT_LINES,
};
pub use engine::{
    normalize_runtime_tool_name, ApprovalDecision, HandlerRuntime, JevCheckReport, PromptProfile,
    RuntimeCapabilityManifest, RuntimeClientSurface, RuntimeEvent, ThreadSummary, TurnOutcome,
    TurnRequest,
};
pub use lazy_mcp::{estimate_schema_tokens, LazyMcpBus, LazyMcpMetrics, SchemaSearchHit};
pub use prompt_assembler::{
    compose_orthogonal_system_prompt, ensure_editable_profile_files, load_profile_overlay,
    mode_base_prompt, profile_overlay_path, save_profile_overlay, user_prompt_profiles_dir,
    DEFAULT_GUIDED_OVERLAY, DEFAULT_MINIMAL_OVERLAY,
};
pub use react::{build_core_tool_definitions, resolve_llm_endpoint, ResolvedLlmEndpoint};
pub use tool_cache::{
    canonicalize_json, is_pure_readonly_shell_command, CachedToolResult, ReadOnlyToolCache,
    ToolCacheStats, READ_ONLY_TOOL_ALLOWLIST,
};
