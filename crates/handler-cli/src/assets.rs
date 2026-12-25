//! Desktop-Parity Asset Auto-Discovery & Live Desktop Control API Bridge.
//!
//! Guarantees that `handler` CLI automatically discovers Handler Desktop's exact
//! `handler.toml`, `skills/`, `kb/`, and `prompts/` directories regardless of CWD,
//! and provides sub-millisecond loopback linkage to Handler Desktop (`127.0.0.1:6522`).

use anyhow::{anyhow, Context, Result};
use handler_core::{GlobalConfig, Workspace};
use handler_runtime::HandlerRuntime;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Resolved Desktop-parity asset locations.
#[derive(Debug, Clone)]
pub struct ResolvedAssets {
    pub config_path: PathBuf,
    pub skills_dir: Option<PathBuf>,
    pub kb_dir: Option<PathBuf>,
    pub prompts_dir: Option<PathBuf>,
}

/// Lightweight thread summary cached for CLI sidebar (Project vs Independent `~`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedThreadItem {
    pub thread_id: String,
    pub workspace_path: String,
    pub title: String,
    pub status: String, // "running" | "completed" | "aborted" | ...
    pub updated_at: String,
}

/// Selectable execution host discovered from Desktop's `~/.handler/hosts.json`, WSL & local OS.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliHostOption {
    pub id: String,
    pub label: String,
    pub kind: String, // "local" | "wsl" | "ssh"
    pub detail: String,
    #[serde(default)]
    pub wsl_distro: Option<String>,
    #[serde(default)]
    pub ssh_target: Option<String>, // e.g. "user@host"
    #[serde(default)]
    pub ssh_port: Option<u16>,
}

/// Discovers local host, WSL distros, and Desktop-configured SSH hosts (`~/.handler/hosts.json`).
/// Runs cleanly off-thread so CLI startup never blocks.
pub fn discover_cli_hosts(cfg: &GlobalConfig) -> Vec<CliHostOption> {
    let mut hosts: Vec<CliHostOption> = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    // 1. Local OS host
    let local_label = if cfg!(windows) {
        "本机 Windows (PowerShell)".to_string()
    } else {
        "本机 Linux/macOS (Bash)".to_string()
    };
    seen_ids.insert("host_local".to_string());
    hosts.push(CliHostOption {
        id: "host_local".to_string(),
        label: local_label,
        kind: "local".to_string(),
        detail: "本地原生执行环境 (0.3ms warm execd)".to_string(),
        wsl_distro: None,
        ssh_target: None,
        ssh_port: None,
    });

    // 2. Configured default WSL distro from handler.toml
    let default_wsl = cfg.shell.wsl_distro.trim();
    if !default_wsl.is_empty() {
        let id = format!("wsl:{default_wsl}");
        if seen_ids.insert(id.clone()) {
            hosts.push(CliHostOption {
                id,
                label: format!("{default_wsl} (WSL)"),
                kind: "wsl".to_string(),
                detail: format!("WSL Linux 渗透环境 · distro={default_wsl}"),
                wsl_distro: Some(default_wsl.to_string()),
                ssh_target: None,
                ssh_port: None,
            });
        }
    }

    // 3. Parse Desktop's ~/.handler/hosts.json for additional WSL hosts & SSH hosts
    let hosts_json_path = handler_core::handler_home_dir().join("hosts.json");
    if let Ok(raw) = std::fs::read_to_string(&hosts_json_path) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            if let Some(wsl_arr) = val.get("wsl_hosts").and_then(|v| v.as_array()) {
                for item in wsl_arr {
                    let enabled = item.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                    if !enabled {
                        continue;
                    }
                    let Some(distro) = item
                        .get("distro_name")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    let id = format!("wsl:{distro}");
                    if seen_ids.insert(id.clone()) {
                        hosts.push(CliHostOption {
                            id,
                            label: format!("{distro} (WSL)"),
                            kind: "wsl".to_string(),
                            detail: format!("WSL Linux 主机 · {distro}"),
                            wsl_distro: Some(distro.to_string()),
                            ssh_target: None,
                            ssh_port: None,
                        });
                    }
                }
            }
            if let Some(ssh_arr) = val.get("ssh_hosts").and_then(|v| v.as_array()) {
                for item in ssh_arr {
                    let Some(id_raw) = item.get("id").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let host = item.get("host").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if host.is_empty() {
                        continue;
                    }
                    let alias = item
                        .get("alias")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(host);
                    let user = item
                        .get("username")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("root");
                    let port = item.get("port").and_then(|v| v.as_u64()).unwrap_or(22) as u16;
                    let id = format!("ssh:{id_raw}");
                    if seen_ids.insert(id.clone()) {
                        hosts.push(CliHostOption {
                            id,
                            label: format!("{alias} (SSH)"),
                            kind: "ssh".to_string(),
                            detail: format!("{user}@{host}:{port}"),
                            wsl_distro: None,
                            ssh_target: Some(format!("{user}@{host}")),
                            ssh_port: Some(port),
                        });
                    }
                }
            }
        }
    }

    // 4. Live WSL probe on Windows (discovers any installed WSL distros even if not yet in hosts.json)
    #[cfg(windows)]
    {
        let probe = handler_runner::probe_wsl_distros();
        for distro in probe.distros {
            let clean = distro.name.trim();
            if clean.is_empty() {
                continue;
            }
            let id = format!("wsl:{clean}");
            if seen_ids.insert(id.clone()) {
                hosts.push(CliHostOption {
                    id,
                    label: format!("{clean} (WSL)"),
                    kind: "wsl".to_string(),
                    detail: format!("已探测到的本机 WSL 发行版 · {clean}"),
                    wsl_distro: Some(clean.to_string()),
                    ssh_target: None,
                    ssh_port: None,
                });
            }
        }
    }

    hosts
}

