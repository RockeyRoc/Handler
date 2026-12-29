//! L1: Programmatic Code Mode (`code_mode.rs`, Handler v0.8.0).
//!
//! Executes short Python scripts with the preloaded `h` SDK (`h.http`, `h.re`, `h.mcp`,
//! `h.submit_flag`, `h.blackboard`) inside a persistent/warm Python environment so
//! 20–50 sequential probes collapse into 1 turn with local noise filtering.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;
use uuid::Uuid;

/// Embedded `h.py` SDK bundled directly into the binary so Code Mode works even without repo scripts/.
pub const EMBEDDED_H_SDK_PY: &str = include_str!("../../../scripts/lib/h.py");

/// Result returned by a single L1 Code Mode execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeModeResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub elapsed_ms: u64,
    pub reused_worker: bool,
    pub raw_output_bytes: usize,
    pub returned_bytes: usize,
    #[serde(default)]
    pub runtime_env: String,
}

/// Persistent warm Python worker executing Code Mode scripts with zero per-call startup cost.
struct WarmPythonWorker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    _sdk_dir: PathBuf,
    is_wsl: bool,
}

/// Converts a Windows / WSL-UNC / POSIX path into a WSL-native POSIX path.
fn windows_path_to_wsl_posix(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let norm = stripped.replace('\\', "/");
    for prefix in ["//wsl.localhost/", "//wsl$/"] {
        if let Some(rest) = norm.strip_prefix(prefix) {
            if let Some((_, tail)) = rest.split_once('/') {
                return format!("/{}", tail.trim_start_matches('/'));
            }
            return "/".to_string();
        }
    }
    let bytes = norm.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let tail = norm[2..].trim_start_matches('/');
        if tail.is_empty() {
            return format!("/mnt/{drive}");
        }
        return format!("/mnt/{drive}/{tail}");
    }
    norm
}

/// Determines whether Code Mode should run inside a WSL distro (e.g. `kali-linux`) based on
/// the workspace path (`\\wsl.localhost\<distro>\...`) and active `host_env`.
fn resolve_wsl_distro(host_env: Option<&str>, cwd: Option<&Path>) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    // 1. Explicit UNC path `\\wsl.localhost\<distro>\...` or `\\wsl$\<distro>\...` always wins
    if let Some(p) = cwd {
        let raw = p.to_string_lossy();
        let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
        let norm = stripped.replace('\\', "/");
        for prefix in ["//wsl.localhost/", "//wsl$/"] {
            if let Some(rest) = norm.strip_prefix(prefix) {
                let distro = rest.split('/').next().unwrap_or("").trim();
                if !distro.is_empty() {
                    return Some(distro.to_string());
                }
            }
        }
    }
    // 2. Explicit host_env selection (`wsl_kali`, `wsl:kali-linux`, `kali-linux`, etc.)
    let env_raw = host_env.map(str::trim).unwrap_or("");
    let low = env_raw.to_ascii_lowercase();
    if low.is_empty() || low == "host_local" || low == "local" || low.starts_with("ssh:") {
        return None;
    }
    if let Some(rest) = env_raw
        .strip_prefix("wsl:")
        .or_else(|| env_raw.strip_prefix("WSL:"))
    {
        let d = rest.trim();
        if !d.is_empty() {
            return Some(if d.eq_ignore_ascii_case("kali") {
                "kali-linux".to_string()
            } else {
                d.to_string()
            });
        }
    }
    if low == "wsl_kali" || low == "wsl" || low == "kali" || low == "kali-linux" {
        return Some("kali-linux".to_string());
    }
    if let Some(rest) = low.strip_prefix("wsl_") {
        if rest == "kali" {
            return Some("kali-linux".to_string());
        }
        if !rest.is_empty() {
            return Some(rest.to_string());
        }
    }
    None
}

const PYTHON_WORKER_LOOP: &str = r#"
import io, json, os, sys, traceback, contextlib

sdk_dir = os.environ.get("HANDLER_SDK_DIR")
if sdk_dir and sdk_dir not in sys.path:
    sys.path.insert(0, sdk_dir)

import h  # preload h SDK once

sys.stdout.write("__CODEMODE_READY__\n")
sys.stdout.flush()

for raw_line in sys.stdin:
    line = raw_line.strip()
    if not line:
        continue
    req = json.loads(line)
    req_id = req.get("id", "")
    code = req.get("code", "")
    cwd = req.get("cwd")
    if cwd and os.path.isdir(cwd):
        os.chdir(cwd)
    out_buf = io.StringIO()
    err_buf = io.StringIO()
    rc = 0
    ns = {"__name__": "__main__", "h": h}
    try:
        with contextlib.redirect_stdout(out_buf), contextlib.redirect_stderr(err_buf):
            exec(compile(code, "<handler_code_mode>", "exec"), ns, ns)
    except SystemExit as se:
        rc = int(se.code) if isinstance(se.code, int) else (0 if se.code is None else 1)
    except Exception:
        rc = 1
        traceback.print_exc(file=err_buf)
    resp = {
        "id": req_id,
        "exit_code": rc,
        "stdout": out_buf.getvalue(),
        "stderr": err_buf.getvalue(),
    }
    sys.stdout.write(json.dumps(resp, ensure_ascii=False) + "\n")
    sys.stdout.flush()
