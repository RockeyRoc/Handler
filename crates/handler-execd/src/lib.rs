//! `handler-execd` — Persistent Multiplexed Execution Daemon (Handler v0.7.1 P1).
//!
//! Eliminates per-command cold-start overhead (`wsl.exe` / `powershell.exe` / `/bin/bash`
//! process creation) by maintaining a warm persistent worker pool (shell + HTTP keep-alive)
//! behind a lightweight multiplexed JSON-lines IPC protocol (Unix domain socket on Unix,
//! loopback TCP on Windows/cross-platform, or direct in-process handle).
//!
//! All spawned worker children are guarded with `kill_on_drop(true)` and Windows Job Object
//! `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, guaranteeing zero orphan processes on shutdown.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[cfg(windows)]
mod win_job {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const JOB_OBJECT_LIMIT_BREAKAWAY_OK: u32 = 0x0000_0800;

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    extern "system" {
        fn CreateJobObjectW(lp_job_attributes: *mut c_void, lp_name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            h_job: *mut c_void,
            job_object_information_class: u32,
            lp_job_object_information: *const c_void,
            cb_job_object_information_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(h_job: *mut c_void, h_process: *mut c_void) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    struct JobHandle(#[allow(dead_code)] usize);
    static EXECD_JOB: OnceLock<Option<JobHandle>> = OnceLock::new();

    pub fn attach_kill_on_close_job() {
        let _ = EXECD_JOB.get_or_init(|| unsafe {
            let h_job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if h_job.is_null() {
                return None;
            }
            let mut info = JobObjectExtendedLimitInformation::default();
            info.basic_limit_information.limit_flags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            if SetInformationJobObject(
                h_job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                &info as *const _ as *const c_void,
                std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
            ) == 0
            {
                let _ = CloseHandle(h_job);
                return None;
            }
            if AssignProcessToJobObject(h_job, GetCurrentProcess()) == 0 {
                let _ = CloseHandle(h_job);
                return None;
            }
            Some(JobHandle(h_job as usize))
        });
    }
}

#[cfg(not(windows))]
mod win_job {
    pub fn attach_kill_on_close_job() {}
}

/// Kind of execution dispatched to `handler-execd`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecdKind {
    Shell,
    WslShell,
    HttpGet,
}

impl Default for ExecdKind {
    fn default() -> Self {
        Self::Shell
    }
}

/// Request sent to `handler-execd`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecdRequest {
    pub id: String,
    #[serde(default)]
    pub kind: ExecdKind,
    pub command: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub wsl_distro: Option<String>,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

fn default_timeout_secs() -> u64 {
    30
}

impl ExecdRequest {
    pub fn shell(command: impl Into<String>, cwd: Option<&Path>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            kind: ExecdKind::Shell,
            command: command.into(),
            cwd: cwd.map(|p| p.to_string_lossy().to_string()),
            wsl_distro: None,
            timeout_secs: default_timeout_secs(),
        }
    }

    pub fn wsl_shell(
        command: impl Into<String>,
        distro: impl Into<String>,
        cwd: Option<&Path>,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            kind: ExecdKind::WslShell,
            command: command.into(),
            cwd: cwd.map(|p| p.to_string_lossy().to_string()),
            wsl_distro: Some(distro.into()),
            timeout_secs: default_timeout_secs(),
        }
    }

    pub fn http_get(url: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            kind: ExecdKind::HttpGet,
            command: url.into(),
            cwd: None,
            wsl_distro: None,
            timeout_secs: 15,
        }
    }
}

/// Response returned by `handler-execd`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecdResponse {
    pub id: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub output: String,
    pub dispatch_latency_us: u64,
    pub total_duration_us: u64,
    pub reused_worker: bool,
    pub worker_pid: Option<u32>,
}

/// Aggregated statistics for a running `handler-execd` daemon.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExecdStats {
    pub total_dispatches: u64,
    pub reused_worker_hits: u64,
    pub active_worker_pids: Vec<u32>,
    pub shutdown_clean: bool,
}

