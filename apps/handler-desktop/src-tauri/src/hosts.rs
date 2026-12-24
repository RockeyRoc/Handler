use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use base64::Engine;
use chrono::Utc;
use handler_core::{hidden_std_command, WindowsShellKind};
use handler_gateway::SecretStore;
use handler_runner::{
    detect_windows_shells, probe_wsl_distros, resolve_cmd_binary,
    resolve_git_bash_binary, resolve_powershell_binary, should_connect_on_launch,
    PersistentShellPool, SshAuthMethod, SshConnectionSpec, SshShellPool, WindowsShellAvailability,
    WslProbeReport,
};
use handler_store::{GraphStore, WslHostRecord};
use serde::{Deserialize, Serialize};

fn decode_windows_output(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let (decoded, _, _) = encoding_rs::GBK.decode(bytes);
    decoded.into_owned()
}

fn encode_powershell_utf16le_base64(script: &str) -> String {
    let mut bytes = Vec::with_capacity(script.len() * 2);
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn default_ssh_auth_method() -> String {
    "agent".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshHostConfig {
    pub id: String,
    pub alias: String,
    pub username: String,
    pub host: String,
    pub port: u16,
    #[serde(default = "default_ssh_auth_method")]
    pub auth_method: String,
    #[serde(default)]
    pub private_key_secret_ref: Option<String>,
    #[serde(default)]
    pub password_secret_ref: Option<String>,
    #[serde(default)]
    pub remember_password: bool,
    #[serde(default)]
    pub sync_ssh_config: bool,
    #[serde(default)]
    pub notes: String,
    pub created_at: String,
}

impl SshHostConfig {
    pub fn effective_auth_method(&self) -> SshAuthMethod {
        match self.auth_method.trim().to_ascii_lowercase().as_str() {
            "password" => SshAuthMethod::Password,
            "private_key" => SshAuthMethod::PrivateKey,
            "agent" => {
                if self.password_secret_ref.is_some() && self.private_key_secret_ref.is_none() {
                    SshAuthMethod::Password
                } else if self.private_key_secret_ref.is_some() {
                    SshAuthMethod::PrivateKey
                } else {
                    SshAuthMethod::Agent
                }
            }
            _ => SshAuthMethod::Agent,
        }
    }
}

fn default_true_host() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostsDiskState {
    pub default_host_id: String,
    #[serde(default)]
    pub windows_shell: WindowsShellKind,
    #[serde(default = "default_true_host")]
    pub wsl_as_host_enabled: bool,
    #[serde(default)]
    pub ssh_hosts: Vec<SshHostConfig>,
    #[serde(default)]
    pub wsl_hosts: Vec<WslHostRecord>,
}

impl Default for HostsDiskState {
    fn default() -> Self {
        Self {
            default_host_id: "host_local".to_string(),
            windows_shell: WindowsShellKind::PowerShell,
            wsl_as_host_enabled: true,
            ssh_hosts: Vec::new(),
            wsl_hosts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpsertWslHostRequest {
    pub distro_name: String,
    #[serde(default)]
    pub default_user: Option<String>,
    #[serde(default)]
    pub default_workdir: Option<String>,
    #[serde(default)]
    pub connect_on_launch: bool,
    #[serde(default = "default_true_host")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostOverviewDto {
    pub id: String,
    pub alias: String,
    pub label: String,
    pub kind: String, // "wsl_kali" | "windows_host" | "ssh"
    pub is_default: bool,
    pub username: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub notes: String,
    pub sync_ssh_config: bool,
    pub has_private_key: bool,
    #[serde(default)]
    pub auth_method: Option<String>,
    #[serde(default)]
    pub has_password: bool,
    #[serde(default)]
    pub remember_password: bool,
    pub status: String,
    pub latency_ms: Option<u64>,
    pub os_info: String,
    #[serde(default)]
    pub distro_name: Option<String>,
    #[serde(default)]
    pub connect_on_launch: bool,
    #[serde(default)]
    pub is_running: bool,
    #[serde(default = "default_true_host")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostTelemetryPoint {
    pub ts_ms: u64,
    pub cpu_percent: f32,
    pub mem_percent: f32,
    pub mem_used_mb: u64,
    pub disk_percent: f32,
    pub disk_used_gb: f32,
    #[serde(default)]
    pub disk_io_kbs: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostTelemetryDto {
    pub host_id: String,
    pub connected: bool,
    pub latency_ms: u64,
    pub cpu_percent: f32,
    pub mem_used_mb: u64,
    pub mem_total_mb: u64,
    pub disk_used_gb: f32,
    pub disk_total_gb: f32,
    #[serde(default)]
    pub disk_io_kbs: f32,
    pub uptime: String,
    pub os_info: String,
    pub error: Option<String>,
    #[serde(default)]
    pub history: Vec<HostTelemetryPoint>,
}

fn compute_disk_io_kbs(host_id: &str, total_io_bytes: u64) -> f32 {
    static PREV_DISK_IO: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, (Instant, u64)>>,
    > = std::sync::OnceLock::new();
    let map = PREV_DISK_IO.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let now = Instant::now();
    if let Ok(mut guard) = map.lock() {
        let rate = if let Some((prev_ts, prev_bytes)) = guard.get(host_id).copied() {
            let dt = now.saturating_duration_since(prev_ts).as_secs_f64();
            if dt >= 0.05 && total_io_bytes >= prev_bytes {
                let delta_kb = (total_io_bytes - prev_bytes) as f64 / 1024.0;
                ((delta_kb / dt) as f32).clamp(0.0, 20_000_000.0)
            } else {
                0.0
            }
        } else {
            0.0
        };
        guard.insert(host_id.to_string(), (now, total_io_bytes));
        (rate * 10.0).round() / 10.0
    } else {
        0.0
    }
}

const TELEMETRY_RING_CAPACITY: usize = 60;

fn telemetry_ring_store() -> &'static std::sync::Mutex<
    std::collections::HashMap<String, std::collections::VecDeque<HostTelemetryPoint>>,
> {
    static RING: std::sync::OnceLock<
        std::sync::Mutex<
            std::collections::HashMap<String, std::collections::VecDeque<HostTelemetryPoint>>,
        >,
    > = std::sync::OnceLock::new();
    RING.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn now_epoch_ms_u64() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn attach_and_record_telemetry(dto: &mut HostTelemetryDto) {
    let mem_pct = if dto.mem_total_mb > 0 {
        ((dto.mem_used_mb as f32 / dto.mem_total_mb as f32) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let disk_pct = if dto.disk_total_gb > 0.0 {
        ((dto.disk_used_gb / dto.disk_total_gb) * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    if let Ok(mut map) = telemetry_ring_store().lock() {
        let ring = map
            .entry(dto.host_id.clone())
            .or_insert_with(|| std::collections::VecDeque::with_capacity(TELEMETRY_RING_CAPACITY));
        if dto.connected {
            let now_ms = now_epoch_ms_u64();
            let should_push = ring
                .back()
                .map(|last| now_ms.saturating_sub(last.ts_ms) >= 900)
                .unwrap_or(true);
            if should_push {
                if ring.len() >= TELEMETRY_RING_CAPACITY {
                    ring.pop_front();
                }
                ring.push_back(HostTelemetryPoint {
                    ts_ms: now_ms,
                    cpu_percent: dto.cpu_percent.clamp(0.0, 100.0),
                    mem_percent: mem_pct,
                    mem_used_mb: dto.mem_used_mb,
                    disk_percent: disk_pct,
                    disk_used_gb: dto.disk_used_gb,
                    disk_io_kbs: dto.disk_io_kbs.max(0.0),
                });
            }
        }
        dto.history = ring.iter().cloned().collect();
    }
}

/// Spawns a zero-subprocess 2-second background kernel sampler maintaining `RingBuffer<60>`
/// (< 1 MB RAM) so opening Hosts -> Overview immediately shows a smooth 60-second waveform.
pub fn spawn_host_telemetry_sampler() {
    static STARTED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        // Take initial prime sample so GetSystemTimes delta is non-zero by the first 2s tick
        let _ = probe_local_telemetry_zero_subprocess("host_local");
        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
        let mut first = probe_local_telemetry_zero_subprocess("host_local");
        attach_and_record_telemetry(&mut first);

        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(2));
        loop {
            ticker.tick().await;
            let mut sample = probe_local_telemetry_zero_subprocess("host_local");
            attach_and_record_telemetry(&mut sample);
        }
    });
}

fn probe_local_telemetry_zero_subprocess(host_id: &str) -> HostTelemetryDto {
    #[cfg(windows)]
    {
        probe_windows_local_telemetry_native(host_id)
    }
    #[cfg(not(windows))]
    {
        probe_linux_local_telemetry_native(host_id)
    }
}

#[cfg(not(windows))]
fn probe_linux_local_telemetry_native(host_id: &str) -> HostTelemetryDto {
    static PREV_LINUX_CPU: std::sync::OnceLock<std::sync::Mutex<Option<(u64, u64)>>> =
        std::sync::OnceLock::new();
    let cpu_percent = (|| -> f32 {
        let Ok(stat) = std::fs::read_to_string("/proc/stat") else {
            return 0.0;
        };
        let Some(first) = stat.lines().next() else {
            return 0.0;
        };
        let nums: Vec<u64> = first
            .split_whitespace()
            .skip(1)
            .filter_map(|s| s.parse::<u64>().ok())
            .collect();
        if nums.len() < 4 {
            return 0.0;
        }
        let idle = nums[3] + nums.get(4).copied().unwrap_or(0);
        let total: u64 = nums.iter().sum();
        let lock = PREV_LINUX_CPU.get_or_init(|| std::sync::Mutex::new(None));
        if let Ok(mut guard) = lock.lock() {
            let pct = if let Some((prev_idle, prev_total)) = *guard {
                let dt = total.saturating_sub(prev_total);
                let di = idle.saturating_sub(prev_idle);
                if dt > 0 {
                    ((dt.saturating_sub(di)) as f64 / dt as f64 * 100.0) as f32
                } else {
                    0.0
                }
            } else {
                0.0
            };
            *guard = Some((idle, total));
            pct.clamp(0.0, 100.0)
        } else {
            0.0
        }
    })();

    let (mem_used_mb, mem_total_mb) = (|| -> (u64, u64) {
        let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") else {
            return (0, 0);
        };
        let mut total_kb = 0u64;
        let mut avail_kb = 0u64;
        for line in meminfo.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                total_kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                avail_kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
            }
        }
        let total_mb = total_kb / 1024;
        let used_mb = total_kb.saturating_sub(avail_kb) / 1024;
        (used_mb, total_mb)
    })();

    let disk_io_kbs = (|| -> f32 {
        let Ok(ds) = std::fs::read_to_string("/proc/diskstats") else {
            return 0.0;
        };
        let mut total_sectors: u64 = 0;
        for line in ds.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 10 {
                let r = cols[5].parse::<u64>().unwrap_or(0);
                let w = cols[9].parse::<u64>().unwrap_or(0);
                total_sectors = total_sectors.saturating_add(r).saturating_add(w);
            }
        }
        compute_disk_io_kbs(host_id, total_sectors.saturating_mul(512))
    })();

    HostTelemetryDto {
        host_id: host_id.to_string(),
        connected: true,
        latency_ms: 0,
        cpu_percent,
        mem_used_mb,
        mem_total_mb,
        disk_used_gb: 0.0,
        disk_total_gb: 0.0,
        disk_io_kbs,
        uptime: "运行中".to_string(),
        os_info: "Linux Host (Native)".to_string(),
        error: None,
        history: Vec::new(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpsertSshHostRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub alias: String,
    pub username: String,
    pub host: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    #[serde(default)]
    pub auth_method: Option<String>,
    #[serde(default)]
    pub private_key: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub remember_password: bool,
    #[serde(default)]
    pub clear_password: bool,
    #[serde(default)]
    pub clear_private_key: bool,
    #[serde(default)]
    pub sync_ssh_config: bool,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshTestResultDto {
    pub ok: bool,
    pub latency_ms: u64,
    pub message: String,
    pub remote_info: Option<String>,
}

fn default_ssh_port() -> u16 {
    22
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostTerminalExecResultDto {
    pub host_id: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub output: String,
    pub duration_ms: u64,
    pub persistent_session: bool,
}

pub fn hosts_json_path(handler_home: &Path) -> PathBuf {
    handler_home.join("hosts.json")
}

pub fn load_hosts_disk_state(handler_home: &Path) -> HostsDiskState {
    let path = hosts_json_path(handler_home);
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(parsed) = serde_json::from_str::<HostsDiskState>(&raw) {
            return parsed;
        }
    }
    HostsDiskState::default()
}

pub fn save_hosts_disk_state(handler_home: &Path, state: &HostsDiskState) -> anyhow::Result<()> {
    let path = hosts_json_path(handler_home);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, serde_json::to_string_pretty(state)?)?;
    Ok(())
}

pub fn sanitize_alias(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' {
            out.push(ch);
        } else if ch == ' ' {
            out.push('-');
        }
    }
    out
}

pub fn ssh_key_secret_name(alias: &str) -> String {
    format!("ssh_key_{}", sanitize_alias(alias))
}

pub fn hosts_db_path(handler_home: &Path) -> PathBuf {
    handler_home.join("hosts.db")
}

pub fn wsl_host_id_for_distro(distro_name: &str) -> String {
    let trimmed = distro_name.trim();
    if trimmed.eq_ignore_ascii_case("kali-linux") {
        "wsl_kali".to_string()
    } else {
        format!("wsl:{}", trimmed)
    }
}

/// Returns `true` if `host_id` targets a WSL Linux distro (e.g. `wsl_kali` or `wsl:<distro>`).
pub fn is_wsl_host_id(host_id: &str) -> bool {
    let h = host_id.trim();
    h == "wsl_kali" || h.starts_with("wsl:")
}

/// Maps any workspace or file path to the native path format expected by `host_id`:
/// - For `wsl_kali` / `wsl:*` (or Linux SSH hosts), ALWAYS returns a clean POSIX Linux path
///   (e.g. `/home/roc/handler-work/...`), never a Windows UNC `\\wsl.localhost\...` path.
/// - For local Windows host (`host_local`), returns the host-native path string.
pub fn native_host_path_for_host(raw: &Path, host_id: &str) -> String {
    let s = raw.display().to_string();
    if is_wsl_host_id(host_id) || host_id.trim().starts_with("ssh_") {
        handler_runner::win_to_wsl_path(&s).unwrap_or(s)
    } else {
        s
    }
}

pub fn resolve_wsl_distro_for_host<'a>(
    disk: &'a HostsDiskState,
    host_id: &str,
    fallback_distro: &'a str,
) -> Option<String> {
    if let Some(found) = disk.wsl_hosts.iter().find(|w| w.id == host_id || w.distro_name == host_id) {
        return Some(found.distro_name.clone());
    }
    if host_id == "wsl_kali" {
        return Some(fallback_distro.to_string());
    }
    if let Some(rest) = host_id.strip_prefix("wsl:") {
        if !rest.trim().is_empty() {
            return Some(rest.trim().to_string());
        }
    }
    None
}

fn sync_wsl_hosts_db(handler_home: &Path, wsl_hosts: &[WslHostRecord]) {
    if let Ok(store) = GraphStore::open(&hosts_db_path(handler_home)) {
        for rec in wsl_hosts {
            let _ = store.upsert_wsl_host(rec);
        }
    }
}

pub fn load_wsl_hosts_with_db(handler_home: &Path) -> Vec<WslHostRecord> {
    let disk = load_hosts_disk_state(handler_home);
    let mut merged = disk.wsl_hosts.clone();
    if let Ok(store) = GraphStore::open(&hosts_db_path(handler_home)) {
        if let Ok(db_rows) = store.list_wsl_hosts() {
            for row in db_rows {
                if !merged.iter().any(|m| m.distro_name.eq_ignore_ascii_case(&row.distro_name)) {
                    merged.push(row);
                }
            }
        }
    }
    merged
}

static WSL_PROBE_CACHE: std::sync::OnceLock<
    std::sync::Mutex<Option<(std::time::Instant, handler_runner::WslProbeReport)>>,
> = std::sync::OnceLock::new();

fn update_wsl_probe_cache(report: &handler_runner::WslProbeReport) {
    let cache = WSL_PROBE_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some((std::time::Instant::now(), report.clone()));
}

/// Returns the cached WSL probe report if already populated, without spawning `wsl.exe`.
fn cached_wsl_probe_only() -> Option<handler_runner::WslProbeReport> {
    if !cfg!(windows) {
        return None;
    }
    let cache = WSL_PROBE_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().map(|(_, report)| report.clone())
}

/// Returns a cached WSL probe report if younger than `max_age`; otherwise runs
/// `probe_wsl_distros()` (which reads `wsl.exe -l -v` without ever starting stopped distros)
/// and updates `WSL_PROBE_CACHE`.
fn cached_or_refresh_wsl_probe(max_age: std::time::Duration) -> Option<handler_runner::WslProbeReport> {
    if !cfg!(windows) {
        return None;
    }
    let cache = WSL_PROBE_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((ts, ref report)) = *guard {
            if ts.elapsed() < max_age {
                return Some(report.clone());
            }
        }
    }
    let fresh = probe_wsl_distros();
    update_wsl_probe_cache(&fresh);
    Some(fresh)
}

/// Refreshes the cached WSL running status immediately on demand (used by `commands::list_hosts`).
pub fn list_hosts_overview_fresh(handler_home: &Path, wsl_distro: &str) -> Vec<HostOverviewDto> {
    let disk = load_hosts_disk_state(handler_home);
    if cfg!(windows) && disk.wsl_as_host_enabled {
        let _ = cached_or_refresh_wsl_probe(std::time::Duration::from_secs(5));
    }
    list_hosts_overview(handler_home, wsl_distro)
}

pub fn list_hosts_overview(handler_home: &Path, wsl_distro: &str) -> Vec<HostOverviewDto> {
    let disk = load_hosts_disk_state(handler_home);
    let wsl_records = load_wsl_hosts_with_db(handler_home);
    let wsl_probe = if cfg!(windows) && disk.wsl_as_host_enabled {
        // Zero-idle-cost: read cached WSL probe without spawning `wsl.exe` during initial bootstrap.
        // Fresh probing runs on-demand when the user explicitly opens Hosts / clicks Refresh (`list_wsl_distros`).
        cached_wsl_probe_only()
    } else {
        None
    };
    let mut out = Vec::new();

    if cfg!(windows) {
        let shell_label = match disk.windows_shell {
            WindowsShellKind::PowerShell => "PowerShell",
            WindowsShellKind::Cmd => "命令提示符 (CMD)",
            WindowsShellKind::GitBash => "Git Bash",
        };
        let is_local_default = disk.default_host_id == "host_local" || disk.default_host_id.is_empty();
        out.push(HostOverviewDto {
            id: "host_local".to_string(),
            alias: "此电脑 (Local Windows)".to_string(),
            label: "Windows Host".to_string(),
            kind: "windows_host".to_string(),
            is_default: is_local_default,
            username: std::env::var("USERNAME").ok(),
            host: Some("localhost".to_string()),
            port: None,
            notes: format!("Windows 本机宿主环境（当前默认：{shell_label}）"),
            sync_ssh_config: false,
            has_private_key: false,
            auth_method: None,
            has_password: false,
            remember_password: false,
            status: "ready".to_string(),
            latency_ms: None,
            os_info: format!("Windows 11 / {shell_label}"),
            distro_name: None,
            connect_on_launch: true,
            is_running: true,
            enabled: true,
        });

        let mut seen_distros = Vec::new();
        for rec in &wsl_records {
            seen_distros.push(rec.distro_name.to_ascii_lowercase());
            let running = wsl_probe
                .as_ref()
                .and_then(|p| p.distros.iter().find(|d| d.name.eq_ignore_ascii_case(&rec.distro_name)))
                .is_some_and(|d| d.is_running);
            out.push(HostOverviewDto {
                id: rec.id.clone(),
                alias: format!("{} (WSL)", rec.distro_name),
                label: format!("{} (WSL)", rec.distro_name),
                kind: "wsl_kali".to_string(),
                is_default: disk.default_host_id == rec.id,
                username: rec.default_user.clone().or_else(|| Some("root".to_string())),
                host: Some("127.0.0.1".to_string()),
                port: None,
                notes: if rec.connect_on_launch {
                    "WSL2 主机（启动时仅连接已运行实例）".to_string()
                } else {
                    "WSL2 Linux 主机".to_string()
                },
                sync_ssh_config: false,
                has_private_key: false,
                auth_method: None,
                has_password: false,
                remember_password: false,
                status: if running { "running" } else { "stopped" }.to_string(),
                latency_ms: None,
                os_info: format!("WSL2 Linux ({})", rec.distro_name),
                distro_name: Some(rec.distro_name.clone()),
                connect_on_launch: rec.connect_on_launch,
                is_running: running,
                enabled: rec.enabled,
            });
        }

        // Backward-compatible fallback: if configured wsl_distro exists on host and wasn't explicitly removed,
        // only show it automatically when wsl_records is empty and distro is confirmed by WSL probe.
        let fallback_usable = wsl_probe.as_ref().is_some_and(|p| {
            p.wsl_available
                && p.distros
                    .iter()
                    .any(|d| d.name.eq_ignore_ascii_case(wsl_distro.trim()))
        });
        if wsl_records.is_empty() && !wsl_distro.trim().is_empty() && fallback_usable {
            let running = wsl_probe
                .as_ref()
                .and_then(|p| p.distros.iter().find(|d| d.name.eq_ignore_ascii_case(wsl_distro)))
                .is_some_and(|d| d.is_running);
            out.push(HostOverviewDto {
                id: "wsl_kali".to_string(),
                alias: format!("{wsl_distro} (WSL)"),
                label: format!("{wsl_distro} (WSL)"),
                kind: "wsl_kali".to_string(),
                is_default: disk.default_host_id == "wsl_kali",
                username: Some("kali".to_string()),
                host: Some("127.0.0.1".to_string()),
                port: None,
                notes: "WSL2 Linux 默认渗透执行环境".to_string(),
                sync_ssh_config: false,
                has_private_key: false,
                auth_method: None,
                has_password: false,
                remember_password: false,
                status: if running { "running" } else { "stopped" }.to_string(),
                latency_ms: None,
                os_info: format!("WSL2 Linux ({wsl_distro})"),
                distro_name: Some(wsl_distro.to_string()),
                connect_on_launch: false,
                is_running: running,
                enabled: true,
            });
        }
    } else {
        out.push(HostOverviewDto {
            id: "host_local".to_string(),
            alias: "Linux Host".to_string(),
            label: "Linux Host".to_string(),
            kind: "wsl_kali".to_string(),
            is_default: disk.default_host_id == "host_local" || disk.default_host_id == "wsl_kali" || disk.default_host_id.is_empty(),
            username: std::env::var("USER").ok(),
            host: Some("127.0.0.1".to_string()),
            port: None,
            notes: "本机 Linux 默认执行环境（持久 Bash 会话池）".to_string(),
            sync_ssh_config: false,
            has_private_key: false,
            auth_method: None,
            has_password: false,
            remember_password: false,
            status: "ready".to_string(),
            latency_ms: None,
            os_info: "Linux Native Bash".to_string(),
            distro_name: None,
            connect_on_launch: true,
            is_running: true,
            enabled: true,
        });
    }

    for ssh in &disk.ssh_hosts {
        let effective_auth = ssh.effective_auth_method();
        out.push(HostOverviewDto {
            id: ssh.id.clone(),
            alias: ssh.alias.clone(),
            label: ssh.alias.clone(),
            kind: "ssh".to_string(),
            is_default: disk.default_host_id == ssh.id,
            username: Some(ssh.username.clone()),
            host: Some(ssh.host.clone()),
            port: Some(ssh.port),
            notes: ssh.notes.clone(),
            sync_ssh_config: ssh.sync_ssh_config,
            has_private_key: ssh.private_key_secret_ref.is_some(),
            auth_method: Some(effective_auth.as_str().to_string()),
            has_password: ssh.password_secret_ref.is_some(),
            remember_password: ssh.remember_password,
            status: "configured".to_string(),
            latency_ms: None,
            os_info: format!("SSH {}@{}:{}", ssh.username, ssh.host, ssh.port),
            distro_name: None,
            connect_on_launch: false,
            is_running: false,
            enabled: true,
        });
    }

    out
}

pub fn list_windows_shells_status() -> Vec<WindowsShellAvailability> {
    detect_windows_shells()
}

pub fn probe_wsl_host_pool() -> WslProbeReport {
    let report = probe_wsl_distros();
    update_wsl_probe_cache(&report);
    report
}

pub fn upsert_wsl_host_in_dir(
    handler_home: &Path,
    req: UpsertWslHostRequest,
    wsl_distro: &str,
) -> anyhow::Result<Vec<HostOverviewDto>> {
    let distro = req.distro_name.trim().to_string();
    if distro.is_empty() {
        anyhow::bail!("WSL 发行版名称不能为空");
    }
    let id = wsl_host_id_for_distro(&distro);
    let rec = WslHostRecord {
        id: id.clone(),
        distro_name: distro.clone(),
        default_user: req.default_user.filter(|s| !s.trim().is_empty()),
        default_workdir: req.default_workdir.filter(|s| !s.trim().is_empty()),
        connect_on_launch: req.connect_on_launch,
        enabled: req.enabled,
        last_seen_at: Some(Utc::now().timestamp()),
    };

    let mut disk = load_hosts_disk_state(handler_home);
    if let Some(existing) = disk
        .wsl_hosts
        .iter_mut()
        .find(|w| w.distro_name.eq_ignore_ascii_case(&distro) || w.id == id)
    {
        *existing = rec.clone();
    } else {
        disk.wsl_hosts.push(rec.clone());
    }
    save_hosts_disk_state(handler_home, &disk)?;
    sync_wsl_hosts_db(handler_home, &disk.wsl_hosts);
    Ok(list_hosts_overview(handler_home, wsl_distro))
}

pub fn delete_wsl_host_in_dir(
    handler_home: &Path,
    host_id: &str,
    wsl_distro: &str,
) -> anyhow::Result<Vec<HostOverviewDto>> {
    let mut disk = load_hosts_disk_state(handler_home);
    disk.wsl_hosts
        .retain(|w| w.id != host_id && !w.distro_name.eq_ignore_ascii_case(host_id));
    if disk.default_host_id == host_id {
        disk.default_host_id = "host_local".to_string();
    }
    save_hosts_disk_state(handler_home, &disk)?;
    if let Ok(store) = GraphStore::open(&hosts_db_path(handler_home)) {
        let _ = store.delete_wsl_host(host_id);
    }
    Ok(list_hosts_overview(handler_home, wsl_distro))
}

pub async fn connect_on_launch_wsl_hosts(
    handler_home: &Path,
    shell_pool: &PersistentShellPool,
) -> Vec<String> {
    if !cfg!(windows) {
        return Vec::new();
    }
    let disk = load_hosts_disk_state(handler_home);
    if !disk.wsl_as_host_enabled {
        return Vec::new();
    }
    let Ok(probe) = tokio::task::spawn_blocking(probe_wsl_distros).await else {
        return Vec::new();
    };
    if !probe.wsl_available {
        return Vec::new();
    }
    let wsl_records = load_wsl_hosts_with_db(handler_home);
    let mut connected = Vec::new();
    for rec in wsl_records {
        let is_running = probe
            .distros
            .iter()
            .find(|d| d.name.eq_ignore_ascii_case(&rec.distro_name))
            .is_some_and(|d| d.is_running);
        if rec.enabled && should_connect_on_launch(rec.connect_on_launch, is_running) {
            let shell = shell_pool.get_or_create(&rec.distro_name, false).await;
            if shell.execute_raw(None, "echo HANDLER_WSL_WARM", 5).await.is_ok() {
                connected.push(rec.distro_name);
            }
        }
    }
    connected
}

pub async fn start_wsl_host_in_dir(
    handler_home: &Path,
    host_id: &str,
    shell_pool: &PersistentShellPool,
    fallback_distro: &str,
) -> anyhow::Result<Vec<HostOverviewDto>> {
    let disk = load_hosts_disk_state(handler_home);
    let distro = resolve_wsl_distro_for_host(&disk, host_id, fallback_distro)
        .ok_or_else(|| anyhow::anyhow!("未找到 WSL 主机 `{host_id}`"))?;
    let shell = shell_pool.get_or_create(&distro, false).await;
    let _ = shell.execute_raw(None, "uname -a", 15).await?;
    Ok(list_hosts_overview(handler_home, fallback_distro))
}

pub fn upsert_ssh_host_in_dir(
    handler_home: &Path,
    user_home: &Path,
    secrets: &dyn SecretStore,
    req: UpsertSshHostRequest,
    wsl_distro: &str,
) -> anyhow::Result<Vec<HostOverviewDto>> {
    let alias = sanitize_alias(&req.alias);
    if alias.is_empty() {
        anyhow::bail!("SSH 主机别名不能为空");
    }
    let host = req.host.trim().to_string();
    if host.is_empty() {
        anyhow::bail!("SSH 主机地址不能为空");
    }
    let username = req.username.trim().to_string();
    if username.is_empty() {
        anyhow::bail!("SSH 用户名不能为空");
    }
    let port = if req.port == 0 { 22 } else { req.port };
    let host_id = req
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| format!("ssh_{alias}"));

    let mut disk = load_hosts_disk_state(handler_home);
    let existing_host = disk.ssh_hosts.iter().find(|h| h.id == host_id).cloned();
    let prev_key_ref = existing_host.as_ref().and_then(|h| h.private_key_secret_ref.clone());
    let prev_pw_ref = existing_host.as_ref().and_then(|h| h.password_secret_ref.clone());

    let key_name = ssh_key_secret_name(&alias);
    let pw_name = ssh_password_secret_name(&alias);

    let secret_ref = if req.clear_private_key {
        let _ = secrets.delete_secret(&key_name);
        cleanup_ephemeral_ssh_keys(handler_home, Some(&alias));
        None
    } else if let Some(raw_key) = req.private_key.as_deref().map(str::trim) {
        if !raw_key.is_empty() {
            let mut normalized_key = raw_key.replace("\r\n", "\n");
            if !normalized_key.ends_with('\n') {
                normalized_key.push('\n');
            }
            secrets.set_secret(&key_name, &normalized_key)?;
            cleanup_ephemeral_ssh_keys(handler_home, Some(&alias));
            Some(format!("secret://{key_name}"))
        } else {
            prev_key_ref
        }
    } else {
        prev_key_ref
    };

    let password_ref = if req.clear_password {
        let _ = secrets.delete_secret(&pw_name);
        None
    } else if let Some(raw_pw) = req.password.as_deref() {
        if !raw_pw.is_empty() {
            if req.remember_password {
                secrets.set_secret(&pw_name, raw_pw)?;
                Some(format!("secret://{pw_name}"))
            } else {
                let _ = secrets.delete_secret(&pw_name);
                None
            }
        } else if !req.remember_password {
            let _ = secrets.delete_secret(&pw_name);
            None
        } else {
            prev_pw_ref
        }
    } else if !req.remember_password && req.auth_method.as_deref() == Some("password") {
        let _ = secrets.delete_secret(&pw_name);
        None
    } else {
        prev_pw_ref
    };

    let effective_auth_method = req
        .auth_method
        .as_deref()
        .map(SshAuthMethod::parse)
        .unwrap_or_else(|| {
            if password_ref.is_some() && secret_ref.is_none() {
                SshAuthMethod::Password
            } else if secret_ref.is_some() {
                SshAuthMethod::PrivateKey
            } else {
                SshAuthMethod::Agent
            }
        });

    let item = SshHostConfig {
        id: host_id.clone(),
        alias: alias.clone(),
        username: username.clone(),
        host: host.clone(),
        port,
        auth_method: effective_auth_method.as_str().to_string(),
        private_key_secret_ref: secret_ref,
        password_secret_ref: password_ref,
        remember_password: req.remember_password && effective_auth_method == SshAuthMethod::Password,
        sync_ssh_config: req.sync_ssh_config,
        notes: req.notes.trim().to_string(),
        created_at: Utc::now().to_rfc3339(),
    };

    if let Some(existing) = disk.ssh_hosts.iter_mut().find(|h| h.id == host_id) {
        *existing = item.clone();
    } else {
        disk.ssh_hosts.push(item.clone());
    }
    save_hosts_disk_state(handler_home, &disk)?;

    if req.sync_ssh_config {
        sync_ssh_config_block(user_home, &item)?;
    } else {
        remove_ssh_config_block(user_home, &alias)?;
    }

    Ok(list_hosts_overview(handler_home, wsl_distro))
}

pub fn delete_ssh_host_in_dir(
    handler_home: &Path,
    user_home: &Path,
    secrets: &dyn SecretStore,
    host_id: &str,
    wsl_distro: &str,
) -> anyhow::Result<Vec<HostOverviewDto>> {
    let mut disk = load_hosts_disk_state(handler_home);
    if let Some(removed) = disk.ssh_hosts.iter().find(|h| h.id == host_id).cloned() {
        let key_name = ssh_key_secret_name(&removed.alias);
        let pw_name = ssh_password_secret_name(&removed.alias);
        let _ = secrets.delete_secret(&key_name);
        let _ = secrets.delete_secret(&pw_name);
        cleanup_ephemeral_ssh_keys(handler_home, Some(&removed.alias));
        let _ = remove_ssh_config_block(user_home, &removed.alias);
    }
    disk.ssh_hosts.retain(|h| h.id != host_id);
    if disk.default_host_id == host_id {
        disk.default_host_id = if cfg!(windows) {
            "wsl_kali".to_string()
        } else {
            "host_local".to_string()
        };
    }
    save_hosts_disk_state(handler_home, &disk)?;
    Ok(list_hosts_overview(handler_home, wsl_distro))
}

pub fn clear_ssh_host_credentials_in_dir(
    handler_home: &Path,
    secrets: &dyn SecretStore,
    host_id: &str,
    wsl_distro: &str,
) -> anyhow::Result<Vec<HostOverviewDto>> {
    let mut disk = load_hosts_disk_state(handler_home);
    let host = disk
        .ssh_hosts
        .iter_mut()
        .find(|h| h.id == host_id)
        .ok_or_else(|| anyhow::anyhow!("未找到 SSH 主机 `{host_id}`"))?;
    let key_name = ssh_key_secret_name(&host.alias);
    let pw_name = ssh_password_secret_name(&host.alias);
    let _ = secrets.delete_secret(&key_name);
    let _ = secrets.delete_secret(&pw_name);
    cleanup_ephemeral_ssh_keys(handler_home, Some(&host.alias));
    host.private_key_secret_ref = None;
    host.password_secret_ref = None;
    host.remember_password = false;
    if host.auth_method != "agent" {
        host.auth_method = "agent".to_string();
    }
    save_hosts_disk_state(handler_home, &disk)?;
    Ok(list_hosts_overview(handler_home, wsl_distro))
}

pub fn ssh_password_secret_name(alias: &str) -> String {
    format!("ssh_password_{}", sanitize_alias(alias))
}

/// Removes temporary materialized `.pem` files under `<handler_home>/ssh_keys_ephemeral/`.
/// When `alias` is `None`, cleans every temporary key file in that directory (safe on exit).
pub fn cleanup_ephemeral_ssh_keys(handler_home: &Path, alias: Option<&str>) {
    let keys_dir = handler_home.join("ssh_keys_ephemeral");
    if !keys_dir.is_dir() {
        return;
    }
    if let Some(a) = alias {
        let p = keys_dir.join(format!("{}.pem", sanitize_alias(a)));
        let _ = fs::remove_file(p);
    } else if let Ok(rd) = fs::read_dir(&keys_dir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.extension().and_then(|s| s.to_str()) == Some("pem") {
                let _ = fs::remove_file(p);
            }
        }
    }
}

