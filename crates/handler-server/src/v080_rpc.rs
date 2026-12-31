//! M2-M8 Unified Single-Core JSON-RPC 2.0 Control Plane (`handler-server`).
//! Consumed identically by Desktop (Tauri/React) and CLI (`handler` subcommands/TUI).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use handler_core::agents_registry::{AgentRegistryManager, AgentUpdateInput, CreateCustomAgentInput};
use handler_core::artex_guard::{evaluate_shell_command, GuardPolicy};
use handler_core::orca_sync::{AgentPaneState, TerminalStateHub};
use handler_core::paths::{atomic_write_file, config_path, db_path};
use handler_core::pivot_ledger::{ConcurrencyController, HostPivotLedger};
use handler_core::SkillRegistry;
use handler_gateway::{ReplayPatch, UnifiedEgressProxy};
use handler_kb::{
    BackfillFindingInput, ExternalKbSourceKind, KbEntryDraft, KbEntryType, KbListFilter, KbTier,
    KnowledgeBaseStore,
};
use handler_store::{
    CreateScheduledJobInput, PentestStore, ScheduledJobsStore, TokenUsageEntry, TokenUsageStore,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Single-truth `<HANDLER_HOME>/config.toml` runtime document shared by CLI and Desktop.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnifiedV080Config {
    #[serde(default = "default_worker_count")]
    pub worker_count: usize,
    #[serde(default)]
    pub concurrency_limit_enabled: bool,
    #[serde(default = "default_true")]
    pub backpressure_enabled: bool,
    #[serde(default)]
    pub proxy_compat_path: bool,
    #[serde(default = "default_true")]
    pub proxy_enabled: bool,
    #[serde(default)]
    pub turbo_mode: bool,
    #[serde(default = "default_true")]
    pub sensitive_redline_enabled: bool,
    #[serde(default)]
    pub dump_prompts_enabled: bool,
    #[serde(default)]
    pub external_kb_paths: Vec<String>,
    #[serde(default)]
    pub revision: u64,
}

fn default_worker_count() -> usize { 100 }
fn default_true() -> bool { true }

impl Default for UnifiedV080Config {
    fn default() -> Self {
        Self {
            worker_count: 100,
            concurrency_limit_enabled: false,
            backpressure_enabled: true,
            proxy_compat_path: false,
            proxy_enabled: true,
            turbo_mode: false,
            sensitive_redline_enabled: true,
            dump_prompts_enabled: false,
            external_kb_paths: Vec::new(),
            revision: 1,
        }
    }
}

#[derive(Clone)]
pub struct V080ControlPlane {
    pub config_file: PathBuf,
    pub sqlite_file: PathBuf,
    pub kb: Arc<Mutex<KnowledgeBaseStore>>,
    pub pentest: Arc<Mutex<PentestStore>>,
    pub usage: Arc<Mutex<TokenUsageStore>>,
    pub scheduler: Arc<Mutex<ScheduledJobsStore>>,
    pub agents: Arc<AgentRegistryManager>,
    pub proxy: Arc<UnifiedEgressProxy>,
    pub guard_policy: Arc<RwLock<GuardPolicy>>,
    pub concurrency: Arc<ConcurrencyController>,
    pub terminal_hub: Arc<TerminalStateHub>,
    pub pivot_ledgers: Arc<RwLock<BTreeMap<String, HostPivotLedger>>>,
}

impl V080ControlPlane {
    pub fn open_default() -> Self {
        Self::open_at(config_path(), db_path(), None, None)
    }

    pub fn open_at(
        cfg_file: PathBuf,
        sqlite_file: PathBuf,
        overrides_dir: Option<PathBuf>,
        custom_dir: Option<PathBuf>,
    ) -> Self {
        let kb = KnowledgeBaseStore::open(&sqlite_file)
            .or_else(|_| KnowledgeBaseStore::open_in_memory())
            .expect("open handler-kb");
        let _ = kb.purge_legacy_prefixed_codes();
        if !kb.has_builtin_markdown_entries() {
            let kb_root_candidates = [
                PathBuf::from("kb"),
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kb"),
            ];
            for kb_root in kb_root_candidates {
                if kb_root.exists() {
                    let _ = kb.seed_from_builtin_markdown(&kb_root);
                    break;
                }
            }
        }
        if let Ok(st) = kb.stats() {
            if st.total < 80 {
                let candidates = [
                    PathBuf::from("kb/artex-taxonomy"),
                    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kb/artex-taxonomy"),
                ];
                for dir in candidates {
                    if dir.exists() {
                        let _ = kb.seed_from_artex_taxonomy(&dir, 40);
                        break;
                    }
                }
            }
        }
        // Auto-bridge user's mounted external KB root from `<HANDLER_HOME>/kb_config.json` (e.g. local Obsidian vault)
        if let Some(home_dir) = cfg_file.parent() {
            let kb_cfg_path = home_dir.join("kb_config.json");
            if let Ok(raw) = fs::read_to_string(&kb_cfg_path) {
                if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                    if let Some(raw_active_root) = val.get("active_root").and_then(|v| v.as_str()) {
                        let clean_root = raw_active_root
                            .strip_prefix(r"\\?\")
                            .unwrap_or(raw_active_root)
                            .trim();
                        let ext_path = PathBuf::from(clean_root);
                        let default_kb = home_dir.join("kb");
                        if ext_path.is_dir() && ext_path != default_kb {
                            let existing = kb.list_external_sources().unwrap_or_default();
                            if let Some(found) = existing.iter().find(|s| PathBuf::from(&s.location) == ext_path) {
                                // Fast SHA-256 sync backfills relative `asset_target` paths for image previews
                                let _ = kb.sync_external_source(&found.id);
                            } else {
                                let label = ext_path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .filter(|n| !n.is_empty())
                                    .unwrap_or("本地外部知识库");
                                let _ = kb.add_external_source(
                                    label,
                                    ExternalKbSourceKind::LocalDir,
                                    clean_root,
                                    1.2,
                                );
                            }
                        }
                    }
                }
            }
        }
        let pentest = PentestStore::open(&sqlite_file)
            .or_else(|_| PentestStore::open_in_memory())
            .expect("open pentest store");
        let usage = TokenUsageStore::open(&sqlite_file)
            .expect("open token usage store");
        let scheduler = ScheduledJobsStore::open(&sqlite_file)
            .expect("open scheduled jobs store");
        let agents = match (overrides_dir, custom_dir) {
            (Some(ov), Some(cu)) => AgentRegistryManager::new(ov, cu),
            _ => AgentRegistryManager::default(),
        };
        let cfg = Self::read_config_from(&cfg_file);
        let proxy = UnifiedEgressProxy::default();
        if cfg.proxy_compat_path {
            proxy.set_compat_path(None, true, "loaded from shared config.toml");
        }
        let mut policy = GuardPolicy::default();
        policy.turbo_mode = cfg.turbo_mode;
        policy.sensitive_redline_enabled = cfg.sensitive_redline_enabled;

        Self {
            config_file: cfg_file,
            sqlite_file,
            kb: Arc::new(Mutex::new(kb)),
            pentest: Arc::new(Mutex::new(pentest)),
            usage: Arc::new(Mutex::new(usage)),
            scheduler: Arc::new(Mutex::new(scheduler)),
            agents: Arc::new(agents),
            proxy: Arc::new(proxy),
            guard_policy: Arc::new(RwLock::new(policy)),
            concurrency: Arc::new(ConcurrencyController::new(cfg.worker_count)),
            terminal_hub: Arc::new(TerminalStateHub::new()),
            pivot_ledgers: Arc::new(RwLock::new(BTreeMap::new())),
        }
    }

    pub fn read_config_from(path: &Path) -> UnifiedV080Config {
        let Ok(raw) = fs::read_to_string(path) else {
            return UnifiedV080Config::default();
        };
        toml::from_str::<UnifiedV080Config>(&raw).unwrap_or_default()
    }

    pub fn load_config(&self) -> UnifiedV080Config {
        Self::read_config_from(&self.config_file)
    }

    pub fn save_config(&self, mut cfg: UnifiedV080Config) -> Result<UnifiedV080Config, String> {
        cfg.revision = cfg.revision.saturating_add(1);
        let encoded = toml::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
        atomic_write_file(&self.config_file, encoded.as_bytes()).map_err(|e| e.to_string())?;
        let _ = self.concurrency.set_worker_count(cfg.worker_count.min(100));
        if let Ok(mut gp) = self.guard_policy.write() {
            gp.turbo_mode = cfg.turbo_mode;
            gp.sensitive_redline_enabled = cfg.sensitive_redline_enabled;
        }
        self.proxy.set_compat_path(None, cfg.proxy_compat_path, "config.toml sync");
        Ok(cfg)
    }
}

impl V080ControlPlane {
    /// Handles all v0.8.0 unified RPC methods (`config/*`, `proxy/*`, `kb/*`, `agent/*`,
    /// `pentest/*`, `guard/*`, `concurrency/*`, `terminal/*`, `pivot/*`).
    /// Returns `None` if `method` is not in the v0.8.0 namespace.
    pub async fn dispatch_v080(&self, method: &str, params: &Value) -> Option<Result<Value, String>> {
        match method {
            "config/get" => Some(Ok(json!({
                "path": self.config_file.to_string_lossy(),
                "config": self.load_config()
            }))),
            "config/set" => {
                let mut cfg = self.load_config();
                if let Some(v) = params.get("worker_count").and_then(|v| v.as_u64()) {
                    cfg.worker_count = (v as usize).min(100);
                }
                if let Some(v) = params.get("concurrency_limit_enabled").and_then(|v| v.as_bool()) {
                    cfg.concurrency_limit_enabled = v;
                }
                if let Some(v) = params.get("proxy_compat_path").and_then(|v| v.as_bool()) {
                    cfg.proxy_compat_path = v;
                }
                if let Some(v) = params.get("proxy_enabled").and_then(|v| v.as_bool()) {
                    cfg.proxy_enabled = v;
                }
                if let Some(v) = params.get("turbo_mode").and_then(|v| v.as_bool()) {
                    cfg.turbo_mode = v;
                }
                if let Some(v) = params.get("sensitive_redline_enabled").and_then(|v| v.as_bool()) {
                    cfg.sensitive_redline_enabled = v;
                }
                if let Some(v) = params.get("backpressure_enabled").and_then(|v| v.as_bool()) {
                    cfg.backpressure_enabled = v;
                }
                if let Some(v) = params.get("dump_prompts_enabled").and_then(|v| v.as_bool()) {
                    cfg.dump_prompts_enabled = v;
                }
                if let Some(arr) = params.get("external_kb_paths").and_then(|v| v.as_array()) {
                    cfg.external_kb_paths = arr.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
                }
                Some(self.save_config(cfg).map(|c| json!({
                    "event": "handler://config_reloaded",
                    "path": self.config_file.to_string_lossy(),
                    "config": c
                })))
            }
            "proxy/status" => Some(Ok(serde_json::to_value(self.proxy.status()).unwrap_or(Value::Null))),
            "proxy/compat_path" => {
                let enabled = params.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                let task_id = params.get("task_id").and_then(|v| v.as_str());
                let reason = params.get("reason").and_then(|v| v.as_str()).unwrap_or("operator toggle");
                let audit = self.proxy.set_compat_path(task_id, enabled, reason);
                if task_id.is_none() {
                    let mut cfg = self.load_config();
                    cfg.proxy_compat_path = enabled;
                    let _ = self.save_config(cfg);
                }
                Some(Ok(json!({ "audit": audit, "status": self.proxy.status() })))
            }
            "proxy/exchanges" => {
                let pid = params.get("project_id").and_then(|v| v.as_str());
                Some(Ok(serde_json::to_value(self.proxy.list_exchanges(pid)).unwrap_or(Value::Null)))
            }
            "proxy/replay" => {
                let id = params.get("exchange_id").and_then(|v| v.as_str()).unwrap_or("");
                let patch: ReplayPatch = params
                    .get("patch")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                Some(
                    self.proxy
                        .replay_exchange(id, patch)
                        .await
                        .map(|d| serde_json::to_value(d).unwrap_or(Value::Null)),
                )
            }
            "kb/stats" => Some(self.kb.lock().unwrap().stats().map(|s| json!(s)).map_err(|e| e.to_string())),
            "kb/search" | "kb/list" => {
                let query_str = params
                    .get("query")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let filter = KbListFilter {
                    query: query_str.clone(),
                    category: params.get("category").and_then(|v| v.as_str()).map(str::to_string),
                    entry_type: params.get("entry_type").and_then(|v| v.as_str()).map(KbEntryType::parse),
                    tier: params.get("tier").and_then(|v| v.as_str()).map(KbTier::parse),
                    source_id: params.get("source_id").and_then(|v| v.as_str()).map(str::to_string),
                    only_verified: params.get("only_verified").and_then(|v| v.as_bool()).unwrap_or(false),
                    match_body: params.get("match_body").and_then(|v| v.as_bool()).unwrap_or(true),
                    limit: params.get("limit").and_then(|v| v.as_u64()).map(|n| n as usize),
                };
                let res = self.kb.lock().unwrap().list_and_search(&filter);
                match res {
                    Ok(mut entries) => {
                        if let Some(q) = query_str {
                            if entries.len() > 1 {
                                rerank_kb_entries_with_embedding_rrf(
                                    self.config_file.parent(),
                                    &q,
                                    &mut entries,
                                )
                                .await;
                            }
                        }
                        Some(Ok(json!(entries)))
                    }
                    Err(e) => Some(Err(e.to_string())),
                }
            }
            "kb/get" => {
                let code = params.get("code").and_then(|v| v.as_str()).unwrap_or("");
                let agent = params.get("record_agent_reuse").and_then(|v| v.as_bool()).unwrap_or(false);
                let task_ref = params.get("task_ref").and_then(|v| v.as_str());
                Some(self.kb.lock().unwrap().get_entry(code, agent, task_ref).map(|r| json!(r)).map_err(|e| e.to_string()))
            }
            "kb/upsert" => {
                let draft: Result<KbEntryDraft, _> = serde_json::from_value(params.clone());
                Some(draft.map_err(|e| e.to_string()).and_then(|d| {
                    self.kb.lock().unwrap().upsert_builtin_entry(d).map(|e| json!(e)).map_err(|e| e.to_string())
                }))
            }
            "kb/delete" => {
                let code = params.get("code").and_then(|v| v.as_str()).unwrap_or("");
                Some(self.kb.lock().unwrap().delete_entry(code).map(|ok| json!({ "deleted": ok })).map_err(|e| e.to_string()))
            }
            "kb/clone" => {
                let code = params.get("code").and_then(|v| v.as_str()).unwrap_or("");
                Some(self.kb.lock().unwrap().clone_to_builtin(code).map(|e| json!(e)).map_err(|e| e.to_string()))
            }
            "kb/preflight" => {
                let q = params.get("query").and_then(|v| v.as_str()).unwrap_or("");
                Some(self.kb.lock().unwrap().preflight_for_agent(q).map(|b| json!(b)).map_err(|e| e.to_string()))
            }
            "kb/export" => Some(self.kb.lock().unwrap().export_builtin_json().map(|j| json!({ "json": j })).map_err(|e| e.to_string())),
            "kb/import" => {
                let raw = params.get("json").and_then(|v| v.as_str()).unwrap_or("[]");
                Some(self.kb.lock().unwrap().import_entries_json(raw).map(|n| json!({ "imported": n })).map_err(|e| e.to_string()))
            }
            "kb/ext/list" => Some(self.kb.lock().unwrap().list_external_sources().map(|r| json!(r)).map_err(|e| e.to_string())),
            "kb/ext/add" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("External KB");
                let kind = ExternalKbSourceKind::parse(params.get("kind").and_then(|v| v.as_str()).unwrap_or("local_dir"));
                let loc = params.get("location").and_then(|v| v.as_str()).unwrap_or("");
                let w = params.get("bm25_weight").and_then(|v| v.as_f64()).unwrap_or(1.0);
                Some(self.kb.lock().unwrap().add_external_source(name, kind, loc, w).map(|s| json!(s)).map_err(|e| e.to_string()))
            }
            "kb/ext/toggle" => {
                let id = params.get("source_id").and_then(|v| v.as_str()).unwrap_or("");
                let en = params.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                Some(self.kb.lock().unwrap().set_external_source_enabled(id, en).map(|ok| json!({ "updated": ok })).map_err(|e| e.to_string()))
            }
            "kb/ext/weight" => {
                let id = params.get("source_id").and_then(|v| v.as_str()).unwrap_or("");
                let w = params.get("bm25_weight").and_then(|v| v.as_f64()).unwrap_or(1.0);
                Some(self.kb.lock().unwrap().set_external_source_weight(id, w).map(|ok| json!({ "updated": ok })).map_err(|e| e.to_string()))
            }
            "kb/ext/sync" => {
                let id = params.get("source_id").and_then(|v| v.as_str()).unwrap_or("");
                Some(self.kb.lock().unwrap().sync_external_source(id).map(|r| json!(r)).map_err(|e| e.to_string()))
            }
            "kb/ext/remove" => {
                let id = params.get("source_id").and_then(|v| v.as_str()).unwrap_or("");
                Some(self.kb.lock().unwrap().remove_external_source(id).map(|ok| json!({ "removed": ok })).map_err(|e| e.to_string()))
            }
            "agent/list" => Some(Ok(json!(self.agents.list_all()))),
            "agent/show" => {
                let slug = params.get("slug").and_then(|v| v.as_str()).unwrap_or("");
                Some(self.agents.get(slug).map(|a| json!(a)).ok_or_else(|| format!("agent '{slug}' not found")))
            }
            "agent/edit" => {
                let slug = params.get("slug").and_then(|v| v.as_str()).unwrap_or("");
                let patch: Result<AgentUpdateInput, _> = serde_json::from_value(params.get("patch").cloned().unwrap_or_else(|| params.clone()));
                Some(patch.map_err(|e| e.to_string()).and_then(|p| self.agents.update_agent(slug, p).map(|a| json!(a))))
            }
            "agent/reset" => {
                let slug = params.get("slug").and_then(|v| v.as_str()).unwrap_or("");
                Some(self.agents.reset_builtin(slug).map(|a| json!(a)))
            }
            "agent/clone" => {
                let src = params.get("source_slug").and_then(|v| v.as_str()).unwrap_or("");
                let new_slug = params.get("new_slug").and_then(|v| v.as_str()).unwrap_or("");
                let new_name = params.get("new_name").and_then(|v| v.as_str()).unwrap_or(new_slug);
                Some(self.agents.clone_to_custom(src, new_slug, new_name).map(|a| json!(a)))
            }
            "agent/create" => {
                let inp: Result<CreateCustomAgentInput, _> = serde_json::from_value(params.clone());
                Some(inp.map_err(|e| e.to_string()).and_then(|i| self.agents.create_custom(i).map(|a| json!(a))))
            }
            "agent/delete" => {
                let slug = params.get("slug").and_then(|v| v.as_str()).unwrap_or("");
                Some(self.agents.delete_custom(slug).map(|ok| json!({ "deleted": ok })))
            }
            "agent/preview" => {
                let slug = params.get("slug").and_then(|v| v.as_str()).unwrap_or("");
                let target = params.get("target").and_then(|v| v.as_str()).unwrap_or("api.example.test");
                let project = params.get("project").and_then(|v| v.as_str()).unwrap_or("default-src");
                let mode = params.get("mode").and_then(|v| v.as_str()).unwrap_or("src");
                Some(self.agents.render_prompt_preview(slug, target, project, mode).map(|r| json!({ "rendered": r })))
            }
            "pentest/dashboard" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                let tx_filter = if pid.trim().is_empty() || pid == "*" { None } else { Some(pid) };
                let tx_count = self.proxy.list_exchanges(tx_filter).len();
                Some(self.pentest.lock().unwrap().dashboard_snapshot(pid, tx_count).map(|d| json!(d)).map_err(|e| e.to_string()))
            }
            "pentest/graph" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                Some(self.pentest.lock().unwrap().graph_snapshot(pid).map(|g| json!(g)).map_err(|e| e.to_string()))
            }
            "pentest/company/add" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let scope = params.get("raw_scope").and_then(|v| v.as_str()).unwrap_or("");
                let res = self.pentest.lock().unwrap().add_company_with_scope(pid, name, scope).map_err(|e| e.to_string());
                if let Ok(ref cmp) = res {
                    for host in &cmp.egress_sync_targets {
                        self.proxy.add_scope_host(host);
                    }
                }
                Some(res.map(|c| json!(c)))
            }
            "pentest/company/list" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                Some(self.pentest.lock().unwrap().list_companies(pid).map(|r| json!(r)).map_err(|e| e.to_string()))
            }
            "pentest/asset/list" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                let at = params.get("asset_type").and_then(|v| v.as_str());
                Some(self.pentest.lock().unwrap().list_assets(pid, at).map(|r| json!(r)).map_err(|e| e.to_string()))
            }
            "pentest/asset/upsert" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                let at = params.get("asset_type").and_then(|v| v.as_str()).unwrap_or("subdomain");
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let val = params.get("value").and_then(|v| v.as_str()).unwrap_or(name);
                let in_scope = params.get("in_scope").and_then(|v| v.as_bool()).unwrap_or(true);
                let ts = params.get("test_status").and_then(|v| v.as_str()).unwrap_or("untested");
                let cid = params.get("company_id").and_then(|v| v.as_str()).map(str::to_string);
                let parent = params.get("parent_id").and_then(|v| v.as_str()).map(str::to_string);
                let tech: Vec<String> = params
                    .get("tech")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                Some(
                    self.pentest
                        .lock()
                        .unwrap()
                        .upsert_asset(pid, at, cid, parent, name, val, in_scope, ts, &tech)
                        .map(|a| json!(a))
                        .map_err(|e| e.to_string()),
                )
            }
            "pentest/task/list" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                let arch = params.get("archived").and_then(|v| v.as_bool());
                Some(self.pentest.lock().unwrap().list_tasks(pid, arch).map(|r| json!(r)).map_err(|e| e.to_string()))
            }
            "pentest/task/create" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("New Task");
                let desc = params.get("description").and_then(|v| v.as_str()).unwrap_or("");
                let target = params.get("target").and_then(|v| v.as_str()).unwrap_or("");
                let cat = params.get("category").and_then(|v| v.as_str()).unwrap_or("src");
                Some(self.pentest.lock().unwrap().create_task(pid, name, desc, target, cat).map(|t| json!(t)).map_err(|e| e.to_string()))
            }
            "pentest/task/star" => {
                let id = params.get("task_id").and_then(|v| v.as_str()).unwrap_or("");
                let starred = params.get("starred").and_then(|v| v.as_bool()).unwrap_or(true);
                Some(self.pentest.lock().unwrap().set_task_starred(id, starred).map(|ok| json!({ "updated": ok })).map_err(|e| e.to_string()))
            }
            "pentest/task/archive" => {
                let id = params.get("task_id").and_then(|v| v.as_str()).unwrap_or("");
                let archived = params.get("archived").and_then(|v| v.as_bool()).unwrap_or(true);
                Some(self.pentest.lock().unwrap().set_task_archived(id, archived).map(|ok| json!({ "updated": ok })).map_err(|e| e.to_string()))
            }
            "pentest/category/list" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                Some(self.pentest.lock().unwrap().list_task_categories(pid).map(|r| json!(r)).map_err(|e| e.to_string()))
            }
            "pentest/category/create" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                Some(self.pentest.lock().unwrap().create_task_category(pid, name).map(|c| json!(c)).map_err(|e| e.to_string()))
            }
            "pentest/category/rename" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                let cid = params.get("category_id").and_then(|v| v.as_str()).unwrap_or("");
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                Some(self.pentest.lock().unwrap().rename_task_category(pid, cid, name).map(|ok| json!({ "updated": ok })).map_err(|e| e.to_string()))
            }
            "pentest/category/delete" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                let cid = params.get("category_id").and_then(|v| v.as_str()).unwrap_or("");
                Some(self.pentest.lock().unwrap().delete_task_category(pid, cid).map(|ok| json!({ "deleted": ok })).map_err(|e| e.to_string()))
            }
            "pentest/finding/list" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                Some(self.pentest.lock().unwrap().list_findings(pid).map(|r| json!(r)).map_err(|e| e.to_string()))
            }
            "pentest/finding/create" => {
                let pid = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                let tid = params.get("task_id").and_then(|v| v.as_str()).unwrap_or("task-default");
                let aid = params.get("asset_id").and_then(|v| v.as_str()).map(str::to_string);
                let albl = params.get("asset_label").and_then(|v| v.as_str()).unwrap_or("");
                let sev = params.get("severity").and_then(|v| v.as_str()).unwrap_or("medium");
                let title = params.get("title").and_then(|v| v.as_str()).unwrap_or("Finding");
                let summary = params.get("summary").and_then(|v| v.as_str()).unwrap_or("");
                let cat = params.get("category").and_then(|v| v.as_str()).unwrap_or("web-injection");
                let cwe = params.get("cwe_cve").and_then(|v| v.as_str()).unwrap_or("");
                let tc = params.get("traffic_count").and_then(|v| v.as_i64()).unwrap_or(0);
                let ev: Vec<String> = params.get("evidence").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
                Some(self.pentest.lock().unwrap().upsert_finding(pid, tid, aid, albl, sev, title, summary, cat, cwe, tc, &ev).map(|f| json!(f)).map_err(|e| e.to_string()))
            }
            "pentest/finding/status" | "pentest/finding/retest" | "pentest/finding/deepen" => {
                let fid = params.get("finding_id").and_then(|v| v.as_str()).unwrap_or("");
                let status = if method == "pentest/finding/retest" {
                    params.get("status").and_then(|v| v.as_str()).unwrap_or("confirmed")
                } else if method == "pentest/finding/deepen" {
                    "investigating"
                } else {
                    params.get("status").and_then(|v| v.as_str()).unwrap_or("confirmed")
                };
                let verdict = params.get("retest_verdict").and_then(|v| v.as_str()).or_else(|| {
                    if method == "pentest/finding/retest" { Some("reproduced") } else { None }
                });
                let res = self.pentest.lock().unwrap().update_finding_status(fid, status, verdict).map_err(|e| e.to_string());
                let mut backfill = None;
                if let Ok(ref finding) = res {
                    if finding.status == "confirmed" || finding.retest_verdict.as_deref() == Some("reproduced") {
                        let outcome = self.kb.lock().unwrap().backfill_from_finding(BackfillFindingInput {
                            code: format!("finding-{}", finding.id),
                            title: finding.title.clone(),
                            category: finding.category.clone(),
                            product: finding.project_id.clone(),
                            cwe_cve: finding.cwe_cve.clone(),
                            summary: finding.summary.clone(),
                            body: format!("{}\n\nEvidence: {:?}", finding.summary, finding.evidence),
                            engagement: finding.project_id.clone(),
                            asset_target: if finding.asset_label.is_empty() { "target".into() } else { finding.asset_label.clone() },
                            verified: true,
                            verified_note: finding.retest_verdict.clone().unwrap_or_else(|| "confirmed_in_findings".into()),
                            tags: vec![finding.severity.clone(), finding.category.clone()],
                        });
                        backfill = outcome.ok();
                    }
                }
                Some(res.map(|f| json!({ "finding": f, "action": method, "kb_backfill": backfill })))
            }
            "pentest/finding/delete" => {
                let fid = params.get("finding_id").and_then(|v| v.as_str()).unwrap_or("");
                Some(self.pentest.lock().unwrap().delete_finding(fid).map(|ok| json!({ "deleted": ok })).map_err(|e| e.to_string()))
            }
            "guard/evaluate" => {
                let cmd = params.get("command").and_then(|v| v.as_str()).unwrap_or("");
                let policy = self.guard_policy.read().unwrap().clone();
                Some(Ok(json!(evaluate_shell_command(cmd, &policy))))
            }
            "guard/turbo" => {
                let enabled = params.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                self.guard_policy.write().unwrap().turbo_mode = enabled;
                let mut cfg = self.load_config();
                cfg.turbo_mode = enabled;
                let _ = self.save_config(cfg);
                Some(Ok(json!({ "turbo_mode": enabled })))
            }
            "concurrency/get" => {
                let cfg = self.load_config();
                Some(Ok(json!({
                    "worker_count": self.concurrency.current(),
                    "enabled": cfg.concurrency_limit_enabled,
                })))
            }
            "concurrency/set" => {
                let next = params.get("worker_count").and_then(|v| v.as_u64()).unwrap_or(16) as usize;
                let res = self.concurrency.set_worker_count(next);
                if res.is_ok() {
                    let mut cfg = self.load_config();
                    cfg.worker_count = next;
                    if let Some(en) = params.get("enabled").and_then(|v| v.as_bool()) {
                        cfg.concurrency_limit_enabled = en;
                    }
                    let _ = self.save_config(cfg);
                }
                Some(res.map(|ev| json!(ev)))
            }
            "terminal/snapshot" => Some(Ok(json!(self.terminal_hub.snapshot()))),
            "terminal/update_state" => {
                let pane_id = params.get("pane_id").and_then(|v| v.as_str()).unwrap_or("pane-1");
                let state_str = params.get("state").and_then(|v| v.as_str()).unwrap_or("idle");
                let state = match state_str {
                    "working" => AgentPaneState::Working,
                    "waiting_input" => AgentPaneState::WaitingInput,
                    "done" => AgentPaneState::Done,
                    "failed" => AgentPaneState::Failed,
                    _ => AgentPaneState::Idle,
                };
                if self.terminal_hub.snapshot().iter().all(|p| p.pane_id != pane_id) {
                    let cli = params.get("cli_name").and_then(|v| v.as_str()).unwrap_or("cli");
                    let tid = params.get("task_id").and_then(|v| v.as_str()).map(str::to_string);
                    self.terminal_hub.register_pane(pane_id, tid, cli, true);
                }
                let exit = params.get("exit_code").and_then(|v| v.as_i64()).map(|c| c as i32);
                Some(Ok(json!(self.terminal_hub.apply_hook_state(pane_id, state, exit))))
            }
            // M7: Unified authoritative agent identity catalog
            "agent/catalog" => {
                let agents = self.agents.list_all();
                let palette = |slug: &str| -> &'static str {
                    match slug {
                        "mainagent" | "coordinator" => "#d97757",
                        "goals" | "planner" => "#60a5fa",
                        "worker" => "#34d399",
                        "judge" => "#f59e0b",
                        "reviewer" => "#a78bfa",
                        "pentest" | "web_auditor" => "#f43f5e",
                        "recon" => "#38bdf8",
                        "pwn_reverse" => "#fb923c",
                        "crypto_decoder" => "#c084fc",
                        "ai_security_auditor" => "#2dd4bf",
                        "reporter" => "#94a3b8",
                        "retester" => "#4ade80",
                        _ => "#b4b2a9",
                    }
                };
                let items: Vec<Value> = agents
                    .into_iter()
                    .map(|a| {
                        let prompt_bytes = a.system_prompt.len();
                        json!({
                            "slug": a.slug,
                            "display_name": a.name,
                            "icon_id": a.icon,
                            "accent_color": palette(&a.slug),
                            "summary": a.summary,
                            "group": a.group,
                            "is_builtin": a.is_builtin,
                            "is_modified": a.is_modified,
                            "bound_model": a.model_binding,
                            "mcp_servers": a.mcp_servers,
                            "preloaded_skills": a.preloaded_skills,
                            "allowed_tools": a.allowed_tools,
                            "prompt_bytes": prompt_bytes,
                            "current_version": a.current_version,
                        })
                    })
                    .collect();
                Some(Ok(json!({ "agents": items })))
            }
            // M8: Token Usage Ledger RPCs
            "usage/record" => {
                let entry: TokenUsageEntry = match serde_json::from_value(params.clone()) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(format!("invalid usage entry: {e}"))),
                };
                let store = self.usage.lock().map_err(|e| e.to_string());
                Some(store.and_then(|s| s.record(&entry).map_err(|e| e.to_string()).map(|id| json!({ "id": id }))))
            }
            "usage/project_summary" => {
                let pid = params
                    .get("project_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("*");
                let range = params.get("range").and_then(|v| v.as_str());
                let start_date = params.get("start_date").and_then(|v| v.as_str());
                let end_date = params.get("end_date").and_then(|v| v.as_str());
                let tz_offset_minutes = params
                    .get("tz_offset_minutes")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0) as i32;
                let store = self.usage.lock().map_err(|e| e.to_string());
                Some(store.and_then(|s| {
                    s.project_summary_with_bounds_tz(
                        pid,
                        range,
                        start_date,
                        end_date,
                        tz_offset_minutes,
                    )
                        .map_err(|e| e.to_string())
                        .map(|sum| serde_json::to_value(sum).unwrap_or(Value::Null))
                }))
            }
            "usage/run_summary" => {
                let rid = params
                    .get("run_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if rid.is_empty() {
                    return Some(Err("missing params.run_id".into()));
                }
                let store = self.usage.lock().map_err(|e| e.to_string());
                Some(store.and_then(|s| {
                    s.run_summary(rid)
                        .map_err(|e| e.to_string())
                        .map(|sum| serde_json::to_value(sum).unwrap_or(Value::Null))
                }))
            }
            // M9: Authoritative Skills Catalog (full real installed/builtin skills, zero 6-item cap)
            "skills/catalog" => {
                let q = params.get("query").and_then(|v| v.as_str()).unwrap_or("").trim().to_ascii_lowercase();
                let cat_f = params.get("category").and_then(|v| v.as_str()).unwrap_or("").trim().to_ascii_lowercase();
                let limit = params.get("limit").and_then(|v| v.as_u64()).map(|n| n as usize);
                let mut dirs = Vec::new();
                for cand in [
                    PathBuf::from("skills"),
                    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../skills"),
                ] {
                    if cand.is_dir() {
                        dirs.push(cand);
                        break;
                    }
                }
                if let Some(home) = self.config_file.parent() {
                    let inst = home.join("skills").join("installed");
                    if inst.is_dir() {
                        dirs.push(inst);
                    }
                    let root_s = home.join("skills");
                    if root_s.is_dir() {
                        dirs.push(root_s);
                    }
                }
                let mut seen = std::collections::BTreeSet::new();
                let mut items = Vec::new();
                if let Ok(reg) = SkillRegistry::scan_dirs_deduped(&dirs) {
                    for e in reg.list() {
                        let real = fs::canonicalize(&e.skill_md_path)
                            .unwrap_or_else(|_| e.skill_md_path.clone());
                        if !seen.insert(real.clone()) {
                            continue;
                        }
                        let pstr = e.skill_md_path.to_string_lossy().replace('\\', "/");
                        let source = if pstr.contains("/skills/artex/") {
                            "ARTEX"
                        } else if pstr.contains("/skills/installed/") {
                            "已安装"
                        } else if pstr.contains("/skills/cyberstrike/") {
                            "CyberStrike"
                        } else {
                            "内置"
                        };
                        let cat = if !e.meta.category.trim().is_empty() {
                            e.meta.category.as_str()
                        } else if pstr.contains("/pwn-re/") {
                            "pwn-re"
                        } else if pstr.contains("/recon/") {
                            "recon"
                        } else if pstr.contains("/web/") {
                            "web"
                        } else {
                            "general"
                        };
                        if !cat_f.is_empty() && !cat.to_ascii_lowercase().contains(&cat_f) {
                            continue;
                        }
                        if !q.is_empty() {
                            let hay = format!("{} {} {} {} {}", e.meta.name, e.meta.summary, cat, source, e.meta.triggers.join(" "))
                                .to_ascii_lowercase();
                            if !hay.contains(&q) {
                                continue;
                            }
                        }
                        items.push(json!({
                            "slug": e.meta.name,
                            "title": e.meta.name,
                            "summary": e.meta.summary,
                            "category": cat,
                            "source": source,
                            "requires_bins": e.meta.requires_bins,
                            "tags": e.meta.triggers,
                            "skill_md_path": real.to_string_lossy(),
                            "enabled": true,
                        }));
                    }
                }
                items.sort_by(|a, b| {
                    a.get("slug").and_then(|v| v.as_str()).unwrap_or("")
                        .cmp(b.get("slug").and_then(|v| v.as_str()).unwrap_or(""))
                });
                let total = items.len();
                if let Some(lim) = limit.filter(|n| *n > 0) {
                    items.truncate(lim);
                }
                Some(Ok(json!({ "total": total, "skills": items })))
            }
            "skills/load" => {
                let slug = params.get("slug").and_then(|v| v.as_str()).unwrap_or("").trim();
                if slug.is_empty() {
                    return Some(Err("missing params.slug".into()));
                }
                let mut dirs = Vec::new();
                for cand in [
                    PathBuf::from("skills"),
                    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../skills"),
                ] {
                    if cand.is_dir() {
                        dirs.push(cand);
                        break;
                    }
                }
                if let Some(home) = self.config_file.parent() {
                    let root_s = home.join("skills");
                    if root_s.is_dir() {
                        dirs.push(root_s);
                    }
                }
                match SkillRegistry::scan_dirs_deduped(&dirs)
                    .ok()
                    .and_then(|reg| reg.get_index(slug).cloned())
                {
                    Some(entry) => match fs::read_to_string(&entry.skill_md_path) {
                        Ok(body) => Some(Ok(json!({
                            "slug": entry.meta.name,
                            "summary": entry.meta.summary,
                            "path": entry.skill_md_path.to_string_lossy(),
                            "content": body,
                        }))),
                        Err(e) => Some(Err(format!("failed reading skill {slug}: {e}"))),
                    },
                    None => Some(Err(format!("skill not found: {slug}"))),
                }
            }
            // M5 §6.5: Scheduled Jobs RPCs
            "scheduler/list" => {
                let store = self.scheduler.lock().map_err(|e| e.to_string());
                Some(store.and_then(|s| {
                    s.list()
                        .map_err(|e| e.to_string())
                        .map(|jobs| json!({ "jobs": jobs }))
                }))
            }
            "scheduler/create" => {
                let input: CreateScheduledJobInput = match serde_json::from_value(params.clone()) {
                    Ok(v) => v,
                    Err(e) => return Some(Err(format!("invalid scheduled job input: {e}"))),
                };
                let store = self.scheduler.lock().map_err(|e| e.to_string());
                Some(store.and_then(|s| {
                    s.create(input)
                        .map_err(|e| e.to_string())
                        .map(|job| serde_json::to_value(job).unwrap_or(Value::Null))
                }))
            }
            "scheduler/toggle" => {
                let id = params.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let enabled = params.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                let store = self.scheduler.lock().map_err(|e| e.to_string());
                Some(store.and_then(|s| {
                    s.set_enabled(id, enabled)
                        .map_err(|e| e.to_string())
                        .map(|ok| json!({ "updated": ok, "id": id, "enabled": enabled }))
                }))
            }
            "scheduler/delete" => {
                let id = params.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let store = self.scheduler.lock().map_err(|e| e.to_string());
                Some(store.and_then(|s| {
                    s.delete(id)
                        .map_err(|e| e.to_string())
                        .map(|ok| json!({ "deleted": ok, "id": id }))
                }))
            }
            "scheduler/run_now" => {
                let id = params.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let store = self.scheduler.lock().map_err(|e| e.to_string());
                Some(store.and_then(|s| {
                    s.record_execution(id, "queued_restricted", "Manual trigger queued with restricted_ask policy")
                        .map_err(|e| e.to_string())
                        .map(|ok| json!({ "triggered": ok, "id": id, "status": "queued_restricted" }))
                }))
            }
            // M5 §6.3: ScopeSentry, Security Guard Rules, Scope Redlines, and Extended System Settings
            "scopesentry/config/get" => {
                let path = self.config_file.parent().unwrap_or(Path::new(".")).join("scopesentry.json");
                let val: Value = fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| json!({
                        "mcp_url": "",
                        "api_key": "",
                        "connected": false,
                        "last_sync_at": null,
                        "synced_count": 0
                    }));
                Some(Ok(val))
            }
            "scopesentry/config/set" => {
                let path = self.config_file.parent().unwrap_or(Path::new(".")).join("scopesentry.json");
                let encoded = serde_json::to_string_pretty(params).unwrap_or_else(|_| "{}".into());
                Some(atomic_write_file(&path, encoded.as_bytes()).map_err(|e| e.to_string()).map(|_| params.clone()))
            }
            "scopesentry/sync" => {
                let project_id = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("default");
                let path = self.config_file.parent().unwrap_or(Path::new(".")).join("scopesentry.json");
                let cfg: Value = fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| json!({}));
                let url = cfg.get("mcp_url").and_then(|v| v.as_str()).unwrap_or("").trim();
                if url.is_empty() {
                    return Some(Ok(json!({
                        "ok": false,
                        "project_id": project_id,
                        "synced_assets": 0,
                        "message": "请先配置 ScopeSentry MCP URL 与 API Key 后再执行同步。"
                    })));
                }
                let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(8)).build();
                match client {
                    Ok(c) => {
                        let mut rb = c.get(url);
                        if let Some(key) = cfg.get("api_key").and_then(|v| v.as_str()).filter(|k| !k.trim().is_empty()) {
                            rb = rb.header("Authorization", format!("Bearer {}", key.trim()));
                        }
                        match rb.send().await {
                            Ok(resp) if resp.status().is_success() => {
                                Some(Ok(json!({
                                    "ok": true,
                                    "project_id": project_id,
                                    "synced_assets": 0,
                                    "status_code": resp.status().as_u16(),
                                    "synced_at": chrono::Utc::now().to_rfc3339(),
                                    "message": "已连通 ScopeSentry 端点并完成同步检查。"
                                })))
                            }
                            Ok(resp) => Some(Ok(json!({
                                "ok": false,
                                "project_id": project_id,
                                "synced_assets": 0,
                                "status_code": resp.status().as_u16(),
                                "message": format!("ScopeSentry 返回 HTTP {}", resp.status())
                            }))),
                            Err(e) => Some(Ok(json!({
                                "ok": false,
                                "project_id": project_id,
                                "synced_assets": 0,
                                "message": format!("无法连接 ScopeSentry: {e}")
                            }))),
                        }
                    }
                    Err(e) => Some(Err(e.to_string())),
                }
            }
            "scope/rules/list" => {
                let path = self.config_file.parent().unwrap_or(Path::new(".")).join("scope_rules.json");
                let mut val: Value = fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| json!({
                        "default_redlines": [".edu.cn", ".gov.cn", ".edu", ".gov"],
                        "deny_rules": [],
                        "allow_rules": []
                    }));
                // Bidirectionally merge active `<workspace>/scope.md` rules when workspace_path is supplied
                if let Some(ws_path) = params.get("workspace_path").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    let scope_md_path = Path::new(ws_path).join("scope.md");
                    if let Ok(md) = fs::read_to_string(&scope_md_path) {
                        let guard = handler_core::ScopeGuard::from_markdown(&md);
                        let mut allow: Vec<String> = val.get("allow_rules").and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
                            .unwrap_or_default();
                        let mut deny: Vec<String> = val.get("deny_rules").and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
                            .unwrap_or_default();
                        for h in &guard.config.in_scope_hosts {
                            if !allow.iter().any(|x| x.eq_ignore_ascii_case(h)) {
                                allow.push(h.clone());
                            }
                        }
                        for h in &guard.config.out_of_scope_hosts {
                            if !deny.iter().any(|x| x.eq_ignore_ascii_case(h)) {
                                deny.push(h.clone());
                            }
                        }
                        if let Some(obj) = val.as_object_mut() {
                            obj.insert("allow_rules".into(), json!(allow));
                            obj.insert("deny_rules".into(), json!(deny));
                            obj.insert("scope_md_synced".into(), json!(true));
                        }
                    }
                }
                Some(Ok(val))
            }
            "scope/rules/upsert" => {
                let path = self.config_file.parent().unwrap_or(Path::new(".")).join("scope_rules.json");
                let encoded = serde_json::to_string_pretty(params).unwrap_or_else(|_| "{}".into());
                // Also sync allow/deny updates back into `<workspace>/scope.md` when provided
                if let Some(ws_path) = params.get("workspace_path").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    let scope_md_path = Path::new(ws_path).join("scope.md");
                    let allow: Vec<String> = params.get("allow_rules").and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
                        .unwrap_or_default();
                    let deny: Vec<String> = params.get("deny_rules").and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
                        .unwrap_or_default();
                    let mut md = String::from("# Scope Authorization (Synced with Guard Policies)\n\n## In-Scope\n");
                    for a in &allow {
                        md.push_str(&format!("- {a}\n"));
                    }
                    md.push_str("\n## Out-of-Scope\n");
                    for d in &deny {
                        md.push_str(&format!("- {d}\n"));
                    }
                    let _ = atomic_write_file(&scope_md_path, md.as_bytes());
                }
                Some(atomic_write_file(&path, encoded.as_bytes()).map_err(|e| e.to_string()).map(|_| params.clone()))
            }
            "guard/rules/list" => {
                let path = self.config_file.parent().unwrap_or(Path::new(".")).join("guard_rules.json");
                let val: Value = fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| json!({
                        "rules": [
                            { "id": "pol_rm_rf", "name": "阻断递归删除根目录/高危破坏命令", "pattern": "rm -rf /", "risk": "critical", "action": "deny", "enabled": true, "builtin": true },
                            { "id": "pol_gov_edu", "name": "敏感教育与政务红线 (.edu.cn/.gov.cn/.edu/.gov)", "pattern": "*.gov.*|*.edu.*", "risk": "critical", "action": "deny", "enabled": true, "builtin": true },
                            { "id": "pol_scope_ro", "name": "scope.md 与 policy.json 只读防篡改", "pattern": "scope.md|policy.json", "risk": "high", "action": "deny", "enabled": true, "builtin": true },
                            { "id": "pol_reverse_shell", "name": "禁止交互式反弹 Shell 与持久化后门", "pattern": "bash -i|nc -e|/dev/tcp", "risk": "high", "action": "ask", "enabled": true, "builtin": true },
                            { "id": "pol_bulk_dump", "name": "禁止全量脱库导出 (mysqldump/pg_dump)", "pattern": "mysqldump|pg_dump|mongoexport", "risk": "high", "action": "ask", "enabled": true, "builtin": true },
                            { "id": "pol_dos_flood", "name": "禁止高并发压测与拒绝服务攻击", "pattern": "hping3|wrk -c|ab -n", "risk": "high", "action": "deny", "enabled": true, "builtin": true }
                        ]
                    }));
                Some(Ok(val))
            }
            "guard/rules/upsert" => {
                let path = self.config_file.parent().unwrap_or(Path::new(".")).join("guard_rules.json");
                let encoded = serde_json::to_string_pretty(params).unwrap_or_else(|_| "{}".into());
                Some(atomic_write_file(&path, encoded.as_bytes()).map_err(|e| e.to_string()).map(|_| params.clone()))
            }
            "guard/approvals/list" => {
                let path = self.config_file.parent().unwrap_or(Path::new(".")).join("approval_audit.json");
                let val: Value = fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| json!({ "approvals": [] }));
                Some(Ok(val))
            }
            "config/system_settings/get" => {
                let path = self.config_file.parent().unwrap_or(Path::new(".")).join("system_settings_v091.json");
                let val: Value = fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| json!({
                        "upstream_proxy": "",
                        "traffic_retention_days": 14,
                        "traffic_filter_mime": "text/html,application/json,application/xml,text/plain",
                        "anti_noise_enabled": true,
                        "dnslog_domain": "",
                        "interactsh_server": "",
                        "interactsh_token": "",
                        "webhook_url": "",
                        "feishu_webhook": "",
                        "dingtalk_webhook": "",
                        "wecom_webhook": "",
                        "notify_on_confirmed": true,
                        "notify_on_approval": true,
                        "scheduled_default_policy": "restricted_ask"
                    }));
                Some(Ok(val))
            }
            "config/system_settings/set" => {
                let path = self.config_file.parent().unwrap_or(Path::new(".")).join("system_settings_v091.json");
                let encoded = serde_json::to_string_pretty(params).unwrap_or_else(|_| "{}".into());
                Some(atomic_write_file(&path, encoded.as_bytes()).map_err(|e| e.to_string()).map(|_| params.clone()))
            }
            "proxy/config/get" => {
                let base_dir = self.config_file.parent().unwrap_or(Path::new("."));
                let path = base_dir.join("proxy_pool_config.json");
                let mut val: Value = fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| {
                        // Seed initial global_proxy from system_settings_v091.json if present
                        let sys_p = base_dir.join("system_settings_v091.json");
                        let existing_up = fs::read_to_string(&sys_p)
                            .ok()
                            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                            .and_then(|v| v.get("upstream_proxy").and_then(Value::as_str).map(ToString::to_string))
                            .unwrap_or_default();
                        json!({
                            "global_proxy": existing_up,
                            "active_pool_id": Value::Null,
                            "echo_url": "",
                            "entries": []
                        })
                    });
                // Redact stored raw addresses in pool entries when returning to UI (ARTEX write-only credential rule)
                if let Some(entries) = val.get_mut("entries").and_then(Value::as_array_mut) {
                    for ent in entries.iter_mut() {
                        if let Some(addr) = ent.get("address").and_then(Value::as_str).map(ToString::to_string) {
                            let has_auth = addr.contains('@');
                            let masked = mask_proxy_address(&addr);
                            if let Some(obj) = ent.as_object_mut() {
                                obj.insert("address_masked".into(), json!(masked));
                                obj.insert("has_credentials".into(), json!(has_auth));
                                obj.remove("address");
                            }
                        }
                    }
                }
                Some(Ok(val))
            }
            "proxy/config/set" => {
                let base_dir = self.config_file.parent().unwrap_or(Path::new("."));
                let path = base_dir.join("proxy_pool_config.json");
                let mut stored: Value = fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| json!({
                        "global_proxy": "",
                        "active_pool_id": Value::Null,
                        "echo_url": "",
                        "entries": []
                    }));
                let action = params.get("action").and_then(Value::as_str).unwrap_or("save_global");
                match action {
                    "save_global" => {
                        let gp = params.get("global_proxy").and_then(Value::as_str).unwrap_or("").trim().to_string();
                        if !gp.is_empty() && !(gp.starts_with("http://") || gp.starts_with("https://") || gp.starts_with("socks5://") || gp.starts_with("socks5h://")) {
                            return Some(Err("代理地址必须以 http://、https:// 或 socks5:// 开头".into()));
                        }
                        stored["global_proxy"] = json!(gp);
                        // ARTEX contract: manually saving global_proxy deactivates proxy pool selection
                        stored["active_pool_id"] = Value::Null;
                    }
                    "save_echo_url" => {
                        let eu = params.get("echo_url").and_then(Value::as_str).unwrap_or("").trim().to_string();
                        stored["echo_url"] = json!(eu);
                    }
                    "add_entry" => {
                        let label = params.get("label").and_then(Value::as_str).unwrap_or("").trim().to_string();
                        let addr = params.get("address").and_then(Value::as_str).unwrap_or("").trim().to_string();
                        if label.is_empty() || addr.is_empty() {
                            return Some(Err("标签与代理地址均不能为空".into()));
                        }
                        if !(addr.starts_with("http://") || addr.starts_with("https://") || addr.starts_with("socks5://") || addr.starts_with("socks5h://")) {
                            return Some(Err("代理地址必须以 http://、https:// 或 socks5:// 开头".into()));
                        }
                        let id = format!("px_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
                        let entries = stored.get_mut("entries").and_then(Value::as_array_mut);
                        if let Some(arr) = entries {
                            arr.push(json!({
                                "id": id,
                                "label": label,
                                "address": addr,
                                "last_ok": Value::Null,
                                "exit_ip": Value::Null,
                                "latency_ms": Value::Null,
                                "last_checked_at": Value::Null
                            }));
                        }
                    }
                    "delete_entry" => {
                        let id = params.get("id").and_then(Value::as_str).unwrap_or("");
                        if stored.get("active_pool_id").and_then(Value::as_str) == Some(id) {
                            stored["active_pool_id"] = Value::Null;
                            stored["global_proxy"] = json!("");
                        }
                        if let Some(arr) = stored.get_mut("entries").and_then(Value::as_array_mut) {
                            arr.retain(|e| e.get("id").and_then(Value::as_str) != Some(id));
                        }
                    }
                    "activate_entry" => {
                        let id = params.get("id").and_then(Value::as_str).unwrap_or("");
                        let found_addr = stored
                            .get("entries")
                            .and_then(Value::as_array)
                            .and_then(|arr| arr.iter().find(|e| e.get("id").and_then(Value::as_str) == Some(id)))
                            .and_then(|e| e.get("address").and_then(Value::as_str))
                            .map(ToString::to_string);
                        if let Some(addr) = found_addr {
                            stored["active_pool_id"] = json!(id);
                            stored["global_proxy"] = json!(addr);
                        } else {
                            return Some(Err("未找到指定的代理池条目".into()));
                        }
                    }
                    "deactivate_pool" => {
                        stored["active_pool_id"] = Value::Null;
                        stored["global_proxy"] = json!("");
                    }
                    _ => {}
                }
                let encoded = serde_json::to_string_pretty(&stored).unwrap_or_else(|_| "{}".into());
                if let Err(e) = atomic_write_file(&path, encoded.as_bytes()) {
                    return Some(Err(e.to_string()));
                }
                // Sync active global_proxy into system_settings_v091.json `upstream_proxy`
                let sys_p = base_dir.join("system_settings_v091.json");
                let mut sys_val: Value = fs::read_to_string(&sys_p)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| json!({}));
                sys_val["upstream_proxy"] = stored["global_proxy"].clone();
                let _ = atomic_write_file(
                    &sys_p,
                    serde_json::to_string_pretty(&sys_val).unwrap_or_else(|_| "{}".into()).as_bytes(),
                );
                // Return redacted view
                let mut ret = stored.clone();
                if let Some(entries) = ret.get_mut("entries").and_then(Value::as_array_mut) {
                    for ent in entries.iter_mut() {
                        if let Some(addr) = ent.get("address").and_then(Value::as_str).map(ToString::to_string) {
                            let has_auth = addr.contains('@');
                            let masked = mask_proxy_address(&addr);
                            if let Some(obj) = ent.as_object_mut() {
                                obj.insert("address_masked".into(), json!(masked));
                                obj.insert("has_credentials".into(), json!(has_auth));
                                obj.remove("address");
                            }
                        }
                    }
                }
                Some(Ok(ret))
            }
            "proxy/test" => {
                let base_dir = self.config_file.parent().unwrap_or(Path::new("."));
                let path = base_dir.join("proxy_pool_config.json");
                let mut stored: Value = fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| json!({ "global_proxy": "", "echo_url": "", "entries": [] }));
                let entry_id = params.get("entry_id").and_then(Value::as_str).map(ToString::to_string);
                let proxy_url = if let Some(ref eid) = entry_id {
                    stored
                        .get("entries")
                        .and_then(Value::as_array)
                        .and_then(|arr| arr.iter().find(|e| e.get("id").and_then(Value::as_str) == Some(eid.as_str())))
                        .and_then(|e| e.get("address").and_then(Value::as_str))
                        .unwrap_or("")
                        .to_string()
                } else {
                    params
                        .get("proxy_url")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string)
                        .unwrap_or_else(|| stored.get("global_proxy").and_then(Value::as_str).unwrap_or("").to_string())
                };
                if proxy_url.is_empty() {
                    return Some(Ok(json!({ "ok": true, "latency_ms": 0, "exit_ip": Value::Null, "message": "直连模式（未配置代理地址）" })));
                }
                let echo_url = params
                    .get("echo_url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .map(ToString::to_string)
                    .unwrap_or_else(|| stored.get("echo_url").and_then(Value::as_str).unwrap_or("").to_string());
                let probe = probe_proxy_endpoint(&proxy_url, &echo_url);
                if let Some(ref eid) = entry_id {
                    if let Some(arr) = stored.get_mut("entries").and_then(Value::as_array_mut) {
                        if let Some(ent) = arr.iter_mut().find(|e| e.get("id").and_then(Value::as_str) == Some(eid.as_str())) {
                            ent["last_ok"] = json!(probe.0);
                            ent["latency_ms"] = json!(probe.1);
                            ent["exit_ip"] = probe.2.as_ref().map(|ip| json!(ip)).unwrap_or(Value::Null);
                            ent["last_checked_at"] = json!(chrono::Utc::now().to_rfc3339());
                        }
                    }
                    let _ = atomic_write_file(
                        &path,
                        serde_json::to_string_pretty(&stored).unwrap_or_else(|_| "{}".into()).as_bytes(),
                    );
                }
                Some(Ok(json!({
                    "ok": probe.0,
                    "latency_ms": probe.1,
                    "exit_ip": probe.2,
                    "message": probe.3
                })))
            }
            "tools/executions/list" => {
                let q: handler_store::ToolExecutionQuery =
                    serde_json::from_value(params.clone()).unwrap_or_default();
                let res = handler_store::OpsTelemetryStore::open_default()
                    .and_then(|s| s.list_tool_executions(&q))
                    .map(|(items, total)| {
                        json!({
                            "items": items,
                            "total": total,
                            "page": q.page.max(1),
                            "page_size": if q.page_size == 0 { 50 } else { q.page_size.min(200) },
                        })
                    })
                    .map_err(|e| e.to_string());
                Some(res)
            }
            "tools/executions/record" => {
                let rec: Result<handler_store::ToolExecutionRecord, _> =
                    serde_json::from_value(params.clone());
                let res = rec
                    .map_err(|e| format!("invalid tool execution record: {e}"))
                    .and_then(|r| {
                        handler_store::OpsTelemetryStore::open_default()
                            .and_then(|s| s.record_tool_execution(&r))
                            .map(|id| json!({ "id": id }))
                            .map_err(|e| e.to_string())
                    });
                Some(res)
            }
            "tools/executions/stats" => {
                let res = handler_store::OpsTelemetryStore::open_default()
                    .and_then(|s| s.tool_execution_stats())
                    .map_err(|e| e.to_string());
                Some(res)
            }
            "traffic/list" => {
                let q: handler_store::TrafficQuery =
                    serde_json::from_value(params.clone()).unwrap_or_default();
                let res = handler_store::OpsTelemetryStore::open_default()
                    .and_then(|s| s.list_traffic(&q))
                    .map(|(items, total, hosts)| {
                        json!({
                            "items": items,
                            "total": total,
                            "hosts": hosts,
                            "page": q.page.max(1),
                            "page_size": if q.page_size == 0 { 50 } else { q.page_size.min(200) },
                            "proxy_endpoint": "http://127.0.0.1:6521",
                            "recording": true,
                        })
                    })
                    .map_err(|e| e.to_string());
                Some(res)
            }
            "traffic/record" => {
                let rec: Result<handler_store::TrafficRecord, _> =
                    serde_json::from_value(params.clone());
                let res = rec
                    .map_err(|e| format!("invalid traffic record: {e}"))
                    .and_then(|r| {
                        handler_store::OpsTelemetryStore::open_default()
                            .and_then(|s| s.record_traffic(&r))
                            .map(|id| json!({ "id": id }))
                            .map_err(|e| e.to_string())
                    });
                Some(res)
            }
            "traffic/delete_host" => {
                let host = params.get("host").and_then(|v| v.as_str()).unwrap_or("");
                let res = handler_store::OpsTelemetryStore::open_default()
                    .and_then(|s| s.delete_traffic_host(host))
                    .map(|deleted| json!({ "deleted": deleted }))
                    .map_err(|e| e.to_string());
                Some(res)
            }
            "traffic/clear" => {
                let res = handler_store::OpsTelemetryStore::open_default()
                    .and_then(|s| s.clear_traffic())
                    .map(|deleted| json!({ "deleted": deleted }))
                    .map_err(|e| e.to_string());
                Some(res)
            }
            "traffic/import_har" => {
                let har = params.get("har_json").and_then(|v| v.as_str()).unwrap_or("{}");
                let project_id = params.get("project_id").and_then(|v| v.as_str()).unwrap_or("");
                let res = handler_store::OpsTelemetryStore::open_default()
                    .and_then(|s| s.import_har_json(har, project_id))
                    .map(|imported| json!({ "imported": imported }))
                    .map_err(|e| e.to_string());
                Some(res)
            }
            "traffic/export_har" => {
                let q: handler_store::TrafficQuery =
                    serde_json::from_value(params.clone()).unwrap_or_default();
                let res = handler_store::OpsTelemetryStore::open_default()
                    .and_then(|s| s.export_har_json(&q))
                    .map_err(|e| e.to_string());
                Some(res)
            }
            "traffic/link_finding" => {
                let ids: Vec<String> = params
                    .get("traffic_ids")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|v| v.as_str().map(ToString::to_string)).collect())
                    .unwrap_or_default();
                let finding_id = params.get("finding_id").and_then(|v| v.as_str()).unwrap_or("");
                let res = handler_store::OpsTelemetryStore::open_default()
                    .and_then(|s| s.link_traffic_to_finding(&ids, finding_id))
                    .map(|linked| json!({ "linked": linked }))
                    .map_err(|e| e.to_string());
                Some(res)
            }
            "traffic/hooks/list" => {
                let res = handler_store::OpsTelemetryStore::open_default()
                    .and_then(|s| s.list_hooks())
                    .map(|hooks| json!({ "hooks": hooks }))
                    .map_err(|e| e.to_string());
                Some(res)
            }
            "traffic/hooks/upsert" => {
                let rec: Result<handler_store::TrafficHookRecord, _> =
                    serde_json::from_value(params.clone());
                let res = rec
                    .map_err(|e| format!("invalid hook record: {e}"))
                    .and_then(|r| {
                        handler_store::OpsTelemetryStore::open_default()
                            .and_then(|s| s.upsert_hook(&r))
                            .map(|h| json!({ "hook": h }))
                            .map_err(|e| e.to_string())
                    });
                Some(res)
            }
            "traffic/hooks/delete" => {
                let id = params.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let res = handler_store::OpsTelemetryStore::open_default()
                    .and_then(|s| s.delete_hook(id))
                    .map(|deleted| json!({ "deleted": deleted }))
                    .map_err(|e| e.to_string());
                Some(res)
            }
            _ => None,
        }
    }
}

