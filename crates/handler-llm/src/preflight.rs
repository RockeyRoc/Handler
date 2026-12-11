use std::time::{Duration, Instant};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

/// Target endpoint descriptor for startup `/v1/models` preflight health checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightEndpoint {
    pub name: String,
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub expected_model: Option<String>,
    #[serde(default = "default_required")]
    pub required: bool,
}

fn default_required() -> bool {
    true
}

/// Outcome of probing a single endpoint's `/v1/models`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointPreflightResult {
    pub name: String,
    pub base_url: String,
    pub expected_model: Option<String>,
    pub required: bool,
    pub reachable: bool,
    pub model_loaded: bool,
    pub available_models: Vec<String>,
    pub latency_ms: u64,
    pub error: Option<String>,
}

/// Aggregated report across all concurrently checked endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightReport {
    pub all_required_ok: bool,
    pub results: Vec<EndpointPreflightResult>,
}

impl PreflightReport {
    /// Formats a concise multi-line diagnostic summary suitable for CLI or desktop display.
    pub fn format_summary(&self) -> String {
        let mut lines = Vec::with_capacity(self.results.len());
        for res in &self.results {
            let status = if res.reachable && res.model_loaded {
                "OK"
            } else if res.reachable {
                "MODEL_MISSING"
            } else {
                "UNREACHABLE"
            };
            let req_tag = if res.required { "required" } else { "optional" };
            let model_info = res
                .expected_model
                .as_deref()
                .map(|m| format!(" model={m}"))
                .unwrap_or_default();
            let err_info = res
                .error
                .as_deref()
                .map(|e| format!(" -> {e}"))
                .unwrap_or_default();
            lines.push(format!(
                "[{status}] {} ({req_tag}) {}{} ({}ms){err_info}",
                res.name, res.base_url, model_info, res.latency_ms
            ));
        }
        lines.join("\n")
    }

    /// Returns the first failing required endpoint diagnostic if any required endpoint failed.
    pub fn first_failure_diagnostic(&self) -> Option<String> {
        self.results
            .iter()
            .find(|r| r.required && (!r.reachable || !r.model_loaded))
            .map(|r| {
                let reason = r
                    .error
                    .as_deref()
                    .unwrap_or("endpoint or expected model unavailable");
                format!(
                    "preflight failed for '{}' ({}): {reason}",
                    r.name, r.base_url
                )
            })
    }
}

#[derive(Debug, Deserialize)]
struct ModelsListResponse {
    #[serde(default)]
    data: Vec<ModelsListEntry>,
}

#[derive(Debug, Deserialize)]
struct ModelsListEntry {
    id: String,
}

