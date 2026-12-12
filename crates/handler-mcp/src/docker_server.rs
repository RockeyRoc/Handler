use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use handler_core::hidden_std_command;
use handler_runner::hidden_command;
use handler_store::{DockerSessionRecord, DockerToolSlotRecord, GraphStore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::builtin::{text_err, text_ok, BuiltinMcpServer};
use crate::error::{McpError, McpResult};
use crate::protocol::{McpCallResult, McpToolInfo};

const MANAGED_LABEL: &str = "handler.managed=true";
const DEFAULT_TIMEOUT_SECS: u64 = 120;
const MIN_TIMEOUT_SECS: u64 = 10;
const MAX_TIMEOUT_SECS: u64 = 600;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerImageDto {
    pub id: String,
    pub repository: String,
    pub tag: String,
    pub size: String,
    pub created_since: String,
    pub full_ref: String,
    pub is_slot_image: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerContainerDto {
    pub id: String,
    pub name: String,
    pub image: String,
    pub status: String,
    pub ports: String,
    pub managed: bool,
    pub session_id: Option<String>,
    pub slot_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerSlotStatusDto {
    pub slot: DockerToolSlotRecord,
    pub image_present: bool,
    pub active_session: Option<DockerSessionRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerOverviewDto {
    pub available: bool,
    pub version: Option<String>,
    pub error: Option<String>,
    pub work_root: String,
    pub slots: Vec<DockerSlotStatusDto>,
    pub challenge_images: Vec<DockerImageDto>,
    pub managed_containers: Vec<DockerContainerDto>,
    pub active_sessions: Vec<DockerSessionRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerArchiveImportResult {
    pub archive_path: String,
    pub format: String,
    pub bytes_processed: u64,
    pub loaded_images: Vec<String>,
    pub stdout: String,
}

/// Strips Windows UNC extended-length path prefixes (`\\?\` and `\\?\UNC\`) so Docker CLI
/// receives standard `C:\...` or `\\server\share\...` host volume mount paths (`design-v0-6-1.md` §4.1).
pub fn strip_unc_prefix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// Canonicalizes `path` and strips any Windows `\\?\` extended-length prefix.
pub fn canonicalize_clean(path: &Path) -> io::Result<PathBuf> {
    fs::canonicalize(path).map(|p| strip_unc_prefix(&p))
}

/// Resolves the Docker CLI executable safely across Windows and Unix (`design-v0-6-1.md` §4.1).
/// On Windows, strictly resolves `docker.exe` (never extensionless POSIX wrapper `docker` which
/// causes `CreateProcessW` `os error 193: %1 is not a valid Win32 application`).
pub fn resolve_docker_binary() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(path_os) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_os) {
                let cand = dir.join("docker.exe");
                if cand.is_file() {
                    return strip_unc_prefix(&cand);
                }
            }
        }
        let mut known_candidates: Vec<PathBuf> = vec![
            PathBuf::from(r"C:\Program Files\Docker\Docker\resources\bin\docker.exe"),
        ];
        if let Ok(pf) = std::env::var("ProgramFiles") {
            known_candidates.push(PathBuf::from(pf).join(r"Docker\Docker\resources\bin\docker.exe"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            known_candidates.push(
                PathBuf::from(local).join(r"Programs\Docker\Docker\resources\bin\docker.exe"),
            );
        }
        for cand in known_candidates {
            if cand.is_file() {
                return strip_unc_prefix(&cand);
            }
        }
        if let Ok(out) = hidden_std_command("where.exe")
            .arg("docker.exe")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let trimmed = line.trim();
                    if trimmed.to_ascii_lowercase().ends_with(".exe") {
                        let pb = PathBuf::from(trimmed);
                        if pb.is_file() {
                            return strip_unc_prefix(&pb);
                        }
                    }
                }
            }
        }
        PathBuf::from("docker.exe")
    }
    #[cfg(not(windows))]
    {
        if let Some(path_os) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_os) {
                let cand = dir.join("docker");
                if cand.is_file() {
                    return cand;
                }
            }
        }
        PathBuf::from("docker")
    }
}

fn docker_std_command() -> std::process::Command {
    let bin = resolve_docker_binary();
    hidden_std_command(&bin)
}

fn docker_tokio_command() -> tokio::process::Command {
    let bin = resolve_docker_binary();
    hidden_command(&bin)
}

