use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use handler_llm::estimate_tokens;
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::sync::CancellationToken;

use crate::error::{SwarmError, SwarmResult};
use crate::types::{now_epoch_ms, strip_ansi, WorkerHeartbeat, WorkerLifecycleState, WorkerOutputChunk};

/// Specification for executing an external CLI agent inside a host PTY (Windows ConPTY / Unix PTY).
#[derive(Debug, Clone)]
pub struct PtyCommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: HashMap<String, String>,
    pub stdin_payload: Option<String>,
    pub timeout_secs: u64,
    pub rows: u16,
    pub cols: u16,
}

impl Default for PtyCommandSpec {
    fn default() -> Self {
        Self {
            program: String::new(),
            args: Vec::new(),
            cwd: PathBuf::from("."),
            env: HashMap::new(),
            stdin_payload: None,
            timeout_secs: 120,
            rows: 40,
            cols: 160,
        }
    }
}

/// Output and lifecycle result from `run_host_pty`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PtyExecutionResult {
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub cancelled: bool,
    pub output: String,
    pub duration_ms: u64,
    pub pid: Option<u32>,
}

/// Runs a host command inside a native PTY (Windows ConPTY / Linux PTY) with streaming output,
/// live heartbeat updates, timeout enforcement, and `CancellationToken` kill support.
pub async fn run_host_pty(
    spec: PtyCommandSpec,
    worker_id: String,
    task_id: String,
    cancel: CancellationToken,
    output_tx: mpsc::Sender<WorkerOutputChunk>,
    heartbeat_tx: watch::Sender<WorkerHeartbeat>,
) -> SwarmResult<PtyExecutionResult> {
    std::fs::create_dir_all(&spec.cwd).map_err(|source| SwarmError::Io {
        path: spec.cwd.clone(),
        source,
    })?;

    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: spec.rows.max(24),
            cols: spec.cols.max(80),
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| SwarmError::Pty(format!("failed to open host PTY: {e}")))?;

    let mut cmd = build_pty_command(&spec);
    cmd.cwd(&spec.cwd);
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }

    let start = Instant::now();
    let mut child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| SwarmError::Pty(format!("failed to spawn '{}': {e}", spec.program)))?;

    // Drop slave immediately so the master reader reliably sees EOF on Windows ConPTY.
    drop(pair.slave);

    let pid = child.process_id();
    let mut killer = child.clone_killer();

    heartbeat_tx.send_modify(|hb| {
        hb.state = WorkerLifecycleState::Running;
        hb.pid = pid;
        hb.last_beat_at_ms = now_epoch_ms();
    });

    if let Some(ref stdin_data) = spec.stdin_payload {
        if let Ok(mut writer) = pair.master.take_writer() {
            let _ = writer.write_all(stdin_data.as_bytes());
            let _ = writer.flush();
            drop(writer);
        }
    }

    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| SwarmError::Pty(format!("failed to clone PTY reader: {e}")))?;

    let collected = Arc::new(Mutex::new(String::new()));
    let collected_reader = Arc::clone(&collected);
    let hb_reader = heartbeat_tx.clone();
    let wid_reader = worker_id.clone();
    let tid_reader = task_id.clone();

    let mut reader_handle = tokio::task::spawn_blocking(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let raw = String::from_utf8_lossy(&buf[..n]);
                    let clean = strip_ansi(&raw);
                    if !clean.is_empty() {
                        let total_tokens = {
                            let mut guard = collected_reader
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            guard.push_str(&clean);
                            estimate_tokens(&guard)
                        };
                        let now = now_epoch_ms();
                        hb_reader.send_modify(|hb| {
                            hb.estimated_tokens = total_tokens;
                            hb.last_output_at_ms = now;
                            hb.last_beat_at_ms = now;
                        });
                        let _ = output_tx.try_send(WorkerOutputChunk {
                            worker_id: wid_reader.clone(),
                            task_id: tid_reader.clone(),
                            text: clean,
                            is_stderr: false,
                            timestamp_ms: now,
                        });
                    }
                }
                Err(_) => break,
            }
        }
    });

    let (wait_tx, wait_rx) = oneshot::channel::<Result<i32, String>>();
    tokio::task::spawn_blocking(move || {
        let res = match child.wait() {
            Ok(status) => Ok(status.exit_code() as i32),
            Err(err) => Err(err.to_string()),
        };
        let _ = wait_tx.send(res);
    });

    let timeout_dur = Duration::from_secs(spec.timeout_secs.max(1));
    let timeout_sleep = tokio::time::sleep(timeout_dur);
    tokio::pin!(timeout_sleep);

    let mut exit_code: Option<i32> = None;
    let mut timed_out = false;
    let mut cancelled = false;

    tokio::select! {
        wait_res = wait_rx => {
            match wait_res {
                Ok(Ok(code)) => exit_code = Some(code),
                Ok(Err(err)) => {
                    drop(pair.master);
                    return Err(SwarmError::Pty(format!("PTY child wait failed: {err}")));
                }
                Err(_) => {
                    drop(pair.master);
                    return Err(SwarmError::Pty("PTY waiter task dropped unexpectedly".to_string()));
                }
            }
        }
        _ = cancel.cancelled() => {
            cancelled = true;
            let _ = killer.kill();
        }
        _ = &mut timeout_sleep => {
            timed_out = true;
            let _ = killer.kill();
        }
    }

    // Allow briefly buffered ConPTY bytes to flush, then drop master so the reader unblocks cleanly.
    tokio::select! {
        _ = &mut reader_handle => {}
        _ = tokio::time::sleep(Duration::from_millis(250)) => {
            drop(pair.master);
            let _ = tokio::time::timeout(Duration::from_millis(150), reader_handle).await;
        }
    }

    let output = collected.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let duration_ms = start.elapsed().as_millis() as u64;

    Ok(PtyExecutionResult {
        exit_code,
        timed_out,
        cancelled,
        output,
        duration_ms,
        pid,
    })
}

fn build_pty_command(spec: &PtyCommandSpec) -> CommandBuilder {
    let lower = spec.program.to_ascii_lowercase();
    if cfg!(windows) && (lower.ends_with(".bat") || lower.ends_with(".cmd")) {
        let mut cmd = CommandBuilder::new("cmd.exe");
        cmd.arg("/c");
        cmd.arg(&spec.program);
        for arg in &spec.args {
            cmd.arg(arg);
        }
        return cmd;
    }

    let mut cmd = CommandBuilder::new(&spec.program);
    for arg in &spec.args {
        cmd.arg(arg);
    }
    cmd
}