/// Checks a single OpenAI-compatible endpoint via `GET <base_url>/models`.
pub async fn check_single_endpoint(
    endpoint: PreflightEndpoint,
    timeout_secs: u64,
) -> EndpointPreflightResult {
    let start = Instant::now();
    let timeout = Duration::from_secs(timeout_secs.clamp(1, 10));
    let client = match Client::builder().timeout(timeout).build() {
        Ok(c) => c,
        Err(err) => {
            return EndpointPreflightResult {
                name: endpoint.name,
                base_url: endpoint.base_url,
                expected_model: endpoint.expected_model,
                required: endpoint.required,
                reachable: false,
                model_loaded: false,
                available_models: Vec::new(),
                latency_ms: start.elapsed().as_millis() as u64,
                error: Some(format!("failed to build HTTP client: {err}")),
            };
        }
    };

    let base = endpoint.base_url.trim_end_matches('/');
    let url = format!("{base}/models");
    let mut req = client.get(&url);
    if !endpoint.api_key.trim().is_empty() && endpoint.api_key.trim() != "local-no-key" {
        req = req.bearer_auth(endpoint.api_key.trim());
    }

    let resp = match req.send().await {
        Ok(r) => r,
        Err(err) => {
            return EndpointPreflightResult {
                name: endpoint.name,
                base_url: endpoint.base_url,
                expected_model: endpoint.expected_model,
                required: endpoint.required,
                reachable: false,
                model_loaded: false,
                available_models: Vec::new(),
                latency_ms: start.elapsed().as_millis() as u64,
                error: Some(format!("connection to {url} failed: {err}")),
            };
        }
    };

    let status = resp.status();
    let body = match resp.text().await {
        Ok(b) => b,
        Err(err) => {
            return EndpointPreflightResult {
                name: endpoint.name,
                base_url: endpoint.base_url,
                expected_model: endpoint.expected_model,
                required: endpoint.required,
                reachable: false,
                model_loaded: false,
                available_models: Vec::new(),
                latency_ms: start.elapsed().as_millis() as u64,
                error: Some(format!("failed reading response body from {url}: {err}")),
            };
        }
    };

    let latency_ms = start.elapsed().as_millis() as u64;
    if !status.is_success() {
        return EndpointPreflightResult {
            name: endpoint.name,
            base_url: endpoint.base_url,
            expected_model: endpoint.expected_model,
            required: endpoint.required,
            reachable: false,
            model_loaded: false,
            available_models: Vec::new(),
            latency_ms,
            error: Some(format!(
                "GET {url} returned HTTP {}: {}",
                status.as_u16(),
                truncate_body(&body, 180)
            )),
        };
    }

    let parsed: ModelsListResponse = match serde_json::from_str(&body) {
        Ok(p) => p,
        Err(err) => {
            return EndpointPreflightResult {
                name: endpoint.name,
                base_url: endpoint.base_url,
                expected_model: endpoint.expected_model,
                required: endpoint.required,
                reachable: true,
                model_loaded: false,
                available_models: Vec::new(),
                latency_ms,
                error: Some(format!("invalid /v1/models JSON from {url}: {err}")),
            };
        }
    };

    let available_models: Vec<String> = parsed.data.into_iter().map(|m| m.id).collect();
    let (model_loaded, error) = match endpoint.expected_model.as_deref() {
        Some(expected) if !expected.trim().is_empty() => {
            if available_models.is_empty() {
                (
                    false,
                    Some(format!(
                        "endpoint {url} returned 0 loaded models (expected '{expected}')"
                    )),
                )
            } else if available_models.iter().any(|m| m == expected) {
                (true, None)
            } else {
                (
                    false,
                    Some(format!(
                        "expected model '{expected}' not found in /v1/models; available: [{}]",
                        available_models.join(", ")
                    )),
                )
            }
        }
        _ => (true, None),
    };

    EndpointPreflightResult {
        name: endpoint.name,
        base_url: endpoint.base_url,
        expected_model: endpoint.expected_model,
        required: endpoint.required,
        reachable: true,
        model_loaded,
        available_models,
        latency_ms,
        error,
    }
}

/// Concurrently probes all configured `/v1/models` endpoints, preserving original order.
pub async fn run_preflight_checks(
    endpoints: Vec<PreflightEndpoint>,
    timeout_secs: u64,
) -> PreflightReport {
    let total = endpoints.len();
    let mut set = JoinSet::new();
    for (idx, ep) in endpoints.into_iter().enumerate() {
        set.spawn(async move { (idx, check_single_endpoint(ep, timeout_secs).await) });
    }

    let mut ordered: Vec<Option<EndpointPreflightResult>> = vec![None; total];
    while let Some(joined) = set.join_next().await {
        if let Ok((idx, res)) = joined {
            if idx < ordered.len() {
                ordered[idx] = Some(res);
            }
        }
    }

    let results: Vec<EndpointPreflightResult> = ordered.into_iter().flatten().collect();
    let all_required_ok = results
        .iter()
        .filter(|r| r.required)
        .all(|r| r.reachable && r.model_loaded);

    PreflightReport {
        all_required_ok,
        results,
    }
}

fn truncate_body(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    let mut chars = trimmed.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}
