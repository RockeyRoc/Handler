use std::collections::{HashSet, VecDeque};
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use base64::Engine as _;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Position, Rect, Size, Url,
    WebviewBuilder, WebviewUrl,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

use super::{lock_or_recover, DesktopState};

pub const HACKER_BROWSER_LABEL: &str = "hacker-browser";
const DEFAULT_PROXY_PORT: u16 = 6521;
const MAX_PROXY_LOG: usize = 300;
const MAX_HISTORY_ENTRIES: usize = 500;
const MAX_DOWNLOAD_ENTRIES: usize = 200;

/// Must match `additionalBrowserArgs` in `tauri.conf.json` (plus proxy flags on dedicated profile).
const SHARED_WEBVIEW2_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,Translate,OptimizationHints,MediaRouter --disable-background-networking --disable-component-update --disable-default-apps --disable-domain-reliability --renderer-process-limit=3 --js-flags=--max-old-space-size=192";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserSitePermissionRule {
    pub pattern: String,
    /// "ask" | "allow" | "deny"
    #[serde(default = "default_perm_ask")]
    pub browse: String,
    #[serde(default = "default_perm_ask")]
    pub download: String,
    #[serde(default = "default_perm_ask")]
    pub upload: String,
}

fn default_perm_ask() -> String {
    "ask".to_string()
}

fn default_site_permissions() -> Vec<BrowserSitePermissionRule> {
    vec![BrowserSitePermissionRule {
        pattern: "default".to_string(),
        browse: "ask".to_string(),
        download: "ask".to_string(),
        upload: "ask".to_string(),
    }]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserExtensionRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub builtin: bool,
    pub removable: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub pinned: bool,
    #[serde(default)]
    pub shortcut: String,
    #[serde(default)]
    pub path: Option<String>,
}

pub fn default_builtin_extensions() -> Vec<BrowserExtensionRecord> {
    vec![BrowserExtensionRecord {
        id: "handler-omega-proxy".to_string(),
        name: "OmegaProxy 代理切换".to_string(),
        description: "ZeroOmega 极简风格零重启代理切换（直接连接 / 系统代理 / Burp / Yakit / 内置 6521 抓包）".to_string(),
        version: "1.1.0".to_string(),
        builtin: true,
        removable: false,
        enabled: true,
        pinned: true,
        shortcut: "Alt+Shift+P".to_string(),
        path: None,
    }]
}

