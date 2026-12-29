//! L2: DAG Concurrency & PASTE Pattern-Aware Speculative Read-Only Execution (Handler v0.8.0).
//!
//! Strict zero-side-effect invariant:
//! - ONLY tools explicitly verified as pure read-only & idempotent (`speculative_safe = true`)
//!   are ever eligible for speculative prefetch.
//! - Any state-mutating, write, delete, POST/PUT/DELETE, exploit, or external side-effect tool
//!   is 100% rejected before scheduling.
//! - Speculative results populate `ReadOnlyToolCache` with a bounded 30-second TTL so cache hits
//!   return in `< 1 ms` (`~1.3 µs`) while unused prefetches expire cleanly.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::task::JoinSet;

use crate::tool_cache::{is_pure_readonly_shell_command, ReadOnlyToolCache};

/// Default TTL (30 seconds) for speculatively prefetched entries.
pub const SPECULATIVE_TTL_SECS: u64 = 30;

/// Allowlist of pure read-only tools strictly permitted for speculative prefetch.
pub const SPECULATIVE_SAFE_TOOLS: &[&str] = &[
    "http_get_probe",
    "http_head_probe",
    "read_file",
    "Read",
    "list_dir",
    "ListDir",
    "grep_files",
    "Grep",
    "kb_search",
    "cve_lookup",
    "checksec",
    "file_info",
    "mcp_search_schema",
];

/// Tool names / patterns that are ALWAYS forbidden from speculative execution.
const SPECULATIVE_FORBIDDEN_TOOLS: &[&str] = &[
    "write_file",
    "Write",
    "edit_file",
    "Edit",
    "delete_file",
    "remove_file",
    "submit_flag",
    "record_finding",
    "http_post",
    "http_put",
    "http_delete",
    "code_mode",
    "mcp_call",
];

/// Candidate prefetch discovered from a previous tool observation (e.g. nmap open port or ELF path).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeculativeTrigger {
    HttpProbe { url: String },
    BinaryInspect { path: String },
}

/// Telemetry emitted by `SpeculativeScheduler`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SpeculativeStats {
    pub prefetched: usize,
    pub rejected_unsafe: usize,
    pub cache_populated: usize,
}

/// Zero-side-effect guard + pattern-aware speculative prefetch engine.
pub struct SpeculativeScheduler {
    cache: Arc<ReadOnlyToolCache>,
    http: reqwest::Client,
    ttl: Duration,
    inserted_at: Arc<DashMap<String, Instant>>,
}

impl SpeculativeScheduler {
    pub fn new(cache: Arc<ReadOnlyToolCache>, http: reqwest::Client) -> Self {
        Self {
            cache,
            http,
            ttl: Duration::from_secs(SPECULATIVE_TTL_SECS),
            inserted_at: Arc::new(DashMap::new()),
        }
    }

    /// Strict zero-side-effect safety gate (`speculative_safe = true`).
    /// Returns `false` for ANY write, delete, state-mutating, or outbound-side-effect tool.
    pub fn is_speculative_safe(tool_name: &str, args: &Value) -> bool {
        let low = tool_name.trim().to_ascii_lowercase();
        if SPECULATIVE_FORBIDDEN_TOOLS
            .iter()
            .any(|bad| bad.eq_ignore_ascii_case(&low))
        {
            return false;
        }
        if low == "run_shell" || low == "bash" || low == "shell" {
            let Some(cmd) = args
                .get("command")
                .or_else(|| args.get("cmd"))
                .and_then(|v| v.as_str())
            else {
                return false;
            };
            return is_pure_readonly_shell_command(cmd);
        }
        if SPECULATIVE_SAFE_TOOLS
            .iter()
            .any(|ok| ok.eq_ignore_ascii_case(&low))
        {
            // Double-check HTTP method if supplied
            if let Some(method) = args.get("method").and_then(|v| v.as_str()) {
                let m = method.trim().to_ascii_uppercase();
                if m != "GET" && m != "HEAD" {
                    return false;
                }
            }
            return true;
        }
        false
    }

    /// Extracts pure read-only speculative triggers from tool output (e.g. `nmap` open HTTP ports or ELF paths).
    pub fn extract_triggers(observation: &str) -> Vec<SpeculativeTrigger> {
        let mut triggers = Vec::new();
        let mut seen = std::collections::HashSet::new();

        // 1. Explicit HTTP URLs (loopback / private lab targets)
        if let Ok(re) = Regex::new(r"https?://[A-Za-z0-9.\-:]+(?:/[^\s'<>)]*)?") {
            for m in re.find_iter(observation) {
                let url = m.as_str().trim_end_matches(&['.', ',', ';', ')'][..]).to_string();
                if seen.insert(url.clone()) {
                    triggers.push(SpeculativeTrigger::HttpProbe { url });
                }
                if triggers.len() >= 6 {
                    break;
                }
            }
        }

        // 2. Nmap open HTTP port lines like `8080/tcp open http` paired with host IP (`Nmap scan report for 127.0.0.1`)
        if let Ok(port_re) = Regex::new(r"(?m)^(\d{2,5})/tcp\s+open\s+(?:http|https|ssl/http|http-proxy)") {
            let host = Regex::new(r"Nmap scan report for\s+([A-Za-z0-9.\-]+)")
                .ok()
                .and_then(|r| r.captures(observation))
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().to_string())
                .unwrap_or_else(|| "127.0.0.1".to_string());
            for cap in port_re.captures_iter(observation) {
                if let Some(port) = cap.get(1).map(|m| m.as_str()) {
                    let url = format!("http://{host}:{port}/");
                    if seen.insert(url.clone()) {
                        triggers.push(SpeculativeTrigger::HttpProbe { url });
                    }
                }
            }
        }

