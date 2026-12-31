use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::backend::{build_stdin_script, ExecutionOutput, ExecutionRequest};
use crate::error::{RunnerError, RunnerResult};
use crate::guard::check_command_safety;
use crate::path_bridge::win_to_wsl_path;
use crate::process::{hidden_command, terminate_process_tree_confirmed};
use crate::spill::{append_audit_log, spill_if_needed, AuditLogEntry};
use std::sync::atomic::{AtomicUsize, Ordering};

struct PersistentShellInner {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    initialized: bool,
    _askpass_guard: Option<EphemeralAskpass>,
}

impl PersistentShellInner {
    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    async fn kill_quietly(&mut self) {
        let _ = terminate_process_tree_confirmed(&mut self.child, 1, "persistent_shell_reset").await;
    }
}

/// Authentication strategy for a remote SSH host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SshAuthMethod {
    #[default]
    Agent,
    PrivateKey,
    Password,
}

impl SshAuthMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::PrivateKey => "private_key",
            Self::Password => "password",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "private_key" | "key" | "pem" => Self::PrivateKey,
            "password" | "pass" | "pwd" => Self::Password,
            _ => Self::Agent,
        }
    }
}

/// Ephemeral `SSH_ASKPASS` helper script whose file is deleted automatically on `Drop`.
/// The password itself is NEVER written to disk — it is passed only through the child's
/// `HANDLER_SSH_ASKPASS_SECRET` environment variable.
pub struct EphemeralAskpass {
    pub script_path: PathBuf,
}

impl EphemeralAskpass {
    pub fn create() -> RunnerResult<Self> {
        let dir = std::env::temp_dir().join("handler_ssh_askpass");
        std::fs::create_dir_all(&dir).map_err(|source| RunnerError::SpawnFailed {
            command: "create_askpass_dir".to_string(),
            source,
        })?;
        let uid = Uuid::new_v4().simple();
        #[cfg(windows)]
        let (script_path, content) = (
            dir.join(format!("askpass_{uid}.cmd")),
            "@echo off\r\npowershell.exe -NoProfile -NonInteractive -Command \"[Console]::Out.WriteLine($env:HANDLER_SSH_ASKPASS_SECRET)\"\r\n",
        );
        #[cfg(not(windows))]
        let (script_path, content) = (
            dir.join(format!("askpass_{uid}.sh")),
            "#!/bin/sh\nprintf '%s\\n' \"$HANDLER_SSH_ASKPASS_SECRET\"\n",
        );
        std::fs::write(&script_path, content).map_err(|source| RunnerError::SpawnFailed {
            command: "write_askpass_helper".to_string(),
            source,
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o700));
        }
        Ok(Self { script_path })
    }
}

impl Drop for EphemeralAskpass {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.script_path);
    }
}

/// Connection specification for a remote SSH host in `SshShellPool`.
#[derive(Clone, PartialEq, Eq)]
pub struct SshConnectionSpec {
    pub id: String,
    pub alias: String,
    pub username: String,
    pub host: String,
    pub port: u16,
    pub auth_method: SshAuthMethod,
    pub key_file: Option<PathBuf>,
    pub password: Option<String>,
}

impl std::fmt::Debug for SshConnectionSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshConnectionSpec")
            .field("id", &self.id)
            .field("alias", &self.alias)
            .field("username", &self.username)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("auth_method", &self.auth_method)
            .field("key_file", &self.key_file)
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .finish()
    }
}

impl SshConnectionSpec {
    pub fn destination(&self) -> String {
        if self.username.trim().is_empty() {
            self.host.trim().to_string()
        } else {
            format!("{}@{}", self.username.trim(), self.host.trim())
        }
    }
}

const DEFAULT_WARM_SHELL_SLOTS: usize = 4;

/// Long-lived WSL2 Kali (or native Linux bash) multi-slot warm pool using sentinel boundaries
/// for <20ms latency and true parallel read-only command execution (zero single-mutex bottleneck).
pub struct PersistentWslShell {
    distro: String,
    proxy_inherit: bool,
    slots: Vec<Arc<Mutex<Option<PersistentShellInner>>>>,
    rr: AtomicUsize,
}

