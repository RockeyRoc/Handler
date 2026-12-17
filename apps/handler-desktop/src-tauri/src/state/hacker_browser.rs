use std::collections::VecDeque;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Position, Rect, Size, Url, WebviewBuilder, WebviewUrl};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

use super::{lock_or_recover, DesktopState};

pub const HACKER_BROWSER_LABEL: &str = "hacker-browser";
const DEFAULT_PROXY_PORT: u16 = 18089;
const MAX_PROXY_LOG: usize = 250;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HackerBrowserConfig {
    #[serde(default = "default_proxy_mode")]
    pub proxy_mode: String, // "builtin" | "burp" | "yakit" | "custom" | "direct"
    #[serde(default)]
    pub custom_proxy_url: String,
    #[serde(default)]
    pub upstream_proxy_url: String,
    #[serde(default = "default_last_url")]
    pub last_url: String,
}

fn default_proxy_mode() -> String {
    "builtin".to_string()
}

fn default_last_url() -> String {
    "https://www.bilibili.com/".to_string()
}

impl Default for HackerBrowserConfig {
    fn default() -> Self {
        Self {
            proxy_mode: default_proxy_mode(),
            custom_proxy_url: "http://127.0.0.1:8080".to_string(),
            upstream_proxy_url: String::new(),
            last_url: default_last_url(),
        }
    }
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
}

pub struct HackerBrowserRuntime {
    pub config: StdMutex<HackerBrowserConfig>,
    pub current_url: StdMutex<String>,
    pub visible: StdMutex<bool>,
    pub builtin_listen: StdMutex<Option<String>>,
    pub proxy_started: StdMutex<bool>,
    pub proxy_log: StdMutex<VecDeque<HackerProxyEntryDto>>,
    pub last_bounds: StdMutex<Option<(f64, f64, f64, f64)>>,
}

impl HackerBrowserRuntime {
    pub fn new(handler_home: &Path) -> Self {
        let cfg = load_browser_config(handler_home);
        let init_url = if cfg.last_url.trim().is_empty() {
            default_last_url()
        } else {
            cfg.last_url.clone()
        };
        Self {
            config: StdMutex::new(cfg),
            current_url: StdMutex::new(init_url),
            visible: StdMutex::new(false),
            builtin_listen: StdMutex::new(None),
            proxy_started: StdMutex::new(false),
            proxy_log: StdMutex::new(VecDeque::with_capacity(MAX_PROXY_LOG)),
            last_bounds: StdMutex::new(None),
        }
    }

    pub fn push_proxy_entry(&self, entry: HackerProxyEntryDto) {
        let mut q = lock_or_recover(&self.proxy_log);
        if q.len() >= MAX_PROXY_LOG {
            q.pop_front();
        }
        q.push_back(entry);
    }

    pub fn effective_proxy_url(&self) -> Option<String> {
        let cfg = lock_or_recover(&self.config).clone();
        match cfg.proxy_mode.as_str() {
            "direct" => None,
            "burp" => Some("http://127.0.0.1:8080".to_string()),
            "yakit" => Some("http://127.0.0.1:8083".to_string()),
            "custom" => {
                let u = normalize_proxy_url(&cfg.custom_proxy_url);
                if u.is_empty() {
                    lock_or_recover(&self.builtin_listen)
                        .as_ref()
                        .map(|addr| format!("http://{addr}"))
                } else {
                    Some(u)
                }
            }
            _ => lock_or_recover(&self.builtin_listen)
                .as_ref()
                .map(|addr| format!("http://{addr}")),
        }
    }
}

fn config_file_path(handler_home: &Path) -> PathBuf {
    handler_home.join("hacker_browser.json")
}

