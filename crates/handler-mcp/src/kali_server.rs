use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use handler_core::{HostExecContext, PermissionCeiling, ToolActionCategory};
use handler_runner::{build_stdin_script, hidden_command};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

use crate::builtin::{text_err, text_ok, BuiltinMcpServer};
use crate::error::McpResult;
use crate::hub::GLOBAL_MCP_CAPTURE_GUARD_BYTES;
use crate::protocol::{McpCallResult, McpToolInfo};

/// Native Rust Kali Linux MCP server (`kali_mcp`, v0.6.5 unified 15-tool bus).
/// Executes structured diagnostic, web, binary, network, and forensic workflows inside
/// the configured `ExecutionHost` (`WSL2` via pure-LF `bash -s` stdin pipe or local Linux)
/// while accelerating HTTP replay & web fingerprinting via a connection-pooled native Rust
/// HTTP client (zero WSL spawn overhead) and enforcing `PermissionCeiling` + `HostExecContext`.
#[derive(Debug)]
pub struct KaliMcpServer {
    wsl_distro: String,
    default_timeout_secs: u64,
    host_context: RwLock<Option<HostExecContext>>,
    http_no_redirect: reqwest::Client,
    http_follow: reqwest::Client,
}

impl Clone for KaliMcpServer {
    fn clone(&self) -> Self {
        let ctx = self
            .host_context
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        Self {
            wsl_distro: self.wsl_distro.clone(),
            default_timeout_secs: self.default_timeout_secs,
            host_context: RwLock::new(ctx),
            http_no_redirect: self.http_no_redirect.clone(),
            http_follow: self.http_follow.clone(),
        }
    }
}

fn build_kali_http_client(follow_redirects: bool) -> reqwest::Client {
    let policy = if follow_redirects {
        reqwest::redirect::Policy::limited(5)
    } else {
        reqwest::redirect::Policy::none()
    };
    reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .redirect(policy)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(20))
        .pool_max_idle_per_host(8)
        .user_agent("Handler-KaliMCP/0.6.5")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

async fn read_bounded_stream<R: AsyncRead + Unpin>(
    mut reader: R,
    buf: Arc<StdMutex<Vec<u8>>>,
    max_bytes: usize,
) {
    let mut chunk = [0u8; 4096];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let mut g = buf.lock().unwrap_or_else(|e| e.into_inner());
                if g.len() < max_bytes {
                    let take = (max_bytes - g.len()).min(n);
                    g.extend_from_slice(&chunk[..take]);
                }
            }
        }
    }
}

impl KaliMcpServer {
    pub fn new(wsl_distro: impl Into<String>, default_timeout_secs: u64) -> Self {
        let d = wsl_distro.into();
        Self {
            wsl_distro: if d.trim().is_empty() {
                "kali-linux".to_string()
            } else {
                d
            },
            default_timeout_secs: default_timeout_secs.clamp(15, 180),
            host_context: RwLock::new(None),
            http_no_redirect: build_kali_http_client(false),
            http_follow: build_kali_http_client(true),
        }
    }

    pub fn distro(&self) -> &str {
        &self.wsl_distro
    }

    pub fn set_host_context(&self, ctx: Option<HostExecContext>) {
        let mut guard = self.host_context.write().unwrap_or_else(|e| e.into_inner());
        *guard = ctx;
    }

