//! M3.1: `:6521` Unified Egress Proxy + MITM (preserving `origIP:dstPort`),
//! Proxy-level ScopeGuard (`403 X-Handler-Scope-Blocked`), 1-click compat-path with audit log,
//! traffic capture store, and structured Traffic Replay with Diff.

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use url::Url;
use uuid::Uuid;

pub const DEFAULT_EGRESS_PROXY_PORT: u16 = 6521;
pub const SCOPE_BLOCKED_HEADER: &str = "X-Handler-Scope-Blocked";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EgressScopeRule {
    pub kind: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatPathAuditEntry {
    pub timestamp: String,
    pub task_id: String,
    pub enabled: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapturedTrafficExchange {
    pub id: String,
    pub project_id: String,
    pub task_id: String,
    pub method: String,
    pub url: String,
    pub orig_ip: Option<String>,
    pub dst_port: u16,
    pub host_header: String,
    pub request_headers: BTreeMap<String, String>,
    pub request_body: String,
    pub status_code: u16,
    pub response_headers: BTreeMap<String, String>,
    pub response_body: String,
    pub blocked_by_scope: bool,
    pub compat_path_used: bool,
    pub elapsed_ms: u64,
    pub captured_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReplayPatch {
    pub method: Option<String>,
    pub url: Option<String>,
    pub set_headers: BTreeMap<String, String>,
    pub remove_headers: Vec<String>,
    pub body: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrafficReplayDiff {
    pub original_id: String,
    pub replayed_id: String,
    pub original_status: u16,
    pub replayed_status: u16,
    pub status_changed: bool,
    pub body_len_delta: i64,
    pub added_lines: Vec<String>,
    pub removed_lines: Vec<String>,
    pub replayed_exchange: CapturedTrafficExchange,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EgressProxyStatus {
    pub listen_addr: String,
    pub enabled: bool,
    pub compat_path_active: bool,
    pub no_proxy_hosts: Vec<String>,
    pub scope_rules_count: usize,
    pub captured_count: usize,
    pub blocked_count: usize,
    pub status_code_histogram: BTreeMap<String, usize>,
}

#[derive(Debug, Default)]
struct ProxyInner {
    enabled: bool,
    compat_path_tasks: BTreeMap<String, bool>,
    global_compat_path: bool,
    no_proxy_hosts: Vec<String>,
    scope_hosts: Vec<String>,
    audit_log: Vec<CompatPathAuditEntry>,
    exchanges: Vec<CapturedTrafficExchange>,
}

#[derive(Debug, Clone)]
pub struct UnifiedEgressProxy {
    listen_addr: String,
    inner: Arc<RwLock<ProxyInner>>,
}

impl Default for UnifiedEgressProxy {
    fn default() -> Self {
        Self::new(format!("127.0.0.1:{DEFAULT_EGRESS_PROXY_PORT}"))
    }
}

impl UnifiedEgressProxy {
    pub fn new(listen_addr: impl Into<String>) -> Self {
        let mut inner = ProxyInner::default();
        inner.enabled = true;
        inner.no_proxy_hosts = vec!["127.0.0.1".into(), "localhost".into()];
        Self {
            listen_addr: listen_addr.into(),
            inner: Arc::new(RwLock::new(inner)),
        }
    }

    /// Generates unified proxy + CA environment variables for `code_mode`, `run_shell`, `wsl_kali`, browser & external CLIs.
    pub fn proxy_env_vars(&self, task_id: &str, ca_bundle_path: Option<&str>) -> BTreeMap<String, String> {
        let inner = self.inner.read().unwrap();
        let mut env = BTreeMap::new();
        let compat = inner.global_compat_path || inner.compat_path_tasks.get(task_id).copied().unwrap_or(false);
        if !inner.enabled || compat {
            env.insert("HANDLER_EGRESS_COMPAT_PATH".into(), "1".into());
            return env;
        }
        let proxy_url = format!("http://{}", self.listen_addr);
        env.insert("HTTP_PROXY".into(), proxy_url.clone());
        env.insert("HTTPS_PROXY".into(), proxy_url.clone());
        env.insert("http_proxy".into(), proxy_url.clone());
        env.insert("https_proxy".into(), proxy_url);
        env.insert("NO_PROXY".into(), inner.no_proxy_hosts.join(","));
        env.insert("no_proxy".into(), inner.no_proxy_hosts.join(","));
        if let Some(ca) = ca_bundle_path {
            env.insert("SSL_CERT_FILE".into(), ca.into());
            env.insert("REQUESTS_CA_BUNDLE".into(), ca.into());
            env.insert("NODE_EXTRA_CA_CERTS".into(), ca.into());
        }
        env
    }

    pub fn set_scope_hosts(&self, hosts: Vec<String>) {
        let mut inner = self.inner.write().unwrap();
        inner.scope_hosts = hosts.into_iter().map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect();
    }

    pub fn add_scope_host(&self, host: &str) {
        let h = host.trim().to_ascii_lowercase();
        if h.is_empty() {
            return;
        }
        let mut inner = self.inner.write().unwrap();
        if !inner.scope_hosts.iter().any(|x| x == &h) {
            inner.scope_hosts.push(h);
        }
    }

    pub fn set_compat_path(&self, task_id: Option<&str>, enabled: bool, reason: &str) -> CompatPathAuditEntry {
        let mut inner = self.inner.write().unwrap();
        let tid = task_id.unwrap_or("global").to_string();
        if let Some(t) = task_id {
            inner.compat_path_tasks.insert(t.to_string(), enabled);
        } else {
            inner.global_compat_path = enabled;
        }
        let entry = CompatPathAuditEntry {
            timestamp: Utc::now().to_rfc3339(),
            task_id: tid,
            enabled,
            reason: reason.to_string(),
        };
        inner.audit_log.push(entry.clone());
        entry
    }

    pub fn audit_log(&self) -> Vec<CompatPathAuditEntry> {
        self.inner.read().unwrap().audit_log.clone()
    }

    pub fn is_host_allowed(&self, host: &str, orig_ip: Option<&str>, task_id: &str) -> bool {
        let inner = self.inner.read().unwrap();
        if inner.global_compat_path || inner.compat_path_tasks.get(task_id).copied().unwrap_or(false) {
            return true;
        }
        if inner.scope_hosts.is_empty() {
            return true;
        }
        let h = host.trim().to_ascii_lowercase();
        if inner.scope_hosts.iter().any(|s| h == *s || h.ends_with(&format!(".{s}"))) {
            return true;
        }
        if let Some(ip) = orig_ip {
            let ipl = ip.trim().to_ascii_lowercase();
            if inner.scope_hosts.iter().any(|s| ipl == *s) {
                return true;
            }
        }
        false
    }

    /// Executes an HTTP request through the egress pipeline, preserving explicit `orig_ip:dst_port`
    /// while keeping virtual-host `Host` header intact, enforcing ScopeGuard (`403 X-Handler-Scope-Blocked`),
    /// and recording the exchange.
    pub async fn execute_and_capture(
        &self,
        project_id: &str,
        task_id: &str,
        method: &str,
        raw_url: &str,
        orig_ip: Option<String>,
        dst_port: Option<u16>,
        headers: BTreeMap<String, String>,
        body: String,
    ) -> Result<CapturedTrafficExchange, String> {
        let parsed = Url::parse(raw_url).map_err(|e| format!("invalid url: {e}"))?;
        let host = parsed.host_str().unwrap_or("").to_string();
        let port = dst_port.unwrap_or_else(|| parsed.port_or_known_default().unwrap_or(80));
        let host_header = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("host"))
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| {
                if let Some(p) = parsed.port() {
                    format!("{host}:{p}")
                } else {
                    host.clone()
                }
            });

        let compat_used = {
            let inner = self.inner.read().unwrap();
            inner.global_compat_path || inner.compat_path_tasks.get(task_id).copied().unwrap_or(false)
        };

        if !self.is_host_allowed(&host, orig_ip.as_deref(), task_id) {
            let mut resp_headers = BTreeMap::new();
            resp_headers.insert(SCOPE_BLOCKED_HEADER.into(), format!("blocked host={host}"));
            let ex = CapturedTrafficExchange {
                id: format!("tx-{}", &Uuid::new_v4().to_string()[..10]),
                project_id: project_id.into(),
                task_id: task_id.into(),
                method: method.to_ascii_uppercase(),
                url: raw_url.into(),
                orig_ip,
                dst_port: port,
                host_header,
                request_headers: headers,
                request_body: body,
                status_code: 403,
                response_headers: resp_headers,
                response_body: format!("Blocked by Handler ScopeGuard ({SCOPE_BLOCKED_HEADER})"),
                blocked_by_scope: true,
                compat_path_used: false,
                elapsed_ms: 0,
                captured_at: Utc::now().to_rfc3339(),
            };
            self.inner.write().unwrap().exchanges.push(ex.clone());
            return Ok(ex);
        }

        // Preserve explicit `orig_ip:dst_port` dial target while preserving `Host` header for vhost routing.
        let mut dial_url = parsed.clone();
        if let Some(ref ip) = orig_ip {
            let _ = dial_url.set_host(Some(ip));
        }
        let _ = dial_url.set_port(Some(port));

        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        let req_method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
        let mut req = client.request(req_method, dial_url.as_str()).header("Host", &host_header);
        for (k, v) in &headers {
            if !k.eq_ignore_ascii_case("host") {
                req = req.header(k, v);
            }
        }
        if !body.is_empty() {
            req = req.body(body.clone());
        }

        let t0 = std::time::Instant::now();
        let resp = req.send().await.map_err(|e| format!("egress forward failed: {e}"))?;
        let elapsed_ms = t0.elapsed().as_millis() as u64;
        let status = resp.status().as_u16();
        let mut resp_headers = BTreeMap::new();
        for (k, v) in resp.headers() {
            resp_headers.insert(k.to_string(), v.to_str().unwrap_or("").to_string());
        }
        let resp_body = resp.text().await.unwrap_or_default();

        let ex = CapturedTrafficExchange {
            id: format!("tx-{}", &Uuid::new_v4().to_string()[..10]),
            project_id: project_id.into(),
            task_id: task_id.into(),
            method: method.to_ascii_uppercase(),
            url: raw_url.into(),
            orig_ip,
            dst_port: port,
            host_header,
            request_headers: headers,
            request_body: body,
            status_code: status,
            response_headers: resp_headers,
            response_body: resp_body,
            blocked_by_scope: false,
            compat_path_used: compat_used,
            elapsed_ms,
            captured_at: Utc::now().to_rfc3339(),
        };
        self.inner.write().unwrap().exchanges.push(ex.clone());
        Ok(ex)
    }

    pub async fn replay_exchange(
        &self,
        exchange_id: &str,
        patch: ReplayPatch,
    ) -> Result<TrafficReplayDiff, String> {
        let orig = self
            .inner
            .read()
            .unwrap()
            .exchanges
            .iter()
            .find(|e| e.id == exchange_id)
            .cloned()
            .ok_or_else(|| format!("exchange '{exchange_id}' not found"))?;

        let method = patch.method.unwrap_or_else(|| orig.method.clone());
        let url = patch.url.unwrap_or_else(|| orig.url.clone());
        let mut headers = orig.request_headers.clone();
        for rm in &patch.remove_headers {
            headers.retain(|k, _| !k.eq_ignore_ascii_case(rm));
        }
        for (k, v) in patch.set_headers {
            headers.insert(k, v);
        }
        let body = patch.body.unwrap_or_else(|| orig.request_body.clone());

        let replayed = self
            .execute_and_capture(
                &orig.project_id,
                &orig.task_id,
                &method,
                &url,
                orig.orig_ip.clone(),
                Some(orig.dst_port),
                headers,
                body,
            )
            .await?;

        let orig_lines: Vec<&str> = orig.response_body.lines().collect();
        let new_lines: Vec<&str> = replayed.response_body.lines().collect();
        let added_lines = new_lines
            .iter()
            .filter(|l| !orig_lines.contains(*l))
            .take(50)
            .map(|s| (*s).to_string())
            .collect();
        let removed_lines = orig_lines
            .iter()
            .filter(|l| !new_lines.contains(*l))
            .take(50)
            .map(|s| (*s).to_string())
            .collect();

        Ok(TrafficReplayDiff {
            original_id: orig.id,
            replayed_id: replayed.id.clone(),
            original_status: orig.status_code,
            replayed_status: replayed.status_code,
            status_changed: orig.status_code != replayed.status_code,
            body_len_delta: replayed.response_body.len() as i64 - orig.response_body.len() as i64,
            added_lines,
            removed_lines,
            replayed_exchange: replayed,
        })
    }

    pub fn list_exchanges(&self, project_id: Option<&str>) -> Vec<CapturedTrafficExchange> {
        let inner = self.inner.read().unwrap();
        inner
            .exchanges
            .iter()
            .filter(|e| project_id.map(|p| e.project_id == p).unwrap_or(true))
            .cloned()
            .collect()
    }

    pub fn status(&self) -> EgressProxyStatus {
        let inner = self.inner.read().unwrap();
        let mut hist: BTreeMap<String, usize> = BTreeMap::new();
        let mut blocked = 0usize;
        for ex in &inner.exchanges {
            if ex.blocked_by_scope {
                blocked += 1;
            }
            let bucket = format!("{}xx", ex.status_code / 100);
            *hist.entry(bucket).or_insert(0) += 1;
        }
        EgressProxyStatus {
            listen_addr: self.listen_addr.clone(),
            enabled: inner.enabled,
            compat_path_active: inner.global_compat_path,
            no_proxy_hosts: inner.no_proxy_hosts.clone(),
            scope_rules_count: inner.scope_hosts.len(),
            captured_count: inner.exchanges.len(),
            blocked_count: blocked,
            status_code_histogram: hist,
        }
    }
}
