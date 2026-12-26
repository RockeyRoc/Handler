pub mod anthropic_bridge;
pub mod client;
pub mod egress_proxy;
pub mod error;
pub mod masking;
pub mod responses_bridge;
pub mod router;
pub mod secrets;
pub mod server;
pub mod worker_launcher;

pub use anthropic_bridge::{
    anthropic_request_to_openai, handle_anthropic_messages, openai_response_to_anthropic,
};
pub use client::GatewayLlmClient;
pub use egress_proxy::{
    CapturedTrafficExchange, CompatPathAuditEntry, EgressProxyStatus, EgressScopeRule,
    ReplayPatch, TrafficReplayDiff, UnifiedEgressProxy, DEFAULT_EGRESS_PROXY_PORT,
    SCOPE_BLOCKED_HEADER,
};
pub use worker_launcher::{
    build_isolated_env_map, build_isolated_worker_command, check_worker_launch_ceiling,
    kill_process_tree, materialize_armory_projection, resolve_external_cli_auth_badge,
    ArmoryProjectionBundle, IsolatedWorkerEnvSpec, STRIPPED_ENV_PREFIXES,
};
pub use error::{GatewayError, GatewayResult};
pub use masking::{MaskingConfig, MaskingSession, PrivacyMasker};
pub use responses_bridge::{
    chat_response_to_responses, chat_response_to_responses_with_telemetry, extract_usage_metrics,
    format_responses_sse, responses_request_to_chat, responses_request_to_chat_checked,
    ResponsesStreamTelemetry, ResponsesTranslationReport,
};
pub use router::{GatewayRouter, GroupTelemetry, MemberRuntimeState, MemberTelemetry};
pub use secrets::{
    build_secret_store, resolve_secret_ref, EnvSecretStore, MemorySecretStore, OsKeyringStore,
    SecretStore,
};
pub use server::{
    bind_gateway_with_probe, build_router, probe_gateway_port, serve, serve_on,
    ActiveUpstreamTarget, BoundGateway, GatewayChatResult, GatewayState, McpRouterDelegate,
    PortProbeResult,
};
