//! Fast (`<2ms`) Service Version Fingerprint Matcher & Cached Advisory Hint Hook (v0.7.1).
//!
//! Scans shell/HTTP observation output for explicit software version banners (e.g. `OFBiz 18.12`,
//! `Apache/2.4.49`, `nginx/1.18.0`, `Jenkins 2.441`), queries an advisory provider with a
//! 15-minute in-memory TTL cache, and formats `<= 3` concise hint lines to append to tool output.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Default TTL (15 minutes) for cached product+version advisory hints.
pub const CVE_HINT_CACHE_TTL_SECS: u64 = 15 * 60;

/// Maximum number of hint lines injected per tool observation.
pub const MAX_HINT_LINES: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DetectedServiceVersion {
    pub product: String,
    pub version: String,
}

impl DetectedServiceVersion {
    pub fn canonical_key(&self) -> String {
        format!(
            "{}:{}",
            self.product.to_ascii_lowercase(),
            self.version.to_ascii_lowercase()
        )
    }

    pub fn display_label(&self) -> String {
        format!("{} {}", self.product, self.version)
    }
}

#[derive(Debug, Clone)]
struct CacheEntry {
    lines: Vec<String>,
    inserted_at: Instant,
}

/// Deterministic `<2ms` banner matcher + 15-minute TTL advisory cache.
pub struct CveAutoHintHook {
    ttl: Duration,
    cache: Mutex<HashMap<String, CacheEntry>>,
}

impl Default for CveAutoHintHook {
    fn default() -> Self {
        Self::new(Duration::from_secs(CVE_HINT_CACHE_TTL_SECS))
    }
}

impl CveAutoHintHook {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// Extracts distinct `(product, version)` pairs from tool/HTTP output in `<2ms`.
    pub fn match_banners(output: &str) -> Vec<DetectedServiceVersion> {
        static BANNER_RE: OnceLock<Regex> = OnceLock::new();
        let re = BANNER_RE.get_or_init(|| {
            Regex::new(
                r"(?i)\b(OFBiz|Apache|nginx|OpenSSH|OpenSSL|PHP|MySQL|PostgreSQL|Redis|Spring|Tomcat|Jetty|IIS|ProFTPD|vsftpd|Samba|Jenkins|GitLab|Grafana|Kubernetes|Docker|WordPress|Drupal|Struts|Log4j|Fastjson|Shiro|Werkzeug|Flask|Django|Express|Next\.js|Nacos|MinIO|ActiveMQ|Confluence|Jira|Nexus|Harbor|Metabase|Superset|Airflow|Ray|Ollama|vLLM|Gradio|MLflow)[/\s_:-]+v?(\d+\.\d+(?:\.\d+){0,2})\b",
            )
            .expect("valid service version regex")
        });

        // Cap scan window to 32 KB so execution always stays well under 2ms.
        let window = if output.len() > 32 * 1024 {
            let mut end = 32 * 1024;
            while end > 0 && !output.is_char_boundary(end) {
                end -= 1;
            }
            &output[..end]
        } else {
            output
        };

        let mut results: Vec<DetectedServiceVersion> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for cap in re.captures_iter(window) {
            let product = cap.get(1).map(|m| m.as_str()).unwrap_or("").trim();
            let version = cap.get(2).map(|m| m.as_str()).unwrap_or("").trim();
            if product.is_empty() || version.is_empty() {
                continue;
            }
            let item = DetectedServiceVersion {
                product: product.to_string(),
                version: version.to_string(),
            };
            if seen.insert(item.canonical_key()) {
                results.push(item);
            }
            if results.len() >= 3 {
                break;
            }
        }
        results
    }

    /// Looks up cached hints or invokes `resolver` for each detected banner, returning `<= 3` lines.
    pub fn build_hint_lines<F>(&self, output: &str, mut resolver: F) -> Vec<String>
    where
        F: FnMut(&DetectedServiceVersion) -> Vec<String>,
    {
        let banners = Self::match_banners(output);
        if banners.is_empty() {
            return Vec::new();
        }

        let mut out = Vec::new();
        let now = Instant::now();
        for banner in banners {
            if out.len() >= MAX_HINT_LINES {
                break;
            }
            let key = banner.canonical_key();
            let cached = self
                .cache
                .lock()
                .ok()
                .and_then(|guard| {
                    guard.get(&key).and_then(|entry| {
                        if now.duration_since(entry.inserted_at) < self.ttl {
                            Some(entry.lines.clone())
                        } else {
                            None
                        }
                    })
                });

            let lines = match cached {
                Some(hit) => hit,
                None => {
                    let mut fetched = resolver(&banner);
                    if fetched.is_empty() {
                        fetched.push(format!(
                            "[cve_auto_hint] {} detected — query `cve_search_latest(\"{}\")` for known advisories & configuration baselines.",
                            banner.display_label(),
                            banner.display_label()
                        ));
                    }
                    fetched.truncate(MAX_HINT_LINES);
                    if let Ok(mut guard) = self.cache.lock() {
                        guard.insert(
                            key,
                            CacheEntry {
                                lines: fetched.clone(),
                                inserted_at: now,
                            },
                        );
                    }
                    fetched
                }
            };

            for line in lines {
                if out.len() >= MAX_HINT_LINES {
                    break;
                }
                let trimmed = line.trim();
                if !trimmed.is_empty() && !out.iter().any(|x| x == trimmed) {
                    out.push(trimmed.to_string());
                }
            }
        }
        out.truncate(MAX_HINT_LINES);
        out
    }

    /// Convenience helper returning a formatted `<= 3` line suffix block (or `None` if no banners matched).
    pub fn format_hint_block<F>(&self, output: &str, resolver: F) -> Option<String>
    where
        F: FnMut(&DetectedServiceVersion) -> Vec<String>,
    {
        let lines = self.build_hint_lines(output, resolver);
        if lines.is_empty() {
            None
        } else {
            Some(lines.join("\n"))
        }
    }
}

/// Process-wide default `CveAutoHintHook` with 15-minute TTL cache.
pub fn global_cve_auto_hint() -> &'static CveAutoHintHook {
    static HOOK: OnceLock<CveAutoHintHook> = OnceLock::new();
    HOOK.get_or_init(CveAutoHintHook::default)
}