fn ensure_builtin_extensions_present(list: &mut Vec<BrowserExtensionRecord>) {
    // Traffic capture now lives natively inside Chromium DevTools' 抓包流量 tab.
    list.retain(|e| e.id != "handler-traffic-sniffer");
    let builtins = default_builtin_extensions();
    for b in builtins {
        if let Some(existing) = list.iter_mut().find(|e| e.id == b.id) {
            existing.builtin = true;
            existing.removable = false;
            existing.enabled = true;
            existing.description = b.description;
            existing.version = b.version;
        } else {
            list.insert(0, b);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HackerBrowserConfig {
    /// "direct" | "system" | "builtin" | "burp" | "yakit" | "custom"
    #[serde(default = "default_proxy_mode")]
    pub proxy_mode: String,
    #[serde(default)]
    pub custom_proxy_url: String,
    #[serde(default)]
    pub upstream_proxy_url: String,
    /// "project" (default: per-project isolated profile) | "shared" (shared across projects)
    #[serde(default = "default_profile_mode")]
    pub profile_mode: String,
    /// Allow Handler Agent to control the built-in Chromium browser
    #[serde(default = "default_true")]
    pub agent_control_enabled: bool,
    /// "builtin" | "system"
    #[serde(default = "default_link_builtin")]
    pub external_link_target: String,
    /// "builtin" | "system"
    #[serde(default = "default_link_builtin")]
    pub local_link_target: String,
    /// "bing" | "google" | "baidu" | "duckduckgo"
    #[serde(default = "default_search_engine")]
    pub search_engine: String,
    /// Show full URL (path, query, fragment) in address bar
    #[serde(default = "default_true")]
    pub show_full_url: bool,
    /// "always" | "manual" | "never"
    #[serde(default = "default_annotate_always")]
    pub annotate_screenshot_mode: String,
    /// Prompt save location before downloads
    #[serde(default)]
    pub ask_download_location: bool,
    /// "ask" | "allow" | "deny"
    #[serde(default = "default_perm_ask")]
    pub agent_history_access: String,
    /// Allow Agent to read page DOM / cookies / web tools by default
    #[serde(default = "default_true")]
    pub default_allow_web_tools: bool,
    /// Per-site permission matrix (first entry "default" is the global default)
    #[serde(default = "default_site_permissions")]
    pub site_permissions: Vec<BrowserSitePermissionRule>,
    /// Developer mode: enable full Chrome DevTools Protocol (CDP) access for Agent
    #[serde(default)]
    pub full_cdp_enabled: bool,
    /// Auto-fit page zoom cleanly when right drawer is narrow (< 980px)
    #[serde(default = "default_true")]
    pub auto_fit_zoom: bool,
    /// Installed built-in (non-removable) & user unpacked Chromium extensions
    #[serde(default = "default_builtin_extensions")]
    pub extensions: Vec<BrowserExtensionRecord>,
}

fn default_proxy_mode() -> String {
    "system".to_string()
}

fn default_profile_mode() -> String {
    "project".to_string()
}

fn default_true() -> bool {
    true
}

fn default_link_builtin() -> String {
    "builtin".to_string()
}

fn default_search_engine() -> String {
    "bing".to_string()
}

fn default_annotate_always() -> String {
    "always".to_string()
}

impl Default for HackerBrowserConfig {
    fn default() -> Self {
        Self {
            proxy_mode: default_proxy_mode(),
            custom_proxy_url: "http://127.0.0.1:8080".to_string(),
            upstream_proxy_url: String::new(),
            profile_mode: default_profile_mode(),
            agent_control_enabled: true,
            external_link_target: default_link_builtin(),
            local_link_target: default_link_builtin(),
            search_engine: default_search_engine(),
            show_full_url: true,
            annotate_screenshot_mode: default_annotate_always(),
            ask_download_location: false,
            agent_history_access: default_perm_ask(),
            default_allow_web_tools: true,
            site_permissions: default_site_permissions(),
            full_cdp_enabled: false,
            auto_fit_zoom: true,
            extensions: default_builtin_extensions(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserHistoryEntryDto {
    pub id: String,
    pub url: String,
    pub title: String,
    pub visited_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserDownloadEntryDto {
    pub id: String,
    pub url: String,
    pub filename: String,
    pub path: String,
    pub status: String,
    pub started_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserScreenshotResultDto {
    pub path: String,
    pub data_url: String,
    pub bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalBrowserProfileDto {
    pub id: String,
    pub browser_id: String,
    pub browser_name: String,
    pub profile_dir: String,
    pub profile_name: String,
    pub user_data_dir: String,
    pub has_cookies: bool,
    pub has_history: bool,
    pub has_bookmarks: bool,
    pub has_logins: bool,
    pub has_extensions: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserImportRequestDto {
    pub browser_id: String,
    pub profile_dir: String,
    pub user_data_dir: String,
    #[serde(default)]
    pub import_cookies: bool,
    #[serde(default)]
    pub import_history: bool,
    #[serde(default)]
    pub import_bookmarks: bool,
    #[serde(default)]
    pub import_passwords: bool,
    #[serde(default)]
    pub import_extensions: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserImportResultDto {
    pub ok: bool,
    pub imported_history: usize,
    pub imported_bookmarks: usize,
    pub imported_cookies: usize,
    pub imported_extensions: usize,
    pub imported_passwords: usize,
    pub warnings: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClearBrowsingDataRequestDto {
    #[serde(default = "default_true")]
    pub cookies: bool,
    #[serde(default = "default_true")]
    pub cache: bool,
    #[serde(default)]
    pub history: bool,
    #[serde(default)]
    pub downloads: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HackerBrowserTabDto {
    pub id: String,
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HackerBrowserCookieDto {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub http_only: bool,
    pub secure: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HackerBrowserCookiesResultDto {
    pub url: String,
    pub cookie_header: String,
    pub count: usize,
    pub http_only_count: usize,
    pub cookies: Vec<HackerBrowserCookieDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HackerProxyEntryDto {
    pub id: String,
    pub timestamp: String,
    pub method: String,
    pub target: String,
    pub host: String,
    pub has_cookie: bool,
    pub has_auth: bool,
    pub cookie_preview: Option<String>,
    pub auth_preview: Option<String>,
    pub forwarded_via: String,
    #[serde(default)]
    pub request_headers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HackerBrowserStateDto {
    pub active: bool,
    pub visible: bool,
    pub current_url: String,
    pub proxy_mode: String,
    pub active_proxy_url: Option<String>,
    pub builtin_proxy_listen: Option<String>,
    pub custom_proxy_url: String,
    pub upstream_proxy_url: String,
    pub profile_dir: String,
    pub proxy_log_count: usize,
    pub profile_mode: String,
    pub active_project_slug: Option<String>,
    pub browser_binary: Option<String>,
    pub cdp_port: Option<u16>,
    pub start_page_url: Option<String>,
    pub tabs: Vec<HackerBrowserTabDto>,
    pub scope_targets: Vec<String>,
    pub zoom_factor: f64,
    pub device_preset: String,
    pub settings: HackerBrowserConfig,
}

pub struct HackerBrowserRuntime {
    pub handler_home: PathBuf,
    pub config: StdMutex<HackerBrowserConfig>,
    pub current_url: StdMutex<String>,
    pub visible: StdMutex<bool>,
    pub builtin_listen: StdMutex<Option<String>>,
    pub proxy_started: StdMutex<bool>,
    pub proxy_log: StdMutex<VecDeque<HackerProxyEntryDto>>,
    pub last_bounds: StdMutex<Option<(f64, f64, f64, f64)>>,
    pub active_workspace_path: StdMutex<Option<PathBuf>>,
    pub active_project_slug: StdMutex<Option<String>>,
    pub active_profile_key: StdMutex<String>,
    pub zoom_factor: StdMutex<f64>,
    pub device_preset: StdMutex<String>,
    pub history: StdMutex<VecDeque<BrowserHistoryEntryDto>>,
    pub downloads: StdMutex<VecDeque<BrowserDownloadEntryDto>>,
}

impl HackerBrowserRuntime {
    pub fn new(handler_home: &Path) -> Self {
        let mut cfg = load_browser_config(handler_home);
        if cfg.proxy_mode.trim().is_empty() || cfg.proxy_mode == "auto_switch" {
            cfg.proxy_mode = default_proxy_mode();
        }
        if cfg.site_permissions.is_empty() {
            cfg.site_permissions = default_site_permissions();
        }
        ensure_builtin_extensions_present(&mut cfg.extensions);
        let history = load_history(handler_home);
        let downloads = load_downloads(handler_home);
        Self {
            handler_home: handler_home.to_path_buf(),
            config: StdMutex::new(cfg),
            current_url: StdMutex::new(String::new()),
            visible: StdMutex::new(false),
            builtin_listen: StdMutex::new(None),
            proxy_started: StdMutex::new(false),
            proxy_log: StdMutex::new(VecDeque::with_capacity(MAX_PROXY_LOG)),
            last_bounds: StdMutex::new(None),
            active_workspace_path: StdMutex::new(None),
            active_project_slug: StdMutex::new(None),
            active_profile_key: StdMutex::new(String::new()),
            zoom_factor: StdMutex::new(1.0),
            device_preset: StdMutex::new("desktop".to_string()),
            history: StdMutex::new(history),
            downloads: StdMutex::new(downloads),
        }
    }

    pub fn push_proxy_entry(&self, entry: HackerProxyEntryDto) {
        let mut q = lock_or_recover(&self.proxy_log);
        if q.len() >= MAX_PROXY_LOG {
            q.pop_front();
        }
        q.push_back(entry);
    }

    pub fn record_history(&self, url: &str, title: Option<&str>) {
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return;
        }
        let mut q = lock_or_recover(&self.history);
        let fallback_title = title
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| t.to_string())
            .unwrap_or_else(|| {
                Url::parse(url)
                    .ok()
                    .and_then(|u| u.host_str().map(|h| h.to_string()))
                    .unwrap_or_else(|| url.to_string())
            });
        // Avoid duplicating consecutive identical URLs; refresh timestamp/title instead
        if let Some(last) = q.back_mut() {
            if last.url == url {
                if let Some(t) = title.map(str::trim).filter(|t| !t.is_empty()) {
                    last.title = t.to_string();
                }
                last.visited_at = Utc::now().to_rfc3339();
                save_history(&self.handler_home, &q);
                return;
            }
        }
        if q.len() >= MAX_HISTORY_ENTRIES {
            q.pop_front();
        }
        q.push_back(BrowserHistoryEntryDto {
            id: uuid::Uuid::new_v4().to_string(),
            url: url.to_string(),
            title: fallback_title,
            visited_at: Utc::now().to_rfc3339(),
        });
        save_history(&self.handler_home, &q);
    }

    pub fn update_latest_history_title(&self, title: &str) {
        let t = title.trim();
        if t.is_empty() {
            return;
        }
        let mut q = lock_or_recover(&self.history);
        if let Some(last) = q.back_mut() {
            last.title = t.to_string();
            save_history(&self.handler_home, &q);
        }
    }

    pub fn record_download(&self, url: &str, path: &Path, status: &str) {
        let mut q = lock_or_recover(&self.downloads);
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("download")
            .to_string();
        let path_str = path.display().to_string();
        if let Some(existing) = q.iter_mut().rev().find(|d| d.path == path_str) {
            existing.status = status.to_string();
            save_downloads(&self.handler_home, &q);
            return;
        }
        if q.len() >= MAX_DOWNLOAD_ENTRIES {
            q.pop_front();
        }
        q.push_back(BrowserDownloadEntryDto {
            id: uuid::Uuid::new_v4().to_string(),
            url: url.to_string(),
            filename,
            path: path_str,
            status: status.to_string(),
            started_at: Utc::now().to_rfc3339(),
        });
        save_downloads(&self.handler_home, &q);
    }

    pub fn effective_proxy_url(&self) -> Option<String> {
        let cfg = lock_or_recover(&self.config).clone();
        match cfg.proxy_mode.as_str() {
            "direct" => None,
            "system" => detect_env_or_system_proxy().map(|hp| format!("http://{hp}")),
            "burp" => Some("http://127.0.0.1:8080".to_string()),
            "yakit" => Some("http://127.0.0.1:8083".to_string()),
            "custom" => {
                let u = normalize_proxy_url(&cfg.custom_proxy_url);
                if u.is_empty() {
                    None
                } else {
                    Some(u)
                }
            }
            "builtin" => lock_or_recover(&self.builtin_listen)
                .as_ref()
                .map(|addr| format!("http://{addr}")),
            _ => None,
        }
    }

    pub fn profile_identifier(&self) -> String {
        let cfg = lock_or_recover(&self.config).clone();
        if cfg.profile_mode == "project" {
            if let Some(slug) = lock_or_recover(&self.active_project_slug).clone() {
                let clean: String = slug
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .take(40)
                    .collect();
                if !clean.is_empty() {
                    return format!("handler_proj_{clean}");
                }
            }
        }
        "handler_shared".to_string()
    }

    pub fn resolved_profile_dir(&self) -> PathBuf {
        self.handler_home
            .join("browser_profiles")
            .join(self.profile_identifier())
    }

    pub fn shutdown(&self) {
        *lock_or_recover(&self.visible) = false;
    }
}

fn deterministic_profile_uuid_bytes(key: &str) -> [u8; 16] {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    for &b in key.as_bytes() {
        h1 ^= b as u64;
        h1 = h1.wrapping_mul(0x0000_0100_0000_01b3);
        h2 = h2.wrapping_mul(0x0000_0100_0000_01b3) ^ (b as u64).wrapping_add(0x9e37_79b9);
    }
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&h1.to_be_bytes());
    out[8..].copy_from_slice(&h2.to_be_bytes());
    out[6] = (out[6] & 0x0f) | 0x40;
    out[8] = (out[8] & 0x3f) | 0x80;
    out
}

fn config_file_path(handler_home: &Path) -> PathBuf {
    handler_home.join("hacker_browser_v2.json")
}

fn history_file_path(handler_home: &Path) -> PathBuf {
    handler_home.join("hacker_browser_history.json")
}

fn downloads_file_path(handler_home: &Path) -> PathBuf {
    handler_home.join("hacker_browser_downloads.json")
}

fn load_browser_config(handler_home: &Path) -> HackerBrowserConfig {
    let path = config_file_path(handler_home);
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<HackerBrowserConfig>(&raw) {
            return cfg;
        }
    }
    HackerBrowserConfig::default()
}

fn save_browser_config(handler_home: &Path, cfg: &HackerBrowserConfig) {
    let path = config_file_path(handler_home);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(raw) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(path, raw);
    }
}

fn load_history(handler_home: &Path) -> VecDeque<BrowserHistoryEntryDto> {
    let path = history_file_path(handler_home);
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(list) = serde_json::from_str::<Vec<BrowserHistoryEntryDto>>(&raw) {
            let mut q = VecDeque::with_capacity(MAX_HISTORY_ENTRIES);
            for item in list.into_iter().take(MAX_HISTORY_ENTRIES) {
                q.push_back(item);
            }
            return q;
        }
    }
    VecDeque::with_capacity(MAX_HISTORY_ENTRIES)
}

fn save_history(handler_home: &Path, q: &VecDeque<BrowserHistoryEntryDto>) {
    let path = history_file_path(handler_home);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let slice: Vec<&BrowserHistoryEntryDto> = q.iter().collect();
    if let Ok(raw) = serde_json::to_string(&slice) {
        let _ = fs::write(path, raw);
    }
}

fn load_downloads(handler_home: &Path) -> VecDeque<BrowserDownloadEntryDto> {
    let path = downloads_file_path(handler_home);
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(list) = serde_json::from_str::<Vec<BrowserDownloadEntryDto>>(&raw) {
            let mut q = VecDeque::with_capacity(MAX_DOWNLOAD_ENTRIES);
            for item in list.into_iter().take(MAX_DOWNLOAD_ENTRIES) {
                q.push_back(item);
            }
            return q;
        }
    }
    VecDeque::with_capacity(MAX_DOWNLOAD_ENTRIES)
}

fn save_downloads(handler_home: &Path, q: &VecDeque<BrowserDownloadEntryDto>) {
    let path = downloads_file_path(handler_home);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let slice: Vec<&BrowserDownloadEntryDto> = q.iter().collect();
    if let Ok(raw) = serde_json::to_string(&slice) {
        let _ = fs::write(path, raw);
    }
}

fn is_local_host_input(t: &str) -> bool {
    let low = t.to_ascii_lowercase();
    low.starts_with("localhost")
        || low.starts_with("127.")
        || low.starts_with("10.")
        || low.starts_with("192.168.")
        || low.starts_with("172.16.")
        || low.starts_with("172.17.")
        || low.starts_with("172.18.")
        || low.starts_with("172.19.")
        || low.starts_with("172.2")
        || low.starts_with("172.30.")
        || low.starts_with("172.31.")
        || low.starts_with("[::1]")
        || low.ends_with(".local")
}

fn normalize_url_input(raw: &str, search_engine: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() || t == "handler://newtab" {
        return None;
    }
    if t.starts_with("http://") || t.starts_with("https://") || t.starts_with("about:") {
        Some(t.to_string())
    } else if !t.contains(char::is_whitespace) && is_local_host_input(t) {
        Some(format!("http://{t}"))
    } else if !t.contains(char::is_whitespace)
        && (t.contains('.') || t.contains(':'))
        && !t.starts_with('.')
        && !t.ends_with('.')
    {
        Some(format!("https://{t}"))
    } else {
        // Encode search query cleanly using configured search engine (default Bing — works globally & in CN)
        let q: String = t
            .bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
                    (b as char).to_string()
                } else if b == b' ' {
                    "+".to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
        let url = match search_engine.to_ascii_lowercase().as_str() {
            "google" => format!("https://www.google.com/search?q={q}"),
            "baidu" => format!("https://www.baidu.com/s?wd={q}"),
            "duckduckgo" => format!("https://duckduckgo.com/?q={q}"),
            _ => format!("https://www.bing.com/search?q={q}"),
        };
        Some(url)
    }
}

fn normalize_proxy_url(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    if t.starts_with("http://") || t.starts_with("https://") || t.starts_with("socks5://") {
        t.to_string()
    } else {
        format!("http://{t}")
    }
}

fn extract_scope_targets(ws_path: Option<&Path>) -> Vec<String> {
    let Some(ws) = ws_path else {
        return Vec::new();
    };
    let scope_file = ws.join("scope.md");
    let Ok(raw) = fs::read_to_string(scope_file) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for token in raw.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '`' | '\'' | '"' | ',' | ';' | '(' | ')' | '[' | ']' | '<' | '>'
            )
    }) {
        let t = token.trim().trim_end_matches('.');
        if t.len() < 4 || t.len() > 160 {
            continue;
        }
        if t.starts_with("http://") || t.starts_with("https://") {
            if seen.insert(t.to_string()) {
                out.push(t.to_string());
            }
        } else if !t.contains('*')
            && !t.contains('/')
            && t.contains('.')
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
        {
            let lower = t.to_ascii_lowercase();
            let bad_ext = [
                ".md", ".json", ".txt", ".pdf", ".png", ".jpg", ".js", ".ts", ".py", ".rs",
                ".toml", ".yaml", ".yml", ".xml", ".csv",
            ];
            if !bad_ext.iter().any(|ext| lower.ends_with(ext))
                && lower.chars().any(|c| c.is_ascii_alphabetic())
            {
                let url = format!("https://{lower}");
                if seen.insert(url.clone()) {
                    out.push(url);
                }
            }
        }
        if out.len() >= 10 {
            break;
        }
    }
    out
}

/// Windows Win32 fix for `wry 0.58.2` overlapping child WebView2 HWNDs:
/// 1. Ensures BOTH `main` and `hacker-browser` `WRY_WEBVIEW` child HWNDs have `WS_CLIPSIBLINGS`
///    (missing in wry, causing `main`'s DirectComposition surface to paint over the embedded browser).
/// 2. Promotes the non-fullscreen embedded `hacker-browser` child HWND to `HWND_TOP` so the
///    real webpage ALWAYS renders cleanly above the placeholder container inside RightDrawer!
#[cfg(windows)]
fn promote_embedded_child_webview_zorder(parent_hwnd: isize) {
    use std::ffi::c_void;

    const GWL_STYLE: i32 = -16;
    const GWL_EXSTYLE: i32 = -20;
    const WS_CLIPSIBLINGS: isize = 0x0400_0000;
    const WS_BORDER_MASK: isize = 0x0080_0000 | 0x0040_0000 | 0x0004_0000; // WS_BORDER | WS_DLGFRAME | WS_THICKFRAME
    const WS_EX_EDGE_MASK: isize = 0x0000_0200 | 0x0000_0100 | 0x0002_0000; // WS_EX_CLIENTEDGE | WS_EX_WINDOWEDGE | WS_EX_STATICEDGE
    const HWND_TOP: *mut c_void = std::ptr::null_mut();
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const SWP_FRAMECHANGED: u32 = 0x0020;

    #[repr(C)]
    #[derive(Default)]
    struct WinRect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    extern "system" {
        fn EnumChildWindows(
            hwnd_parent: *mut c_void,
            lp_enum_func: extern "system" fn(*mut c_void, isize) -> i32,
            l_param: isize,
        ) -> i32;
        fn GetParent(hwnd: *mut c_void) -> *mut c_void;
        fn GetClassNameW(hwnd: *mut c_void, lp_class_name: *mut u16, n_max_count: i32) -> i32;
        fn GetClientRect(hwnd: *mut c_void, lp_rect: *mut WinRect) -> i32;
        fn GetWindowRect(hwnd: *mut c_void, lp_rect: *mut WinRect) -> i32;
        fn GetWindowLongPtrW(hwnd: *mut c_void, n_index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: *mut c_void, n_index: i32, dw_new_long: isize) -> isize;
        fn SetWindowPos(
            hwnd: *mut c_void,
            hwnd_insert_after: *mut c_void,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        fn IsWindowVisible(hwnd: *mut c_void) -> i32;
    }

    struct EnumCtx {
        parent: *mut c_void,
        parent_w: i32,
        parent_h: i32,
        wry_children: Vec<(*mut c_void, i32, i32, bool)>,
    }

    extern "system" fn enum_proc(hwnd: *mut c_void, lparam: isize) -> i32 {
        unsafe {
            let ctx = &mut *(lparam as *mut EnumCtx);
            if GetParent(hwnd) != ctx.parent {
                return 1;
            }
            let mut cls = [0u16; 64];
            let len = GetClassNameW(hwnd, cls.as_mut_ptr(), cls.len() as i32);
            if len <= 0 {
                return 1;
            }
            let name = String::from_utf16_lossy(&cls[..len as usize]);
            if name == "WRY_WEBVIEW" {
                let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
                let desired_style = (style | WS_CLIPSIBLINGS) & !WS_BORDER_MASK;
                if desired_style != style {
                    let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, desired_style);
                }
                let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
                let desired_ex = ex_style & !WS_EX_EDGE_MASK;
                if desired_ex != ex_style {
                    let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired_ex);
                }
                let mut r = WinRect::default();
                let _ = GetWindowRect(hwnd, &mut r);
                let w = (r.right - r.left).max(0);
                let h = (r.bottom - r.top).max(0);
                let vis = IsWindowVisible(hwnd) != 0;
                ctx.wry_children.push((hwnd, w, h, vis));
            }
        }
        1
    }

    unsafe {
        let parent = parent_hwnd as *mut c_void;
        if parent.is_null() {
            return;
        }
        let mut client_rect = WinRect::default();
        let _ = GetClientRect(parent, &mut client_rect);
        let mut ctx = EnumCtx {
            parent,
            parent_w: (client_rect.right - client_rect.left).max(1),
            parent_h: (client_rect.bottom - client_rect.top).max(1),
            wry_children: Vec::new(),
        };
        let _ = EnumChildWindows(parent, enum_proc, &mut ctx as *mut EnumCtx as isize);

        // Identify the embedded browser child (smaller than the full-window `main` webview)
        // and promote it strictly to HWND_TOP with WS_CLIPSIBLINGS applied on all siblings.
        for &(hwnd, w, h, vis) in &ctx.wry_children {
            let is_fullscreen_main =
                w >= ctx.parent_w.saturating_sub(12) && h >= ctx.parent_h.saturating_sub(12);
            if !is_fullscreen_main && vis && w > 20 && h > 20 {
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                );
            }
        }
    }
}

#[cfg(not(windows))]
fn promote_embedded_child_webview_zorder(_parent_hwnd: isize) {}

fn apply_child_zorder_fix(window: &tauri::Window) {
    #[cfg(windows)]
    {
        if let Ok(hwnd) = window.hwnd() {
            promote_embedded_child_webview_zorder(hwnd.0 as isize);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = window;
    }
}

/// Reads Windows Internet Settings system proxy (`HKCU\...\Internet Settings\ProxyServer`)
/// so Handler's built-in proxy transparently chains through user's Clash / v2ray / system VPN!
#[cfg(windows)]
fn detect_windows_system_proxy() -> Option<String> {
    use std::ffi::c_void;

    const HKEY_CURRENT_USER: isize = -2147483647; // 0x80000001
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    const RRF_RT_REG_SZ: u32 = 0x0000_0002;

    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            lp_sub_key: *const u16,
            lp_value: *const u16,
            dw_flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\0"
        .encode_utf16()
        .collect();
    let val_enable: Vec<u16> = "ProxyEnable\0".encode_utf16().collect();
    let val_server: Vec<u16> = "ProxyServer\0".encode_utf16().collect();

    unsafe {
        let mut enabled: u32 = 0;
        let mut sz = std::mem::size_of::<u32>() as u32;
        let rc = RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            val_enable.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            &mut enabled as *mut u32 as *mut c_void,
            &mut sz,
        );
        if rc != 0 || enabled == 0 {
            return None;
        }

        let mut buf = [0u16; 512];
        let mut bsz = (buf.len() * 2) as u32;
        let rc2 = RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            val_server.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut bsz,
        );
        if rc2 != 0 || bsz < 2 {
            return None;
        }
        let wlen = (bsz as usize / 2).saturating_sub(1);
        let raw = String::from_utf16_lossy(&buf[..wlen]);
        // ProxyServer can be "127.0.0.1:7890" or "http=127.0.0.1:7890;https=127.0.0.1:7890"
        for part in raw.split(';') {
            let trimmed = part.trim();
            if let Some((_, hp)) = trimmed.split_once('=') {
                if let Some(parsed) = parse_upstream_host_port(hp) {
                    return Some(parsed);
                }
            } else if let Some(parsed) = parse_upstream_host_port(trimmed) {
                return Some(parsed);
            }
        }
    }
    None
}

#[cfg(not(windows))]
fn detect_windows_system_proxy() -> Option<String> {
    None
}

fn detect_env_or_system_proxy() -> Option<String> {
    for key in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
        if let Ok(val) = std::env::var(key) {
            if let Some(hp) = parse_upstream_host_port(&val) {
                return Some(hp);
            }
        }
    }
    detect_windows_system_proxy()
}

fn parse_upstream_host_port(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let u = Url::parse(&normalized).ok()?;
    let host = u.host_str()?;
    let port = u.port_or_known_default().unwrap_or(8080);
    Some(format!("{host}:{port}"))
}

/// Lazily starts the built-in local HTTP/HTTPS forward proxy ONLY when `proxy_mode == "builtin"`.
pub fn ensure_builtin_proxy_running_sync(runtime: Arc<HackerBrowserRuntime>) -> Option<String> {
    if let Some(existing) = lock_or_recover(&runtime.builtin_listen).clone() {
        return Some(existing);
    }

    let should_start = {
        let mut started = lock_or_recover(&runtime.proxy_started);
        if *started {
            false
        } else {
            *started = true;
            true
        }
    };

    if should_start {
        let rt_spawn = Arc::clone(&runtime);
        tauri::async_runtime::spawn(async move {
            let preferred: SocketAddr = ([127, 0, 0, 1], DEFAULT_PROXY_PORT).into();
            let listener = match TcpListener::bind(preferred).await {
                Ok(l) => l,
                Err(_) => match TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await {
                    Ok(l) => l,
                    Err(e) => {
                        tracing::warn!("Handler Built-in Proxy failed to bind: {e}");
                        *lock_or_recover(&rt_spawn.proxy_started) = false;
                        return;
                    }
                },
            };
            if let Ok(addr) = listener.local_addr() {
                *lock_or_recover(&rt_spawn.builtin_listen) = Some(addr.to_string());
                tracing::info!("Handler Built-in Proxy listening on http://{addr}");
            }

            loop {
                let Ok((client, _peer)) = listener.accept().await else {
                    continue;
                };
                let rt = Arc::clone(&rt_spawn);
                tokio::spawn(async move {
                    let _ = handle_proxy_connection(client, rt).await;
                });
            }
        });
    }

    for _ in 0..40 {
        if let Some(addr) = lock_or_recover(&runtime.builtin_listen).clone() {
            return Some(addr);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    lock_or_recover(&runtime.builtin_listen).clone()
}

enum ProxyUpstreamRoute {
    Direct,
    Http(String),
    Socks5(String),
}

fn resolve_live_proxy_route(cfg: &HackerBrowserConfig) -> (ProxyUpstreamRoute, String) {
    match cfg.proxy_mode.as_str() {
        "direct" => (ProxyUpstreamRoute::Direct, "direct".to_string()),
        "system" => {
            if let Some(hp) = detect_env_or_system_proxy() {
                (ProxyUpstreamRoute::Http(hp.clone()), format!("system:{hp}"))
            } else {
                (ProxyUpstreamRoute::Direct, "system:direct".to_string())
            }
        }
        "burp" => (
            ProxyUpstreamRoute::Http("127.0.0.1:8080".to_string()),
            "burp:127.0.0.1:8080".to_string(),
        ),
        "yakit" => (
            ProxyUpstreamRoute::Http("127.0.0.1:8083".to_string()),
            "yakit:127.0.0.1:8083".to_string(),
        ),
        "custom" => {
            let trimmed = cfg.custom_proxy_url.trim();
            let is_socks = trimmed.to_ascii_lowercase().starts_with("socks5://")
                || trimmed.to_ascii_lowercase().starts_with("socks5h://");
            if let Some(hp) = parse_upstream_host_port(trimmed) {
                if is_socks {
                    (ProxyUpstreamRoute::Socks5(hp.clone()), format!("socks5:{hp}"))
                } else {
                    (ProxyUpstreamRoute::Http(hp.clone()), format!("custom:{hp}"))
                }
            } else {
                (ProxyUpstreamRoute::Direct, "custom:direct".to_string())
            }
        }
        // "builtin" (default 6521 capture router) chains cleanly to explicit upstream or system proxy
        _ => {
            if let Some(hp) = parse_upstream_host_port(&cfg.upstream_proxy_url) {
                let is_socks = cfg
                    .upstream_proxy_url
                    .trim()
                    .to_ascii_lowercase()
                    .starts_with("socks5");
                if is_socks {
                    (ProxyUpstreamRoute::Socks5(hp.clone()), format!("6521->socks5:{hp}"))
                } else {
                    (ProxyUpstreamRoute::Http(hp.clone()), format!("6521->{hp}"))
                }
            } else if let Some(hp) = detect_env_or_system_proxy() {
                (ProxyUpstreamRoute::Http(hp.clone()), format!("6521->sys:{hp}"))
            } else {
                (ProxyUpstreamRoute::Direct, "6521->direct".to_string())
            }
        }
    }
}

async fn connect_via_socks5(
    proxy_addr: &str,
    dest_host: &str,
    dest_port: u16,
) -> anyhow::Result<TcpStream> {
    let mut stream = tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(proxy_addr))
        .await
        .map_err(|_| anyhow::anyhow!("SOCKS5 连接超时"))??;
    // RFC 1928 greeting: VER=5, NMETHODS=1, NO AUTH(0)
    stream.write_all(&[0x05, 0x01, 0x00]).await?;
    let mut resp = [0u8; 2];
    stream.read_exact(&mut resp).await?;
    if resp[0] != 0x05 || resp[1] != 0x00 {
        anyhow::bail!("SOCKS5 握手被拒绝");
    }
    let host_bytes = dest_host.as_bytes();
    if host_bytes.len() > 255 {
        anyhow::bail!("目标主机名过长");
    }
    let mut req = Vec::with_capacity(7 + host_bytes.len());
    req.extend_from_slice(&[0x05, 0x01, 0x00, 0x03, host_bytes.len() as u8]);
    req.extend_from_slice(host_bytes);
    req.extend_from_slice(&dest_port.to_be_bytes());
    stream.write_all(&req).await?;

    let mut hdr = [0u8; 4];
    stream.read_exact(&mut hdr).await?;
    if hdr[0] != 0x05 || hdr[1] != 0x00 {
        anyhow::bail!("SOCKS5 目标连接失败 (code={})", hdr[1]);
    }
    match hdr[3] {
        0x01 => {
            let mut skip = [0u8; 6];
            stream.read_exact(&mut skip).await?;
        }
        0x03 => {
            let mut len = [0u8; 1];
            stream.read_exact(&mut len).await?;
            let mut skip = vec![0u8; len[0] as usize + 2];
            stream.read_exact(&mut skip).await?;
        }
        0x04 => {
            let mut skip = [0u8; 18];
            stream.read_exact(&mut skip).await?;
        }
        _ => {}
    }
    Ok(stream)
}

async fn handle_proxy_connection(
    client: TcpStream,
    runtime: Arc<HackerBrowserRuntime>,
) -> anyhow::Result<()> {
    let mut reader = BufReader::new(client);
    let mut req_line = String::new();
    let n = reader.read_line(&mut req_line).await?;
    if n == 0 {
        return Ok(());
    }
    let trimmed_line = req_line.trim_end_matches(&['\r', '\n'][..]).to_string();
    let mut parts = trimmed_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let version = parts.next().unwrap_or("HTTP/1.1").to_string();
    if method.is_empty() || target.is_empty() {
        return Ok(());
    }

    let mut headers_raw: Vec<String> = Vec::new();
    let mut headers_clean: Vec<String> = Vec::new();
    let mut host_hdr = String::new();
    let mut cookie_hdr: Option<String> = None;
    let mut auth_hdr: Option<String> = None;
    loop {
        let mut line = String::new();
        let read_n = reader.read_line(&mut line).await?;
        if read_n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        let clean = line.trim_end_matches(&['\r', '\n'][..]);
        if !clean.is_empty() && headers_clean.len() < 32 {
            headers_clean.push(clean.chars().take(240).collect());
        }
        if let Some((k, v)) = clean.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if kl == "host" {
                host_hdr = val;
            } else if kl == "cookie" {
                cookie_hdr = Some(val);
            } else if kl == "authorization" {
                auth_hdr = Some(val);
            }
        }
        headers_raw.push(line);
        if headers_raw.len() > 128 {
            break;
        }
    }

    let cfg_snap = lock_or_recover(&runtime.config).clone();
    let (route, forwarded_via) = resolve_live_proxy_route(&cfg_snap);

    let display_host = if !host_hdr.is_empty() {
        host_hdr.clone()
    } else if let Ok(parsed) = Url::parse(&target) {
        parsed.host_str().unwrap_or(&target).to_string()
    } else {
        target.split(':').next().unwrap_or(&target).to_string()
    };

    runtime.push_proxy_entry(HackerProxyEntryDto {
        id: format!("px_{}", uuid::Uuid::new_v4().simple()),
        timestamp: Utc::now().to_rfc3339(),
        method: method.clone(),
        target: target.clone(),
        host: display_host,
        has_cookie: cookie_hdr.is_some(),
        has_auth: auth_hdr.is_some(),
        cookie_preview: cookie_hdr
            .as_ref()
            .map(|c| c.chars().take(180).collect::<String>()),
        auth_preview: auth_hdr
            .as_ref()
            .map(|a| a.chars().take(120).collect::<String>()),
        forwarded_via,
        request_headers: headers_clean,
    });

    if method.eq_ignore_ascii_case("CONNECT") {
        let (dest_host, dest_port) = if let Some((h, p)) = target.rsplit_once(':') {
            (h.trim_matches(&['[', ']'][..]).to_string(), p.parse::<u16>().unwrap_or(443))
        } else {
            (target.clone(), 443)
        };
        let dest = format!("{dest_host}:{dest_port}");

        let mut client = reader.into_inner();
        match route {
            ProxyUpstreamRoute::Http(up_addr) => {
                match tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(&up_addr)).await {
                    Ok(Ok(mut s)) => {
                        let mut forward_req = format!("CONNECT {dest} {version}\r\n");
                        for h in &headers_raw {
                            forward_req.push_str(h);
                        }
                        forward_req.push_str("\r\n");
                        s.write_all(forward_req.as_bytes()).await?;
                        let mut resp_buf = [0u8; 4096];
                        let rn = s.read(&mut resp_buf).await?;
                        client.write_all(&resp_buf[..rn]).await?;
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut s).await;
                    }
                    _ => {
                        let _ = client
                            .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                }
            }
            ProxyUpstreamRoute::Socks5(up_addr) => {
                match connect_via_socks5(&up_addr, &dest_host, dest_port).await {
                    Ok(mut upstream) => {
                        client
                            .write_all(b"HTTP/1.1 200 Connection Established\r\nProxy-Agent: Handler-Browser\r\n\r\n")
                            .await?;
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                    }
                    Err(_) => {
                        let _ = client
                            .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                }
            }
            ProxyUpstreamRoute::Direct => {
                match tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(&dest)).await {
                    Ok(Ok(mut upstream)) => {
                        client
                            .write_all(b"HTTP/1.1 200 Connection Established\r\nProxy-Agent: Handler-Browser\r\n\r\n")
                            .await?;
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
                    }
                    _ => {
                        let _ = client
                            .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                            .await;
                    }
                }
            }
        }
        return Ok(());
    }

    let buffered = reader.buffer().to_vec();
    let mut client = reader.into_inner();

    if let ProxyUpstreamRoute::Http(up_addr) = route {
        if let Ok(Ok(mut upstream)) =
            tokio::time::timeout(Duration::from_secs(10), TcpStream::connect(&up_addr)).await
        {
            upstream.write_all(req_line.as_bytes()).await?;
            for h in &headers_raw {
                upstream.write_all(h.as_bytes()).await?;
            }
            upstream.write_all(b"\r\n").await?;
            if !buffered.is_empty() {
                upstream.write_all(&buffered).await?;
            }
            let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
            return Ok(());
        } else {
            let _ = client
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            return Ok(());
        }
    }

    let parsed = Url::parse(&target).ok();
    let (host, port, path_and_query) = if let Some(u) = parsed {
        let h = u.host_str().unwrap_or(&host_hdr).to_string();
        let p = u.port_or_known_default().unwrap_or(80);
        let pq = match u.query() {
            Some(q) => format!("{}?{q}", u.path()),
            None => u.path().to_string(),
        };
        (h, p, pq)
    } else {
        let (h, p) = host_hdr
            .split_once(':')
            .map(|(a, b)| (a.to_string(), b.parse::<u16>().unwrap_or(80)))
            .unwrap_or_else(|| (host_hdr.clone(), 80));
        (h, p, target.clone())
    };
    if host.is_empty() {
        return Ok(());
    }

    let upstream_res = match route {
        ProxyUpstreamRoute::Socks5(up_addr) => connect_via_socks5(&up_addr, &host, port).await.ok(),
        _ => tokio::time::timeout(Duration::from_secs(10), TcpStream::connect((host.as_str(), port)))
            .await
            .ok()
            .and_then(|r| r.ok()),
    };

    if let Some(mut upstream) = upstream_res {
        let mut out = format!("{method} {path_and_query} {version}\r\n");
        for h in &headers_raw {
            if h.to_ascii_lowercase().starts_with("proxy-connection:") {
                continue;
            }
            out.push_str(h);
        }
        out.push_str("\r\n");
        upstream.write_all(out.as_bytes()).await?;
        if !buffered.is_empty() {
            upstream.write_all(&buffered).await?;
        }
        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
    } else {
        let _ = client
            .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
    }
    Ok(())
}

#[cfg(windows)]
fn call_cdp_method(
    webview: &tauri::Webview,
    method: &str,
    params_json: &str,
) -> anyhow::Result<serde_json::Value> {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows::core::HSTRING;

    let method_owned = method.to_string();
    let params_owned = params_json.to_string();
    let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
    let tx_err = tx.clone();

    webview
        .with_webview(move |pwv| {
            let controller = pwv.controller();
            let core_res = unsafe { controller.CoreWebView2() };
            let core = match core_res {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx_err.send(Err(format!("获取 CoreWebView2 失败: {e}")));
                    return;
                }
            };
            let tx_cb = tx.clone();
            let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                move |hr, result_pcwstr| {
                    if let Err(e) = hr {
                        let _ = tx_cb.send(Err(format!("CDP 调用失败: {e}")));
                    } else {
                        let s = if result_pcwstr.trim().is_empty() {
                            "{}".to_string()
                        } else {
                            result_pcwstr
                        };
                        let _ = tx_cb.send(Ok(s));
                    }
                    Ok(())
                },
            ));
            let m = HSTRING::from(method_owned);
            let p = HSTRING::from(params_owned);
            if let Err(e) = unsafe { core.CallDevToolsProtocolMethod(&m, &p, &handler) } {
                let _ = tx_err.send(Err(format!("发起 CDP 请求失败: {e}")));
            }
        })
        .map_err(|e| anyhow::anyhow!("无法调度至 WebView2 线程: {e}"))?;

    let raw = rx
        .recv_timeout(Duration::from_secs(6))
        .map_err(|_| anyhow::anyhow!("CDP 调用超时 ({method})"))?
        .map_err(|e| anyhow::anyhow!(e))?;
    Ok(serde_json::from_str(&raw).unwrap_or_else(|_| serde_json::json!({ "raw": raw })))
}

