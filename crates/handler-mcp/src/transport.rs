use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use async_trait::async_trait;
use handler_runner::hidden_command;
use reqwest::Client;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::Mutex;
use url::Url;

use crate::error::{McpError, McpResult};
use crate::protocol::{JsonRpcNotification, JsonRpcRequest, JsonRpcResponse};

#[async_trait]
pub trait McpTransport: Send + Sync {
    async fn request(&self, method: &str, params: Option<Value>) -> McpResult<Value>;
    async fn notify(&self, method: &str, params: Option<Value>) -> McpResult<()>;
    async fn shutdown(&self) -> McpResult<()>;
}

struct StdioState {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

/// Newline-delimited JSON-RPC 2.0 transport over a local `stdio` child process.
pub struct StdioMcpTransport {
    state: Mutex<StdioState>,
    timeout_secs: u64,
}

impl StdioMcpTransport {
    pub async fn spawn(
        command: &str,
        args: &[String],
        working_dir: Option<&Path>,
        timeout_secs: u64,
    ) -> McpResult<Self> {
        Self::spawn_with_env(command, args, &BTreeMap::new(), working_dir, timeout_secs).await
    }

    pub async fn spawn_with_env(
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
        working_dir: Option<&Path>,
        timeout_secs: u64,
    ) -> McpResult<Self> {
        let mut child = spawn_with_windows_python_fallback(command, args, env, working_dir)?;
        let stdin = child.stdin.take().ok_or_else(|| {
            McpError::Transport("failed to capture stdio MCP stdin pipe".to_string())
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            McpError::Transport("failed to capture stdio MCP stdout pipe".to_string())
        })?;

        Ok(Self {
            state: Mutex::new(StdioState {
                child,
                stdin: Some(stdin),
                stdout: BufReader::new(stdout),
                next_id: 1,
            }),
            timeout_secs: timeout_secs.max(1),
        })
    }
}

fn spawn_with_windows_python_fallback(
    command: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    working_dir: Option<&Path>,
) -> McpResult<Child> {
    let candidates: Vec<&str> = if cfg!(windows) && command == "python3" {
        vec!["python", "python3"]
    } else {
        vec![command]
    };

    let mut last_err: Option<std::io::Error> = None;
    for candidate in candidates {
        let mut cmd = hidden_command(candidate);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if !env.is_empty() {
            cmd.envs(env);
        }
        if let Some(dir) = working_dir {
            cmd.current_dir(dir);
        }
        match cmd.spawn() {
            Ok(child) => return Ok(child),
            Err(err) => last_err = Some(err),
        }
    }

    Err(McpError::SpawnFailed {
        command: command.to_string(),
        source: last_err.unwrap_or_else(|| std::io::Error::other("unknown spawn error")),
    })
}

#[async_trait]
impl McpTransport for StdioMcpTransport {
    async fn request(&self, method: &str, params: Option<Value>) -> McpResult<Value> {
        let mut guard = self.state.lock().await;
        let id = guard.next_id;
        guard.next_id += 1;

        let req = JsonRpcRequest::new(id, method, params);
        let mut line = serde_json::to_string(&req)?;
        line.push('\n');

        {
            let stdin = guard.stdin.as_mut().ok_or_else(|| {
                McpError::Transport("stdio MCP transport already shut down".to_string())
            })?;
            stdin
                .write_all(line.as_bytes())
                .await
                .map_err(|e| McpError::Transport(format!("stdin write failed: {e}")))?;
            stdin
                .flush()
                .await
                .map_err(|e| McpError::Transport(format!("stdin flush failed: {e}")))?;
        }

        let timeout = Duration::from_secs(self.timeout_secs);
        let resp: JsonRpcResponse = tokio::time::timeout(timeout, async {
            let mut raw_line = String::new();
            loop {
                raw_line.clear();
                let n = guard
                    .stdout
                    .read_line(&mut raw_line)
                    .await
                    .map_err(|e| McpError::Transport(format!("stdout read failed: {e}")))?;
                if n == 0 {
                    return Err(McpError::Transport(
                        "stdio MCP server closed stdout before replying".to_string(),
                    ));
                }
                let trimmed = raw_line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let parsed: JsonRpcResponse = serde_json::from_str(trimmed)?;
                if parsed.id == Some(id) || parsed.id.is_none() {
                    return Ok(parsed);
                }
            }
        })
        .await
        .map_err(|_| McpError::Timeout(self.timeout_secs))??;

        if let Some(err) = resp.error {
            return Err(McpError::RpcError {
                code: err.code,
                message: err.message,
            });
        }

        Ok(resp.result.unwrap_or(Value::Null))
    }