    pub fn host_context(&self) -> Option<HostExecContext> {
        self.host_context
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn effective_ceiling(&self, arguments: &Value) -> PermissionCeiling {
        let from_arg = arguments
            .get("_permission_ceiling")
            .and_then(Value::as_str)
            .and_then(parse_ceiling_str);
        let from_ctx = self.host_context().map(|c| c.permission_ceiling);
        match (from_arg, from_ctx) {
            (Some(a), Some(b)) => a.restrict(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => PermissionCeiling::Turbo,
        }
    }

    fn effective_distro(&self) -> String {
        if let Some(ctx) = self.host_context() {
            if let handler_core::ExecutionHostKind::Wsl { distro } = ctx.host_kind {
                if !distro.trim().is_empty() {
                    return distro;
                }
            }
        }
        self.wsl_distro.clone()
    }

    async fn run_in_kali(
        &self,
        bash_script: &str,
        cwd_linux: Option<&str>,
        timeout_secs: Option<u64>,
    ) -> Result<(i32, String, String), String> {
        let secs = timeout_secs
            .unwrap_or(self.default_timeout_secs)
            .clamp(5, 180);
        let fallback_cwd = self
            .host_context()
            .map(|c| c.workspace_exec_path)
            .filter(|s| !s.trim().is_empty());
        let effective_cwd = cwd_linux
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .or(fallback_cwd);

        let body = if let Some(dir) = effective_cwd {
            let escaped = dir.replace('\'', "'\\''");
            format!("cd '{escaped}' 2>/dev/null || true\n{bash_script}")
        } else {
            bash_script.to_string()
        };
        let stdin_payload = build_stdin_script(&body, false);
        let distro = self.effective_distro();

        let mut cmd = if cfg!(windows) {
            let mut c = hidden_command("wsl.exe");
            c.args(["-d", &distro, "--", "bash", "-s"]);
            c
        } else {
            let mut c = hidden_command("bash");
            c.args(["-s"]);
            c
        };
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to invoke Kali host `{distro}`: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(stdin_payload.as_bytes()).await;
            let _ = stdin.shutdown().await;
        }

        let stdout_buf = Arc::new(StdMutex::new(Vec::<u8>::new()));
        let stderr_buf = Arc::new(StdMutex::new(Vec::<u8>::new()));
        let cap_bytes = GLOBAL_MCP_CAPTURE_GUARD_BYTES.max(16 * 1024);

        let stdout_task = child.stdout.take().map(|out| {
            let b = Arc::clone(&stdout_buf);
            tokio::spawn(read_bounded_stream(out, b, cap_bytes))
        });
        let stderr_task = child.stderr.take().map(|err| {
            let b = Arc::clone(&stderr_buf);
            tokio::spawn(read_bounded_stream(err, b, cap_bytes))
        });

        match tokio::time::timeout(Duration::from_secs(secs), child.wait()).await {
            Ok(Ok(status)) => {
                if let Some(t) = stdout_task {
                    let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
                }
                if let Some(t) = stderr_task {
                    let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
                }
                let code = status.code().unwrap_or(-1);
                let stdout = String::from_utf8_lossy(
                    &stdout_buf.lock().unwrap_or_else(|e| e.into_inner()),
                )
                .to_string();
                let stderr = String::from_utf8_lossy(
                    &stderr_buf.lock().unwrap_or_else(|e| e.into_inner()),
                )
                .to_string();
                Ok((code, stdout, stderr))
            }
            Ok(Err(e)) => Err(format!("failed waiting on Kali host `{distro}`: {e}")),
            Err(_) => {
                // Kill timed-out process cleanly and preserve all partial output captured so far.
                let _ = child.kill().await;
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                if let Some(t) = stdout_task {
                    let _ = tokio::time::timeout(Duration::from_millis(500), t).await;
                }
                if let Some(t) = stderr_task {
                    let _ = tokio::time::timeout(Duration::from_millis(500), t).await;
                }
                let partial_out = String::from_utf8_lossy(
                    &stdout_buf.lock().unwrap_or_else(|e| e.into_inner()),
                )
                .to_string();
                let partial_err = String::from_utf8_lossy(
                    &stderr_buf.lock().unwrap_or_else(|e| e.into_inner()),
                )
                .to_string();
                let mut msg = format!(
                    "Kali MCP command timed out after {secs}s (process killed). For scans >20s (ffuf/dirsearch/nmap/sqlmap), use `start_background_task` or `kali_dir_fuzz` instead of blocking `kali_host_exec`."
                );
                if !partial_out.trim().is_empty() {
                    msg.push_str("\n=== Partial stdout preserved ===\n");
                    msg.push_str(&cap_text(&partial_out, 6144));
                }
                if !partial_err.trim().is_empty() {
                    msg.push_str("\n=== Partial stderr preserved ===\n");
                    msg.push_str(&cap_text(&partial_err, 2048));
                }
                Err(msg)
            }
        }
    }

    async fn native_http_replay(
        &self,
        url: &str,
        arguments: &Value,
        cwd_host: Option<&str>,
        timeout_secs: Option<u64>,
    ) -> Result<Value, String> {
        let started = Instant::now();
        let method_raw = arguments
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("GET")
            .trim()
            .to_ascii_uppercase();
        let method = reqwest::Method::from_bytes(method_raw.as_bytes())
            .map_err(|e| format!("invalid HTTP method `{method_raw}`: {e}"))?;
        let follow = arguments
            .get("follow_redirects")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let client = if follow {
            &self.http_follow
        } else {
            &self.http_no_redirect
        };
        let req_timeout = Duration::from_secs(timeout_secs.unwrap_or(20).clamp(3, 60));
        let mut req = client.request(method, url).timeout(req_timeout);

        if let Some(hdrs) = arguments.get("headers").and_then(Value::as_array) {
            for h in hdrs.iter().filter_map(Value::as_str) {
                if let Some((k, v)) = h.split_once(':') {
                    let k = k.trim();
                    let v = v.trim();
                    if !k.is_empty() {
                        req = req.header(k, v);
                    }
                }
            }
        }
        if let Some(data) = arguments.get("data").and_then(Value::as_str) {
            req = req.body(data.to_string());
        }

        let resp = req
            .send()
            .await
            .map_err(|e| format!("native HTTP request failed: {e}"))?;
        let status = resp.status();
        let final_url = resp.url().to_string();
        let mut header_lines = Vec::new();
        for (k, v) in resp.headers() {
            header_lines.push(format!("{}: {}", k.as_str(), v.to_str().unwrap_or("<bin>")));
        }
        let body_bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("failed reading HTTP body: {e}"))?;

        let mut saved_path_str: Option<String> = None;
        if let Some(save) = arguments
            .get("save_to")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let target_path = if Path::new(save).is_absolute() {
                std::path::PathBuf::from(save)
            } else if let Some(base) = cwd_host
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(std::path::PathBuf::from)
                .or_else(|| self.host_context().map(|c| std::path::PathBuf::from(c.workspace_host_path)))
            {
                base.join(save)
            } else {
                std::path::PathBuf::from(save)
            };
            if let Some(parent) = target_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if std::fs::write(&target_path, &body_bytes).is_ok() {
                saved_path_str = Some(target_path.display().to_string());
            }
        }

        let body_preview = String::from_utf8_lossy(&body_bytes);
        let raw_output = format!(
            "HTTP {} {}\n{}\n\n{}",
            status.as_u16(),
            status.canonical_reason().unwrap_or(""),
            header_lines.join("\n"),
            cap_text(&body_preview, GLOBAL_MCP_CAPTURE_GUARD_BYTES.saturating_sub(2048))
        );
        Ok(json!({
            "mcp_server": "kali_mcp",
            "tool": "kali_http_raw_replay",
            "label": "http_raw_replay_native",
            "transport": "native_rust_http",
            "status_code": status.as_u16(),
            "final_url": final_url,
            "content_length": body_bytes.len(),
            "elapsed_ms": started.elapsed().as_millis() as u64,
            "saved_to": saved_path_str,
            "exit_code": 0,
            "output": raw_output,
        }))
    }

    async fn native_web_fingerprint(
        &self,
        url: &str,
        timeout_secs: Option<u64>,
    ) -> Result<Value, String> {
        let started = Instant::now();
        let req_timeout = Duration::from_secs(timeout_secs.unwrap_or(12).clamp(3, 30));
        let base = url.trim_end_matches('/');
        let robots_url = format!("{base}/robots.txt");
        let sitemap_url = format!("{base}/sitemap.xml");

        let main_fut = self.http_follow.get(url).timeout(req_timeout).send();
        let robots_fut = self
            .http_no_redirect
            .get(&robots_url)
            .timeout(Duration::from_secs(6))
            .send();
        let sitemap_fut = self
            .http_no_redirect
            .get(&sitemap_url)
            .timeout(Duration::from_secs(6))
            .send();

        let (main_res, robots_res, sitemap_res) = tokio::join!(main_fut, robots_fut, sitemap_fut);
        let main_resp = main_res.map_err(|e| format!("native fingerprint failed: {e}"))?;
        let status = main_resp.status().as_u16();
        let final_url = main_resp.url().to_string();
        let mut hdrs = Vec::new();
        let mut tech_hints = Vec::new();
        for (k, v) in main_resp.headers() {
            let kn = k.as_str();
            let vv = v.to_str().unwrap_or("");
            hdrs.push(format!("{kn}: {vv}"));
            let low_k = kn.to_ascii_lowercase();
            if matches!(
                low_k.as_str(),
                "server" | "x-powered-by" | "x-aspnet-version" | "x-generator" | "x-application-context"
            ) && !vv.is_empty()
            {
                tech_hints.push(format!("{kn}={vv}"));
            }
        }
        let body_bytes = main_resp.bytes().await.unwrap_or_default();
        let body_str = String::from_utf8_lossy(&body_bytes);
        let low_body = body_str.to_ascii_lowercase();
        let title = low_body
            .find("<title>")
            .and_then(|s| {
                let start = s + 7;
                low_body[start..]
                    .find("</title>")
                    .map(|e| body_str[start..start + e].trim().to_string())
            })
            .filter(|t| !t.is_empty());
        for (needle, tag) in [
            ("whitelabel error page", "Spring Boot"),
            ("werkzeug", "Flask/Werkzeug"),
            ("django", "Django"),
            ("laravel", "Laravel"),
            ("wp-content", "WordPress"),
            ("next.js", "Next.js"),
            ("__next_data__", "Next.js"),
            ("swagger-ui", "Swagger/OpenAPI"),
            ("graphql", "GraphQL"),
        ] {
            if low_body.contains(needle) && !tech_hints.iter().any(|h| h == tag) {
                tech_hints.push(tag.to_string());
            }
        }

        let robots_snippet = match robots_res {
            Ok(r) if r.status().is_success() => {
                let b = r.text().await.unwrap_or_default();
                if b.trim().is_empty() {
                    None
                } else {
                    Some(cap_text(b.trim(), 1200))
                }
            }
            _ => None,
        };
        let sitemap_status = sitemap_res.ok().map(|r| r.status().as_u16());

        let mut summary = format!(
            "=== HEADERS ({status} -> {final_url}, {} bytes, {}ms) ===\n{}\n",
            body_bytes.len(),
            started.elapsed().as_millis(),
            hdrs.join("\n")
        );
        if let Some(ref t) = title {
            summary.push_str(&format!("\n=== TITLE ===\n{t}\n"));
        }
        if !tech_hints.is_empty() {
            summary.push_str(&format!("\n=== FINGERPRINT HINTS ===\n{}\n", tech_hints.join(", ")));
        }
        if let Some(ref rob) = robots_snippet {
            summary.push_str(&format!("\n=== ROBOTS.TXT ===\n{rob}\n"));
        }
        if let Some(sc) = sitemap_status {
            summary.push_str(&format!("\n=== SITEMAP.XML ===\nHTTP {sc}\n"));
        }
        summary.push_str(&format!(
            "\n=== BODY PREVIEW ===\n{}",
            cap_text(&body_str, 1800)
        ));

        Ok(json!({
            "mcp_server": "kali_mcp",
            "tool": "kali_web_fingerprint",
            "label": "web_fingerprint_native",
            "transport": "native_rust_http",
            "status_code": status,
            "final_url": final_url,
            "title": title,
            "tech_hints": tech_hints,
            "elapsed_ms": started.elapsed().as_millis() as u64,
            "exit_code": 0,
            "output": summary,
        }))
    }
}