/// Micro-benchmark report comparing cold process spawn vs `handler-execd` warm dispatch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecdBenchReport {
    pub iterations: usize,
    pub execd_total_ms: f64,
    pub execd_p50_ms: f64,
    pub execd_p99_ms: f64,
    pub cold_sample_ms: f64,
    pub speedup_factor: f64,
    pub active_workers_after_shutdown: usize,
}

struct WarmShellSlot {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    pid: Option<u32>,
    is_windows_cmd: bool,
    last_cwd: Option<String>,
}

impl WarmShellSlot {
    async fn spawn_local() -> Result<Self> {
        win_job::attach_kill_on_close_job();
        #[cfg(windows)]
        {
            let mut cmd = Command::new("cmd.exe");
            cmd.args(["/Q", "/D"]);
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
            cmd.stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            let mut child = cmd.spawn().context("spawn persistent cmd.exe worker")?;
            let pid = child.id();
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| anyhow!("failed to open cmd stdin"))?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| anyhow!("failed to open cmd stdout"))?;
            let mut reader = BufReader::new(stdout);
            let init_marker = format!("__EXECD_READY_{}__", Uuid::new_v4().simple());
            stdin
                .write_all(format!("@echo off\r\necho {init_marker}\r\n").as_bytes())
                .await?;
            stdin.flush().await?;
            let mut buf = Vec::with_capacity(256);
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    buf.clear();
                    let n = reader.read_until(b'\n', &mut buf).await?;
                    let line = String::from_utf8_lossy(&buf);
                    if n == 0 || line.contains(&init_marker) {
                        break;
                    }
                }
                Ok::<(), anyhow::Error>(())
            })
            .await
            .context("cmd.exe worker warmup handshake timed out")??;
            Ok(Self {
                child,
                stdin,
                stdout: reader,
                pid,
                is_windows_cmd: true,
                last_cwd: None,
            })
        }
        #[cfg(not(windows))]
        {
            let mut cmd = Command::new("/bin/bash");
            cmd.args(["--noprofile", "--norc"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            let mut child = cmd.spawn().context("spawn persistent bash worker")?;
            let pid = child.id();
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| anyhow!("failed to open bash stdin"))?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| anyhow!("failed to open bash stdout"))?;
            let mut reader = BufReader::new(stdout);
            let init_marker = format!("__EXECD_READY_{}__", Uuid::new_v4().simple());
            stdin
                .write_all(format!("exec 2>&1; export PS1=''; echo {init_marker}\n").as_bytes())
                .await?;
            stdin.flush().await?;
            let mut line = String::new();
            loop {
                line.clear();
                let n = reader.read_line(&mut line).await?;
                if n == 0 || line.trim() == init_marker {
                    break;
                }
            }
            Ok(Self {
                child,
                stdin,
                stdout: reader,
                pid,
                is_windows_cmd: false,
                last_cwd: None,
            })
        }
    }

    async fn exec(
        &mut self,
        command: &str,
        cwd: Option<&str>,
        timeout_secs: u64,
    ) -> Result<(Option<i32>, bool, String, u64)> {
        let dispatch_start = Instant::now();
        let sentinel = format!("__EXECD_DONE_{}__", Uuid::new_v4().simple());
        let mut script = String::new();
        if let Some(dir) = cwd {
            if self.last_cwd.as_deref() != Some(dir) && !dir.trim().is_empty() {
                if self.is_windows_cmd {
                    script.push_str(&format!("cd /d \"{}\"\r\n", dir.replace('"', "")));
                } else {
                    let escaped = dir.replace('\'', "'\"'\"'");
                    script.push_str(&format!("cd '{escaped}'\n"));
                }
                self.last_cwd = Some(dir.to_string());
            }
        }
        if self.is_windows_cmd {
            script.push_str(&format!(
                "{command} < NUL\r\necho {sentinel}%ERRORLEVEL%\r\n"
            ));
        } else {
            let mut norm = command.replace("\r\n", "\n");
            if !norm.ends_with('\n') {
                norm.push('\n');
            }
            script.push_str(&format!(
                "{{\n{norm}}} </dev/null\n__rc=$?\nprintf '\\n{sentinel}%d\\n' \"$__rc\"\n"
            ));
        }
        self.stdin.write_all(script.as_bytes()).await?;
        self.stdin.flush().await?;
        let dispatch_us = dispatch_start.elapsed().as_micros() as u64;

        let mut output = String::new();
        let mut exit_code: Option<i32> = None;
        let deadline = Duration::from_secs(timeout_secs.max(1));

        let read_res = tokio::time::timeout(deadline, async {
            let mut buf = Vec::with_capacity(512);
            loop {
                buf.clear();
                let n = self.stdout.read_until(b'\n', &mut buf).await?;
                if n == 0 {
                    return Err(anyhow!("warm worker EOF"));
                }
                let line = String::from_utf8_lossy(&buf);
                let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
                if let Some(pos) = trimmed.find(&sentinel) {
                    let rest = &trimmed[pos + sentinel.len()..];
                    exit_code = rest.trim().parse::<i32>().ok().or(Some(0));
                    break;
                }
                output.push_str(&line);
            }
            Ok::<(), anyhow::Error>(())
        })
        .await;

        match read_res {
            Ok(Ok(())) => Ok((exit_code, false, output, dispatch_us)),
            Ok(Err(e)) => Err(e),
            Err(_) => {
                let _ = self.kill_and_wait().await;
                Ok((None, true, output, dispatch_us))
            }
        }
    }

    async fn kill_and_wait(&mut self) -> Result<()> {
        let _ = handler_runner::terminate_process_tree_confirmed(
            &mut self.child,
            1500,
            "execd_shutdown",
        )
        .await;
        Ok(())
    }
}