/// Summary of a workspace registered in Handler Desktop (`GET /api/workspaces`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopWorkspaceItem {
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub display_name: String,
    pub path: String,
    #[serde(default)]
    pub project_mode: String,
    #[serde(default)]
    pub default_host: Option<String>,
    #[serde(default)]
    pub is_standalone: bool,
    #[serde(default)]
    pub threads: Vec<CachedThreadItem>,
}

fn is_default_placeholder_config(p: &Path) -> bool {
    p == Path::new("handler.toml") || p.as_os_str().is_empty()
}

/// Resolves `handler.toml` using the exact same priority chain as Handler Desktop:
/// 1. Explicit `--config <path>` (if non-default or exists)
/// 2. `HANDLER_CONFIG_PATH` env var
/// 3. `HANDLER_HOME/handler.toml`
/// 4. `<exe_dir>/handler.toml` (installed `C:\Users\<user>\AppData\Local\Handler\handler.toml`)
/// 5. `%LOCALAPPDATA%\Handler\handler.toml` (Windows) / `~/.handler/handler.toml` (Linux/macOS)
/// 6. `/opt/handler/handler.toml` (Docker `handler-docker` image)
/// 7. `./handler.toml` (repo root / CWD)
pub fn resolve_config_path(explicit: Option<&Path>) -> PathBuf {
    if let Some(p) = explicit {
        if !is_default_placeholder_config(p) || p.is_file() {
            return p.to_path_buf();
        }
    }
    if let Ok(env_p) = std::env::var("HANDLER_CONFIG_PATH") {
        let p = PathBuf::from(env_p.trim());
        if p.is_file() {
            return p;
        }
    }
    if let Ok(home_p) = std::env::var("HANDLER_HOME") {
        let p = PathBuf::from(home_p.trim()).join("handler.toml");
        if p.is_file() {
            return p;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("handler.toml");
            if p.is_file() {
                return p;
            }
        }
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local_app).join("Handler").join("handler.toml");
        if p.is_file() {
            return p;
        }
    }
    let home_cfg = handler_core::expand_tilde("~/.handler/handler.toml");
    if home_cfg.is_file() {
        return home_cfg;
    }
    let docker_cfg = PathBuf::from("/opt/handler/handler.toml");
    if docker_cfg.is_file() {
        return docker_cfg;
    }
    let cwd_cfg = PathBuf::from("handler.toml");
    if cwd_cfg.is_file() {
        return cwd_cfg;
    }
    // Prefer writing new configs to Desktop's install dir if it exists, else ~/.handler/handler.toml
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let dir = PathBuf::from(local_app).join("Handler");
        if dir.is_dir() {
            return dir.join("handler.toml");
        }
    }
    home_cfg
}

/// Resolves `skills`, `kb`, or `prompts` directory matching Desktop's asset layout.
pub fn resolve_asset_dir(name: &str, config_path: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(parent) = config_path.parent() {
        if !parent.as_os_str().is_empty() {
            candidates.push(parent.join(name));
        }
    }
    if let Ok(home_p) = std::env::var("HANDLER_HOME") {
        candidates.push(PathBuf::from(home_p.trim()).join(name));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(name));
            // Also check repo root when running from target/release or target/debug
            if let Some(up2) = dir.parent().and_then(|p| p.parent()) {
                candidates.push(up2.join(name));
            }
        }
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local_app).join("Handler").join(name));
    }
    candidates.push(PathBuf::from("/opt/handler").join(name));
    candidates.push(handler_core::expand_tilde(&format!("~/.handler/{name}")));
    candidates.push(PathBuf::from(name));

    candidates.into_iter().find(|p| p.is_dir())
}

