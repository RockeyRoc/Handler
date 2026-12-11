use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use handler_llm::estimate_tokens;
use handler_runner::{build_stdin_script, hidden_command, win_to_wsl_path};
use tokio::io::AsyncWriteExt;
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::{SwarmError, SwarmResult};
use crate::types::{now_epoch_ms, strip_ansi, WorkerHeartbeat, WorkerLifecycleState, WorkerOutputChunk};

/// Specification for executing an external CLI agent inside a WSL2 Kali `tmux` session.
#[derive(Debug, Clone)]
pub struct WslTmuxCommandSpec {
    pub distro: String,
    pub command: String,
    pub scratch_dir: PathBuf,
    pub env: HashMap<String, String>,
    pub proxy_inherit: bool,
    pub timeout_secs: u64,
}

/// Output and lifecycle result from `run_wsl_tmux`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WslTmuxExecutionResult {
    pub session_name: String,
    pub pane_pid: Option<u32>,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub cancelled: bool,
    pub crashed_without_exit_marker: bool,
    pub output: String,
    pub duration_ms: u64,
}

/// Runs a command inside an isolated WSL2 Kali `tmux` session (or native Linux `tmux`),
/// streaming log output incrementally and detecting abrupt session/pane crashes.
pub async fn run_wsl_tmux(
    spec: WslTmuxCommandSpec,
    worker_id: String,
    task_id: String,
    cancel: CancellationToken,
    output_tx: mpsc::Sender<WorkerOutputChunk>,
    heartbeat_tx: watch::Sender<WorkerHeartbeat>,
) -> SwarmResult<WslTmuxExecutionResult> {
    fs::create_dir_all(&spec.scratch_dir).map_err(|source| SwarmError::Io {
        path: spec.scratch_dir.clone(),
        source,
    })?;

    let session_name = format!("handler_{}", &Uuid::new_v4().simple().to_string()[..8]);
    let wrapper_host = spec.scratch_dir.join(format!(".tmux_{session_name}.sh"));
    let log_host = spec.scratch_dir.join(format!(".tmux_{session_name}.log"));
    let exit_host = spec.scratch_dir.join(format!(".tmux_{session_name}.exit"));

    let wsl_scratch = to_target_path(&spec.scratch_dir)?;
    let wsl_wrapper = to_target_path(&wrapper_host)?;
    let wsl_log = to_target_path(&log_host)?;
    let wsl_exit = to_target_path(&exit_host)?;

    let mut inner_cmd = String::new();
    for (k, v) in &spec.env {
        if is_valid_env_key(k) {
            inner_cmd.push_str(&format!("export {}='{}'\n", k, escape_single_quotes(v)));
        }
    }
    inner_cmd.push_str(&spec.command);

    let normalized_user = build_stdin_script(&inner_cmd, spec.proxy_inherit);
    let wrapper_script = format!(
        "#!/usr/bin/env bash\n\
         cd '{}'\n\
         (\n{}\n) > '{}' 2>&1\n\
         rc=$?\n\
         printf '%s\\n' \"$rc\" > '{}.tmp' && mv -f '{}.tmp' '{}'\n",
        escape_single_quotes(&wsl_scratch),
        normalized_user.trim_end_matches('\n'),
        escape_single_quotes(&wsl_log),
        escape_single_quotes(&wsl_exit),
        escape_single_quotes(&wsl_exit),
        escape_single_quotes(&wsl_exit),
    );
    fs::write(&wrapper_host, wrapper_script.as_bytes()).map_err(|source| SwarmError::Io {
        path: wrapper_host.clone(),
        source,
    })?;

    let launch_cmd = format!(
        "tmux new-session -d -P -F '#{{pane_pid}}' -s '{session}' -c '{cwd}' \"bash '{wrapper}'\"\n",
        session = session_name,
        cwd = escape_single_quotes(&wsl_scratch),
        wrapper = escape_single_quotes(&wsl_wrapper),
    );

    let start = Instant::now();
    let (launch_rc, launch_out) = run_target_bash(&spec.distro, &launch_cmd).await?;
    if launch_rc != 0 {
        cleanup_tmux_files(&wrapper_host, &log_host, &exit_host);
        return Err(SwarmError::Tmux(format!(
            "failed to start tmux session '{session_name}' (rc={launch_rc}): {}",
            launch_out.trim()
        )));
    }

    let pane_pid = launch_out
        .lines()
        .find_map(|l| l.trim().parse::<u32>().ok());

    heartbeat_tx.send_modify(|hb| {
        hb.state = WorkerLifecycleState::Running;
        hb.pid = pane_pid;
        hb.tmux_session = Some(session_name.clone());
        hb.last_beat_at_ms = now_epoch_ms();
    });

    let mut log_offset: u64 = 0;
    let mut collected = String::new();
    let mut exit_code: Option<i32> = None;
    let mut timed_out = false;
    let mut cancelled = false;
    let mut crashed_without_exit_marker = false;

    let mut poll_interval = tokio::time::interval(Duration::from_millis(120));
    let timeout_sleep = tokio::time::sleep(Duration::from_secs(spec.timeout_secs.max(1)));
    tokio::pin!(timeout_sleep);
    let mut tick_count: u64 = 0;

    loop {
        tokio::select! {
            _ = poll_interval.tick() => {
                tick_count += 1;
                tail_log_file(
                    &log_host,
                    &mut log_offset,
                    &mut collected,
                    &worker_id,
                    &task_id,
                    &output_tx,
                    &heartbeat_tx,
                );

                if let Some(code) = read_exit_marker(&exit_host) {
                    tail_log_file(
                        &log_host,
                        &mut log_offset,
                        &mut collected,
                        &worker_id,
                        &task_id,
                        &output_tx,
                        &heartbeat_tx,
                    );
                    exit_code = Some(code);
                    break;
                }

                // Periodically verify the tmux session is still alive if .exit hasn't been written.
                if tick_count % 4 == 0 {
                    let alive = check_tmux_session_alive(&spec.distro, &session_name).await;
                    if !alive {
                        // Brief re-check to eliminate clean-exit race where tmux closes right as .exit flushes.
                        tokio::time::sleep(Duration::from_millis(60)).await;
                        tail_log_file(
                            &log_host,
                            &mut log_offset,
                            &mut collected,
                            &worker_id,
                            &task_id,
                            &output_tx,
                            &heartbeat_tx,
                        );
                        if let Some(code) = read_exit_marker(&exit_host) {
                            exit_code = Some(code);
                        } else {
                            crashed_without_exit_marker = true;
                        }
                        break;
                    }
                }
            }
            _ = cancel.cancelled() => {
                cancelled = true;
                kill_tmux_session(&spec.distro, &session_name).await;
                tail_log_file(
                    &log_host,
                    &mut log_offset,
                    &mut collected,
                    &worker_id,
                    &task_id,
                    &output_tx,
                    &heartbeat_tx,
                );
                break;
            }
            _ = &mut timeout_sleep => {
                timed_out = true;
                kill_tmux_session(&spec.distro, &session_name).await;
                tail_log_file(
                    &log_host,
                    &mut log_offset,
                    &mut collected,
                    &worker_id,
                    &task_id,
                    &output_tx,
                    &heartbeat_tx,
                );
                break;
            }
        }
    }

    cleanup_tmux_files(&wrapper_host, &log_host, &exit_host);
    let duration_ms = start.elapsed().as_millis() as u64;

    Ok(WslTmuxExecutionResult {
        session_name,
        pane_pid,
        exit_code,
        timed_out,
        cancelled,
        crashed_without_exit_marker,
        output: collected,
        duration_ms,
    })
}