    async fn notify(&self, method: &str, params: Option<Value>) -> McpResult<()> {
        let mut guard = self.state.lock().await;
        let note = JsonRpcNotification::new(method, params);
        let mut line = serde_json::to_string(&note)?;
        line.push('\n');

        let stdin = guard.stdin.as_mut().ok_or_else(|| {
            McpError::Transport("stdio MCP transport already shut down".to_string())
        })?;
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| McpError::Transport(format!("stdin notify write failed: {e}")))?;
        stdin
            .flush()
            .await
            .map_err(|e| McpError::Transport(format!("stdin notify flush failed: {e}")))?;
        Ok(())
    }

    async fn shutdown(&self) -> McpResult<()> {
        let mut guard = self.state.lock().await;
        // Close stdin so well-behaved stdio servers exit their stdin loop cleanly.
        drop(guard.stdin.take());
        if tokio::time::timeout(Duration::from_secs(2), guard.child.wait())
            .await
            .is_err()
        {
            let _ = guard.child.kill().await;
            let _ = guard.child.wait().await;
        }
        Ok(())
    }
}

/// ARTEX 2026-12 (`CVE-2026-145660`) SSE/HTTP MCP SSRF & credential-exfiltration guard.
/// Enforces strict same-origin (`scheme + host + port`) for any server-supplied `endpoint` URL
/// and rejects cross-origin or private/loopback/link-local redirects from non-loopback origins.
pub fn validate_sse_endpoint_origin(base_url: &str, candidate_endpoint: &str) -> McpResult<String> {
    let base = Url::parse(base_url)
        .map_err(|e| McpError::Config(format!("无效的 MCP 基地址 `{base_url}`: {e}")))?;
    let resolved = base
        .join(candidate_endpoint.trim())
        .map_err(|e| McpError::Config(format!("无效的 MCP endpoint `{candidate_endpoint}`: {e}")))?;

    if !matches!(resolved.scheme(), "http" | "https") {
        return Err(McpError::Config(format!(
            "安全拒绝 (CVE-2026-145660): 不允许的 endpoint 协议 `{}`",
            resolved.scheme()
        )));
    }

    let same_scheme = base.scheme().eq_ignore_ascii_case(resolved.scheme());
    let same_host = base
        .host_str()
        .map(|h| h.to_ascii_lowercase())
        == resolved.host_str().map(|h| h.to_ascii_lowercase());
    let same_port = base.port_or_known_default() == resolved.port_or_known_default();

    if !(same_scheme && same_host && same_port) {
        return Err(McpError::Config(format!(
            "安全拒绝 (CVE-2026-145660): 禁止跨域 SSE endpoint 重定向 `{}` -> `{}`（严禁跨源转发凭据）",
            base.origin().ascii_serialization(),
            resolved.origin().ascii_serialization()
        )));
    }

    // If base is NOT loopback, ensure resolved host is not a private/link-local/metadata IP
    if !is_loopback_host(base.host_str()) && is_private_or_reserved_host(resolved.host_str()) {
        return Err(McpError::Config(format!(
            "安全拒绝 (CVE-2026-145660): endpoint 指向受限内网/元数据地址 `{}`",
            resolved.host_str().unwrap_or("")
        )));
    }

    Ok(resolved.to_string())
}

