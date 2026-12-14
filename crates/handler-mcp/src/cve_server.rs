use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use handler_store::GraphStore;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::builtin::{text_err, text_ok, BuiltinMcpServer};
use crate::error::{McpError, McpResult};
use crate::kb_server::KnowledgeBaseEngine;
use crate::protocol::{McpCallResult, McpToolInfo};

const CVE_CACHE_TTL_SECS: i64 = 24 * 3600;
const CVE_LATEST_CACHE_TTL_SECS: i64 = 15 * 60;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CveCredentialsConfig {
    pub enabled: bool,
    pub nvd_api_key: Option<String>,
    pub github_token: Option<String>,
}

/// Built-in Rust zero-dependency CVE Intelligence MCP server (`cve:*`).
/// Integrates NVD v2, FIRST EPSS, CISA KEV, OSV.dev, ExploitDB/Nuclei signals,
/// offline CVSS v3.1/v4.0 parser, offline CWE→MITRE ATT&CK mapping, and KB writeback.
pub struct CveMcpServer {
    http: Client,
    db_path: PathBuf,
    kb_engine: Option<Arc<KnowledgeBaseEngine>>,
    creds: Arc<Mutex<CveCredentialsConfig>>,
}

impl CveMcpServer {
    pub fn new(
        db_path: PathBuf,
        kb_engine: Option<Arc<KnowledgeBaseEngine>>,
        creds: CveCredentialsConfig,
    ) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(12))
            .user_agent(format!("Handler-CVE-MCP/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            http,
            db_path,
            kb_engine,
            creds: Arc::new(Mutex::new(creds)),
        }
    }

    pub fn update_credentials(&self, creds: CveCredentialsConfig) {
        let mut g = self.creds.lock().unwrap_or_else(|e| e.into_inner());
        *g = creds;
    }

    fn get_creds(&self) -> CveCredentialsConfig {
        self.creds.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn open_store(&self) -> McpResult<GraphStore> {
        GraphStore::open(&self.db_path)
            .map_err(|e| McpError::Config(format!("打开 CVE 缓存库失败: {e}")))
    }

    fn cache_get(&self, key: &str, allow_stale: bool) -> Option<(Value, bool)> {
        let store = self.open_store().ok()?;
        let (raw, stale) = store.get_cve_cache(key, allow_stale).ok()??;
        let parsed = serde_json::from_str(&raw).ok()?;
        Some((parsed, stale))
    }

    fn cache_put(&self, key: &str, value: &Value) {
        self.cache_put_with_ttl(key, value, CVE_CACHE_TTL_SECS);
    }

    fn cache_put_with_ttl(&self, key: &str, value: &Value, ttl_secs: i64) {
        if let Ok(store) = self.open_store() {
            if let Ok(raw) = serde_json::to_string(value) {
                let _ = store.put_cve_cache(key, &raw, ttl_secs);
            }
        }
    }

    /// Source 1: Official CVEProject `cvelistV5` / CVE Services API (Day-0 CNA records, faster than NVD).
    async fn fetch_cvelist_v5(&self, cve_id: &str) -> Value {
        let Ok(norm_id) = normalize_cve_id(cve_id) else {
            return json!({ "found": false, "source": "cvelistV5" });
        };
        let cache_key = format!("cvelistv5:{norm_id}");
        if let Some((cached, false)) = self.cache_get(&cache_key, false) {
            return cached;
        }
        let url = format!("https://cveawg.mitre.org/api/cve/{norm_id}");
        if let Ok(resp) = self.http.get(&url).send().await {
            if resp.status().is_success() {
                if let Ok(body) = resp.json::<Value>().await {
                    let cna = body.pointer("/containers/cna");
                    let desc = cna
                        .and_then(|c| c.get("descriptions"))
                        .and_then(Value::as_array)
                        .and_then(|a| {
                            a.iter()
                                .find(|d| d.get("lang").and_then(Value::as_str).is_some_and(|l| l.starts_with("en")))
                                .or_else(|| a.first())
                        })
                        .and_then(|d| d.get("value"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let published = body
                        .pointer("/cveMetadata/datePublished")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let state = body
                        .pointer("/cveMetadata/state")
                        .and_then(Value::as_str)
                        .unwrap_or("PUBLISHED")
                        .to_string();
                    let mut affected_versions = Vec::new();
                    if let Some(aff) = cna.and_then(|c| c.get("affected")).and_then(Value::as_array) {
                        for item in aff.iter().take(6) {
                            let prod = item.get("product").and_then(Value::as_str).unwrap_or("");
                            if let Some(vers) = item.get("versions").and_then(Value::as_array) {
                                for v in vers.iter().take(4) {
                                    let ver = v.get("version").and_then(Value::as_str).unwrap_or("");
                                    let lt = v.get("lessThan").and_then(Value::as_str).unwrap_or("");
                                    let lte = v.get("lessThanOrEqual").and_then(Value::as_str).unwrap_or("");
                                    let range = if !lt.is_empty() {
                                        format!("{prod} < {lt}")
                                    } else if !lte.is_empty() {
                                        format!("{prod} <= {lte}")
                                    } else if !ver.is_empty() {
                                        format!("{prod} {ver}")
                                    } else {
                                        String::new()
                                    };
                                    if !range.trim().is_empty() {
                                        affected_versions.push(range.trim().to_string());
                                    }
                                }
                            }
                        }
                    }
                    let out = json!({
                        "found": true,
                        "source": "cvelistV5",
                        "cve_id": norm_id,
                        "state": state,
                        "published_date": published,
                        "description": desc,
                        "affected_versions": affected_versions,
                    });
                    self.cache_put(&cache_key, &out);
                    return out;
                }
            }
        }
        if let Some((stale, _)) = self.cache_get(&cache_key, true) {
            return stale;
        }
        json!({ "found": false, "source": "cvelistV5", "cve_id": norm_id })
    }

    /// Source 2: OSV.dev product/version query (Maven/Spring, npm, PyPI, Go, crates.io).
    async fn fetch_osv_for_product(&self, product: &str, version: Option<&str>) -> Vec<Value> {
        let low = product.trim().to_ascii_lowercase();
        let (pkg_name, ecosystem) = if low.contains("spring-boot") || low.contains("spring boot") {
            ("org.springframework.boot:spring-boot", "Maven")
        } else if low.contains("spring") {
            ("org.springframework:spring-core", "Maven")
        } else if low.contains("log4j") {
            ("org.apache.logging.log4j:log4j-core", "Maven")
        } else if low.contains("fastjson") {
            ("com.alibaba:fastjson", "Maven")
        } else if low.contains("django") {
            ("django", "PyPI")
        } else if low.contains("flask") {
            ("flask", "PyPI")
        } else if low.contains("fastapi") {
            ("fastapi", "PyPI")
        } else if low.contains("next") {
            ("next", "npm")
        } else if low.contains("express") {
            ("express", "npm")
        } else {
            (product.trim(), "")
        };
        if pkg_name.is_empty() || ecosystem.is_empty() {
            return Vec::new();
        }
        let mut payload = json!({
            "package": {
                "name": pkg_name,
                "ecosystem": ecosystem,
            }
        });
        if let Some(v) = version.map(str::trim).filter(|s| !s.is_empty()) {
            payload["version"] = Value::String(v.to_string());
        }
        let Ok(resp) = self.http.post("https://api.osv.dev/v1/query").json(&payload).send().await else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        let Ok(val) = resp.json::<Value>().await else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(vulns) = val.get("vulns").and_then(Value::as_array) {
            for v in vulns.iter().take(12) {
                let id = v.get("id").and_then(Value::as_str).unwrap_or("");
                let cve_alias = v
                    .get("aliases")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.iter().filter_map(Value::as_str).find(|s| s.starts_with("CVE-")))
                    .unwrap_or(id);
                let published = v.get("published").and_then(Value::as_str).unwrap_or("");
                let summary = v
                    .get("summary")
                    .or_else(|| v.get("details"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let mut affected = Vec::new();
                if let Some(affs) = v.get("affected").and_then(Value::as_array) {
                    for a in affs.iter().take(3) {
                        if let Some(ranges) = a.get("ranges").and_then(Value::as_array) {
                            for r in ranges.iter().take(2) {
                                if let Some(ev) = r.get("events").and_then(Value::as_array) {
                                    let mut intro = "";
                                    let mut fixed = "";
                                    for e in ev {
                                        if let Some(i) = e.get("introduced").and_then(Value::as_str) {
                                            intro = i;
                                        }
                                        if let Some(f) = e.get("fixed").and_then(Value::as_str) {
                                            fixed = f;
                                        }
                                    }
                                    if !fixed.is_empty() {
                                        affected.push(format!("{pkg_name} >= {intro}, < {fixed}"));
                                    }
                                }
                            }
                        }
                    }
                }
                out.push(json!({
                    "cve_id": cve_alias,
                    "osv_id": id,
                    "published_date": published,
                    "sources": ["osv"],
                    "affected_versions": affected,
                    "summary": summary.chars().take(240).collect::<String>(),
                }));
            }
        }
        out
    }

    /// Source 3: GitHub Advisory Database (GHSA REST API).
    async fn fetch_ghsa_for_product(&self, product: &str, version: Option<&str>, limit: usize) -> Vec<Value> {
        let creds = self.get_creds();
        let affects = match version.map(str::trim).filter(|s| !s.is_empty()) {
            Some(v) => format!("{}@{v}", product.trim()),
            None => product.trim().to_string(),
        };
        let url = format!(
            "https://api.github.com/advisories?affects={}&per_page={}",
            urlencoding_simple(&affects),
            limit.clamp(1, 15)
        );
        let mut req = self.http.get(&url).header("Accept", "application/vnd.github+json");
        if let Some(tok) = creds.github_token.as_deref().filter(|t| !t.trim().is_empty()) {
            req = req.bearer_auth(tok.trim());
        }
        let Ok(resp) = req.send().await else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        let Ok(arr) = resp.json::<Vec<Value>>().await else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for item in arr.into_iter().take(limit) {
            let cve_id = item
                .get("cve_id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .or_else(|| item.get("ghsa_id").and_then(Value::as_str))
                .unwrap_or("");
            if cve_id.is_empty() {
                continue;
            }
            let published = item.get("published_at").and_then(Value::as_str).unwrap_or("");
            let summary = item.get("summary").and_then(Value::as_str).unwrap_or("");
            let severity = item.get("severity").and_then(Value::as_str).unwrap_or("UNKNOWN");
            let mut affected = Vec::new();
            if let Some(vulns) = item.get("vulnerabilities").and_then(Value::as_array) {
                for v in vulns.iter().take(3) {
                    if let Some(r) = v.get("vulnerable_version_range").and_then(Value::as_str) {
                        affected.push(r.to_string());
                    }
                }
            }
            out.push(json!({
                "cve_id": cve_id,
                "ghsa_id": item.get("ghsa_id").and_then(Value::as_str).unwrap_or(""),
                "published_date": published,
                "severity": severity,
                "sources": ["ghsa"],
                "affected_versions": affected,
                "summary": summary.chars().take(240).collect::<String>(),
                "url": item.get("html_url").and_then(Value::as_str).unwrap_or(""),
            }));
        }
        out
    }

    /// v0.6.6 §4.2: 5-source real-time vulnerability federation (`cvelistV5` + OSV + GHSA + KEV/EPSS + NVD 2.0)
    /// with 15-minute short TTL (bypassed when `force_refresh = true`).
    pub async fn cve_search_latest(
        &self,
        product: &str,
        version: Option<&str>,
        days: u64,
        force_refresh: bool,
    ) -> McpResult<Value> {
        let prod = product.trim();
        if prod.is_empty() {
            return Err(McpError::Config("product 不能为空".to_string()));
        }
        let ver_opt = version.map(str::trim).filter(|s| !s.is_empty());
        let window_days = days.clamp(1, 3650);
        let cache_key = format!(
            "latest:{}:{}:{}",
            prod.to_ascii_lowercase(),
            ver_opt.unwrap_or("any").to_ascii_lowercase(),
            window_days
        );
        if !force_refresh {
            if let Some((cached, false)) = self.cache_get(&cache_key, false) {
                return Ok(cached);
            }
        }

        let kw = match ver_opt {
            Some(v) => format!("{prod} {v}"),
            None => prod.to_string(),
        };
        let (osv_items, ghsa_items, nvd_res) = tokio::join!(
            self.fetch_osv_for_product(prod, ver_opt),
            self.fetch_ghsa_for_product(prod, ver_opt, 10),
            self.cve_search(&kw, None, 10),
        );

        let mut merged: std::collections::BTreeMap<String, Value> = std::collections::BTreeMap::new();
        let mut merge_entry = |id: &str,
                               published: &str,
                               source: &str,
                               summary: &str,
                               affected: Vec<String>,
                               severity: &str| {
            let key = id.trim().to_ascii_uppercase();
            if key.is_empty() {
                return;
            }
            if let Some(existing) = merged.get_mut(&key) {
                if let Some(srcs) = existing.get_mut("sources").and_then(Value::as_array_mut) {
                    if !srcs.iter().any(|s| s.as_str() == Some(source)) {
                        srcs.push(Value::String(source.to_string()));
                    }
                }
                if existing
                    .get("published_date")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .is_empty()
                    && !published.is_empty()
                {
                    existing["published_date"] = Value::String(published.to_string());
                }
                if let Some(affs) = existing.get_mut("affected_versions").and_then(Value::as_array_mut) {
                    for a in affected {
                        if !affs.iter().any(|x| x.as_str() == Some(a.as_str())) {
                            affs.push(Value::String(a));
                        }
                    }
                }
            } else {
                merged.insert(
                    key.clone(),
                    json!({
                        "cve_id": key,
                        "published_date": published,
                        "sources": [source],
                        "kev_exploited": false,
                        "epss_score": 0.0,
                        "affected_versions": affected,
                        "severity": severity,
                        "summary": summary,
                    }),
                );
            }
        };

        for item in osv_items {
            let id = item.get("cve_id").and_then(Value::as_str).unwrap_or("");
            let pub_d = item.get("published_date").and_then(Value::as_str).unwrap_or("");
            let sum = item.get("summary").and_then(Value::as_str).unwrap_or("");
            let aff: Vec<String> = item
                .get("affected_versions")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
                .unwrap_or_default();
            merge_entry(id, pub_d, "osv", sum, aff, "UNKNOWN");
        }
        for item in ghsa_items {
            let id = item.get("cve_id").and_then(Value::as_str).unwrap_or("");
            let pub_d = item.get("published_date").and_then(Value::as_str).unwrap_or("");
            let sum = item.get("summary").and_then(Value::as_str).unwrap_or("");
            let sev = item.get("severity").and_then(Value::as_str).unwrap_or("UNKNOWN");
            let aff: Vec<String> = item
                .get("affected_versions")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
                .unwrap_or_default();
            merge_entry(id, pub_d, "ghsa", sum, aff, sev);
        }
        if let Ok(nvd_val) = nvd_res {
            if let Some(items) = nvd_val.get("items").and_then(Value::as_array) {
                for item in items {
                    let id = item.get("cve_id").and_then(Value::as_str).unwrap_or("");
                    let pub_d = item.get("published").and_then(Value::as_str).unwrap_or("");
                    let sum = item.get("description").and_then(Value::as_str).unwrap_or("");
                    let sev = item.get("severity").and_then(Value::as_str).unwrap_or("UNKNOWN");
                    merge_entry(id, pub_d, "nvd", sum, Vec::new(), sev);
                }
            }
        }

        // Enrich top 5 CVE-* entries with KEV + EPSS + cvelistV5 metadata
        let mut items: Vec<Value> = merged.into_values().collect();
        items.sort_by(|a, b| {
            let da = a.get("published_date").and_then(Value::as_str).unwrap_or("");
            let db = b.get("published_date").and_then(Value::as_str).unwrap_or("");
            db.cmp(da)
        });
        for item in items.iter_mut().take(5) {
            let cid = item
                .get("cve_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if cid.starts_with("CVE-") {
                let (kev, epss, v5) = tokio::join!(
                    self.check_cisa_kev(&cid),
                    self.fetch_epss(&cid),
                    self.fetch_cvelist_v5(&cid),
                );
                if kev.get("in_kev").and_then(Value::as_bool).unwrap_or(false) {
                    item["kev_exploited"] = Value::Bool(true);
                    if let Some(srcs) = item.get_mut("sources").and_then(Value::as_array_mut) {
                        if !srcs.iter().any(|s| s.as_str() == Some("cisa_kev")) {
                            srcs.push(Value::String("cisa_kev".to_string()));
                        }
                    }
                }
                if let Some(score) = epss.get("epss").and_then(Value::as_f64) {
                    item["epss_score"] = json!(score);
                }
                if v5.get("found").and_then(Value::as_bool).unwrap_or(false) {
                    if let Some(srcs) = item.get_mut("sources").and_then(Value::as_array_mut) {
                        if !srcs.iter().any(|s| s.as_str() == Some("cvelistV5")) {
                            srcs.push(Value::String("cvelistV5".to_string()));
                        }
                    }
                    if item.get("published_date").and_then(Value::as_str).unwrap_or("").is_empty() {
                        if let Some(pd) = v5.get("published_date").and_then(Value::as_str) {
                            item["published_date"] = Value::String(pd.to_string());
                        }
                    }
                    if let Some(v5_aff) = v5.get("affected_versions").and_then(Value::as_array) {
                        if let Some(affs) = item.get_mut("affected_versions").and_then(Value::as_array_mut) {
                            for a in v5_aff {
                                if let Some(s) = a.as_str() {
                                    if !affs.iter().any(|x| x.as_str() == Some(s)) {
                                        affs.push(Value::String(s.to_string()));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let out = json!({
            "product": prod,
            "version": ver_opt,
            "days": window_days,
            "cache_ttl_secs": CVE_LATEST_CACHE_TTL_SECS,
            "federated_sources": ["cvelistV5", "osv", "ghsa", "cisa_kev", "first_epss", "nvd"],
            "count": items.len(),
            "items": items,
            "queried_at": Utc::now().to_rfc3339(),
        });
        self.cache_put_with_ttl(&cache_key, &out, CVE_LATEST_CACHE_TTL_SECS);
        Ok(out)
    }

    async fn fetch_nvd_cve(&self, cve_id: &str) -> McpResult<Value> {
        let norm_id = normalize_cve_id(cve_id)?;
        let cache_key = format!("nvd:{norm_id}");
        if let Some((cached, false)) = self.cache_get(&cache_key, false) {
            return Ok(cached);
        }

        let creds = self.get_creds();
        let url = format!("https://services.nvd.nist.gov/rest/json/cves/2.0?cveId={norm_id}");
        let mut req = self.http.get(&url);
        if let Some(key) = creds.nvd_api_key.as_deref().filter(|k| !k.trim().is_empty()) {
            req = req.header("apiKey", key.trim());
        }

        match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                let body: Value = resp.json().await.map_err(McpError::Http)?;
                let parsed = summarize_nvd_response(&norm_id, &body);
                self.cache_put(&cache_key, &parsed);
                Ok(parsed)
            }
            Ok(resp) => {
                if let Some((stale, _)) = self.cache_get(&cache_key, true) {
                    return Ok(annotate_offline_fallback(stale, &format!("NVD HTTP {}", resp.status())));
                }
                Ok(json!({
                    "cve_id": norm_id,
                    "offline_fallback": true,
                    "error": format!("NVD 返回状态码 {}（未命中本地缓存）", resp.status()),
                }))
            }
            Err(err) => {
                if let Some((stale, _)) = self.cache_get(&cache_key, true) {
                    return Ok(annotate_offline_fallback(stale, &err.to_string()));
                }
                Ok(json!({
                    "cve_id": norm_id,
                    "offline_fallback": true,
                    "error": format!("离线/网络不可达，且本地缓存无 {norm_id}: {err}"),
                }))
            }
        }
    }

    async fn fetch_epss(&self, cve_id: &str) -> Value {
        let cache_key = format!("epss:{cve_id}");
        if let Some((cached, false)) = self.cache_get(&cache_key, false) {
            return cached;
        }
        let url = format!("https://api.first.org/data/v1/epss?cve={cve_id}");
        if let Ok(resp) = self.http.get(&url).send().await {
            if resp.status().is_success() {
                if let Ok(body) = resp.json::<Value>().await {
                    if let Some(first) = body.get("data").and_then(Value::as_array).and_then(|a| a.first()) {
                        let score = first
                            .get("epss")
                            .and_then(Value::as_str)
                            .and_then(|s| s.parse::<f64>().ok())
                            .unwrap_or(0.0);
                        let percentile = first
                            .get("percentile")
                            .and_then(Value::as_str)
                            .and_then(|s| s.parse::<f64>().ok())
                            .unwrap_or(0.0);
                        let val = json!({
                            "epss": score,
                            "percentile": percentile,
                            "date": first.get("date").and_then(Value::as_str).unwrap_or(""),
                        });
                        self.cache_put(&cache_key, &val);
                        return val;
                    }
                }
            }
        }
        if let Some((stale, _)) = self.cache_get(&cache_key, true) {
            return stale;
        }
        json!({ "epss": 0.0, "percentile": 0.0, "unavailable": true })
    }

    async fn check_cisa_kev(&self, cve_id: &str) -> Value {
        let catalog_key = "cisa:kev_catalog";
        let catalog = if let Some((cached, false)) = self.cache_get(catalog_key, false) {
            Some(cached)
        } else if let Ok(resp) = self
            .http
            .get("https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json")
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<Value>().await {
                    self.cache_put(catalog_key, &val);
                    Some(val)
                } else {
                    None
                }
            } else {
                self.cache_get(catalog_key, true).map(|(v, _)| v)
            }
        } else {
            self.cache_get(catalog_key, true).map(|(v, _)| v)
        };

        if let Some(cat) = catalog {
            if let Some(vulns) = cat.get("vulnerabilities").and_then(Value::as_array) {
                if let Some(hit) = vulns.iter().find(|v| {
                    v.get("cveID")
                        .and_then(Value::as_str)
                        .is_some_and(|id| id.eq_ignore_ascii_case(cve_id))
                }) {
                    return json!({
                        "in_kev": true,
                        "date_added": hit.get("dateAdded").and_then(Value::as_str).unwrap_or(""),
                        "due_date": hit.get("dueDate").and_then(Value::as_str).unwrap_or(""),
                        "known_ransomware": hit.get("knownRansomwareCampaignUse").and_then(Value::as_str).unwrap_or("Unknown"),
                        "required_action": hit.get("requiredAction").and_then(Value::as_str).unwrap_or(""),
                    });
                }
            }
        }
        json!({ "in_kev": false })
    }

    async fn check_public_exploits(&self, cve_id: &str) -> Value {
        let cache_key = format!("poc:{cve_id}");
        if let Some((cached, false)) = self.cache_get(&cache_key, false) {
            return cached;
        }
        let creds = self.get_creds();
        let q = format!("https://api.github.com/search/repositories?q={cve_id}+poc+OR+{cve_id}+exploit&sort=stars&per_page=5");
        let mut req = self.http.get(&q).header("Accept", "application/vnd.github+json");
        if let Some(tok) = creds.github_token.as_deref().filter(|t| !t.trim().is_empty()) {
            req = req.bearer_auth(tok.trim());
        }
        let mut repos = Vec::new();
        if let Ok(resp) = req.send().await {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<Value>().await {
                    if let Some(items) = val.get("items").and_then(Value::as_array) {
                        for item in items.iter().take(5) {
                            repos.push(json!({
                                "full_name": item.get("full_name").and_then(Value::as_str).unwrap_or(""),
                                "url": item.get("html_url").and_then(Value::as_str).unwrap_or(""),
                                "stars": item.get("stargazers_count").and_then(Value::as_u64).unwrap_or(0),
                                "description": item.get("description").and_then(Value::as_str).unwrap_or(""),
                            }));
                        }
                    }
                }
            }
        }
        let result = json!({
            "has_public_exploit": !repos.is_empty(),
            "nuclei_search_hint": format!("nuclei -id {}", cve_id.to_ascii_lowercase()),
            "msf_search_hint": format!("msfconsole -q -x \"search {cve_id}; exit\""),
            "github_pocs": repos,
        });
        self.cache_put(&cache_key, &result);
        result
    }

    async fn cve_search(&self, keyword: &str, severity: Option<&str>, limit: usize) -> McpResult<Value> {
        let kw = keyword.trim();
        if kw.is_empty() {
            return Err(McpError::Config("keyword 不能为空".to_string()));
        }
        let lim = limit.clamp(1, 25);
        let cache_key = format!(
            "search:{}:{}:{}",
            kw.to_ascii_lowercase(),
            severity.unwrap_or("all"),
            lim
        );
        if let Some((cached, false)) = self.cache_get(&cache_key, false) {
            return Ok(cached);
        }

        let mut url = format!(
            "https://services.nvd.nist.gov/rest/json/cves/2.0?keywordSearch={}&resultsPerPage={lim}",
            urlencoding_simple(kw)
        );
        if let Some(sev) = severity.filter(|s| !s.trim().is_empty()) {
            url.push_str(&format!("&cvssV3Severity={}", sev.trim().to_ascii_uppercase()));
        }
        let creds = self.get_creds();
        let mut req = self.http.get(&url);
        if let Some(key) = creds.nvd_api_key.as_deref().filter(|k| !k.trim().is_empty()) {
            req = req.header("apiKey", key.trim());
        }

        match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                let body: Value = resp.json().await.map_err(McpError::Http)?;
                let mut results = Vec::new();
                if let Some(vulns) = body.get("vulnerabilities").and_then(Value::as_array) {
                    for v in vulns.iter().take(lim) {
                        if let Some(cve) = v.get("cve") {
                            let id = cve.get("id").and_then(Value::as_str).unwrap_or("");
                            results.push(summarize_nvd_cve_obj(id, cve));
                        }
                    }
                }
                let out = json!({
                    "keyword": kw,
                    "total_results": body.get("totalResults").and_then(Value::as_u64).unwrap_or(results.len() as u64),
                    "items": results,
                });
                self.cache_put(&cache_key, &out);
                Ok(out)
            }
            Ok(resp) => {
                if let Some((stale, _)) = self.cache_get(&cache_key, true) {
                    return Ok(annotate_offline_fallback(stale, &format!("NVD HTTP {}", resp.status())));
                }
                Ok(json!({
                    "keyword": kw,
                    "offline_fallback": true,
                    "items": [],
                    "error": format!("NVD 搜索返回 {}", resp.status()),
                }))
            }
            Err(err) => {
                if let Some((stale, _)) = self.cache_get(&cache_key, true) {
                    return Ok(annotate_offline_fallback(stale, &err.to_string()));
                }
                Ok(json!({
                    "keyword": kw,
                    "offline_fallback": true,
                    "items": [],
                    "error": format!("离线/网络不可达: {err}"),
                }))
            }
        }
    }

    async fn cve_enrich(&self, cve_id: &str) -> McpResult<Value> {
        let norm_id = normalize_cve_id(cve_id)?;
        let (nvd, cvelist_v5, epss, kev, exploits) = tokio::join!(
            self.fetch_nvd_cve(&norm_id),
            self.fetch_cvelist_v5(&norm_id),
            self.fetch_epss(&norm_id),
            self.check_cisa_kev(&norm_id),
            self.check_public_exploits(&norm_id),
        );
        let nvd_val = nvd?;
        let cvss = nvd_val
            .get("cvss_score")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let epss_score = epss.get("epss").and_then(Value::as_f64).unwrap_or(0.0);
        let in_kev = kev.get("in_kev").and_then(Value::as_bool).unwrap_or(false);
        let has_exp = exploits
            .get("has_public_exploit")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let priority_score = compute_priority_score(cvss, epss_score, in_kev, has_exp);

        let cwes: Vec<String> = nvd_val
            .get("cwes")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let attack_techniques = map_cwes_to_attack(&cwes);
        let mut sources = Vec::new();
        if nvd_val.get("found").and_then(Value::as_bool).unwrap_or(false) {
            sources.push("nvd");
        }
        if cvelist_v5.get("found").and_then(Value::as_bool).unwrap_or(false) {
            sources.push("cvelistV5");
        }
        if in_kev {
            sources.push("cisa_kev");
        }
        if epss_score > 0.0 {
            sources.push("first_epss");
        }
        let published_date = cvelist_v5
            .get("published_date")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| nvd_val.get("published").and_then(Value::as_str))
            .unwrap_or("");
        let affected_versions = cvelist_v5
            .get("affected_versions")
            .cloned()
            .unwrap_or_else(|| json!([]));

        Ok(json!({
            "cve_id": norm_id,
            "published_date": published_date,
            "sources": sources,
            "kev_exploited": in_kev,
            "epss_score": epss_score,
            "affected_versions": affected_versions,
            "cvelist_v5": cvelist_v5,
            "nvd": nvd_val,
            "epss": epss,
            "cisa_kev": kev,
            "exploits": exploits,
            "priority_score": priority_score,
            "mitre_attack": attack_techniques,
        }))
    }

    async fn osv_batch(&self, packages: &[Value]) -> McpResult<Value> {
        let queries: Vec<Value> = packages
            .iter()
            .filter_map(|p| {
                let name = p.get("name").and_then(Value::as_str)?.trim();
                let ecosystem = p.get("ecosystem").and_then(Value::as_str).unwrap_or("PyPI").trim();
                let version = p.get("version").and_then(Value::as_str).map(str::trim);
                let mut q = json!({
                    "package": {
                        "name": name,
                        "ecosystem": ecosystem,
                    }
                });
                if let Some(v) = version.filter(|s| !s.is_empty()) {
                    q["version"] = Value::String(v.to_string());
                }
                Some(q)
            })
            .collect();
        if queries.is_empty() {
            return Err(McpError::Config("packages 数组不能为空".to_string()));
        }

        let payload = json!({ "queries": queries });
        match self
            .http
            .post("https://api.osv.dev/v1/querybatch")
            .json(&payload)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                let val: Value = resp.json().await.map_err(McpError::Http)?;
                Ok(val)
            }
            Ok(resp) => Ok(json!({
                "offline_fallback": true,
                "error": format!("OSV API 返回 {}", resp.status()),
                "results": []
            })),
            Err(err) => Ok(json!({
                "offline_fallback": true,
                "error": format!("OSV 离线不可达: {err}"),
                "results": []
            })),
        }
    }

    async fn cve_trending(&self, limit: usize) -> McpResult<Value> {
        let lim = limit.clamp(1, 30);
        let catalog_key = "cisa:kev_catalog";
        let _ = self.check_cisa_kev("CVE-2021-44228").await;
        if let Some((cat, stale)) = self.cache_get(catalog_key, true) {
            let mut items: Vec<Value> = cat
                .get("vulnerabilities")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            items.sort_by(|a, b| {
                let da = a.get("dateAdded").and_then(Value::as_str).unwrap_or("");
                let db = b.get("dateAdded").and_then(Value::as_str).unwrap_or("");
                db.cmp(da)
            });
            items.truncate(lim);
            return Ok(json!({
                "source": "CISA KEV",
                "stale_cache": stale,
                "count": items.len(),
                "items": items,
            }));
        }
        Ok(json!({
            "source": "CISA KEV",
            "offline_fallback": true,
            "items": [],
            "error": "离线状态下无本地 KEV 缓存"
        }))
    }
}

pub fn normalize_cve_id(raw: &str) -> McpResult<String> {
    let up = raw.trim().to_ascii_uppercase();
    let re = regex::Regex::new(r"^CVE-\d{4}-\d{4,}$").unwrap();
    if !re.is_match(&up) {
        return Err(McpError::Config(format!(
            "非法 CVE 编号格式 `{raw}`，应类似 CVE-2024-3094"
        )));
    }
    Ok(up)
}

pub fn compute_priority_score(cvss: f64, epss: f64, in_kev: bool, has_exploit: bool) -> f64 {
    let base = cvss.clamp(0.0, 10.0) * (0.25 + epss.clamp(0.0, 1.0));
    let kev_mult = if in_kev { 2.0 } else { 1.0 };
    let exp_mult = if has_exploit { 1.5 } else { 1.0 };
    ((base * kev_mult * exp_mult) * 100.0).round() / 100.0
}

/// Offline CVSS v3.1 / v4.0 vector parser and base-score estimator (works 100% air-gapped).
pub fn parse_cvss_vector(vector: &str) -> McpResult<Value> {
    let v = vector.trim();
    if v.starts_with("CVSS:3.1/") || v.starts_with("CVSS:3.0/") {
        let mut metrics = serde_json::Map::new();
        for part in v.split('/').skip(1) {
            if let Some((k, val)) = part.split_once(':') {
                metrics.insert(k.to_string(), Value::String(val.to_string()));
            }
        }
        let get = |k: &str| metrics.get(k).and_then(Value::as_str).unwrap_or("");
        let av = match get("AV") {
            "N" => 0.85,
            "A" => 0.62,
            "L" => 0.55,
            "P" => 0.20,
            _ => return Err(McpError::Config("CVSS v3 缺少或非法 AV 维度".to_string())),
        };
        let ac = match get("AC") {
            "L" => 0.77,
            "H" => 0.44,
            _ => 0.77,
        };
        let scope_changed = get("S") == "C";
        let pr = match (get("PR"), scope_changed) {
            ("N", _) => 0.85,
            ("L", false) => 0.62,
            ("L", true) => 0.68,
            ("H", false) => 0.27,
            ("H", true) => 0.50,
            _ => 0.85,
        };
        let ui = match get("UI") {
            "N" => 0.85,
            "R" => 0.62,
            _ => 0.85,
        };
        let c = match get("C") {
            "H" => 0.56,
            "L" => 0.22,
            _ => 0.0,
        };
        let i = match get("I") {
            "H" => 0.56,
            "L" => 0.22,
            _ => 0.0,
        };
        let a = match get("A") {
            "H" => 0.56,
            "L" => 0.22,
            _ => 0.0,
        };

        let iss = 1.0 - (1.0 - c) * (1.0 - i) * (1.0 - a);
        let impact = if scope_changed {
            7.52 * (iss - 0.029) - 3.25 * (iss - 0.02_f64).powf(15.0)
        } else {
            6.42 * iss
        };
        let exploitability = 8.22 * av * ac * pr * ui;
        let raw_score = if impact <= 0.0 {
            0.0
        } else if scope_changed {
            (1.08 * (impact + exploitability)).min(10.0)
        } else {
            (impact + exploitability).min(10.0)
        };
        // CVSS 3.1 Roundup to 1 decimal place
        let base_score = (raw_score * 10.0).ceil() / 10.0;
        let severity = match base_score {
            s if s >= 9.0 => "CRITICAL",
            s if s >= 7.0 => "HIGH",
            s if s >= 4.0 => "MEDIUM",
            s if s > 0.0 => "LOW",
            _ => "NONE",
        };
        return Ok(json!({
            "version": if v.starts_with("CVSS:3.1/") { "3.1" } else { "3.0" },
            "vector": v,
            "base_score": base_score,
            "severity": severity,
            "metrics": metrics,
        }));
    }

    if v.starts_with("CVSS:4.0/") {
        let mut metrics = serde_json::Map::new();
        for part in v.split('/').skip(1) {
            if let Some((k, val)) = part.split_once(':') {
                metrics.insert(k.to_string(), Value::String(val.to_string()));
            }
        }
        let get = |k: &str| metrics.get(k).and_then(Value::as_str).unwrap_or("");
        let mut score: f64 = 0.0;
        if get("VC") == "H" || get("VI") == "H" || get("VA") == "H" {
            score += 5.5;
        } else if get("VC") == "L" || get("VI") == "L" || get("VA") == "L" {
            score += 3.0;
        }
        if get("SC") == "H" || get("SI") == "H" || get("SA") == "H" {
            score += 1.5;
        }
        if get("AV") == "N" {
            score += 1.8;
        } else if get("AV") == "A" {
            score += 1.2;
        } else if get("AV") == "L" {
            score += 0.8;
        }
        if get("AC") == "L" && get("AT") == "N" {
            score += 0.7;
        }
        if get("PR") == "N" {
            score += 0.5;
        }
        if get("UI") == "N" {
            score += 0.3;
        }
        let base_score = ((score.min(10.0)) * 10.0).round() / 10.0;
        let severity = match base_score {
            s if s >= 9.0 => "CRITICAL",
            s if s >= 7.0 => "HIGH",
            s if s >= 4.0 => "MEDIUM",
            s if s > 0.0 => "LOW",
            _ => "NONE",
        };
        return Ok(json!({
            "version": "4.0",
            "vector": v,
            "base_score": base_score,
            "severity": severity,
            "metrics": metrics,
            "note": "Offline CVSS 4.0 base estimator"
        }));
    }

    Err(McpError::Config(format!(
        "无法解析 CVSS 向量 `{v}`，需以 CVSS:3.1/ 或 CVSS:4.0/ 开头"
    )))
}

/// Offline CWE → MITRE ATT&CK technique lookup table.
pub fn map_cwes_to_attack(cwes: &[String]) -> Vec<Value> {
    let mut out = Vec::new();
    for raw in cwes {
        let up = raw.trim().to_ascii_uppercase();
        let entry = match up.as_str() {
            "CWE-89" => Some(("T1190", "Exploit Public-Facing Application (SQL Injection)", "Initial Access")),
            "CWE-78" | "CWE-77" => Some(("T1059", "Command and Scripting Interpreter (OS Command Injection)", "Execution")),
            "CWE-79" => Some(("T1189", "Drive-by Compromise / Session Hijacking (XSS)", "Initial Access")),
            "CWE-918" => Some(("T1190", "Exploit Public-Facing Application (SSRF / Metadata Pivot)", "Initial Access")),
            "CWE-502" => Some(("T1059", "Deserialization of Untrusted Data -> Code Execution", "Execution")),
            "CWE-22" | "CWE-23" => Some(("T1005", "Data from Local System (Path Traversal / LFI)", "Collection")),
            "CWE-287" | "CWE-306" => Some(("T1078", "Valid Accounts / Authentication Bypass", "Initial Access")),
            "CWE-269" | "CWE-250" => Some(("T1068", "Exploitation for Privilege Escalation", "Privilege Escalation")),
            "CWE-119" | "CWE-120" | "CWE-787" | "CWE-416" | "CWE-122" => Some(("T1203", "Exploitation for Client/Binary Execution (Memory Corruption)", "Execution")),
            "CWE-611" => Some(("T1190", "Exploit Public-Facing Application (XXE File Read/SSRF)", "Initial Access")),
            "CWE-94" | "CWE-95" | "CWE-1336" => Some(("T1059", "Code / Template Injection (SSTI / Eval)", "Execution")),
            "CWE-434" => Some(("T1505.003", "Server Software Component: Web Shell (Unrestricted Upload)", "Persistence")),
            "CWE-200" | "CWE-522" => Some(("T1552", "Unsecured Credentials / Information Exposure", "Credential Access")),
            "CWE-639" | "CWE-862" | "CWE-863" => Some(("T1190", "Broken Access Control / IDOR Authorization Bypass", "Initial Access")),
            _ => None,
        };
        if let Some((tid, name, tactic)) = entry {
            out.push(json!({
                "cwe": up,
                "technique_id": tid,
                "technique_name": name,
                "tactic": tactic,
            }));
        }
    }
    out
}

fn summarize_nvd_response(cve_id: &str, body: &Value) -> Value {
    if let Some(cve) = body
        .get("vulnerabilities")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|v| v.get("cve"))
    {
        summarize_nvd_cve_obj(cve_id, cve)
    } else {
        json!({
            "cve_id": cve_id,
            "found": false,
            "summary": "NVD 未检索到该 CVE 记录",
        })
    }
}

fn summarize_nvd_cve_obj(cve_id: &str, cve: &Value) -> Value {
    let description = cve
        .get("descriptions")
        .and_then(Value::as_array)
        .and_then(|arr| {
            arr.iter()
                .find(|d| d.get("lang").and_then(Value::as_str) == Some("en"))
                .or_else(|| arr.first())
        })
        .and_then(|d| d.get("value"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let metrics = cve.get("metrics");
    let cvss_v31 = metrics
        .and_then(|m| m.get("cvssMetricV31"))
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|m| m.get("cvssData"));
    let cvss_v30 = metrics
        .and_then(|m| m.get("cvssMetricV30"))
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|m| m.get("cvssData"));
    let cvss_data = cvss_v31.or(cvss_v30);

    let cvss_score = cvss_data
        .and_then(|d| d.get("baseScore"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let severity = cvss_data
        .and_then(|d| d.get("baseSeverity"))
        .and_then(Value::as_str)
        .unwrap_or("UNKNOWN")
        .to_string();
    let vector = cvss_data
        .and_then(|d| d.get("vectorString"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mut cwes = Vec::new();
    if let Some(weaknesses) = cve.get("weaknesses").and_then(Value::as_array) {
        for w in weaknesses {
            if let Some(descs) = w.get("description").and_then(Value::as_array) {
                for d in descs {
                    if let Some(val) = d.get("value").and_then(Value::as_str) {
                        if val.starts_with("CWE-") && !cwes.contains(&val.to_string()) {
                            cwes.push(val.to_string());
                        }
                    }
                }
            }
        }
    }

    let refs: Vec<String> = cve
        .get("references")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|r| r.get("url").and_then(Value::as_str))
                .take(8)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();

    json!({
        "cve_id": cve_id,
        "found": true,
        "published": cve.get("published").and_then(Value::as_str).unwrap_or(""),
        "last_modified": cve.get("lastModified").and_then(Value::as_str).unwrap_or(""),
        "cvss_score": cvss_score,
        "severity": severity,
        "cvss_vector": vector,
        "cwes": cwes,
        "description": description,
        "references": refs,
    })
}

fn annotate_offline_fallback(mut val: Value, reason: &str) -> Value {
    if let Some(obj) = val.as_object_mut() {
        obj.insert("stale_cache".to_string(), Value::Bool(true));
        obj.insert("fallback_reason".to_string(), Value::String(reason.to_string()));
    }
    val
}

fn urlencoding_simple(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

#[async_trait]
impl BuiltinMcpServer for CveMcpServer {
    fn name(&self) -> &'static str {
        "cve"
    }

    fn list_tools(&self) -> Vec<McpToolInfo> {
        vec![
            McpToolInfo {
                name: "cve_lookup".to_string(),
                description: "查询单个 CVE 的 NVD 详情、CVSS 向量、CWE 与参考链接（带 24h 本地缓存与离线降级）".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "cve_id": { "type": "string", "description": "如 CVE-2024-3094" }
                    },
                    "required": ["cve_id"]
                }),
            },
            McpToolInfo {
                name: "cve_search_latest".to_string(),
                description: "五源实时联邦检索最新公开 CVE/PoC（cvelistV5 + OSV + GHSA + KEV/EPSS + NVD 2.0，15 分钟短缓存，强制标注 published_date/sources/kev_exploited/epss_score/affected_versions）".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "product": { "type": "string", "description": "组件/产品名，如 Spring Boot, Nginx, Ollama" },
                        "version": { "type": "string", "description": "可选精确版本号，如 2.7.18" },
                        "days": { "type": "integer", "default": 90 },
                        "force_refresh": { "type": "boolean", "default": false }
                    },
                    "required": ["product"]
                }),
            },
            McpToolInfo {
                name: "cve_search".to_string(),
                description: "按产品名/组件版本/关键字搜索 CVE 列表，支持按严重级别过滤".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "keyword": { "type": "string" },
                        "severity": { "type": "string", "enum": ["LOW", "MEDIUM", "HIGH", "CRITICAL"] },
                        "limit": { "type": "integer", "default": 10 }
                    },
                    "required": ["keyword"]
                }),
            },
            McpToolInfo {
                name: "cve_enrich".to_string(),
                description: "一键富化情报：并发聚合 NVD + FIRST EPSS + CISA KEV + 公开 PoC/Nuclei/MSF 线索 + ATT&CK 映射".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "cve_id": { "type": "string" }
                    },
                    "required": ["cve_id"]
                }),
            },
            McpToolInfo {
                name: "cve_prioritize".to_string(),
                description: "对一组 CVE 按 CVSS × EPSS × KEV(2x) × Exploit(1.5x) 加权排序，用于渗透/众测优先打点".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "cve_ids": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["cve_ids"]
                }),
            },
            McpToolInfo {
                name: "osv_batch".to_string(),
                description: "批量核查软件依赖包漏洞 (OSV.dev: PyPI/npm/Maven/Go/crates.io)".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "packages": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "name": { "type": "string" },
                                    "ecosystem": { "type": "string" },
                                    "version": { "type": "string" }
                                },
                                "required": ["name"]
                            }
                        }
                    },
                    "required": ["packages"]
                }),
            },
            McpToolInfo {
                name: "cve_trending".to_string(),
                description: "拉取近期活跃在野利用漏洞趋势 (CISA KEV 最新增量)".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "default": 10 }
                    }
                }),
            },
            McpToolInfo {
                name: "cvss_parse".to_string(),
                description: "纯离线解析 CVSS v3.1 / v4.0 向量字符串并计算基础评分与定级".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "vector": { "type": "string", "description": "如 CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H" }
                    },
                    "required": ["vector"]
                }),
            },
            McpToolInfo {
                name: "cve_to_attack".to_string(),
                description: "纯离线将 CWE 编号映射到 MITRE ATT&CK 战术与技术 ID".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "cwes": { "type": "array", "items": { "type": "string" } }
                    },
                    "required": ["cwes"]
                }),
            },
            McpToolInfo {
                name: "cve_save_to_kb".to_string(),
                description: "将富化后的 CVE 情报与复现笔记一键写入本地知识库并刷新 FTS5 索引".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "cve_id": { "type": "string" },
                        "category": { "type": "string", "default": "01-Web" },
                        "notes": { "type": "string" }
                    },
                    "required": ["cve_id"]
                }),
            },
        ]
    }

    async fn call_tool(&self, tool_name: &str, arguments: Value) -> McpResult<McpCallResult> {
        let res = match tool_name {
            "cve_lookup" => {
                let id = arguments.get("cve_id").and_then(Value::as_str).unwrap_or("");
                self.fetch_nvd_cve(id).await
            }
            "cve_search_latest" => {
                let prod = arguments
                    .get("product")
                    .or_else(|| arguments.get("keyword"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let ver = arguments.get("version").and_then(Value::as_str);
                let days = arguments.get("days").and_then(Value::as_u64).unwrap_or(90);
                let force = arguments
                    .get("force_refresh")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.cve_search_latest(prod, ver, days, force).await
            }
            "cve_search" => {
                let kw = arguments.get("keyword").and_then(Value::as_str).unwrap_or("");
                let sev = arguments.get("severity").and_then(Value::as_str);
                let lim = arguments.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize;
                self.cve_search(kw, sev, lim).await
            }
            "cve_enrich" => {
                let id = arguments.get("cve_id").and_then(Value::as_str).unwrap_or("");
                self.cve_enrich(id).await
            }
            "cve_prioritize" => {
                let ids: Vec<String> = arguments
                    .get("cve_ids")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(ToString::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                let mut enriched = Vec::new();
                for id in ids.iter().take(15) {
                    if let Ok(item) = self.cve_enrich(id).await {
                        enriched.push(item);
                    }
                }
                enriched.sort_by(|a, b| {
                    let sa = a.get("priority_score").and_then(Value::as_f64).unwrap_or(0.0);
                    let sb = b.get("priority_score").and_then(Value::as_f64).unwrap_or(0.0);
                    sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
                });
                Ok(json!({
                    "formula": "CVSS * (0.25 + EPSS) * KEV(2x) * Exploit(1.5x)",
                    "ranked": enriched,
                }))
            }
            "osv_batch" => {
                let pkgs = arguments
                    .get("packages")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                self.osv_batch(&pkgs).await
            }
            "cve_trending" => {
                let lim = arguments.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize;
                self.cve_trending(lim).await
            }
            "cvss_parse" => {
                let vector = arguments.get("vector").and_then(Value::as_str).unwrap_or("");
                parse_cvss_vector(vector)
            }
            "cve_to_attack" => {
                let cwes: Vec<String> = arguments
                    .get("cwes")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(ToString::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(json!({
                    "cwes": cwes,
                    "mappings": map_cwes_to_attack(&cwes),
                }))
            }
            "cve_save_to_kb" => {
                let id = arguments.get("cve_id").and_then(Value::as_str).unwrap_or("");
                let category = arguments
                    .get("category")
                    .and_then(Value::as_str)
                    .unwrap_or("01-Web");
                let notes = arguments
                    .get("notes")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let Some(kb) = self.kb_engine.as_ref() else {
                    return Ok(text_err("本地知识库引擎未挂载，无法写入 CVE 情报".to_string()));
                };
                let enriched = self.cve_enrich(id).await?;
                let norm_id = normalize_cve_id(id)?;
                let desc = enriched
                    .pointer("/nvd/description")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let cvss = enriched
                    .pointer("/nvd/cvss_score")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let epss = enriched
                    .pointer("/epss/epss")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let in_kev = enriched
                    .pointer("/cisa_kev/in_kev")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let md = format!(
                    "# {norm_id} 漏洞情报归档\n\n- **CVSS**: {cvss}\n- **EPSS**: {:.4}\n- **CISA KEV**: {}\n- **归档时间**: {}\n\n## 漏洞概述\n\n{}\n\n## 复现与验证笔记\n\n{}\n",
                    epss,
                    if in_kev { "是（已知在野利用）" } else { "否" },
                    Utc::now().to_rfc3339(),
                    desc,
                    if notes.trim().is_empty() { "（待补充实测验证证据）" } else { notes }
                );
                let tags = vec!["cve".to_string(), norm_id.to_ascii_lowercase()];
                let summary = kb.create(category, &norm_id, &tags, &md, Some("cve"))?;
                Ok(json!({
                    "saved": true,
                    "kb_entry": summary,
                }))
            }
            other => return Err(McpError::ToolNotFound(format!("cve:{other}"))),
        };

        match res {
            Ok(val) => Ok(text_ok(val)),
            Err(err) => Ok(text_err(err.to_string())),
        }
    }
}
