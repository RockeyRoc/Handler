pub mod client;
pub mod error;
pub mod json_extract;
pub mod planner;
pub mod preflight;
pub mod prompt;
pub mod types;

pub use client::{LlmClient, OpenAiCompatClient};
pub use error::{LlmError, LlmResult};
pub use json_extract::{
    extract_json_str, parse_json_lenient, parse_micro_task_plan, repair_invalid_json_escapes,
    split_think_and_content, strip_think_blocks, SeparatedThinkOutput,
};
pub use planner::{execute_fast_completion, PlannedGraphResult, Planner};
pub use preflight::{
    check_single_endpoint, run_preflight_checks, EndpointPreflightResult, PreflightEndpoint,
    PreflightReport,
};
pub use prompt::{
    estimate_messages_tokens, estimate_tokens, truncate_to_token_budget, AssembledPrompt,
    PromptAssembler, PromptRole,
};
pub use types::{
    ChatChoice, ChatCompletionRequest, ChatCompletionResponse, ChatMessage, ChatRole,
    ChoiceMessage, ContextTier, MicroTask, MicroTaskPlan, PlannerMemoryHint, ProbeKind,
    ResponseFormat, UsageStats,
};