fn is_loopback_host(host: Option<&str>) -> bool {
    let Some(h) = host else { return false };
    let clean = h.trim_matches(|c| c == '[' || c == ']');
    if clean.eq_ignore_ascii_case("localhost") {
        return true;
    }
    clean.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn is_private_or_reserved_host(host: Option<&str>) -> bool {
    let Some(h) = host else { return true };
    let clean = h.trim_matches(|c| c == '[' || c == ']');
    if clean.eq_ignore_ascii_case("localhost") || clean.ends_with(".local") || clean.ends_with(".internal") {
        return true;
    }
    if let Ok(ip) = clean.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                v4.is_private()
                    || v4.is_loopback()
                    || v4.is_link_local()
                    || v4.is_broadcast()
                    || v4.is_unspecified()
                    || v4.octets()[0] == 169 && v4.octets()[1] == 254
                    || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64)
            }
            IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
    }
    false
}

/// Streamable HTTP / SSE JSON-RPC 2.0 MCP transport with ARTEX same-origin SSRF protection.
pub struct HttpMcpTransport {
    http: Client,
    url: String,
    headers: BTreeMap<String, String>,
    next_id: Mutex<u64>,
}

impl HttpMcpTransport {
    pub fn new(url: impl Into<String>, timeout_secs: u64) -> McpResult<Self> {
        Self::new_with_headers(url, &BTreeMap::new(), timeout_secs)
    }

    pub fn new_with_headers(
        url: impl Into<String>,
        headers: &BTreeMap<String, String>,
        timeout_secs: u64,
    ) -> McpResult<Self> {
        let url = url.into();
        if url.trim().is_empty() {
            return Err(McpError::Config("HTTP MCP url cannot be empty".to_string()));
        }
        let parsed = Url::parse(url.trim())
            .map_err(|e| McpError::Config(format!("invalid HTTP MCP url `{url}`: {e}")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(McpError::Config(format!(
                "unsupported HTTP MCP scheme `{}`",
                parsed.scheme()
            )));
        }
        // Disable automatic cross-origin redirects so credentials/headers cannot leak.
        let http = Client::builder()
            .timeout(Duration::from_secs(timeout_secs.max(1)))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            http,
            url: parsed.to_string(),
            headers: headers.clone(),
            next_id: Mutex::new(1),
        })
    }

    /// Resolves and validates a server-supplied SSE `endpoint` event against the base origin.
    pub fn resolve_sse_endpoint(&self, endpoint_event: &str) -> McpResult<String> {
        validate_sse_endpoint_origin(&self.url, endpoint_event)
    }
}

#[async_trait]
impl McpTransport for HttpMcpTransport {
    async fn request(&self, method: &str, params: Option<Value>) -> McpResult<Value> {
        let id = {
            let mut guard = self.next_id.lock().await;
            let current = *guard;
            *guard += 1;
            current
        };
        let req = JsonRpcRequest::new(id, method, params);
        let mut builder = self.http.post(&self.url);
        for (k, v) in &self.headers {
            if !k.trim().is_empty() {
                builder = builder.header(k.trim(), v.trim());
            }
        }
        let resp = builder.json(&req).send().await?;
        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            return Err(McpError::Transport(format!(
                "HTTP MCP {} returned status {}: {}",
                self.url, status, body
            )));
        }
        let parsed: JsonRpcResponse = serde_json::from_str(&body)?;
        if let Some(err) = parsed.error {
            return Err(McpError::RpcError {
                code: err.code,
                message: err.message,
            });
        }
        Ok(parsed.result.unwrap_or(Value::Null))
    }

    async fn notify(&self, method: &str, params: Option<Value>) -> McpResult<()> {
        let note = JsonRpcNotification::new(method, params);
        let mut builder = self.http.post(&self.url);
        for (k, v) in &self.headers {
            if !k.trim().is_empty() {
                builder = builder.header(k.trim(), v.trim());
            }
        }
        let resp = builder.json(&note).send().await?;
        if !resp.status().is_success() {
            return Err(McpError::Transport(format!(
                "HTTP MCP {} notify returned status {}",
                self.url,
                resp.status()
            )));
        }
        Ok(())
    }

    async fn shutdown(&self) -> McpResult<()> {
        Ok(())
    }
}
