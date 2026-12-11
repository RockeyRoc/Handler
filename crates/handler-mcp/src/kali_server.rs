use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use handler_runner::hidden_command;
use serde_json::{json, Value};

use crate::builtin::{text_err, text_ok, BuiltinMcpServer};
use crate::error::McpResult;
use crate::hub::GLOBAL_MCP_CAPTURE_GUARD_BYTES;
use crate::protocol::{McpCallResult, McpToolInfo};

/// Native Rust Kali Linux MCP server (`kali_mcp`) executing real WSL2 Kali toolchain binaries
/// with bounded timeouts, UTF-8 safe decoding, and global Capture Guard truncation.
#[derive(Debug, Clone)]
pub struct KaliMcpServer {
    wsl_distro: String,
    default_timeout_secs: u64,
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
            default_timeout_secs: default_timeout_secs.clamp(15, 300),
        }
    }

    pub fn distro(&self) -> &str {
        &self.wsl_distro
    }

    async fn run_in_kali(
        &self,
        bash_script: &str,
        cwd_linux: Option<&str>,
        timeout_secs: Option<u64>,
    ) -> Result<(i32, String, String), String> {
        let secs = timeout_secs
            .unwrap_or(self.default_timeout_secs)
            .clamp(5, 300);
        let wrapped = if let Some(dir) = cwd_linux.map(str::trim).filter(|s| !s.is_empty()) {
            let escaped = dir.replace('\'', "'\\''");
            format!("cd '{escaped}' 2>/dev/null || true; {bash_script}")
        } else {
            bash_script.to_string()
        };

        let mut cmd = if cfg!(windows) {
            let mut c = hidden_command("wsl.exe");
            c.args(["-d", &self.wsl_distro, "--", "bash", "-lc", &wrapped]);
            c
        } else {
            let mut c = hidden_command("bash");
            c.args(["-lc", &wrapped]);
            c
        };
        cmd.stdin(std::process::Stdio::null());

        match tokio::time::timeout(Duration::from_secs(secs), cmd.output()).await {
            Ok(Ok(out)) => {
                let code = out.status.code().unwrap_or(-1);
                let stdout = String::from_utf8_lossy(&out.stdout).to_string();
                let stderr = String::from_utf8_lossy(&out.stderr).to_string();
                Ok((code, stdout, stderr))
            }
            Ok(Err(e)) => Err(format!("failed to invoke Kali WSL `{}`: {e}", self.wsl_distro)),
            Err(_) => Err(format!("Kali MCP command timed out after {secs}s")),
        }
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

#[async_trait]
impl BuiltinMcpServer for KaliMcpServer {
    fn name(&self) -> &str {
        "kali_mcp"
    }

    fn list_tools(&self) -> Vec<McpToolInfo> {
        vec![
            McpToolInfo {
                name: "kali_list_tools".to_string(),
                description: "Inspect available security and analysis CLI tools installed inside the configured WSL2 Kali Linux environment.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {}
                }),
            },
            McpToolInfo {
                name: "kali_http_request".to_string(),
                description: "Send a structured HTTP request via Kali curl (supports custom method, headers, cookies, request body, redirect follow, and UTF-8 safe response preview).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Target HTTP/HTTPS URL." },
                        "method": { "type": "string", "description": "HTTP method (GET, POST, PUT, OPTIONS, HEAD). Default GET." },
                        "headers": {
                            "type": "array",
                            "items": { "type": "string" },
                            "description": "Optional headers like ['Cookie: JSESSIONID=...', 'Authorization: Bearer ...']."
                        },
                        "data": { "type": "string", "description": "Optional request body." },
                        "follow_redirects": { "type": "boolean", "description": "Follow 3xx redirects (-L). Default false." },
                        "save_to": { "type": "string", "description": "Optional relative/absolute Linux path to save raw body." }
                    },
                    "required": ["url"]
                }),
            },
            McpToolInfo {
                name: "kali_nmap_scan".to_string(),
                description: "Run an authorized nmap port/service discovery scan inside Kali Linux.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "target": { "type": "string", "description": "Target hostname or IP." },
                        "ports": { "type": "string", "description": "Optional port range, e.g. '80,443,8080' or '1-1000'." },
                        "flags": { "type": "string", "description": "Optional nmap flags (default '-Pn -sV -T4 --top-ports 200 --open')." },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["target"]
                }),
            },
            McpToolInfo {
                name: "kali_web_dir_scan".to_string(),
                description: "Run web directory/endpoint discovery inside Kali Linux using ffuf or gobuster (automatically chooses whichever is installed).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Base target URL, e.g. http://target/." },
                        "wordlist": { "type": "string", "description": "Wordlist path in Kali (default /usr/share/wordlists/dirb/common.txt)." },
                        "extensions": { "type": "string", "description": "Optional extensions like 'php,txt,bak,zip'." },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["url"]
                }),
            },
            McpToolInfo {
                name: "kali_web_fingerprint".to_string(),
                description: "Fingerprint a web application stack, headers, robots.txt, and common metadata endpoints inside Kali Linux using whatweb/curl.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Target web URL." }
                    },
                    "required": ["url"]
                }),
            },
            McpToolInfo {
                name: "kali_sqlmap_check".to_string(),
                description: "Run a non-interactive sqlmap verification inside Kali Linux (`sqlmap --batch`) against an authorized target URL.".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "Target URL with parameter." },
                        "data": { "type": "string", "description": "Optional POST data." },
                        "cookie": { "type": "string", "description": "Optional Cookie header value." },
                        "extra_args": { "type": "string", "description": "Optional extra sqlmap flags (e.g. '--dbs --level=2')." },
                        "timeout_secs": { "type": "integer" }
                    },
                    "required": ["url"]
                }),
            },
            McpToolInfo {
                name: "kali_exec".to_string(),
                description: "Execute any installed Kali Linux CLI tool directly inside WSL2 Kali (e.g. jwt_tool, nikto, hydra, john, binwalk, exiftool, strings, tshark, radare2, gdb, python3).".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "command": { "type": "string", "description": "Command line to execute in Kali bash." },
                        "workdir": { "type": "string", "description": "Optional Linux working directory." },
                        "timeout_secs": { "type": "integer", "description": "Optional timeout in seconds (default 90, max 300)." }
                    },
                    "required": ["command"]
                }),
            },
        ]
    }

    async fn call_tool(&self, tool_name: &str, arguments: Value) -> McpResult<McpCallResult> {
        let cwd = arguments.get("workdir").and_then(Value::as_str);
        let timeout = arguments.get("timeout_secs").and_then(Value::as_u64);

        let (label, script) = match tool_name {
            "kali_list_tools" => (
                "list_tools",
                "for b in nmap ffuf gobuster dirb nikto whatweb sqlmap hydra john hashcat jwt_tool nuclei curl python3 binwalk exiftool strings tshark gdb radare2; do command -v $b >/dev/null 2>&1 && echo \"OK:$b:$(command -v $b)\" || echo \"MISSING:$b\"; done; test -f /usr/share/mcp-kali-server/server.py && echo 'MCP_KALI_SERVER:present' || echo 'MCP_KALI_SERVER:absent'".to_string(),
            ),
            "kali_http_request" => {
                let Some(url) = arguments.get("url").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
                    return Ok(text_err("url is required"));
                };
                let method = arguments.get("method").and_then(Value::as_str).unwrap_or("GET").trim();
                let follow = arguments.get("follow_redirects").and_then(Value::as_bool).unwrap_or(false);
                let mut cmd = format!("curl -sS -i --max-time 25 --compressed -X {}", sh_quote(method));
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
                if let Some(save) = arguments.get("save_to").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                    cmd.push_str(&format!(" -o {} -D -", sh_quote(save)));
                }
                cmd.push(' ');
                cmd.push_str(&sh_quote(url));
                ("curl", cmd)
            }
            "kali_nmap_scan" => {
                let Some(target) = arguments.get("target").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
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
                ("nmap", format!("nmap {flags} {port_part}{}", sh_quote(target)))
            }
            "kali_web_dir_scan" => {
                let Some(url) = arguments.get("url").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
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
                     if command -v ffuf >/dev/null 2>&1 && [ -f \"$WL\" ]; then ffuf -u {fuzz} -w \"$WL\" {ext_ffuf} -mc 200,204,301,302,307,401,403 -t 30 -maxtime 45 -s; \
                     elif command -v gobuster >/dev/null 2>&1 && [ -f \"$WL\" ]; then gobuster dir -u {u} -w \"$WL\" {ext_gob} -q --no-error -t 25; \
                     else for p in robots.txt sitemap.xml .git/config .env admin login api swagger.json actuator/health backup.zip www.zip; do code=$(curl -sS -o /dev/null -w '%{{http_code}}' --max-time 6 \"{b}/$p\"); echo \"$code /$p\"; done; fi",
                    wl = sh_quote(wl),
                    fuzz = sh_quote(&format!("{base_url}/FUZZ")),
                    u = sh_quote(base_url),
                    b = base_url.replace('"', ""),
                );
                ("dir_scan", script)
            }
            "kali_web_fingerprint" => {
                let Some(url) = arguments.get("url").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
                    return Ok(text_err("url is required"));
                };
                let base = url.trim_end_matches('/');
                let script = format!(
                    "echo '=== HEADERS ==='; curl -sSI --max-time 12 {u}; \
                     if command -v whatweb >/dev/null 2>&1; then echo '=== WHATWEB ==='; whatweb --color=never -a 1 {u}; fi; \
                     echo '=== ROBOTS ==='; curl -sS --max-time 8 {r} | head -c 1500",
                    u = sh_quote(url),
                    r = sh_quote(&format!("{base}/robots.txt")),
                );
                ("fingerprint", script)
            }
            "kali_sqlmap_check" => {
                let Some(url) = arguments.get("url").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
                    return Ok(text_err("url is required"));
                };
                let mut cmd = format!("sqlmap -u {} --batch --disable-coloring", sh_quote(url));
                if let Some(d) = arguments.get("data").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    cmd.push_str(&format!(" --data={}", sh_quote(d)));
                }
                if let Some(c) = arguments.get("cookie").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    cmd.push_str(&format!(" --cookie={}", sh_quote(c)));
                }
                if let Some(ex) = arguments.get("extra_args").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    cmd.push(' ');
                    cmd.push_str(ex);
                }
                ("sqlmap", cmd)
            }
            "kali_exec" => {
                let Some(command) = arguments.get("command").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
                    return Ok(text_err("command is required"));
                };
                ("kali_exec", command.to_string())
            }
            other => return Ok(text_err(format!("Unknown kali_mcp tool: {other}"))),
        };

        // Translate Windows \\wsl.localhost\<distro>\... cwd if passed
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
                    "wsl_distro": self.wsl_distro,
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
    // Windows drive path e.g. C:/Workspaces/... -> /mnt/c/Workspaces/...
    let p = Path::new(trimmed);
    let s = p.to_string_lossy().replace('\\', "/");
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        return format!("/mnt/{drive}{}", &s[2..]);
    }
    s
}
