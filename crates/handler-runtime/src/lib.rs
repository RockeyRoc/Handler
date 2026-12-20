//! `handler-runtime` — Unified Codex-Paradigm Single-Core Runtime for Handler v0.7.0.

pub mod engine;
pub mod lazy_mcp;
pub mod react;
pub mod tool_cache;

pub use engine::{
    ApprovalDecision, HandlerRuntime, JevCheckReport, PromptProfile, RuntimeCapabilityManifest,
    RuntimeClientSurface, RuntimeEvent, ThreadSummary, TurnOutcome, TurnRequest,
};
pub use lazy_mcp::{estimate_schema_tokens, LazyMcpBus, LazyMcpMetrics, SchemaSearchHit};
pub use react::{build_core_tool_definitions, resolve_llm_endpoint, ResolvedLlmEndpoint};
pub use tool_cache::{
    canonicalize_json, is_pure_readonly_shell_command, CachedToolResult, ReadOnlyToolCache,
    ToolCacheStats, READ_ONLY_TOOL_ALLOWLIST,
};
