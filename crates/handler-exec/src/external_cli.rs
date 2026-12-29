//! Managed External CLI Runner enforcing workspace, egress gateway, env allowlist,
//! timeout, and honest isolation degradation (`design-v0-9-0.md` M6 & T106).

use std::path::PathBuf;

use chrono::Utc;
use handler_core::sha256_hex;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::{
    validate_plan_boundaries, ExecOutcomeKind, ExecutionPlan, IsolationBackend, IsolationLevel,
    NetworkRequest, SandboxRequest, TopicBoundary, TopicJailExecutor,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalCliRequest {
    pub call_id: String,
    pub cli_name: String,
    pub argv: Vec<String>,
    pub workspace_root: PathBuf,
    pub topic_id: String,
    pub allowed_egress_hosts: Vec<String>,
    pub allow_egress: bool,
    pub require_hard_isolation: bool,
    pub allow_unisolated_fallback: bool,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalCliAuditReceipt {
    pub call_id: String,
    pub cli_name: String,
    pub launch_argv: Vec<String>,
    pub backend: IsolationBackend,
    pub isolation_level: IsolationLevel,
    /// Explicitly true when execution ran without OS sandbox (NEVER disguised as isolated!).
    pub degraded_unisolated: bool,
    pub outcome: ExecOutcomeKind,
    pub exit_code: Option<i32>,
    /// Process exit 0 alone NEVER proves external side effects were verified!
    pub external_side_effects_verified: bool,
    pub raw_output_hash: String,
    pub denial_reason: Option<String>,
    pub process_spawned: bool,
    pub timestamp: String,
}

pub struct ManagedExternalCliRunner {
    executor: TopicJailExecutor,
}

impl Default for ManagedExternalCliRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl ManagedExternalCliRunner {
    pub fn new() -> Self {
        Self {
            executor: TopicJailExecutor::new(),
        }
    }

    pub async fn run(
        &self,
        req: &ExternalCliRequest,
        snapshot: handler_policy::PermissionSnapshot,
        cancel: &CancellationToken,
    ) -> ExternalCliAuditReceipt {
        let topic_dir = req
            .workspace_root
            .join("challenges")
            .join("external")
            .join(&req.topic_id);
        let boundary = TopicBoundary {
            workspace_root: req.workspace_root.clone(),
            topic_id: req.topic_id.clone(),
            attachments_ro_dir: topic_dir.join("attachments"),
            writable_dir: topic_dir.join("work"),
            lane_id: Some(format!("ext_{}", req.cli_name)),
        };
        let digest = ExecutionPlan::compute_digest(&req.argv, &boundary, snapshot.policy_revision);
        let plan = ExecutionPlan {
            call_id: req.call_id.clone(),
            attempt_id: format!("{}:att_1", req.call_id),
            argv: req.argv.clone(),
            canonical_args_digest: digest,
            workspace_id: snapshot.workspace_id.clone(),
            policy_revision: snapshot.policy_revision,
            permission_snapshot: snapshot,
            sandbox: SandboxRequest {
                require_hard_isolation: req.require_hard_isolation,
                allow_unisolated_fallback: req.allow_unisolated_fallback,
                topic_boundary: boundary,
            },
            network: NetworkRequest {
                allow_egress: req.allow_egress,
                allowed_targets: req.allowed_egress_hosts.clone(),
                requested_urls: Vec::new(),
            },
            timeout_ms: req.timeout_ms,
        };

        // Pre-validate boundaries before launching external CLI
        if let Err((kind, reason, _)) = validate_plan_boundaries(&plan) {
            return ExternalCliAuditReceipt {
                call_id: req.call_id.clone(),
                cli_name: req.cli_name.clone(),
                launch_argv: req.argv.clone(),
                backend: self.executor.readiness().backend,
                isolation_level: self.executor.readiness().isolation_level,
                degraded_unisolated: self.executor.readiness().isolation_level == IsolationLevel::Unisolated,
                outcome: kind,
                exit_code: None,
                external_side_effects_verified: false,
                raw_output_hash: sha256_hex(reason.as_bytes()),
                denial_reason: Some(reason),
                process_spawned: false,
                timestamp: Utc::now().to_rfc3339(),
            };
        }

        let ev = self.executor.execute(&plan, cancel).await;
        ExternalCliAuditReceipt {
            call_id: req.call_id.clone(),
            cli_name: req.cli_name.clone(),
            launch_argv: req.argv.clone(),
            backend: ev.executor_backend,
            isolation_level: ev.isolation_level,
            degraded_unisolated: ev.isolation_level == IsolationLevel::Unisolated,
            outcome: ev.outcome,
            exit_code: ev.exit_code,
            // Process exit 0 does NOT verify external side effects!
            external_side_effects_verified: false,
            raw_output_hash: ev.raw_output_hash,
            denial_reason: ev.denial_reason,
            process_spawned: ev.process_spawned,
            timestamp: ev.timestamp,
        }
    }
}
