use std::env;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine;
use chrono::Utc;
use handler_core::{hidden_std_command, WindowsShellKind};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::backend::{ExecutionOutput, ExecutionRequest, ShellBackend};
use crate::error::{RunnerError, RunnerResult};
use crate::guard::check_command_safety;
use crate::process::hidden_command;
use crate::spill::{append_audit_log, spill_if_needed, AuditLogEntry};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowsShellAvailability {
    pub kind: WindowsShellKind,
    pub id: String,
    pub label: String,
    pub installed: bool,
    pub binary_path: Option<String>,
    pub install_hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WslDistroProbe {
    pub name: String,
    pub state: String,
    pub version: u32,
    pub is_running: bool,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WslProbeReport {
    pub wsl_available: bool,
    pub distros: Vec<WslDistroProbe>,
    pub error: Option<String>,
}

/// Returns `true` only when `connect_on_launch` is enabled AND the distro is already running.
/// Handler must never cold-start a stopped WSL distro during startup.
pub fn should_connect_on_launch(connect_on_launch: bool, distro_running: bool) -> bool {
    connect_on_launch && distro_running
}

pub fn encode_powershell_utf16le_base64(script: &str) -> String {
    let mut bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Decodes `wsl.exe` UTF-16LE (or UTF-8) stdout reliably while stripping BOM and NUL characters.
pub fn decode_wsl_output(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let looks_utf16le = (bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE)
        || (bytes.len() >= 4 && bytes[1] == 0 && bytes[3] == 0);
    if looks_utf16le {
        let start = if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
            2
        } else {
            0
        };
        let mut units = Vec::with_capacity((bytes.len() - start) / 2);
        for chunk in bytes[start..].chunks_exact(2) {
            let u = u16::from_le_bytes([chunk[0], chunk[1]]);
            if u != 0 {
                units.push(u);
            }
        }
        return String::from_utf16_lossy(&units)
            .trim_start_matches('\u{feff}')
            .to_string();
    }
    String::from_utf8_lossy(bytes)
        .replace('\0', "")
        .trim_start_matches('\u{feff}')
        .to_string()
}

pub fn is_filtered_wsl_distro(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    low.is_empty() || low.starts_with("docker-desktop")
}

/// Parses `wsl.exe -l -q` lines, excluding `docker-desktop*` internal distros.
pub fn parse_wsl_list_quiet(raw: &str) -> Vec<String> {
    raw.lines()
        .map(|l| l.trim().trim_start_matches('*').trim())
        .filter(|name| !is_filtered_wsl_distro(name))
        .map(ToString::to_string)
        .collect()
}

/// Parses `wsl.exe -l -v` table rows, excluding `docker-desktop*` internal distros.
pub fn parse_wsl_list_verbose(raw: &str) -> Vec<WslDistroProbe> {
    let mut out = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let is_default = trimmed.starts_with('*');
        let cleaned = trimmed.trim_start_matches('*').trim();
        let parts: Vec<&str> = cleaned.split_whitespace().collect();
        if parts.is_empty() {
            continue;
        }
        if idx == 0 && parts[0].eq_ignore_ascii_case("NAME") {
            continue;
        }
        // Handle headers or localized headers where last token is VERSION (not a number)
        let version = match parts.last().and_then(|v| v.parse::<u32>().ok()) {
            Some(v) => v,
            None => continue,
        };
        if parts.len() < 3 {
            continue;
        }
        let state = parts[parts.len() - 2].to_string();
        let name = parts[..parts.len() - 2].join(" ");
        if is_filtered_wsl_distro(&name) {
            continue;
        }
        let is_running = state.eq_ignore_ascii_case("running") || state.contains("正在运行");
        out.push(WslDistroProbe {
            name,
            state,
            version,
            is_running,
            is_default,
        });
    }
    out
}

/// Enumerates installed WSL distros on Windows without ever starting stopped distros.
pub fn probe_wsl_distros() -> WslProbeReport {
    if !cfg!(windows) {
        return WslProbeReport {
            wsl_available: false,
            distros: Vec::new(),
            error: None,
        };
    }
    match hidden_std_command("wsl.exe").args(["-l", "-v"]).output() {
        Ok(out) if out.status.success() => {
            let decoded = decode_wsl_output(&out.stdout);
            let mut distros = parse_wsl_list_verbose(&decoded);
            if distros.is_empty() {
                if let Ok(q_out) = hidden_std_command("wsl.exe").args(["-l", "-q"]).output() {
                    if q_out.status.success() {
                        for name in parse_wsl_list_quiet(&decode_wsl_output(&q_out.stdout)) {
                            distros.push(WslDistroProbe {
                                name,
                                state: "Stopped".to_string(),
                                version: 2,
                                is_running: false,
                                is_default: false,
                            });
                        }
                    }
                }
            }
            WslProbeReport {
                wsl_available: true,
                distros,
                error: None,
            }
        }
        Ok(out) => {
            let err_msg = decode_wsl_output(&out.stderr);
            let msg = if err_msg.trim().is_empty() {
                decode_wsl_output(&out.stdout)
            } else {
                err_msg
            };
            WslProbeReport {
                wsl_available: false,
                distros: Vec::new(),
                error: Some(msg.trim().to_string()),
            }
        }
        Err(e) => WslProbeReport {
            wsl_available: false,
            distros: Vec::new(),
            error: Some(e.to_string()),
        },
    }
}

fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn resolve_powershell_binary() -> Option<PathBuf> {
    if let Some(pwsh) = find_in_path(&["pwsh.exe", "pwsh"]) {
        return Some(pwsh);
    }
    if let Some(pf) = env::var_os("ProgramFiles") {
        let p = PathBuf::from(pf).join("PowerShell").join("7").join("pwsh.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(ps) = find_in_path(&["powershell.exe", "powershell"]) {
        return Some(ps);
    }
    if let Some(sys_root) = env::var_os("SystemRoot") {
        let p = PathBuf::from(sys_root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn resolve_cmd_binary() -> Option<PathBuf> {
    if let Some(cmd) = find_in_path(&["cmd.exe"]) {
        return Some(cmd);
    }
    if let Some(sys_root) = env::var_os("SystemRoot") {
        let p = PathBuf::from(sys_root).join("System32").join("cmd.exe");
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn resolve_git_bash_binary() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = env::var_os(env_key) {
            candidates.push(PathBuf::from(base).join("Git").join("bin").join("bash.exe"));
        }
    }
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(local)
                .join("Programs")
                .join("Git")
                .join("bin")
                .join("bash.exe"),
        );
    }
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let low = dir.to_string_lossy().to_ascii_lowercase();
            // Skip Windows\System32\bash.exe legacy WSL launcher
            if low.contains("system32") {
                continue;
            }
            let b = dir.join("bash.exe");
            if b.is_file() {
                candidates.push(b);
            }
            if low.ends_with("\\git\\cmd") || low.ends_with("/git/cmd") {
                if let Some(parent) = dir.parent() {
                    candidates.push(parent.join("bin").join("bash.exe"));
                }
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

pub fn detect_windows_shells() -> Vec<WindowsShellAvailability> {
    let ps = resolve_powershell_binary();
    let cmd = resolve_cmd_binary();
    let git_bash = resolve_git_bash_binary();

    vec![
        WindowsShellAvailability {
            kind: WindowsShellKind::PowerShell,
            id: "power_shell".to_string(),
            label: "PowerShell".to_string(),
            installed: ps.is_some() || cfg!(windows),
            binary_path: ps.map(|p| p.display().to_string()),
            install_hint: "Windows 内置 PowerShell / PowerShell 7 (pwsh.exe)".to_string(),
        },
        WindowsShellAvailability {
            kind: WindowsShellKind::Cmd,
            id: "cmd".to_string(),
            label: "命令提示符".to_string(),
            installed: cmd.is_some() || cfg!(windows),
            binary_path: cmd.map(|p| p.display().to_string()),
            install_hint: "Windows 内置 cmd.exe (chcp 65001 UTF-8)".to_string(),
        },
        WindowsShellAvailability {
            kind: WindowsShellKind::GitBash,
            id: "git_bash".to_string(),
            label: "git bash".to_string(),
            installed: git_bash.is_some(),
            binary_path: git_bash.map(|p| p.display().to_string()),
            install_hint: "请安装 Git for Windows (%ProgramFiles%\\Git\\bin\\bash.exe)"
                .to_string(),
        },
    ]
}

/// Native Windows shell execution backend (`PowerShell` / `CMD` / `Git Bash`).
#[derive(Debug, Clone)]
pub struct WindowsShellExecutor {
    pub kind: WindowsShellKind,
}

impl WindowsShellExecutor {
    pub fn new(kind: WindowsShellKind) -> Self {
        Self { kind }
    }
}

#[async_trait]
impl ShellBackend for WindowsShellExecutor {
    fn name(&self) -> &'static str {
        match self.kind {
            WindowsShellKind::PowerShell => "windows_powershell",
            WindowsShellKind::Cmd => "windows_cmd",
            WindowsShellKind::GitBash => "windows_git_bash",
        }
    }

    async fn execute(&self, req: &ExecutionRequest) -> RunnerResult<ExecutionOutput> {
        check_command_safety(&req.command)?;
        std::fs::create_dir_all(&req.scratch_dir).map_err(|source| RunnerError::Io {
            path: req.scratch_dir.clone(),
            source,
        })?;
        std::fs::create_dir_all(&req.artifacts_dir).map_err(|source| RunnerError::Io {
            path: req.artifacts_dir.clone(),
            source,
        })?;

        let (mut cmd, stdin_script): (Command, Option<String>) = match self.kind {
            WindowsShellKind::PowerShell => {
                let bin = resolve_powershell_binary()
                    .unwrap_or_else(|| PathBuf::from("powershell.exe"));
                let full_script = format!(
                    "[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false)\n\
                     [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n\
                     $OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n\
                     {}",
                    req.command
                );
                let encoded = encode_powershell_utf16le_base64(&full_script);
                let mut c = hidden_command(bin);
                c.args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded])
                    .current_dir(&req.scratch_dir);
                (c, None)
            }
            WindowsShellKind::Cmd => {
                let bin = resolve_cmd_binary().unwrap_or_else(|| PathBuf::from("cmd.exe"));
                let mut c = hidden_command(bin);
                let clean_cmd = req.command.replace("\r\n", " & ").replace('\n', " & ");
                c.args(["/Q", "/C", &format!("chcp 65001 >nul && {clean_cmd}")])
                    .current_dir(&req.scratch_dir);
                (c, None)
            }
            WindowsShellKind::GitBash => {
                let bin = resolve_git_bash_binary().ok_or_else(|| {
                    RunnerError::InvalidBackend(
                        "Git Bash 未安装（未在 %ProgramFiles%\\Git\\bin\\bash.exe 或 PATH 中找到）"
                            .to_string(),
                    )
                })?;
                let mut c = hidden_command(bin);
                c.arg("-s")
                    .env("LANG", "C.UTF-8")
                    .env("LC_ALL", "C.UTF-8")
                    .current_dir(&req.scratch_dir);
                let mut normalized = req.command.replace("\r\n", "\n");
                if !normalized.ends_with('\n') {
                    normalized.push('\n');
                }
                (c, Some(normalized))
            }
        };

        if stdin_script.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }
        cmd.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let start = Instant::now();
        let mut child = cmd.spawn().map_err(|source| RunnerError::SpawnFailed {
            command: req.command.clone(),
            source,
        })?;

        let stdin_task = if let Some(script) = stdin_script {
            let mut stdin_pipe = child.stdin.take();
            Some(tokio::spawn(async move {
                if let Some(mut pipe) = stdin_pipe.take() {
                    let _ = pipe.write_all(script.as_bytes()).await;
                    let _ = pipe.shutdown().await;
                    drop(pipe);
                }
            }))
        } else {
            None
        };

        let mut stdout_pipe = child.stdout.take();
        let mut stderr_pipe = child.stderr.take();
        let stdout_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(ref mut pipe) = stdout_pipe {
                let _ = pipe.read_to_end(&mut buf).await;
            }
            buf
        });
        let stderr_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(ref mut pipe) = stderr_pipe {
                let _ = pipe.read_to_end(&mut buf).await;
            }
            buf
        });

        let timeout_dur = Duration::from_secs(req.timeout_secs.max(1));
        let mut timed_out = false;
        let mut exit_code: Option<i32> = None;

        match tokio::time::timeout(timeout_dur, child.wait()).await {
            Ok(Ok(status)) => exit_code = status.code(),
            Ok(Err(source)) => {
                if let Some(ref t) = stdin_task {
                    t.abort();
                }
                stdout_task.abort();
                stderr_task.abort();
                return Err(RunnerError::SpawnFailed {
                    command: req.command.clone(),
                    source,
                });
            }
            Err(_) => {
                timed_out = true;
                let _ = child.kill().await;
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                if let Some(ref t) = stdin_task {
                    t.abort();
                }
                stdout_task.abort();
                stderr_task.abort();
            }
        }

        let (stdout_bytes, stderr_bytes) = if timed_out {
            (Vec::new(), Vec::new())
        } else {
            if let Some(t) = stdin_task {
                let _ = t.await;
            }
            (
                stdout_task.await.unwrap_or_default(),
                stderr_task.await.unwrap_or_default(),
            )
        };

        let duration_ms = start.elapsed().as_millis() as u64;
        let out_str = String::from_utf8_lossy(&stdout_bytes);
        let err_str = String::from_utf8_lossy(&stderr_bytes);
        let mut combined = String::new();
        if !out_str.is_empty() {
            combined.push_str(&out_str);
        }
        if !err_str.is_empty() {
            if !combined.is_empty() && !combined.ends_with('\n') {
                combined.push('\n');
            }
            combined.push_str("[stderr]\n");
            combined.push_str(&err_str);
        }
        if timed_out {
            if !combined.is_empty() && !combined.ends_with('\n') {
                combined.push('\n');
            }
            combined.push_str(&format!(
                "[timed out after {}s and killed]\n",
                req.timeout_secs
            ));
        }

        let run_artifacts_dir = req.artifacts_dir.join(&req.run_id);
        let log_filename = format!(
            "{}.log",
            sanitize_log_name(&req.action_id)
        );
        let spill = spill_if_needed(
            &combined,
            req.max_inline_bytes,
            &run_artifacts_dir,
            &log_filename,
        )?;
        let artifact_str = spill
            .full_output_path
            .as_ref()
            .map(|p| p.display().to_string());

        let audit_entry = AuditLogEntry {
            timestamp: Utc::now().to_rfc3339(),
            run_id: req.run_id.clone(),
            action_id: req.action_id.clone(),
            backend: self.name().to_string(),
            cwd: req.scratch_dir.display().to_string(),
            command: req.command.clone(),
            exit_code,
            timed_out,
            duration_ms,
            total_bytes: spill.total_bytes,
            truncated: spill.truncated,
            artifact_path: artifact_str,
        };
        append_audit_log(&req.artifacts_dir, &audit_entry)?;

        Ok(ExecutionOutput {
            backend: self.name().to_string(),
            exit_code,
            timed_out,
            duration_ms,
            inline_stdout_stderr: spill.inline_output,
            artifact_path: spill.full_output_path,
            total_bytes: spill.total_bytes,
            truncated: spill.truncated,
        })
    }
}

fn sanitize_log_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "action".to_string()
    } else {
        out
    }
}

pub fn is_wsl_distro_usable(distro: &str) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let report = probe_wsl_distros();
    if !report.wsl_available {
        return false;
    }
    let trimmed = distro.trim();
    if trimmed.is_empty() {
        return !report.distros.is_empty();
    }
    report
        .distros
        .iter()
        .any(|d| d.name.eq_ignore_ascii_case(trimmed))
}
