//! Unified Single-Core Runtime Engine (`HandlerRuntime`).
//!
//! All 4 Handler surfaces — Desktop Tauri, CLI TUI, headless `handler exec`, and
//! TSecBench Docker `bench-worker` — run against this exact runtime core so that
//! prompts, 78 built-in skills, JEV dual-lock + policy grading, ScopeGuard,
//! Anti-Honeypot L1-L5, 5 KBs, Lazy MCP Bus, Read-Only Tool Cache, and `handler-execd`
//! stay 100% identical across every client.

use crate::code_mode::CodeModeEngine;
use crate::enrichers::{AgenticPlanCache, AssetHitTracker, ZeroTurnEnricherChain};
use crate::lazy_mcp::{LazyMcpBus, LazyMcpMetrics};
use crate::mcp_shield::McpFaultShield;
use crate::side_chat::SideChatEngine;
use crate::speculative::SpeculativeScheduler;
use crate::tool_cache::{ReadOnlyToolCache, ToolCacheStats};
use anyhow::{anyhow, Context, Result};
use dashmap::DashMap;
use handler_brain::SharedMemoryEngine;
use handler_core::{
    handler_home_dir, scan_and_sanitize_l1, sha256_file_hex, ExecutionMode, GlobalConfig,
    GraphNode, JevVerdictBinding, NodeType, ProjectMode, ReasoningEffort, RunMode, RunRecord,
    ScopeDecision, ScopeGuard, SkillRegistry, Verdict, Workspace,
};
use handler_exec::{probe_platform_isolation, PlatformReadiness};
use handler_execd::{ExecdClient, ExecdDaemon, ExecdRequest};
use handler_judge::{CommandEvidence, HardGateOutcome, HardGateValidator, JudgeRequest};
use handler_mcp::{
    AigMcpServer, CloudAuditMcpServer, CveCredentialsConfig, CveMcpServer, CyberChefMcpServer,
    DockerEngine, DockerMcpServer, JadxMcpServer, KaliMcpServer, KnowledgeBaseEngine,
    KnowledgeBaseMcpServer, McpHub, McpServerState, MemoryMcpServer, OsintMcpServer,
    SemgrepMcpServer, TrivyMcpServer,
};
use handler_memory::{BlobExternalizer, CompactionBudgetConfig, ContextCompactor};
use handler_policy::{
    ApprovalChannelState, HookRegistry, PermissionCeiling, PermissionMode, PermissionSnapshot,
    PolicyAction, PolicyDecisionKind, PolicyEngine, PolicyEvaluationInput,
};
use handler_prompt::{PromptContextSnapshot, SessionPromptCache};
use handler_protocol::{ProtocolSessionStore, ThreadItemPayload};
use handler_store::{GraphStore, TokenUsageEntry, TokenUsageStore};
use handler_tools::ExtensionCatalog;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex, OnceLock, RwLock as StdRwLock};
use std::time::Duration;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// Authoritative real skill catalog entry (`skills/catalog` RPC & `/find-skill`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillCatalogItem {
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub category: String,
    pub source: String,
    pub requires_bins: Vec<String>,
    pub tags: Vec<String>,
    pub skill_md_path: String,
    pub enabled: bool,
}

/// Authoritative real MCP tool entry inside `mcp/catalog`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpCatalogToolItem {
    pub name: String,
    pub qualified_name: String,
    pub description: String,
    pub input_schema: Value,
}

/// Authoritative real MCP server entry (`mcp/catalog` RPC & `/mcp`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpCatalogItem {
    pub name: String,
    pub status: String,
    pub connected: bool,
    pub tool_count: usize,
    pub error: Option<String>,
    pub tools: Vec<McpCatalogToolItem>,
}

/// Authoritative real runtime tool entry (`tools/catalog` RPC).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCatalogItem {
    pub name: String,
    pub namespace: String,
    pub source: String,
    pub description: String,
    pub read_only: bool,
    pub concurrency_safe: bool,
    pub required_ceiling: String,
    pub privilege_rank: u8,
    pub input_schema: Value,
}

/// Client surface consuming `HandlerRuntime`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeClientSurface {
    Desktop,
    CliTui,
    CliExec,
    DockerBench,
}

impl RuntimeClientSurface {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::CliTui => "cli_tui",
            Self::CliExec => "cli_exec",
            Self::DockerBench => "docker_bench",
        }
    }
}

/// Canonical capability manifest proving 100% parity across Desktop, CLI, Exec, and Docker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeCapabilityManifest {
    pub runtime_version: String,
    pub surface: RuntimeClientSurface,
    pub prompt_runtime: String,
    pub isolation_level: String,
    pub builtin_skills_available: usize,
    pub builtin_mcp_servers: Vec<String>,
    pub jev_dual_lock_enabled: bool,
    pub policy_grader_enabled: bool,
    pub scope_guard_enabled: bool,
    pub anti_honeypot_layers: u8,
    pub kb_collections: usize,
    pub lazy_mcp_enabled: bool,
    pub read_only_cache_enabled: bool,
    pub execd_enabled: bool,
    pub core_primitives_count: usize,
    pub max_subagent_concurrency: usize,
}

/// Approval decision for guarded actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    Approve,
    Deny,
    ApproveForSession,
}

/// Structured lifecycle events emitted by `HandlerRuntime` (mapped 1:1 to Codex App Server RPC).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
pub enum RuntimeEvent {
    #[serde(rename = "thread/started")]
    ThreadStarted {
        thread_id: String,
        workspace_path: String,
        project_mode: ProjectMode,
    },
    #[serde(rename = "turn/started")]
    TurnStarted {
        thread_id: String,
        turn_id: String,
        prompt: String,
    },
    #[serde(rename = "item/started")]
    ItemStarted {
        thread_id: String,
        turn_id: String,
        item_id: String,
        kind: String,
        title: String,
    },
    #[serde(rename = "item/delta")]
    ItemDelta {
        thread_id: String,
        turn_id: String,
        item_id: String,
        delta: String,
    },
    #[serde(rename = "item/completed")]
    ItemCompleted {
        thread_id: String,
        turn_id: String,
        item_id: String,
        status: String,
        summary: String,
    },
    #[serde(rename = "approval/request")]
    ApprovalRequested {
        approval_id: String,
        thread_id: String,
        tool_name: String,
        summary: String,
    },
    #[serde(rename = "jev/verdict")]
    JevVerdictIssued {
        thread_id: String,
        turn_id: String,
        verified: bool,
        evidence_path: String,
        evidence_sha256: String,
        summary: String,
    },
    #[serde(rename = "turn/completed")]
    TurnCompleted {
        thread_id: String,
        turn_id: String,
        status: String,
        final_text: String,
        jev_verified: bool,
    },
    #[serde(rename = "turn/interrupted")]
    TurnInterrupted {
        thread_id: String,
        turn_id: String,
        reason: String,
    },
}

/// Thread handle representing a persistent Handler session backed by SQLite `GraphStore`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadSummary {
    pub thread_id: String,
    pub workspace_path: String,
    pub project_mode: ProjectMode,
    pub target: String,
    pub goal: String,
    #[serde(default)]
    pub title: Option<String>,
    pub status: String,
    pub created_at: String,
}

/// Request to execute a turn inside a thread.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TurnRequest {
    pub thread_id: String,
    pub prompt: String,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub execution_mode: Option<ExecutionMode>,
    #[serde(default)]
    pub reasoning_effort: Option<ReasoningEffort>,
    #[serde(default)]
    pub agent_slug: Option<String>,
    #[serde(default)]
    pub subagent_id: Option<String>,
    #[serde(default)]
    pub evidence_path: Option<String>,
    #[serde(default)]
    pub expected_regex: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub max_steps: Option<usize>,
}