impl PersistentWslShell {
    pub fn new(distro: impl Into<String>, proxy_inherit: bool) -> Self {
        let mut slots = Vec::with_capacity(DEFAULT_WARM_SHELL_SLOTS);
        for _ in 0..DEFAULT_WARM_SHELL_SLOTS {
            slots.push(Arc::new(Mutex::new(None)));
        }
        Self {
            distro: distro.into(),
            proxy_inherit,
            slots,
            rr: AtomicUsize::new(0),
        }
    }

    pub fn distro(&self) -> &str {
        &self.distro
    }

    /// Executes a command inside an idle warm slot (or round-robin fallback),
    /// returning `(exit_code, timed_out, output, duration_ms)`.
    pub async fn execute_raw(
        &self,
        cwd: Option<&str>,
        command: &str,
        timeout_secs: u64,
    ) -> RunnerResult<(Option<i32>, bool, String, u64)> {
        let start_idx = self.rr.fetch_add(1, Ordering::Relaxed) % self.slots.len();
        // Fast path: grab the first immediately free warm slot without waiting on busy slots.
        let mut chosen_guard = None;
        for offset in 0..self.slots.len() {
            let idx = (start_idx + offset) % self.slots.len();
            if let Ok(g) = self.slots[idx].try_lock() {
                chosen_guard = Some(g);
                break;
            }
        }
        let mut guard = match chosen_guard {
            Some(g) => g,
            None => self.slots[start_idx].lock().await,
        };
        let distro = self.distro.clone();
        let proxy_inherit = self.proxy_inherit;
        let effective_cmd = if proxy_inherit {
            build_stdin_script(command, true)
        } else {
            command.to_string()
        };
        execute_in_persistent_slot(
            &mut guard,
            cwd,
            &effective_cmd,
            timeout_secs,
            || spawn_wsl_or_bash(&distro),
        )
        .await
    }

    /// Drops and terminates all underlying warm shell slots so the next calls start fresh.
    pub async fn reset(&self) {
        for slot in &self.slots {
            let mut guard = slot.lock().await;
            if let Some(mut shell) = guard.take() {
                shell.kill_quietly().await;
            }
        }
    }
}

/// Long-lived SSH persistent bash channel avoiding repeated TCP/SSH handshakes.
pub struct PersistentSshShell {
    spec: SshConnectionSpec,
    inner: Mutex<Option<PersistentShellInner>>,
}

impl PersistentSshShell {
    pub fn new(spec: SshConnectionSpec) -> Self {
        Self {
            spec,
            inner: Mutex::new(None),
        }
    }

    pub async fn execute_raw(
        &self,
        cwd: Option<&str>,
        command: &str,
        timeout_secs: u64,
    ) -> RunnerResult<(Option<i32>, bool, String, u64)> {
        let mut guard = self.inner.lock().await;
        let spec = self.spec.clone();
        execute_in_persistent_slot(&mut guard, cwd, command, timeout_secs, || spawn_ssh(&spec))
            .await
    }

    pub async fn reset(&self) {
        let mut guard = self.inner.lock().await;
        if let Some(mut shell) = guard.take() {
            shell.kill_quietly().await;
        }
    }
}

/// Thread-safe pool of persistent WSL2 Kali / Linux bash sessions keyed by distro name.
#[derive(Default)]
pub struct PersistentShellPool {
    shells: Mutex<HashMap<String, Arc<PersistentWslShell>>>,
}