/// Resolves config + skills + kb + prompts together in one call.
pub fn resolve_all_assets(explicit_config: Option<&Path>) -> ResolvedAssets {
    let config_path = resolve_config_path(explicit_config);
    let skills_dir = resolve_asset_dir("skills", &config_path);
    let kb_dir = resolve_asset_dir("kb", &config_path);
    let prompts_dir = resolve_asset_dir("prompts", &config_path);
    ResolvedAssets {
        config_path,
        skills_dir,
        kb_dir,
        prompts_dir,
    }
}

/// Opens a unified `HandlerRuntime` pre-wired with Desktop's auto-discovered `handler.toml`,
/// `skills/`, `kb/`, and `prompts/`.
pub fn open_unified_runtime(
    explicit_config: Option<&Path>,
    workspace: Workspace,
) -> Result<(Arc<HandlerRuntime>, ResolvedAssets)> {
    let assets = resolve_all_assets(explicit_config);
    let cfg = GlobalConfig::load_or_default(&assets.config_path);
    let runtime = HandlerRuntime::open(
        cfg,
        workspace,
        assets.skills_dir.clone(),
        assets.kb_dir.clone(),
    )?;
    Ok((runtime, assets))
}

/// Base URL of the local Handler Desktop loopback Control API (`127.0.0.1:6522`).
pub fn desktop_control_base_url() -> String {
    let port: u16 = std::env::var("HANDLER_CONTROL_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(6522);
    format!("http://127.0.0.1:{port}")
}

fn fast_loopback_client(timeout_ms: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .connect_timeout(Duration::from_millis(timeout_ms.min(500)))
        .no_proxy()
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

/// Fast (<50ms) probe checking whether Handler Desktop is currently running locally.
pub async fn is_desktop_running() -> bool {
    let url = format!("{}/health", desktop_control_base_url());
    match fast_loopback_client(350).get(&url).send().await {
        Ok(resp) => resp.status().is_success(),
        Err(_) => false,
    }
}

/// Hydrates lightweight thread summaries for each discovered workspace (bounded to keep startup instant).
fn hydrate_workspace_threads(items: &mut [DesktopWorkspaceItem]) {
    for item in items.iter_mut() {
        let ws_path = PathBuf::from(&item.path);
        let Ok(ws) = Workspace::open(&ws_path) else {
            continue;
        };
        if ws.config().is_standalone || item.slug.eq_ignore_ascii_case("handler_tui") || item.slug.eq_ignore_ascii_case("standalone") {
            item.is_standalone = true;
        }
        let Ok(store) = handler_store::GraphStore::open(&ws.graph_db_path()) else {
            continue;
        };
        let Ok(runs) = store.list_runs() else {
            continue;
        };
        item.threads = runs
            .into_iter()
            .take(12)
            .map(|r| {
                let title = if !handler_core::is_placeholder_title(r.title.as_deref()) {
                    r.title.unwrap_or_default().trim().to_string()
                } else if !handler_core::is_placeholder_title(Some(&r.goal)) {
                    handler_core::derive_adaptive_title(&r.goal)
                } else {
                    "新对话".to_string()
                };
                CachedThreadItem {
                    thread_id: r.id,
                    workspace_path: item.path.clone(),
                    title,
                    status: format!("{:?}", r.status).to_lowercase(),
                    updated_at: r.created_at,
                }
            })
            .collect();
    }
}

/// Opens or initializes the unified standalone workspace (`~/.handler/workspaces/standalone`)
/// used for independent CLI conversations (`~`), without creating fake project folders in CWD.
pub fn open_or_init_standalone_workspace() -> Result<Workspace> {
    let root = Workspace::default_workspaces_root().join("standalone");
    if !Workspace::is_workspace_dir(&root) {
        // Clean up empty nested `standalone/standalone` left behind by earlier bug if it has zero runs
        let nested = root.join("standalone");
        if Workspace::is_workspace_dir(&nested) {
            let nested_runs = nested.join(".handler").join("runs");
            let has_runs = std::fs::read_dir(&nested_runs)
                .ok()
                .is_some_and(|mut rd| rd.next().is_some());
            if !has_runs {
                let _ = std::fs::remove_dir_all(&nested);
            }
        }
    }
    let was_existing = Workspace::is_workspace_dir(&root);
    let mut ws = Workspace::init_at_dir(&root, "standalone")?;
    if !was_existing || !ws.config().is_standalone {
        ws.set_standalone(true)?;
    }
    Ok(ws)
}

/// Fetches registered workspaces from the running Handler Desktop instance (`GET /api/workspaces`),
/// falling back to scanning `~/.handler/workspaces` if Desktop is offline.
pub async fn fetch_all_workspaces() -> (bool, Vec<DesktopWorkspaceItem>) {
    let url = format!("{}/api/workspaces", desktop_control_base_url());
    if let Ok(resp) = fast_loopback_client(600).get(&url).send().await {
        if resp.status().is_success() {
            if let Ok(val) = resp.json::<Value>().await {
                if let Some(arr) = val.get("workspaces").and_then(|v| v.as_array()) {
                    let mut items: Vec<DesktopWorkspaceItem> = arr
                        .iter()
                        .filter_map(|v| serde_json::from_value(v.clone()).ok())
                        .collect();
                    if !items.is_empty() {
                        let hydrated = tokio::task::spawn_blocking(move || {
                            hydrate_workspace_threads(&mut items);
                            items
                        })
                        .await
                        .unwrap_or_default();
                        return (true, hydrated);
                    }
                }
            }
        }
    }

    // Offline fallback: scan ~/.handler/workspaces off the async runtime
    let local = tokio::task::spawn_blocking(|| {
        let mut local = Vec::new();
        let ws_root = Workspace::default_workspaces_root();
        if let Ok(rd) = std::fs::read_dir(&ws_root) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_dir() && Workspace::is_workspace_dir(&p) {
                    if let Ok(ws) = Workspace::open(&p) {
                        local.push(DesktopWorkspaceItem {
                            slug: ws.config().project_slug.clone(),
                            display_name: ws.config().effective_display_name().to_string(),
                            path: ws.root().display().to_string(),
                            project_mode: ws.config().project_mode.as_str().to_string(),
                            default_host: ws.config().default_host.clone(),
                            is_standalone: ws.config().is_standalone,
                            threads: Vec::new(),
                        });
                    }
                }
            }
        }
        hydrate_workspace_threads(&mut local);
        local.sort_by(|a, b| a.display_name.cmp(&b.display_name));
        local
    })
    .await
    .unwrap_or_default();
    (false, local)
}

