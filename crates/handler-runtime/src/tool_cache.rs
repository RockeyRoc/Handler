//! P3: Content-Addressed Idempotent Read-Only Tool Cache.
//!
//! Caches pure read-only probes keyed by `SHA-256(tool_name, canonical_args, target_epoch)`
//! so repeated probes across turns or parallel branches hit in `0ms` while any state-mutating
//! tool or write operation strictly bypasses the cache.

use dashmap::DashMap;
use handler_core::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// Explicit allowlist of pure read-only tools safe to memoize per target epoch.
pub const READ_ONLY_TOOL_ALLOWLIST: &[&str] = &[
    "read_file",
    "Read",
    "Glob",
    "Grep",
    "grep_files",
    "glob_grep",
    "list_dir",
    "ListDir",
    "kb_search",
    "memory_search",
    "cve_lookup",
    "checksec",
    "file_info",
    "http_get_probe",
    "mcp_search_schema",
    "skill_load",
];

/// Safe read-only shell command prefixes when invoked through `run_shell`.
const READ_ONLY_SHELL_PREFIXES: &[&str] = &[
    "file ",
    "checksec ",
    "strings ",
    "readelf ",
    "objdump ",
    "nm ",
    "stat ",
    "ls",
    "cat ",
    "head ",
    "tail ",
    "wc ",
    "sha256sum ",
    "md5sum ",
    "pwd",
    "uname",
    "id",
    "whoami",
];

/// Cached result payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedToolResult {
    pub content_key: String,
    pub tool_name: String,
    pub target_scope: String,
    pub target_epoch: u64,
    pub output: String,
    pub exit_code: Option<i32>,
    pub cached_at: String,
}

/// Hit/miss/bypass telemetry.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolCacheStats {
    pub hits: u64,
    pub misses: u64,
    pub bypasses: u64,
    pub entries: usize,
    pub hit_rate: f64,
}

/// Thread-safe content-addressed idempotent read-only tool cache.
pub struct ReadOnlyToolCache {
    entries: DashMap<String, CachedToolResult>,
    epochs: DashMap<String, u64>,
    hits: AtomicU64,
    misses: AtomicU64,
    bypasses: AtomicU64,
}

impl Default for ReadOnlyToolCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ReadOnlyToolCache {
    pub fn new() -> Self {
        Self {
            entries: DashMap::new(),
            epochs: DashMap::new(),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            bypasses: AtomicU64::new(0),
        }
    }

    /// Returns whether `(tool_name, args)` is strictly pure read-only and eligible for caching.
    pub fn is_cacheable(tool_name: &str, args: &Value) -> bool {
        if READ_ONLY_TOOL_ALLOWLIST
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(tool_name))
        {
            // For memory_query, only allow op == "read"
            if tool_name.eq_ignore_ascii_case("memory_query") {
                return args.get("op").and_then(|v| v.as_str()) == Some("read");
            }
            return true;
        }
        if tool_name.eq_ignore_ascii_case("memory_query") {
            return args.get("op").and_then(|v| v.as_str()) == Some("read");
        }
        if tool_name.eq_ignore_ascii_case("run_shell") {
            let Some(cmd) = args.get("command").and_then(|v| v.as_str()) else {
                return false;
            };
            return is_pure_readonly_shell_command(cmd);
        }
        false
    }

    /// Gets the current invalidation epoch for `target_scope`.
    pub fn epoch_for(&self, target_scope: &str) -> u64 {
        self.epochs
            .get(target_scope)
            .map(|v| *v.value())
            .unwrap_or(0)
    }

    /// Advances the epoch for `target_scope`, invalidating future lookups for stale responses.
    pub fn bump_epoch(&self, target_scope: &str) -> u64 {
        let mut entry = self.epochs.entry(target_scope.to_string()).or_insert(0);
        *entry += 1;
        *entry
    }

    /// Computes deterministic SHA-256 content key for `(tool_name, canonical_args, epoch)`.
    pub fn compute_key(&self, tool_name: &str, args: &Value, target_scope: &str) -> String {
        let epoch = self.epoch_for(target_scope);
        let canonical = canonicalize_json(args);
        let canonical_str = serde_json::to_string(&canonical).unwrap_or_default();
        let raw = format!("{tool_name}|{target_scope}|{epoch}|{canonical_str}");
        sha256_hex(raw.as_bytes())
    }

    /// Looks up a cached read-only tool result. Returns `None` on miss or non-cacheable tool.
    pub fn get(&self, tool_name: &str, args: &Value, target_scope: &str) -> Option<CachedToolResult> {
        if !Self::is_cacheable(tool_name, args) {
            self.bypasses.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let key = self.compute_key(tool_name, args, target_scope);
        if let Some(found) = self.entries.get(&key) {
            self.hits.fetch_add(1, Ordering::Relaxed);
            Some(found.value().clone())
        } else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    /// Stores a pure read-only tool result. Non-cacheable tools are ignored (no-op).
    pub fn put(
        &self,
        tool_name: &str,
        args: &Value,
        target_scope: &str,
        output: String,
        exit_code: Option<i32>,
    ) -> Option<String> {
        if !Self::is_cacheable(tool_name, args) {
            return None;
        }
        let epoch = self.epoch_for(target_scope);
        let key = self.compute_key(tool_name, args, target_scope);
        self.entries.insert(
            key.clone(),
            CachedToolResult {
                content_key: key.clone(),
                tool_name: tool_name.to_string(),
                target_scope: target_scope.to_string(),
                target_epoch: epoch,
                output,
                exit_code,
                cached_at: chrono::Utc::now().to_rfc3339(),
            },
        );
        Some(key)
    }

    pub fn stats(&self) -> ToolCacheStats {
        let hits = self.hits.load(Ordering::Relaxed);
        let misses = self.misses.load(Ordering::Relaxed);
        let bypasses = self.bypasses.load(Ordering::Relaxed);
        let total_cacheable = hits + misses;
        let hit_rate = if total_cacheable > 0 {
            hits as f64 / total_cacheable as f64
        } else {
            0.0
        };
        ToolCacheStats {
            hits,
            misses,
            bypasses,
            entries: self.entries.len(),
            hit_rate,
        }
    }
}

/// Checks if a shell command string is strictly a simple read-only inspection command
/// with zero shell mutation operators (`>`, `;`, `&&`, `||`, `|`, backticks, `$(`).
pub fn is_pure_readonly_shell_command(cmd: &str) -> bool {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return false;
    }
    const FORBIDDEN_METACHARS: &[&str] = &[">", ">>", "<", "|", ";", "&&", "||", "`", "$(", "\n"];
    if FORBIDDEN_METACHARS.iter().any(|m| trimmed.contains(m)) {
        return false;
    }
    READ_ONLY_SHELL_PREFIXES
        .iter()
        .any(|prefix| trimmed == prefix.trim() || trimmed.starts_with(prefix))
}

/// Recursively sorts JSON object keys so semantically identical arguments hash identically.
pub fn canonicalize_json(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut sorted: BTreeMap<String, Value> = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.clone(), canonicalize_json(v));
            }
            let mut out = Map::new();
            for (k, v) in sorted {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize_json).collect()),
        other => other.clone(),
    }
}