/// Optional `/v1/embeddings` RRF hybrid reranker for `kb/search`, reading the shared
/// `<HANDLER_HOME>/memory/embedding_config.json` configured in Settings.
async fn rerank_kb_entries_with_embedding_rrf(
    home_dir: Option<&Path>,
    query: &str,
    entries: &mut Vec<handler_kb::KbEntry>,
) {
    let Some(home) = home_dir else {
        return;
    };
    let cfg_path = home.join("memory").join("embedding_config.json");
    let Ok(raw) = fs::read_to_string(&cfg_path) else {
        return;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    let enabled = val.get("enabled").and_then(Value::as_bool).unwrap_or(false);
    let base_url = val
        .get("base_url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_end_matches('/');
    let api_key = val.get("api_key").and_then(Value::as_str).unwrap_or("").trim();
    let model = val.get("model").and_then(Value::as_str).unwrap_or("").trim();
    if !enabled || base_url.is_empty() || model.is_empty() {
        return;
    }

    // Batch-embed [query, top <= 24 candidates] in a single fast `/v1/embeddings` call.
    let take_n = entries.len().min(24);
    let mut inputs: Vec<String> = Vec::with_capacity(take_n + 1);
    inputs.push(query.chars().take(1000).collect());
    for e in entries.iter().take(take_n) {
        let doc_text = format!("{}\n{}\n{}", e.title, e.summary, e.tags.join(" "));
        inputs.push(doc_text.chars().take(1200).collect());
    }

    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .build()
    else {
        return;
    };
    let mut req = client
        .post(format!("{base_url}/embeddings"))
        .json(&json!({ "model": model, "input": inputs }));
    if !api_key.is_empty() {
        req = req.bearer_auth(api_key);
    }
    let Ok(resp) = req.send().await else {
        return;
    };
    if !resp.status().is_success() {
        return;
    }
    let Ok(body) = resp.json::<Value>().await else {
        return;
    };
    let Some(data) = body.get("data").and_then(Value::as_array) else {
        return;
    };
    if data.len() < 2 {
        return;
    }
    let to_vec = |v: &Value| -> Vec<f32> {
        v.get("embedding")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_f64().map(|f| f as f32))
                    .collect()
            })
            .unwrap_or_default()
    };
    let qvec = to_vec(&data[0]);
    if qvec.is_empty() {
        return;
    }
    let cos = |a: &[f32], b: &[f32]| -> f64 {
        if a.is_empty() || a.len() != b.len() {
            return 0.0;
        }
        let (mut dot, mut na, mut nb) = (0.0_f64, 0.0_f64, 0.0_f64);
        for (x, y) in a.iter().zip(b.iter()) {
            let (xf, yf) = (*x as f64, *y as f64);
            dot += xf * yf;
            na += xf * xf;
            nb += yf * yf;
        }
        if na == 0.0 || nb == 0.0 {
            0.0
        } else {
            dot / (na.sqrt() * nb.sqrt())
        }
    };

    let mut vec_ranked: Vec<(usize, f64)> = (0..take_n)
        .filter_map(|idx| {
            let item = data.get(idx + 1)?;
            Some((idx, cos(&qvec, &to_vec(item))))
        })
        .collect();
    vec_ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut vec_rank_map = vec![take_n; take_n];
    for (rank, (orig_idx, _)) in vec_ranked.iter().enumerate() {
        vec_rank_map[*orig_idx] = rank;
    }

    let mut head: Vec<(usize, f64)> = (0..take_n)
        .map(|fts_rank| {
            let vr = vec_rank_map[fts_rank];
            let rrf = 1.0 / (60.0 + fts_rank as f64) + 1.0 / (60.0 + vr as f64);
            (fts_rank, rrf)
        })
        .collect();
    head.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let tail = entries.split_off(take_n);
    let mut old_head = std::mem::take(entries);
    let mut slots: Vec<Option<handler_kb::KbEntry>> = old_head.drain(..).map(Some).collect();
    for (orig_idx, _) in head {
        if let Some(e) = slots.get_mut(orig_idx).and_then(Option::take) {
            entries.push(e);
        }
    }
    entries.extend(tail);
}

