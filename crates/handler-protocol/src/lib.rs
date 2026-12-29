//! `handler-protocol` — Single Authoritative Rust Schema, Codex-Aligned RPC Method Mapping,
//! Turn/Item/Approval/AsyncTask/Evidence Envelopes, and Thread Write-Lease Manager
//! (`design-v0-9-0.md` §2.1, M1, T103 & T113).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use handler_exec::IsolationLevel;
use handler_policy::{ApprovalDecision, ApprovalKind, PermissionCeiling};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

pub const PROTOCOL_VERSION: &str = "0.9.0";

/// Canonical RPC method names (preserving Codex's actual `thread/compact/start` method name).
pub mod methods {
    pub const THREAD_START: &str = "thread/start";
    pub const THREAD_RESUME: &str = "thread/resume";
    pub const THREAD_FORK: &str = "thread/fork";
    pub const THREAD_ARCHIVE: &str = "thread/archive";
    pub const THREAD_COMPACT_START: &str = "thread/compact/start";
    pub const TURN_START: &str = "turn/start";
    pub const TURN_STEER: &str = "turn/steer";
    pub const TURN_INTERRUPT: &str = "turn/interrupt";
    pub const APPROVAL_COMMAND: &str = "item/commandExecution/requestApproval";
    pub const APPROVAL_FILE_CHANGE: &str = "item/fileChange/requestApproval";
    pub const APPROVAL_PERMISSIONS: &str = "item/permissions/requestApproval";
    pub const TOOL_USER_INPUT: &str = "item/tool/requestUserInput";
}

