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
use handler_gateway::{ReplayPatch, UnifiedEgressProxy};
use handler_kb::{
    BackfillFindingInput, ExternalKbSourceKind, KbEntryDraft, KbEntryType, KbListFilter, KbTier,
    KnowledgeBaseStore,
};
use handler_store::PentestStore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Single-truth `<HANDLER_HOME>/config.toml` runtime document shared by CLI and Desktop.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnifiedV080Config {
    #[serde(default = "default_worker_count")]
    pub worker_count: usize,
    #[serde(default)]
    pub proxy_compat_path: bool,
    #[serde(default = "default_true")]
    pub proxy_enabled: bool,
    #[serde(default)]
    pub turbo_mode: bool,
    #[serde(default = "default_true")]
    pub sensitive_redline_enabled: bool,
    #[serde(default = "default_prompt_tier")]
    pub default_prompt_tier: String,
    #[serde(default)]
    pub external_kb_paths: Vec<String>,
    #[serde(default)]
    pub revision: u64,
}

fn default_worker_count() -> usize { 4 }
fn default_true() -> bool { true }
fn default_prompt_tier() -> String { "guided".into() }

impl Default for UnifiedV080Config {
    fn default() -> Self {
        Self {
            worker_count: 4,
            proxy_compat_path: false,
            proxy_enabled: true,
            turbo_mode: false,
            sensitive_redline_enabled: true,
            default_prompt_tier: "guided".into(),
            external_kb_paths: Vec::new(),
            revision: 1,
        }
    }
}

#[derive(Clone)]
pub struct V080ControlPlane {
    pub config_file: PathBuf,
    pub kb: Arc<Mutex<KnowledgeBaseStore>>,
    pub pentest: Arc<Mutex<PentestStore>>,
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
        if let Ok(st) = kb.stats() {
            if st.total == 0 {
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
        let pentest = PentestStore::open(&sqlite_file)
            .or_else(|_| PentestStore::open_in_memory())
            .expect("open pentest store");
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
            kb: Arc::new(Mutex::new(kb)),
            pentest: Arc::new(Mutex::new(pentest)),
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
        let _ = self.concurrency.set_worker_count(cfg.worker_count.min(50));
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
                    cfg.worker_count = (v as usize).min(50);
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
                if let Some(v) = params.get("default_prompt_tier").and_then(|v| v.as_str()) {
                    cfg.default_prompt_tier = v.to_string();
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
                let filter = KbListFilter {
                    query: params.get("query").and_then(|v| v.as_str()).map(str::to_string),
                    category: params.get("category").and_then(|v| v.as_str()).map(str::to_string),
                    entry_type: params.get("entry_type").and_then(|v| v.as_str()).map(KbEntryType::parse),
                    tier: params.get("tier").and_then(|v| v.as_str()).map(KbTier::parse),
                    source_id: params.get("source_id").and_then(|v| v.as_str()).map(str::to_string),
                    only_verified: params.get("only_verified").and_then(|v| v.as_bool()).unwrap_or(false),
                    match_body: params.get("match_body").and_then(|v| v.as_bool()).unwrap_or(true),
                    limit: params.get("limit").and_then(|v| v.as_u64()).map(|n| n as usize),
                };
                Some(self.kb.lock().unwrap().list_and_search(&filter).map(|r| json!(r)).map_err(|e| e.to_string()))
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
                let tx_count = self.proxy.list_exchanges(Some(pid)).len();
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
            "concurrency/get" => Some(Ok(json!({ "worker_count": self.concurrency.current() }))),
            "concurrency/set" => {
                let next = params.get("worker_count").and_then(|v| v.as_u64()).unwrap_or(4) as usize;
                let res = self.concurrency.set_worker_count(next);
                if res.is_ok() {
                    let mut cfg = self.load_config();
                    cfg.worker_count = next;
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
            _ => None,
        }
    }
}