fn profile_dir_path(handler_home: &Path) -> PathBuf {
    handler_home.join("hacker_browser_profile")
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

fn normalize_url_input(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return default_last_url();
    }
    if t.starts_with("http://") || t.starts_with("https://") || t.starts_with("about:") {
        t.to_string()
    } else {
        format!("https://{t}")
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

/// Ensures the built-in persistent local HTTP/HTTPS forward proxy is running.
pub fn ensure_builtin_proxy_running(runtime: Arc<HackerBrowserRuntime>) {
    {
        let mut started = lock_or_recover(&runtime.proxy_started);
        if *started {
            return;
        }
        *started = true;
    }

    tauri::async_runtime::spawn(async move {
        let preferred: SocketAddr = ([127, 0, 0, 1], DEFAULT_PROXY_PORT).into();
        let listener = match TcpListener::bind(preferred).await {
            Ok(l) => l,
            Err(_) => match TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await {
                Ok(l) => l,
                Err(e) => {
                    tracing::warn!("Hacker Browser built-in proxy failed to bind: {e}");
                    *lock_or_recover(&runtime.proxy_started) = false;
                    return;
                }
            },
        };
        if let Ok(addr) = listener.local_addr() {
            *lock_or_recover(&runtime.builtin_listen) = Some(addr.to_string());
            tracing::info!("Hacker Browser persistent proxy listening on http://{addr}");
        }

        loop {
            let Ok((client, _peer)) = listener.accept().await else {
                continue;
            };
            let rt = Arc::clone(&runtime);
            tokio::spawn(async move {
                let _ = handle_proxy_connection(client, rt).await;
            });
        }
    });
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

    let upstream_raw = lock_or_recover(&runtime.config).upstream_proxy_url.clone();
    let upstream_host_port = parse_upstream_host_port(&upstream_raw);
    let forwarded_via = upstream_host_port
        .as_ref()
        .map(|u| format!("upstream:{u}"))
        .unwrap_or_else(|| "direct".to_string());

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
            .map(|c| c.chars().take(120).collect::<String>()),
        auth_preview: auth_hdr
            .as_ref()
            .map(|a| a.chars().take(80).collect::<String>()),
        forwarded_via,
    });

    if method.eq_ignore_ascii_case("CONNECT") {
        let dest = if target.contains(':') {
            target.clone()
        } else {
            format!("{target}:443")
        };

        let mut upstream = if let Some(up_addr) = upstream_host_port {
            let mut s = TcpStream::connect(&up_addr).await?;
            let mut forward_req = format!("CONNECT {dest} {version}\r\n");
            for h in &headers_raw {
                forward_req.push_str(h);
            }
            forward_req.push_str("\r\n");
            s.write_all(forward_req.as_bytes()).await?;
            let mut resp_buf = [0u8; 4096];
            let rn = s.read(&mut resp_buf).await?;
            let mut client = reader.into_inner();
            client.write_all(&resp_buf[..rn]).await?;
            let _ = tokio::io::copy_bidirectional(&mut client, &mut s).await;
            return Ok(());
        } else {
            TcpStream::connect(&dest).await?
        };

        let mut client = reader.into_inner();
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\nProxy-Agent: Handler-HackerBrowser/0.6.8\r\n\r\n")
            .await?;
        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
        return Ok(());
    }

    // Plain HTTP request forwarding
    if let Some(up_addr) = upstream_host_port {
        let mut upstream = TcpStream::connect(&up_addr).await?;
        upstream.write_all(req_line.as_bytes()).await?;
        for h in &headers_raw {
            upstream.write_all(h.as_bytes()).await?;
        }
        upstream.write_all(b"\r\n").await?;
        let buffered = reader.buffer().to_vec();
        if !buffered.is_empty() {
            upstream.write_all(&buffered).await?;
        }
        let mut client = reader.into_inner();
        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
        return Ok(());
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

    let mut upstream = TcpStream::connect((host.as_str(), port)).await?;
    let mut out = format!("{method} {path_and_query} {version}\r\n");
    for h in &headers_raw {
        let hl = h.to_ascii_lowercase();
        if hl.starts_with("proxy-connection:") {
            continue;
        }
        out.push_str(h);
    }
    out.push_str("\r\n");
    upstream.write_all(out.as_bytes()).await?;
    let buffered = reader.buffer().to_vec();
    if !buffered.is_empty() {
        upstream.write_all(&buffered).await?;
    }
    let mut client = reader.into_inner();
    let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
    Ok(())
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

impl DesktopState {
    pub fn start_hacker_browser_proxy(&self) {
        ensure_builtin_proxy_running(Arc::clone(&self.hacker_browser));
    }

    pub fn hacker_browser_state(&self) -> HackerBrowserStateDto {
        ensure_builtin_proxy_running(Arc::clone(&self.hacker_browser));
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
        HackerBrowserStateDto {
            active,
            visible,
            current_url,
            proxy_mode: cfg.proxy_mode,
            active_proxy_url,
            builtin_proxy_listen: builtin_listen.map(|a| format!("http://{a}")),
            custom_proxy_url: cfg.custom_proxy_url,
            upstream_proxy_url: cfg.upstream_proxy_url,
            profile_dir: profile_dir_path(&self.handler_home()).display().to_string(),
            proxy_log_count,
        }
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
        let parsed_url = Url::parse(&normalize_url_input(url_str))
            .unwrap_or_else(|_| Url::parse("https://www.bilibili.com/").unwrap());
        let profile = profile_dir_path(&self.handler_home());
        let _ = fs::create_dir_all(&profile);

        let rt_nav = Arc::clone(&self.hacker_browser);
        let app_nav = app.clone();
        let home_nav = self.handler_home();
        let mut builder = WebviewBuilder::new(
            HACKER_BROWSER_LABEL,
            WebviewUrl::External(parsed_url.clone()),
        )
        .data_directory(profile)
        .on_navigation(move |nav_url| {
            let s = nav_url.as_str().to_string();
            if s.starts_with("http://") || s.starts_with("https://") {
                *lock_or_recover(&rt_nav.current_url) = s.clone();
                {
                    let mut cfg = lock_or_recover(&rt_nav.config);
                    cfg.last_url = s.clone();
                    save_browser_config(&home_nav, &cfg);
                }
                let _ = app_nav.emit(
                    "handler://hacker-browser-navigated",
                    serde_json::json!({ "url": s }),
                );
            }
            true
        });

        if let Some(proxy_str) = self.hacker_browser.effective_proxy_url() {
            if let Ok(proxy_url) = Url::parse(&proxy_str) {
                builder = builder.proxy_url(proxy_url);
            }
        }

        let pos = Position::Logical(LogicalPosition::new(x.max(0.0), y.max(0.0)));
        let sz = Size::Logical(LogicalSize::new(width.max(120.0), height.max(120.0)));
        let webview = window.add_child(builder, pos, sz)?;
        if !visible {
            let _ = webview.hide();
        }
        *lock_or_recover(&self.hacker_browser.current_url) = parsed_url.to_string();
        *lock_or_recover(&self.hacker_browser.visible) = visible;
        *lock_or_recover(&self.hacker_browser.last_bounds) = Some((x, y, width, height));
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
        ensure_builtin_proxy_running(Arc::clone(&self.hacker_browser));
        *lock_or_recover(&self.hacker_browser.last_bounds) = Some((x, y, width, height));

        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            if let Some(ref u) = url {
                let norm = normalize_url_input(u);
                let cur = lock_or_recover(&self.hacker_browser.current_url).clone();
                if norm != cur {
                    if let Ok(parsed) = Url::parse(&norm) {
                        let _ = wv.navigate(parsed);
                        *lock_or_recover(&self.hacker_browser.current_url) = norm.clone();
                        let mut cfg = lock_or_recover(&self.hacker_browser.config);
                        cfg.last_url = norm;
                        save_browser_config(&self.handler_home(), &cfg);
                    }
                }
            }
            if visible && width >= 40.0 && height >= 40.0 {
                let bounds = Rect {
                    position: Position::Logical(LogicalPosition::new(x.max(0.0), y.max(0.0))),
                    size: Size::Logical(LogicalSize::new(width.max(40.0), height.max(40.0))),
                };
                let _ = wv.set_bounds(bounds);
                let _ = wv.show();
                *lock_or_recover(&self.hacker_browser.visible) = true;
            } else {
                let _ = wv.hide();
                *lock_or_recover(&self.hacker_browser.visible) = false;
            }
        } else if visible && width >= 40.0 && height >= 40.0 {
            let target = url.unwrap_or_else(|| lock_or_recover(&self.hacker_browser.current_url).clone());
            self.spawn_child_webview(app, &target, x, y, width, height, true)?;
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
        let norm = normalize_url_input(url);
        let parsed = Url::parse(&norm).map_err(|e| anyhow::anyhow!("URL 格式无效 ({norm}): {e}"))?;
        *lock_or_recover(&self.hacker_browser.current_url) = norm.clone();
        {
            let mut cfg = lock_or_recover(&self.hacker_browser.config);
            cfg.last_url = norm.clone();
            save_browser_config(&self.handler_home(), &cfg);
        }
        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            wv.navigate(parsed)?;
        } else if let Some((x, y, w, h)) = *lock_or_recover(&self.hacker_browser.last_bounds) {
            let vis = *lock_or_recover(&self.hacker_browser.visible);
            self.spawn_child_webview(app, &norm, x, y, w, h, vis)?;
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
        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            match action {
                "back" => {
                    let _ = wv.eval("window.history.back();");
                }
                "forward" => {
                    let _ = wv.eval("window.history.forward();");
                }
                "reload" => {
                    let _ = wv.reload();
                }
                "devtools" => {
                    wv.open_devtools();
                }
                "clear_data" => {
                    let _ = wv.clear_all_browsing_data();
                }
                other => anyhow::bail!("未知浏览器动作: {other}"),
            }
        }
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_set_proxy(
        &self,
        app: &AppHandle,
        proxy_mode: &str,
        custom_proxy_url: Option<String>,
        upstream_proxy_url: Option<String>,
    ) -> anyhow::Result<HackerBrowserStateDto> {
        ensure_builtin_proxy_running(Arc::clone(&self.hacker_browser));
        {
            let mut cfg = lock_or_recover(&self.hacker_browser.config);
            cfg.proxy_mode = match proxy_mode.trim().to_ascii_lowercase().as_str() {
                "direct" => "direct".to_string(),
                "burp" => "burp".to_string(),
                "yakit" => "yakit".to_string(),
                "custom" => "custom".to_string(),
                _ => "builtin".to_string(),
            };
            if let Some(c) = custom_proxy_url {
                cfg.custom_proxy_url = c.trim().to_string();
            }
            if let Some(u) = upstream_proxy_url {
                cfg.upstream_proxy_url = u.trim().to_string();
            }
            save_browser_config(&self.handler_home(), &cfg);
        }

        // Recreate child WebView to bind the updated proxy_url while preserving the SAME persistent profile & cookies!
        let cur_url = lock_or_recover(&self.hacker_browser.current_url).clone();
        let was_visible = *lock_or_recover(&self.hacker_browser.visible);
        let bounds = *lock_or_recover(&self.hacker_browser.last_bounds);
        if let Some(wv) = app.get_webview(HACKER_BROWSER_LABEL) {
            let _ = wv.close();
        }
        if let Some((x, y, w, h)) = bounds {
            if was_visible && w >= 40.0 && h >= 40.0 {
                self.spawn_child_webview(app, &cur_url, x, y, w, h, true)?;
            }
        }
        Ok(self.hacker_browser_state())
    }

    pub fn hacker_browser_get_cookies(
        &self,
        app: &AppHandle,
        url_override: Option<String>,
    ) -> anyhow::Result<HackerBrowserCookiesResultDto> {
        let target_url = url_override
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| lock_or_recover(&self.hacker_browser.current_url).clone());
        let norm = normalize_url_input(&target_url);
        let parsed = Url::parse(&norm).ok();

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

        // Deduplicate by (domain, name) preserving latest value
        let mut seen = std::collections::HashSet::new();
        list.retain(|c| seen.insert((c.domain.clone(), c.name.clone())));

        let http_only_count = list.iter().filter(|c| c.http_only).count();
        let cookie_header = list
            .iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>()
            .join("; ");

        Ok(HackerBrowserCookiesResultDto {
            url: norm,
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
}