#[cfg(not(windows))]
fn call_cdp_method(
    _webview: &tauri::Webview,
    method: &str,
    _params_json: &str,
) -> anyhow::Result<serde_json::Value> {
    anyhow::bail!("当前平台暂不支持原生 WebView2 CDP ({method})")
}

/// Privacy-first design: Handler NEVER scans or reads private files (`Cookies`, `Login Data`,
/// `Local State`) belonging to third-party browsers (Chrome/Edge/Brave). Users explicitly import
/// Cookies via Cookie-Editor JSON, Netscape `cookies.txt`, or raw HTTP `Cookie:` headers.
fn detect_external_browser_profiles() -> Vec<ExternalBrowserProfileDto> {
    Vec::new()
}

fn parse_raw_cookies_text(raw: &str, fallback_url: &str) -> Vec<serde_json::Value> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    // 1. JSON array (Cookie-Editor / EditThisCookie / Handler export)
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        let arr_opt = val
            .as_array()
            .cloned()
            .or_else(|| val.get("cookies").and_then(|c| c.as_array()).cloned());
        if let Some(arr) = arr_opt {
            let mut out = Vec::new();
            for item in arr {
                let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let value = item.get("value").and_then(|v| v.as_str()).unwrap_or("");
                let domain = item.get("domain").and_then(|v| v.as_str()).unwrap_or("");
                let path = item.get("path").and_then(|v| v.as_str()).unwrap_or("/");
                let secure = item.get("secure").and_then(|v| v.as_bool()).unwrap_or(false);
                let http_only = item
                    .get("httpOnly")
                    .or_else(|| item.get("http_only"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let mut c = serde_json::json!({
                    "name": name,
                    "value": value,
                    "path": path,
                    "secure": secure,
                    "httpOnly": http_only,
                });
                if !domain.is_empty() {
                    c["domain"] = serde_json::json!(domain);
                } else if !fallback_url.is_empty() {
                    c["url"] = serde_json::json!(fallback_url);
                }
                out.push(c);
            }
            return out;
        }
    }

    // 2. Netscape cookies.txt format (7 tab-separated columns)
    let mut netscape_out = Vec::new();
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = l.split('\t').collect();
        if cols.len() >= 7 {
            let domain = cols[0].trim();
            let path = cols[2].trim();
            let secure = cols[3].eq_ignore_ascii_case("TRUE");
            let name = cols[5].trim();
            let value = cols[6].trim();
            if !name.is_empty() && !domain.is_empty() {
                netscape_out.push(serde_json::json!({
                    "name": name,
                    "value": value,
                    "domain": domain,
                    "path": if path.is_empty() { "/" } else { path },
                    "secure": secure,
                }));
            }
        }
    }
    if !netscape_out.is_empty() {
        return netscape_out;
    }

    // 3. Raw HTTP Cookie header string: "a=1; b=2"
    let header_body = trimmed
        .strip_prefix("Cookie:")
        .or_else(|| trimmed.strip_prefix("cookie:"))
        .unwrap_or(trimmed)
        .trim();
    let mut header_out = Vec::new();
    for part in header_body.split(';') {
        if let Some((k, v)) = part.trim().split_once('=') {
            let name = k.trim();
            let value = v.trim();
            if !name.is_empty() && !fallback_url.is_empty() {
                header_out.push(serde_json::json!({
                    "name": name,
                    "value": value,
                    "url": fallback_url,
                }));
            }
        }
    }
    header_out
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let ent = entry?;
        let sp = ent.path();
        let dp = dst.join(ent.file_name());
        if sp.is_dir() {
            copy_dir_recursive(&sp, &dp)?;
        } else {
            fs::copy(&sp, &dp)?;
        }
    }
    Ok(())
}

