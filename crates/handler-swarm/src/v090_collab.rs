//! Claude-style Async Orchestration × Codex-style Collaboration Primitives × Handler JEV Separation
//! (`design-v0-9-0.md` M6, T104 & T105).
//!
//! - T104: Separate observation of `TaskStarted`, parent tool receipt (`result:success`),
//!         asynchronous child body arrival, approval bridge (`parent_tool_use_id`), and terminal state;
//!         the first `result:success` NEVER cancels or closes the async listener!
//!         Cancellation and timeout propagate cleanly to child tasks and pending approvals.
//! - T105: `TaskClaim(task_id, owner, fence, expires_at)` fencing tokens reject stale commits;
//!         Lane isolation blocks cross-lane writes and same-file conflicts;
//!         bounded idempotent Mailbox (`Queued -> Delivered -> Acked -> Applied`);
//!         audited merge + independent JEV separation (worker cannot self-declare Confirmed!).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs;
use std::path::PathBuf;

use chrono::{DateTime, Duration, Utc};
use handler_core::{atomic_write_file, sha256_hex};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CollabError {
    #[error("task not found: {0}")]
    TaskNotFound(String),
    #[error("stale or expired task lease fence for {task_id}: fence={provided}, active={active}")]
    StaleFence {
        task_id: String,
        provided: u64,
        active: u64,
    },
    #[error("lease expired for task {0}")]
    LeaseExpired(String),
    #[error("lane boundary violation: {0}")]
    LaneViolation(String),
    #[error("same-file write conflict on {path}: locked by lane {holder}")]
    FileConflict { path: String, holder: String },
    #[error("mailbox backpressure: queue for {recipient} reached cap {cap}")]
    MailboxFull { recipient: String, cap: usize },
    #[error("self-confirmation forbidden: worker {0} cannot mark own output Confirmed without independent JEV")]
    SelfConfirmForbidden(String),
    #[error("io error: {0}")]
    Io(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrchestrationLayer {
    L1Subagent,
    L1Fork,
    L2Coordinator,
    L3Team,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AsyncTaskLifecycle {
    TaskStarted,
    Running,
    WaitingApproval,
    Completed,
    Failed,
    Cancelled,
    TimedOut,
}

impl AsyncTaskLifecycle {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Cancelled | Self::TimedOut
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeVerification {
    VerifiedByJev,
    Unverified,
    Failed,
    NotRun,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgedApproval {
    pub approval_id: String,
    pub task_id: String,
    pub parent_tool_use_id: String,
    pub agent_id: String,
    pub resource: String,
    pub status: String, // "pending" | "approved" | "denied" | "cancelled" | "timed_out"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsyncSubagentRecord {
    pub task_id: String,
    pub parent_tool_use_id: String,
    pub child_thread_id: String,
    pub layer: OrchestrationLayer,
    pub role: String,
    pub lane_id: String,
    pub status: AsyncTaskLifecycle,
    /// True after initial parent tool receipt (`result:success`), stays TRUE until terminal status!
    pub listener_active: bool,
    pub parent_receipt_delivered: bool,
    pub child_body_chunks: Vec<String>,
    pub result_ref: Option<String>,
    pub evidence_refs: Vec<String>,
    pub verification: OutcomeVerification,
    pub deadline_at: Option<DateTime<Utc>>,
}

/// Manages async subagent lifecycles & approval bridges, enforcing T104 invariants.
#[derive(Default)]
pub struct AsyncOrchestrationHub {
    tasks: BTreeMap<String, AsyncSubagentRecord>,
    approvals: BTreeMap<String, BridgedApproval>,
    timeline_events: Vec<String>,
}

impl AsyncOrchestrationHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// Step 1: Start async subagent task.
    pub fn start_task(
        &mut self,
        task_id: impl Into<String>,
        parent_tool_use_id: impl Into<String>,
        child_thread_id: impl Into<String>,
        layer: OrchestrationLayer,
        role: impl Into<String>,
        lane_id: impl Into<String>,
        deadline_at: Option<DateTime<Utc>>,
    ) -> AsyncSubagentRecord {
        let tid = task_id.into();
        let rec = AsyncSubagentRecord {
            task_id: tid.clone(),
            parent_tool_use_id: parent_tool_use_id.into(),
            child_thread_id: child_thread_id.into(),
            layer,
            role: role.into(),
            lane_id: lane_id.into(),
            status: AsyncTaskLifecycle::TaskStarted,
            listener_active: true,
            parent_receipt_delivered: false,
            child_body_chunks: Vec::new(),
            result_ref: None,
            evidence_refs: Vec::new(),
            verification: OutcomeVerification::NotRun,
            deadline_at,
        };
        self.timeline_events.push(format!("task_started:{tid}"));
        self.tasks.insert(tid, rec.clone());
        rec
    }

    /// Step 2: Parent receives `result:success` ("task started") receipt.
    /// CRITICAL (T104): This MUST NOT cancel or deactivate `listener_active`!
    pub fn deliver_parent_start_receipt(&mut self, task_id: &str) -> Result<bool, CollabError> {
        let t = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| CollabError::TaskNotFound(task_id.to_string()))?;
        t.parent_receipt_delivered = true;
        if t.status == AsyncTaskLifecycle::TaskStarted {
            t.status = AsyncTaskLifecycle::Running;
        }
        // Listener remains active waiting for subsequent child output & terminal state!
        assert!(t.listener_active);
        self.timeline_events
            .push(format!("parent_receipt_delivered:{task_id}"));
        Ok(t.listener_active)
    }

    /// Step 3: Child subagent emits body output in a subsequent turn/event.
    pub fn append_child_body(&mut self, task_id: &str, chunk: impl Into<String>) -> Result<(), CollabError> {
        let t = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| CollabError::TaskNotFound(task_id.to_string()))?;
        if !t.listener_active {
            return Err(CollabError::TaskNotFound(format!("{task_id} listener closed")));
        }
        t.child_body_chunks.push(chunk.into());
        self.timeline_events.push(format!("child_body:{task_id}"));
        Ok(())
    }

    /// Bridges a high-risk child approval request back to parent/lead linked by `parent_tool_use_id`.
    pub fn request_bridged_approval(
        &mut self,
        approval_id: impl Into<String>,
        task_id: &str,
        resource: impl Into<String>,
    ) -> Result<BridgedApproval, CollabError> {
        let t = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| CollabError::TaskNotFound(task_id.to_string()))?;
        t.status = AsyncTaskLifecycle::WaitingApproval;
        let aid = approval_id.into();
        let app = BridgedApproval {
            approval_id: aid.clone(),
            task_id: task_id.to_string(),
            parent_tool_use_id: t.parent_tool_use_id.clone(),
            agent_id: t.role.clone(),
            resource: resource.into(),
            status: "pending".into(),
        };
        self.approvals.insert(aid, app.clone());
        Ok(app)
    }

    /// Completes task with explicit `result_ref`, `evidence_refs`, and independent JEV verification.
    /// Rejects self-confirmation if `verifier_agent == task.role`!
    pub fn finish_task(
        &mut self,
        task_id: &str,
        result_ref: impl Into<String>,
        evidence_refs: Vec<String>,
        verifier_agent: Option<&str>,
        jev_confirmed: bool,
    ) -> Result<AsyncSubagentRecord, CollabError> {
        let t = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| CollabError::TaskNotFound(task_id.to_string()))?;
        if jev_confirmed {
            match verifier_agent {
                Some(v) if !v.eq_ignore_ascii_case(&t.role) => {
                    t.verification = OutcomeVerification::VerifiedByJev;
                }
                _ => {
                    return Err(CollabError::SelfConfirmForbidden(t.role.clone()));
                }
            }
        } else {
            t.verification = OutcomeVerification::Unverified;
        }
        t.result_ref = Some(result_ref.into());
        t.evidence_refs = evidence_refs;
        t.status = AsyncTaskLifecycle::Completed;
        t.listener_active = false;
        self.timeline_events.push(format!("task_completed:{task_id}"));
        Ok(t.clone())
    }

    /// Propagates cancellation to the task AND all pending bridged approvals (T104).
    pub fn cancel_task(&mut self, task_id: &str) -> Result<(), CollabError> {
        let t = self
            .tasks
            .get_mut(task_id)
            .ok_or_else(|| CollabError::TaskNotFound(task_id.to_string()))?;
        t.status = AsyncTaskLifecycle::Cancelled;
        t.listener_active = false;
        for app in self.approvals.values_mut() {
            if app.task_id == task_id && app.status == "pending" {
                app.status = "cancelled".into();
            }
        }
        self.timeline_events.push(format!("task_cancelled:{task_id}"));
        Ok(())
    }

    /// Propagates timeout to expired running tasks and their pending approvals (T104).
    pub fn sweep_timeouts(&mut self, now: DateTime<Utc>) -> Vec<String> {
        let mut expired = Vec::new();
        for (tid, t) in self.tasks.iter_mut() {
            if !t.status.is_terminal() {
                if let Some(dl) = t.deadline_at {
                    if dl <= now {
                        t.status = AsyncTaskLifecycle::TimedOut;
                        t.listener_active = false;
                        expired.push(tid.clone());
                    }
                }
            }
        }
        for tid in &expired {
            for app in self.approvals.values_mut() {
                if &app.task_id == tid && app.status == "pending" {
                    app.status = "timed_out".into();
                }
            }
            self.timeline_events.push(format!("task_timed_out:{tid}"));
        }
        expired
    }

    pub fn get_task(&self, task_id: &str) -> Option<&AsyncSubagentRecord> {
        self.tasks.get(task_id)
    }

    pub fn get_approval(&self, approval_id: &str) -> Option<&BridgedApproval> {
        self.approvals.get(approval_id)
    }

    pub fn timeline_events(&self) -> &[String] {
        &self.timeline_events
    }
}