pub fn set_default_host_in_dir(
    handler_home: &Path,
    host_id: &str,
    wsl_distro: &str,
) -> anyhow::Result<Vec<HostOverviewDto>> {
    let mut disk = load_hosts_disk_state(handler_home);
    let known = host_id == "wsl_kali"
        || host_id == "host_local"
        || host_id.starts_with("wsl:")
        || disk.wsl_hosts.iter().any(|w| w.id == host_id)
        || disk.ssh_hosts.iter().any(|h| h.id == host_id);
    if !known {
        anyhow::bail!("未找到主机 `{host_id}`");
    }
    disk.default_host_id = host_id.to_string();
    save_hosts_disk_state(handler_home, &disk)?;
    Ok(list_hosts_overview(handler_home, wsl_distro))
}

pub fn sync_ssh_config_block(user_home: &Path, cfg: &SshHostConfig) -> anyhow::Result<()> {
    let ssh_dir = user_home.join(".ssh");
    fs::create_dir_all(&ssh_dir)?;
    let config_path = ssh_dir.join("config");
    let existing = fs::read_to_string(&config_path).unwrap_or_default();
    let stripped = strip_ssh_config_block(&existing, &cfg.alias);
    let begin = format!("# handler-ssh-begin:{}", cfg.alias);
    let end = format!("# handler-ssh-end:{}", cfg.alias);
    let mut block = format!(
        "{begin}\nHost {}\n  HostName {}\n  User {}\n  Port {}\n",
        cfg.alias, cfg.host, cfg.username, cfg.port
    );
    if !cfg.notes.trim().is_empty() {
        block.push_str(&format!("  # Notes: {}\n", cfg.notes.replace('\n', " ")));
    }
    block.push_str(&format!("{end}\n"));

    let mut next = stripped.trim_end().to_string();
    if !next.is_empty() {
        next.push_str("\n\n");
    }
    next.push_str(&block);
    fs::write(&config_path, next)?;
    Ok(())
}