impl DesktopState {
    pub fn start_hacker_browser_proxy(&self) {
        let _ = ensure_builtin_proxy_running_sync(Arc::clone(&self.hacker_browser));
    }

    pub fn hacker_browser_set_workspace_context(&self, workspace_path: Option<&Path>) {
        let (path_opt, slug_opt) = match workspace_path {
            Some(p) if !p.as_os_str().is_empty() => {
                let slug = handler_core::Workspace::open(p)
                    .ok()
                    .map(|ws| ws.config().project_slug.clone())
                    .or_else(|| p.file_name().map(|s| s.to_string_lossy().to_string()));
                (Some(p.to_path_buf()), slug)
            }
            _ => (None, None),
        };
        *lock_or_recover(&self.hacker_browser.active_workspace_path) = path_opt;
        *lock_or_recover(&self.hacker_browser.active_project_slug) = slug_opt;
    }

    pub fn hacker_browser_state(&self) -> HackerBrowserStateDto {
        let cfg = lock_or_recover(&self.hacker_browser.config).clone();
        let current_url = lock_or_recover(&self.hacker_browser.current_url).clone();
        let visible = *lock_or_recover(&self.hacker_browser.visible);
        let builtin_listen = lock_or_recover(&self.hacker_browser.builtin_listen).clone();
        let active_proxy_url = self.hacker_browser.effective_proxy_url();
        let proxy_log_count = lock_or_recover(&self.hacker_browser.proxy_log).len();
        let active = lock_or_recover(&self.app_handle)
            .as_ref()
            .and_then(|app| app.get_webview(HACKER_BROWSER_LABEL))
            .is_some();
        let ws_path = lock_or_recover(&self.hacker_browser.active_workspace_path).clone();
        let scope_targets = extract_scope_targets(ws_path.as_deref());
        let active_project_slug = lock_or_recover(&self.hacker_browser.active_project_slug).clone();
        let zoom_factor = *lock_or_recover(&self.hacker_browser.zoom_factor);
        let device_preset = lock_or_recover(&self.hacker_browser.device_preset).clone();

        HackerBrowserStateDto {
            active,
            visible,
            current_url,
            proxy_mode: cfg.proxy_mode.clone(),
            active_proxy_url,
            builtin_proxy_listen: builtin_listen.map(|a| format!("http://{a}")),
            custom_proxy_url: cfg.custom_proxy_url.clone(),
            upstream_proxy_url: cfg.upstream_proxy_url.clone(),
            profile_dir: self.hacker_browser.resolved_profile_dir().display().to_string(),
            proxy_log_count,
            profile_mode: cfg.profile_mode.clone(),
            active_project_slug,
            browser_binary: Some("Chromium (WebView2 Shared Engine)".to_string()),
            cdp_port: None,
            start_page_url: None,
            tabs: Vec::new(),
            scope_targets,
            zoom_factor,
            device_preset,
            settings: cfg,
        }
    }