impl PersistentShellPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn get_or_create(&self, distro: &str, proxy_inherit: bool) -> Arc<PersistentWslShell> {
        let key = format!("{distro}:{proxy_inherit}");
        let mut guard = self.shells.lock().await;
        if let Some(existing) = guard.get(&key) {
            return Arc::clone(existing);
        }
        let created = Arc::new(PersistentWslShell::new(distro, proxy_inherit));
        guard.insert(key, Arc::clone(&created));
        created
    }

    pub async fn execute_in_wsl(
        &self,
        distro: &str,
        proxy_inherit: bool,
        req: &ExecutionRequest,
    ) -> RunnerResult<ExecutionOutput> {
        check_command_safety(&req.command)?;
        ensure_dir(&req.scratch_dir)?;
        ensure_dir(&req.artifacts_dir)?;

        let wsl_cwd = win_to_wsl_path(&req.scratch_dir.to_string_lossy())?;
        let shell = self.get_or_create(distro, proxy_inherit).await;
        let (exit_code, timed_out, output, duration_ms) = shell
            .execute_raw(Some(&wsl_cwd), &req.command, req.timeout_secs)
            .await?;

        let run_artifacts_dir = if req
            .artifacts_dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == req.run_id)
        {
            req.artifacts_dir.clone()
        } else {
            req.artifacts_dir.join(&req.run_id)
        };
        let log_filename = format!("{}.log", sanitize_filename(&req.action_id));
        let spill = spill_if_needed(
            &output,
            req.max_inline_bytes,
            &run_artifacts_dir,
            &log_filename,
        )?;

        let artifact_str = spill
            .full_output_path
            .as_ref()
            .map(|p| p.display().to_string());
        let backend_name = if cfg!(windows) {
            "wsl_kali_persistent"
        } else {
            "linux_bash_persistent"
        };

        let audit_entry = AuditLogEntry {
            timestamp: Utc::now().to_rfc3339(),
            run_id: req.run_id.clone(),
            action_id: req.action_id.clone(),
            backend: backend_name.to_string(),
            cwd: wsl_cwd,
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
            backend: backend_name.to_string(),
            exit_code,
            timed_out,
            duration_ms,
            inline_stdout_stderr: spill.inline_output,
            artifact_path: spill.full_output_path,
            total_bytes: spill.total_bytes,
            truncated: spill.truncated,
        })
    }

    /// Best-effort synchronous teardown of all persistent WSL/bash shell slots (for shutdown).
    pub fn try_close_all(&self) {
        if let Ok(mut guard) = self.shells.try_lock() {
            for (_, shell) in guard.drain() {
                for slot in &shell.slots {
                    if let Ok(mut inner) = slot.try_lock() {
                        if let Some(mut s) = inner.take() {
                            let _ = s.child.start_kill();
                        }
                    }
                }
            }
        }
    }
}

/// Thread-safe pool of persistent SSH channels keyed by host ID.
#[derive(Default)]
pub struct SshShellPool {
    shells: Mutex<HashMap<String, Arc<PersistentSshShell>>>,
}

impl SshShellPool {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn invalidate(&self, host_id: &str) {
        let existing = {
            let mut guard = self.shells.lock().await;
            guard.remove(host_id)
        };
        if let Some(shell) = existing {
            shell.reset().await;
        }
    }

    /// Best-effort synchronous teardown of all persistent SSH shells (for shutdown).
    pub fn try_close_all(&self) {
        if let Ok(mut guard) = self.shells.try_lock() {
            for (_, shell) in guard.drain() {
                if let Ok(mut inner) = shell.inner.try_lock() {
                    if let Some(mut s) = inner.take() {
                        let _ = s.child.start_kill();
                    }
                }
            }
        }
    }

    pub async fn execute_on_ssh(
        &self,
        spec: &SshConnectionSpec,
        cwd: Option<&str>,
        command: &str,
        timeout_secs: u64,
    ) -> RunnerResult<(Option<i32>, bool, String, u64)> {
        check_command_safety(command)?;
        let shell = {
            let mut guard = self.shells.lock().await;
            let needs_replace = guard
                .get(&spec.id)
                .is_some_and(|existing| existing.spec != *spec);
            if needs_replace {
                if let Some(old) = guard.remove(&spec.id) {
                    drop(guard);
                    old.reset().await;
                    let mut guard2 = self.shells.lock().await;
                    let s = Arc::new(PersistentSshShell::new(spec.clone()));
                    guard2.insert(spec.id.clone(), Arc::clone(&s));
                    s
                } else {
                    unreachable!()
                }
            } else if let Some(existing) = guard.get(&spec.id) {
                Arc::clone(existing)
            } else {
                let s = Arc::new(PersistentSshShell::new(spec.clone()));
                guard.insert(spec.id.clone(), Arc::clone(&s));
                s
            }
        };

        shell.execute_raw(cwd, command, timeout_secs).await
    }
}