pub fn remove_ssh_config_block(user_home: &Path, alias: &str) -> anyhow::Result<()> {
    let config_path = user_home.join(".ssh").join("config");
    if !config_path.is_file() {
        return Ok(());
    }
    let existing = fs::read_to_string(&config_path)?;
    let stripped = strip_ssh_config_block(&existing, alias);
    fs::write(&config_path, stripped)?;
    Ok(())
}

fn strip_ssh_config_block(raw: &str, alias: &str) -> String {
    let begin = format!("# handler-ssh-begin:{alias}");
    let end = format!("# handler-ssh-end:{alias}");
    let mut out = Vec::new();
    let mut skipping = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == begin {
            skipping = true;
            continue;
        }
        if skipping && trimmed == end {
            skipping = false;
            continue;
        }
        if !skipping {
            out.push(line);
        }
    }
    let joined = out.join("\n");
    if joined.trim().is_empty() {
        String::new()
    } else {
        format!("{}\n", joined.trim_end())
    }
}

pub fn materialize_ssh_spec(
    handler_home: &Path,
    secrets: &dyn SecretStore,
    cfg: &SshHostConfig,
) -> anyhow::Result<SshConnectionSpec> {
    let auth_method = cfg.effective_auth_method();
    let key_file = if auth_method == SshAuthMethod::PrivateKey {
        if let Some(ref sref) = cfg.private_key_secret_ref {
            if let Some(secret_name) = sref.strip_prefix("secret://") {
                if let Ok(Some(key_pem)) = secrets.get_secret(secret_name) {
                    let keys_dir = handler_home.join("ssh_keys_ephemeral");
                    fs::create_dir_all(&keys_dir)?;
                    let key_path = keys_dir.join(format!("{}.pem", sanitize_alias(&cfg.alias)));
                    fs::write(&key_path, key_pem.as_bytes())?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600));
                    }
                    Some(key_path)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let password = if auth_method == SshAuthMethod::Password {
        if let Some(ref pref) = cfg.password_secret_ref {
            if let Some(secret_name) = pref.strip_prefix("secret://") {
                secrets.get_secret(secret_name).ok().flatten()
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    Ok(SshConnectionSpec {
        id: cfg.id.clone(),
        alias: cfg.alias.clone(),
        username: cfg.username.clone(),
        host: cfg.host.clone(),
        port: cfg.port,
        auth_method,
        key_file,
        password,
    })
}

pub async fn test_ssh_host_connection(
    handler_home: &Path,
    secrets: &dyn SecretStore,
    req: UpsertSshHostRequest,
) -> SshTestResultDto {
    let started = Instant::now();
    let host = req.host.trim().to_string();
    let username = req.username.trim().to_string();
    if host.is_empty() || username.is_empty() {
        return SshTestResultDto {
            ok: false,
            latency_ms: 0,
            message: "请先填写主机地址与用户名".to_string(),
            remote_info: None,
        };
    }
    let port = if req.port == 0 { 22 } else { req.port };
    let alias = if req.alias.trim().is_empty() {
        "ssh-test".to_string()
    } else {
        sanitize_alias(&req.alias)
    };
    let disk = load_hosts_disk_state(handler_home);
    let existing = req
        .id
        .as_deref()
        .and_then(|id| disk.ssh_hosts.iter().find(|h| h.id == id))
        .cloned();

    let auth_method = req
        .auth_method
        .as_deref()
        .map(SshAuthMethod::parse)
        .unwrap_or_else(|| {
            if req.password.as_deref().is_some_and(|s| !s.is_empty()) {
                SshAuthMethod::Password
            } else if req.private_key.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                SshAuthMethod::PrivateKey
            } else if let Some(ref ex) = existing {
                ex.effective_auth_method()
            } else {
                SshAuthMethod::Agent
            }
        });

    let mut temp_key_path: Option<PathBuf> = None;
    let key_file = if auth_method == SshAuthMethod::PrivateKey {
        if let Some(raw_key) = req.private_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let dir = std::env::temp_dir().join("handler_ssh_test");
            let _ = fs::create_dir_all(&dir);
            let p = dir.join(format!("test_{}.pem", uuid::Uuid::new_v4().simple()));
            let mut normalized = raw_key.replace("\r\n", "\n");
            if !normalized.ends_with('\n') {
                normalized.push('\n');
            }
            if fs::write(&p, normalized.as_bytes()).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600));
                }
                temp_key_path = Some(p.clone());
                Some(p)
            } else {
                None
            }
        } else if let Some(ref ex) = existing {
            materialize_ssh_spec(handler_home, secrets, ex).ok().and_then(|s| s.key_file)
        } else {
            None
        }
    } else {
        None
    };

    let password = if auth_method == SshAuthMethod::Password {
        if let Some(pw) = req.password.as_deref().filter(|s| !s.is_empty()) {
            Some(pw.to_string())
        } else if let Some(ref ex) = existing {
            ex.password_secret_ref
                .as_deref()
                .and_then(|r| r.strip_prefix("secret://"))
                .and_then(|name| secrets.get_secret(name).ok().flatten())
        } else {
            None
        }
    } else {
        None
    };

    let spec = SshConnectionSpec {
        id: format!("test_{}", uuid::Uuid::new_v4().simple()),
        alias,
        username,
        host,
        port,
        auth_method,
        key_file,
        password,
    };

    let pool = SshShellPool::new();
    let probe = pool
        .execute_on_ssh(&spec, None, "echo HANDLER_SSH_OK && uname -sr", 10)
        .await;
    pool.invalidate(&spec.id).await;
    if let Some(p) = temp_key_path {
        let _ = fs::remove_file(p);
    }

    let latency_ms = started.elapsed().as_millis() as u64;
    match probe {
        Ok((rc, timed_out, out, _ms)) if !timed_out && rc == Some(0) && out.contains("HANDLER_SSH_OK") => {
            let remote = out
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.contains("HANDLER_SSH_OK"))
                .map(ToString::to_string);
            SshTestResultDto {
                ok: true,
                latency_ms,
                message: format!("连接成功（{}ms）", latency_ms),
                remote_info: remote,
            }
        }
        Ok((rc, timed_out, out, _ms)) => SshTestResultDto {
            ok: false,
            latency_ms,
            message: if timed_out {
                "SSH 连接超时（10s），请检查主机地址、端口、认证方式或防火墙".to_string()
            } else {
                let preview = out.lines().take(2).collect::<Vec<_>>().join(" ");
                format!(
                    "SSH 认证或握手失败（exit={:?}）{}",
                    rc,
                    if preview.is_empty() { String::new() } else { format!(": {preview}") }
                )
            },
            remote_info: None,
        },
        Err(e) => SshTestResultDto {
            ok: false,
            latency_ms,
            message: format!("SSH 连接失败: {e}"),
            remote_info: None,
        },
    }
}