/// Validates that `workdir_rel` is a safe relative path strictly contained inside `work_root`.
/// Rejects absolute paths, `..`, drive prefixes, and symlink escapes outside `work_root`.
pub fn resolve_safe_docker_workdir(work_root: &Path, workdir_rel: &str) -> McpResult<PathBuf> {
    fs::create_dir_all(work_root)
        .map_err(|e| McpError::Config(format!("创建容器工作目录根失败: {e}")))?;
    let canon_root = canonicalize_clean(work_root)
        .map_err(|e| McpError::Config(format!("解析容器工作目录根失败: {e}")))?;

    let trimmed = workdir_rel.trim().replace('\\', "/");
    let clean_rel = trimmed.trim_start_matches("./");
    if clean_rel.is_empty() || clean_rel == "." {
        return Ok(canon_root);
    }

    let rel_path = Path::new(clean_rel);
    if rel_path.is_absolute() {
        return Err(McpError::Config(format!(
            "安全拒绝: workdir 必须为相对路径，禁止绝对路径 `{workdir_rel}`"
        )));
    }
    for comp in rel_path.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(McpError::Config(format!(
                    "安全拒绝: workdir 包含越界路径片段 `{workdir_rel}`"
                )));
            }
        }
    }

    let candidate = canon_root.join(rel_path);
    if candidate.exists() {
        let canon_cand = canonicalize_clean(&candidate)
            .map_err(|e| McpError::Config(format!("解析 workdir 失败: {e}")))?;
        if !canon_cand.starts_with(&canon_root) {
            return Err(McpError::Config(format!(
                "安全拒绝: workdir `{workdir_rel}` 通过符号链接逃逸出 CTF_WORK_ROOT"
            )));
        }
        return Ok(canon_cand);
    }

    // Create missing relative directory under canon_root, verifying ancestors do not symlink out.
    let mut cur = canon_root.clone();
    for comp in rel_path.components() {
        if let Component::Normal(seg) = comp {
            cur.push(seg);
            if cur.exists() {
                let c = canonicalize_clean(&cur)
                    .map_err(|e| McpError::Config(format!("解析目录失败: {e}")))?;
                if !c.starts_with(&canon_root) {
                    return Err(McpError::Config(format!(
                        "安全拒绝: workdir `{workdir_rel}` 中存在越界符号链接"
                    )));
                }
                cur = c;
            } else {
                fs::create_dir_all(&cur)
                    .map_err(|e| McpError::Config(format!("创建 workdir 子目录失败: {e}")))?;
            }
        }
    }
    let canon_final = canonicalize_clean(&cur)
        .map_err(|e| McpError::Config(format!("验证 workdir 失败: {e}")))?;
    if !canon_final.starts_with(&canon_root) {
        return Err(McpError::Config(format!(
            "安全拒绝: workdir `{workdir_rel}` 超出允许根目录"
        )));
    }
    Ok(canon_final)
}

/// Validates and normalizes container network mode. Defaults to `"none"`.
/// Returns `(normalized_mode, requires_gate)`.
pub fn validate_network_mode(raw: Option<&str>) -> McpResult<(String, bool)> {
    let mode = raw.unwrap_or("none").trim().to_ascii_lowercase();
    if mode.is_empty() || mode == "none" {
        return Ok(("none".to_string(), false));
    }
    if matches!(mode.as_str(), "bridge" | "host") {
        return Ok((mode, true));
    }
    Err(McpError::Config(format!(
        "不支持的容器网络模式 `{mode}`，仅允许 none / bridge / host"
    )))
}

/// Validates argv array (no empty argv). Always passed directly to `Command::args` without shell interpolation.
pub fn validate_exec_args(args: &[String]) -> McpResult<Vec<String>> {
    if args.is_empty() || args[0].trim().is_empty() {
        return Err(McpError::Config(
            "cmd 参数数组不能为空，且必须使用参数数组形式（禁止 shell 拼接）".to_string(),
        ));
    }
    Ok(args.to_vec())
}

/// Builds the exact argv vector for `docker run --rm ...` with security guardrails.
pub fn build_ephemeral_run_argv(
    container_name: &str,
    image: &str,
    host_workdir: &Path,
    network: &str,
    cmd_args: &[String],
) -> Vec<String> {
    let clean_host = strip_unc_prefix(host_workdir);
    let host_str = clean_host.to_string_lossy().replace('\\', "/");
    let mount_spec = format!("{host_str}:/work");
    let mut argv = vec![
        "run".to_string(),
        "--rm".to_string(),
        "--name".to_string(),
        container_name.to_string(),
        "--label".to_string(),
        MANAGED_LABEL.to_string(),
        "--network".to_string(),
        network.to_string(),
        "-v".to_string(),
        mount_spec,
        "-w".to_string(),
        "/work".to_string(),
    ];
    // Reset custom image ENTRYPOINT (e.g. denoland/deno, sagemath) when explicitly invoking sh/bash
    if cmd_args
        .first()
        .is_some_and(|c| matches!(c.as_str(), "sh" | "bash" | "/bin/sh" | "/bin/bash"))
    {
        argv.push("--entrypoint".to_string());
        argv.push(String::new());
    }
    argv.push(image.to_string());
    argv.extend(cmd_args.iter().cloned());
    argv
}

/// Automatically matches an already-installed local Docker image for a builtin tool slot
/// when the default registry tag is not pulled locally (e.g. `ctf-workbench/*`, `denoland/deno:2.5.3`).
fn match_local_image_for_slot(
    slot_id: &str,
    configured_image: &str,
    local_images: &[DockerImageDto],
) -> Option<String> {
    if local_images
        .iter()
        .any(|i| i.full_ref == configured_image || i.repository == configured_image)
    {
        return Some(configured_image.to_string());
    }
    let patterns: &[&str] = match slot_id {
        "pwn" => &["pwn-toolchain", "pwndocker", "pwn-"],
        "forensics" => &["misc-forensics", "kali-rolling", "forensics"],
        "iot" => &["blockchain-iot", "iot", "ubuntu"],
        "sage" => &["sagemath", "sage"],
        "java8" => &["temurin:8", "openjdk:8", "jdk8", "java-8"],
        "java" => &["temurin:17", "reverse-java", "temurin:25", "openjdk"],
        "deno" => &["denoland/deno", "deno"],
        "python" => &["python-base", "python:3."],
        _ => &[],
    };
    for pat in patterns {
        if let Some(hit) = local_images
            .iter()
            .find(|i| i.full_ref.to_ascii_lowercase().contains(pat) && !i.full_ref.contains("<none>"))
        {
            return Some(hit.full_ref.clone());
        }
    }
    None
}