fn spawn_wsl_or_bash(distro: &str) -> RunnerResult<PersistentShellInner> {
    let mut cmd = if cfg!(windows) {
        let mut c = hidden_command("wsl.exe");
        c.arg("-d")
            .arg(distro)
            .arg("--")
            .arg("bash")
            .arg("--noprofile")
            .arg("--norc");
        c
    } else {
        let mut c = hidden_command("/bin/bash");
        c.arg("--noprofile").arg("--norc");
        c
    };

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|source| RunnerError::SpawnFailed {
        command: "persistent_wsl_bash".to_string(),
        source,
    })?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| RunnerError::InvalidBackend("missing stdin on persistent shell".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| RunnerError::InvalidBackend("missing stdout on persistent shell".into()))?;

    Ok(PersistentShellInner {
        child,
        stdin,
        stdout: BufReader::new(stdout),
        initialized: false,
        _askpass_guard: None,
    })
}

fn spawn_ssh(spec: &SshConnectionSpec) -> RunnerResult<PersistentShellInner> {
    let mut cmd = hidden_command("ssh");
    cmd.arg("-T")
        .args(["-o", "StrictHostKeyChecking=accept-new"])
        .args(["-o", "ConnectTimeout=8"])
        .args(["-o", "ServerAliveInterval=15"]);
    let askpass_guard = if spec.auth_method == SshAuthMethod::Password {
        if let Some(ref pw) = spec.password {
            let guard = EphemeralAskpass::create()?;
            cmd.args(["-o", "BatchMode=no"])
                .args(["-o", "PubkeyAuthentication=no"])
                .args(["-o", "PreferredAuthentications=password,keyboard-interactive"])
                .args(["-o", "NumberOfPasswordPrompts=1"])
                .env("SSH_ASKPASS", &guard.script_path)
                .env("SSH_ASKPASS_REQUIRE", "force")
                .env("DISPLAY", "handler:0")
                .env("HANDLER_SSH_ASKPASS_SECRET", pw);
            Some(guard)
        } else {
            return Err(RunnerError::InvalidBackend(
                "SSH 密码认证模式缺少密码凭据，请在主机设置中重新输入密码。".to_string(),
            ));
        }
    } else {
        cmd.args(["-o", "BatchMode=yes"]);
        if let Some(ref key_path) = spec.key_file {
            cmd.arg("-i").arg(key_path);
        }
        None
    };
    if spec.port > 0 && spec.port != 22 {
        cmd.arg("-p").arg(spec.port.to_string());
    }
    cmd.arg(spec.destination())
        .arg("bash")
        .arg("--noprofile")
        .arg("--norc")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|source| RunnerError::SpawnFailed {
        command: format!("ssh {}", spec.destination()),
        source,
    })?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| RunnerError::InvalidBackend("missing stdin on persistent ssh".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| RunnerError::InvalidBackend("missing stdout on persistent ssh".into()))?;

    Ok(PersistentShellInner {
        child,
        stdin,
        stdout: BufReader::new(stdout),
        initialized: false,
        _askpass_guard: askpass_guard,
    })
}