const LINUX_TELEMETRY_CMD: &str = r#"uname -sr; uptime -p 2>/dev/null || uptime; awk '/cpu /{u=$2+$4; t=$2+$4+$5; if(t>0) printf "CPU:%.1f\n", u*100/t}' /proc/stat 2>/dev/null; free -m 2>/dev/null | awk '/Mem:/{printf "MEM:%s:%s\n", $3, $2}'; df -BG / 2>/dev/null | awk 'NR==2{gsub(/G/,"",$3); gsub(/G/,"",$2); printf "DISK:%s:%s\n", $3, $2}'; awk '{r+=$6; w+=$10} END{printf "DISKIO:%.0f\n", (r+w)*512}' /proc/diskstats 2>/dev/null"#;

pub fn parse_linux_telemetry(host_id: &str, latency_ms: u64, raw: &str) -> HostTelemetryDto {
    let mut os_info = String::new();
    let mut uptime = String::new();
    let mut cpu_percent = 0.0f32;
    let mut mem_used_mb = 0u64;
    let mut mem_total_mb = 0u64;
    let mut disk_used_gb = 0.0f32;
    let mut disk_total_gb = 0.0f32;
    let mut disk_io_bytes: Option<u64> = None;

    for (idx, line) in raw.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if idx == 0 {
            os_info = t.to_string();
        } else if let Some(rest) = t.strip_prefix("CPU:") {
            cpu_percent = rest.trim().parse::<f32>().unwrap_or(0.0);
        } else if let Some(rest) = t.strip_prefix("MEM:") {
            let mut parts = rest.split(':');
            mem_used_mb = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            mem_total_mb = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        } else if let Some(rest) = t.strip_prefix("DISK:") {
            let mut parts = rest.split(':');
            disk_used_gb = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
            disk_total_gb = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
        } else if let Some(rest) = t.strip_prefix("DISKIO:") {
            if let Ok(b) = rest.trim().parse::<u64>() {
                disk_io_bytes = Some(b);
            }
        } else if uptime.is_empty() {
            uptime = t.to_string();
        }
    }

    let disk_io_kbs = disk_io_bytes
        .map(|b| compute_disk_io_kbs(host_id, b))
        .unwrap_or(0.0);

    HostTelemetryDto {
        host_id: host_id.to_string(),
        connected: !os_info.is_empty(),
        latency_ms,
        cpu_percent,
        mem_used_mb,
        mem_total_mb,
        disk_used_gb,
        disk_total_gb,
        disk_io_kbs,
        uptime,
        os_info: if os_info.is_empty() {
            "Linux".to_string()
        } else {
            os_info
        },
        error: None,
        history: Vec::new(),
    }
}