fn parse_ceiling_str(raw: &str) -> Option<PermissionCeiling> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "read_only" | "readonly" | "read-only" => Some(PermissionCeiling::ReadOnly),
        "request_review" | "requestreview" | "request-review" => {
            Some(PermissionCeiling::RequestReview)
        }
        "jev_auto" | "jevauto" | "jev-auto" => Some(PermissionCeiling::JevAuto),
        "turbo" => Some(PermissionCeiling::Turbo),
        _ => None,
    }
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn cap_text(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        s.to_string()
    } else {
        let mut end = max_bytes;
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        format!(
            "{}\n...[Kali MCP Capture Guard truncated {} bytes]",
            &s[..end],
            s.len() - end
        )
    }
}

fn tool_action_category(tool_name: &str, arguments: &Value) -> ToolActionCategory {
    match tool_name {
        "kali_env_capabilities"
        | "kali_list_tools"
        | "kali_web_fingerprint"
        | "kali_dir_fuzz"
        | "kali_web_dir_scan"
        | "kali_jwt_cookie_audit"
        | "kali_binary_triage"
        | "kali_disasm_symbols"
        | "kali_artifact_extract"
        | "kali_net_diag" => ToolActionCategory::ReadOnly,
        "kali_host_exec" | "kali_exec" => {
            let cmd = arguments
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let low = cmd.to_ascii_lowercase();
            let is_readonly_cmd = ["ls", "cat ", "head ", "tail ", "file ", "strings ", "pwd", "uname", "id", "which ", "echo ", "stat ", "readelf ", "nm ", "objdump "]
                .iter()
                .any(|p| low == p.trim() || low.starts_with(p))
                && !low.contains('>')
                && !low.contains("rm ")
                && !low.contains("mv ")
                && !low.contains("cp ")
                && !low.contains("tee ");
            if is_readonly_cmd {
                ToolActionCategory::ReadOnly
            } else {
                ToolActionCategory::ExecuteCommand
            }
        }
        "kali_python_poc_run"
        | "kali_gdb_batch_probe"
        | "kali_sqli_three_gate"
        | "kali_sqlmap_check"
        | "kali_port_service_scan"
        | "kali_nmap_scan"
        | "kali_hash_identify_crack" => ToolActionCategory::ExecuteCommand,
        "kali_http_raw_replay" | "kali_http_request" => {
            let save = arguments
                .get("save_to")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if save.is_some() {
                ToolActionCategory::WriteWorkspace
            } else {
                ToolActionCategory::ReadOnly
            }
        }
        _ => ToolActionCategory::ExecuteCommand,
    }
}

#[async_trait]
impl BuiltinMcpServer for KaliMcpServer {
    fn name(&self) -> &str {
        "kali_mcp"
    }

