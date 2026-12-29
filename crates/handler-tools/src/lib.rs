//! `handler-tools` — Unified Tool Contract, Resource-Lock Dispatcher, Attempt-Tracked Receipts,
//! and Progressive Skill/MCP/Plugin Extension Catalog (`design-v0-9-0.md` M3, T100 & T117).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use chrono::Utc;
use handler_core::{sha256_hex, SkillRegistry};
use handler_policy::{
    PermissionCeiling, PermissionSnapshot, PolicyAction, PolicyDecisionKind, PolicyEngine,
    PolicyEvaluationInput,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use tokio::sync::RwLock as AsyncRwLock;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Error)]
pub enum ToolError {
    #[error("invalid tool input: {0}")]
    InvalidInput(String),
    #[error("unknown tool: {0}")]
    UnknownTool(String),
    #[error("tool unavailable: {0}")]
    Unavailable(String),
    #[error("tool denied: {0}")]
    Denied(String),
    #[error("tool execution failed: {0}")]
    ExecutionFailed(String),
}

/// Conservative capability specification (`read_only=false`, `concurrency_safe=false`, `destructive=false` by default).
/// Note: `mcp_read_only_hint` is strictly a scheduling hint and NEVER a permission proof.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub namespace: String,
    pub version: String,
    pub source: String,
    pub input_schema: Value,
    pub read_only: bool,
    pub concurrency_safe: bool,
    pub destructive: bool,
    /// Unverified MCP hint — kept strictly separate from `read_only` & `required_ceiling`.
    pub mcp_read_only_hint: Option<bool>,
    pub required_ceiling: PermissionCeiling,
    pub default_action: PolicyAction,
    pub timeout_ms: u64,
}