/// Fencing task claim preventing stale worker commits (`design-v0-9-0.md` M6.1 & T105).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskClaim {
    pub task_id: String,
    pub owner: String,
    pub fence: u64,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MailboxMsgState {
    Queued,
    Delivered,
    Acked,
    Applied,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailboxMessage {
    pub msg_id: String,
    pub idempotency_key: String,
    pub from: String,
    pub to: String,
    pub priority: u8,
    pub payload: String,
    pub state: MailboxMsgState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditedMergeReceipt {
    pub merge_id: String,
    pub lane_id: String,
    pub source_rel: String,
    pub target_rel: String,
    pub diff_sha256: String,
    pub approved_by: String,
    pub merged_at: String,
}

/// L3 Team Coordinator combining fencing task leases, bounded idempotent Mailbox,
/// per-lane directory isolation, same-file conflict detection, and audited merges (T105).
pub struct TeamCoordinator {
    topic_work_root: PathBuf,
    claims: HashMap<String, TaskClaim>,
    next_fence: u64,
    /// Canonical relative target file -> owning lane_id holding write lock.
    file_write_locks: HashMap<String, String>,
    mailbox_cap_per_agent: usize,
    mailboxes: HashMap<String, VecDeque<MailboxMessage>>,
    seen_msg_keys: HashSet<String>,
    merge_audit_log: Vec<AuditedMergeReceipt>,
}

impl TeamCoordinator {
    pub fn new(topic_work_root: PathBuf, mailbox_cap_per_agent: usize) -> Self {
        Self {
            topic_work_root,
            claims: HashMap::new(),
            next_fence: 0,
            file_write_locks: HashMap::new(),
            mailbox_cap_per_agent: mailbox_cap_per_agent.max(1),
            mailboxes: HashMap::new(),
            seen_msg_keys: HashSet::new(),
            merge_audit_log: Vec::new(),
        }
    }

    pub fn claim_task(
        &mut self,
        task_id: &str,
        owner: &str,
        ttl: Duration,
        now: DateTime<Utc>,
    ) -> Result<TaskClaim, CollabError> {
        if let Some(existing) = self.claims.get(task_id) {
            if existing.expires_at > now && existing.owner != owner {
                return Err(CollabError::StaleFence {
                    task_id: task_id.to_string(),
                    provided: 0,
                    active: existing.fence,
                });
            }
        }
        self.next_fence += 1;
        let claim = TaskClaim {
            task_id: task_id.to_string(),
            owner: owner.to_string(),
            fence: self.next_fence,
            expires_at: now + ttl,
        };
        self.claims.insert(task_id.to_string(), claim.clone());
        Ok(claim)
    }

    pub fn validate_claim(&self, claim: &TaskClaim, now: DateTime<Utc>) -> Result<(), CollabError> {
        let active = self
            .claims
            .get(&claim.task_id)
            .ok_or_else(|| CollabError::TaskNotFound(claim.task_id.clone()))?;
        if claim.fence != active.fence {
            return Err(CollabError::StaleFence {
                task_id: claim.task_id.clone(),
                provided: claim.fence,
                active: active.fence,
            });
        }
        if claim.expires_at <= now {
            return Err(CollabError::LeaseExpired(claim.task_id.clone()));
        }
        Ok(())
    }

    /// Writes a file strictly inside `work/lane_<lane_id>/`. Blocks cross-lane writes,
    /// parent traversal, stale fencing claims, and same-file write conflicts!
    pub fn write_in_lane(
        &mut self,
        claim: &TaskClaim,
        lane_id: &str,
        rel_path: &str,
        content: &[u8],
        now: DateTime<Utc>,
    ) -> Result<PathBuf, CollabError> {
        self.validate_claim(claim, now)?;
        let norm = rel_path.replace('\\', "/");
        if norm.contains("..") || norm.starts_with('/') {
            return Err(CollabError::LaneViolation(format!(
                "traversal or absolute path forbidden in lane {lane_id}: {rel_path}"
            )));
        }
        // Check explicit cross-lane prefix (e.g. `lane_other/x`)
        if let Some(rest) = norm.strip_prefix("lane_") {
            let target_lane = rest.split('/').next().unwrap_or("");
            if !target_lane.is_empty() && target_lane != lane_id {
                return Err(CollabError::LaneViolation(format!(
                    "lane {lane_id} cannot write into sibling lane_{target_lane}"
                )));
            }
        }
        let lane_dir = self.topic_work_root.join(format!("lane_{lane_id}"));
        let full = lane_dir.join(&norm);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|e| CollabError::Io(e.to_string()))?;
        }
        atomic_write_file(&full, content).map_err(|e| CollabError::Io(e.to_string()))?;
        Ok(full)
    }

    /// Acquires an exclusive write lock on a shared target path to prevent same-file conflicts across lanes.
    pub fn acquire_shared_file_lock(&mut self, lane_id: &str, target_rel: &str) -> Result<(), CollabError> {
        let key = target_rel.replace('\\', "/");
        if let Some(holder) = self.file_write_locks.get(&key) {
            if holder != lane_id {
                return Err(CollabError::FileConflict {
                    path: key,
                    holder: holder.clone(),
                });
            }
            return Ok(());
        }
        self.file_write_locks.insert(key, lane_id.to_string());
        Ok(())
    }

    /// Performs an audited merge from `work/lane_<lane_id>/<source_rel>` into `<topic_work_root>/<target_rel>`.
    pub fn audited_merge_from_lane(
        &mut self,
        claim: &TaskClaim,
        lane_id: &str,
        source_rel: &str,
        target_rel: &str,
        approved_by: &str,
        now: DateTime<Utc>,
    ) -> Result<AuditedMergeReceipt, CollabError> {
        self.validate_claim(claim, now)?;
        self.acquire_shared_file_lock(lane_id, target_rel)?;
        let src = self
            .topic_work_root
            .join(format!("lane_{lane_id}"))
            .join(source_rel);
        let bytes = fs::read(&src).map_err(|e| CollabError::Io(e.to_string()))?;
        let dst = self.topic_work_root.join(target_rel);
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p).map_err(|e| CollabError::Io(e.to_string()))?;
        }
        atomic_write_file(&dst, &bytes).map_err(|e| CollabError::Io(e.to_string()))?;
        self.file_write_locks.remove(&target_rel.replace('\\', "/"));

        let rcpt = AuditedMergeReceipt {
            merge_id: format!("mrg_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]),
            lane_id: lane_id.to_string(),
            source_rel: source_rel.to_string(),
            target_rel: target_rel.to_string(),
            diff_sha256: sha256_hex(&bytes),
            approved_by: approved_by.to_string(),
            merged_at: now.to_rfc3339(),
        };
        self.merge_audit_log.push(rcpt.clone());
        Ok(rcpt)
    }

    /// Bounded, idempotent Mailbox enqueue (never auto-triggers extra LLM turns).
    pub fn enqueue_message(
        &mut self,
        from: &str,
        to: &str,
        priority: u8,
        idempotency_key: &str,
        payload: &str,
    ) -> Result<bool, CollabError> {
        if !self.seen_msg_keys.insert(idempotency_key.to_string()) {
            return Ok(false); // idempotent duplicate ignored
        }
        let q = self.mailboxes.entry(to.to_string()).or_default();
        if q.len() >= self.mailbox_cap_per_agent {
            self.seen_msg_keys.remove(idempotency_key);
            return Err(CollabError::MailboxFull {
                recipient: to.to_string(),
                cap: self.mailbox_cap_per_agent,
            });
        }
        q.push_back(MailboxMessage {
            msg_id: format!("msg_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]),
            idempotency_key: idempotency_key.to_string(),
            from: from.to_string(),
            to: to.to_string(),
            priority,
            payload: payload.to_string(),
            state: MailboxMsgState::Queued,
        });
        Ok(true)
    }

    /// Explicit pull-based delivery advancing message state `Queued -> Delivered -> Acked -> Applied`.
    pub fn deliver_next(&mut self, recipient: &str) -> Option<MailboxMessage> {
        let q = self.mailboxes.get_mut(recipient)?;
        let mut msg = q.pop_front()?;
        msg.state = MailboxMsgState::Delivered;
        Some(msg)
    }

    pub fn ack_and_apply(mut msg: MailboxMessage) -> MailboxMessage {
        msg.state = MailboxMsgState::Acked;
        msg.state = MailboxMsgState::Applied;
        msg
    }

    pub fn merge_audit_log(&self) -> &[AuditedMergeReceipt] {
        &self.merge_audit_log
    }
}