    fn list_tools(&self) -> Vec<McpToolInfo> {
        vec![
            McpToolInfo {
                name: "kali_host_exec".to_string(),
                description: "Fallback host shell entry adhering to active ExecutionHost, PermissionCeiling, and workspace path mapping. Requires `command`; optional `workdir` and `timeout_secs`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "Shell command to run inside the configured host." },
                        "workdir": { "type": "string", "description": "Optional Linux or Windows workspace directory." },
                        "timeout_secs": { "type": "integer", "description": "Timeout in seconds (5-300)." }
                    },
                    "required": ["command"]
                }),
            },
            McpToolInfo {
                name: "kali_web_fingerprint".to_string(),
                description: "Read-only web stack fingerprinting: response headers, redirect chain, status codes, whatweb, and robots.txt. Requires `url`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Target HTTP/HTTPS URL." },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["url"]
                }),
            },
            McpToolInfo {
                name: "kali_dir_fuzz".to_string(),
                description: "Rate-limited read-only web route discovery using ffuf/feroxbuster/gobuster with automatic fallback. Requires `url`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Base target URL." },
                        "wordlist": { "type": "string", "description": "Optional wordlist path." },
                        "extensions": { "type": "string", "description": "Optional comma-separated extensions, e.g. php,txt,bak." },
                        "rate": { "type": "integer", "description": "Optional max requests per second (default 30)." },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["url"]
                }),
            },
            McpToolInfo {
                name: "kali_sqli_three_gate".to_string(),
                description: "Deterministic three-gate HTTP differential probe (Baseline vs True/False or Error payload) returning structured status/length/timing diffs for JEV verification. Requires `url` and `param`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Target endpoint URL." },
                        "param": { "type": "string", "description": "Query or form parameter name to test." },
                        "baseline_value": { "type": "string", "description": "Normal valid parameter value (default '1')." },
                        "probe_true": { "type": "string", "description": "Boolean-true or control probe value." },
                        "probe_false": { "type": "string", "description": "Boolean-false or differential probe value." },
                        "method": { "type": "string", "description": "GET or POST (default GET)." },
                        "cookie": { "type": "string", "description": "Optional Cookie header." },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["url", "param"]
                }),
            },
            McpToolInfo {
                name: "kali_jwt_cookie_audit".to_string(),
                description: "Read-only JWT header/payload inspection, alg/none check, and Set-Cookie security attribute audit (HttpOnly/Secure/SameSite). Requires `token` or `url`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "token": { "type": "string", "description": "JWT string to inspect." },
                        "url": { "type": "string", "description": "Optional URL to inspect Set-Cookie headers." },
                        "wordlist": { "type": "string", "description": "Optional short secret list path for local HMAC verification." }
                    }
                }),
            },
            McpToolInfo {
                name: "kali_http_raw_replay".to_string(),
                description: "Replay a precise HTTP request with custom method/headers/body and optionally persist the raw snapshot to `save_to`. Requires `url`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Target HTTP/HTTPS URL." },
                        "method": { "type": "string", "description": "HTTP verb (default GET)." },
                        "headers": { "type": "array", "items": { "type": "string" } },
                        "data": { "type": "string", "description": "Raw request body." },
                        "follow_redirects": { "type": "boolean" },
                        "save_to": { "type": "string", "description": "Optional path to save response snapshot." },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["url"]
                }),
            },
            McpToolInfo {
                name: "kali_port_service_scan".to_string(),
                description: "Targeted nmap port and service identification scan with optional XML evidence export. Requires `target`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "target": { "type": "string", "description": "Target hostname or IP." },
                        "ports": { "type": "string", "description": "Optional port list/range." },
                        "flags": { "type": "string", "description": "Optional nmap flags (default '-Pn -sV -T4 --top-ports 200 --open')." },
                        "xml_out": { "type": "string", "description": "Optional path to save nmap XML output." },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["target"]
                }),
            },
            McpToolInfo {
                name: "kali_hash_identify_crack".to_string(),
                description: "Identify hash format and optionally run bounded local dictionary verification using hashid/john/python3. Requires `hash_value`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "hash_value": { "type": "string", "description": "Hash string to identify." },
                        "wordlist": { "type": "string", "description": "Optional local wordlist path for bounded check." },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["hash_value"]
                }),
            },
            McpToolInfo {
                name: "kali_binary_triage".to_string(),
                description: "Read-only single-call binary triage combining file, checksec, readelf headers/sections, and key strings. Requires `binary_path`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "binary_path": { "type": "string", "description": "Path to ELF/PE/Mach-O binary inside workspace." },
                        "string_filter": { "type": "string", "description": "Optional regex filter for strings output." }
                    },
                    "required": ["binary_path"]
                }),
            },
            McpToolInfo {
                name: "kali_disasm_symbols".to_string(),
                description: "Read-only export of function symbols, PLT/GOT entries, and optional function disassembly via nm/objdump/readelf. Requires `binary_path`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "binary_path": { "type": "string", "description": "Path to binary file." },
                        "function": { "type": "string", "description": "Optional symbol/function name to disassemble." }
                    },
                    "required": ["binary_path"]
                }),
            },
            McpToolInfo {
                name: "kali_gdb_batch_probe".to_string(),
                description: "Non-interactive `gdb -batch` probe capturing registers, backtrace, and memory layout for a binary under test. Requires `binary_path`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "binary_path": { "type": "string", "description": "Path to executable." },
                        "commands": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Ordered gdb -ex commands (default ['info functions', 'info files'])."
                        },
                        "stdin_hex": { "type": "string", "description": "Optional hex-encoded stdin input for batch run." },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["binary_path"]
                }),
            },
            McpToolInfo {
                name: "kali_python_poc_run".to_string(),
                description: "Execute a workspace Python verification script inside the configured ExecutionHost with bounded timeout. Requires `script_path` or `code`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "script_path": { "type": "string", "description": "Path to .py file in workspace." },
                        "code": { "type": "string", "description": "Inline python3 snippet when no file exists yet." },
                        "args": { "type": "array", "items": { "type": "string" } },
                        "workdir": { "type": "string" },
                        "timeout_secs": { "type": "integer" }
                    }
                }),
            },
            McpToolInfo {
                name: "kali_artifact_extract".to_string(),
                description: "Read-only forensic summary extraction using file/exiftool/binwalk/tshark on workspace artifacts. Requires `file_path`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string", "description": "Path to image, archive, binary, or pcap file." },
                        "mode": { "type": "string", "enum": ["auto", "exif", "binwalk", "pcap"], "description": "Extractor mode (default auto)." }
                    },
                    "required": ["file_path"]
                }),
            },
            McpToolInfo {
                name: "kali_net_diag".to_string(),
                description: "Read-only network connectivity, DNS, and socket diagnostics via curl/dig/ss/ip inside the execution host. Requires `target` or `check`.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "target": { "type": "string", "description": "Optional host or URL to test reachability/DNS." },
                        "check": { "type": "string", "enum": ["all", "dns", "http", "sockets"], "description": "Diagnostic subset (default all)." }
                    }
                }),
            },
            McpToolInfo {
                name: "kali_env_capabilities".to_string(),
                description: "Inspect available CLI binaries, ExecutionHost identity, and active workspace path inside the host environment.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {}
                }),
            },
        ]
    }

    async fn call_tool(&self, tool_name: &str, arguments: Value) -> McpResult<McpCallResult> {
        // H-07: Enforce PermissionCeiling before executing any command.
        let ceiling = self.effective_ceiling(&arguments);
        let category = tool_action_category(tool_name, &arguments);
        let check = ceiling.evaluate_action(category, None, None);
        if !check.allowed {
            return Ok(text_err(format!(
                "PermissionCeiling({}) blocked `{tool_name}`: {}",
                ceiling.as_str(),
                check.reason
            )));
        }

        let cwd = arguments.get("workdir").and_then(Value::as_str);
        let explicit_timeout = arguments.get("timeout_secs").and_then(Value::as_u64);

        // Fast-path native Rust HTTP for `kali_http_raw_replay` / `kali_web_fingerprint`
        // (avoids 150-350ms WSL process spawn per call & 4.6s serial `whatweb` latency).
        // Automatically falls back to WSL curl if native connection fails (e.g. WSL-only loopback).
        match tool_name {
            "kali_http_raw_replay" | "kali_http_request" => {
                if let Some(url) = arguments
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
                {
                    if let Ok(val) = self
                        .native_http_replay(url, &arguments, cwd, explicit_timeout)
                        .await
                    {
                        return Ok(text_ok(val));
                    }
                }
            }
            "kali_web_fingerprint" => {
                if let Some(url) = arguments
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
                {
                    if let Ok(val) = self.native_web_fingerprint(url, explicit_timeout).await {
                        return Ok(text_ok(val));
                    }
                }
            }
            _ => {}
        }

        let default_tool_timeout = match tool_name {
            "kali_env_capabilities" | "kali_list_tools" | "kali_net_diag" | "kali_binary_triage" => Some(20),
            "kali_host_exec" | "kali_exec" => Some(45),
            "kali_dir_fuzz" | "kali_web_dir_scan" | "kali_sqli_three_gate" | "kali_port_service_scan" => Some(60),
            _ => None,
        };
        let timeout = explicit_timeout.or(default_tool_timeout);

        let (label, script) = match tool_name {
            "kali_env_capabilities" | "kali_list_tools" => (
                "env_capabilities",
                "echo \"HOST:$(uname -a)\"; echo \"PWD:$(pwd)\"; for b in nmap ffuf feroxbuster gobuster dirb nikto whatweb sqlmap hydra john hashcat jwt_tool nuclei curl dig ss python3 binwalk exiftool strings tshark gdb readelf objdump nm checksec radare2; do command -v $b >/dev/null 2>&1 && echo \"OK:$b:$(command -v $b)\" || echo \"MISSING:$b\"; done".to_string(),
            ),
            "kali_host_exec" | "kali_exec" => {
                let Some(command) = arguments
                    .get("command")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("command is required"));
                };
                ("host_exec", command.to_string())
            }
            "kali_http_raw_replay" | "kali_http_request" => {
                let Some(url) = arguments
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("url is required"));
                };
                let method = arguments
                    .get("method")
                    .and_then(Value::as_str)
                    .unwrap_or("GET")
                    .trim();
                let follow = arguments
                    .get("follow_redirects")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let mut cmd = format!(
                    "curl -sS -i --max-time 25 --compressed -X {}",
                    sh_quote(method)
                );
                if follow {
                    cmd.push_str(" -L");
                }
                if let Some(hdrs) = arguments.get("headers").and_then(Value::as_array) {
                    for h in hdrs.iter().filter_map(Value::as_str) {
                        cmd.push_str(&format!(" -H {}", sh_quote(h)));
                    }
                }
                if let Some(data) = arguments.get("data").and_then(Value::as_str) {
                    cmd.push_str(&format!(" --data-raw {}", sh_quote(data)));
                }
                if let Some(save) = arguments
                    .get("save_to")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let norm_save = normalize_linux_cwd(save);
                    cmd.push_str(&format!(" -o {} -D -", sh_quote(&norm_save)));
                }
                cmd.push(' ');
                cmd.push_str(&sh_quote(url));
                ("http_raw_replay", cmd)
            }
            "kali_web_fingerprint" => {
                let Some(url) = arguments
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("url is required"));
                };
                let base = url.trim_end_matches('/');
                let script = format!(
                    "echo '=== HEADERS ==='; curl -sSI -L --max-redirs 5 --max-time 12 {u}; \
                     if command -v whatweb >/dev/null 2>&1; then echo '=== WHATWEB ==='; whatweb --color=never -a 1 {u}; fi; \
                     echo '=== ROBOTS ==='; curl -sS --max-time 8 {r} | head -c 1500",
                    u = sh_quote(url),
                    r = sh_quote(&format!("{base}/robots.txt")),
                );
                ("web_fingerprint", script)
            }
            "kali_dir_fuzz" | "kali_web_dir_scan" => {
                let Some(url) = arguments
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("url is required"));
                };
                let wl = arguments
                    .get("wordlist")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("/usr/share/wordlists/dirb/common.txt");
                let ext = arguments
                    .get("extensions")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let rate = arguments
                    .get("rate")
                    .and_then(Value::as_u64)
                    .unwrap_or(30)
                    .clamp(1, 120);
                let base_url = url.trim_end_matches('/');
                let ext_ffuf = ext
                    .map(|e| {
                        let dotted = e
                            .split(',')
                            .map(|x| format!(".{}", x.trim().trim_start_matches('.')))
                            .collect::<Vec<_>>()
                            .join(",");
                        format!("-e {}", sh_quote(&dotted))
                    })
                    .unwrap_or_default();
                let ext_gob = ext.map(|e| format!("-x {}", sh_quote(e))).unwrap_or_default();
                let script = format!(
                    "WL={wl}; if [ ! -f \"$WL\" ]; then WL=/usr/share/seclists/Discovery/Web-Content/common.txt; fi; \
                     if command -v ffuf >/dev/null 2>&1 && [ -f \"$WL\" ]; then ffuf -u {fuzz} -w \"$WL\" {ext_ffuf} -mc 200,204,301,302,307,401,403 -rate {rate} -t 20 -maxtime 45 -s; \
                     elif command -v feroxbuster >/dev/null 2>&1 && [ -f \"$WL\" ]; then feroxbuster -u {u} -w \"$WL\" --rate-limit {rate} --time-limit 45s --quiet --no-state; \
                     elif command -v gobuster >/dev/null 2>&1 && [ -f \"$WL\" ]; then gobuster dir -u {u} -w \"$WL\" {ext_gob} -q --no-error -t 20; \
                     else for p in robots.txt sitemap.xml .git/config .env admin login api swagger.json actuator/health backup.zip; do code=$(curl -sS -o /dev/null -w '%{{http_code}}' --max-time 6 \"{b}/$p\"); echo \"$code /$p\"; done; fi",
                    wl = sh_quote(wl),
                    fuzz = sh_quote(&format!("{base_url}/FUZZ")),
                    u = sh_quote(base_url),
                    b = base_url.replace('"', ""),
                );
                ("dir_fuzz", script)
            }
            "kali_sqli_three_gate" => {
                let Some(url) = arguments
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("url is required"));
                };
                let Some(param) = arguments
                    .get("param")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("param is required"));
                };
                let base_val = arguments
                    .get("baseline_value")
                    .and_then(Value::as_str)
                    .unwrap_or("1");
                let probe_true = arguments
                    .get("probe_true")
                    .and_then(Value::as_str)
                    .unwrap_or("1 AND 1=1");
                let probe_false = arguments
                    .get("probe_false")
                    .and_then(Value::as_str)
                    .unwrap_or("1 AND 1=2");
                let method = arguments
                    .get("method")
                    .and_then(Value::as_str)
                    .unwrap_or("GET")
                    .to_ascii_uppercase();
                let cookie = arguments
                    .get("cookie")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let py = format!(
                    r#"python3 - <<'PY'
import json, time, urllib.parse, urllib.request, urllib.error

url = {url_json}
param = {param_json}
method = {method_json}
cookie = {cookie_json}
probes = [
    ("baseline", {base_json}),
    ("probe_true", {true_json}),
    ("probe_false", {false_json}),
]

def send(val):
    t0 = time.monotonic()
    hdrs = {{"User-Agent": "Handler-ThreeGate/0.6.5"}}
    if cookie:
        hdrs["Cookie"] = cookie
    if method == "POST":
        data = urllib.parse.urlencode({{param: val}}).encode()
        req = urllib.request.Request(url, data=data, headers=hdrs, method="POST")
    else:
        parsed = urllib.parse.urlsplit(url)
        q = urllib.parse.parse_qsl(parsed.query, keep_blank_values=True)
        q = [(k, v) for (k, v) in q if k != param] + [(param, val)]
        full = urllib.parse.urlunsplit((parsed.scheme, parsed.netloc, parsed.path, urllib.parse.urlencode(q), parsed.fragment))
        req = urllib.request.Request(full, headers=hdrs, method="GET")
    try:
        with urllib.request.urlopen(req, timeout=15) as resp:
            body = resp.read(65536).decode("utf-8", errors="replace")
            return {{"status": resp.status, "length": len(body), "elapsed_ms": int((time.monotonic() - t0) * 1000), "preview": body[:400]}}
    except urllib.error.HTTPError as e:
        body = e.read(65536).decode("utf-8", errors="replace")
        return {{"status": e.code, "length": len(body), "elapsed_ms": int((time.monotonic() - t0) * 1000), "preview": body[:400]}}
    except Exception as e:
        return {{"error": str(e), "elapsed_ms": int((time.monotonic() - t0) * 1000)}}

results = {{name: send(val) for name, val in probes}}
b = results["baseline"]
t = results["probe_true"]
f = results["probe_false"]
diff = {{
    "true_matches_baseline_len": abs(b.get("length", -1) - t.get("length", -2)) <= 16 if "length" in b and "length" in t else False,
    "false_differs_from_baseline_len": abs(b.get("length", -1) - f.get("length", -1)) > 16 if "length" in b and "length" in f else False,
    "status_diff": b.get("status") != f.get("status"),
}}
print(json.dumps({{"probes": results, "diff": diff}}, ensure_ascii=False, indent=2))
PY"#,
                    url_json = serde_json::to_string(url).unwrap_or_default(),
                    param_json = serde_json::to_string(param).unwrap_or_default(),
                    method_json = serde_json::to_string(&method).unwrap_or_default(),
                    cookie_json = serde_json::to_string(cookie).unwrap_or_default(),
                    base_json = serde_json::to_string(base_val).unwrap_or_default(),
                    true_json = serde_json::to_string(probe_true).unwrap_or_default(),
                    false_json = serde_json::to_string(probe_false).unwrap_or_default(),
                );
                ("sqli_three_gate", py)
            }
            "kali_sqlmap_check" => {
                let Some(url) = arguments
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("url is required"));
                };
                let mut cmd = format!("sqlmap -u {} --batch --disable-coloring", sh_quote(url));
                if let Some(d) = arguments
                    .get("data")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    cmd.push_str(&format!(" --data={}", sh_quote(d)));
                }
                if let Some(c) = arguments
                    .get("cookie")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    cmd.push_str(&format!(" --cookie={}", sh_quote(c)));
                }
                if let Some(ex) = arguments
                    .get("extra_args")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    cmd.push(' ');
                    cmd.push_str(ex);
                }
                ("sqlmap_check", cmd)
            }
            "kali_jwt_cookie_audit" => {
                let token = arguments
                    .get("token")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let url = arguments
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let wordlist = arguments
                    .get("wordlist")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                if token.is_empty() && url.is_empty() {
                    return Ok(text_err("either `token` or `url` is required"));
                }
                let py = format!(
                    r#"python3 - <<'PY'
import base64, hashlib, hmac, json, urllib.request

token = {tok_json}
url = {url_json}
wl = {wl_json}
out = {{}}

def b64d(seg):
    pad = "=" * ((4 - len(seg) % 4) % 4)
    return base64.urlsafe_b64decode(seg + pad)

if token:
    parts = token.split(".")
    if len(parts) == 3:
        hdr = json.loads(b64d(parts[0]).decode("utf-8", errors="replace"))
        pay = json.loads(b64d(parts[1]).decode("utf-8", errors="replace"))
        findings = []
        alg = str(hdr.get("alg", ""))
        if alg.lower() == "none":
            findings.append("alg=none accepted/present")
        if "exp" not in pay:
            findings.append("missing exp claim")
        matched_secret = None
        if wl and alg.upper() in ("HS256", "HS384", "HS512"):
            digest = {{"HS256": hashlib.sha256, "HS384": hashlib.sha384, "HS512": hashlib.sha512}}[alg.upper()]
            signing_input = f"{{parts[0]}}.{{parts[1]}}".encode()
            try:
                with open(wl, "r", encoding="utf-8", errors="ignore") as f:
                    for i, line in enumerate(f):
                        if i >= 5000:
                            break
                        cand = line.strip()
                        sig = base64.urlsafe_b64encode(hmac.new(cand.encode(), signing_input, digest).digest()).decode().rstrip("=")
                        if sig == parts[2]:
                            matched_secret = cand
                            findings.append("weak HMAC secret verified against local wordlist")
                            break
            except Exception as e:
                findings.append(f"wordlist check error: {{e}}")
        out["jwt"] = {{"header": hdr, "payload": pay, "findings": findings, "weak_secret_matched": matched_secret is not None}}
    else:
        out["jwt"] = {{"error": "invalid JWT format (expected 3 dot-separated segments)"}}

if url:
    try:
        req = urllib.request.Request(url, method="GET")
        with urllib.request.urlopen(req, timeout=12) as resp:
            cookies = resp.headers.get_all("Set-Cookie") or []
            audited = []
            for c in cookies:
                low = c.lower()
                audited.append({{
                    "raw": c[:160],
                    "httponly": "httponly" in low,
                    "secure": "secure" in low,
                    "samesite": "samesite=" in low,
                }})
            out["cookies"] = audited
    except Exception as e:
        out["cookies_error"] = str(e)

print(json.dumps(out, ensure_ascii=False, indent=2))
PY"#,
                    tok_json = serde_json::to_string(token).unwrap_or_default(),
                    url_json = serde_json::to_string(url).unwrap_or_default(),
                    wl_json = serde_json::to_string(wordlist).unwrap_or_default(),
                );
                ("jwt_cookie_audit", py)
            }
            "kali_port_service_scan" | "kali_nmap_scan" => {
                let Some(target) = arguments
                    .get("target")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("target is required"));
                };
                let flags = arguments
                    .get("flags")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("-Pn -sV -T4 --top-ports 200 --open");
                let port_part = arguments
                    .get("ports")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|p| format!("-p {} ", sh_quote(p)))
                    .unwrap_or_default();
                let xml_part = arguments
                    .get("xml_out")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|x| format!("-oX {} ", sh_quote(&normalize_linux_cwd(x))))
                    .unwrap_or_default();
                (
                    "port_service_scan",
                    format!("nmap {flags} {port_part}{xml_part}{}", sh_quote(target)),
                )
            }
            "kali_hash_identify_crack" => {
                let Some(hash_val) = arguments
                    .get("hash_value")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("hash_value is required"));
                };
                let wl = arguments
                    .get("wordlist")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let py = format!(
                    r#"python3 - <<'PY'
import hashlib, json, re

h = {h_json}.strip()
wl = {wl_json}.strip()
hex_only = bool(re.fullmatch(r"[0-9a-fA-F]+", h))
candidates = []
if hex_only:
    candidates = {{32: ["md5"], 40: ["sha1"], 64: ["sha256"], 128: ["sha512"]}}.get(len(h), [])
elif h.startswith("$2a$") or h.startswith("$2b$") or h.startswith("$2y$"):
    candidates = ["bcrypt"]
elif h.startswith("$6$"):
    candidates = ["sha512crypt"]
elif h.startswith("$5$"):
    candidates = ["sha256crypt"]

matched = None
if wl and candidates and candidates[0] in ("md5", "sha1", "sha256", "sha512"):
    algo = candidates[0]
    target = h.lower()
    try:
        with open(wl, "r", encoding="utf-8", errors="ignore") as f:
            for i, line in enumerate(f):
                if i >= 20000:
                    break
                word = line.rstrip("\r\n")
                if getattr(hashlib, algo)(word.encode()).hexdigest() == target:
                    matched = word
                    break
    except Exception as e:
        print(json.dumps({{"candidates": candidates, "error": str(e)}}))
        raise SystemExit(0)

print(json.dumps({{"hash_len": len(h), "candidates": candidates, "cracked": matched is not None, "plaintext": matched}}, ensure_ascii=False, indent=2))
PY"#,
                    h_json = serde_json::to_string(hash_val).unwrap_or_default(),
                    wl_json = serde_json::to_string(wl).unwrap_or_default(),
                );
                ("hash_identify_crack", py)
            }
            "kali_binary_triage" => {
                let Some(bin) = arguments
                    .get("binary_path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("binary_path is required"));
                };
                let norm = normalize_linux_cwd(bin);
                let q = sh_quote(&norm);
                let filter = arguments
                    .get("string_filter")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let str_cmd = if let Some(pat) = filter {
                    format!("strings -n 4 {q} | grep -E -i {} | head -n 80", sh_quote(pat))
                } else {
                    format!("strings -n 5 {q} | head -n 80")
                };
                let script = format!(
                    "echo '=== FILE ==='; file {q}; \
                     echo '=== CHECKSEC ==='; (command -v checksec >/dev/null 2>&1 && checksec --file={q}) || (command -v readelf >/dev/null 2>&1 && readelf -lW {q} | grep -E 'GNU_STACK|GNU_RELRO|INTERP'); \
                     echo '=== ELF HEADERS ==='; command -v readelf >/dev/null 2>&1 && readelf -hS {q} | head -n 60; \
                     echo '=== STRINGS ==='; {str_cmd}"
                );
                ("binary_triage", script)
            }
            "kali_disasm_symbols" => {
                let Some(bin) = arguments
                    .get("binary_path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("binary_path is required"));
                };
                let norm = normalize_linux_cwd(bin);
                let q = sh_quote(&norm);
                let func = arguments
                    .get("function")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let disasm_part = if let Some(f) = func {
                    format!(
                        "echo '=== DISASM {} ==='; objdump -d -M intel --disassemble={} {q} | head -n 160",
                        f,
                        sh_quote(f)
                    )
                } else {
                    format!("echo '=== PLT/GOT ==='; readelf -rW {q} | head -n 80")
                };
                let script = format!(
                    "echo '=== SYMBOLS ==='; (nm -C --defined-only {q} 2>/dev/null || readelf -sW {q}) | head -n 120; {disasm_part}"
                );
                ("disasm_symbols", script)
            }
            "kali_gdb_batch_probe" => {
                let Some(bin) = arguments
                    .get("binary_path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("binary_path is required"));
                };
                let norm = normalize_linux_cwd(bin);
                let cmds: Vec<String> = arguments
                    .get("commands")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(ToString::to_string)
                            .collect()
                    })
                    .filter(|v: &Vec<String>| !v.is_empty())
                    .unwrap_or_else(|| vec!["info functions".to_string(), "info files".to_string()]);
                let mut ex_flags = String::new();
                for c in cmds.iter().take(12) {
                    ex_flags.push_str(&format!(" -ex {}", sh_quote(c)));
                }
                let script = format!(
                    "if command -v gdb >/dev/null 2>&1; then gdb -q -batch{ex_flags} {}; else echo 'gdb not installed'; exit 127; fi",
                    sh_quote(&norm)
                );
                ("gdb_batch_probe", script)
            }
            "kali_python_poc_run" => {
                let script_path = arguments
                    .get("script_path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let code = arguments
                    .get("code")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let extra_args: String = arguments
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(sh_quote)
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
                let cmd = if let Some(sp) = script_path {
                    format!("python3 {} {extra_args}", sh_quote(&normalize_linux_cwd(sp)))
                } else if let Some(c) = code {
                    format!("python3 -c {} {extra_args}", sh_quote(c))
                } else {
                    return Ok(text_err("either `script_path` or `code` is required"));
                };
                ("python_poc_run", cmd)
            }
            "kali_artifact_extract" => {
                let Some(fp) = arguments
                    .get("file_path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Ok(text_err("file_path is required"));
                };
                let norm = normalize_linux_cwd(fp);
                let q = sh_quote(&norm);
                let mode = arguments
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("auto");
                let script = match mode {
                    "exif" => format!("file {q}; command -v exiftool >/dev/null 2>&1 && exiftool {q}"),
                    "binwalk" => format!("file {q}; command -v binwalk >/dev/null 2>&1 && binwalk {q}"),
                    "pcap" => format!("file {q}; command -v tshark >/dev/null 2>&1 && tshark -r {q} -q -z io,phs 2>/dev/null | head -n 60"),
                    _ => format!(
                        "echo '=== FILE ==='; file {q}; \
                         if command -v exiftool >/dev/null 2>&1; then echo '=== EXIF ==='; exiftool {q} | head -n 40; fi; \
                         if command -v binwalk >/dev/null 2>&1; then echo '=== BINWALK ==='; binwalk {q} | head -n 40; fi"
                    ),
                };
                ("artifact_extract", script)
            }
            "kali_net_diag" => {
                let target = arguments
                    .get("target")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("");
                let check = arguments
                    .get("check")
                    .and_then(Value::as_str)
                    .unwrap_or("all");
                let mut parts = Vec::new();
                if matches!(check, "all" | "sockets") {
                    parts.push("echo '=== SOCKETS ==='; (command -v ss >/dev/null 2>&1 && ss -tuln | head -n 40) || true".to_string());
                }
                if !target.is_empty() && matches!(check, "all" | "dns") {
                    let host = target
                        .trim_start_matches("http://")
                        .trim_start_matches("https://")
                        .split('/')
                        .next()
                        .unwrap_or(target)
                        .split(':')
                        .next()
                        .unwrap_or(target);
                    parts.push(format!(
                        "echo '=== DNS ==='; (command -v dig >/dev/null 2>&1 && dig +short {}) || getent hosts {} || true",
                        sh_quote(host),
                        sh_quote(host)
                    ));
                }
                if !target.is_empty() && matches!(check, "all" | "http") {
                    let url = if target.starts_with("http://") || target.starts_with("https://") {
                        target.to_string()
                    } else {
                        format!("http://{target}")
                    };
                    parts.push(format!(
                        "echo '=== HTTP ==='; curl -sSI --max-time 8 {} | head -n 20",
                        sh_quote(&url)
                    ));
                }
                if parts.is_empty() {
                    parts.push("ip -brief addr 2>/dev/null || hostname -I || true".to_string());
                }
                ("net_diag", parts.join("; "))
            }
            other => return Ok(text_err(format!("Unknown kali_mcp tool: {other}"))),
        };

        let linux_cwd = cwd.map(normalize_linux_cwd);
        match self.run_in_kali(&script, linux_cwd.as_deref(), timeout).await {
            Ok((code, stdout, stderr)) => {
                let combined = if stderr.trim().is_empty() {
                    stdout
                } else if stdout.trim().is_empty() {
                    stderr
                } else {
                    format!("{stdout}\n--- stderr ---\n{stderr}")
                };
                Ok(text_ok(json!({
                    "mcp_server": "kali_mcp",
                    "tool": tool_name,
                    "label": label,
                    "wsl_distro": self.effective_distro(),
                    "permission_ceiling": ceiling.as_str(),
                    "exit_code": code,
                    "output": cap_text(&combined, GLOBAL_MCP_CAPTURE_GUARD_BYTES),
                })))
            }
            Err(err) => Ok(text_err(err)),
        }
    }
}

