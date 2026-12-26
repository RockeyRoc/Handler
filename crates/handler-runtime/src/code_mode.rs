//! L1: Programmatic Code Mode (`code_mode.rs`, Handler v0.8.0).
//!
//! Executes short Python scripts with the preloaded `h` SDK (`h.http`, `h.re`, `h.mcp`,
//! `h.submit_flag`, `h.blackboard`) inside a persistent/warm Python environment so
//! 20–50 sequential probes collapse into 1 turn with local noise filtering.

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
}

/// Persistent warm Python worker executing Code Mode scripts with zero per-call startup cost.
struct WarmPythonWorker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    _sdk_dir: PathBuf,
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
    async fn spawn(sdk_dir: PathBuf, server_url: &str) -> Result<Self> {
        ensure_h_sdk_materialized(&sdk_dir)?;
        let python = detect_python_binary();
        let mut cmd = Command::new(&python);
        cmd.args(["-u", "-c", PYTHON_WORKER_LOOP])
            .env("HANDLER_SDK_DIR", &sdk_dir)
            .env("HANDLER_SERVER_URL", server_url)
            .env("PYTHONIOENCODING", "utf-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            cmd.creation_flags(0x0800_0000);
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("spawn persistent python code-mode worker `{python}`"))?;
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
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                ready_line.clear();
                let n = reader.read_line(&mut ready_line).await?;
                if n == 0 {
                    return Err(anyhow!("python code-mode worker exited before ready"));
                }
                if ready_line.trim() == "__CODEMODE_READY__" {
                    break;
                }
            }
            Ok::<(), anyhow::Error>(())
        })
        .await
        .context("python code-mode worker handshake timed out")??;

        Ok(Self {
            child,
            stdin,
            stdout: reader,
            _sdk_dir: sdk_dir,
        })
    }

    async fn run_script(
        &mut self,
        code: &str,
        cwd: Option<&Path>,
        timeout_secs: u64,
    ) -> Result<(i32, String, String)> {
        let req_id = Uuid::new_v4().simple().to_string();
        let payload = serde_json::json!({
            "id": req_id,
            "code": code,
            "cwd": cwd.map(|p| p.to_string_lossy().to_string()),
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

/// Thread-safe L1 Programmatic Code Mode engine holding a persistent Python worker.
pub struct CodeModeEngine {
    sdk_dir: PathBuf,
    server_url: String,
    worker: Mutex<Option<WarmPythonWorker>>,
}

impl CodeModeEngine {
    pub fn new(sdk_dir: PathBuf, server_url: impl Into<String>) -> Self {
        Self {
            sdk_dir,
            server_url: server_url.into(),
            worker: Mutex::new(None),
        }
    }

    /// Executes a Python Code Mode script with `h` preloaded, capping inline return at `max_return_bytes`.
    pub async fn execute(
        &self,
        code: &str,
        cwd: Option<&Path>,
        timeout_secs: u64,
        max_return_bytes: usize,
    ) -> Result<CodeModeResult> {
        let started = Instant::now();
        let mut guard = self.worker.lock().await;
        let mut reused = guard.is_some();
        if guard.is_none() {
            *guard = Some(WarmPythonWorker::spawn(self.sdk_dir.clone(), &self.server_url).await?);
            reused = false;
        }
        let res = guard
            .as_mut()
            .expect("worker initialized")
            .run_script(code, cwd, timeout_secs)
            .await;

        let (rc, stdout, stderr) = match res {
            Ok(tuple) => tuple,
            Err(_) => {
                if let Some(mut old) = guard.take() {
                    old.kill().await;
                }
                *guard =
                    Some(WarmPythonWorker::spawn(self.sdk_dir.clone(), &self.server_url).await?);
                reused = false;
                guard
                    .as_mut()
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

        Ok(CodeModeResult {
            stdout: truncated_stdout,
            stderr,
            exit_code: rc,
            elapsed_ms: started.elapsed().as_millis() as u64,
            reused_worker: reused,
            raw_output_bytes,
            returned_bytes,
        })
    }

    pub async fn shutdown(&self) {
        let mut guard = self.worker.lock().await;
        if let Some(mut w) = guard.take() {
            w.kill().await;
        }
    }
}