pub async fn probe_host_telemetry(
    handler_home: &Path,
    secrets: &dyn SecretStore,
    shell_pool: &PersistentShellPool,
    ssh_pool: &SshShellPool,
    wsl_distro: &str,
    host_id: &str,
) -> HostTelemetryDto {
    let disk = load_hosts_disk_state(handler_home);
    if let Some(target_distro) = if !cfg!(windows) && host_id == "host_local" {
        Some(wsl_distro.to_string())
    } else {
        resolve_wsl_distro_for_host(&disk, host_id, wsl_distro)
    } {
        let shell = shell_pool.get_or_create(&target_distro, false).await;
        match shell.execute_raw(None, LINUX_TELEMETRY_CMD, 10).await {
            Ok((_, false, out, ms)) => {
                let mut dto = parse_linux_telemetry(host_id, ms, &out);
                attach_and_record_telemetry(&mut dto);
                return dto;
            }
            Ok((_, true, _, ms)) => {
                let mut dto = HostTelemetryDto {
                    host_id: host_id.to_string(),
                    connected: false,
                    latency_ms: ms,
                    cpu_percent: 0.0,
                    mem_used_mb: 0,
                    mem_total_mb: 0,
                    disk_used_gb: 0.0,
                    disk_total_gb: 0.0,
                    disk_io_kbs: 0.0,
                    uptime: String::new(),
                    os_info: format!("WSL2 {target_distro}"),
                    error: Some("探活超时".to_string()),
                    history: Vec::new(),
                };
                attach_and_record_telemetry(&mut dto);
                return dto;
            }
            Err(e) => {
                let mut dto = HostTelemetryDto {
                    host_id: host_id.to_string(),
                    connected: false,
                    latency_ms: 0,
                    cpu_percent: 0.0,
                    mem_used_mb: 0,
                    mem_total_mb: 0,
                    disk_used_gb: 0.0,
                    disk_total_gb: 0.0,
                    disk_io_kbs: 0.0,
                    uptime: String::new(),
                    os_info: format!("WSL2 {target_distro}"),
                    error: Some(e.to_string()),
                    history: Vec::new(),
                };
                attach_and_record_telemetry(&mut dto);
                return dto;
            }
        }
    }

    if host_id == "host_local" && cfg!(windows) {
        let mut dto = probe_windows_local_telemetry_native(host_id);
        attach_and_record_telemetry(&mut dto);
        return dto;
    }

    let disk = load_hosts_disk_state(handler_home);
    let Some(ssh_cfg) = disk
        .ssh_hosts
        .iter()
        .find(|h| h.id == host_id || h.alias == host_id)
    else {
        return HostTelemetryDto {
            host_id: host_id.to_string(),
            connected: false,
            latency_ms: 0,
            cpu_percent: 0.0,
            mem_used_mb: 0,
            mem_total_mb: 0,
            disk_used_gb: 0.0,
            disk_total_gb: 0.0,
            disk_io_kbs: 0.0,
            uptime: String::new(),
            os_info: host_id.to_string(),
            error: Some(format!("未找到主机 `{host_id}`")),
            history: Vec::new(),
        };
    };

    let mut dto = match materialize_ssh_spec(handler_home, secrets, ssh_cfg) {
        Ok(spec) => match ssh_pool.execute_on_ssh(&spec, None, LINUX_TELEMETRY_CMD, 12).await {
            Ok((Some(0), false, out, ms)) | Ok((None, false, out, ms)) if !out.trim().is_empty() => {
                parse_linux_telemetry(host_id, ms, &out)
            }
            Ok((_, timed_out, out, ms)) => HostTelemetryDto {
                host_id: host_id.to_string(),
                connected: false,
                latency_ms: ms,
                cpu_percent: 0.0,
                mem_used_mb: 0,
                mem_total_mb: 0,
                disk_used_gb: 0.0,
                disk_total_gb: 0.0,
                disk_io_kbs: 0.0,
                uptime: String::new(),
                os_info: format!("SSH {}@{}", ssh_cfg.username, ssh_cfg.host),
                error: Some(if timed_out {
                    "SSH 连接超时".to_string()
                } else if out.trim().is_empty() {
                    "SSH 无输出或认证失败".to_string()
                } else {
                    out.trim().to_string()
                }),
                history: Vec::new(),
            },
            Err(e) => HostTelemetryDto {
                host_id: host_id.to_string(),
                connected: false,
                latency_ms: 0,
                cpu_percent: 0.0,
                mem_used_mb: 0,
                mem_total_mb: 0,
                disk_used_gb: 0.0,
                disk_total_gb: 0.0,
                disk_io_kbs: 0.0,
                uptime: String::new(),
                os_info: format!("SSH {}@{}", ssh_cfg.username, ssh_cfg.host),
                error: Some(e.to_string()),
                history: Vec::new(),
            },
        },
        Err(e) => HostTelemetryDto {
            host_id: host_id.to_string(),
            connected: false,
            latency_ms: 0,
            cpu_percent: 0.0,
            mem_used_mb: 0,
            mem_total_mb: 0,
            disk_used_gb: 0.0,
            disk_total_gb: 0.0,
            disk_io_kbs: 0.0,
            uptime: String::new(),
            os_info: ssh_cfg.alias.clone(),
            error: Some(e.to_string()),
            history: Vec::new(),
        },
    };
    attach_and_record_telemetry(&mut dto);
    dto
}