/// Result of a single runtime turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnOutcome {
    pub thread_id: String,
    pub turn_id: String,
    pub status: String,
    pub final_text: String,
    pub jev_binding: Option<JevVerdictBinding>,
    pub cache_hits: u64,
    pub mcp_metrics: LazyMcpMetrics,
    #[serde(default)]
    pub steps_executed: usize,
    #[serde(default)]
    pub elapsed_ms: u64,
}

/// Result of unified JEV deterministic evidence verification.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JevCheckReport {
    pub verified: bool,
    pub evidence_path: String,
    pub evidence_sha256: String,
    pub binding: Option<JevVerdictBinding>,
    pub reason: String,
    pub sanitized_preview: String,
}

/// Unified single-core runtime shared by Desktop, CLI TUI, `handler exec`, and Docker `bench-worker`.
pub struct HandlerRuntime {
    pub config: GlobalConfig,
    pub workspace: Workspace,
    pub lazy_mcp: Arc<LazyMcpBus>,
    pub tool_cache: Arc<ReadOnlyToolCache>,
    pub execd: Arc<ExecdDaemon>,
    pub code_mode: Arc<CodeModeEngine>,
    pub speculative: Arc<SpeculativeScheduler>,
    pub mcp_shield: Arc<McpFaultShield>,
    pub side_chat: Arc<SideChatEngine>,
    pub plan_cache: Arc<AgenticPlanCache>,
    pub asset_tracker: Arc<AssetHitTracker>,
    pub policy: Arc<PolicyEngine>,
    pub protocol: Arc<ProtocolSessionStore>,
    pub extension_catalog: Arc<StdRwLock<ExtensionCatalog>>,
    pub prompt_caches: Arc<DashMap<String, SessionPromptCache>>,
    pub compactor: Arc<StdMutex<ContextCompactor>>,
    pub platform_isolation: PlatformReadiness,
    pub usage_db_path: PathBuf,
    pub http: reqwest::Client,
    pub skills_dir: PathBuf,
    pub kb_dir: PathBuf,
    pub prompts_dir: PathBuf,
    cached_skills_count: Arc<OnceLock<usize>>,
    active_cancels: Arc<DashMap<String, CancellationToken>>,
    pending_approvals: Arc<DashMap<String, tokio::sync::oneshot::Sender<ApprovalDecision>>>,
    events_tx: broadcast::Sender<RuntimeEvent>,
}

fn build_pooled_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .pool_max_idle_per_host(16)
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_keepalive(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

fn infer_prompts_dir(skills_dir: &Path) -> PathBuf {
    if let Some(parent) = skills_dir.parent() {
        let sibling = parent.join("prompts");
        if sibling.is_dir() {
            return sibling;
        }
    }
    for cand in [PathBuf::from("prompts"), PathBuf::from("/opt/handler/prompts")] {
        if cand.is_dir() {
            return cand;
        }
    }
    PathBuf::from("prompts")
}

/// Canonical tool-name normalization shared between CLI (`HandlerRuntime`) and Desktop.
pub fn normalize_runtime_tool_name(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "bash" | "sh" | "shell" | "exec" | "exec_command" | "execute_command"
        | "execute_shell" | "run_command" | "terminal" | "cmd" | "powershell" => {
            "run_shell".to_string()
        }
        "lookup_kb" | "search_kb" => "kb_search".to_string(),
        "list_files" | "ls" => "list_dir".to_string(),
        "search_files" | "grep_search" => "grep_files".to_string(),
        _ => trimmed.to_string(),
    }
}

impl HandlerRuntime {
    /// Initializes a unified `HandlerRuntime` with all built-in Rust MCP servers,
    /// Lazy MCP Bus, Read-Only Tool Cache, and warm `handler-execd`.
    pub fn open(
        config: GlobalConfig,
        workspace: Workspace,
        skills_dir: Option<PathBuf>,
        kb_dir: Option<PathBuf>,
    ) -> Result<Arc<Self>> {
        let resolved_skills = skills_dir.unwrap_or_else(|| PathBuf::from("skills"));
        let resolved_kb = kb_dir.unwrap_or_else(|| PathBuf::from("kb"));
        let wsl_distro = config.shell.wsl_distro.clone();

        let mut hub = McpHub::empty();
        hub.register_builtin(Arc::new(KaliMcpServer::new(wsl_distro.clone(), 120)));
        hub.register_builtin(Arc::new(CyberChefMcpServer::new()));

        let runtime_meta_dir = workspace.root().join(".handler");
        let _ = std::fs::create_dir_all(&runtime_meta_dir);

        let kb_engine = KnowledgeBaseEngine::open(
            resolved_kb.clone(),
            runtime_meta_dir.join("kb_index.db"),
        )
        .ok()
        .map(Arc::new);

        if let Some(ref kb) = kb_engine {
            hub.register_builtin(Arc::new(KnowledgeBaseMcpServer::new(kb.clone())));
        }

        hub.register_builtin(Arc::new(CveMcpServer::new(
            runtime_meta_dir.join("cve_cache.db"),
            kb_engine.clone(),
            CveCredentialsConfig::default(),
        )));

        if let Ok(docker_engine) = DockerEngine::open(
            workspace.root().to_path_buf(),
            runtime_meta_dir.join("docker.db"),
        ) {
            hub.register_builtin(Arc::new(DockerMcpServer::new(Arc::new(docker_engine))));
        }

        // A project-wide memory server cannot safely represent separate CTF topics.
        if !workspace.is_ctf_project() {
            let mem_dir = workspace.root().join("memory");
            let _ = std::fs::create_dir_all(&mem_dir);
            if let Ok(mem_engine) = SharedMemoryEngine::open(mem_dir, runtime_meta_dir.join("memory.db")) {
                let mut mem_srv = MemoryMcpServer::new(Arc::new(mem_engine));
                if let Some(ref kb) = kb_engine {
                    mem_srv = mem_srv.with_kb_fallback(kb.clone());
                }
                hub.register_builtin(Arc::new(mem_srv));
            }
        }

        hub.register_builtin(Arc::new(AigMcpServer::new()));
        hub.register_builtin(Arc::new(CloudAuditMcpServer::new()));
        hub.register_builtin(Arc::new(JadxMcpServer::new(wsl_distro.clone())));
        hub.register_builtin(Arc::new(OsintMcpServer::new()));
        hub.register_builtin(Arc::new(SemgrepMcpServer::new(wsl_distro.clone())));
        hub.register_builtin(Arc::new(TrivyMcpServer::new(wsl_distro)));

        let lazy_mcp = Arc::new(LazyMcpBus::new(Arc::new(hub)));
        let (events_tx, _) = broadcast::channel(512);
        let prompts_dir = infer_prompts_dir(&resolved_skills);
        let tool_cache = Arc::new(ReadOnlyToolCache::new());
        let http = build_pooled_http_client();
        let sdk_dir = runtime_meta_dir.join("sdk");
        let code_mode = Arc::new(CodeModeEngine::new(sdk_dir, "http://127.0.0.1:6522"));
        let speculative = Arc::new(SpeculativeScheduler::new(tool_cache.clone(), http.clone()));
        let skill_dirs = Self::collect_skill_dirs(&resolved_skills);
        let mut ext_cat = ExtensionCatalog::new(skill_dirs);
        for st in lazy_mcp.statuses() {
            ext_cat.register_mcp_server(
                &st.name,
                st.state == McpServerState::Active,
                PermissionCeiling::ScopedNetworkExec,
            );
        }
        let policy = Arc::new(PolicyEngine::new(HookRegistry::new()));
        let protocol = Arc::new(ProtocolSessionStore::new());
        let compactor = Arc::new(StdMutex::new(ContextCompactor::new(
            CompactionBudgetConfig::legacy_baseline_preset(),
        )));
        let platform_isolation = probe_platform_isolation();
        let usage_db_path = handler_core::paths::db_path();

        Ok(Arc::new(Self {
            config,
            workspace,
            lazy_mcp,
            tool_cache,
            execd: ExecdDaemon::new(),
            code_mode,
            speculative,
            mcp_shield: Arc::new(McpFaultShield::new()),
            side_chat: Arc::new(SideChatEngine::new()),
            plan_cache: Arc::new(AgenticPlanCache::new()),
            asset_tracker: Arc::new(AssetHitTracker::new()),
            policy,
            protocol,
            extension_catalog: Arc::new(StdRwLock::new(ext_cat)),
            prompt_caches: Arc::new(DashMap::new()),
            compactor,
            platform_isolation,
            usage_db_path,
            http,
            skills_dir: resolved_skills,
            kb_dir: resolved_kb,
            prompts_dir,
            cached_skills_count: Arc::new(OnceLock::new()),
            active_cancels: Arc::new(DashMap::new()),
            pending_approvals: Arc::new(DashMap::new()),
            events_tx,
        }))
    }