"#;

fn detect_python_binary() -> String {
    if let Ok(explicit) = std::env::var("HANDLER_PYTHON_BIN") {
        if !explicit.trim().is_empty() {
            return explicit;
        }
    }
    #[cfg(windows)]
    let candidates = ["python", "python3", "py"];
    #[cfg(not(windows))]
    let candidates = ["python3", "python"];

    for cand in candidates {
        let mut cmd = std::process::Command::new(cand);
        cmd.arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        if cmd.status().map(|s| s.success()).unwrap_or(false) {
            return cand.to_string();
        }
    }
    "python3".to_string()
}

/// Ensures `h.py` exists inside `sdk_dir` and returns the directory path.
pub fn ensure_h_sdk_materialized(sdk_dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(sdk_dir)?;
    let target = sdk_dir.join("h.py");
    let need_write = match std::fs::read_to_string(&target) {
        Ok(existing) => existing != EMBEDDED_H_SDK_PY,
        Err(_) => true,
    };
    if need_write {
        std::fs::write(&target, EMBEDDED_H_SDK_PY)?;
    }
    Ok(sdk_dir.to_path_buf())
}

impl WarmPythonWorker {
    async fn spawn(sdk_dir: PathBuf, server_url: &str, wsl_distro: Option<&str>) -> Result<Self> {
        ensure_h_sdk_materialized(&sdk_dir)?;
        let (mut cmd, spawn_label, is_wsl) = if let Some(distro) = wsl_distro {
            let wsl_sdk_dir = windows_path_to_wsl_posix(&sdk_dir);
            let mut c = Command::new("wsl.exe");
            c.args([
                "-d",
                distro,
                "--",
                "env",
                &format!("HANDLER_SDK_DIR={wsl_sdk_dir}"),
                &format!("HANDLER_SERVER_URL={server_url}"),
                "PYTHONIOENCODING=utf-8",
                "python3",
                "-u",
                "-c",
                PYTHON_WORKER_LOOP,
            ]);
            (c, format!("wsl.exe -d {distro} python3"), true)
        } else {
            let python = detect_python_binary();
            let mut c = Command::new(&python);
            c.args(["-u", "-c", PYTHON_WORKER_LOOP])
                .env("HANDLER_SDK_DIR", &sdk_dir)
                .env("HANDLER_SERVER_URL", server_url)
                .env("PYTHONIOENCODING", "utf-8");
            (c, python, false)
        };
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            cmd.creation_flags(0x0800_0000);
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("spawn persistent python code-mode worker `{spawn_label}`"))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("failed to open python worker stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("failed to open python worker stdout"))?;
        let mut reader = BufReader::new(stdout);
        let mut ready_line = String::new();
        tokio::time::timeout(Duration::from_secs(12), async {
            loop {
                ready_line.clear();
                let n = reader.read_line(&mut ready_line).await?;
                if n == 0 {
                    return Err(anyhow!("python code-mode worker ({spawn_label}) exited before ready"));
                }
                if ready_line.trim() == "__CODEMODE_READY__" {
                    break;
                }
            }
            Ok::<(), anyhow::Error>(())
        })
        .await
        .with_context(|| format!("python code-mode worker ({spawn_label}) handshake timed out"))??;

        Ok(Self {
            child,
            stdin,
            stdout: reader,
            _sdk_dir: sdk_dir,
            is_wsl,
        })
    }

    async fn run_script(
        &mut self,
        code: &str,
        cwd: Option<&Path>,
        timeout_secs: u64,
    ) -> Result<(i32, String, String)> {
        let req_id = Uuid::new_v4().simple().to_string();
        let resolved_cwd = cwd.map(|p| {
            if self.is_wsl {
                windows_path_to_wsl_posix(p)
            } else {
                p.to_string_lossy().to_string()
            }
        });
        let payload = serde_json::json!({
            "id": req_id,
            "code": code,
            "cwd": resolved_cwd,
        });
        let mut encoded = serde_json::to_string(&payload)?;
        encoded.push('\n');
        self.stdin.write_all(encoded.as_bytes()).await?;
        self.stdin.flush().await?;

        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(timeout_secs.max(1)), async {
            let n = self.stdout.read_line(&mut line).await?;
            if n == 0 {
                return Err(anyhow!("python code-mode worker EOF"));
            }
            Ok::<(), anyhow::Error>(())
        })
        .await
        .context("python code-mode script timed out")??;