pub async fn exec_on_host_terminal(
    handler_home: &Path,
    secrets: &dyn SecretStore,
    shell_pool: &PersistentShellPool,
    ssh_pool: &SshShellPool,
    wsl_distro: &str,
    host_id: &str,
    command: &str,
    timeout_secs: u64,
) -> anyhow::Result<HostTerminalExecResultDto> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        anyhow::bail!("命令不能为空");
    }

    let disk = load_hosts_disk_state(handler_home);
    if let Some(target_distro) = if !cfg!(windows) && host_id == "host_local" {
        Some(wsl_distro.to_string())
    } else {
        resolve_wsl_distro_for_host(&disk, host_id, wsl_distro)
    } {
        let shell = shell_pool.get_or_create(&target_distro, false).await;
        let (rc, timed_out, out, ms) = shell.execute_raw(None, trimmed, timeout_secs).await?;
        return Ok(HostTerminalExecResultDto {
            host_id: host_id.to_string(),
            command: trimmed.to_string(),
            exit_code: rc,
            output: if timed_out && out.trim().is_empty() {
                "Command timed out".to_string()
            } else {
                out
            },
            duration_ms: ms,
            persistent_session: true,
        });
    }

    if host_id == "host_local" && cfg!(windows) {
        let started = Instant::now();
        let out = match disk.windows_shell {
            WindowsShellKind::PowerShell => {
                let ps_bin = resolve_powershell_binary()
                    .unwrap_or_else(|| PathBuf::from("powershell.exe"));
                let ps_script = format!(
                    "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n$OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n{trimmed}"
                );
                let encoded = encode_powershell_utf16le_base64(&ps_script);
                handler_runner::hidden_command(ps_bin)
                    .args(["-NoProfile", "-EncodedCommand", &encoded])
                    .output()
                    .await?
            }
            WindowsShellKind::Cmd => {
                let cmd_bin = resolve_cmd_binary().unwrap_or_else(|| PathBuf::from("cmd.exe"));
                handler_runner::hidden_command(cmd_bin)
                    .args(["/Q", "/C", &format!("chcp 65001 >nul && {trimmed}")])
                    .output()
                    .await?
            }
            WindowsShellKind::GitBash => {
                let bash_bin = resolve_git_bash_binary().ok_or_else(|| {
                    anyhow::anyhow!("Git Bash 未安装，请在「Hosts / 设置」切换 PowerShell 或安装 Git for Windows")
                })?;
                use tokio::io::AsyncWriteExt;
                let mut child = handler_runner::hidden_command(bash_bin)
                    .arg("-s")
                    .env("LANG", "C.UTF-8")
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .spawn()?;
                if let Some(mut stdin) = child.stdin.take() {
                    let norm = format!("{}\n", trimmed.replace("\r\n", "\n"));
                    let _ = stdin.write_all(norm.as_bytes()).await;
                }
                child.wait_with_output().await?
            }
        };
        let mut combined = decode_windows_output(&out.stdout);
        let err = decode_windows_output(&out.stderr);
        if !err.trim().is_empty() {
            if !combined.is_empty() && !combined.ends_with('\n') {
                combined.push('\n');
            }
            combined.push_str(&err);
        }
        return Ok(HostTerminalExecResultDto {
            host_id: host_id.to_string(),
            command: trimmed.to_string(),
            exit_code: out.status.code(),
            output: combined,
            duration_ms: started.elapsed().as_millis() as u64,
            persistent_session: false,
        });
    }

    let disk = load_hosts_disk_state(handler_home);
    let ssh_cfg = disk
        .ssh_hosts
        .iter()
        .find(|h| h.id == host_id || h.alias == host_id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("未找到 SSH 主机 `{host_id}`"))?;
    let spec = materialize_ssh_spec(handler_home, secrets, &ssh_cfg)?;
    let (rc, _timed_out, out, ms) = ssh_pool
        .execute_on_ssh(&spec, None, trimmed, timeout_secs)
        .await?;
    Ok(HostTerminalExecResultDto {
        host_id: host_id.to_string(),
        command: trimmed.to_string(),
        exit_code: rc,
        output: out,
        duration_ms: ms,
        persistent_session: true,
    })
}

/// Native zero-subprocess Windows host telemetry (< 0.2ms, 0 `powershell.exe` spawned).
#[cfg(windows)]
fn probe_windows_local_telemetry_native(host_id: &str) -> HostTelemetryDto {
    let started = Instant::now();

    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[repr(C)]
    #[derive(Default, Copy, Clone)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    impl FileTime {
        fn as_u64(self) -> u64 {
            ((self.dw_high_date_time as u64) << 32) | (self.dw_low_date_time as u64)
        }
    }

    extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
        fn GetTickCount64() -> u64;
        fn GetSystemTimes(
            lp_idle_time: *mut FileTime,
            lp_kernel_time: *mut FileTime,
            lp_user_time: *mut FileTime,
        ) -> i32;
    }

    static PREV_CPU: std::sync::OnceLock<std::sync::Mutex<Option<(u64, u64)>>> =
        std::sync::OnceLock::new();

    let (mem_used_mb, mem_total_mb) = unsafe {
        let mut st = MemoryStatusEx {
            dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut st) != 0 {
            let total = st.ull_total_phys / (1024 * 1024);
            let used = st.ull_total_phys.saturating_sub(st.ull_avail_phys) / (1024 * 1024);
            (used, total)
        } else {
            (0, 0)
        }
    };

    let (disk_used_gb, disk_total_gb) = unsafe {
        let drive: Vec<u16> = "C:\\\0".encode_utf16().collect();
        let mut free_avail: u64 = 0;
        let mut total_bytes: u64 = 0;
        let mut total_free: u64 = 0;
        if GetDiskFreeSpaceExW(
            drive.as_ptr(),
            &mut free_avail,
            &mut total_bytes,
            &mut total_free,
        ) != 0
        {
            let gb = 1024.0 * 1024.0 * 1024.0;
            let total = ((total_bytes as f64 / gb) * 10.0).round() / 10.0;
            let used =
                ((total_bytes.saturating_sub(total_free) as f64 / gb) * 10.0).round() / 10.0;
            (used, total)
        } else {
            (0.0, 0.0)
        }
    };

    let uptime = unsafe {
        let total_secs = GetTickCount64() / 1000;
        let days = total_secs / 86400;
        let hours = (total_secs % 86400) / 3600;
        let mins = (total_secs % 3600) / 60;
        format!("up {days}d {hours}h {mins}m")
    };

    let cpu_percent = unsafe {
        let mut idle = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
            let idle_v = idle.as_u64();
            let total_v = kernel.as_u64().saturating_add(user.as_u64());
            let cell = PREV_CPU.get_or_init(|| std::sync::Mutex::new(None));
            let mut guard = cell.lock().unwrap_or_else(|e| e.into_inner());
            let pct = if let Some((prev_idle, prev_total)) = *guard {
                let d_idle = idle_v.saturating_sub(prev_idle);
                let d_total = total_v.saturating_sub(prev_total);
                if d_total > 0 {
                    (((d_total.saturating_sub(d_idle)) as f64 / d_total as f64) * 1000.0).round()
                        / 10.0
                } else {
                    0.0
                }
            } else {
                0.0
            };
            *guard = Some((idle_v, total_v));
            pct.clamp(0.0, 100.0)
        } else {
            0.0
        }
    };

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQuerySystemInformation(
            system_information_class: u32,
            system_information: *mut u8,
            system_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
    }

    let disk_io_kbs = unsafe {
        // SystemPerformanceInformation (class = 2):
        // offset 8 = IoReadTransferCount (i64), offset 16 = IoWriteTransferCount (i64)
        let mut buf = [0u8; 512];
        let mut ret_len: u32 = 0;
        let status = NtQuerySystemInformation(2, buf.as_mut_ptr(), buf.len() as u32, &mut ret_len);
        if status >= 0 && ret_len >= 24 {
            let read_bytes = i64::from_le_bytes(buf[8..16].try_into().unwrap_or([0; 8])).max(0) as u64;
            let write_bytes = i64::from_le_bytes(buf[16..24].try_into().unwrap_or([0; 8])).max(0) as u64;
            compute_disk_io_kbs(host_id, read_bytes.saturating_add(write_bytes))
        } else {
            0.0
        }
    };

    HostTelemetryDto {
        host_id: host_id.to_string(),
        connected: true,
        latency_ms: started.elapsed().as_millis() as u64,
        cpu_percent: cpu_percent as f32,
        mem_used_mb,
        mem_total_mb,
        disk_used_gb: disk_used_gb as f32,
        disk_total_gb: disk_total_gb as f32,
        disk_io_kbs,
        uptime,
        os_info: "Windows Host (Native)".to_string(),
        error: None,
        history: Vec::new(),
    }
}