    /// Collects all real skill directories (`skills/`, sub-packs, `~/.handler/skills/installed/`).
    fn collect_skill_dirs(skills_dir: &Path) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if skills_dir.is_dir() {
            dirs.push(skills_dir.to_path_buf());
        }
        let user_installed = handler_home_dir().join("skills").join("installed");
        if user_installed.is_dir() {
            dirs.push(user_installed);
        }
        let user_skills = handler_home_dir().join("skills");
        if user_skills.is_dir() {
            dirs.push(user_skills);
        }
        dirs
    }

    /// Initializes a `HandlerRuntime` with a custom pre-populated `McpHub` (useful for tests/external MCP mounts).
    pub fn with_custom_hub(
        config: GlobalConfig,
        workspace: Workspace,
        hub: Arc<McpHub>,
        skills_dir: PathBuf,
        kb_dir: PathBuf,
    ) -> Arc<Self> {
        let (events_tx, _) = broadcast::channel(512);
        let prompts_dir = infer_prompts_dir(&skills_dir);
        let tool_cache = Arc::new(ReadOnlyToolCache::new());
        let http = build_pooled_http_client();
        let sdk_dir = workspace.root().join(".handler").join("sdk");
        let code_mode = Arc::new(CodeModeEngine::new(sdk_dir, "http://127.0.0.1:6522"));
        let speculative = Arc::new(SpeculativeScheduler::new(tool_cache.clone(), http.clone()));
        let lazy_mcp = Arc::new(LazyMcpBus::new(hub));
        let skill_dirs = Self::collect_skill_dirs(&skills_dir);
        let mut ext_cat = ExtensionCatalog::new(skill_dirs);
        for st in lazy_mcp.statuses() {
            ext_cat.register_mcp_server(
                &st.name,
                st.state == McpServerState::Active,
                PermissionCeiling::ScopedNetworkExec,
            );
        }
        Arc::new(Self {
            config,
            workspace,
            lazy_mcp,
            tool_cache,
            execd: ExecdDaemon::new(),
            code_mode,
            speculative,
            mcp_shield: Arc::new(McpFaultShield::new()),
            side_chat: Arc::new(SideChatEngine::new()),
            plan_cache: Arc::new(AgenticPlanCache::new()),
            asset_tracker: Arc::new(AssetHitTracker::new()),
            policy: Arc::new(PolicyEngine::new(HookRegistry::new())),
            protocol: Arc::new(ProtocolSessionStore::new()),
            extension_catalog: Arc::new(StdRwLock::new(ext_cat)),
            prompt_caches: Arc::new(DashMap::new()),
            compactor: Arc::new(StdMutex::new(ContextCompactor::new(
                CompactionBudgetConfig::legacy_baseline_preset(),
            ))),
            platform_isolation: probe_platform_isolation(),
            usage_db_path: handler_core::paths::db_path(),
            http,
            skills_dir,
            kb_dir,
            prompts_dir,
            cached_skills_count: Arc::new(OnceLock::new()),
            active_cancels: Arc::new(DashMap::new()),
            pending_approvals: Arc::new(DashMap::new()),
            events_tx,
        })
    }

    /// Zero-cost instant workspace switch (<2ms): reuses already-warm KB, LazyMcpBus,
    /// ExecdDaemon, ToolCache, HTTP client, SideChat, and skills without rebuilding FTS5/MCP!
    pub fn with_workspace(&self, workspace: Workspace) -> Arc<Self> {
        let mut next = self.clone_lightweight_handles();
        next.workspace = workspace;
        Arc::new(next)
    }

    /// Updates the active WSL distro on a lightweight runtime handle clone (<1ms).
    pub fn with_wsl_distro(&self, distro: String) -> Arc<Self> {
        let mut next = self.clone_lightweight_handles();
        next.config.shell.wsl_distro = distro;
        Arc::new(next)
    }

    /// Clones only lightweight `Arc` handles for zero-cost parallel tool execution in `JoinSet`.
    pub fn clone_lightweight_handles(&self) -> Self {
        Self {
            config: self.config.clone(),
            workspace: self.workspace.clone(),
            lazy_mcp: self.lazy_mcp.clone(),
            tool_cache: self.tool_cache.clone(),
            execd: self.execd.clone(),
            code_mode: self.code_mode.clone(),
            speculative: self.speculative.clone(),
            mcp_shield: self.mcp_shield.clone(),
            side_chat: self.side_chat.clone(),
            plan_cache: self.plan_cache.clone(),
            asset_tracker: self.asset_tracker.clone(),
            policy: self.policy.clone(),
            protocol: self.protocol.clone(),
            extension_catalog: self.extension_catalog.clone(),
            prompt_caches: self.prompt_caches.clone(),
            compactor: self.compactor.clone(),
            platform_isolation: self.platform_isolation.clone(),
            usage_db_path: self.usage_db_path.clone(),
            http: self.http.clone(),
            skills_dir: self.skills_dir.clone(),
            kb_dir: self.kb_dir.clone(),
            prompts_dir: self.prompts_dir.clone(),
            cached_skills_count: self.cached_skills_count.clone(),
            active_cancels: self.active_cancels.clone(),
            pending_approvals: self.pending_approvals.clone(),
            events_tx: self.events_tx.clone(),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<RuntimeEvent> {
        self.events_tx.subscribe()
    }

    pub fn emit(&self, ev: RuntimeEvent) {
        let _ = self.events_tx.send(ev);
    }

    pub fn open_store(&self) -> Result<GraphStore> {
        GraphStore::open(&self.workspace.graph_db_path()).context("open workspace GraphStore")
    }

    /// Returns the deterministic capability manifest for any surface (Desktop/CLI/Exec/Docker).
    pub fn capability_manifest(&self, surface: RuntimeClientSurface) -> RuntimeCapabilityManifest {
        let skills_count = *self.cached_skills_count.get_or_init(|| {
            let dirs = Self::collect_skill_dirs(&self.skills_dir);
            if !dirs.is_empty() {
                SkillRegistry::scan_dirs_deduped(&dirs)
                    .map(|r| r.len())
                    .unwrap_or(0)
            } else {
                0
            }
        });
        let mut servers: Vec<String> = self
            .lazy_mcp
            .statuses()
            .iter()
            .map(|s| s.name.clone())
            .collect();
        servers.sort();
        RuntimeCapabilityManifest {
            runtime_version: env!("CARGO_PKG_VERSION").to_string(),
            surface,
            prompt_runtime: "claude_6_layer_single_stack".to_string(),
            isolation_level: format!("{:?}", self.platform_isolation.isolation_level),
            builtin_skills_available: skills_count,
            builtin_mcp_servers: servers,
            jev_dual_lock_enabled: true,
            policy_grader_enabled: true,
            scope_guard_enabled: true,
            anti_honeypot_layers: 5,
            kb_collections: 5,
            lazy_mcp_enabled: true,
            read_only_cache_enabled: true,
            execd_enabled: true,
            core_primitives_count: LazyMcpBus::core_first_turn_tools().len(),
            max_subagent_concurrency: handler_swarm::orchestrator::MAX_SUBAGENT_CONCURRENCY,
        }
    }

    /// M9: Authoritative real full skills catalog (`skills/catalog` RPC & `/find-skill`).
    /// Merges builtin, artex, cyberstrike, pwn-re, recon, web, writeup-human-craft & installed skills,
    /// deduplicated by realpath with zero artificial `.slice(0, 6)` truncation.
    pub fn skills_catalog(
        &self,
        query: Option<&str>,
        category: Option<&str>,
        limit: Option<usize>,
    ) -> Vec<SkillCatalogItem> {
        let dirs = Self::collect_skill_dirs(&self.skills_dir);
        let Ok(reg) = SkillRegistry::scan_dirs_deduped(&dirs) else {
            return Vec::new();
        };
        let q = query.unwrap_or("").trim().to_ascii_lowercase();
        let cat_filter = category.unwrap_or("").trim().to_ascii_lowercase();
        let mut seen_real = BTreeSet::new();
        let mut out = Vec::new();

        for entry in reg.list() {
            let real = std::fs::canonicalize(&entry.skill_md_path)
                .unwrap_or_else(|_| entry.skill_md_path.clone());
            if !seen_real.insert(real.clone()) {
                continue;
            }
            let path_str = entry.skill_md_path.to_string_lossy().replace('\\', "/");
            let source = if path_str.contains("/skills/artex/") {
                "ARTEX".to_string()
            } else if path_str.contains("/skills/builtin/") {
                "内置".to_string()
            } else if path_str.contains("/.handler/skills/installed/") {
                "已安装".to_string()
            } else if path_str.contains("/skills/cyberstrike/") {
                "CyberStrike".to_string()
            } else {
                "内置".to_string()
            };
            let cat = if !entry.meta.category.trim().is_empty() {
                entry.meta.category.clone()
            } else if path_str.contains("/pwn-re/") {
                "pwn-re".to_string()
            } else if path_str.contains("/recon/") {
                "recon".to_string()
            } else if path_str.contains("/web/") {
                "web".to_string()
            } else {
                "general".to_string()
            };

            if !cat_filter.is_empty() && !cat.to_ascii_lowercase().contains(&cat_filter) {
                continue;
            }
            if !q.is_empty() {
                let hay = format!(
                    "{} {} {} {} {}",
                    entry.meta.name,
                    entry.meta.summary,
                    cat,
                    source,
                    entry.meta.triggers.join(" ")
                )
                .to_ascii_lowercase();
                if !hay.contains(&q) {
                    continue;
                }
            }

            out.push(SkillCatalogItem {
                slug: entry.meta.name.clone(),
                title: entry.meta.name.clone(),
                summary: entry.meta.summary.clone(),
                category: cat,
                source,
                requires_bins: entry.meta.requires_bins.clone(),
                tags: entry.meta.triggers.clone(),
                skill_md_path: real.to_string_lossy().to_string(),
                enabled: true,
            });
        }
        out.sort_by(|a, b| a.slug.cmp(&b.slug));
        if let Some(max_n) = limit.filter(|n| *n > 0) {
            out.truncate(max_n);
        }
        out
    }

    /// M9: Authoritative live MCP servers & tools catalog (`mcp/catalog` RPC & `/mcp`).
    pub fn mcp_catalog(&self) -> Vec<McpCatalogItem> {
        let all_tools = self.lazy_mcp.hub().list_tools();
        let mut out = Vec::new();
        for st in self.lazy_mcp.statuses() {
            let tools: Vec<McpCatalogToolItem> = all_tools
                .iter()
                .filter(|t| t.server_name == st.name)
                .map(|t| McpCatalogToolItem {
                    name: t.tool_name.clone(),
                    qualified_name: t.qualified_name.clone(),
                    description: t.description.clone(),
                    input_schema: t.input_schema.clone(),
                })
                .collect();
            let is_connected = st.state == McpServerState::Active;
            let status = match st.state {
                McpServerState::Active => "connected",
                McpServerState::SkippedOffline => "offline",
                McpServerState::Unavailable => "error",
            };
            out.push(McpCatalogItem {
                name: st.name.clone(),
                status: status.to_string(),
                connected: is_connected,
                tool_count: tools.len(),
                error: if is_connected { None } else { Some(st.reason.clone()) },
                tools,
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// M9: Authoritative live runtime tools catalog (`tools/catalog` RPC).
    pub fn tools_catalog(&self) -> Vec<ToolCatalogItem> {
        let mut out = Vec::new();
        let defs = crate::react::build_core_tool_definitions();
        if let Some(arr) = defs.as_array() {
            for item in arr {
                let Some(f) = item.get("function") else { continue };
                let name = f.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let desc = f.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let schema = f.get("parameters").cloned().unwrap_or_else(|| json!({}));
                let (read_only, conc, ceil) = match name.as_str() {
                    "read_file" | "list_dir" | "grep_files" | "mcp_search_schema"
                    | "verify_evidence" | "find_skill" | "load_skill" => {
                        (true, true, PermissionCeiling::ReadOnly)
                    }
                    "write_file" | "edit_file" | "record_finding" => {
                        (false, false, PermissionCeiling::WorkspaceWrite)
                    }
                    "run_shell" | "code_mode" => (false, false, PermissionCeiling::TopicBoundedExec),
                    _ => (false, false, PermissionCeiling::ScopedNetworkExec),
                };
                out.push(ToolCatalogItem {
                    name,
                    namespace: "builtin".to_string(),
                    source: "handler-runtime".to_string(),
                    description: desc,
                    read_only,
                    concurrency_safe: conc,
                    required_ceiling: format!("{ceil:?}"),
                    privilege_rank: ceil.privilege_rank(),
                    input_schema: schema,
                });
            }
        }
        for t in self.lazy_mcp.hub().list_tools() {
            out.push(ToolCatalogItem {
                name: t.qualified_name.clone(),
                namespace: t.server_name.clone(),
                source: "mcp".to_string(),
                description: t.description.clone(),
                read_only: false,
                concurrency_safe: false,
                required_ceiling: format!("{:?}", PermissionCeiling::ScopedNetworkExec),
                privilege_rank: PermissionCeiling::ScopedNetworkExec.privilege_rank(),
                input_schema: t.input_schema.clone(),
            });
        }
        out
    }

    /// Layer 6 `/context`: returns per-section prompt telemetry & cache-break status for `thread_id`.
    pub fn context_snapshot(&self, thread_id: &str) -> PromptContextSnapshot {
        if let Some(cache) = self.prompt_caches.get(thread_id) {
            if let Some(assembled) = cache.last_assembled() {
                return assembled.audit_snapshot();
            }
        }
        let dummy = handler_prompt::build_effective_system_prompt(
            &handler_prompt::EffectivePromptRequest::default(),
        );
        dummy.audit_snapshot()
    }

    /// Invalidates cached prompt sections on `/clear` or `/compact`.
    pub fn invalidate_prompt_cache(&self, thread_id: &str) {
        if let Some(mut cache) = self.prompt_caches.get_mut(thread_id) {
            cache.clear();
        }
    }

    /// M8: Persists a real LLM usage entry to `token_usage_ledger` in `<HANDLER_HOME>/handler.db`.
    pub fn record_token_usage(&self, entry: TokenUsageEntry) {
        if let Ok(store) = TokenUsageStore::open(&self.usage_db_path) {
            let _ = store.record(&entry);
        }
    }

    /// Starts a new persistent thread (stored in SQLite `GraphStore`) shared by CLI and Desktop.
    pub fn start_thread(&self, target: &str, goal: &str) -> Result<ThreadSummary> {
        let store = self.open_store()?;
        let run = RunRecord::new(target, goal, RunMode::OfflineSolo, "default");
        self.workspace.register_local_topic(&run.id, goal)?;
        self.workspace.ensure_task_work_dir(&run.id)?;
        store.create_run(&run)?;

        let project_mode = self.workspace.config().project_mode;
        self.emit(RuntimeEvent::ThreadStarted {
            thread_id: run.id.clone(),
            workspace_path: self.workspace.root().to_string_lossy().to_string(),
            project_mode,
        });

        Ok(ThreadSummary {
            thread_id: run.id,
            workspace_path: self.workspace.root().to_string_lossy().to_string(),
            project_mode,
            target: run.target,
            goal: run.goal,
            title: run.title,
            status: format!("{:?}", run.status).to_lowercase(),
            created_at: run.created_at,
        })
    }

    /// Resumes an existing thread by ID from the shared SQLite `GraphStore`.
    pub fn resume_thread(&self, thread_id: &str) -> Result<ThreadSummary> {
        let store = self.open_store()?;
        let run = store
            .get_run(thread_id)
            .with_context(|| format!("thread `{thread_id}` not found in workspace"))?;
        Ok(ThreadSummary {
            thread_id: run.id,
            workspace_path: self.workspace.root().to_string_lossy().to_string(),
            project_mode: self.workspace.config().project_mode,
            target: run.target,
            goal: run.goal,
            title: run.title,
            status: format!("{:?}", run.status).to_lowercase(),
            created_at: run.created_at,
        })
    }

    /// Renames a thread's display title in SQLite `GraphStore`.
    pub fn rename_thread(&self, thread_id: &str, title: &str) -> Result<()> {
        let clean = title.trim();
        if clean.is_empty() {
            return Ok(());
        }
        let store = self.open_store()?;
        store.rename_run(thread_id, clean)?;
        Ok(())
    }

    /// Lists recent threads from SQLite `GraphStore`.
    pub fn list_threads(&self) -> Result<Vec<ThreadSummary>> {
        let store = self.open_store()?;
        let runs = store.list_runs()?;
        let project_mode = self.workspace.config().project_mode;
        let ws_path = self.workspace.root().to_string_lossy().to_string();
        Ok(runs
            .into_iter()
            .map(|r| ThreadSummary {
                thread_id: r.id,
                workspace_path: ws_path.clone(),
                project_mode,
                target: r.target,
                goal: r.goal,
                title: r.title,
                status: format!("{:?}", r.status).to_lowercase(),
                created_at: r.created_at,
            })
            .collect())
    }

    /// Interrupts an in-flight turn immediately via its `CancellationToken`.
    pub fn interrupt_turn(&self, thread_id: &str, reason: &str) -> bool {
        if let Some((_, cancel)) = self.active_cancels.remove(thread_id) {
            cancel.cancel();
            self.emit(RuntimeEvent::TurnInterrupted {
                thread_id: thread_id.to_string(),
                turn_id: "active".to_string(),
                reason: reason.to_string(),
            });
            true
        } else {
            false
        }
    }

    /// Responds to a pending approval request.
    pub fn respond_approval(&self, approval_id: &str, decision: ApprovalDecision) -> bool {
        if let Some((_, tx)) = self.pending_approvals.remove(approval_id) {
            tx.send(decision).is_ok()
        } else {
            false
        }
    }

    /// Evaluates ScopeGuard for a target against the workspace `scope.md` and project mode.
    pub fn check_scope(&self, target: &str) -> ScopeDecision {
        let scope_md = self.workspace.root().join("scope.md");
        let raw = std::fs::read_to_string(&scope_md).unwrap_or_default();
        let guard = ScopeGuard::from_markdown(&raw);
        guard.check_target(self.workspace.config().project_mode, target)
    }

    /// Runs a tool through the unified v0.9.1 pipeline:
    /// `PolicyEngine` (immutable safety + ceiling + PreToolUse hooks + rewrite revalidation)
    /// -> `ReadOnlyToolCache` -> `LazyMcpBus` / `ExtensionCatalog` / `ExecdClient` / native FS
    /// -> `BlobExternalizer` (>20KB) & `ProtocolSessionStore` recording.
    pub async fn execute_tool_unified(
        &self,
        run_id: &str,
        tool_name: &str,
        args: Value,
        target_scope: &str,
    ) -> Result<(String, bool)> {
        let normalized_tool = normalize_runtime_tool_name(tool_name);
        let tool_name = normalized_tool.as_str();

        // 0. PolicyEngine admission gate (immutable safety, ceiling, PreToolUse hooks, rewrite revalidation)
        let action = match tool_name {
            "read_file" | "Read" | "list_dir" | "ListDir" | "grep_files" | "Grep"
            | "mcp_search_schema" | "verify_evidence" | "find_skill" | "load_skill" => {
                PolicyAction::Read
            }
            "write_file" | "Write" | "edit_file" | "Edit" | "record_finding" => PolicyAction::Write,
            "run_shell" | "code_mode" | "run_python" => PolicyAction::ExecLocal,
            _ => PolicyAction::NetworkEgress,
        };
        let canonical_resource = args
            .get("path")
            .or_else(|| args.get("slug"))
            .or_else(|| args.get("qualified_name"))
            .or_else(|| args.get("command"))
            .or_else(|| args.get("query"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(target_scope)
            .to_string();
        let snapshot = PermissionSnapshot {
            policy_revision: self.policy.current_revision(),
            mode: PermissionMode::ScopedAuto,
            ceiling: PermissionCeiling::ScopedNetworkExec,
            workspace_id: self.workspace.config().project_slug.clone(),
            topic_id: Some(run_id.to_string()),
            agent_id: "root".to_string(),
            approval_channel: ApprovalChannelState::InteractiveAvailable,
        };
        let eval_input = PolicyEvaluationInput {
            thread_id: run_id.to_string(),
            turn_id: "active".to_string(),
            tool_call_id: format!("tc_{}", uuid::Uuid::new_v4().simple()),
            tool_name: tool_name.to_string(),
            action,
            canonical_resource,
            argv: args
                .get("command")
                .and_then(|v| v.as_str())
                .map(|c| c.split_whitespace().map(ToString::to_string).collect())
                .unwrap_or_default(),
            args: args.clone(),
            network_destination: args
                .get("url")
                .and_then(|v| v.as_str())
                .map(ToString::to_string),
            snapshot,
        };
        let cancel = CancellationToken::new();
        let decision = self.policy.evaluate(eval_input, &cancel).await;
        if decision.kind == PolicyDecisionKind::Deny {
            return Err(anyhow!("policy denied `{tool_name}`: {}", decision.reason));
        }
        let args = decision.effective_args;

        // 0b. Live `scope.md` enforcement for Pentest/SRC/Audit modes (aligned with Desktop v0.9.16)
        if !matches!(
            tool_name,
            "read_file" | "Read" | "list_dir" | "ListDir" | "grep_files" | "Grep"
                | "find_skill" | "load_skill" | "mcp_search_schema" | "verify_evidence"
        ) && !self.workspace.is_ctf_project()
        {
            let scope_path = self.workspace.root().join("scope.md");
            if let Ok(raw_scope) = std::fs::read_to_string(&scope_path) {
                let guard = ScopeGuard::from_markdown(&raw_scope);
                let combined_arg = args.to_string();
                if let ScopeDecision::BlockedOutOfScope { target, reason } =
                    guard.check_command(self.workspace.config().project_mode, &combined_arg)
                {
                    return Err(anyhow!("scope.md blocked `{tool_name}` ({target}): {reason}"));
                }
            }
        }

        // 1. Content-addressed idempotent read-only cache check (0ms hit)
        if let Some(hit) = self.tool_cache.get(tool_name, &args, target_scope) {
            return Ok((hit.output, true));
        }

        // 2. Dispatch
        let output = match tool_name {
            "find_skill" => {
                let query = args.get("query").and_then(|v| v.as_str());
                let category = args.get("category").and_then(|v| v.as_str());
                let limit = args
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize)
                    .or(Some(20));
                let hits = self.skills_catalog(query, category, limit);
                let compact: Vec<Value> = hits
                    .into_iter()
                    .map(|s| {
                        json!({
                            "slug": s.slug,
                            "title": s.title,
                            "summary": s.summary,
                            "category": s.category,
                            "source": s.source,
                            "requires_bins": s.requires_bins,
                        })
                    })
                    .collect();
                serde_json::to_string_pretty(&json!({
                    "count": compact.len(),
                    "skills": compact,
                }))?
            }
            "load_skill" => {
                let slug = args
                    .get("slug")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("missing slug"))?;
                let section = args.get("section").and_then(|v| v.as_str());
                let body = {
                    let mut cat = self
                        .extension_catalog
                        .write()
                        .map_err(|_| anyhow!("extension catalog lock poisoned"))?;
                    cat.load_skill(
                        slug,
                        PermissionCeiling::ScopedNetworkExec,
                        PermissionCeiling::ReadOnly,
                    )
                    .map_err(|e| anyhow!("{e}"))?
                };
                if let Some(sec) = section.map(str::trim).filter(|s| !s.is_empty()) {
                    let needle = sec.to_ascii_lowercase();
                    let lines: Vec<&str> = body.lines().collect();
                    if let Some(start) = lines
                        .iter()
                        .position(|l| l.starts_with('#') && l.to_ascii_lowercase().contains(&needle))
                    {
                        let mut end = lines.len();
                        for (idx, line) in lines.iter().enumerate().skip(start + 1) {
                            if line.starts_with("## ") {
                                end = idx;
                                break;
                            }
                        }
                        lines[start..end].join("\n")
                    } else {
                        body
                    }
                } else {
                    body
                }
            }
            "mcp_search_schema" => {
                let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
                let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(8) as usize;
                let hits = self.lazy_mcp.search_schema(query, limit);
                serde_json::to_string_pretty(&hits)?
            }
            "mcp_call" => {
                let qn = args
                    .get("qualified_name")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("missing qualified_name"))?;
                let inner_args = args.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let action_id = format!("act_{}", &Uuid::new_v4().simple().to_string()[..8]);
                let artifacts_dir = self.workspace.run_artifacts_dir(run_id);
                let _ = std::fs::create_dir_all(&artifacts_dir);
                let (res, _us) = self
                    .lazy_mcp
                    .call_warm(qn, inner_args, run_id, &action_id, &artifacts_dir, 16 * 1024)
                    .await?;
                res.inline_text
            }
            "code_mode" | "run_python" => {
                let code = args
                    .get("code")
                    .or_else(|| args.get("script"))
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("missing code"))?;
                let timeout_secs = args.get("timeout_secs").and_then(|v| v.as_u64()).unwrap_or(30);
                let cwd = self.workspace.task_work_dir(run_id);
                let _ = std::fs::create_dir_all(&cwd);
                let res = self.code_mode.execute(code, Some(&cwd), timeout_secs, 12 * 1024).await?;
                let mut out = if res.stderr.trim().is_empty() {
                    res.stdout
                } else {
                    format!("{}\n[stderr]\n{}", res.stdout, res.stderr)
                };
                if let Some(enrich_block) = ZeroTurnEnricherChain::enrich(&out).format_block() {
                    out.push_str("\n\n");
                    out.push_str(&enrich_block);
                }
                out
            }
            "run_shell" => {
                let cmd = args
                    .get("command")
                    .or_else(|| args.get("cmd"))
                    .or_else(|| args.get("script"))
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("missing command"))?;
                let cwd = args
                    .get("cwd")
                    .and_then(|v| v.as_str())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| self.workspace.task_work_dir(run_id));
                let client = ExecdClient::in_process(self.execd.clone());
                let resp = client
                    .execute(ExecdRequest::shell(cmd, Some(&cwd)))
                    .await?;
                if !ReadOnlyToolCache::is_cacheable(tool_name, &args) {
                    self.tool_cache.bump_epoch(target_scope);
                }
                let mut out = resp.output;
                // L3 Zero-Turn Enricher chain (<5ms): CVE banner + JWT/HTTP framework + Binary quick triage
                if let Some(enrich_block) = ZeroTurnEnricherChain::enrich(&out).format_block() {
                    out.push_str("\n\n");
                    out.push_str(&enrich_block);
                }
                out
            }
            "read_file" | "Read" => {
                let rel = args
                    .get("path")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("missing path"))?;
                let full = self.resolve_scoped_path(run_id, rel)?;
                let raw = std::fs::read_to_string(&full)
                    .with_context(|| format!("read_file {}", full.display()))?;
                let start_line = args.get("start_line").and_then(|v| v.as_u64()).map(|n| n.max(1) as usize);
                let end_line = args.get("end_line").and_then(|v| v.as_u64()).map(|n| n as usize);
                if start_line.is_some() || end_line.is_some() {
                    let s = start_line.unwrap_or(1);
                    let lines: Vec<&str> = raw.lines().collect();
                    let e = end_line.unwrap_or(lines.len()).min(lines.len());
                    if s > lines.len() {
                        String::new()
                    } else {
                        lines[s - 1..e]
                            .iter()
                            .enumerate()
                            .map(|(i, l)| format!("{:>4} | {l}", s + i))
                            .collect::<Vec<_>>()
                            .join("\n")
                    }
                } else {
                    raw
                }
            }
            "write_file" | "Write" => {
                let rel = args
                    .get("path")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("missing path"))?;
                let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
                let full = self.resolve_scoped_path(run_id, rel)?;
                if let Some(parent) = full.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&full, content)?;
                // Invalidate read-only cache epoch on write!
                self.tool_cache.bump_epoch(target_scope);
                format!("wrote {} bytes to {}", content.len(), full.display())
            }
            "edit_file" | "Edit" => {
                let rel = args
                    .get("path")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("missing path"))?;
                let old_text = args
                    .get("target")
                    .or_else(|| args.get("old_text"))
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("missing target / old_text"))?;
                let new_text = args
                    .get("replacement")
                    .or_else(|| args.get("new_text"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let full = self.resolve_scoped_path(run_id, rel)?;
                let existing = std::fs::read_to_string(&full)
                    .with_context(|| format!("edit_file read {}", full.display()))?;
                if !existing.contains(old_text) {
                    return Err(anyhow!("edit_file target substring not found in {}", full.display()));
                }
                let updated = existing.replacen(old_text, new_text, 1);
                std::fs::write(&full, &updated)?;
                self.tool_cache.bump_epoch(target_scope);
                format!("edited {} ({} -> {} bytes)", full.display(), existing.len(), updated.len())
            }
            "list_dir" | "ListDir" => {
                let rel = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
                let full = if !self.workspace.is_ctf_project() && (rel == "." || rel.is_empty()) {
                    self.workspace.root().to_path_buf()
                } else {
                    self.resolve_scoped_path(run_id, rel)?
                };
                let mut rows = Vec::new();
                for entry in std::fs::read_dir(&full)
                    .with_context(|| format!("list_dir {}", full.display()))?
                    .flatten()
                {
                    let name = entry.file_name().to_string_lossy().to_string();
                    let meta = entry.metadata().ok();
                    let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                    rows.push(if is_dir {
                        format!("{name}/")
                    } else {
                        format!("{name} ({size}B)")
                    });
                }
                rows.sort();
                rows.join("\n")
            }
            "grep_files" | "Grep" => {
                let pattern = args
                    .get("pattern")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("missing pattern"))?;
                let rel = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
                let max_matches = args.get("max_matches").and_then(|v| v.as_u64()).unwrap_or(60) as usize;
                let root = if !self.workspace.is_ctf_project() && (rel == "." || rel.is_empty()) {
                    self.workspace.root().to_path_buf()
                } else {
                    self.resolve_scoped_path(run_id, rel)?
                };
                native_grep_files(&root, pattern, max_matches)
            }
            "verify_evidence" => {
                let rel = args
                    .get("evidence_path")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("missing evidence_path"))?;
                let regex = args.get("expected_regex").and_then(|v| v.as_str());
                let full = match self.resolve_scoped_path(run_id, rel) {
                    Err(err) if self.workspace.is_ctf_project() => return Err(err),
                    scoped => scoped.unwrap_or_else(|_| PathBuf::from(rel)),
                };
                let report = self.verify_evidence_jev(&full, regex)?;
                serde_json::to_string_pretty(&report)?
            }
            "record_finding" => {
                let title = args
                    .get("title")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| anyhow!("missing title"))?;
                let summary = args.get("summary").and_then(|v| v.as_str()).unwrap_or("");
                let ev_path = args.get("evidence_path").and_then(|v| v.as_str());
                let mut node = GraphNode::new(run_id, NodeType::Finding, title, summary);
                let mut jev_verified = false;
                let mut jev_sha: Option<String> = None;
                if let Some(ep) = ev_path {
                    node = node.with_evidence_path(ep);
                    let full = self
                        .resolve_scoped_path(run_id, ep)
                        .unwrap_or_else(|_| PathBuf::from(ep));
                    if let Ok(rep) = self.verify_evidence_jev(&full, None) {
                        jev_verified = rep.verified;
                        if !rep.evidence_sha256.is_empty() {
                            jev_sha = Some(rep.evidence_sha256);
                        }
                    }
                }
                node.verdict_status = Some(if jev_verified || jev_sha.is_some() {
                    handler_core::VerdictStatus::Confirmed
                } else {
                    handler_core::VerdictStatus::NeedsVerify
                });
                let node_id = node.id.clone();
                if let Ok(store) = self.open_store() {
                    store.insert_node(&node)?;
                }
                // Bridge confirmed finding into Claude TopicMemoryStore (`MEMORY.md` + `topics/*.md`)
                if node.verdict_status == Some(handler_core::VerdictStatus::Confirmed) {
                    let scope_id = self.workspace.config().project_slug.clone();
                    if let Ok(mem_store) = handler_memory::TopicMemoryStore::open(
                        scope_id.clone(),
                        self.workspace.root(),
                        handler_memory::MemoryIndexBudget::default(),
                    ) {
                        let _ = mem_store.write_note(
                            &scope_id,
                            &format!("finding-{}", &node_id[..node_id.len().min(12)]),
                            title,
                            &format!("{title}: {summary}"),
                            summary,
                            true,
                            jev_sha,
                        );
                    }
                }
                self.tool_cache.bump_epoch(target_scope);
                format!(
                    "recorded finding `{node_id}` (verdict={:?}): {title}",
                    node.verdict_status
                )
            }
            other if other.contains(':') => {
                let action_id = format!("act_{}", &Uuid::new_v4().simple().to_string()[..8]);
                let artifacts_dir = self.workspace.run_artifacts_dir(run_id);
                let _ = std::fs::create_dir_all(&artifacts_dir);
                let (res, _us) = self
                    .lazy_mcp
                    .call_warm(other, args.clone(), run_id, &action_id, &artifacts_dir, 16 * 1024)
                    .await?;
                res.inline_text
            }
            unknown => return Err(anyhow!("unsupported runtime tool: {unknown}")),
        };

        // 2b. Pentest/SRC-only L1 anti-honeypot output sanitization (strictly OFF in CTF mode!)
        let output = if !self.workspace.is_ctf_project()
            && matches!(tool_name, "run_shell" | "code_mode" | "run_python")
        {
            let l1 = scan_and_sanitize_l1(&output, Some(tool_name));
            if l1.has_threats() || l1.stripped_invisible_count > 0 {
                format!("[L1_ANTI_HONEYPOT_SANITIZED]\n{}", l1.sanitized_text)
            } else {
                l1.sanitized_text
            }
        } else {
            output
        };

        // 3. Externalize large outputs (>20KB) to `blobs/<sha256>` atomically before returning
        let final_output = if output.len() >= 20_000 {
            let run_dir = self.workspace.task_work_dir(run_id);
            if let Ok(ext) = BlobExternalizer::new(&run_dir) {
                if let Ok(Some(ptr)) = ext.externalize_if_large(&output, Some(0), 20_000) {
                    format!(
                        "{}\n\n[blob_pointer: {} ({} bytes)]",
                        output.chars().take(12_000).collect::<String>(),
                        ptr.rel_path,
                        ptr.byte_len
                    )
                } else {
                    output
                }
            } else {
                output
            }
        } else {
            output
        };

        // Record protocol item in ProtocolSessionStore for unified Thread/Turn/Item auditability
        let call_id = format!("tc_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
        let raw_hash = handler_core::sha256_hex(final_output.as_bytes());
        let _ = self.protocol.append_item(
            run_id,
            "active",
            match tool_name {
                "run_shell" | "code_mode" | "run_python" => ThreadItemPayload::CommandExecution {
                    tool_call_id: call_id.clone(),
                    attempt_id: format!("{call_id}:1"),
                    argv: vec![args
                        .get("command")
                        .or_else(|| args.get("code"))
                        .and_then(|v| v.as_str())
                        .unwrap_or(tool_name)
                        .chars()
                        .take(240)
                        .collect()],
                    exit_code: Some(0),
                    status: "succeeded".into(),
                    raw_output_hash: raw_hash,
                    blob_ref: None,
                },
                "write_file" | "Write" | "edit_file" | "Edit" => ThreadItemPayload::FileChange {
                    tool_call_id: call_id.clone(),
                    attempt_id: format!("{call_id}:1"),
                    path: args
                        .get("path")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    added_lines: 0,
                    removed_lines: 0,
                    checkpoint_id: None,
                },
                _ => ThreadItemPayload::McpToolCall {
                    tool_call_id: call_id.clone(),
                    attempt_id: format!("{call_id}:1"),
                    server_id: "handler-runtime".into(),
                    tool_name: tool_name.to_string(),
                    status: "succeeded".into(),
                    raw_output_hash: raw_hash,
                },
            },
            "succeeded",
        );

        // 4. Memoize pure read-only results
        let _ = self
            .tool_cache
            .put(tool_name, &args, target_scope, final_output.clone(), Some(0));
        Ok((final_output, false))
    }

    /// Deterministic JEV dual-lock verification (SHA-256 disk binding + L1 anti-honeypot scan + HardGateValidator).
    /// Guarantees identical verdict across Desktop, CLI TUI, `handler exec`, and Docker `bench-worker`.
    pub fn verify_evidence_jev(
        &self,
        evidence_path: &Path,
        expected_regex: Option<&str>,
    ) -> Result<JevCheckReport> {
        if !evidence_path.exists() {
            return Ok(JevCheckReport {
                verified: false,
                evidence_path: evidence_path.to_string_lossy().to_string(),
                evidence_sha256: String::new(),
                binding: None,
                reason: "evidence file does not exist on disk".to_string(),
                sanitized_preview: String::new(),
            });
        }
        let raw_bytes = std::fs::read(evidence_path)?;
        let raw_text = String::from_utf8_lossy(&raw_bytes).to_string();
        let (sha, _) = sha256_file_hex(evidence_path)?;
        // Mode-aware L1 sanitization: strictly Pentest/SRC only (never mutates intentional CTF evidence!)
        let clean_text = if self.workspace.is_ctf_project() {
            raw_text
        } else {
            scan_and_sanitize_l1(&raw_text, Some("evidence")).sanitized_text
        };
        let preview: String = clean_text.chars().take(4096).collect();

        let judge_req = JudgeRequest {
            hypothesis: "deterministic flag or exploitation proof".to_string(),
            success_criteria: expected_regex
                .unwrap_or("flag or deterministic proof")
                .to_string(),
            evidence_path: evidence_path.to_string_lossy().to_string(),
            http_diff: None,
            command_evidence: Some(CommandEvidence {
                command: "runtime_evidence_verify".to_string(),
                exit_code: Some(0),
                timed_out: false,
                output_preview: preview.clone(),
                expected_regex: expected_regex.map(|s| s.to_string()),
            }),
        };

        let validator = HardGateValidator;
        let outcome = validator.evaluate_deterministic(&judge_req)?;
        let (verified, reason) = match outcome {
            HardGateOutcome::Decided(Verdict::Confirmed { summary, .. }) => (true, summary),
            HardGateOutcome::Decided(Verdict::Rejected { reason }) => (false, reason),
            HardGateOutcome::Decided(other) => (false, format!("{other:?}")),
            HardGateOutcome::Ambiguous { reason } => (false, reason),
        };

        let binding = if verified {
            Some(JevVerdictBinding {
                jev_verdict_id: format!("jev_{}", &Uuid::new_v4().simple().to_string()[..10]),
                evidence_path: evidence_path.to_string_lossy().to_string(),
                evidence_sha256: sha.clone(),
                verified_at: chrono::Utc::now().to_rfc3339(),
                judge_source: "handler_runtime_jev_dual_lock".to_string(),
                summary: reason.clone(),
            })
        } else {
            None
        };

        Ok(JevCheckReport {
            verified,
            evidence_path: evidence_path.to_string_lossy().to_string(),
            evidence_sha256: sha,
            binding,
            reason,
            sanitized_preview: clean_text.chars().take(240).collect(),
        })
    }

    /// Executes a unified Codex-paradigm streaming ReAct turn (or deterministic JEV fast-path),
    /// emitting standard Codex App Server lifecycle events and persisting messages to shared SQLite.
    pub async fn run_turn(&self, req: TurnRequest) -> Result<TurnOutcome> {
        let turn_id = format!("turn_{}", &Uuid::new_v4().simple().to_string()[..8]);
        let cancel = CancellationToken::new();
        // Tier-1 adaptive conversation naming on first prompt if title is empty/placeholder
        if let Ok(store) = self.open_store() {
            let needs_title = store
                .get_run(&req.thread_id)
                .ok()
                .is_none_or(|r| handler_core::is_placeholder_title(r.title.as_deref()));
            if needs_title {
                let adaptive = handler_core::derive_adaptive_title(&req.prompt);
                let _ = store.rename_run(&req.thread_id, &adaptive);
            }
        }
        self.active_cancels
            .insert(req.thread_id.clone(), cancel.clone());

        self.emit(RuntimeEvent::TurnStarted {
            thread_id: req.thread_id.clone(),
            turn_id: turn_id.clone(),
            prompt: req.prompt.clone(),
        });

        let result = crate::react::run_streaming_react_turn(self, &req, &turn_id, cancel).await;
        self.active_cancels.remove(&req.thread_id);
        result
    }

    pub fn cache_stats(&self) -> ToolCacheStats {
        self.tool_cache.stats()
    }

    fn resolve_scoped_path(&self, run_id: &str, rel: &str) -> Result<PathBuf> {
        if self.workspace.is_ctf_project() {
            return Ok(self.workspace.topic_file(run_id, Path::new(rel))?);
        }
        let base = self.workspace.task_work_dir(run_id);
        let p = Path::new(rel);
        if p.is_absolute() {
            if p.starts_with(&base) || p.starts_with(self.workspace.root()) {
                return Ok(p.to_path_buf());
            }
            return Err(anyhow!("path `{rel}` escapes scoped workspace root"));
        }
        if rel.contains("..") {
            return Err(anyhow!("path traversal rejected: `{rel}`"));
        }
        let in_task = base.join(p);
        if in_task.exists() {
            return Ok(in_task);
        }
        let in_root = self.workspace.root().join(p);
        if in_root.exists() {
            return Ok(in_root);
        }
        Ok(in_task)
    }
}