    fn desired_env_key(&self) -> String {
        // Proxy switching happens live inside the 127.0.0.1:6521 Tokio router in <1ms,
        // so ONLY switching the isolated profile identifier ever needs a new WebView2 environment!
        self.hacker_browser.profile_identifier()
    }

    fn build_child_webview_builder(
        &self,
        app: &AppHandle,
        parsed_url: &Url,
        proxy_str: Option<&str>,
        force_dedicated_dir: bool,
    ) -> WebviewBuilder<tauri::Wry> {
        let rt_nav = Arc::clone(&self.hacker_browser);
        let app_nav = app.clone();
        let rt_title = Arc::clone(&self.hacker_browser);
        let app_title = app.clone();
        let rt_dl = Arc::clone(&self.hacker_browser);
        let app_dl = app.clone();

        let mut builder = WebviewBuilder::new(
            HACKER_BROWSER_LABEL,
            WebviewUrl::External(parsed_url.clone()),
        )
        .background_color(tauri::window::Color(20, 21, 23, 255))
        .browser_extensions_enabled(true)
        .on_navigation(move |nav_url| {
            let s = nav_url.as_str().to_string();
            if s.starts_with("http://") || s.starts_with("https://") {
                *lock_or_recover(&rt_nav.current_url) = s.clone();
                rt_nav.record_history(&s, None);
                let _ = app_nav.emit(
                    "handler://hacker-browser-navigated",
                    serde_json::json!({ "url": s }),
                );
            }
            true
        })
        .on_document_title_changed(move |_wv, title| {
            let clean = title.trim().to_string();
            if !clean.is_empty() {
                rt_title.update_latest_history_title(&clean);
                let _ = app_title.emit(
                    "handler://hacker-browser-title-changed",
                    serde_json::json!({ "title": clean }),
                );
            }
        })
        .on_download(move |_wv, event| {
            match event {
                tauri::webview::DownloadEvent::Requested { url, destination } => {
                    rt_dl.record_download(url.as_str(), destination, "downloading");
                    let _ = app_dl.emit(
                        "handler://hacker-browser-download",
                        serde_json::json!({
                            "url": url.as_str(),
                            "path": destination.display().to_string(),
                            "status": "downloading",
                        }),
                    );
                }
                tauri::webview::DownloadEvent::Finished {
                    url,
                    path,
                    success,
                } => {
                    if let Some(p) = path {
                        let st = if success { "completed" } else { "failed" };
                        rt_dl.record_download(url.as_str(), &p, st);
                        let _ = app_dl.emit(
                            "handler://hacker-browser-download",
                            serde_json::json!({
                                "url": url.as_str(),
                                "path": p.display().to_string(),
                                "status": st,
                            }),
                        );
                    }
                }
                _ => {}
            }
            true
        });

        let ext_dir = self.handler_home().join("browser_extensions");
        if ext_dir.is_dir() {
            builder = builder.extensions_path(ext_dir);
        }

        if let Some(proxy) = proxy_str {
            // Dedicated isolated browser profile pinned to Handler's local 6521 live router:
            // - Completely isolated from main UI (never breaks main webview or causes 0x8007139F)
            // - Switching Direct / System / Burp / Yakit / Builtin / Custom takes <1ms with ZERO restart!
            let profile_dir = self.hacker_browser.resolved_profile_dir();
            let _ = fs::create_dir_all(&profile_dir);
            let combined_args = format!(
                "{SHARED_WEBVIEW2_ARGS} --proxy-server={proxy} --proxy-bypass-list=<-loopback>"
            );
            builder = builder
                .data_directory(profile_dir)
                .additional_browser_args(&combined_args);
            if let Ok(proxy_url) = Url::parse(proxy) {
                builder = builder.proxy_url(proxy_url);
            }
        } else if force_dedicated_dir {
            let profile_dir = self.hacker_browser.resolved_profile_dir();
            let _ = fs::create_dir_all(&profile_dir);
            builder = builder
                .data_directory(profile_dir)
                .additional_browser_args(SHARED_WEBVIEW2_ARGS);
        } else {
            let profile_id = self.hacker_browser.profile_identifier();
            let pid_bytes = deterministic_profile_uuid_bytes(&profile_id);
            builder = builder
                .additional_browser_args(SHARED_WEBVIEW2_ARGS)
                .profile_identifier(pid_bytes);
        }

        builder
    }