#[cfg(not(windows))]
fn probe_windows_local_telemetry_native(host_id: &str) -> HostTelemetryDto {
    HostTelemetryDto {
        host_id: host_id.to_string(),
        connected: true,
        latency_ms: 0,
        cpu_percent: 0.0,
        mem_used_mb: 0,
        mem_total_mb: 0,
        disk_used_gb: 0.0,
        disk_total_gb: 0.0,
        disk_io_kbs: 0.0,
        uptime: String::new(),
        os_info: "Host".to_string(),
        error: None,
        history: Vec::new(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostEnvPackageDto {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostEnvironmentDto {
    pub host_id: String,
    pub system: String,
    pub kernel: String,
    pub arch: String,
    pub openssl: String,
    pub cpu_cores: u32,
    pub workdir: String,
    pub user: String,
    pub boot_time: String,
    #[serde(default)]
    pub python_executable: String,
    #[serde(default)]
    pub python_env_kind: String,
    #[serde(default)]
    pub security_tools: Vec<HostEnvPackageDto>,
    pub toolchains: Vec<HostEnvPackageDto>,
    pub python_packages: Vec<HostEnvPackageDto>,
    pub npm_packages: Vec<HostEnvPackageDto>,
}

fn parse_env_probe_lines(host_id: &str, raw: &str, fallback_workdir: &str) -> HostEnvironmentDto {
    let mut env = HostEnvironmentDto {
        host_id: host_id.to_string(),
        system: std::env::consts::OS.to_string(),
        kernel: String::new(),
        arch: std::env::consts::ARCH.to_string(),
        openssl: "未检测到".to_string(),
        cpu_cores: std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(4),
        workdir: fallback_workdir.to_string(),
        user: std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "operator".to_string()),
        boot_time: String::new(),
        python_executable: String::new(),
        python_env_kind: String::new(),
        security_tools: Vec::new(),
        toolchains: Vec::new(),
        python_packages: Vec::new(),
        npm_packages: Vec::new(),
    };

    for line in raw.lines() {
        let t = line.trim();
        if let Some(v) = t.strip_prefix("SYS=") {
            if !v.is_empty() {
                env.system = v.to_string();
            }
        } else if let Some(v) = t.strip_prefix("KERNEL=") {
            if !v.is_empty() {
                env.kernel = v.to_string();
            }
        } else if let Some(v) = t.strip_prefix("ARCH=") {
            if !v.is_empty() {
                env.arch = v.to_string();
            }
        } else if let Some(v) = t.strip_prefix("OPENSSL=") {
            if !v.is_empty() {
                env.openssl = v.to_string();
            }
        } else if let Some(v) = t.strip_prefix("CORES=") {
            if let Ok(c) = v.trim().parse::<u32>() {
                if c > 0 {
                    env.cpu_cores = c;
                }
            }
        } else if let Some(v) = t.strip_prefix("USER=") {
            if !v.is_empty() {
                env.user = v.to_string();
            }
        } else if let Some(v) = t.strip_prefix("WORKDIR=") {
            if !v.is_empty() {
                env.workdir = v.to_string();
            }
        } else if let Some(v) = t.strip_prefix("BOOT=") {
            if !v.is_empty() {
                env.boot_time = v.to_string();
            }
        } else if let Some(v) = t.strip_prefix("PYENV=") {
            if !v.is_empty() {
                env.python_env_kind = v.to_string();
            }
        } else if let Some(json_str) = t.strip_prefix("PYJSON=") {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(json_str) {
                if let Some(exe) = val.get("exe").and_then(|v| v.as_str()) {
                    env.python_executable = exe.to_string();
                    if env.python_env_kind.is_empty() {
                        let low = exe.to_ascii_lowercase();
                        env.python_env_kind = if low.contains("conda") || low.contains("anaconda") {
                            "conda".to_string()
                        } else if low.contains("venv") || low.contains(".venv") {
                            "venv".to_string()
                        } else if low.contains("uv") {
                            "uv".to_string()
                        } else if low.contains("pipx") {
                            "pipx".to_string()
                        } else {
                            "system".to_string()
                        };
                    }
                }
                if let Some(ver) = val.get("ver").and_then(|v| v.as_str()) {
                    if !env.toolchains.iter().any(|t| t.name == "python" || t.name == "python3") {
                        env.toolchains.push(HostEnvPackageDto {
                            name: "python".to_string(),
                            version: format!("Python {ver}"),
                        });
                    }
                }
                if let Some(arr) = val.get("pkgs").and_then(|v| v.as_array()) {
                    env.python_packages.clear();
                    for item in arr.iter().take(2000) {
                        if let Some(pair) = item.as_array() {
                            let n = pair.first().and_then(|v| v.as_str()).unwrap_or("").trim();
                            let v = pair.get(1).and_then(|v| v.as_str()).unwrap_or("").trim();
                            if !n.is_empty() {
                                env.python_packages.push(HostEnvPackageDto {
                                    name: n.to_string(),
                                    version: v.to_string(),
                                });
                            }
                        }
                    }
                }
            }
        } else if let Some(rest) = t.strip_prefix("SECTOOL=") {
            if let Some((n, v)) = rest.split_once('|') {
                let ver = v.trim();
                env.security_tools.push(HostEnvPackageDto {
                    name: n.trim().to_string(),
                    version: if ver.is_empty() {
                        "ready".to_string()
                    } else {
                        ver.chars().take(64).collect()
                    },
                });
            }
        } else if let Some(rest) = t.strip_prefix("TOOL=") {
            if let Some((n, v)) = rest.split_once('|') {
                let ver = v.trim();
                if !ver.is_empty() {
                    env.toolchains.push(HostEnvPackageDto {
                        name: n.trim().to_string(),
                        version: ver.chars().take(64).collect(),
                    });
                }
            }
        } else if let Some(rest) = t.strip_prefix("PY=") {
            if let Some((n, v)) = rest.split_once('|') {
                if env.python_packages.len() < 2000 {
                    env.python_packages.push(HostEnvPackageDto {
                        name: n.trim().to_string(),
                        version: v.trim().to_string(),
                    });
                }
            }
        } else if let Some(rest) = t.strip_prefix("NPM=") {
            if let Some((n, v)) = rest.split_once('|') {
                if env.npm_packages.len() < 300 {
                    env.npm_packages.push(HostEnvPackageDto {
                        name: n.trim().to_string(),
                        version: v.trim().to_string(),
                    });
                }
            }
        }
    }
    env
}

pub async fn probe_host_environment(
    handler_home: &Path,
    secrets: &dyn SecretStore,
    ssh_pool: &SshShellPool,
    wsl_distro: &str,
    host_id: &str,
    force_refresh: bool,
) -> HostEnvironmentDto {
    use std::collections::HashMap;
    static ENV_CACHE: std::sync::OnceLock<
        std::sync::Mutex<HashMap<String, (Instant, HostEnvironmentDto)>>,
    > = std::sync::OnceLock::new();
    let cache = ENV_CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    if !force_refresh {
        if let Ok(guard) = cache.lock() {
            if let Some((ts, dto)) = guard.get(host_id) {
                if ts.elapsed() < std::time::Duration::from_secs(90) {
                    return dto.clone();
                }
            }
        }
    }

    let disk = load_hosts_disk_state(handler_home);
    let fallback_wd = handler_home.display().to_string();

    let linux_script = r#"
echo "SYS=$(grep -m1 '^PRETTY_NAME=' /etc/os-release 2>/dev/null | cut -d= -f2- | tr -d '"' || uname -s)"
echo "KERNEL=$(uname -sr)"
echo "ARCH=$(uname -m)"
echo "CORES=$(nproc 2>/dev/null || echo 4)"
echo "USER=$(whoami 2>/dev/null || echo root)"
echo "WORKDIR=$(pwd)"
echo "BOOT=$(uptime -s 2>/dev/null || true)"
command -v openssl >/dev/null 2>&1 && echo "OPENSSL=$(openssl version 2>/dev/null | awk '{print $2}')"
for t in python3 node npm git go cargo rustc gcc uv pipx conda; do
  if command -v "$t" >/dev/null 2>&1; then
    case "$t" in
      go) v=$("$t" version 2>/dev/null | head -n1) ;;
      *) v=$("$t" --version 2>/dev/null | head -n1) ;;
    esac
    echo "TOOL=$t|$v"
  fi
done
for st in gdb radare2 nmap sqlmap ffuf nuclei httpx tshark docker wsl; do
  bin="$st"
  if [ "$st" = "radare2" ] && ! command -v radare2 >/dev/null 2>&1 && command -v r2 >/dev/null 2>&1; then
    bin="r2"
  fi
  if command -v "$bin" >/dev/null 2>&1; then
    sv=$("$bin" --version 2>/dev/null | head -n1)
    [ -z "$sv" ] && sv=$("$bin" -v 2>/dev/null | head -n1)
    [ -z "$sv" ] && sv="ready"
    echo "SECTOOL=$st|$sv"
  else
    echo "SECTOOL=$st|未安装"
  fi
done
PY_BIN=""
PY_KIND="system"
if [ -n "$VIRTUAL_ENV" ] && [ -x "$VIRTUAL_ENV/bin/python" ]; then
  PY_BIN="$VIRTUAL_ENV/bin/python"; PY_KIND="venv"
elif [ -n "$CONDA_PREFIX" ] && [ -x "$CONDA_PREFIX/bin/python" ]; then
  PY_BIN="$CONDA_PREFIX/bin/python"; PY_KIND="conda"
elif command -v python3 >/dev/null 2>&1; then
  PY_BIN="$(command -v python3)"
elif command -v python >/dev/null 2>&1; then
  PY_BIN="$(command -v python)"
fi
echo "PYENV=$PY_KIND"
if [ -n "$PY_BIN" ]; then
  PYOUT=$("$PY_BIN" -c "import base64;exec(base64.b64decode('aW1wb3J0IHN5cywganNvbiwgaW1wb3J0bGliLm1ldGFkYXRhIGFzIG0KcGtncyA9IHt9CmZvciBkIGluIG0uZGlzdHJpYnV0aW9ucygpOgogICAgdHJ5OgogICAgICAgIG1kID0gZC5tZXRhZGF0YQogICAgICAgIG5hbWUgPSAobWQuZ2V0KCJOYW1lIikgaWYgbWQgZWxzZSBOb25lKSBvciBnZXRhdHRyKGQsICJuYW1lIiwgTm9uZSkgb3IgIiIKICAgICAgICB2ZXIgPSBzdHIoZC52ZXJzaW9uIG9yICIiKQogICAgICAgIGlmIG5hbWU6CiAgICAgICAgICAgIHBrZ3NbbmFtZS5sb3dlcigpXSA9IChuYW1lLCB2ZXIpCiAgICBleGNlcHQgRXhjZXB0aW9uOgogICAgICAgIHBhc3MKcHJpbnQoanNvbi5kdW1wcyh7ImV4ZSI6IHN5cy5leGVjdXRhYmxlLCAidmVyIjogc3lzLnZlcnNpb24uc3BsaXQoKVswXSwgInBrZ3MiOiBzb3J0ZWQocGtncy52YWx1ZXMoKSwga2V5PWxhbWJkYSB4OiB4WzBdLmxvd2VyKCkpfSkpCg=='))" 2>/dev/null || true)
  [ -n "$PYOUT" ] && echo "PYJSON=$PYOUT"
fi
if command -v npm >/dev/null 2>&1 && [ -n "$PY_BIN" ]; then
  npm list -g --depth=0 --json 2>/dev/null | "$PY_BIN" -c 'import sys,json; d=json.load(sys.stdin).get("dependencies",{}); [print(f"NPM={k}|{v.get(\"version\",\"\")}") for k,v in sorted(d.items())]' 2>/dev/null || true
fi
"#;

    let raw_out = if let Some(target_distro) = resolve_wsl_distro_for_host(&disk, host_id, wsl_distro) {
        if cfg!(windows) {
            let mut cmd = hidden_std_command("wsl.exe");
            cmd.args(["-d", &target_distro, "--", "bash", "-s"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null());
            cmd.spawn()
                .and_then(|mut c| {
                    if let Some(mut si) = c.stdin.take() {
                        use std::io::Write;
                        let _ = si.write_all(linux_script.as_bytes());
                    }
                    c.wait_with_output()
                })
                .map(|o| decode_windows_output(&o.stdout))
                .unwrap_or_default()
        } else {
            let mut cmd = hidden_std_command("/bin/bash");
            cmd.args(["-c", linux_script]);
            cmd.output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default()
        }
    } else if host_id == "host_local" || host_id.is_empty() {
        if cfg!(windows) {
            let ps_script = r#"
$ErrorActionPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$os = Get-CimInstance Win32_OperatingSystem
Write-Output ("SYS=" + $os.Caption)
Write-Output ("KERNEL=" + [System.Environment]::OSVersion.VersionString)
Write-Output ("ARCH=" + $env:PROCESSOR_ARCHITECTURE)
Write-Output ("CORES=" + $env:NUMBER_OF_PROCESSORS)
Write-Output ("USER=" + $env:USERNAME)
Write-Output ("WORKDIR=" + (Get-Location).Path)
if ($os.LastBootUpTime) { Write-Output ("BOOT=" + $os.LastBootUpTime.ToString("yyyy-MM-dd HH:mm")) }
if (Get-Command openssl -ErrorAction SilentlyContinue) { Write-Output ("OPENSSL=" + ((openssl version 2>$null | Select-Object -First 1) -replace '^OpenSSL\s+','' -replace '\s.*$','')) }
foreach ($t in @('node','npm','git','winget','cargo','rustc','go','uv','pipx','conda','pandoc')) {
  $cmdInfo = Get-Command $t -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($cmdInfo) {
    if ($t -eq 'go') { $v = (& $t version 2>$null | Select-Object -First 1) }
    else { $v = (& $t --version 2>$null | Select-Object -First 1) }
    if ($v) { Write-Output ("TOOL=" + $t + "|" + $v) }
  }
}
foreach ($st in @('gdb','radare2','nmap','sqlmap','ffuf','nuclei','httpx','tshark','docker','wsl')) {
  $c = Get-Command $st -ErrorAction SilentlyContinue | Where-Object { $_.Source -notlike '*\WindowsApps\*' } | Select-Object -First 1
  if (-not $c -and $st -eq 'radare2') { $c = Get-Command r2 -ErrorAction SilentlyContinue | Select-Object -First 1 }
  if (-not $c -and $st -eq 'wsl') { $c = Get-Command wsl.exe -ErrorAction SilentlyContinue | Select-Object -First 1 }
  if ($c) {
    $sv = (& $c.Source --version 2>$null | Select-Object -First 1)
    if (-not $sv) { $sv = "ready" }
    Write-Output ("SECTOOL=" + $st + "|" + $sv)
  } else {
    Write-Output ("SECTOOL=" + $st + "|未安装")
  }
}
# Resolve real Python interpreter, strictly skipping Microsoft Store WindowsApps stub!
$pyB64 = 'aW1wb3J0IHN5cywganNvbiwgaW1wb3J0bGliLm1ldGFkYXRhIGFzIG0KcGtncyA9IHt9CmZvciBkIGluIG0uZGlzdHJpYnV0aW9ucygpOgogICAgdHJ5OgogICAgICAgIG1kID0gZC5tZXRhZGF0YQogICAgICAgIG5hbWUgPSAobWQuZ2V0KCJOYW1lIikgaWYgbWQgZWxzZSBOb25lKSBvciBnZXRhdHRyKGQsICJuYW1lIiwgTm9uZSkgb3IgIiIKICAgICAgICB2ZXIgPSBzdHIoZC52ZXJzaW9uIG9yICIiKQogICAgICAgIGlmIG5hbWU6CiAgICAgICAgICAgIHBrZ3NbbmFtZS5sb3dlcigpXSA9IChuYW1lLCB2ZXIpCiAgICBleGNlcHQgRXhjZXB0aW9uOgogICAgICAgIHBhc3MKcHJpbnQoanNvbi5kdW1wcyh7ImV4ZSI6IHN5cy5leGVjdXRhYmxlLCAidmVyIjogc3lzLnZlcnNpb24uc3BsaXQoKVswXSwgInBrZ3MiOiBzb3J0ZWQocGtncy52YWx1ZXMoKSwga2V5PWxhbWJkYSB4OiB4WzBdLmxvd2VyKCkpfSkpCg=='
$pyExecArg = "import base64;exec(base64.b64decode('$pyB64'))"
$pyCandidates = @()
if ($env:VIRTUAL_ENV -and (Test-Path (Join-Path $env:VIRTUAL_ENV "Scripts\python.exe"))) {
  $pyCandidates += (Join-Path $env:VIRTUAL_ENV "Scripts\python.exe")
}
if ($env:CONDA_PREFIX -and (Test-Path (Join-Path $env:CONDA_PREFIX "python.exe"))) {
  $pyCandidates += (Join-Path $env:CONDA_PREFIX "python.exe")
}
foreach ($cmd in (Get-Command python -All -ErrorAction SilentlyContinue)) {
  if ($cmd.Source) { $pyCandidates += $cmd.Source }
}
foreach ($cmd in (Get-Command python3 -All -ErrorAction SilentlyContinue)) {
  if ($cmd.Source) { $pyCandidates += $cmd.Source }
}
if (Get-Command py -ErrorAction SilentlyContinue) {
  $pyFromLauncher = (& py -3 -c "import sys;print(sys.executable)" 2>$null | Select-Object -First 1)
  if ($pyFromLauncher) { $pyCandidates += $pyFromLauncher.Trim() }
}
$pyJson = $null
$pyKind = "system"
$seenPy = @{}
foreach ($cand in $pyCandidates) {
  if (-not $cand) { continue }
  if ($cand -like '*\WindowsApps\*') { continue }
  if (-not (Test-Path $cand)) { continue }
  $key = $cand.ToLowerInvariant()
  if ($seenPy.ContainsKey($key)) { continue }
  $seenPy[$key] = $true
  $out = & $cand -c $pyExecArg 2>$null | Select-Object -First 1
  if ($out -and $out.Trim().StartsWith('{')) {
    $pyJson = $out.Trim()
    if ($cand -like '*conda*' -or $cand -like '*Anaconda*') { $pyKind = "conda" }
    elseif ($cand -like '*venv*') { $pyKind = "venv" }
    elseif ($cand -like '*uv*') { $pyKind = "uv" }
    elseif ($cand -like '*pipx*') { $pyKind = "pipx" }
    else { $pyKind = "system" }
    break
  }
}
Write-Output ("PYENV=" + $pyKind)
if ($pyJson) { Write-Output ("PYJSON=" + $pyJson) }
if (Get-Command npm -ErrorAction SilentlyContinue) {
  try {
    $j = npm list -g --depth=0 --json 2>$null | ConvertFrom-Json
    if ($j.dependencies) {
      $j.dependencies.PSObject.Properties | Sort-Object Name | ForEach-Object {
        Write-Output ("NPM=" + $_.Name + "|" + $_.Value.version)
      }
    }
  } catch {}
}
"#;
            let encoded = encode_powershell_utf16le_base64(ps_script);
            let ps_bin = resolve_powershell_binary()
                .unwrap_or_else(|| PathBuf::from("powershell.exe"));
            let mut cmd = hidden_std_command(&ps_bin);
            cmd.args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded]);
            cmd.output()
                .map(|o| decode_windows_output(&o.stdout))
                .unwrap_or_default()
        } else {
            let mut cmd = hidden_std_command("/bin/bash");
            cmd.args(["-c", linux_script]);
            cmd.output()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default()
        }
    } else if let Some(ssh_cfg) = disk.ssh_hosts.iter().find(|h| h.id == host_id || h.alias == host_id).cloned() {
        if let Ok(spec) = materialize_ssh_spec(handler_home, secrets, &ssh_cfg) {
            ssh_pool
                .execute_on_ssh(&spec, None, linux_script, 12)
                .await
                .map(|(_, _, out, _)| out)
                .unwrap_or_default()
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    let dto = parse_env_probe_lines(host_id, &raw_out, &fallback_wd);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(host_id.to_string(), (Instant::now(), dto.clone()));
    }
    dto
}