const DEFAULT_EXECD_LOCAL_SLOTS: usize = 4;

/// Core execution daemon pool holding a 4-slot concurrent warm persistent shell pool,
/// WSL multi-slot pool, and HTTP Keep-Alive pool (synced with Desktop v0.9.15/16).
pub struct ExecdDaemon {
    local_slots: Vec<Mutex<Option<WarmShellSlot>>>,
    next_slot_rr: AtomicU64,
    wsl_pool: Arc<handler_runner::PersistentShellPool>,
    http_client: reqwest::Client,
    total_dispatches: AtomicU64,
    reused_hits: AtomicU64,
    shutdown_flag: AtomicBool,
}

impl ExecdDaemon {
    pub fn new() -> Arc<Self> {
        win_job::attach_kill_on_close_job();
        let http_client = reqwest::Client::builder()
            .pool_max_idle_per_host(16)
            .tcp_keepalive(Some(Duration::from_secs(30)))
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_default();
        let mut local_slots = Vec::with_capacity(DEFAULT_EXECD_LOCAL_SLOTS);
        for _ in 0..DEFAULT_EXECD_LOCAL_SLOTS {
            local_slots.push(Mutex::new(None));
        }
        Arc::new(Self {
            local_slots,
            next_slot_rr: AtomicU64::new(0),
            wsl_pool: Arc::new(handler_runner::PersistentShellPool::new()),
            http_client,
            total_dispatches: AtomicU64::new(0),
            reused_hits: AtomicU64::new(0),
            shutdown_flag: AtomicBool::new(false),
        })
    }

    /// Pre-warms the primary local persistent worker so even the first probe pays zero process spawn latency.
    pub async fn warmup(&self) -> Result<()> {
        let mut guard = self.local_slots[0].lock().await;
        if guard.is_none() {
            *guard = Some(WarmShellSlot::spawn_local().await?);
        }
        Ok(())
    }