fn to_target_path(path: &Path) -> SwarmResult<String> {
    if cfg!(windows) {
        Ok(win_to_wsl_path(&path.to_string_lossy())?)
    } else {
        Ok(path.to_string_lossy().into_owned())
    }
}

fn escape_single_quotes(raw: &str) -> String {
    raw.replace('\'', "'\\''")
}

fn is_valid_env_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !key.chars().next().unwrap_or('0').is_ascii_digit()
}

async fn run_target_bash(distro: &str, script: &str) -> SwarmResult<(i32, String)> {
    let mut cmd = if cfg!(windows) {
        let mut c = hidden_command("wsl.exe");
        c.arg("-d").arg(distro).arg("--").arg("bash").arg("-s");
        c
    } else {
        let mut c = hidden_command("/bin/bash");
        c.arg("-s");
        c
    };

    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .map_err(|e| SwarmError::Tmux(format!("failed to spawn tmux control shell: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        let normalized = script.replace("\r\n", "\n");
        let _ = stdin.write_all(normalized.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }

    let out = child
        .wait_with_output()
        .await
        .map_err(|e| SwarmError::Tmux(format!("tmux control shell wait failed: {e}")))?;

    let mut combined = String::from_utf8_lossy(&out.stdout).into_owned();
    let err = String::from_utf8_lossy(&out.stderr);
    if !err.is_empty() {
        if !combined.is_empty() && !combined.ends_with('\n') {
            combined.push('\n');
        }
        combined.push_str(&err);
    }
    Ok((out.status.code().unwrap_or(-1), combined))
}

async fn check_tmux_session_alive(distro: &str, session_name: &str) -> bool {
    let script = format!("tmux has-session -t '{session_name}' 2>/dev/null\n");
    matches!(run_target_bash(distro, &script).await, Ok((0, _)))
}

async fn kill_tmux_session(distro: &str, session_name: &str) {
    let script = format!("tmux kill-session -t '{session_name}' 2>/dev/null || true\n");
    let _ = run_target_bash(distro, &script).await;
}

fn read_exit_marker(exit_host: &Path) -> Option<i32> {
    let raw = fs::read_to_string(exit_host).ok()?;
    raw.trim().parse::<i32>().ok()
}

fn tail_log_file(
    log_host: &Path,
    offset: &mut u64,
    collected: &mut String,
    worker_id: &str,
    task_id: &str,
    output_tx: &mpsc::Sender<WorkerOutputChunk>,
    heartbeat_tx: &watch::Sender<WorkerHeartbeat>,
) {
    let Ok(mut file) = File::open(log_host) else {
        return;
    };
    let Ok(meta) = file.metadata() else {
        return;
    };
    if meta.len() <= *offset {
        return;
    }
    if file.seek(SeekFrom::Start(*offset)).is_err() {
        return;
    }
    let mut buf = Vec::new();
    if file.read_to_end(&mut buf).is_err() || buf.is_empty() {
        return;
    }
    *offset += buf.len() as u64;

    let clean = strip_ansi(&String::from_utf8_lossy(&buf));
    if clean.is_empty() {
        return;
    }

    collected.push_str(&clean);
    let total_tokens = estimate_tokens(collected);
    let now = now_epoch_ms();

    heartbeat_tx.send_modify(|hb| {
        hb.estimated_tokens = total_tokens;
        hb.last_output_at_ms = now;
        hb.last_beat_at_ms = now;
    });

    let _ = output_tx.try_send(WorkerOutputChunk {
        worker_id: worker_id.to_string(),
        task_id: task_id.to_string(),
        text: clean,
        is_stderr: false,
        timestamp_ms: now,
    });
}

fn cleanup_tmux_files(wrapper_host: &Path, log_host: &Path, exit_host: &Path) {
    let _ = fs::remove_file(wrapper_host);
    let _ = fs::remove_file(log_host);
    let _ = fs::remove_file(exit_host);
}