/// Rust-native Docker Workbench & Container Sandbox Engine.
pub struct DockerEngine {
    inner: Mutex<DockerEngineInner>,
}

struct DockerEngineInner {
    work_root: PathBuf,
    db_path: PathBuf,
}

impl DockerEngine {
    pub fn open(work_root: PathBuf, db_path: PathBuf) -> McpResult<Self> {
        let _ = fs::create_dir_all(&work_root);
        let store = GraphStore::open(&db_path)
            .map_err(|e| McpError::Config(format!("打开容器配置库失败: {e}")))?;
        let _ = store.ensure_default_docker_slots();
        Ok(Self {
            inner: Mutex::new(DockerEngineInner { work_root, db_path }),
        })
    }

    pub fn work_root(&self) -> PathBuf {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .work_root
            .clone()
    }

    pub fn set_work_root(&self, new_root: PathBuf) -> McpResult<String> {
        fs::create_dir_all(&new_root)
            .map_err(|e| McpError::Config(format!("创建 CTF_WORK_ROOT 失败: {e}")))?;
        let canon = canonicalize_clean(&new_root).unwrap_or_else(|_| strip_unc_prefix(&new_root));
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.work_root = canon.clone();
        Ok(canon.to_string_lossy().to_string())
    }

    fn open_store(&self) -> McpResult<GraphStore> {
        let db_path = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .db_path
            .clone();
        GraphStore::open(&db_path)
            .map_err(|e| McpError::Config(format!("打开 Docker 数据库失败: {e}")))
    }

    pub fn list_slots(&self) -> McpResult<Vec<DockerToolSlotRecord>> {
        let store = self.open_store()?;
        store
            .list_docker_tool_slots()
            .map_err(|e| McpError::Config(e.to_string()))
    }

    pub fn upsert_slot(&self, slot: DockerToolSlotRecord) -> McpResult<Vec<DockerToolSlotRecord>> {
        let store = self.open_store()?;
        store
            .upsert_docker_tool_slot(&slot)
            .map_err(|e| McpError::Config(e.to_string()))?;
        store
            .list_docker_tool_slots()
            .map_err(|e| McpError::Config(e.to_string()))
    }

    pub fn list_active_sessions(&self) -> McpResult<Vec<DockerSessionRecord>> {
        let store = self.open_store()?;
        store
            .list_docker_sessions(true)
            .map_err(|e| McpError::Config(e.to_string()))
    }