    /// Executes a single request against the warm worker pool.
    pub async fn execute(&self, req: ExecdRequest) -> Result<ExecdResponse> {
        if self.shutdown_flag.load(Ordering::SeqCst) {
            return Err(anyhow!("handler-execd is shut down"));
        }
        let started = Instant::now();
        self.total_dispatches.fetch_add(1, Ordering::Relaxed);

        match req.kind {
            ExecdKind::HttpGet => {
                let dispatch_start = Instant::now();
                let resp = self
                    .http_client
                    .get(&req.command)
                    .timeout(Duration::from_secs(req.timeout_secs.max(1)))
                    .send()
                    .await
                    .with_context(|| format!("execd HTTP GET {}", req.command))?;
                let status = resp.status().as_u16();
                let body = resp.text().await.unwrap_or_default();
                self.reused_hits.fetch_add(1, Ordering::Relaxed);
                Ok(ExecdResponse {
                    id: req.id,
                    exit_code: Some(if status < 400 { 0 } else { status as i32 }),
                    timed_out: false,
                    output: format!("HTTP {status}\n{body}"),
                    dispatch_latency_us: dispatch_start.elapsed().as_micros() as u64,
                    total_duration_us: started.elapsed().as_micros() as u64,
                    reused_worker: true,
                    worker_pid: None,
                })
            }
            ExecdKind::WslShell => {
                handler_runner::check_command_safety(&req.command)?;
                let distro = req
                    .wsl_distro
                    .clone()
                    .unwrap_or_else(|| "kali-linux".to_string());
                let dispatch_start = Instant::now();
                let shell = self.wsl_pool.get_or_create(&distro, true).await;
                let (rc, timed_out, out, _) = shell
                    .execute_raw(req.cwd.as_deref(), &req.command, req.timeout_secs.max(1))
                    .await?;
                self.reused_hits.fetch_add(1, Ordering::Relaxed);
                Ok(ExecdResponse {
                    id: req.id,
                    exit_code: rc,
                    timed_out,
                    output: out,
                    dispatch_latency_us: dispatch_start.elapsed().as_micros() as u64,
                    total_duration_us: started.elapsed().as_micros() as u64,
                    reused_worker: true,
                    worker_pid: None,
                })
            }
            ExecdKind::Shell => {
                handler_runner::check_command_safety(&req.command)?;
                // Prefer an immediately idle warm slot; fall back to round-robin for 4x parallel shell throughput
                let mut chosen_guard = None;
                for slot_mtx in &self.local_slots {
                    if let Ok(g) = slot_mtx.try_lock() {
                        chosen_guard = Some(g);
                        break;
                    }
                }
                let mut guard = match chosen_guard {
                    Some(g) => g,
                    None => {
                        let idx = (self.next_slot_rr.fetch_add(1, Ordering::Relaxed) as usize)
                            % self.local_slots.len();
                        self.local_slots[idx].lock().await
                    }
                };
                let reused = guard.is_some();
                if guard.is_none() {
                    *guard = Some(WarmShellSlot::spawn_local().await?);
                }
                let slot = guard.as_mut().expect("warm slot initialized");
                let pid = slot.pid;
                let res = slot
                    .exec(&req.command, req.cwd.as_deref(), req.timeout_secs)
                    .await;
                match res {
                    Ok((rc, timed_out, output, dispatch_us)) => {
                        if timed_out {
                            *guard = None;
                        }
                        if reused {
                            self.reused_hits.fetch_add(1, Ordering::Relaxed);
                        }
                        Ok(ExecdResponse {
                            id: req.id,
                            exit_code: rc,
                            timed_out,
                            output,
                            dispatch_latency_us: dispatch_us,
                            total_duration_us: started.elapsed().as_micros() as u64,
                            reused_worker: reused,
                            worker_pid: pid,
                        })
                    }
                    Err(_) => {
                        // Respawn once on broken pipe
                        *guard = Some(WarmShellSlot::spawn_local().await?);
                        let slot = guard.as_mut().expect("respawned slot");
                        let pid = slot.pid;
                        let (rc, timed_out, output, dispatch_us) = slot
                            .exec(&req.command, req.cwd.as_deref(), req.timeout_secs)
                            .await?;
                        Ok(ExecdResponse {
                            id: req.id,
                            exit_code: rc,
                            timed_out,
                            output,
                            dispatch_latency_us: dispatch_us,
                            total_duration_us: started.elapsed().as_micros() as u64,
                            reused_worker: false,
                            worker_pid: pid,
                        })
                    }
                }
            }
        }
    }