        let val: serde_json::Value = serde_json::from_str(line.trim())
            .with_context(|| format!("decode code-mode worker response: {}", line.trim()))?;
        let rc = val.get("exit_code").and_then(|v| v.as_i64()).unwrap_or(1) as i32;
        let out = val
            .get("stdout")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let err = val
            .get("stderr")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        Ok((rc, out, err))
    }

    async fn kill(&mut self) {
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
    }
}

/// Thread-safe L1 Programmatic Code Mode engine holding persistent warm Python workers
/// keyed per execution environment (`local` vs `wsl:<distro>`).
pub struct CodeModeEngine {
    sdk_dir: PathBuf,
    server_url: String,
    workers: Mutex<HashMap<String, WarmPythonWorker>>,
}

impl CodeModeEngine {
    pub fn new(sdk_dir: PathBuf, server_url: impl Into<String>) -> Self {
        Self {
            sdk_dir,
            server_url: server_url.into(),
            workers: Mutex::new(HashMap::new()),
        }
    }

    /// Executes a Python Code Mode script with `h` preloaded, auto-routing to WSL Python3
    /// when `cwd` resides in WSL (`\\wsl.localhost\<distro>\...`).
    pub async fn execute(
        &self,
        code: &str,
        cwd: Option<&Path>,
        timeout_secs: u64,
        max_return_bytes: usize,
    ) -> Result<CodeModeResult> {
        self.execute_in_env(code, cwd, None, timeout_secs, max_return_bytes)
            .await
    }

    /// Executes a Python Code Mode script routed to the active `host_env` (WSL Kali Python3
    /// when `host_env` or `cwd` targets WSL, otherwise host local Python), with automatic fallback.
    pub async fn execute_in_env(
        &self,
        code: &str,
        cwd: Option<&Path>,
        host_env: Option<&str>,
        timeout_secs: u64,
        max_return_bytes: usize,
    ) -> Result<CodeModeResult> {
        let started = Instant::now();
        let desired_wsl = resolve_wsl_distro(host_env, cwd);
        let mut active_wsl = desired_wsl.clone();
        let mut key = match &active_wsl {
            Some(d) => format!("wsl:{d}"),
            None => "local".to_string(),
        };

        let mut guard = self.workers.lock().await;
        let mut reused = guard.contains_key(&key);
        if !reused {
            match WarmPythonWorker::spawn(
                self.sdk_dir.clone(),
                &self.server_url,
                active_wsl.as_deref(),
            )
            .await
            {
                Ok(worker) => {
                    guard.insert(key.clone(), worker);
                }
                Err(_) if active_wsl.is_some() => {
                    // Graceful fallback to local Python if WSL distro isn't reachable
                    active_wsl = None;
                    key = "local".to_string();
                    reused = guard.contains_key(&key);
                    if !reused {
                        let w = WarmPythonWorker::spawn(
                            self.sdk_dir.clone(),
                            &self.server_url,
                            None,
                        )
                        .await?;
                        guard.insert(key.clone(), w);
                    }
                }
                Err(e) => return Err(e),
            }
        }

        let res = guard
            .get_mut(&key)
            .expect("worker initialized")
            .run_script(code, cwd, timeout_secs)
            .await;

        let (rc, stdout, stderr) = match res {
            Ok(tuple) => tuple,
            Err(_) => {
                if let Some(mut old) = guard.remove(&key) {
                    old.kill().await;
                }
                let fresh = WarmPythonWorker::spawn(
                    self.sdk_dir.clone(),
                    &self.server_url,
                    active_wsl.as_deref(),
                )
                .await?;
                guard.insert(key.clone(), fresh);
                reused = false;
                guard
                    .get_mut(&key)
                    .expect("respawned worker")
                    .run_script(code, cwd, timeout_secs)
                    .await?
            }
        };

        let raw_output_bytes = stdout.len() + stderr.len();
        let limit = max_return_bytes.max(1024);
        let truncated_stdout = if stdout.len() > limit {
            let mut cut = limit;
            while cut > 0 && !stdout.is_char_boundary(cut) {
                cut -= 1;
            }
            format!(
                "{}\n...[code_mode truncated {}B -> {}B]",
                &stdout[..cut],
                stdout.len(),
                cut
            )
        } else {
            stdout
        };
        let returned_bytes = truncated_stdout.len() + stderr.len();
        let runtime_env = match active_wsl {
            Some(d) => format!("wsl:{d}"),
            None => {
                if cfg!(windows) {
                    "windows_python".to_string()
                } else {
                    "linux_python".to_string()
                }
            }
        };

        Ok(CodeModeResult {
            stdout: truncated_stdout,
            stderr,
            exit_code: rc,
            elapsed_ms: started.elapsed().as_millis() as u64,
            reused_worker: reused,
            raw_output_bytes,
            returned_bytes,
            runtime_env,
        })
    }

    pub async fn shutdown(&self) {
        let mut guard = self.workers.lock().await;
        for (_, mut w) in guard.drain() {
            w.kill().await;
        }
    }
}