    /// Probes Docker CLI & Daemon availability without popping a Windows console window.
    pub fn check_daemon(&self) -> (bool, Option<String>, Option<String>) {
        let out = docker_std_command()
            .args(["info", "--format", "{{.ServerVersion}}"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output();
        match out {
            Ok(o) if o.status.success() => {
                let ver = String::from_utf8_lossy(&o.stdout).trim().to_string();
                let ver_opt = if ver.is_empty() {
                    Some("ready".to_string())
                } else {
                    Some(ver)
                };
                (true, ver_opt, None)
            }
            Ok(o) => {
                let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                (
                    false,
                    None,
                    Some(if err.is_empty() {
                        "Docker 守护进程未启动".to_string()
                    } else {
                        err
                    }),
                )
            }
            Err(e) => (
                false,
                None,
                Some(format!("未检测到 Docker CLI（可继续使用主机/WSL 模式）: {e}")),
            ),
        }
    }

    /// Fast preflight before opening a Docker PTY (`design-v0-6-1.md` §4.1):
    /// checks daemon liveness (2.5s budget) and optional local image presence.
    pub fn preflight_for_pty(&self, image_to_run: Option<&str>) -> McpResult<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let res = docker_std_command()
                .args(["info", "--format", "{{.ServerVersion}}"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output();
            let _ = tx.send(res);
        });
        match rx.recv_timeout(Duration::from_millis(2500)) {
            Ok(Ok(o)) if o.status.success() => {}
            Ok(Ok(o)) => {
                let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
                return Err(McpError::Config(format!(
                    "DOCKER_DAEMON_OFFLINE: Docker Desktop 未启动或守护进程未就绪。请先启动 Docker Desktop 后重试。{}",
                    if stderr.is_empty() { String::new() } else { format!(" ({stderr})") }
                )));
            }
            Ok(Err(e)) => {
                return Err(McpError::Config(format!(
                    "DOCKER_DAEMON_OFFLINE: 未找到可用的 Docker 可执行文件（已检索 docker.exe）: {e}"
                )));
            }
            Err(_) => {
                return Err(McpError::Config(
                    "DOCKER_DAEMON_OFFLINE: Docker 守护进程探测超时（>2.5s），请确认 Docker Desktop 已完全启动。".to_string(),
                ));
            }
        }
        if let Some(img) = image_to_run.map(str::trim).filter(|s| !s.is_empty()) {
            let inspect = docker_std_command()
                .args(["image", "inspect", img])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if !matches!(inspect, Ok(s) if s.success()) {
                return Err(McpError::Config(format!(
                    "DOCKER_IMAGE_MISSING:{img}: 本地尚未拉取镜像 `{img}`，请先拉取或导入镜像后再打开容器终端。"
                )));
            }
        }
        Ok(())
    }

    pub fn list_local_images(&self, slot_images: &HashSet<String>) -> Vec<DockerImageDto> {
        let out = docker_std_command()
            .args(["image", "ls", "--format", "{{json .}}"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output();
        let Ok(o) = out else {
            return Vec::new();
        };
        if !o.status.success() {
            return Vec::new();
        }
        let stdout = String::from_utf8_lossy(&o.stdout);
        let mut images = Vec::new();
        for line in stdout.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
                let repo = v
                    .get("Repository")
                    .and_then(Value::as_str)
                    .unwrap_or("<none>")
                    .to_string();
                let tag = v
                    .get("Tag")
                    .and_then(Value::as_str)
                    .unwrap_or("<none>")
                    .to_string();
                let full_ref = if tag == "<none>" {
                    repo.clone()
                } else {
                    format!("{repo}:{tag}")
                };
                let is_slot = slot_images.contains(&full_ref)
                    || slot_images.contains(&repo)
                    || (tag == "latest" && slot_images.contains(&format!("{repo}:latest")));
                images.push(DockerImageDto {
                    id: v
                        .get("ID")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    repository: repo,
                    tag,
                    size: v
                        .get("Size")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    created_since: v
                        .get("CreatedSince")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    full_ref,
                    is_slot_image: is_slot,
                });
            }
        }
        images
    }

    pub fn list_managed_containers(&self) -> Vec<DockerContainerDto> {
        let out = docker_std_command()
            .args([
                "ps",
                "-a",
                "--filter",
                &format!("label={MANAGED_LABEL}"),
                "--format",
                "{{json .}}",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output();
        let Ok(o) = out else {
            return Vec::new();
        };
        if !o.status.success() {
            return Vec::new();
        }
        let sessions = self.list_active_sessions().unwrap_or_default();
        let stdout = String::from_utf8_lossy(&o.stdout);
        let mut out_list = Vec::new();
        for line in stdout.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
                let id = v
                    .get("ID")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let name = v
                    .get("Names")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let matched = sessions
                    .iter()
                    .find(|s| s.container_id.starts_with(&id) || id.starts_with(&s.container_id));
                out_list.push(DockerContainerDto {
                    id,
                    name,
                    image: v
                        .get("Image")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    status: v
                        .get("Status")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    ports: v
                        .get("Ports")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    managed: true,
                    session_id: matched.map(|s| s.session_id.clone()),
                    slot_id: matched.map(|s| s.slot_id.clone()),
                });
            }
        }
        out_list
    }

    pub fn get_overview(&self) -> McpResult<DockerOverviewDto> {
        let (available, version, error) = self.check_daemon();
        let slots = self.list_slots()?;
        let sessions = self.list_active_sessions()?;
        let work_root = self.work_root().to_string_lossy().to_string();

        let slot_image_set: HashSet<String> = slots.iter().map(|s| s.image_ref.clone()).collect();
        let local_images = if available {
            self.list_local_images(&slot_image_set)
        } else {
            Vec::new()
        };
        let local_refs: HashSet<String> = local_images
            .iter()
            .flat_map(|i| vec![i.full_ref.clone(), i.repository.clone()])
            .collect();

        let slot_statuses: Vec<DockerSlotStatusDto> = slots
            .into_iter()
            .map(|mut slot| {
                let matched_local =
                    match_local_image_for_slot(&slot.slot_id, &slot.image_ref, &local_images);
                let present = matched_local.is_some() || local_refs.contains(&slot.image_ref);
                if let Some(resolved_img) = matched_local {
                    slot.image_ref = resolved_img;
                }
                let active_session = sessions
                    .iter()
                    .find(|s| s.slot_id == slot.slot_id && s.status == "running")
                    .cloned();
                DockerSlotStatusDto {
                    slot,
                    image_present: present,
                    active_session,
                }
            })
            .collect();

        let challenge_images = local_images
            .into_iter()
            .filter(|i| !i.is_slot_image)
            .collect();
        let managed_containers = if available {
            self.list_managed_containers()
        } else {
            Vec::new()
        };

        Ok(DockerOverviewDto {
            available,
            version,
            error,
            work_root,
            slots: slot_statuses,
            challenge_images,
            managed_containers,
            active_sessions: sessions,
        })
    }

    pub fn resolve_slot_or_image(&self, slot_or_image: &str) -> McpResult<(String, String, String)> {
        let clean = slot_or_image.trim();
        if clean.is_empty() {
            return Err(McpError::Config("slot 或 image 不能为空".to_string()));
        }
        let store = self.open_store()?;
        if let Some(slot) = store
            .get_docker_tool_slot(clean)
            .map_err(|e| McpError::Config(e.to_string()))?
        {
            let local_imgs = self.list_local_images(&HashSet::new());
            let effective_image =
                match_local_image_for_slot(&slot.slot_id, &slot.image_ref, &local_imgs)
                    .unwrap_or(slot.image_ref);
            return Ok((slot.slot_id, effective_image, slot.default_shell));
        }
        Ok(("custom".to_string(), clean.to_string(), "sh".to_string()))
    }

    /// Streams a `.tar` or `.tar.zst` archive directly into `docker load` stdin without
    /// decompressing a huge temporary `.tar` file to disk.
    pub fn import_archive_streaming<F>(
        &self,
        archive_path: &Path,
        on_progress: F,
    ) -> McpResult<DockerArchiveImportResult>
    where
        F: Fn(u64, u64) + Send,
    {
        if !archive_path.is_file() {
            return Err(McpError::Config(format!(
                "离线镜像包不存在: {}",
                archive_path.display()
            )));
        }
        let lower = archive_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_zst = lower.ends_with(".tar.zst") || lower.ends_with(".zst");
        let is_tar = lower.ends_with(".tar") || lower.ends_with(".tar.gz") || lower.ends_with(".tgz");
        if !is_zst && !is_tar {
            return Err(McpError::Config(
                "仅支持导入 .tar / .tar.zst / .tar.gz 离线镜像包".to_string(),
            ));
        }

        let total_bytes = fs::metadata(archive_path).map(|m| m.len()).unwrap_or(0);
        let mut child = docker_std_command()
            .arg("load")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| McpError::Config(format!("启动 docker load 失败: {e}")))?;

        let mut child_stdin = child
            .stdin
            .take()
            .ok_or_else(|| McpError::Config("无法获取 docker load stdin".to_string()))?;

        let file = File::open(archive_path)
            .map_err(|e| McpError::Config(format!("打开镜像归档失败: {e}")))?;

        struct ProgressReader<R, CB> {
            inner: R,
            read_so_far: u64,
            total: u64,
            last_emit: u64,
            cb: CB,
        }
        impl<R: Read, CB: Fn(u64, u64)> Read for ProgressReader<R, CB> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                let n = self.inner.read(buf)?;
                self.read_so_far += n as u64;
                if n == 0 || self.read_so_far.saturating_sub(self.last_emit) >= 512 * 1024 {
                    self.last_emit = self.read_so_far;
                    (self.cb)(self.read_so_far, self.total);
                }
                Ok(n)
            }
        }

        let mut pr = ProgressReader {
            inner: file,
            read_so_far: 0,
            total: total_bytes,
            last_emit: 0,
            cb: on_progress,
        };

        let copy_res = if is_zst {
            let mut decoder = zstd::stream::read::Decoder::new(&mut pr)
                .map_err(|e| McpError::Config(format!("初始化 zstd 流式解码器失败: {e}")))?;
            io::copy(&mut decoder, &mut child_stdin)
        } else {
            io::copy(&mut pr, &mut child_stdin)
        };
        let _ = child_stdin.flush();
        drop(child_stdin);

        let bytes_written = copy_res
            .map_err(|e| McpError::Config(format!("流式传输镜像至 docker load 失败: {e}")))?;

        let output = child
            .wait_with_output()
            .map_err(|e| McpError::Config(format!("等待 docker load 结束失败: {e}")))?;
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        if !output.status.success() {
            return Err(McpError::Config(format!(
                "docker load 失败: {}",
                stderr.trim()
            )));
        }

        let loaded_images: Vec<String> = stdout
            .lines()
            .filter_map(|l| {
                l.strip_prefix("Loaded image:")
                    .or_else(|| l.strip_prefix("Loaded image ID:"))
                    .map(|s| s.trim().to_string())
            })
            .collect();

        Ok(DockerArchiveImportResult {
            archive_path: archive_path.to_string_lossy().to_string(),
            format: if is_zst { "tar.zst".to_string() } else { "tar".to_string() },
            bytes_processed: bytes_written,
            loaded_images,
            stdout: stdout.trim().to_string(),
        })
    }

    pub async fn pull_image(&self, image_ref: &str) -> McpResult<String> {
        let clean = image_ref.trim();
        if clean.is_empty() {
            return Err(McpError::Config("镜像地址不能为空".to_string()));
        }
        let out = docker_tokio_command()
            .args(["pull", clean])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .map_err(|e| McpError::Config(format!("执行 docker pull 失败: {e}")))?;
        if !out.status.success() {
            return Err(McpError::Config(format!(
                "拉取镜像 `{clean}` 失败: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    pub async fn container_run(
        &self,
        slot_or_image: &str,
        cmd_args: &[String],
        workdir_rel: &str,
        network: Option<&str>,
        timeout_secs: Option<u64>,
        allow_network_approved: bool,
    ) -> McpResult<Value> {
        let (slot_id, image, _shell) = self.resolve_slot_or_image(slot_or_image)?;
        let clean_args = validate_exec_args(cmd_args)?;
        let (net_mode, needs_gate) = validate_network_mode(network)?;
        if needs_gate && !allow_network_approved {
            return Err(McpError::Config(format!(
                "DECISION_GATE_REQUIRED: 容器请求非隔离网络模式 `--network {net_mode}`，需人工批准后方可放行（默认 `--network none`）。"
            )));
        }
        let host_workdir = resolve_safe_docker_workdir(&self.work_root(), workdir_rel)?;
        let timeout = timeout_secs
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
            .clamp(MIN_TIMEOUT_SECS, MAX_TIMEOUT_SECS);

        // Fast-path warm reuse: if an active session container already matches (slot_id, workdir_rel, net_mode)
        // AND its actual `/work` bind mount matches `host_workdir`, run via `docker exec` (~80ms)
        // instead of cold-starting a brand new container (~2.5s)!
        if let Ok(active_sessions) = self.list_active_sessions() {
            let want_src = strip_unc_prefix(&host_workdir)
                .to_string_lossy()
                .replace('\\', "/")
                .trim_end_matches('/')
                .to_ascii_lowercase();
            for warm in active_sessions.iter().filter(|s| {
                s.status == "running"
                    && s.slot_id == slot_id
                    && s.workspace_rel == workdir_rel
                    && s.network_mode == net_mode
            }) {
                let insp = docker_tokio_command()
                    .args([
                        "inspect",
                        "--format",
                        "{{.State.Running}}|{{range .Mounts}}{{if eq .Destination \"/work\"}}{{.Source}}{{end}}{{end}}",
                        &warm.container_id,
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .output()
                    .await;
                let (is_running, mount_matches) = match insp {
                    Ok(o) if o.status.success() => {
                        let raw = String::from_utf8_lossy(&o.stdout);
                        let mut parts = raw.trim().splitn(2, '|');
                        let running = parts.next().unwrap_or("") == "true";
                        let src = parts
                            .next()
                            .unwrap_or("")
                            .replace('\\', "/")
                            .trim_end_matches('/')
                            .to_ascii_lowercase();
                        (running, running && !src.is_empty() && src == want_src)
                    }
                    _ => (false, false),
                };
                if !is_running {
                    let _ = self.open_store().and_then(|st| {
                        st.mark_docker_session_stopped(&warm.session_id)
                            .map_err(|e| McpError::Config(e.to_string()))
                    });
                    continue;
                }
                if !mount_matches {
                    continue;
                }
                if let Ok(mut exec_res) = self.session_exec(&warm.session_id, &clean_args, Some(timeout)).await {
                    if let Some(obj) = exec_res.as_object_mut() {
                        obj.insert("image".to_string(), json!(image));
                        obj.insert("network".to_string(), json!(net_mode));
                        obj.insert("workdir".to_string(), json!(workdir_rel));
                        obj.insert("reused_session".to_string(), json!(true));
                    }
                    return Ok(exec_res);
                }
            }
        }

        let cname = format!("handler_run_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
        let argv = build_ephemeral_run_argv(&cname, &image, &host_workdir, &net_mode, &clean_args);

        let child = docker_tokio_command()
            .args(&argv)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| McpError::Config(format!("启动 docker run 失败: {e}")))?;

        let wait_fut = child.wait_with_output();
        match tokio::time::timeout(Duration::from_secs(timeout), wait_fut).await {
            Ok(Ok(out)) => Ok(json!({
                "container_name": cname,
                "image": image,
                "network": net_mode,
                "workdir": workdir_rel,
                "exit_code": out.status.code().unwrap_or(-1),
                "stdout": String::from_utf8_lossy(&out.stdout).to_string(),
                "stderr": String::from_utf8_lossy(&out.stderr).to_string(),
                "timed_out": false,
            })),
            Ok(Err(e)) => Err(McpError::Config(format!("容器执行异常: {e}"))),
            Err(_) => {
                // Force cleanup timed-out container
                let _ = docker_tokio_command()
                    .args(["rm", "-f", &cname])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .await;
                Ok(json!({
                    "container_name": cname,
                    "image": image,
                    "network": net_mode,
                    "workdir": workdir_rel,
                    "exit_code": -1,
                    "stdout": "",
                    "stderr": format!("容器执行超时 ({timeout}s)，已自动执行 docker rm -f 清理"),
                    "timed_out": true,
                }))
            }
        }
    }

    pub async fn session_start(
        &self,
        slot_or_image: &str,
        workdir_rel: &str,
        network: Option<&str>,
        allow_network_approved: bool,
    ) -> McpResult<DockerSessionRecord> {
        let (slot_id, image, _shell) = self.resolve_slot_or_image(slot_or_image)?;
        let (net_mode, needs_gate) = validate_network_mode(network)?;
        if needs_gate && !allow_network_approved {
            return Err(McpError::Config(format!(
                "DECISION_GATE_REQUIRED: 会话容器请求 `--network {net_mode}`，需人工批准后方可放行。"
            )));
        }
        let host_workdir = resolve_safe_docker_workdir(&self.work_root(), workdir_rel)?;
        let session_id = format!("dsess_{}", &uuid::Uuid::new_v4().simple().to_string()[..10]);
        let cname = format!("handler_sess_{}", &session_id[6..]);
        let host_str = strip_unc_prefix(&host_workdir)
            .to_string_lossy()
            .replace('\\', "/");
        let mount_spec = format!("{host_str}:/work");

        let out = docker_tokio_command()
            .args([
                "run",
                "-d",
                "--name",
                &cname,
                "--label",
                MANAGED_LABEL,
                "--label",
                &format!("handler.session_id={session_id}"),
                "--label",
                &format!("handler.slot_id={slot_id}"),
                "--network",
                &net_mode,
                "-v",
                &mount_spec,
                "-w",
                "/work",
                "--entrypoint",
                "/bin/sh",
                &image,
                "-c",
                "trap : TERM INT; sleep 2147483647 & wait",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .map_err(|e| McpError::Config(format!("启动会话容器失败: {e}")))?;

        if !out.status.success() {
            return Err(McpError::Config(format!(
                "docker run -d 失败: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        let container_id = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let now = Utc::now().timestamp();
        let rec = DockerSessionRecord {
            session_id,
            container_id,
            slot_id,
            image_ref: image,
            workspace_rel: workdir_rel.to_string(),
            network_mode: net_mode,
            status: "running".to_string(),
            started_at: now,
            last_exec_at: Some(now),
        };
        let store = self.open_store()?;
        store
            .upsert_docker_session(&rec)
            .map_err(|e| McpError::Config(e.to_string()))?;
        Ok(rec)
    }

    pub async fn session_exec(
        &self,
        session_id: &str,
        cmd_args: &[String],
        timeout_secs: Option<u64>,
    ) -> McpResult<Value> {
        let clean_args = validate_exec_args(cmd_args)?;
        let store = self.open_store()?;
        let sess = store
            .get_docker_session(session_id)
            .map_err(|e| McpError::Config(e.to_string()))?
            .ok_or_else(|| McpError::Config(format!("未找到容器会话 `{session_id}`")))?;
        if sess.status != "running" {
            return Err(McpError::Config(format!(
                "容器会话 `{session_id}` 已停止，请重新启动"
            )));
        }

        let timeout = timeout_secs
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
            .clamp(MIN_TIMEOUT_SECS, MAX_TIMEOUT_SECS);
        let mut argv = vec!["exec".to_string(), sess.container_id.clone()];
        argv.extend(clean_args);

        let child = docker_tokio_command()
            .args(&argv)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| McpError::Config(format!("docker exec 启动失败: {e}")))?;

        let _ = store.touch_docker_session(session_id);

        match tokio::time::timeout(Duration::from_secs(timeout), child.wait_with_output()).await {
            Ok(Ok(out)) => Ok(json!({
                "session_id": session_id,
                "container_id": sess.container_id,
                "exit_code": out.status.code().unwrap_or(-1),
                "stdout": String::from_utf8_lossy(&out.stdout).to_string(),
                "stderr": String::from_utf8_lossy(&out.stderr).to_string(),
                "timed_out": false,
            })),
            Ok(Err(e)) => Err(McpError::Config(format!("docker exec 失败: {e}"))),
            Err(_) => Ok(json!({
                "session_id": session_id,
                "container_id": sess.container_id,
                "exit_code": -1,
                "stdout": "",
                "stderr": format!("docker exec 超时 ({timeout}s)"),
                "timed_out": true,
            })),
        }
    }

    pub async fn session_stop(&self, session_id: &str) -> McpResult<Value> {
        let store = self.open_store()?;
        let sess = store
            .get_docker_session(session_id)
            .map_err(|e| McpError::Config(e.to_string()))?
            .ok_or_else(|| McpError::Config(format!("未找到容器会话 `{session_id}`")))?;
        let _ = docker_tokio_command()
            .args(["rm", "-f", &sess.container_id])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        let _ = store.mark_docker_session_stopped(session_id);
        Ok(json!({
            "stopped": true,
            "session_id": session_id,
            "container_id": sess.container_id,
        }))
    }

    pub async fn kill_container(&self, container_id: &str) -> McpResult<()> {
        let clean = container_id.trim();
        if clean.is_empty() {
            return Err(McpError::Config("container_id 不能为空".to_string()));
        }
        let out = docker_tokio_command()
            .args(["rm", "-f", clean])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .map_err(|e| McpError::Config(format!("强制清理容器失败: {e}")))?;
        if !out.status.success() {
            return Err(McpError::Config(format!(
                "docker rm -f 失败: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        if let Ok(store) = self.open_store() {
            if let Ok(sessions) = store.list_docker_sessions(true) {
                for s in sessions {
                    if s.container_id.starts_with(clean) || clean.starts_with(&s.container_id) {
                        let _ = store.mark_docker_session_stopped(&s.session_id);
                    }
                }
            }
        }
        Ok(())
    }

    pub async fn remove_image(&self, image_ref: &str) -> McpResult<()> {
        let clean = image_ref.trim();
        if clean.is_empty() {
            return Err(McpError::Config("镜像名称不能为空".to_string()));
        }
        let out = docker_tokio_command()
            .args(["rmi", "-f", clean])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .await
            .map_err(|e| McpError::Config(format!("删除镜像失败: {e}")))?;
        if !out.status.success() {
            return Err(McpError::Config(format!(
                "docker rmi 失败: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(())
    }
}

/// Built-in Rust Docker MCP Server (`docker:*`) exposing safe container execution primitives.
pub struct DockerMcpServer {
    engine: Arc<DockerEngine>,
}

impl DockerMcpServer {
    pub fn new(engine: Arc<DockerEngine>) -> Self {
        Self { engine }
    }
}

#[async_trait]
impl BuiltinMcpServer for DockerMcpServer {
    fn name(&self) -> &'static str {
        "docker"
    }

    fn list_tools(&self) -> Vec<McpToolInfo> {
        vec![
            McpToolInfo {
                name: "container_run".to_string(),
                description: "在指定工具槽位 (pwn/forensics/iot/sage/java/deno) 或本地镜像中一次性执行命令 (--rm, 默认 --network none, 强制参数数组, workdir 必须位于 CTF_WORK_ROOT 内)".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "slot": { "type": "string", "description": "槽位名 (pwn/forensics/iot/sage/java/deno) 或本地镜像名" },
                        "cmd": { "type": "array", "items": { "type": "string" }, "description": "参数数组，如 [\"checksec\", \"--file=/work/pwn\"]" },
                        "workdir": { "type": "string", "description": "相对于 CTF_WORK_ROOT 的子目录路径" },
                        "network": { "type": "string", "enum": ["none", "bridge", "host"], "default": "none" },
                        "timeout_secs": { "type": "integer", "minimum": 10, "maximum": 600, "default": 120 }
                    },
                    "required": ["slot", "cmd"]
                }),
            },
            McpToolInfo {
                name: "container_session_start".to_string(),
                description: "启动持久化会话容器 (挂载 CTF_WORK_ROOT/<workdir> 到 /work, 默认 --network none)，适合多轮调试/逆向/解题".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "slot": { "type": "string" },
                        "workdir": { "type": "string" },
                        "network": { "type": "string", "enum": ["none", "bridge", "host"], "default": "none" }
                    },
                    "required": ["slot"]
                }),
            },
            McpToolInfo {
                name: "container_session_exec".to_string(),
                description: "在已启动的会话容器内执行参数数组命令 (docker exec)".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" },
                        "cmd": { "type": "array", "items": { "type": "string" } },
                        "timeout_secs": { "type": "integer", "minimum": 10, "maximum": 600, "default": 120 }
                    },
                    "required": ["session_id", "cmd"]
                }),
            },
            McpToolInfo {
                name: "container_session_stop".to_string(),
                description: "销毁指定的持久化会话容器 (docker rm -f)".to_string(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" }
                    },
                    "required": ["session_id"]
                }),
            },
        ]
    }

    async fn call_tool(&self, tool_name: &str, arguments: Value) -> McpResult<McpCallResult> {
        let res = match tool_name {
            "container_run" => {
                let slot = arguments
                    .get("slot")
                    .or_else(|| arguments.get("image"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let cmd: Vec<String> = if let Some(arr) = arguments.get("cmd").and_then(Value::as_array) {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                } else if let Some(s) = arguments
                    .get("cmd")
                    .or_else(|| arguments.get("command"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    vec!["sh".to_string(), "-lc".to_string(), s.to_string()]
                } else {
                    Vec::new()
                };
                let workdir = arguments
                    .get("workdir")
                    .and_then(Value::as_str)
                    .unwrap_or(".");
                let network = arguments.get("network").and_then(Value::as_str);
                let timeout = arguments.get("timeout_secs").and_then(Value::as_u64);
                let approved = arguments
                    .get("network_approved")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.engine
                    .container_run(slot, &cmd, workdir, network, timeout, approved)
                    .await
            }
            "container_session_start" => {
                let slot = arguments
                    .get("slot")
                    .or_else(|| arguments.get("image"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let workdir = arguments
                    .get("workdir")
                    .and_then(Value::as_str)
                    .unwrap_or(".");
                let network = arguments.get("network").and_then(Value::as_str);
                let approved = arguments
                    .get("network_approved")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.engine
                    .session_start(slot, workdir, network, approved)
                    .await
                    .and_then(|s| serde_json::to_value(s).map_err(Into::into))
            }
            "container_session_exec" => {
                let session_id = arguments
                    .get("session_id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let cmd: Vec<String> = if let Some(arr) = arguments.get("cmd").and_then(Value::as_array) {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                } else if let Some(s) = arguments
                    .get("cmd")
                    .or_else(|| arguments.get("command"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    vec!["sh".to_string(), "-lc".to_string(), s.to_string()]
                } else {
                    Vec::new()
                };
                let timeout = arguments.get("timeout_secs").and_then(Value::as_u64);
                self.engine.session_exec(session_id, &cmd, timeout).await
            }
            "container_session_stop" => {
                let session_id = arguments
                    .get("session_id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                self.engine.session_stop(session_id).await
            }
            other => return Err(McpError::ToolNotFound(format!("docker:{other}"))),
        };

        match res {
            Ok(val) => Ok(text_ok(val)),
            Err(err) => Ok(text_err(err.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_unc_prefix_removes_extended_length_and_unc_prefixes() {
        let p1 = Path::new(r"\\?\C:\Users\alice\.handler\ctf_work");
        assert_eq!(
            strip_unc_prefix(p1),
            PathBuf::from(r"C:\Users\alice\.handler\ctf_work")
        );
        let p2 = Path::new(r"\\?\UNC\server\share\work");
        assert_eq!(strip_unc_prefix(p2), PathBuf::from(r"\\server\share\work"));
        let p3 = Path::new("/tmp/ctf_work");
        assert_eq!(strip_unc_prefix(p3), PathBuf::from("/tmp/ctf_work"));
    }

    #[test]
    fn build_ephemeral_run_argv_strips_unc_prefix_from_volume_mount() {
        let argv = build_ephemeral_run_argv(
            "handler_test",
            "alpine:latest",
            Path::new(r"\\?\C:\Workspaces\ctf_work"),
            "none",
            &["id".to_string()],
        );
        assert!(argv.iter().any(|a| a == "C:/Workspaces/ctf_work:/work"));
        assert!(!argv.iter().any(|a| a.contains(r"\\?\")));
    }

    #[test]
    fn resolve_docker_binary_returns_exe_on_windows() {
        let bin = resolve_docker_binary();
        #[cfg(windows)]
        assert!(
            bin.to_string_lossy().to_ascii_lowercase().ends_with(".exe"),
            "expected docker.exe on Windows, got {}",
            bin.display()
        );
        #[cfg(not(windows))]
        assert!(!bin.as_os_str().is_empty());
    }
}