/// Maps legacy/draft RPC method aliases to canonical v0.9.0 method names.
pub fn normalize_rpc_method(raw: &str) -> &str {
    match raw.trim() {
        "thread/compact" => methods::THREAD_COMPACT_START,
        "thread/create" => methods::THREAD_START,
        "turn/submit" => methods::TURN_START,
        "turn/cancel" => methods::TURN_INTERRUPT,
        other => other,
    }
}

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("thread not found: {0}")]
    ThreadNotFound(String),
    #[error("turn not found: {0}")]
    TurnNotFound(String),
    #[error("steer rejected: expected_turn_id={expected} does not match active turn {actual:?}")]
    SteerTurnMismatch {
        expected: String,
        actual: Option<String>,
    },
    #[error("thread write lease already held by runtime `{holder}` (dual-track concurrent write forbidden)")]
    WriteLeaseConflict { holder: String },
    #[error("invalid transition: {0}")]
    InvalidTransition(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnStatus {
    InProgress,
    Completed,
    Interrupted,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AsyncTaskStatus {
    Started,
    Running,
    WaitingApproval,
    Completed,
    Failed,
    Cancelled,
}

impl AsyncTaskStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationBadge {
    Verified,
    Unverified,
    Failed,
    NotRun,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadRecord {
    pub thread_id: String,
    pub project_id: String,
    pub topic_id: Option<String>,
    pub workspace_id: String,
    pub policy_revision: u64,
    pub permission_ceiling: PermissionCeiling,
    pub parent_thread_id: Option<String>,
    pub forked_from_turn_id: Option<String>,
    /// Explicitly records that session fork does NOT isolate workspace files!
    pub workspace_isolated: bool,
    pub prompt_snapshot_pinned: bool,
    pub prompt_snapshot_sha256: Option<String>,
    pub tool_catalog_version: String,
    pub archived: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteerRecord {
    pub steer_id: String,
    pub thread_id: String,
    pub expected_turn_id: String,
    pub source: String,
    pub content: String,
    pub sequence: u64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnRecord {
    pub turn_id: String,
    pub thread_id: String,
    pub parent_turn_id: Option<String>,
    pub input_revision: u64,
    pub status: TurnStatus,
    pub steer_history: Vec<SteerRecord>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

/// Concrete ThreadItemPayload variants aligned with Codex `protocol/v2/item.rs`
/// (NEVER flattened into a single generic `ToolCall`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ThreadItemPayload {
    UserMessage {
        text: String,
    },
    AgentMessage {
        text: String,
    },
    Reasoning {
        summary: String,
        elapsed_ms: u64,
    },
    CommandExecution {
        tool_call_id: String,
        attempt_id: String,
        argv: Vec<String>,
        exit_code: Option<i32>,
        status: String,
        raw_output_hash: String,
        blob_ref: Option<String>,
    },
    FileChange {
        tool_call_id: String,
        attempt_id: String,
        path: String,
        added_lines: usize,
        removed_lines: usize,
        checkpoint_id: Option<String>,
    },
    McpToolCall {
        tool_call_id: String,
        attempt_id: String,
        server_id: String,
        tool_name: String,
        status: String,
        raw_output_hash: String,
    },
    CollabAgentToolCall {
        task_id: String,
        parent_tool_use_id: String,
        child_thread_id: Option<String>,
        agent_role: String,
        status: AsyncTaskStatus,
        verification: VerificationBadge,
        result_ref: Option<String>,
    },
    ContextCompaction {
        compaction_id: String,
        kept_anchors: usize,
        pruned_items: usize,
        summary: String,
    },
    ApprovalEvent {
        approval: ApprovalEnvelope,
    },
    SystemNotice {
        level: String,
        code: String,
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadItem {
    pub item_id: String,
    pub thread_id: String,
    pub turn_id: String,
    pub sequence: u64,
    pub payload: ThreadItemPayload,
    pub status: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalEnvelope {
    pub approval_id: String,
    pub kind: ApprovalKind,
    pub tool_call_id: String,
    pub parent_tool_use_id: Option<String>,
    pub tool_name: String,
    pub resource: String,
    pub args_digest: String,
    pub workspace_id: String,
    pub topic_id: Option<String>,
    pub agent_id: String,
    pub policy_revision: u64,
    pub isolation_level: IsolationLevel,
    pub non_escalatable: bool,
    pub decision: Option<ApprovalDecision>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsyncTaskEnvelope {
    pub task_id: String,
    pub parent_tool_use_id: String,
    pub child_thread_id: Option<String>,
    pub lease_owner: String,
    pub fence_token: u64,
    pub status: AsyncTaskStatus,
    pub verification: VerificationBadge,
    pub result_ref: Option<String>,
    pub evidence_refs: Vec<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceRecord {
    pub evidence_id: String,
    pub parent_evidence_id: Option<String>,
    pub thread_id: String,
    pub turn_id: String,
    pub tool_call_id: String,
    pub attempt_id: String,
    pub producer: String,
    pub policy_revision: u64,
    pub input_hash: String,
    pub raw_output_hash: String,
    pub scope: String,
    pub cleaned_up: bool,
    pub timestamp: String,
}

/// Exclusive write lease guarding a thread during dual-track migration (M1.2 & T103).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadWriteLease {
    pub thread_id: String,
    pub runtime_holder: String,
    pub lease_id: String,
    pub acquired_at: String,
}

/// Authoritative in-process protocol session registry shared by `handler-server` across
/// Desktop, CLI, TUI, Headless, and Docker clients.
#[derive(Clone, Default)]
pub struct ProtocolSessionStore {
    inner: Arc<RwLock<SessionState>>,
}

#[derive(Default)]
struct SessionState {
    threads: BTreeMap<String, ThreadRecord>,
    turns: BTreeMap<String, Vec<TurnRecord>>,
    items: BTreeMap<String, Vec<ThreadItem>>,
    tasks: BTreeMap<String, AsyncTaskEnvelope>,
    evidence: Vec<EvidenceRecord>,
    write_leases: HashMap<String, ThreadWriteLease>,
    next_seq: u64,
}

impl ProtocolSessionStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn acquire_write_lease(
        &self,
        thread_id: &str,
        runtime_holder: &str,
    ) -> Result<ThreadWriteLease, ProtocolError> {
        let mut g = self.inner.write().unwrap();
        if let Some(existing) = g.write_leases.get(thread_id) {
            if existing.runtime_holder != runtime_holder {
                return Err(ProtocolError::WriteLeaseConflict {
                    holder: existing.runtime_holder.clone(),
                });
            }
            return Ok(existing.clone());
        }
        let lease = ThreadWriteLease {
            thread_id: thread_id.to_string(),
            runtime_holder: runtime_holder.to_string(),
            lease_id: format!("lease_{}", &Uuid::new_v4().simple().to_string()[..10]),
            acquired_at: Utc::now().to_rfc3339(),
        };
        g.write_leases.insert(thread_id.to_string(), lease.clone());
        Ok(lease)
    }

    pub fn release_write_lease(&self, thread_id: &str, runtime_holder: &str) {
        let mut g = self.inner.write().unwrap();
        if g.write_leases
            .get(thread_id)
            .is_some_and(|l| l.runtime_holder == runtime_holder)
        {
            g.write_leases.remove(thread_id);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_thread(
        &self,
        project_id: impl Into<String>,
        topic_id: Option<String>,
        workspace_id: impl Into<String>,
        policy_revision: u64,
        permission_ceiling: PermissionCeiling,
        prompt_snapshot_pinned: bool,
        prompt_snapshot_sha256: Option<String>,
        tool_catalog_version: impl Into<String>,
    ) -> ThreadRecord {
        let now = Utc::now().to_rfc3339();
        let rec = ThreadRecord {
            thread_id: format!("thr_{}", &Uuid::new_v4().simple().to_string()[..12]),
            project_id: project_id.into(),
            topic_id,
            workspace_id: workspace_id.into(),
            policy_revision,
            permission_ceiling,
            parent_thread_id: None,
            forked_from_turn_id: None,
            workspace_isolated: false,
            prompt_snapshot_pinned,
            prompt_snapshot_sha256,
            tool_catalog_version: tool_catalog_version.into(),
            archived: false,
            created_at: now.clone(),
            updated_at: now,
        };
        let mut g = self.inner.write().unwrap();
        g.threads.insert(rec.thread_id.clone(), rec.clone());
        rec
    }

    pub fn resume_thread(
        &self,
        thread_id: &str,
        new_prompt_snapshot_sha256: Option<String>,
    ) -> Result<ThreadRecord, ProtocolError> {
        let mut g = self.inner.write().unwrap();
        let thr = g
            .threads
            .get_mut(thread_id)
            .ok_or_else(|| ProtocolError::ThreadNotFound(thread_id.to_string()))?;
        // If prompt snapshot is pinned, preserve original snapshot hash; otherwise allow refresh.
        if !thr.prompt_snapshot_pinned {
            if let Some(h) = new_prompt_snapshot_sha256 {
                thr.prompt_snapshot_sha256 = Some(h);
            }
        }
        thr.updated_at = Utc::now().to_rfc3339();
        Ok(thr.clone())
    }

    /// Forks a thread's conversation history into a new `thread_id`.
    /// Explicitly sets `workspace_isolated = false` (session fork != filesystem isolation, T113)
    /// and never escalates `permission_ceiling` above parent's ceiling.
    pub fn fork_thread(
        &self,
        parent_thread_id: &str,
        requested_ceiling: PermissionCeiling,
        pin_prompt_snapshot: bool,
    ) -> Result<ThreadRecord, ProtocolError> {
        let mut g = self.inner.write().unwrap();
        let parent = g
            .threads
            .get(parent_thread_id)
            .cloned()
            .ok_or_else(|| ProtocolError::ThreadNotFound(parent_thread_id.to_string()))?;
        let last_turn_id = g
            .turns
            .get(parent_thread_id)
            .and_then(|v| v.last())
            .map(|t| t.turn_id.clone());
        let parent_items = g.items.get(parent_thread_id).cloned().unwrap_or_default();

        let now = Utc::now().to_rfc3339();
        let child_id = format!("thr_{}", &Uuid::new_v4().simple().to_string()[..12]);
        let child = ThreadRecord {
            thread_id: child_id.clone(),
            project_id: parent.project_id,
            topic_id: parent.topic_id,
            workspace_id: parent.workspace_id,
            policy_revision: parent.policy_revision,
            permission_ceiling: parent.permission_ceiling.restrict(requested_ceiling),
            parent_thread_id: Some(parent_thread_id.to_string()),
            forked_from_turn_id: last_turn_id,
            workspace_isolated: false, // Session fork NEVER implies worktree isolation!
            prompt_snapshot_pinned: pin_prompt_snapshot,
            prompt_snapshot_sha256: parent.prompt_snapshot_sha256,
            tool_catalog_version: parent.tool_catalog_version,
            archived: false,
            created_at: now.clone(),
            updated_at: now,
        };
        let cloned_items: Vec<ThreadItem> = parent_items
            .into_iter()
            .map(|mut it| {
                it.thread_id = child_id.clone();
                it
            })
            .collect();
        g.threads.insert(child_id.clone(), child.clone());
        g.items.insert(child_id, cloned_items);
        Ok(child)
    }

    pub fn archive_thread(&self, thread_id: &str) -> Result<ThreadRecord, ProtocolError> {
        let mut g = self.inner.write().unwrap();
        let thr = g
            .threads
            .get_mut(thread_id)
            .ok_or_else(|| ProtocolError::ThreadNotFound(thread_id.to_string()))?;
        thr.archived = true;
        thr.updated_at = Utc::now().to_rfc3339();
        Ok(thr.clone())
    }

    pub fn start_turn(
        &self,
        thread_id: &str,
        runtime_holder: &str,
        input_revision: u64,
    ) -> Result<TurnRecord, ProtocolError> {
        self.acquire_write_lease(thread_id, runtime_holder)?;
        let mut g = self.inner.write().unwrap();
        if !g.threads.contains_key(thread_id) {
            return Err(ProtocolError::ThreadNotFound(thread_id.to_string()));
        }
        let parent_turn_id = g
            .turns
            .get(thread_id)
            .and_then(|v| v.last())
            .map(|t| t.turn_id.clone());
        let turn = TurnRecord {
            turn_id: format!("turn_{}", &Uuid::new_v4().simple().to_string()[..12]),
            thread_id: thread_id.to_string(),
            parent_turn_id,
            input_revision,
            status: TurnStatus::InProgress,
            steer_history: Vec::new(),
            started_at: Utc::now().to_rfc3339(),
            finished_at: None,
        };
        g.turns
            .entry(thread_id.to_string())
            .or_default()
            .push(turn.clone());
        Ok(turn)
    }

    /// Persists a `turn/steer` directive strictly validating `expected_turn_id` matches the active turn.
    pub fn steer_turn(
        &self,
        thread_id: &str,
        expected_turn_id: &str,
        source: impl Into<String>,
        content: impl Into<String>,
    ) -> Result<SteerRecord, ProtocolError> {
        let mut g = self.inner.write().unwrap();
        let active_turn_id = g
            .turns
            .get(thread_id)
            .and_then(|v| v.iter().rev().find(|t| t.status == TurnStatus::InProgress))
            .map(|t| t.turn_id.clone());
        if active_turn_id.as_deref() != Some(expected_turn_id) {
            return Err(ProtocolError::SteerTurnMismatch {
                expected: expected_turn_id.to_string(),
                actual: active_turn_id,
            });
        }
        g.next_seq += 1;
        let seq = g.next_seq;
        let rec = SteerRecord {
            steer_id: format!("steer_{}", &Uuid::new_v4().simple().to_string()[..10]),
            thread_id: thread_id.to_string(),
            expected_turn_id: expected_turn_id.to_string(),
            source: source.into(),
            content: content.into(),
            sequence: seq,
            created_at: Utc::now().to_rfc3339(),
        };
        if let Some(turns) = g.turns.get_mut(thread_id) {
            if let Some(t) = turns.iter_mut().rev().find(|t| t.turn_id == expected_turn_id) {
                t.steer_history.push(rec.clone());
            }
        }
        Ok(rec)
    }

    pub fn complete_turn(
        &self,
        thread_id: &str,
        turn_id: &str,
        status: TurnStatus,
    ) -> Result<TurnRecord, ProtocolError> {
        let mut g = self.inner.write().unwrap();
        let turns = g
            .turns
            .get_mut(thread_id)
            .ok_or_else(|| ProtocolError::ThreadNotFound(thread_id.to_string()))?;
        let t = turns
            .iter_mut()
            .find(|t| t.turn_id == turn_id)
            .ok_or_else(|| ProtocolError::TurnNotFound(turn_id.to_string()))?;
        t.status = status;
        t.finished_at = Some(Utc::now().to_rfc3339());
        Ok(t.clone())
    }

    pub fn append_item(
        &self,
        thread_id: &str,
        turn_id: &str,
        payload: ThreadItemPayload,
        status: impl Into<String>,
    ) -> Result<ThreadItem, ProtocolError> {
        let mut g = self.inner.write().unwrap();
        if !g.threads.contains_key(thread_id) {
            return Err(ProtocolError::ThreadNotFound(thread_id.to_string()));
        }
        g.next_seq += 1;
        let seq = g.next_seq;
        let item = ThreadItem {
            item_id: format!("item_{}", &Uuid::new_v4().simple().to_string()[..12]),
            thread_id: thread_id.to_string(),
            turn_id: turn_id.to_string(),
            sequence: seq,
            payload,
            status: status.into(),
            timestamp: Utc::now().to_rfc3339(),
        };
        g.items
            .entry(thread_id.to_string())
            .or_default()
            .push(item.clone());
        Ok(item)
    }

    pub fn upsert_async_task(&self, task: AsyncTaskEnvelope) {
        self.inner
            .write()
            .unwrap()
            .tasks
            .insert(task.task_id.clone(), task);
    }

    pub fn get_async_task(&self, task_id: &str) -> Option<AsyncTaskEnvelope> {
        self.inner.read().unwrap().tasks.get(task_id).cloned()
    }

    pub fn record_evidence(&self, ev: EvidenceRecord) {
        self.inner.write().unwrap().evidence.push(ev);
    }

    pub fn list_items(&self, thread_id: &str) -> Vec<ThreadItem> {
        self.inner
            .read()
            .unwrap()
            .items
            .get(thread_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn list_turns(&self, thread_id: &str) -> Vec<TurnRecord> {
        self.inner
            .read()
            .unwrap()
            .turns
            .get(thread_id)
            .cloned()
            .unwrap_or_default()
    }

    pub fn list_evidence(&self) -> Vec<EvidenceRecord> {
        self.inner.read().unwrap().evidence.clone()
    }
}