/// Zero-subprocess native Rust recursive search (<1ms on typical workspaces).
fn native_grep_files(root: &Path, pattern: &str, max_matches: usize) -> String {
    let needle = pattern.to_ascii_lowercase();
    if needle.is_empty() {
        return String::new();
    }
    let mut hits = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if hits.len() >= max_matches {
            break;
        }
        if dir.is_file() {
            scan_file_for_grep(&dir, root, &needle, max_matches, &mut hits);
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if matches!(name.as_str(), ".git" | "target" | "node_modules" | ".handler") {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else if p.is_file() {
                let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
                if len <= 2 * 1024 * 1024 {
                    scan_file_for_grep(&p, root, &needle, max_matches, &mut hits);
                }
            }
            if hits.len() >= max_matches {
                break;
            }
        }
    }
    if hits.is_empty() {
        format!("(no matches for `{pattern}`)")
    } else {
        hits.join("\n")
    }
}

fn scan_file_for_grep(
    file: &Path,
    root: &Path,
    needle_lower: &str,
    max_matches: usize,
    hits: &mut Vec<String>,
) {
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    let rel = file.strip_prefix(root).unwrap_or(file).display();
    for (idx, line) in text.lines().enumerate() {
        if line.to_ascii_lowercase().contains(needle_lower) {
            hits.push(format!("{}:{}: {}", rel, idx + 1, line.trim()));
            if hits.len() >= max_matches {
                break;
            }
        }
    }
}