async fn execute_in_persistent_slot<F>(
    slot: &mut Option<PersistentShellInner>,
    cwd: Option<&str>,
    command: &str,
    timeout_secs: u64,
    mut spawn_fn: F,
) -> RunnerResult<(Option<i32>, bool, String, u64)>
where
    F: FnMut() -> RunnerResult<PersistentShellInner>,
{
    let started = Instant::now();
    for attempt in 0..2 {
        if let Some(ref mut inner) = slot {
            if !inner.is_alive() {
                inner.kill_quietly().await;
                *slot = None;
            }
        }
        if slot.is_none() {
            *slot = Some(spawn_fn()?);
        }

        let inner = slot.as_mut().unwrap();
        let marker = format!("__HANDLER_CMD_DONE_{}__", Uuid::new_v4().simple());
        let mut payload = String::new();
        if !inner.initialized {
            payload.push_str("exec 2>&1\nexport PS1=''\n");
            inner.initialized = true;
        }
        // Isolate user command stdin (`</dev/null`) so Windows interop binaries (`netstat.exe`,
        // `cmd.exe`, `powershell.exe`) and interactive tools NEVER inherit the persistent bash pipe
        // and hang awaiting EOF or swallow the trailing sentinel line.
        let mut norm = command.replace("\r\n", "\n");
        if !norm.ends_with('\n') {
            norm.push('\n');
        }
        if let Some(dir) = cwd.map(str::trim).filter(|d| !d.is_empty()) {
            let escaped = dir.replace('\'', "'\\''");
            payload.push_str(&format!(
                "if ! cd '{escaped}'; then\n  printf '[handler] ERROR: failed to enter working directory: %s\\n' '{escaped}' >&2\n  __handler_rc=1\nelse\n{{\n{norm}}} </dev/null\n__handler_rc=$?\nfi\n"
            ));
        } else {
            payload.push_str(&format!("{{\n{norm}}} </dev/null\n__handler_rc=$?\n"));
        }
        payload.push_str(&format!(
            "printf '\\n{marker}%d\\n' \"$__handler_rc\"\n"
        ));

        if inner.stdin.write_all(payload.as_bytes()).await.is_err()
            || inner.stdin.flush().await.is_err()
        {
            if let Some(mut dead) = slot.take() {
                dead.kill_quietly().await;
            }
            if attempt == 0 {
                continue;
            }
            return Err(RunnerError::InvalidBackend(
                "persistent shell stdin closed unexpectedly".to_string(),
            ));
        }

        let timeout_dur = Duration::from_secs(timeout_secs.max(1));
        let mut buf = String::new();
        let read_res = tokio::time::timeout(timeout_dur, async {
            let mut line = String::new();
            loop {
                line.clear();
                let n = inner.stdout.read_line(&mut line).await?;
                if n == 0 {
                    return Ok::<(Option<i32>, bool), std::io::Error>((None, true));
                }
                if let Some(idx) = line.find(&marker) {
                    let before = &line[..idx];
                    if !before.is_empty() {
                        buf.push_str(before);
                    }
                    let rc_str = line[idx + marker.len()..].trim();
                    let rc = rc_str.parse::<i32>().ok();
                    return Ok((rc, false));
                }
                buf.push_str(&line);
            }
        })
        .await;

        match read_res {
            Ok(Ok((exit_code, eof))) => {
                if eof {
                    if let Some(mut dead) = slot.take() {
                        dead.kill_quietly().await;
                    }
                    if attempt == 0 && buf.is_empty() {
                        continue;
                    }
                }
                let trimmed = buf.trim_matches('\n').to_string();
                let final_out = if trimmed.is_empty() {
                    String::new()
                } else {
                    format!("{trimmed}\n")
                };
                return Ok((
                    exit_code,
                    false,
                    final_out,
                    started.elapsed().as_millis() as u64,
                ));
            }
            Ok(Err(e)) => {
                if let Some(mut dead) = slot.take() {
                    dead.kill_quietly().await;
                }
                if attempt == 0 {
                    continue;
                }
                return Err(RunnerError::SpawnFailed {
                    command: command.to_string(),
                    source: e,
                });
            }
            Err(_) => {
                if let Some(mut dead) = slot.take() {
                    dead.kill_quietly().await;
                }
                let partial = buf.trim();
                let out = if partial.is_empty() {
                    format!("[timed out after {timeout_secs}s and killed]\n")
                } else {
                    format!("{partial}\n\n[timed out after {timeout_secs}s and killed — partial output preserved]\n")
                };
                return Ok((
                    None,
                    true,
                    out,
                    started.elapsed().as_millis() as u64,
                ));
            }
        }
    }

    Err(RunnerError::InvalidBackend(
        "persistent shell execution exhausted retries".to_string(),
    ))
}

fn ensure_dir(dir: &Path) -> RunnerResult<()> {
    std::fs::create_dir_all(dir).map_err(|source| RunnerError::Io {
        path: dir.to_path_buf(),
        source,
    })
}

fn sanitize_filename(raw: &str) -> String {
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
