use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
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
            build_pty_command(host_id, cwd, handler_home, secrets, wsl_distro)?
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
                let mut buf = [0u8; 4096];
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