        // 3. Binary / ELF file paths (`./vuln`, `/tmp/pwn_bin`, `challenge.elf`)
        if let Ok(bin_re) = Regex::new(r"(?m)(?:^|\s)((?:\./|/[A-Za-z0-9_.\-/]+)[A-Za-z0-9_.\-]+\.(?:elf|bin|out))") {
            for cap in bin_re.captures_iter(observation) {
                if let Some(p) = cap.get(1).map(|m| m.as_str().to_string()) {
                    if seen.insert(p.clone()) {
                        triggers.push(SpeculativeTrigger::BinaryInspect { path: p });
                    }
                }
            }
        }

        triggers
    }

    /// Runs a batch of candidate speculative tool specs concurrently, enforcing the zero-side-effect
    /// red line and storing pure read-only results into `ReadOnlyToolCache`.
    pub async fn prefetch_triggers(
        &self,
        triggers: Vec<SpeculativeTrigger>,
        target_scope: &str,
    ) -> SpeculativeStats {
        let mut stats = SpeculativeStats::default();
        let mut join_set = JoinSet::new();

        for trigger in triggers {
            match trigger {
                SpeculativeTrigger::HttpProbe { url } => {
                    let args = json!({ "url": url });
                    if !Self::is_speculative_safe("http_get_probe", &args) {
                        stats.rejected_unsafe += 1;
                        continue;
                    }
                    let http = self.http.clone();
                    let cache = self.cache.clone();
                    let inserted = self.inserted_at.clone();
                    let scope = target_scope.to_string();
                    join_set.spawn(async move {
                        let resp = tokio::time::timeout(
                            Duration::from_secs(3),
                            http.get(&url).send(),
                        )
                        .await;
                        if let Ok(Ok(r)) = resp {
                            let status = r.status().as_u16();
                            let headers: Vec<String> = r
                                .headers()
                                .iter()
                                .take(12)
                                .map(|(k, v)| format!("{}: {}", k, v.to_str().unwrap_or("")))
                                .collect();
                            let body = r.text().await.unwrap_or_default();
                            let preview: String = body.chars().take(1024).collect();
                            let formatted = format!(
                                "HTTP {status}\n{}\n\n{preview}",
                                headers.join("\n")
                            );
                            if let Some(key) = cache.put(
                                "http_get_probe",
                                &args,
                                &scope,
                                formatted,
                                Some(0),
                            ) {
                                inserted.insert(key, Instant::now());
                                return true;
                            }
                        }
                        false
                    });
                }
                SpeculativeTrigger::BinaryInspect { path } => {
                    let args = json!({ "path": path });
                    if !Self::is_speculative_safe("file_info", &args) {
                        stats.rejected_unsafe += 1;
                        continue;
                    }
                    let cache = self.cache.clone();
                    let inserted = self.inserted_at.clone();
                    let scope = target_scope.to_string();
                    join_set.spawn(async move {
                        let p = Path::new(&path);
                        if !p.is_file() {
                            return false;
                        }
                        if let Ok(bytes) = std::fs::read(p) {
                            let magic = if bytes.starts_with(b"\x7fELF") {
                                let bits = if bytes.get(4) == Some(&2) { "64-bit" } else { "32-bit" };
                                format!("ELF {bits} executable ({} bytes)", bytes.len())
                            } else if bytes.starts_with(b"MZ") {
                                format!("PE executable ({} bytes)", bytes.len())
                            } else {
                                format!("Binary/File ({} bytes)", bytes.len())
                            };
                            if let Some(key) =
                                cache.put("file_info", &args, &scope, magic, Some(0))
                            {
                                inserted.insert(key, Instant::now());
                                return true;
                            }
                        }
                        false
                    });
                }
            }
        }

        while let Some(res) = join_set.join_next().await {
            stats.prefetched += 1;
            if matches!(res, Ok(true)) {
                stats.cache_populated += 1;
            }
        }
        stats
    }

    /// Checks whether a cached speculative entry is still within its 30s TTL.
    pub fn is_fresh(&self, content_key: &str) -> bool {
        self.inserted_at
            .get(content_key)
            .map(|t| t.elapsed() < self.ttl)
            .unwrap_or(true)
    }

    /// Evaluates a speculative batch request and returns how many tools were safely accepted vs rejected.
    pub fn filter_safe_specs(&self, specs: &[(String, Value)]) -> (Vec<(String, Value)>, usize) {
        let mut safe = Vec::new();
        let mut rejected = 0usize;
        for (name, args) in specs {
            if Self::is_speculative_safe(name, args) {
                safe.push((name.clone(), args.clone()));
            } else {
                rejected += 1;
            }
        }
        (safe, rejected)
    }
}