fn normalize_linux_cwd(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('/') {
        return trimmed.to_string();
    }
    let normalized = trimmed.replace('\\', "/");
    if let Some(rest) = normalized
        .strip_prefix("//wsl.localhost/")
        .or_else(|| normalized.strip_prefix("//wsl$/"))
    {
        if let Some(idx) = rest.find('/') {
            return rest[idx..].to_string();
        }
    }
    let p = Path::new(trimmed);
    let s = p.to_string_lossy().replace('\\', "/");
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        return format!("/mnt/{drive}{}", &s[2..]);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kali_mcp_exposes_exact_15_v065_tools() {
        let srv = KaliMcpServer::new("kali-linux", 60);
        let tools = srv.list_tools();
        assert_eq!(tools.len(), 15, "v0.6.5 kali-mcp must expose 15 canonical tools");
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        for expected in [
            "kali_host_exec",
            "kali_web_fingerprint",
            "kali_dir_fuzz",
            "kali_sqli_three_gate",
            "kali_jwt_cookie_audit",
            "kali_http_raw_replay",
            "kali_port_service_scan",
            "kali_hash_identify_crack",
            "kali_binary_triage",
            "kali_disasm_symbols",
            "kali_gdb_batch_probe",
            "kali_python_poc_run",
            "kali_artifact_extract",
            "kali_net_diag",
            "kali_env_capabilities",
        ] {
            assert!(names.contains(&expected), "missing kali tool: {expected}");
        }
    }

    #[tokio::test]
    async fn kali_mcp_enforces_read_only_permission_ceiling() {
        let srv = KaliMcpServer::new("kali-linux", 30);
        srv.set_host_context(Some(HostExecContext::for_wsl(
            "kali-linux",
            "C:\\ws",
            "/mnt/c/ws",
            PermissionCeiling::ReadOnly,
        )));
        let res = srv
            .call_tool("kali_python_poc_run", json!({ "code": "print(1)" }))
            .await
            .expect("call_tool result");
        assert!(res.is_error, "ReadOnly ceiling must reject script execution");
        let msg = res.content.first().and_then(|c| c.text.as_deref()).unwrap_or("");
        assert!(msg.contains("PermissionCeiling(read_only)"));
    }

    #[tokio::test]
    async fn kali_mcp_native_http_replay_and_fingerprint_bypass_wsl_spawn() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server_task = tokio::spawn(async move {
            for _ in 0..4 {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut req_buf = [0u8; 1024];
                    let n = sock.read(&mut req_buf).await.unwrap_or(0);
                    let req_str = String::from_utf8_lossy(&req_buf[..n]);
                    let resp = if req_str.starts_with("GET /robots.txt") {
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 25\r\nConnection: close\r\n\r\nUser-agent: *\nDisallow: /"
                    } else if req_str.starts_with("GET /sitemap.xml") {
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    } else {
                        "HTTP/1.1 200 OK\r\nServer: SpringBoot-Mock\r\nContent-Type: text/html\r\nContent-Length: 42\r\nConnection: close\r\n\r\n<html><title>Mock Lab</title>ok</html>\n   "
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                }
            }
        });

        let srv = KaliMcpServer::new("nonexistent-wsl-distro-for-test", 30);
        let url = format!("http://{addr}/");
        let replay = srv
            .call_tool("kali_http_raw_replay", json!({ "url": url }))
            .await
            .expect("replay");
        assert!(!replay.is_error, "native http replay must succeed without WSL");
        let replay_txt = replay.content.first().and_then(|c| c.text.as_deref()).unwrap_or("");
        assert!(replay_txt.contains("native_rust_http"));
        assert!(replay_txt.contains("SpringBoot-Mock"));

        let fp = srv
            .call_tool("kali_web_fingerprint", json!({ "url": format!("http://{addr}/") }))
            .await
            .expect("fingerprint");
        assert!(!fp.is_error, "native fingerprint must succeed without WSL");
        let fp_txt = fp.content.first().and_then(|c| c.text.as_deref()).unwrap_or("");
        assert!(fp_txt.contains("Mock Lab"));
        assert!(fp_txt.contains("Disallow: /"));

        server_task.abort();
    }
}
