//! L4: Protocol-Aware MCP Fault Shield (`mcp_shield.rs`, Handler v0.8.0).
//!
//! Inspired by *Tool-Calling LLM Agents Under Realistic MCP Faults* (arXiv:2610.32555):
//! 1. Parameter schema auto-coercion & alias healing (e.g., `uri`/`endpoint` -> `target`, `cmd` -> `command`)
//! 2. Structured error rewriting (high-SNR actionable diagnostics instead of opaque stack traces)
//! 3. Bounded transient retry on timeout / connection reset / 5xx
//! 4. 3-consecutive-failure circuit breaker (`CIRCUIT_BREAKER_THRESHOLD = 3`)

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// Consecutive failures required to trip a tool's circuit breaker.
pub const CIRCUIT_BREAKER_THRESHOLD: u32 = 3;

/// Maximum retry attempts on transient faults.
pub const MAX_TRANSIENT_RETRIES: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CircuitState {
    pub tool_name: String,
    pub consecutive_failures: u32,
    pub open: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShieldedMcpOutcome {
    pub ok: bool,
    pub output: String,
    pub healed_params: Vec<String>,
    pub attempts: u32,
    pub circuit_open: bool,
    pub structured_error: Option<Value>,
}

/// Protocol-aware MCP fault shield hosted inside `handler-server` & `HandlerRuntime`.
#[derive(Default)]
pub struct McpFaultShield {
    circuits: Mutex<HashMap<String, CircuitState>>,
}

impl McpFaultShield {
    pub fn new() -> Self {
        Self::default()
    }

    /// Auto-heals common LLM parameter-name mistakes against known canonical schema keys.
    pub fn heal_parameters(
        &self,
        args: &Value,
        expected_keys: &[&str],
    ) -> (Value, Vec<String>) {
        let Some(obj) = args.as_object() else {
            return (args.clone(), Vec::new());
        };
        let mut out: Map<String, Value> = obj.clone();
        let mut healed: Vec<String> = Vec::new();

        const ALIASES: &[(&str, &[&str])] = &[
            ("query", &["q", "keyword", "search", "term", "search_query"]),
            ("command", &["cmd", "shell_cmd", "script", "exec"]),
            ("target", &["url", "uri", "endpoint", "host", "target_url"]),
            ("path", &["file", "filepath", "file_path", "filename"]),
            ("limit", &["max_results", "top_k", "count"]),
            ("input", &["data", "text", "payload", "content"]),
        ];

        for (canonical, aliases) in ALIASES {
            let expected = expected_keys.is_empty()
                || expected_keys.iter().any(|k| k.eq_ignore_ascii_case(canonical));
            if !expected || out.contains_key(*canonical) {
                continue;
            }
            for alias in *aliases {
                if let Some(val) = out.remove(*alias) {
                    out.insert((*canonical).to_string(), val);
                    healed.push(format!("{alias}->{canonical}"));
                    break;
                }
            }
        }

        // Coerce stringified integers for common numeric fields (`limit`, `timeout`, `port`)
        for num_key in ["limit", "timeout", "port", "max_matches"] {
            if let Some(Value::String(s)) = out.get(num_key) {
                if let Ok(parsed) = s.trim().parse::<i64>() {
                    out.insert(num_key.to_string(), json!(parsed));
                    healed.push(format!("{num_key}:str->int"));
                }
            }
        }

        (Value::Object(out), healed)
    }

    pub fn is_circuit_open(&self, tool_name: &str) -> bool {
        self.circuits
            .lock()
            .ok()
            .and_then(|g| g.get(tool_name).map(|c| c.open))
            .unwrap_or(false)
    }

    pub fn circuit_state(&self, tool_name: &str) -> CircuitState {
        self.circuits
            .lock()
            .ok()
            .and_then(|g| g.get(tool_name).cloned())
            .unwrap_or(CircuitState {
                tool_name: tool_name.to_string(),
                consecutive_failures: 0,
                open: false,
                last_error: None,
            })
    }

    pub fn reset_circuit(&self, tool_name: &str) {
        if let Ok(mut guard) = self.circuits.lock() {
            guard.remove(tool_name);
        }
    }

    fn record_success(&self, tool_name: &str) {
        if let Ok(mut guard) = self.circuits.lock() {
            guard.insert(
                tool_name.to_string(),
                CircuitState {
                    tool_name: tool_name.to_string(),
                    consecutive_failures: 0,
                    open: false,
                    last_error: None,
                },
            );
        }
    }

    fn record_failure(&self, tool_name: &str, err_msg: &str) -> CircuitState {
        let mut guard = self.circuits.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard
            .entry(tool_name.to_string())
            .or_insert_with(|| CircuitState {
                tool_name: tool_name.to_string(),
                consecutive_failures: 0,
                open: false,
                last_error: None,
            });
        entry.consecutive_failures += 1;
        entry.last_error = Some(err_msg.to_string());
        if entry.consecutive_failures >= CIRCUIT_BREAKER_THRESHOLD {
            entry.open = true;
        }
        entry.clone()
    }

    /// Executes an MCP tool invocation protected by parameter healing, transient retry,
    /// structured error rewriting, and 3-failure circuit breaking.
    pub async fn invoke_shielded<F, Fut>(
        &self,
        tool_name: &str,
        args: Value,
        expected_keys: &[&str],
        mut call_fn: F,
    ) -> ShieldedMcpOutcome
    where
        F: FnMut(Value) -> Fut,
        Fut: Future<Output = Result<String, String>>,
    {
        if self.is_circuit_open(tool_name) {
            let state = self.circuit_state(tool_name);
            let structured = json!({
                "error_type": "circuit_breaker_open",
                "tool": tool_name,
                "consecutive_failures": state.consecutive_failures,
                "last_error": state.last_error,
                "actionable_hint": "该 MCP 工具已连续失败 3 次触发熔断，请切换替代工具或改用 Code Mode 本地脚本。"
            });
            return ShieldedMcpOutcome {
                ok: false,
                output: serde_json::to_string_pretty(&structured).unwrap_or_default(),
                healed_params: Vec::new(),
                attempts: 0,
                circuit_open: true,
                structured_error: Some(structured),
            };
        }

        let (healed_args, healed_params) = self.heal_parameters(&args, expected_keys);
        let mut attempts = 0u32;
        let mut last_err = String::new();

        for attempt in 0..=MAX_TRANSIENT_RETRIES {
            attempts = attempt + 1;
            match call_fn(healed_args.clone()).await {
                Ok(out) => {
                    self.record_success(tool_name);
                    return ShieldedMcpOutcome {
                        ok: true,
                        output: out,
                        healed_params,
                        attempts,
                        circuit_open: false,
                        structured_error: None,
                    };
                }
                Err(err) => {
                    last_err = err;
                    if is_transient_mcp_error(&last_err) && attempt < MAX_TRANSIENT_RETRIES {
                        tokio::time::sleep(Duration::from_millis(15 * (attempt as u64 + 1))).await;
                        continue;
                    }
                    break;
                }
            }
        }

        let state = self.record_failure(tool_name, &last_err);
        let structured = json!({
            "error_type": classify_mcp_error(&last_err),
            "tool": tool_name,
            "attempts": attempts,
            "consecutive_failures": state.consecutive_failures,
            "circuit_open": state.open,
            "message": last_err,
            "healed_params": healed_params,
            "actionable_hint": if state.open {
                "已达到 3 次连续失败阈值，熔断器已打开，请切换替代路径。"
            } else {
                "请检查参数字段或目标可达性后重试。"
            }
        });

        ShieldedMcpOutcome {
            ok: false,
            output: serde_json::to_string_pretty(&structured).unwrap_or_default(),
            healed_params,
            attempts,
            circuit_open: state.open,
            structured_error: Some(structured),
        }
    }
}

pub fn is_transient_mcp_error(msg: &str) -> bool {
    let low = msg.to_ascii_lowercase();
    low.contains("timeout")
        || low.contains("timed out")
        || low.contains("temporarily unavailable")
        || low.contains("connection reset")
        || low.contains("502")
        || low.contains("503")
        || low.contains("429")
        || low.contains("transient")
}

fn classify_mcp_error(msg: &str) -> &'static str {
    let low = msg.to_ascii_lowercase();
    if is_transient_mcp_error(&low) {
        "transient_fault"
    } else if low.contains("missing") || low.contains("invalid") || low.contains("schema") {
        "schema_mismatch"
    } else if low.contains("not found") || low.contains("unknown tool") {
        "tool_not_found"
    } else {
        "permanent_fault"
    }
}