    fn spawn_child_webview(
        &self,
        app: &AppHandle,
        url_str: &str,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        visible: bool,
    ) -> anyhow::Result<()> {
        let window = app
            .get_window("main")
            .ok_or_else(|| anyhow::anyhow!("未找到主窗口 main"))?;
        let cfg = lock_or_recover(&self.hacker_browser.config).clone();
        let norm = normalize_url_input(url_str, &cfg.search_engine)
            .ok_or_else(|| anyhow::anyhow!("目标 URL 不能为空"))?;
        let parsed_url = Url::parse(&norm)
            .map_err(|e| anyhow::anyhow!("URL 格式无效 ({norm}): {e}"))?;

        // Always ensure Handler's lightweight 127.0.0.1:6521 live proxy router is listening
        // so switching proxy modes (Direct / System / Burp / Yakit / Builtin / Custom) is instant (0ms)
        // with ZERO WebView2 restarts and full real-time capture in DevTools' 抓包流量 tab!
        let router_proxy = ensure_builtin_proxy_running_sync(Arc::clone(&self.hacker_browser))
            .map(|addr| format!("http://{addr}"));
        let pos = Position::Logical(LogicalPosition::new(x.max(0.0).round(), y.max(0.0).round()));
        let sz = Size::Logical(LogicalSize::new(width.max(120.0).floor(), height.max(120.0).floor()));

        let builder =
            self.build_child_webview_builder(app, &parsed_url, router_proxy.as_deref(), false);
        let webview = match window.add_child(builder, pos, sz) {
            Ok(wv) => wv,
            Err(first_err) => {
                tracing::warn!(
                    "Built-in Chromium creation returned {first_err}; retrying with clean dedicated profile"
                );
                let fallback_builder =
                    self.build_child_webview_builder(app, &parsed_url, None, true);
                window.add_child(fallback_builder, pos, sz)?
            }
        };

        let zoom = *lock_or_recover(&self.hacker_browser.zoom_factor);
        if (zoom - 1.0).abs() > 0.01 {
            let _ = webview.set_zoom(zoom);
        }

        // Auto-apply any pending imported cookies that were imported before the webview spawned
        self.apply_pending_imported_cookies(&webview);

        if visible {
            let _ = webview.show();
            apply_child_zorder_fix(&window);
        } else {
            let _ = webview.hide();
        }
        *lock_or_recover(&self.hacker_browser.current_url) = parsed_url.to_string();
        self.hacker_browser.record_history(parsed_url.as_str(), None);
        *lock_or_recover(&self.hacker_browser.visible) = visible;
        *lock_or_recover(&self.hacker_browser.last_bounds) = Some((x, y, width, height));
        *lock_or_recover(&self.hacker_browser.active_profile_key) = self.desired_env_key();
        Ok(())
    }

