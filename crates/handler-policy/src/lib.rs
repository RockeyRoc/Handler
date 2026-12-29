//! `handler-policy` — Scoped Permission State Machine, Immutable Safety Invariants,
//! Anti-Race Approval Matching, and Full-Lifecycle Hook Runtime (`design-v0-9-0.md` M4, T97/T98/T112/T115).

pub mod hooks;
pub mod permissions;

pub use hooks::{
    ExternalCommandHook, HookDecision, HookDispatchOutcome, HookEvent, HookInvocationRecord,
    HookInvocationStatus, HookPayload, HookRegistry, HookResult, TypedHook,
};
pub use permissions::{
    ApprovalChannelState, ApprovalDecision, ApprovalKind, ApprovalRecord, AuthorizationScope,
    ImmutableSafetyCheck, PermissionCeiling, PermissionMode, PermissionSnapshot, PolicyAction,
    PolicyDecision, PolicyDecisionKind, PolicyEngine, PolicyEvaluationInput, RuleEffect,
    ScopedRule,
};