fn mask_proxy_address(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        if let Some((_creds, host_part)) = rest.rsplit_once('@') {
            return format!("{scheme}://***:***@{host_part}");
        }
        return format!("{scheme}://{rest}");
    }
    "***".to_string()
}

/// Real connectivity & optional echo-URL exit-IP check for ARTEX-compatible Global Proxy / Proxy Pool.
fn probe_proxy_endpoint(proxy_url: &str, echo_url: &str) -> (bool, u64, Option<String>, String) {
    use std::io::{Read, Write};
    use std::net::{TcpStream, ToSocketAddrs};
    use std::time::{Duration, Instant};

    let started = Instant::now();
    let trimmed = proxy_url.trim();
    let Some((scheme_raw, rest)) = trimmed.split_once("://") else {
        return (false, 0, None, "代理地址格式错误（缺少协议头）".into());
    };
    let scheme = scheme_raw.to_ascii_lowercase();
    let (auth_part, host_port_raw) = match rest.rsplit_once('@') {
        Some((a, h)) => (Some(a), h),
        None => (None, rest),
    };
    let host_port = host_port_raw.split('/').next().unwrap_or(host_port_raw);
    let addr_with_port = if host_port.contains(':') {
        host_port.to_string()
    } else if scheme == "https" {
        format!("{host_port}:443")
    } else if scheme.starts_with("socks5") {
        format!("{host_port}:1080")
    } else {
        format!("{host_port}:8080")
    };

    let sock_addr = match addr_with_port.to_socket_addrs().ok().and_then(|mut it| it.next()) {
        Some(a) => a,
        None => {
            return (
                false,
                started.elapsed().as_millis() as u64,
                None,
                format!("无法解析代理主机: {addr_with_port}"),
            )
        }
    };

    // 1. TCP reachability + SOCKS5 greeting handshake when scheme is socks5/socks5h
    let mut stream = match TcpStream::connect_timeout(&sock_addr, Duration::from_secs(5)) {
        Ok(s) => s,
        Err(e) => {
            return (
                false,
                started.elapsed().as_millis() as u64,
                None,
                format!("TCP 连接失败: {e}"),
            )
        }
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));

    if scheme.starts_with("socks5") {
        let methods: &[u8] = if auth_part.is_some() {
            &[0x05, 0x02, 0x00, 0x02]
        } else {
            &[0x05, 0x01, 0x00]
        };
        if stream.write_all(methods).is_err() {
            return (false, started.elapsed().as_millis() as u64, None, "SOCKS5 握手发送失败".into());
        }
        let mut resp = [0u8; 2];
        if stream.read_exact(&mut resp).is_err() || resp[0] != 0x05 || resp[1] == 0xff {
            return (
                false,
                started.elapsed().as_millis() as u64,
                None,
                format!("SOCKS5 握手被拒绝 (ver={}, method={})", resp[0], resp[1]),
            );
        }
    }
    drop(stream);

    // 2. If echo_url is provided, perform a real proxied GET via curl to extract exit IP
    if !echo_url.trim().is_empty() {
        let mut cmd = std::process::Command::new("curl");
        cmd.args([
            "--silent",
            "--show-error",
            "--max-time",
            "8",
            "--proxy",
            trimmed,
            echo_url.trim(),
        ]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        match cmd.output() {
            Ok(out) if out.status.success() => {
                let body = String::from_utf8_lossy(&out.stdout);
                let trimmed_body = body.trim();
                let exit_ip = if trimmed_body.parse::<std::net::IpAddr>().is_ok() {
                    Some(trimmed_body.to_string())
                } else {
                    None
                };
                let ms = started.elapsed().as_millis() as u64;
                let msg = match &exit_ip {
                    Some(ip) => format!("回显测试成功 · 出口 IP {ip} ({ms}ms)"),
                    None => format!("回显测试成功 ({ms}ms)"),
                };
                return (true, ms, exit_ip, msg);
            }
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return (
                    false,
                    started.elapsed().as_millis() as u64,
                    None,
                    format!("回显请求失败: {}", if err.is_empty() { "non-zero exit".into() } else { err }),
                );
            }
            Err(e) => {
                return (
                    false,
                    started.elapsed().as_millis() as u64,
                    None,
                    format!("回显探测命令不可用: {e}"),
                );
            }
        }
    }

    let ms = started.elapsed().as_millis() as u64;
    (
        true,
        ms,
        None,
        format!(
            "{} 可达性检查通过 ({ms}ms)",
            scheme.to_ascii_uppercase()
        ),
    )
}
