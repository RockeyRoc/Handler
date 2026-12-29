use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{SystemTime, UNIX_EPOCH};

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

use base64::Engine;
use handler_core::WindowsShellKind;
use handler_gateway::SecretStore;
use handler_runner::{
    resolve_cmd_binary, resolve_git_bash_binary, resolve_powershell_binary, EphemeralAskpass,
    SshAuthMethod,
};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};

use crate::hosts::{
    load_hosts_disk_state, materialize_ssh_spec, resolve_wsl_distro_for_host,
};

const MAX_SCROLLBACK_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostPtyOpenResultDto {
    pub host_id: String,
    pub shell_label: String,
    pub reused: bool,
    pub scrollback_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostPtyOutputEvent {
    pub host_id: String,
    pub data_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostPtyExitEvent {
    pub host_id: String,
    pub message: String,
}

struct HostPtySession {
    shell_label: String,
    master: StdMutex<Box<dyn MasterPty + Send>>,
    writer: StdMutex<Box<dyn Write + Send>>,
    child: StdMutex<Box<dyn Child + Send + Sync>>,
    alive: Arc<AtomicBool>,
    scrollback: Arc<StdMutex<Vec<u8>>>,
    last_activity_secs: Arc<AtomicU64>,
    _askpass_guard: Option<EphemeralAskpass>,
}

#[derive(Default)]
pub struct HostPtyManager {
    sessions: StdMutex<HashMap<String, Arc<HostPtySession>>>,
}

impl HostPtyManager {
    pub fn new() -> Self {
        Self::default()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_or_attach<FO, FE>(
        &self,
        host_id: &str,
        cols: u16,
        rows: u16,
        handler_home: &Path,
        secrets: &dyn SecretStore,
        wsl_distro: &str,
        on_output: FO,
        on_exit: FE,
    ) -> anyhow::Result<HostPtyOpenResultDto>
    where
        FO: Fn(HostPtyOutputEvent) + Send + Sync + 'static,
        FE: Fn(HostPtyExitEvent) + Send + Sync + 'static,
    {
        self.open_scoped_or_attach(
            host_id,
            host_id,
            None,
            None,
            cols,
            rows,
            handler_home,
            secrets,
            wsl_distro,
            on_output,
            on_exit,
        )
    }

    /// Opens or reattaches a scoped PTY session identified by `session_key`.
    /// Supports conversation workspace shells (`cwd = Some(ws_path)`) and interactive
    /// Docker container terminals (`docker_args = Some(vec!["exec", "-it", ...])`).
    #[allow(clippy::too_many_arguments)]
    pub fn open_scoped_or_attach<FO, FE>(
        &self,
        session_key: &str,
        host_id: &str,
        cwd: Option<&Path>,
        docker_args: Option<Vec<String>>,
        cols: u16,
        rows: u16,
        handler_home: &Path,
        secrets: &dyn SecretStore,
        wsl_distro: &str,
        on_output: FO,
        on_exit: FE,
    ) -> anyhow::Result<HostPtyOpenResultDto>
    where
        FO: Fn(HostPtyOutputEvent) + Send + Sync + 'static,
        FE: Fn(HostPtyExitEvent) + Send + Sync + 'static,
    {
        self.open_scoped_or_attach_with_gateway(
            session_key,
            host_id,
            cwd,
            docker_args,
            cols,
            rows,
            handler_home,
            secrets,
            wsl_distro,
            "127.0.0.1:6520",
            on_output,
            on_exit,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_scoped_or_attach_with_gateway<FO, FE>(
        &self,
        session_key: &str,
        host_id: &str,
        cwd: Option<&Path>,
        docker_args: Option<Vec<String>>,
        cols: u16,
        rows: u16,
        handler_home: &Path,
        secrets: &dyn SecretStore,
        wsl_distro: &str,
        gateway_listen: &str,
        on_output: FO,
        on_exit: FE,
    ) -> anyhow::Result<HostPtyOpenResultDto>
    where
        FO: Fn(HostPtyOutputEvent) + Send + Sync + 'static,
        FE: Fn(HostPtyExitEvent) + Send + Sync + 'static,
    {
        let clean_cols = cols.max(40);
        let clean_rows = rows.max(12);

        {
            let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = map.get(session_key).cloned() {
                if existing.alive.load(Ordering::SeqCst) {
                    if let Ok(m) = existing.master.lock() {
                        let _ = m.resize(PtySize {
                            rows: clean_rows,
                            cols: clean_cols,
                            pixel_width: 0,
                            pixel_height: 0,
                        });
                    }
                    let scrollback_b64 = {
                        let buf = existing
                            .scrollback
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        base64::engine::general_purpose::STANDARD.encode(&*buf)
                    };
                    return Ok(HostPtyOpenResultDto {
                        host_id: session_key.to_string(),
                        shell_label: existing.shell_label.clone(),
                        reused: true,
                        scrollback_b64,
                    });
                }
                map.remove(session_key);
            }
        }

        let (shell_label, cmd, askpass_guard) = if let Some(dargs) = docker_args {
            let (lbl, c) = build_docker_pty_command(&dargs);
            (lbl, c, None)
        } else {
            build_pty_command(host_id, cwd, handler_home, secrets, wsl_distro, gateway_listen)?
        };

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: clean_rows,
                cols: clean_cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| anyhow::anyhow!("创建 PTY 会话失败: {e}"))?;

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| anyhow::anyhow!("启动终端进程 `{shell_label}` 失败: {e}"))?;
        drop(pair.slave);

        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| anyhow::anyhow!("打开 PTY 读取通道失败: {e}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| anyhow::anyhow!("打开 PTY 写入通道失败: {e}"))?;

        let alive = Arc::new(AtomicBool::new(true));
        let scrollback = Arc::new(StdMutex::new(Vec::with_capacity(8192)));
        let last_activity_secs = Arc::new(AtomicU64::new(now_epoch_secs()));

        let session = Arc::new(HostPtySession {
            shell_label: shell_label.clone(),
            master: StdMutex::new(pair.master),
            writer: StdMutex::new(writer),
            child: StdMutex::new(child),
            alive: Arc::clone(&alive),
            scrollback: Arc::clone(&scrollback),
            last_activity_secs: Arc::clone(&last_activity_secs),
            _askpass_guard: askpass_guard,
        });

        {
            let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            map.insert(session_key.to_string(), Arc::clone(&session));
        }

        let host_key = session_key.to_string();
        let thread_name = format!(
            "pty-{}",
            session_key
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .take(24)
                .collect::<String>()
        );
        std::thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                // 16KB read buffer -> 4x fewer base64 + Tauri IPC events under heavy CLI/TUI bursts
                let mut buf = [0u8; 16384];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            last_activity_secs.store(now_epoch_secs(), Ordering::Relaxed);
                            let chunk = &buf[..n];
                            {
                                let mut sb = scrollback.lock().unwrap_or_else(|e| e.into_inner());
                                sb.extend_from_slice(chunk);
                                if sb.len() > MAX_SCROLLBACK_BYTES {
                                    let excess = sb.len() - MAX_SCROLLBACK_BYTES;
                                    sb.drain(..excess);
                                }
                            }
                            let data_b64 = base64::engine::general_purpose::STANDARD.encode(chunk);
                            on_output(HostPtyOutputEvent {
                                host_id: host_key.clone(),
                                data_b64,
                            });
                        }
                        Err(_) => break,
                    }
                }
                alive.store(false, Ordering::SeqCst);
                on_exit(HostPtyExitEvent {
                    host_id: host_key,
                    message: "终端会话已结束。点击「重启终端」可重新建立连接。".to_string(),
                });
            })
            .map_err(|e| anyhow::anyhow!("启动 PTY 读取线程失败: {e}"))?;

        Ok(HostPtyOpenResultDto {
            host_id: session_key.to_string(),
            shell_label,
            reused: false,
            scrollback_b64: String::new(),
        })
    }

    pub fn write(&self, host_id: &str, data: &str) -> anyhow::Result<()> {
        let session = {
            let map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            map.get(host_id).cloned()
        }
        .ok_or_else(|| anyhow::anyhow!("主机 `{host_id}` 暂无活动终端会话"))?;

        let mut writer = session.writer.lock().unwrap_or_else(|e| e.into_inner());
        session
            .last_activity_secs
            .store(now_epoch_secs(), Ordering::Relaxed);
        writer.write_all(data.as_bytes())?;
        writer.flush()?;
        Ok(())
    }

    pub fn resize(&self, host_id: &str, cols: u16, rows: u16) -> anyhow::Result<()> {
        let session = {
            let map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            map.get(host_id).cloned()
        };
        if let Some(session) = session {
            session
                .last_activity_secs
                .store(now_epoch_secs(), Ordering::Relaxed);
            let master = session.master.lock().unwrap_or_else(|e| e.into_inner());
            let _ = master.resize(PtySize {
                rows: rows.max(12),
                cols: cols.max(40),
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        Ok(())
    }

    pub fn close(&self, host_id: &str) -> anyhow::Result<()> {
        let removed = {
            let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(host_id)
        };
        if let Some(session) = removed {
            session.alive.store(false, Ordering::SeqCst);
            if let Ok(mut child) = session.child.lock() {
                let _ = child.kill();
            }
        }
        Ok(())
    }

    /// Terminates all active PTY sessions (ConPTY / PowerShell / WSL / SSH / Docker exec).
    pub fn close_all(&self) -> usize {
        let drained: Vec<Arc<HostPtySession>> = {
            let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            map.drain().map(|(_, s)| s).collect()
        };
        let count = drained.len();
        for session in drained {
            session.alive.store(false, Ordering::SeqCst);
            if let Ok(mut child) = session.child.try_lock() {
                let _ = child.kill();
            }
        }
        count
    }

    /// Reclaims idle PTY sessions that have had no read/write activity for `max_idle_secs`.
    pub fn evict_idle(&self, max_idle_secs: u64) -> usize {
        let now = now_epoch_secs();
        let stale: Vec<Arc<HostPtySession>> = {
            let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            let stale_keys: Vec<String> = map
                .iter()
                .filter(|(_, s)| {
                    !s.alive.load(Ordering::Relaxed)
                        || now.saturating_sub(s.last_activity_secs.load(Ordering::Relaxed))
                            >= max_idle_secs
                })
                .map(|(k, _)| k.clone())
                .collect();
            stale_keys
                .into_iter()
                .filter_map(|k| map.remove(&k))
                .collect()
        };
        let evicted = stale.len();
        for session in stale {
            session.alive.store(false, Ordering::SeqCst);
            if let Ok(mut child) = session.child.try_lock() {
                let _ = child.kill();
            }
        }
        evicted
    }

    pub fn active_count(&self) -> usize {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

impl Drop for HostPtyManager {
    fn drop(&mut self) {
        let _ = self.close_all();
    }
}

fn build_docker_pty_command(docker_args: &[String]) -> (String, CommandBuilder) {
    let docker_bin = handler_mcp::resolve_docker_binary();
    let mut cmd = CommandBuilder::new(docker_bin);
    cmd.args(docker_args);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    let label = if docker_args.first().map(String::as_str) == Some("exec") {
        format!(
            "Docker Exec ({})",
            docker_args.get(2).map(String::as_str).unwrap_or("container")
        )
    } else {
        "Docker Container PTY".to_string()
    };
    (label, cmd)
}

fn build_pty_command(
    host_id: &str,
    cwd: Option<&Path>,
    handler_home: &Path,
    secrets: &dyn SecretStore,
    wsl_distro: &str,
    gateway_listen: &str,
) -> anyhow::Result<(String, CommandBuilder, Option<EphemeralAskpass>)> {
    let disk = load_hosts_disk_state(handler_home);
    let valid_cwd = cwd.filter(|p| p.is_dir());
    if let Some(target_distro) = resolve_wsl_distro_for_host(&disk, host_id, wsl_distro) {
        if cfg!(windows) {
            let mut cmd = CommandBuilder::new("wsl.exe");
            cmd.args(["-d", &target_distro]);
            if let Some(dir) = valid_cwd {
                cmd.cwd(dir);
            }
            cmd.env("TERM", "xterm-256color");
            cmd.env("COLORTERM", "truecolor");
            return Ok((format!("WSL2 {target_distro}"), cmd, None));
        }
        let mut cmd = CommandBuilder::new("/bin/bash");
        cmd.arg("-i");
        if let Some(dir) = valid_cwd {
            cmd.cwd(dir);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        return Ok(("Linux Bash PTY".to_string(), cmd, None));
    }

fn parse_wsl_unc_path(p: &Path) -> Option<(String, String)> {
    let raw = p.to_string_lossy();
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("\\\\wsl.localhost\\")
        .or_else(|| trimmed.strip_prefix("\\\\wsl$\\"))?;
    let mut parts = rest.splitn(2, '\\');
    let distro = parts.next()?.trim().to_string();
    if distro.is_empty() {
        return None;
    }
    let tail = parts.next().unwrap_or("").replace('\\', "/");
    let posix = if tail.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", tail.trim_start_matches('/'))
    };
    Some((distro, posix))
}

fn to_wsl_posix_path(p: &Path) -> Option<String> {
    if let Some((_, posix)) = parse_wsl_unc_path(p) {
        return Some(posix);
    }
    let s = p.to_string_lossy();
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let rest = s[2..].replace('\\', "/");
        return Some(format!("/mnt/{drive}{rest}"));
    }
    None
}

fn resolve_windows_cli_program(program: &str) -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    // Single source of truth shared with Arsenal detection (handles PATH, .exe/.ps1 preference over .cmd,
    // Codex Desktop/IDE bundled binaries, Antigravity magpie-agy-cli, OpenClaw node_modules entrypoints, etc.)
    crate::state::arsenal::resolve_cli_binary_path(program)
}

    // Direct external CLI PTY launcher (`cli:<binary>[@<bound_host>]`) with Muteki-style isolated runtime
    if let Some(cli_spec_raw) = host_id.strip_prefix("cli:") {
        let (cli_bin_raw, bound_host_opt) = match cli_spec_raw.split_once('@') {
            Some((b, h)) => (b.trim(), Some(h.trim())),
            None => (cli_spec_raw.trim(), None),
        };
        let program = if cli_bin_raw.is_empty() { "codex" } else { cli_bin_raw };
        let prog_low = program.to_ascii_lowercase();
        let gw_addr = if gateway_listen.trim().is_empty() {
            "127.0.0.1:6520"
        } else {
            gateway_listen.trim()
        };
        let gw_root = format!("http://{gw_addr}");
        let gw_v1 = format!("{gw_root}/v1");
        let force_wsl = bound_host_opt.is_some_and(|h| h == "wsl_kali" || h.starts_with("wsl:"));

        // Materialize isolated per-CLI config directory under `<handler_home>/tmp/cli_<prog>`
        let cli_rt_dir = handler_home.join("tmp").join(format!(
            "cli_{}",
            prog_low
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect::<String>()
        ));
        let _ = std::fs::create_dir_all(&cli_rt_dir);

        // Per-CLI interactive args + isolated gateway config injection (fixes codex / opencode / cyberstrike / openclaw)
        let mut cli_extra_args: Vec<String> = Vec::new();
        let mut cli_extra_env: Vec<(String, String)> = Vec::new();

        match prog_low.as_str() {
            "codex" | "codex_cli" => {
                let codex_cfg = format!(
                    "model_provider = \"handler\"\nmodel = \"active\"\n\n[model_providers.handler]\nname = \"Handler Unified Gateway\"\nbase_url = \"{gw_v1}\"\nenv_key = \"OPENAI_API_KEY\"\nwire_api = \"responses\"\n"
                );
                let _ = std::fs::write(cli_rt_dir.join("config.toml"), codex_cfg);
                // Rely on isolated CODEX_HOME/config.toml to avoid Windows PowerShell 5.1 inner-quote stripping on -c flags.
                cli_extra_env.push(("CODEX_HOME".to_string(), cli_rt_dir.to_string_lossy().to_string()));
            }
            "opencode" => {
                let inline_cfg = serde_json::json!({
                    "provider": {
                        "handler": {
                            "npm": "@ai-sdk/openai-compatible",
                            "name": "Handler Unified Gateway",
                            "options": {
                                "baseURL": gw_v1,
                                "apiKey": "handler-local-gateway"
                            },
                            "models": {
                                "active": {
                                    "name": "Handler Active Model",
                                    "tool_call": true,
                                    "reasoning": true,
                                    "limit": { "context": 128000, "output": 16384 }
                                }
                            }
                        }
                    },
                    "model": "handler/active",
                    "small_model": "handler/active",
                    "lsp": false
                })
                .to_string();
                let cfg_path = cli_rt_dir.join("opencode.json");
                let _ = std::fs::write(&cfg_path, &inline_cfg);
                cli_extra_env.push(("OPENCODE_CONFIG".to_string(), cfg_path.to_string_lossy().to_string()));
                cli_extra_env.push(("OPENCODE_CONFIG_CONTENT".to_string(), inline_cfg));
            }
            "cyberstrike" | "cyberstrike_cli" | "cyberstrike-cli" => {
                let inline_cfg = serde_json::json!({
                    "provider": {
                        "handler": {
                            "npm": "@ai-sdk/openai-compatible",
                            "name": "Handler Unified Gateway",
                            "options": {
                                "baseURL": gw_v1,
                                "apiKey": "handler-local-gateway"
                            },
                            "models": {
                                "active": {
                                    "name": "Handler Active Model",
                                    "tool_call": true,
                                    "reasoning": true,
                                    "limit": { "context": 128000, "output": 16384 }
                                }
                            }
                        }
                    },
                    "model": "handler/active",
                    "small_model": "handler/active",
                    "lsp": false
                })
                .to_string();
                cli_extra_env.push(("CYBERSTRIKE_CONFIG_CONTENT".to_string(), inline_cfg));
                cli_extra_env.push(("CYBERSTRIKE_ALLOW_MULTI".to_string(), "1".to_string()));
                cli_extra_env.push(("CYBERSTRIKE_SKIP_STRATA".to_string(), "1".to_string()));
            }
            "openclaw" => {
                let user_openclaw_cfg = std::env::var("USERPROFILE")
                    .or_else(|_| std::env::var("HOME"))
                    .ok()
                    .map(|h| PathBuf::from(h).join(".openclaw").join("openclaw.json"));
                if !user_openclaw_cfg.as_ref().is_some_and(|p| p.is_file()) {
                    let oc_cfg = serde_json::json!({
                        "models": {
                            "providers": {
                                "handler": {
                                    "baseUrl": gw_v1,
                                    "apiKey": "handler-local-gateway",
                                    "api": "openai-completions",
                                    "models": [{ "id": "active", "name": "Handler Active Model" }]
                                }
                            }
                        },
                        "agents": {
                            "defaults": {
                                "model": { "primary": "handler/active" }
                            }
                        }
                    })
                    .to_string();
                    let cfg_path = cli_rt_dir.join("openclaw.json");
                    let _ = std::fs::write(&cfg_path, &oc_cfg);
                    cli_extra_env.push(("OPENCLAW_CONFIG_PATH".to_string(), cfg_path.to_string_lossy().to_string()));
                }
                cli_extra_env.push(("OPENCLAW_GATEWAY_URL".to_string(), gw_v1.clone()));
                // OpenClaw bare invocation prints help and exits; `tui` opens the interactive terminal session.
                cli_extra_args.push("tui".to_string());
            }
            _ => {}
        }

        let ps_args_str = cli_extra_args
            .iter()
            .map(|a| format!("'{}'", a.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(" ");
        let cmd_args_str = cli_extra_args
            .iter()
            .map(|a| {
                if a.contains(' ') || a.contains('"') {
                    format!("\"{}\"", a.replace('"', "\\\""))
                } else {
                    a.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        let sh_args_str = cli_extra_args
            .iter()
            .map(|a| format!("'{}'", a.replace('\'', "'\\''")))
            .collect::<Vec<_>>()
            .join(" ");

        let mut cmd = if cfg!(windows) {
            let win_bin_opt = if force_wsl {
                None
            } else {
                resolve_windows_cli_program(program)
            };
            if let Some(win_bin) = win_bin_opt {
                let ext = win_bin
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let is_unc_cwd = valid_cwd.is_some_and(|d| parse_wsl_unc_path(d).is_some());
                if (ext == "cmd" || ext == "bat") && is_unc_cwd {
                    let cmd_bin = resolve_cmd_binary()
                        .unwrap_or_else(|| PathBuf::from("cmd.exe"));
                    let mut c = CommandBuilder::new(cmd_bin);
                    if let Ok(home) = std::env::var("USERPROFILE") {
                        let hp = PathBuf::from(home);
                        if hp.is_dir() {
                            c.cwd(hp);
                        }
                    }
                    let unc_dir = valid_cwd.unwrap().to_string_lossy();
                    let bin_str = win_bin.to_string_lossy();
                    let tail = if cmd_args_str.is_empty() {
                        String::new()
                    } else {
                        format!(" {cmd_args_str}")
                    };
                    c.args([
                        "/D",
                        "/Q",
                        "/K",
                        &format!("chcp 65001 >nul && pushd \"{unc_dir}\" && call \"{bin_str}\"{tail}"),
                    ]);
                    c
                } else {
                    let ps_bin = resolve_powershell_binary()
                        .unwrap_or_else(|| PathBuf::from("powershell.exe"));
                    let mut c = CommandBuilder::new(ps_bin);
                    let escaped_bin = win_bin.to_string_lossy().replace('\'', "''");
                    let tail = if ps_args_str.is_empty() {
                        String::new()
                    } else {
                        format!(" {ps_args_str}")
                    };
                    let invoke_expr = if ext == "mjs" || ext == "js" || ext == "cjs" {
                        let node_bin = resolve_windows_cli_program("node")
                            .map(|p| p.to_string_lossy().replace('\'', "''"))
                            .unwrap_or_else(|| "node".to_string());
                        format!("& '{node_bin}' '{escaped_bin}'{tail}")
                    } else {
                        format!("& '{escaped_bin}'{tail}")
                    };
                    let utf8_init = "[Console]::InputEncoding=[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); $OutputEncoding=[System.Text.UTF8Encoding]::new($false)";
                    let diag_tail = format!(
                        "; if ($LASTEXITCODE -ne 0) {{ Write-Host \"`n[Handler CLI] {program} exited with code $LASTEXITCODE (bin: {escaped_bin}, gw: {gw_v1})\" -ForegroundColor Yellow }}"
                    );
                    if let Some(dir) = valid_cwd {
                        if is_unc_cwd {
                            let escaped_dir = dir.to_string_lossy().replace('\'', "''");
                            c.args([
                                "-NoLogo",
                                "-NoExit",
                                "-ExecutionPolicy",
                                "Bypass",
                                "-Command",
                                &format!("{utf8_init}; Set-Location -LiteralPath '{escaped_dir}'; {invoke_expr}{diag_tail}"),
                            ]);
                        } else {
                            c.args([
                                "-NoLogo",
                                "-NoExit",
                                "-ExecutionPolicy",
                                "Bypass",
                                "-Command",
                                &format!("{utf8_init}; {invoke_expr}{diag_tail}"),
                            ]);
                            c.cwd(dir);
                        }
                    } else {
                        c.args([
                            "-NoLogo",
                            "-NoExit",
                            "-ExecutionPolicy",
                            "Bypass",
                            "-Command",
                            &format!("{utf8_init}; {invoke_expr}{diag_tail}"),
                        ]);
                    }
                    c
                }
            } else {
                let target_distro = bound_host_opt
                    .and_then(|h| h.strip_prefix("wsl:"))
                    .filter(|d| !d.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        valid_cwd
                            .and_then(parse_wsl_unc_path)
                            .map(|(d, _)| d)
                            .filter(|d| !d.is_empty())
                    })
                    .or_else(|| {
                        let d = wsl_distro.trim();
                        if d.is_empty() { None } else { Some(d.to_string()) }
                    })
                    .unwrap_or_else(|| "kali-linux".to_string());
                let mut c = CommandBuilder::new("wsl.exe");
                c.args(["-d", &target_distro]);
                if let Some(posix_dir) = valid_cwd.and_then(to_wsl_posix_path) {
                    c.args(["--cd", &posix_dir]);
                }
                let exec_tail = if sh_args_str.is_empty() {
                    format!("'{program}'")
                } else {
                    format!("'{program}' {sh_args_str}")
                };
                c.args([
                    "--",
                    "bash",
                    "-lic",
                    &format!("if command -v '{program}' >/dev/null 2>&1; then {exec_tail}; status=$?; echo \"[Handler CLI] {program} exited ($status)\"; exec bash -i; else echo '[Handler] 未在 Windows 或 WSL({target_distro}) 中找到 {program}，请确认已安装或调整绑定主机。'; exec bash -i; fi"),
                ]);
                c.env(
                    "WSLENV",
                    "OPENAI_BASE_URL/u:OPENAI_API_KEY/u:ANTHROPIC_BASE_URL/u:ANTHROPIC_API_KEY/u:OPENCODE_CONFIG_CONTENT/u:CYBERSTRIKE_CONFIG_CONTENT/u:CYBERSTRIKE_ALLOW_MULTI/u:CYBERSTRIKE_SKIP_STRATA/u:OPENCLAW_GATEWAY_URL/u:HANDLER_GATEWAY_URL/u:HANDLER_MCP_ENDPOINT/u:HANDLER_ARMORY_PROJECTION/u",
                );
                c
            }
        } else {
            let mut c = CommandBuilder::new(program);
            if !cli_extra_args.is_empty() {
                c.args(&cli_extra_args);
            }
            if let Some(dir) = valid_cwd {
                c.cwd(dir);
            }
            c
        };
        cmd.env("OPENAI_BASE_URL", &gw_v1);
        cmd.env("OPENAI_API_KEY", "handler-local-gateway");
        cmd.env("ANTHROPIC_BASE_URL", &gw_root);
        cmd.env("ANTHROPIC_API_KEY", "handler-local-gateway");
        cmd.env("HANDLER_GATEWAY_URL", &gw_root);
        cmd.env("HANDLER_MCP_ENDPOINT", "http://127.0.0.1:6522/mcp");
        cmd.env("HANDLER_ARMORY_PROJECTION", "1");
        cmd.env("HANDLER_AUTH_STATUS", "网关代理就绪");
        for (k, v) in cli_extra_env {
            cmd.env(k, v);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        return Ok((format!("CLI · {program}"), cmd, None));
    }

    let explicit_win_shell = match host_id {
        "shell:power_shell" => Some(WindowsShellKind::PowerShell),
        "shell:cmd" => Some(WindowsShellKind::Cmd),
        "shell:git_bash" => Some(WindowsShellKind::GitBash),
        _ => None,
    };

    if explicit_win_shell.is_some() || host_id == "host_local" || host_id.is_empty() {
        let chosen_shell = explicit_win_shell.unwrap_or(disk.windows_shell);
        if cfg!(windows) {
            match chosen_shell {
                WindowsShellKind::PowerShell => {
                    let bin = resolve_powershell_binary()
                        .unwrap_or_else(|| std::path::PathBuf::from("powershell.exe"));
                    let mut cmd = CommandBuilder::new(bin);
                    cmd.args([
                        "-NoLogo",
                        "-NoExit",
                        "-Command",
                        "[Console]::InputEncoding=[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); $OutputEncoding=[System.Text.UTF8Encoding]::new($false); Clear-Host",
                    ]);
                    if let Some(dir) = valid_cwd {
                        cmd.cwd(dir);
                    }
                    cmd.env("TERM", "xterm-256color");
                    return Ok(("ConPTY PowerShell".to_string(), cmd, None));
                }
                WindowsShellKind::Cmd => {
                    let bin = resolve_cmd_binary()
                        .unwrap_or_else(|| std::path::PathBuf::from("cmd.exe"));
                    let mut cmd = CommandBuilder::new(bin);
                    cmd.args(["/Q", "/K", "chcp 65001 >nul"]);
                    if let Some(dir) = valid_cwd {
                        cmd.cwd(dir);
                    }
                    cmd.env("TERM", "xterm-256color");
                    return Ok(("ConPTY CMD (UTF-8)".to_string(), cmd, None));
                }
                WindowsShellKind::GitBash => {
                    let bin = resolve_git_bash_binary().ok_or_else(|| {
                        anyhow::anyhow!("Git Bash 未安装，请在主机设置中切换 PowerShell / 命令提示符或安装 Git for Windows")
                    })?;
                    let mut cmd = CommandBuilder::new(bin);
                    cmd.args(["--login", "-i"]);
                    if let Some(dir) = valid_cwd {
                        cmd.cwd(dir);
                    }
                    cmd.env("TERM", "xterm-256color");
                    cmd.env("LANG", "C.UTF-8");
                    return Ok(("ConPTY Git Bash".to_string(), cmd, None));
                }
            }
        }
        let mut cmd = CommandBuilder::new("/bin/bash");
        cmd.arg("-i");
        if let Some(dir) = valid_cwd {
            cmd.cwd(dir);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        return Ok(("Host Bash PTY".to_string(), cmd, None));
    }
    let ssh_cfg = disk
        .ssh_hosts
        .iter()
        .find(|h| h.id == host_id || h.alias == host_id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("未找到主机 `{host_id}`"))?;
    let spec = materialize_ssh_spec(handler_home, secrets, &ssh_cfg)?;
    let mut cmd = CommandBuilder::new("ssh");
    cmd.args([
        "-tt",
        "-o",
        "StrictHostKeyChecking=accept-new",
        "-o",
        "ServerAliveInterval=30",
        "-p",
        &spec.port.to_string(),
    ]);
    let mut askpass_guard = None;
    if spec.auth_method == SshAuthMethod::Password {
        cmd.args([
            "-o",
            "PubkeyAuthentication=no",
            "-o",
            "PreferredAuthentications=password,keyboard-interactive",
        ]);
        if let Some(ref pw) = spec.password {
            if let Ok(guard) = EphemeralAskpass::create() {
                cmd.args(["-o", "NumberOfPasswordPrompts=1"]);
                cmd.env("SSH_ASKPASS", guard.script_path.to_string_lossy().to_string());
                cmd.env("SSH_ASKPASS_REQUIRE", "force");
                cmd.env("DISPLAY", "handler:0");
                cmd.env("HANDLER_SSH_ASKPASS_SECRET", pw);
                askpass_guard = Some(guard);
            }
        }
    } else if let Some(key_file) = spec.key_file {
        cmd.arg("-i");
        cmd.arg(key_file);
    }
    cmd.arg(format!("{}@{}", spec.username, spec.host));
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    Ok((format!("SSH {}@{}", ssh_cfg.username, ssh_cfg.host), cmd, askpass_guard))
}