impl ToolSpec {
    pub fn conservative(name: impl Into<String>, input_schema: Value) -> Self {
        Self {
            name: name.into(),
            namespace: "builtin".into(),
            version: "0.9.0".into(),
            source: "handler".into(),
            input_schema,
            read_only: false,
            concurrency_safe: false,
            destructive: false,
            mcp_read_only_hint: None,
            required_ceiling: PermissionCeiling::TopicBoundedExec,
            default_action: PolicyAction::ExecLocal,
            timeout_ms: 30_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidatedInput {
    pub canonical_args: Value,
    pub canonical_resource: String,
    pub argv: Vec<String>,
    pub network_destination: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceClaim {
    Read(String),
    Write(String),
}

impl ResourceClaim {
    pub fn resource_key(&self) -> &str {
        match self {
            Self::Read(k) | Self::Write(k) => k.as_str(),
        }
    }

    pub fn is_write(&self) -> bool {
        matches!(self, Self::Write(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolReceiptStatus {
    Succeeded,
    Failed,
    Denied,
    Invalid,
    Unavailable,
    TimedOut,
    Cancelled,
    AsyncStarted,
}

/// Auditable tool execution receipt preserving `tool_call_id`, `attempt_id`, raw output hash,
/// and strict separation between `body` and `additional_context`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolReceipt {
    pub receipt_id: String,
    pub tool_call_id: String,
    pub attempt_id: String,
    pub tool_name: String,
    pub namespace: String,
    pub version: String,
    pub status: ToolReceiptStatus,
    pub exit_code: Option<i32>,
    pub body: String,
    pub additional_context: Option<String>,
    pub raw_output_hash: String,
    pub dispatch_index: usize,
    pub completion_index: usize,
    pub elapsed_ms: u64,
    pub timestamp: String,
}

#[derive(Debug, Clone)]
pub struct ToolCallContext {
    pub thread_id: String,
    pub turn_id: String,
    pub tool_call_id: String,
    pub attempt_id: String,
    pub validated: ValidatedInput,
    pub snapshot: PermissionSnapshot,
}

#[derive(Debug, Clone)]
pub struct ExecutionContext {
    pub workspace_root: PathBuf,
    pub cancel: CancellationToken,
}

/// Core tool contract implemented by built-in tools, MCP adapters, and ARTEX/JEV wrappers.
#[async_trait]
pub trait HandlerTool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    fn validate(&self, input: &Value) -> Result<ValidatedInput, ToolError>;
    fn claims(&self, input: &ValidatedInput) -> Result<Vec<ResourceClaim>, ToolError>;
    async fn execute(&self, call: ToolCallContext, ctx: ExecutionContext)
        -> Result<ToolReceipt, ToolError>;
}

/// Canonical per-resource async RwLock table preventing concurrent write races while allowing
/// conflict-free parallel read-only tool calls (M3 & T100).
#[derive(Default)]
pub struct ResourceLockTable {
    locks: std::sync::Mutex<HashMap<String, Arc<AsyncRwLock<()>>>>,
}

impl ResourceLockTable {
    pub fn get_lock(&self, key: &str) -> Arc<AsyncRwLock<()>> {
        let mut g = self.locks.lock().unwrap();
        g.entry(key.to_string())
            .or_insert_with(|| Arc::new(AsyncRwLock::new(())))
            .clone()
    }
}

/// Single queued call for `ToolDispatcher::dispatch_batch`.
#[derive(Debug, Clone)]
pub struct DispatchCall {
    pub thread_id: String,
    pub turn_id: String,
    pub tool_call_id: String,
    pub attempt_index: u32,
    pub tool_name: String,
    pub raw_input: Value,
    pub snapshot: PermissionSnapshot,
}

/// Result of dispatching a batch of tool calls, recording BOTH dispatch order and completion order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchDispatchResult {
    pub receipts_by_dispatch_order: Vec<ToolReceipt>,
    pub completion_order_call_ids: Vec<String>,
}

/// Unified Tool Dispatcher combining schema validation, `PolicyEngine`, per-resource locks,
/// parallel read-only execution, serial write execution, cancellation, and attempt tracking.
pub struct ToolDispatcher {
    tools: RwLock<HashMap<String, Arc<dyn HandlerTool>>>,
    policy: PolicyEngine,
    locks: Arc<ResourceLockTable>,
}

impl ToolDispatcher {
    pub fn new(policy: PolicyEngine) -> Self {
        Self {
            tools: RwLock::new(HashMap::new()),
            policy,
            locks: Arc::new(ResourceLockTable::default()),
        }
    }

    pub fn register(&self, tool: Arc<dyn HandlerTool>) {
        let name = tool.spec().name.to_ascii_lowercase();
        self.tools.write().unwrap().insert(name, tool);
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn HandlerTool>> {
        self.tools
            .read()
            .unwrap()
            .get(&name.to_ascii_lowercase())
            .cloned()
    }

    /// Executes a single tool call with full validation, policy check, resource locking, timeout, and receipting.
    pub async fn dispatch_one(
        &self,
        call: DispatchCall,
        dispatch_index: usize,
        ctx: ExecutionContext,
    ) -> ToolReceipt {
        let started = Instant::now();
        let attempt_id = format!("{}:att_{}", call.tool_call_id, call.attempt_index.max(1));

        let Some(tool) = self.get(&call.tool_name) else {
            return make_error_receipt(
                &call.tool_call_id,
                &attempt_id,
                &call.tool_name,
                "unknown",
                "0.0.0",
                ToolReceiptStatus::Unavailable,
                format!("unknown or unregistered tool: {}", call.tool_name),
                dispatch_index,
                started.elapsed().as_millis() as u64,
            );
        };
        let spec = tool.spec();

        if spec.input_schema.is_null() {
            return make_error_receipt(
                &call.tool_call_id,
                &attempt_id,
                &spec.name,
                &spec.namespace,
                &spec.version,
                ToolReceiptStatus::Invalid,
                "tool refused: missing input_schema".into(),
                dispatch_index,
                started.elapsed().as_millis() as u64,
            );
        }

        let validated = match tool.validate(&call.raw_input) {
            Ok(v) => v,
            Err(e) => {
                return make_error_receipt(
                    &call.tool_call_id,
                    &attempt_id,
                    &spec.name,
                    &spec.namespace,
                    &spec.version,
                    ToolReceiptStatus::Invalid,
                    e.to_string(),
                    dispatch_index,
                    started.elapsed().as_millis() as u64,
                );
            }
        };

        let mut claims = match tool.claims(&validated) {
            Ok(c) => c,
            Err(e) => {
                return make_error_receipt(
                    &call.tool_call_id,
                    &attempt_id,
                    &spec.name,
                    &spec.namespace,
                    &spec.version,
                    ToolReceiptStatus::Invalid,
                    e.to_string(),
                    dispatch_index,
                    started.elapsed().as_millis() as u64,
                );
            }
        };
        // External / unprovably-readonly tools serialize by default on their tool namespace lock.
        if !spec.read_only || !spec.concurrency_safe {
            claims.push(ResourceClaim::Write(format!("tool_serial:{}", spec.name)));
        }

        let eval = self
            .policy
            .evaluate(
                PolicyEvaluationInput {
                    thread_id: call.thread_id.clone(),
                    turn_id: call.turn_id.clone(),
                    tool_call_id: call.tool_call_id.clone(),
                    tool_name: spec.name.clone(),
                    action: spec.default_action,
                    canonical_resource: validated.canonical_resource.clone(),
                    argv: validated.argv.clone(),
                    args: validated.canonical_args.clone(),
                    network_destination: validated.network_destination.clone(),
                    snapshot: call.snapshot.clone(),
                },
                &ctx.cancel,
            )
            .await;

        if eval.kind != PolicyDecisionKind::Allow {
            return make_error_receipt(
                &call.tool_call_id,
                &attempt_id,
                &spec.name,
                &spec.namespace,
                &spec.version,
                ToolReceiptStatus::Denied,
                format!("{:?}: {}", eval.kind, eval.reason),
                dispatch_index,
                started.elapsed().as_millis() as u64,
            );
        }

        if ctx.cancel.is_cancelled() {
            return make_error_receipt(
                &call.tool_call_id,
                &attempt_id,
                &spec.name,
                &spec.namespace,
                &spec.version,
                ToolReceiptStatus::Cancelled,
                "cancelled before execution".into(),
                dispatch_index,
                started.elapsed().as_millis() as u64,
            );
        }

        // Canonical sorted lock acquisition order prevents deadlocks across multi-resource claims.
        let mut unique_claims: BTreeMap<String, bool> = BTreeMap::new();
        for c in &claims {
            let entry = unique_claims.entry(c.resource_key().to_string()).or_insert(false);
            if c.is_write() {
                *entry = true;
            }
        }
        let mut read_guards = Vec::new();
        let mut write_guards = Vec::new();
        for (key, is_write) in unique_claims {
            let lock = self.locks.get_lock(&key);
            if is_write {
                write_guards.push(lock.write_owned().await);
            } else {
                read_guards.push(lock.read_owned().await);
            }
        }

        let mut updated_validated = validated;
        updated_validated.canonical_args = eval.effective_args;

        let tctx = ToolCallContext {
            thread_id: call.thread_id,
            turn_id: call.turn_id,
            tool_call_id: call.tool_call_id.clone(),
            attempt_id: attempt_id.clone(),
            validated: updated_validated,
            snapshot: call.snapshot,
        };

        let timeout = Duration::from_millis(spec.timeout_ms.max(100));
        let exec_res = tokio::select! {
            _ = ctx.cancel.cancelled() => Err(ToolReceiptStatus::Cancelled),
            r = tokio::time::timeout(timeout, tool.execute(tctx, ctx.clone())) => match r {
                Ok(Ok(mut receipt)) => {
                    receipt.dispatch_index = dispatch_index;
                    receipt.elapsed_ms = started.elapsed().as_millis() as u64;
                    Ok(receipt)
                }
                Ok(Err(e)) => {
                    return make_error_receipt(
                        &call.tool_call_id,
                        &attempt_id,
                        &spec.name,
                        &spec.namespace,
                        &spec.version,
                        ToolReceiptStatus::Failed,
                        e.to_string(),
                        dispatch_index,
                        started.elapsed().as_millis() as u64,
                    );
                }
                Err(_) => Err(ToolReceiptStatus::TimedOut),
            }
        };

        drop(write_guards);
        drop(read_guards);

        match exec_res {
            Ok(receipt) => receipt,
            Err(st) => make_error_receipt(
                &call.tool_call_id,
                &attempt_id,
                &spec.name,
                &spec.namespace,
                &spec.version,
                st,
                format!("tool {st:?}"),
                dispatch_index,
                started.elapsed().as_millis() as u64,
            ),
        }
    }

    /// Dispatches a batch of tool calls concurrently while honoring per-resource read/write locks.
    /// Returns receipts ordered by dispatch index alongside actual completion order.
    pub async fn dispatch_batch(
        self: &Arc<Self>,
        calls: Vec<DispatchCall>,
        ctx: ExecutionContext,
    ) -> BatchDispatchResult {
        let total = calls.len();
        let mut set = JoinSet::new();
        for (idx, call) in calls.into_iter().enumerate() {
            let me = Arc::clone(self);
            let c = ctx.clone();
            set.spawn(async move {
                let receipt = me.dispatch_one(call, idx, c).await;
                (idx, receipt)
            });
        }

        let mut slots: Vec<Option<ToolReceipt>> = vec![None; total];
        let mut completion_order = Vec::with_capacity(total);
        let mut comp_idx = 0usize;
        while let Some(res) = set.join_next().await {
            if let Ok((idx, mut receipt)) = res {
                receipt.completion_index = comp_idx;
                comp_idx += 1;
                completion_order.push(receipt.tool_call_id.clone());
                slots[idx] = Some(receipt);
            }
        }
        BatchDispatchResult {
            receipts_by_dispatch_order: slots.into_iter().flatten().collect(),
            completion_order_call_ids: completion_order,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn make_error_receipt(
    tool_call_id: &str,
    attempt_id: &str,
    tool_name: &str,
    namespace: &str,
    version: &str,
    status: ToolReceiptStatus,
    message: String,
    dispatch_index: usize,
    elapsed_ms: u64,
) -> ToolReceipt {
    let raw_output_hash = sha256_hex(message.as_bytes());
    ToolReceipt {
        receipt_id: format!("rcpt_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]),
        tool_call_id: tool_call_id.to_string(),
        attempt_id: attempt_id.to_string(),
        tool_name: tool_name.to_string(),
        namespace: namespace.to_string(),
        version: version.to_string(),
        status,
        exit_code: None,
        body: String::new(), // Never forge normal tool output on error!
        additional_context: Some(message),
        raw_output_hash,
        dispatch_index,
        completion_index: 0,
        elapsed_ms,
        timestamp: Utc::now().to_rfc3339(),
    }
}

/// Extension lifecycle tracking for MCP servers, Plugins, and Skills (`design-v0-9-0.md` M3.1 & T117).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionKind {
    Skill,
    McpServer,
    Plugin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionLifecycleState {
    Discovered,
    Loaded,
    Invoked,
    Unavailable,
    Unauthorized,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionAuditRecord {
    pub kind: ExtensionKind,
    pub id: String,
    pub state: ExtensionLifecycleState,
    pub source_path: Option<String>,
    pub detail: String,
    pub timestamp: String,
}

/// Progressive Skill/MCP/Plugin catalog enforcing strict separation between discovery,
/// on-demand loading, invocation, and honest failure reporting (T117).
#[derive(Default)]
pub struct ExtensionCatalog {
    skill_dirs: Vec<PathBuf>,
    mcp_servers: HashMap<String, (bool, PermissionCeiling)>,
    audit_log: Vec<ExtensionAuditRecord>,
}

impl ExtensionCatalog {
    pub fn new(skill_dirs: Vec<PathBuf>) -> Self {
        Self {
            skill_dirs,
            mcp_servers: HashMap::new(),
            audit_log: Vec::new(),
        }
    }

    pub fn register_mcp_server(
        &mut self,
        server_id: impl Into<String>,
        reachable: bool,
        required_ceiling: PermissionCeiling,
    ) {
        let id = server_id.into();
        self.mcp_servers.insert(id.clone(), (reachable, required_ceiling));
        self.record(
            ExtensionKind::McpServer,
            &id,
            if reachable {
                ExtensionLifecycleState::Discovered
            } else {
                ExtensionLifecycleState::Unavailable
            },
            None,
            if reachable {
                "discovered_and_reachable"
            } else {
                "discovered_but_unreachable"
            },
        );
    }

    /// Discovers skill index entries within a size budget WITHOUT loading SKILL.md bodies or running scripts.
    pub fn search_skills(&mut self, query: &str, max_results: usize) -> Vec<(String, String)> {
        let Ok(reg) = SkillRegistry::scan_dirs_deduped(&self.skill_dirs) else {
            return Vec::new();
        };
        let q = query.trim().to_ascii_lowercase();
        let mut hits = Vec::new();
        for e in reg.list() {
            if q.is_empty()
                || e.meta.name.to_ascii_lowercase().contains(&q)
                || e.meta.summary.to_ascii_lowercase().contains(&q)
            {
                self.record(
                    ExtensionKind::Skill,
                    &e.meta.name,
                    ExtensionLifecycleState::Discovered,
                    Some(e.skill_md_path.display().to_string()),
                    "indexed_on_demand_body_not_loaded",
                );
                hits.push((e.meta.name.clone(), e.meta.summary.clone()));
                if hits.len() >= max_results {
                    break;
                }
            }
        }
        hits
    }

    /// Loads full `SKILL.md` on demand and enforces that a skill NEVER escalates above `session_ceiling`.
    pub fn load_skill(
        &mut self,
        slug: &str,
        session_ceiling: PermissionCeiling,
        skill_required_ceiling: PermissionCeiling,
    ) -> Result<String, ToolError> {
        if !session_ceiling.permits(skill_required_ceiling) {
            self.record(
                ExtensionKind::Skill,
                slug,
                ExtensionLifecycleState::Unauthorized,
                None,
                &format!(
                    "skill_requires_{skill_required_ceiling:?}_exceeds_session_{session_ceiling:?}"
                ),
            );
            return Err(ToolError::Denied(format!(
                "skill {slug} cannot escalate beyond session ceiling {session_ceiling:?}"
            )));
        }
        let reg = SkillRegistry::scan_dirs_deduped(&self.skill_dirs)
            .map_err(|e| ToolError::Unavailable(e.to_string()))?;
        let Some(entry) = reg.get_index(slug) else {
            self.record(
                ExtensionKind::Skill,
                slug,
                ExtensionLifecycleState::Unavailable,
                None,
                "skill_not_installed",
            );
            return Err(ToolError::Unavailable(format!("skill not installed: {slug}")));
        };
        let body = std::fs::read_to_string(&entry.skill_md_path)
            .map_err(|e| ToolError::Failed_or_unavailable(e.to_string()))?;
        self.record(
            ExtensionKind::Skill,
            slug,
            ExtensionLifecycleState::Loaded,
            Some(entry.skill_md_path.display().to_string()),
            "loaded_on_demand",
        );
        Ok(body)
    }

    /// Checks whether an MCP server can be invoked under `session_ceiling`; never fakes availability.
    pub fn check_mcp_invoke(
        &mut self,
        server_id: &str,
        session_ceiling: PermissionCeiling,
    ) -> Result<(), ToolError> {
        let Some(&(reachable, req_ceiling)) = self.mcp_servers.get(server_id) else {
            self.record(
                ExtensionKind::McpServer,
                server_id,
                ExtensionLifecycleState::Unavailable,
                None,
                "mcp_server_not_installed",
            );
            return Err(ToolError::Unavailable(format!(
                "MCP server not installed: {server_id}"
            )));
        };
        if !reachable {
            self.record(
                ExtensionKind::McpServer,
                server_id,
                ExtensionLifecycleState::Unavailable,
                None,
                "mcp_server_unreachable",
            );
            return Err(ToolError::Unavailable(format!(
                "MCP server unreachable: {server_id}"
            )));
        }
        if !session_ceiling.permits(req_ceiling) {
            self.record(
                ExtensionKind::McpServer,
                server_id,
                ExtensionLifecycleState::Unauthorized,
                None,
                "mcp_server_exceeds_ceiling",
            );
            return Err(ToolError::Denied(format!(
                "MCP server {server_id} exceeds ceiling {session_ceiling:?}"
            )));
        }
        self.record(
            ExtensionKind::McpServer,
            server_id,
            ExtensionLifecycleState::Invoked,
            None,
            "mcp_invoke_authorized",
        );
        Ok(())
    }

    pub fn audit_log(&self) -> &[ExtensionAuditRecord] {
        &self.audit_log
    }

    fn record(
        &mut self,
        kind: ExtensionKind,
        id: &str,
        state: ExtensionLifecycleState,
        source_path: Option<String>,
        detail: &str,
    ) {
        self.audit_log.push(ExtensionAuditRecord {
            kind,
            id: id.to_string(),
            state,
            source_path,
            detail: detail.to_string(),
            timestamp: Utc::now().to_rfc3339(),
        });
    }
}

trait ToolErrorExt {
    #[allow(non_snake_case)]
    fn Failed_or_unavailable(msg: String) -> ToolError {
        ToolError::Unavailable(msg)
    }
}
impl ToolErrorExt for ToolError {}

/// Convenience helper for path canonicalization without panicking on non-existent targets.
pub fn normalize_resource_path(base: &Path, raw: &str) -> String {
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_string_lossy().replace('\\', "/")
    } else {
        base.join(p).to_string_lossy().replace('\\', "/")
    }
}