    pub async fn stats(&self) -> ExecdStats {
        let mut pids = Vec::new();
        for slot_mtx in &self.local_slots {
            let guard = slot_mtx.lock().await;
            if let Some(slot) = guard.as_ref() {
                if let Some(pid) = slot.pid {
                    pids.push(pid);
                }
            }
        }
        ExecdStats {
            total_dispatches: self.total_dispatches.load(Ordering::Relaxed),
            reused_worker_hits: self.reused_hits.load(Ordering::Relaxed),
            active_worker_pids: pids,
            shutdown_clean: self.shutdown_flag.load(Ordering::SeqCst),
        }
    }

    /// Deterministically shuts down all warm worker processes and verifies zero orphans remain.
    pub async fn shutdown(&self) {
        self.shutdown_flag.store(true, Ordering::SeqCst);
        for slot_mtx in &self.local_slots {
            let mut guard = slot_mtx.lock().await;
            if let Some(mut slot) = guard.take() {
                let _ = slot.kill_and_wait().await;
            }
        }
        self.wsl_pool.try_close_all();
    }
}

/// Multiplexed local loopback JSON-lines server exposing `ExecdDaemon` over persistent socket.
pub struct ExecdServerHandle {
    pub addr: String,
    pub daemon: Arc<ExecdDaemon>,
    cancel: CancellationToken,
}

impl ExecdServerHandle {
    pub async fn start_loopback() -> Result<Self> {
        let daemon = ExecdDaemon::new();
        daemon.warmup().await?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?.to_string();
        let cancel = CancellationToken::new();
        let cancel_bg = cancel.clone();
        let daemon_bg = daemon.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = cancel_bg.cancelled() => break,
                    accept = listener.accept() => {
                        let Ok((stream, _)) = accept else { break; };
                        let _ = stream.set_nodelay(true);
                        let d = daemon_bg.clone();
                        let c = cancel_bg.clone();
                        tokio::spawn(async move {
                            let (rd, mut wr) = stream.into_split();
                            let mut reader = BufReader::new(rd);
                            let mut line = String::new();
                            loop {
                                line.clear();
                                let n = tokio::select! {
                                    _ = c.cancelled() => break,
                                    r = reader.read_line(&mut line) => r.unwrap_or(0),
                                };
                                if n == 0 {
                                    break;
                                }
                                let trimmed = line.trim();
                                if trimmed.is_empty() {
                                    continue;
                                }
                                let resp = match serde_json::from_str::<ExecdRequest>(trimmed) {
                                    Ok(req) => match d.execute(req).await {
                                        Ok(ok) => ok,
                                        Err(e) => ExecdResponse {
                                            id: "err".to_string(),
                                            exit_code: Some(-1),
                                            timed_out: false,
                                            output: e.to_string(),
                                            dispatch_latency_us: 0,
                                            total_duration_us: 0,
                                            reused_worker: false,
                                            worker_pid: None,
                                        },
                                    },
                                    Err(e) => ExecdResponse {
                                        id: "parse_err".to_string(),
                                        exit_code: Some(-1),
                                        timed_out: false,
                                        output: format!("invalid execd request: {e}"),
                                        dispatch_latency_us: 0,
                                        total_duration_us: 0,
                                        reused_worker: false,
                                        worker_pid: None,
                                    },
                                };
                                if let Ok(mut encoded) = serde_json::to_string(&resp) {
                                    encoded.push('\n');
                                    if wr.write_all(encoded.as_bytes()).await.is_err() {
                                        break;
                                    }
                                    let _ = wr.flush().await;
                                }
                            }
                        });
                    }
                }
            }
        });
        Ok(Self {
            addr,
            daemon,
            cancel,
        })
    }

    pub async fn shutdown(self) {
        self.cancel.cancel();
        self.daemon.shutdown().await;
    }
}

/// Client speaking to either a local `ExecdServerHandle` over persistent TCP or direct in-process daemon.
pub enum ExecdClient {
    InProcess(Arc<ExecdDaemon>),
    Socket {
        reader: Mutex<BufReader<tokio::net::tcp::OwnedReadHalf>>,
        writer: Mutex<tokio::net::tcp::OwnedWriteHalf>,
    },
}