/// Focuses the running Handler Desktop window directly onto a workspace and optional thread/run ID.
/// Returns `Ok(true)` if Desktop handled the focus live, `Ok(false)` if Desktop is not running.
pub async fn focus_desktop_session(
    workspace_path: Option<&Path>,
    run_id: Option<&str>,
) -> Result<bool> {
    let url = format!("{}/api/ui/focus", desktop_control_base_url());
    let body = json!({
        "workspace_path": workspace_path.map(|p| p.display().to_string()),
        "run_id": run_id,
    });
    match fast_loopback_client(800).post(&url).json(&body).send().await {
        Ok(resp) if resp.status().is_success() => Ok(true),
        _ => Ok(false),
    }
}

/// Dispatches a task directly into the running Handler Desktop app with live UI streaming
/// (`POST /api/tasks/launch`), optionally waiting for completion via `/api/tasks/status`.
pub async fn launch_via_desktop(
    workspace_path: &Path,
    run_id: Option<&str>,
    target: &str,
    prompt: &str,
    model_label: Option<&str>,
    wait: bool,
) -> Result<Value> {
    let base = desktop_control_base_url();
    let client = fast_loopback_client(10_000);
    let ws_str = workspace_path.display().to_string();

    // Ensure Desktop has registered the workspace first
    let slug = workspace_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("cli_project");
    let _ = client
        .post(format!("{base}/api/workspaces/ensure"))
        .json(&json!({
            "slug": slug,
            "workspace_path": ws_str,
        }))
        .send()
        .await;

    let launch_resp = client
        .post(format!("{base}/api/tasks/launch"))
        .json(&json!({
            "workspace_path": ws_str,
            "run_id": run_id,
            "target": target,
            "goal": prompt.chars().take(120).collect::<String>(),
            "prompt": prompt,
            "model_label": model_label,
        }))
        .send()
        .await
        .context("connect to Handler Desktop Control API (127.0.0.1:6522)")?;

    if !launch_resp.status().is_success() {
        let code = launch_resp.status();
        let text = launch_resp.text().await.unwrap_or_default();
        return Err(anyhow!("Desktop Control API HTTP {code}: {text}"));
    }

    let launched: Value = launch_resp.json().await?;
    let active_run_id = launched
        .get("run_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    // Focus Desktop window on the launched run
    let _ = focus_desktop_session(Some(workspace_path), Some(&active_run_id)).await;

    if !wait || active_run_id.is_empty() {
        return Ok(launched);
    }

    // Poll until Desktop finishes the task
    loop {
        tokio::time::sleep(Duration::from_millis(600)).await;
        let status_resp = client
            .get(format!("{base}/api/tasks/status"))
            .query(&[("workspace_path", ws_str.as_str()), ("run_id", active_run_id.as_str())])
            .send()
            .await?;
        let status: Value = status_resp.json().await?;
        let running = status.get("running").and_then(|v| v.as_bool()).unwrap_or(false);
        if !running {
            return Ok(status);
        }
    }
}