    pub fn hacker_browser_open_or_sync(
        &self,
        app: &AppHandle,
        url: Option<String>,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        visible: bool,
    ) -> anyhow::Result<HackerBrowserStateDto> {
        *lock_or_recover(&self.hacker_browser.last_bounds) = Some((x, y, width, height));
        let desired_key = self.desired_env_key();
        let active_key = lock_or_recover(&self.hacker_browser.active_profile_key).clone();
        let search_engine = lock_or_recover(&self.hacker_browser.config)
            .search_engine
            .clone();

        // If profile/proxy changed while webview exists, recreate cleanly
        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            if !active_key.is_empty() && active_key != desired_key {
                let _ = wv.close();
                std::thread::sleep(Duration::from_millis(220));
            }
        }

        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            if let Some(ref u) = url {
                if let Some(norm) = normalize_url_input(u, &search_engine) {
                    let cur = lock_or_recover(&self.hacker_browser.current_url).clone();
                    if norm != cur {
                        if let Ok(parsed) = Url::parse(&norm) {
                            let _ = wv.navigate(parsed);
                            *lock_or_recover(&self.hacker_browser.current_url) = norm;
                        }
                    }
                }
            }
            if visible && width >= 40.0 && height >= 40.0 {
                let bounds = Rect {
                    position: Position::Logical(LogicalPosition::new(x.max(0.0).round(), y.max(0.0).round())),
                    size: Size::Logical(LogicalSize::new(width.max(40.0).floor(), height.max(40.0).floor())),
                };
                let _ = wv.set_bounds(bounds);
                let _ = wv.show();
                if let Some(win) = app.get_window("main") {
                    apply_child_zorder_fix(&win);
                }
                *lock_or_recover(&self.hacker_browser.visible) = true;
            } else {
                let _ = wv.hide();
                *lock_or_recover(&self.hacker_browser.visible) = false;
            }
        } else if visible && width >= 40.0 && height >= 40.0 {
            let target_opt = url
                .as_deref()
                .and_then(|s| normalize_url_input(s, &search_engine))
                .or_else(|| {
                    let cur = lock_or_recover(&self.hacker_browser.current_url).clone();
                    normalize_url_input(&cur, &search_engine)
                });
            if let Some(target) = target_opt {
                self.spawn_child_webview(app, &target, x, y, width, height, true)?;
            }
        }

        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_hide(&self, app: &AppHandle) -> anyhow::Result<HackerBrowserStateDto> {
        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            let _ = wv.hide();
        }
        *lock_or_recover(&self.hacker_browser.visible) = false;
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_navigate(
        &self,
        app: &AppHandle,
        url: &str,
    ) -> anyhow::Result<HackerBrowserStateDto> {
        let search_engine = lock_or_recover(&self.hacker_browser.config)
            .search_engine
            .clone();
        let Some(norm) = normalize_url_input(url, &search_engine) else {
            return self.hacker_browser_hide(app);
        };
        let parsed = Url::parse(&norm).map_err(|e| anyhow::anyhow!("URL 格式无效 ({norm}): {e}"))?;
        *lock_or_recover(&self.hacker_browser.current_url) = norm.clone();

        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            wv.navigate(parsed)?;
            let vis = *lock_or_recover(&self.hacker_browser.visible);
            if vis {
                let _ = wv.show();
                if let Some(win) = app.get_window("main") {
                    apply_child_zorder_fix(&win);
                }
            }
        } else if let Some((x, y, w, h)) = *lock_or_recover(&self.hacker_browser.last_bounds) {
            if w >= 40.0 && h >= 40.0 {
                self.spawn_child_webview(app, &norm, x, y, w, h, true)?;
            }
        }
        let _ = app.emit(
            "handler://hacker-browser-navigated",
            serde_json::json!({ "url": norm }),
        );
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_action(
        &self,
        app: &AppHandle,
        action: &str,
    ) -> anyhow::Result<HackerBrowserStateDto> {
        if let Some(ws_path) = action.strip_prefix("sync_workspace:") {
            let p = if ws_path.trim().is_empty() {
                None
            } else {
                Some(Path::new(ws_path.trim()))
            };
            self.hacker_browser_set_workspace_context(p);
            return Ok(self.hacker_browser_state());
        }

        match action {
            "close" | "sleep" => {
                if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
                    let _ = wv.close();
                }
                *lock_or_recover(&self.hacker_browser.visible) = false;
                *lock_or_recover(&self.hacker_browser.current_url) = String::new();
            }
            "set_profile_project" => {
                {
                    let mut cfg = lock_or_recover(&self.hacker_browser.config);
                    cfg.profile_mode = "project".to_string();
                    save_browser_config(&self.handler_home(), &cfg);
                }
                if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
                    let _ = wv.close();
                    std::thread::sleep(Duration::from_millis(220));
                }
                *lock_or_recover(&self.hacker_browser.visible) = false;
            }
            "set_profile_shared" => {
                {
                    let mut cfg = lock_or_recover(&self.hacker_browser.config);
                    cfg.profile_mode = "shared".to_string();
                    save_browser_config(&self.handler_home(), &cfg);
                }
                if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
                    let _ = wv.close();
                    std::thread::sleep(Duration::from_millis(220));
                }
                *lock_or_recover(&self.hacker_browser.visible) = false;
            }
            "back" => {
                if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
                    let _ = wv.eval("window.history.back();");
                }
            }
            "forward" => {
                if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
                    let _ = wv.eval("window.history.forward();");
                }
            }
            "reload" => {
                if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
                    let _ = wv.reload();
                }
            }
            "print" => {
                if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
                    wv.print().map_err(|e| anyhow::anyhow!("打印失败: {e}"))?;
                }
            }
            "devtools" => {
                if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
                    wv.open_devtools();
                }
            }
            "clear_data" => {
                if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
                    let _ = wv.clear_all_browsing_data();
                }
            }
            other => anyhow::bail!("未知浏览器动作: {other}"),
        }
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_set_zoom(
        &self,
        app: &AppHandle,
        scale_factor: f64,
    ) -> anyhow::Result<HackerBrowserStateDto> {
        let clamped = scale_factor.clamp(0.5, 2.5);
        *lock_or_recover(&self.hacker_browser.zoom_factor) = clamped;
        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            let _ = wv.set_zoom(clamped);
        }
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_find_in_page(
        &self,
        app: &AppHandle,
        query: &str,
        forward: bool,
    ) -> anyhow::Result<bool> {
        let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) else {
            return Ok(false);
        };
        let q_json = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".to_string());
        let backwards = if forward { "false" } else { "true" };
        let script = format!(
            "try {{ window.find({q_json}, false, {backwards}, true, false, false, false); }} catch(_e) {{}}"
        );
        wv.eval(&script)?;
        Ok(true)
    }

    pub fn hacker_browser_set_device_mode(
        &self,
        app: &AppHandle,
        preset: &str,
    ) -> anyhow::Result<HackerBrowserStateDto> {
        let norm = match preset.trim().to_ascii_lowercase().as_str() {
            "iphone" => "iphone",
            "ipad" => "ipad",
            "android" => "android",
            _ => "desktop",
        };
        *lock_or_recover(&self.hacker_browser.device_preset) = norm.to_string();

        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            match norm {
                "desktop" => {
                    let _ = call_cdp_method(&wv, "Emulation.clearDeviceMetricsOverride", "{}");
                    let _ = call_cdp_method(
                        &wv,
                        "Emulation.setUserAgentOverride",
                        &serde_json::json!({ "userAgent": "" }).to_string(),
                    );
                }
                "iphone" => {
                    let _ = call_cdp_method(
                        &wv,
                        "Emulation.setDeviceMetricsOverride",
                        &serde_json::json!({
                            "width": 393,
                            "height": 852,
                            "deviceScaleFactor": 3,
                            "mobile": true
                        })
                        .to_string(),
                    );
                    let _ = call_cdp_method(
                        &wv,
                        "Emulation.setUserAgentOverride",
                        &serde_json::json!({
                            "userAgent": "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1"
                        })
                        .to_string(),
                    );
                }
                "ipad" => {
                    let _ = call_cdp_method(
                        &wv,
                        "Emulation.setDeviceMetricsOverride",
                        &serde_json::json!({
                            "width": 820,
                            "height": 1180,
                            "deviceScaleFactor": 2,
                            "mobile": true
                        })
                        .to_string(),
                    );
                    let _ = call_cdp_method(
                        &wv,
                        "Emulation.setUserAgentOverride",
                        &serde_json::json!({
                            "userAgent": "Mozilla/5.0 (iPad; CPU OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1"
                        })
                        .to_string(),
                    );
                }
                "android" => {
                    let _ = call_cdp_method(
                        &wv,
                        "Emulation.setDeviceMetricsOverride",
                        &serde_json::json!({
                            "width": 412,
                            "height": 915,
                            "deviceScaleFactor": 2.625,
                            "mobile": true
                        })
                        .to_string(),
                    );
                    let _ = call_cdp_method(
                        &wv,
                        "Emulation.setUserAgentOverride",
                        &serde_json::json!({
                            "userAgent": "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36"
                        })
                        .to_string(),
                    );
                }
                _ => {}
            }
        }
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_capture_screenshot(
        &self,
        app: &AppHandle,
        workspace_path: Option<String>,
    ) -> anyhow::Result<BrowserScreenshotResultDto> {
        let wv = app
            .get_webview(HACKER_BROWSER_LABEL)
            .ok_or_else(|| anyhow::anyhow!("请先在内置浏览器中打开目标网页再截图"))?;
        let val = call_cdp_method(
            &wv,
            "Page.captureScreenshot",
            &serde_json::json!({ "format": "png", "fromSurface": true }).to_string(),
        )?;
        let b64 = val
            .get("data")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("Chromium 未返回截图数据"))?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| anyhow::anyhow!("解码截图失败: {e}"))?;

        let out_dir = workspace_path
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|ws| PathBuf::from(ws).join("scratch").join("screenshots"))
            .unwrap_or_else(|| self.handler_home().join("browser_screenshots"));
        fs::create_dir_all(&out_dir)?;
        let fname = format!("browser_{}.png", Utc::now().format("%Y%m%d_%H%M%S"));
        let out_path = out_dir.join(fname);
        fs::write(&out_path, &bytes)?;

        Ok(BrowserScreenshotResultDto {
            path: out_path.display().to_string(),
            data_url: format!("data:image/png;base64,{b64}"),
            bytes: bytes.len(),
        })
    }

    pub fn hacker_browser_clear_browsing_data(
        &self,
        app: &AppHandle,
        req: ClearBrowsingDataRequestDto,
    ) -> anyhow::Result<HackerBrowserStateDto> {
        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            if req.cookies && req.cache {
                let _ = wv.clear_all_browsing_data();
            } else {
                if req.cookies {
                    let _ = call_cdp_method(&wv, "Network.clearBrowserCookies", "{}");
                }
                if req.cache {
                    let _ = call_cdp_method(&wv, "Network.clearBrowserCache", "{}");
                }
            }
        }
        if req.history {
            let mut q = lock_or_recover(&self.hacker_browser.history);
            q.clear();
            save_history(&self.handler_home(), &q);
        }
        if req.downloads {
            let mut q = lock_or_recover(&self.hacker_browser.downloads);
            q.clear();
            save_downloads(&self.handler_home(), &q);
        }
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_get_settings(&self) -> HackerBrowserConfig {
        lock_or_recover(&self.hacker_browser.config).clone()
    }

    pub fn hacker_browser_update_settings(
        &self,
        app: &AppHandle,
        mut next: HackerBrowserConfig,
    ) -> anyhow::Result<HackerBrowserStateDto> {
        if next.site_permissions.is_empty() {
            next.site_permissions = default_site_permissions();
        }
        let profile_changed = {
            let mut cfg = lock_or_recover(&self.hacker_browser.config);
            if next.proxy_mode == "auto_switch" {
                next.proxy_mode = "system".to_string();
            }
            let changed = cfg.profile_mode != next.profile_mode;
            *cfg = next;
            save_browser_config(&self.handler_home(), &cfg);
            changed
        };
        if profile_changed {
            if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
                let _ = wv.close();
                std::thread::sleep(Duration::from_millis(180));
            }
            *lock_or_recover(&self.hacker_browser.visible) = false;
        }
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_list_history(&self, limit: usize) -> Vec<BrowserHistoryEntryDto> {
        let q = lock_or_recover(&self.hacker_browser.history);
        let lim = limit.clamp(1, MAX_HISTORY_ENTRIES);
        q.iter().rev().take(lim).cloned().collect()
    }

    pub fn hacker_browser_delete_history_item(&self, id: &str) -> Vec<BrowserHistoryEntryDto> {
        let mut q = lock_or_recover(&self.hacker_browser.history);
        q.retain(|item| item.id != id);
        save_history(&self.handler_home(), &q);
        q.iter().rev().cloned().collect()
    }

    pub fn hacker_browser_clear_history(&self) {
        let mut q = lock_or_recover(&self.hacker_browser.history);
        q.clear();
        save_history(&self.handler_home(), &q);
    }

    pub fn hacker_browser_list_downloads(&self, limit: usize) -> Vec<BrowserDownloadEntryDto> {
        let q = lock_or_recover(&self.hacker_browser.downloads);
        let lim = limit.clamp(1, MAX_DOWNLOAD_ENTRIES);
        q.iter().rev().take(lim).cloned().collect()
    }

    pub fn hacker_browser_clear_downloads(&self) {
        let mut q = lock_or_recover(&self.hacker_browser.downloads);
        q.clear();
        save_downloads(&self.handler_home(), &q);
    }

    pub fn hacker_browser_detect_external_profiles(&self) -> Vec<ExternalBrowserProfileDto> {
        detect_external_browser_profiles()
    }

    pub fn hacker_browser_import_browser_data(
        &self,
        _app: &AppHandle,
        _req: BrowserImportRequestDto,
    ) -> anyhow::Result<BrowserImportResultDto> {
        Ok(BrowserImportResultDto {
            ok: true,
            imported_history: 0,
            imported_bookmarks: 0,
            imported_cookies: 0,
            imported_extensions: 0,
            imported_passwords: 0,
            warnings: vec![
                "为确保隐私合规与系统安全，Handler 不会主动扫描或读取外部浏览器的受保护数据库。请直接选择导出的 .json / Netscape cookies.txt 文件或粘贴 Cookie 请求头完成导入。".to_string(),
            ],
            message: "请使用下方标准 JSON / Netscape 文件导入 Cookie".to_string(),
        })
    }

    pub fn hacker_browser_import_cookies_raw(
        &self,
        app: &AppHandle,
        raw_text: &str,
        target_url: Option<String>,
    ) -> anyhow::Result<usize> {
        let fallback = target_url
            .unwrap_or_else(|| lock_or_recover(&self.hacker_browser.current_url).clone());
        let cookies = parse_raw_cookies_text(raw_text, &fallback);
        if cookies.is_empty() {
            anyhow::bail!("未解析到有效 Cookie（支持 Cookie-Editor JSON、Netscape cookies.txt 或 Cookie 请求头）");
        }
        // Persist so cookies also auto-apply when the built-in Chromium opens next
        let cache_path = self.handler_home().join("hacker_browser_imported_cookies.json");
        let _ = fs::write(
            &cache_path,
            serde_json::to_string(&cookies).unwrap_or_else(|_| "[]".to_string()),
        );
        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            call_cdp_method(
                &wv,
                "Network.setCookies",
                &serde_json::json!({ "cookies": cookies }).to_string(),
            )?;
        }
        Ok(cookies.len())
    }

    /// Fast in-memory JPEG frame capture (~15-25ms, zero disk I/O) used as a live backdrop
    /// underneath floating browser toolbar popovers so clicking menus/plugins NEVER blacks out!
    pub fn hacker_browser_quick_frame(&self, app: &AppHandle) -> anyhow::Result<String> {
        let wv = app
            .get_webview(HACKER_BROWSER_LABEL)
            .ok_or_else(|| anyhow::anyhow!("内置浏览器尚未激活"))?;
        let val = call_cdp_method(
            &wv,
            "Page.captureScreenshot",
            &serde_json::json!({
                "format": "jpeg",
                "quality": 75,
                "fromSurface": true
            })
            .to_string(),
        )?;
        let b64 = val
            .get("data")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow::anyhow!("未返回帧图像"))?;
        Ok(format!("data:image/jpeg;base64,{b64}"))
    }

    /// Chromium DevTools Protocol (CDP) bridge for Handler's built-in DevTools.
    /// Safe read-only methods (`Network.getCookies`, `Security.*`) are always available;
    /// full Chromium DevTools inspection & mutation (`DOM.*`, `CSS.*`, `Overlay.*`, `DOMDebugger.*`,
    /// `Runtime.*`, `Page.getResource*`, `Performance.*`, `Network.setCookie`, `Network.deleteCookies`,
    /// `HeapProfiler.*`) require `full_cdp_enabled` in Browser Settings → 开发者模式!
    pub fn hacker_browser_devtools_cdp(
        &self,
        app: &AppHandle,
        method: &str,
        params_json: Option<String>,
    ) -> anyhow::Result<serde_json::Value> {
        const ALWAYS_SAFE_METHODS: &[&str] = &["Network.getCookies", "Security."];
        const FULL_CDP_PREFIXES: &[&str] = &[
            "DOM.",
            "CSS.",
            "Overlay.",
            "DOMDebugger.",
            "Runtime.evaluate",
            "Runtime.callFunctionOn",
            "Page.getResourceTree",
            "Page.getResourceContent",
            "Page.getFrameTree",
            "Network.deleteCookies",
            "Network.setCookie",
            "Performance.enable",
            "Performance.getMetrics",
            "HeapProfiler.",
        ];
        let is_always_safe = ALWAYS_SAFE_METHODS.iter().any(|p| method.starts_with(p));
        let is_full_cdp = FULL_CDP_PREFIXES.iter().any(|p| method.starts_with(p));
        if !is_always_safe && !is_full_cdp {
            anyhow::bail!("内置控制台不允许调用未授权 CDP 方法: {method}");
        }
        if !is_always_safe {
            let full_enabled = lock_or_recover(&self.hacker_browser.config).full_cdp_enabled;
            if !full_enabled {
                anyhow::bail!(
                    "CDP_PERMISSION_REQUIRED: 此控制台功能需要在「设置 → 集成 → 浏览器 → 开发者模式」中开启「启用完整 CDP 访问权限」"
                );
            }
        }
        let wv = app
            .get_webview(HACKER_BROWSER_LABEL)
            .ok_or_else(|| anyhow::anyhow!("请先在浏览器中打开目标页面"))?;
        call_cdp_method(&wv, method, params_json.as_deref().unwrap_or("{}"))
    }

    pub fn hacker_browser_cdp_call(
        &self,
        app: &AppHandle,
        method: &str,
        params_json: Option<String>,
    ) -> anyhow::Result<serde_json::Value> {
        let enabled = lock_or_recover(&self.hacker_browser.config).full_cdp_enabled;
        if !enabled {
            anyhow::bail!("完整 CDP 访问权限未开启（可在 设置 → 集成 → 浏览器 → 开发者模式 中启用）");
        }
        let wv = app
            .get_webview(HACKER_BROWSER_LABEL)
            .ok_or_else(|| anyhow::anyhow!("内置浏览器尚未打开目标页面"))?;
        call_cdp_method(&wv, method, params_json.as_deref().unwrap_or("{}"))
    }

    /// Zero-freeze instant proxy mode switching (< 1ms):
    /// Updates the live routing table of Handler's 127.0.0.1:6521 Tokio router in-place
    /// without closing or recreating the WebView2 instance!
    pub fn hacker_browser_set_proxy(
        &self,
        _app: &AppHandle,
        proxy_mode: &str,
        custom_proxy_url: Option<String>,
        upstream_proxy_url: Option<String>,
    ) -> anyhow::Result<HackerBrowserStateDto> {
        let mode_norm = match proxy_mode.trim().to_ascii_lowercase().as_str() {
            "builtin" => "builtin".to_string(),
            "burp" => "burp".to_string(),
            "yakit" => "yakit".to_string(),
            "custom" => "custom".to_string(),
            "system" => "system".to_string(),
            _ => "direct".to_string(),
        };
        let _ = ensure_builtin_proxy_running_sync(Arc::clone(&self.hacker_browser));
        {
            let mut cfg = lock_or_recover(&self.hacker_browser.config);
            cfg.proxy_mode = mode_norm;
            if let Some(c) = custom_proxy_url {
                cfg.custom_proxy_url = c.trim().to_string();
            }
            if let Some(u) = upstream_proxy_url {
                cfg.upstream_proxy_url = u.trim().to_string();
            }
            save_browser_config(&self.handler_home(), &cfg);
        }
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_get_cookies(
        &self,
        app: &AppHandle,
        url_override: Option<String>,
    ) -> anyhow::Result<HackerBrowserCookiesResultDto> {
        let search_engine = lock_or_recover(&self.hacker_browser.config)
            .search_engine
            .clone();
        let target_url = url_override
            .as_deref()
            .and_then(|s| normalize_url_input(s, &search_engine))
            .unwrap_or_else(|| lock_or_recover(&self.hacker_browser.current_url).clone());
        let parsed = Url::parse(&target_url).ok();

        let raw_cookies = if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            if let Some(ref u) = parsed {
                wv.cookies_for_url(u.clone())
                    .or_else(|_| wv.cookies())
                    .unwrap_or_default()
            } else {
                wv.cookies().unwrap_or_default()
            }
        } else {
            Vec::new()
        };

        let mut list: Vec<HackerBrowserCookieDto> = raw_cookies
            .into_iter()
            .map(|c| HackerBrowserCookieDto {
                name: c.name().to_string(),
                value: c.value().to_string(),
                domain: c.domain().unwrap_or("").to_string(),
                path: c.path().unwrap_or("/").to_string(),
                http_only: c.http_only().unwrap_or(false),
                secure: c.secure().unwrap_or(false),
            })
            .collect();

        let mut seen = HashSet::new();
        list.retain(|c| seen.insert((c.domain.clone(), c.name.clone())));

        let http_only_count = list.iter().filter(|c| c.http_only).count();
        let cookie_header = list
            .iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>()
            .join("; ");

        Ok(HackerBrowserCookiesResultDto {
            url: target_url,
            cookie_header,
            count: list.len(),
            http_only_count,
            cookies: list,
        })
    }

    pub fn hacker_browser_sync_cookies_to_workspace(
        &self,
        app: &AppHandle,
        workspace_path: &Path,
        url_override: Option<String>,
    ) -> anyhow::Result<String> {
        let res = self.hacker_browser_get_cookies(app, url_override)?;
        let scratch = workspace_path.join("scratch");
        fs::create_dir_all(&scratch)?;
        let out_path = scratch.join("hacker_browser_cookies.json");
        let payload = serde_json::json!({
            "captured_at": Utc::now().to_rfc3339(),
            "url": res.url,
            "cookie_header": res.cookie_header,
            "count": res.count,
            "http_only_count": res.http_only_count,
            "cookies": res.cookies,
        });
        fs::write(&out_path, serde_json::to_string_pretty(&payload)?)?;
        Ok(out_path.display().to_string())
    }

    pub fn hacker_browser_proxy_log(&self, limit: usize) -> Vec<HackerProxyEntryDto> {
        let q = lock_or_recover(&self.hacker_browser.proxy_log);
        let lim = limit.clamp(1, MAX_PROXY_LOG);
        q.iter().rev().take(lim).cloned().collect()
    }

    pub fn hacker_browser_clear_proxy_log(&self) {
        lock_or_recover(&self.hacker_browser.proxy_log).clear();
    }

    fn apply_pending_imported_cookies(&self, wv: &tauri::Webview) {
        let cache_path = self.handler_home().join("hacker_browser_imported_cookies.json");
        let Ok(raw) = fs::read_to_string(&cache_path) else {
            return;
        };
        if let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(&raw) {
            if !arr.is_empty() {
                let _ = call_cdp_method(
                    wv,
                    "Network.setCookies",
                    &serde_json::json!({ "cookies": arr }).to_string(),
                );
            }
        }
    }

    pub fn hacker_browser_delete_download_item(&self, id: &str) -> Vec<BrowserDownloadEntryDto> {
        let mut q = lock_or_recover(&self.hacker_browser.downloads);
        q.retain(|item| item.id != id);
        save_downloads(&self.handler_home(), &q);
        q.iter().rev().cloned().collect()
    }

    pub fn hacker_browser_add_extension(
        &self,
        app: &AppHandle,
        dir_path: &str,
    ) -> anyhow::Result<HackerBrowserStateDto> {
        let src = PathBuf::from(dir_path.trim());
        let manifest_path = src.join("manifest.json");
        if !manifest_path.is_file() {
            anyhow::bail!("所选目录缺少 manifest.json（请先解压 Chromium 扩展目录）");
        }
        let manifest_raw = fs::read_to_string(&manifest_path)?;
        let manifest: serde_json::Value = serde_json::from_str(&manifest_raw)
            .map_err(|e| anyhow::anyhow!("manifest.json 解析失败: {e}"))?;
        let name = manifest
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.starts_with("__MSG_"))
            .unwrap_or_else(|| {
                src.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Chromium Extension")
            })
            .to_string();
        let description = manifest
            .get("description")
            .and_then(|v| v.as_str())
            .filter(|s| !s.starts_with("__MSG_"))
            .unwrap_or("已加载的 Chromium 扩展程序")
            .to_string();
        let version = manifest
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("1.0.0")
            .to_string();
        let id = format!(
            "ext_{}",
            name.chars()
                .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
                .take(28)
                .collect::<String>()
        );
        let ext_root = self.handler_home().join("browser_extensions");
        let dst = ext_root.join(&id);
        if dst.exists() {
            let _ = fs::remove_dir_all(&dst);
        }
        copy_dir_recursive(&src, &dst)?;

        {
            let mut cfg = lock_or_recover(&self.hacker_browser.config);
            ensure_builtin_extensions_present(&mut cfg.extensions);
            cfg.extensions.retain(|e| e.id != id);
            cfg.extensions.push(BrowserExtensionRecord {
                id,
                name,
                description,
                version,
                builtin: false,
                removable: true,
                enabled: true,
                pinned: true,
                shortcut: String::new(),
                path: Some(dst.display().to_string()),
            });
            save_browser_config(&self.handler_home(), &cfg);
        }

        // Recreate webview if active so the new Chromium extension loads immediately
        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            let _ = wv.close();
            std::thread::sleep(Duration::from_millis(220));
        }
        *lock_or_recover(&self.hacker_browser.visible) = false;
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_remove_extension(
        &self,
        app: &AppHandle,
        id: &str,
    ) -> anyhow::Result<HackerBrowserStateDto> {
        let mut removed_path: Option<PathBuf> = None;
        {
            let mut cfg = lock_or_recover(&self.hacker_browser.config);
            if let Some(ext) = cfg.extensions.iter().find(|e| e.id == id) {
                if !ext.removable || ext.builtin {
                    anyhow::bail!("「{}」为 Handler 核心内置插件，不可删除", ext.name);
                }
                removed_path = ext.path.as_ref().map(PathBuf::from);
            }
            cfg.extensions.retain(|e| e.id != id);
            ensure_builtin_extensions_present(&mut cfg.extensions);
            save_browser_config(&self.handler_home(), &cfg);
        }
        if let Some(p) = removed_path {
            let _ = fs::remove_dir_all(p);
        }
        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            let _ = wv.close();
            std::thread::sleep(Duration::from_millis(220));
        }
        *lock_or_recover(&self.hacker_browser.visible) = false;
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_update_extension(
        &self,
        id: &str,
        enabled: Option<bool>,
        pinned: Option<bool>,
        shortcut: Option<String>,
    ) -> anyhow::Result<HackerBrowserStateDto> {
        {
            let mut cfg = lock_or_recover(&self.hacker_browser.config);
            ensure_builtin_extensions_present(&mut cfg.extensions);
            if let Some(ext) = cfg.extensions.iter_mut().find(|e| e.id == id) {
                if let Some(en) = enabled {
                    if !ext.builtin {
                        ext.enabled = en;
                    }
                }
                if let Some(pin) = pinned {
                    ext.pinned = pin;
                }
                if let Some(sc) = shortcut {
                    ext.shortcut = sc.trim().to_string();
                }
            }
            save_browser_config(&self.handler_home(), &cfg);
        }
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_devtools_eval(
        &self,
        app: &AppHandle,
        expression: &str,
    ) -> anyhow::Result<serde_json::Value> {
        let full_enabled = lock_or_recover(&self.hacker_browser.config).full_cdp_enabled;
        if !full_enabled {
            anyhow::bail!(
                "CDP_PERMISSION_REQUIRED: 控制台实时执行 JS 需要在「设置 → 集成 → 浏览器 → 开发者模式」中开启「启用完整 CDP 访问权限」"
            );
        }
        let wv = app
            .get_webview(HACKER_BROWSER_LABEL)
            .ok_or_else(|| anyhow::anyhow!("请先打开目标网页再使用控制台"))?;
        call_cdp_method(
            &wv,
            "Runtime.evaluate",
            &serde_json::json!({
                "expression": expression,
                "returnByValue": true,
                "awaitPromise": true,
                "generatePreview": true
            })
            .to_string(),
        )
    }

    pub fn hacker_browser_devtools_snapshot(
        &self,
        app: &AppHandle,
    ) -> anyhow::Result<serde_json::Value> {
        let wv = app
            .get_webview(HACKER_BROWSER_LABEL)
            .ok_or_else(|| anyhow::anyhow!("请先打开目标网页"))?;
        let script = r#"(() => {
            const resources = (performance.getEntriesByType ? performance.getEntriesByType('resource') : []).slice(-120).map(r => ({
                name: r.name,
                type: r.initiatorType || 'other',
                duration: Math.round(r.duration || 0),
                size: r.transferSize || r.encodedBodySize || 0,
                status: r.responseStatus || 0
            }));
            const mem = performance.memory ? {
                usedMB: +(performance.memory.usedJSHeapSize / 1048576).toFixed(1),
                totalMB: +(performance.memory.totalJSHeapSize / 1048576).toFixed(1),
                limitMB: +(performance.memory.jsHeapSizeLimit / 1048576).toFixed(0)
            } : null;
            const ls = {};
            try { for (let i = 0; i < Math.min(localStorage.length, 40); i++) { const k = localStorage.key(i); ls[k] = String(localStorage.getItem(k) || '').slice(0, 200); } } catch {}
            const ss = {};
            try { for (let i = 0; i < Math.min(sessionStorage.length, 40); i++) { const k = sessionStorage.key(i); ss[k] = String(sessionStorage.getItem(k) || '').slice(0, 200); } } catch {}
            const forms = Array.from(document.forms || []).slice(0, 20).map(f => ({
                action: f.action || '',
                method: (f.method || 'GET').toUpperCase(),
                inputs: Array.from(f.elements || []).slice(0, 12).map(el => el.name || el.id || el.type).filter(Boolean)
            }));
            const scripts = Array.from(document.scripts || []).map(s => s.src).filter(Boolean).slice(0, 30);
            const htmlPreview = document.documentElement ? document.documentElement.outerHTML.slice(0, 12000) : '';
            return {
                title: document.title || '',
                url: location.href,
                elementCount: document.querySelectorAll('*').length,
                cookieCount: document.cookie ? document.cookie.split(';').filter(Boolean).length : 0,
                resources,
                memory: mem,
                localStorage: ls,
                sessionStorage: ss,
                forms,
                scripts,
                htmlPreview
            };
        })()"#;
        let res = call_cdp_method(
            &wv,
            "Runtime.evaluate",
            &serde_json::json!({
                "expression": script,
                "returnByValue": true
            })
            .to_string(),
        )?;
        Ok(res
            .get("result")
            .and_then(|r| r.get("value"))
            .cloned()
            .unwrap_or(res))
    }
}