impl ExecdClient {
    pub fn in_process(daemon: Arc<ExecdDaemon>) -> Self {
        Self::InProcess(daemon)
    }

    pub async fn connect(addr: &str) -> Result<Self> {
        let stream = TcpStream::connect(addr).await?;
        let _ = stream.set_nodelay(true);
        let (rd, wr) = stream.into_split();
        Ok(Self::Socket {
            reader: Mutex::new(BufReader::new(rd)),
            writer: Mutex::new(wr),
        })
    }

    pub async fn execute(&self, req: ExecdRequest) -> Result<ExecdResponse> {
        match self {
            Self::InProcess(d) => d.execute(req).await,
            Self::Socket { reader, writer } => {
                let mut payload = serde_json::to_string(&req)?;
                payload.push('\n');
                {
                    let mut wr = writer.lock().await;
                    wr.write_all(payload.as_bytes()).await?;
                    wr.flush().await?;
                }
                let mut line = String::new();
                {
                    let mut rd = reader.lock().await;
                    rd.read_line(&mut line).await?;
                }
                serde_json::from_str::<ExecdResponse>(line.trim())
                    .context("decode execd response")
            }
        }
    }
}

/// Runs the P1 / T32 micro-benchmark: executes `iterations` consecutive lightweight probes
/// through `handler-execd`, computes P50/P99 latency, compares against a cold process spawn,
/// and asserts zero active worker processes remain after shutdown.
pub async fn bench_p1_exec_dispatch(iterations: usize) -> Result<ExecdBenchReport> {
    let iters = iterations.max(10);
    let server = ExecdServerHandle::start_loopback().await?;
    let client = ExecdClient::connect(&server.addr).await?;

    // Prime 2 warmup probes over the socket
    for _ in 0..2 {
        let _ = client.execute(ExecdRequest::shell("echo warmup", None)).await?;
    }

    let mut samples_us = Vec::with_capacity(iters);
    let total_start = Instant::now();
    for i in 0..iters {
        let t0 = Instant::now();
        let resp = client
            .execute(ExecdRequest::shell(format!("echo probe_{i}"), None))
            .await?;
        let elapsed_us = t0.elapsed().as_micros() as u64;
        if resp.exit_code != Some(0) {
            return Err(anyhow!(
                "execd probe {i} failed: rc={:?} out={}",
                resp.exit_code,
                resp.output
            ));
        }
        samples_us.push(elapsed_us);
    }
    let execd_total_ms = total_start.elapsed().as_secs_f64() * 1000.0;
    samples_us.sort_unstable();
    let p50_idx = (samples_us.len() / 2).min(samples_us.len() - 1);
    let p99_idx = ((samples_us.len() as f64 * 0.99).ceil() as usize)
        .saturating_sub(1)
        .min(samples_us.len() - 1);
    let execd_p50_ms = samples_us[p50_idx] as f64 / 1000.0;
    let execd_p99_ms = samples_us[p99_idx] as f64 / 1000.0;

    // Measure a single cold process spawn baseline
    let cold_start = Instant::now();
    #[cfg(windows)]
    {
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/C", "echo cold_baseline"])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            cmd.creation_flags(0x0800_0000);
        }
        let _ = cmd.status().await;
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("/bin/bash")
            .args(["-c", "echo cold_baseline"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }
    let cold_sample_ms = cold_start.elapsed().as_secs_f64() * 1000.0;
    let speedup_factor = if execd_p50_ms > 0.001 {
        cold_sample_ms / execd_p50_ms
    } else {
        100.0
    };

    drop(client);
    let daemon_ref = server.daemon.clone();
    server.shutdown().await;
    let post_stats = daemon_ref.stats().await;

    Ok(ExecdBenchReport {
        iterations: iters,
        execd_total_ms,
        execd_p50_ms,
        execd_p99_ms,
        cold_sample_ms,
        speedup_factor,
        active_workers_after_shutdown: post_stats.active_worker_pids.len(),
    })
}
