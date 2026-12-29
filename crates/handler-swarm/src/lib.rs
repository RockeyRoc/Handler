pub mod adapter;
pub mod cluster_control;
pub mod contest_scheduler;
pub mod ctf_pipeline;
pub mod error;
pub mod orchestrator;
pub mod pty_channel;
pub mod scheduler;
pub mod types;
pub mod v090_collab;
pub mod watchdog;
pub mod wsl_tmux_channel;

pub use adapter::{
    build_adapters_from_config, parse_sapper_envelope, unified_gateway_env, AdapterExecContext,
    AgentAdapter, CyberStrikeAdapter, NativeStrataAdapter, PtyCliAdapter,
};
pub use cluster_control::{
    ChallengeBlackboardState, ClusterControlPlane, ExecutorOrigin, GroupBudgetLedger,
    ModeExecutorPolicy, RemoteRunnerKind, RemoteRunnerNode, RemoteRunnerStatus,
    ReviewerInvocation, RunnerRegistrationToken, SapperBlackboardRelay, StagnationTracker,
    StallReviewerDispatcher, ZeroTrustRunnerPool, MAX_RUNNER_TOKEN_TTL_SECS,
};
pub use contest_scheduler::{
    ChallengeParadigm, ContainerHealthAction, ContestScheduler, EntropyCheckAction,
    InstanceIdentity, ScheduledChallenge, ScheduledTaskState, SlotReleaseAction,
    DEFAULT_REBUILD_ERROR_THRESHOLD, DEFAULT_WEB_STALL_THRESHOLD, MAX_LOCAL_BRUTE_TIMEOUT_SECS,
    PHASE_LOCK_THRESHOLD_SECS,
};
pub use ctf_pipeline::{
    compose_ctf_writeup, export_to_kb_ctf_archive, run_parallel_solvers, run_triage,
    CtfChallengeDir, CtfChallengeStatus, CtfPipelineBudget, CtfPipelineOutcome, CtfTriageCard,
    ElfProtectionSummary, FlagArbitrationResult, FlagClaim, JevFlagArbitrator,
    SolverBranchOutcome, SolverExecutor, SolverFuture, SolverHypothesis, StallCheckOutcome,
    StallCircuitBreaker, TriagedAttachment,
};
pub use error::{SwarmError, SwarmResult};
pub use orchestrator::{
    default_active_subagent_cap, normalize_target_origin, replay_canonical_events,
    AgentInboxMessage, AgentSessionState, AgentTurn, AgentTurnContext, AgentTurnExecutor,
    AgentTurnFuture, AgentTurnResult, CanonicalOrchestratorEvent, CliEventSink,
    ManagedAgentSnapshot, OrchestratorEventSink, RecordingEventSink, SpawnAgentRequest,
    TargetBackpressureController, TargetBackpressureSnapshot, TargetHealthState,
    UnifiedSwarmOrchestrator, WaitMode,
};
pub use pty_channel::{run_host_pty, PtyCommandSpec, PtyExecutionResult};
pub use scheduler::{
    MasterWorkerConfig, SwarmRunReport, SwarmScheduler, SwarmSchedulerConfig, SwarmTaskReport,
    VisitedSurfaceCache,
};
pub use types::{
    detect_rate_limit_signal, now_epoch_ms, strip_ansi, AgentTaskOutcome, CliAgentKind, ExecEnv,
    HandoffSummary, StepStreamItem, SwarmEvent, SwarmTask, TaskStreamEvent, VisitedSurfaceKey,
    WorkerHeartbeat, WorkerLifecycleState, WorkerOutputChunk, BUILTIN_SPECIALIST_IDS,
};
pub use v090_collab::{
    AsyncOrchestrationHub, AsyncSubagentRecord, AsyncTaskLifecycle, AuditedMergeReceipt,
    BridgedApproval, CollabError, MailboxMessage, MailboxMsgState, OrchestrationLayer,
    OutcomeVerification, TaskClaim, TeamCoordinator,
};
pub use watchdog::{SupervisionReport, WatchdogConfig, ZeroStrategyWatchdog};
pub use wsl_tmux_channel::{run_wsl_tmux, WslTmuxCommandSpec, WslTmuxExecutionResult};
