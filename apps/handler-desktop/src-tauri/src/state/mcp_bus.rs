use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use handler_core::McpServerConfig;
use handler_gateway::McpRouterDelegate;
use handler_mcp::{
    validate_sse_endpoint_origin, BuiltinMcpServer, DockerMcpServer, KnowledgeBaseMcpServer,
    McpHub, GLOBAL_MCP_CAPTURE_GUARD_BYTES,
};
use handler_store::{GraphStore, McpCallLogRecord, McpCallStatsRecord, McpServerV2Record};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::arsenal::binary_in_path;
use super::{lock_or_recover, DesktopState};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpRouterDiskState {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_router_mode")]
    pub mode: String, // "global_write" | "single_process"
    #[serde(default)]
    pub wired_agents: Vec<String>,
}

fn default_router_mode() -> String {
    "global_write".to_string()
}

impl Default for McpRouterDiskState {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: default_router_mode(),
            wired_agents: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockerEnvProbeDto {
    pub wsl_available: bool,
    pub kali_available: bool,
    pub docker_available: bool,
    pub linux_native: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpLibraryItemDto {
    pub id: String,
    pub name: String,
    pub source: String,
    pub transport: String,
    pub command_or_url: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub enabled: bool,
    pub host_app_path: Option<String>,
    pub allowed_agents: Vec<String>,
    pub last_probe_status: String, // "ok" | "host_app_stopped" | "error"
    pub last_tool_count: usize,
    pub tools: Vec<String>,
    pub summary_hint: String,
    pub docker_env: Option<DockerEnvProbeDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpDiscoverItemDto {
    pub id: String,
    pub name: String,
    pub author: String,
    pub direction: String,
    pub connection_badge: String, // "builtin" | "npx" | "uvx" | "stdio" | "sse" | "docker可选"
    pub dependency_badge: String, // "独立运行" | "需 WSL" | "需本地本体"
    pub description: String,
    pub transport: String,
    pub command_or_url: String,
    pub args: Vec<String>,
    pub download_url: String,
    pub host_hint: String,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpPreflightCheckDto {
    pub id: String,
    pub name: String,
    pub ready: bool,
    pub missing_runtime: Vec<String>,
    pub missing_host_app: bool,
    pub detected_host_path: Option<String>,
    pub download_url: String,
    pub host_hint: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpInstallDiscoverRequest {
    pub id: String,
    #[serde(default)]
    pub host_app_path: Option<String>,
    #[serde(default)]
    pub install_disabled: bool,
    #[serde(default)]
    pub use_docker_variant: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpBusStateDto {
    pub router_enabled: bool,
    pub router_mode: String,
    pub router_http_endpoint: String,
    pub router_stdio_command: String,
    pub wired_agents: Vec<String>,
    pub library: Vec<McpLibraryItemDto>,
    pub discover: Vec<McpDiscoverItemDto>,
    pub call_stats_7d: Vec<McpCallStatsRecord>,
    pub recent_logs: Vec<McpCallLogRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpLibraryProbeResultDto {
    pub id: String,
    pub status: String, // "ok" | "host_app_stopped" | "error"
    pub tool_count: usize,
    pub tools: Vec<String>,
    pub latency_ms: u64,
    pub message: String,
}

struct DiscoverSpec {
    id: &'static str,
    name: &'static str,
    author: &'static str,
    direction: &'static str,
    connection_badge: &'static str,
    dependency_badge: &'static str,
    description: &'static str,
    transport: &'static str,
    command_or_url: &'static str,
    args: &'static [&'static str],
    required_runtime: &'static [&'static str],
    requires_host_app: bool,
    download_url: &'static str,
    host_hint: &'static str,
}

fn curated_12_mcp_specs() -> Vec<DiscoverSpec> {
    vec![
        DiscoverSpec {
            id: "kali-mcp",
            name: "kali-mcp",
            author: "Handler Official",
            direction: "综合渗透",
            connection_badge: "wsl-stdio / builtin",
            dependency_badge: "需 WSL",
            description: "综合渗透工具总线，统一封装 Nmap、HTTP 探针、指纹识别与目录探测（依赖 WSL Kali，无 WSL 可用容器替代）。",
            transport: "builtin_rust",
            command_or_url: "builtin://kali_mcp",
            args: &[],
            required_runtime: &["wsl"],
            requires_host_app: false,
            download_url: "https://learn.microsoft.com/windows/wsl/install",
            host_hint: "WSL2 kali-linux 发行版",
        },
        DiscoverSpec {
            id: "cyberchef-mcp",
            name: "cyberchef-mcp",
            author: "Handler Official",
            direction: "编码与密码",
            connection_badge: "builtin_rust / docker可选",
            dependency_badge: "独立运行",
            description: "默认一键启用 Handler 原生 Rust 版（零 Docker 依赖，毫秒级编码/解码/哈希/JWT 分析）；可选切换 Docker 全量 300+ 操作版。",
            transport: "builtin_rust",
            command_or_url: "builtin://cyberchef",
            args: &[],
            required_runtime: &[],
            requires_host_app: false,
            download_url: "https://github.com/gchq/CyberChef",
            host_hint: "内置 Rust 零依赖引擎",
        },
        DiscoverSpec {
            id: "osint-mcp-server",
            name: "osint-mcp-server",
            author: "OSINT Community",
            direction: "资产与 OSINT",
            connection_badge: "npx / stdio",
            dependency_badge: "独立运行",
            description: "集成 Shodan、VirusTotal、Censys 与被动 DNS 查询，面向外网暴露面测绘与威胁情报聚合。",
            transport: "stdio",
            command_or_url: "npx",
            args: &["-y", "osint-mcp-server"],
            required_runtime: &["npx"],
            requires_host_app: false,
            download_url: "https://nodejs.org/",
            host_hint: "Node.js / npx 运行时",
        },
        DiscoverSpec {
            id: "playwright-mcp",
            name: "playwright-mcp",
            author: "Microsoft / Playwright",
            direction: "Web 动态审计",
            connection_badge: "npx / stdio",
            dependency_badge: "独立运行",
            description: "无头浏览器自动化与 DOM/SPA 动态渲染审计，自动复用本机 Chrome/Edge 或按需拉取浏览器内核。",
            transport: "stdio",
            command_or_url: "npx",
            args: &["-y", "@playwright/mcp@latest"],
            required_runtime: &["npx"],
            requires_host_app: false,
            download_url: "https://github.com/microsoft/playwright-mcp",
            host_hint: "Node.js / npx 运行时",
        },
        DiscoverSpec {
            id: "semgrep-mcp",
            name: "semgrep-mcp",
            author: "Semgrep Inc.",
            direction: "白盒代码审计",
            connection_badge: "uvx / stdio",
            dependency_badge: "独立运行",
            description: "多语言静态代码安全规则扫描（SAST），通过 uvx 独立拉取并连带安装 Semgrep 引擎。",
            transport: "stdio",
            command_or_url: "uvx",
            args: &["semgrep-mcp"],
            required_runtime: &["uvx"],
            requires_host_app: false,
            download_url: "https://github.com/semgrep/mcp",
            host_hint: "uv / uvx 运行时",
        },
        DiscoverSpec {
            id: "trivy-mcp",
            name: "trivy-mcp",
            author: "Aqua Security",
            direction: "容器与供应链",
            connection_badge: "stdio",
            dependency_badge: "独立运行",
            description: "镜像、依赖清单、IaC 与仓库密钥漏洞扫描，采用 Trivy 单二进制本体，免 Docker 即可运行。",
            transport: "stdio",
            command_or_url: "trivy",
            args: &["mcp"],
            required_runtime: &[],
            requires_host_app: true,
            download_url: "https://github.com/aquasecurity/trivy/releases",
            host_hint: "trivy 单二进制可执行文件",
        },
        DiscoverSpec {
            id: "aig-mcp-scan",
            name: "aig-mcp-scan",
            author: "Tencent Zhuque Lab (A.I.G)",
            direction: "AI 与 MCP 安全",
            connection_badge: "uvx / stdio / docker可选",
            dependency_badge: "独立运行",
            description: "参考腾讯朱雀 A.I.G 的 MCP/Skill 意图一致性扫描与 AI 基础设施评估工具，默认免 Docker 走独立 uvx 模式。",
            transport: "stdio",
            command_or_url: "uvx",
            args: &["aig-mcp-scan"],
            required_runtime: &["uvx"],
            requires_host_app: false,
            download_url: "https://github.com/Tencent/AI-Infra-Guard",
            host_hint: "uv / uvx 运行时（完整 Web 平台可选 Docker）",
        },
        DiscoverSpec {
            id: "cloud-audit-mcp",
            name: "cloud-audit-mcp",
            author: "CloudSec Community",
            direction: "云原生与 K8s",
            connection_badge: "npx / stdio",
            dependency_badge: "独立运行",
            description: "覆盖 AWS、Azure、GCP 与 Kubernetes RBAC/网络策略的只读合规与风险审计。",
            transport: "stdio",
            command_or_url: "npx",
            args: &["-y", "cloud-audit-mcp"],
            required_runtime: &["npx"],
            requires_host_app: false,
            download_url: "https://nodejs.org/",
            host_hint: "Node.js / npx 运行时",
        },
        DiscoverSpec {
            id: "rea-mcp",
            name: "rea-mcp",
            author: "REA Team",
            direction: "自动化逆向",
            connection_badge: "node / stdio",
            dependency_badge: "需本地本体",
            description: "自动化二进制逆向与函数反编译分析服务（需指定本机 REA 目录；调用时按角色裁剪工具避免撑爆上下文）。",
            transport: "stdio",
            command_or_url: "node",
            args: &["dist/index.js"],
            required_runtime: &["node"],
            requires_host_app: true,
            download_url: "https://github.com/search?q=rea-mcp",
            host_hint: "本地 REA 安装目录（含 dist/index.js）",
        },
        DiscoverSpec {
            id: "re-mcp",
            name: "re-mcp (IDA Pro / Ghidra)",
            author: "RE-MCP Community",
            direction: "二进制反编译",
            connection_badge: "uvx / stdio",
            dependency_badge: "需本地本体",
            description: "桥接本地 IDA Pro 9+ 或 Ghidra 12+ 反编译引擎，支持交叉引用、符号重命名与伪代码读取。",
            transport: "stdio",
            command_or_url: "uvx",
            args: &["ida-pro-mcp"],
            required_runtime: &["uvx"],
            requires_host_app: true,
            download_url: "https://github.com/NationalSecurityAgency/ghidra/releases",
            host_hint: "本地 IDA Pro 9+ (ida64.exe) 或 Ghidra 12+ (ghidraRun)",
        },
        DiscoverSpec {
            id: "yakit-mcp",
            name: "yakit-mcp",
            author: "Yaklang / Yakit",
            direction: "抓包与 Fuzz",
            connection_badge: "sse",
            dependency_badge: "需本地本体",
            description: "对接本地 Yakit MITM 抓包历史、Web Fuzzer 与 Yak 脚本引擎（默认监听 127.0.0.1:11432/sse）。",
            transport: "sse",
            command_or_url: "http://127.0.0.1:11432/sse",
            args: &[],
            required_runtime: &[],
            requires_host_app: true,
            download_url: "https://github.com/yaklang/yakit/releases",
            host_hint: "本地运行中的 Yakit 客户端（127.0.0.1:11432/sse）",
        },
        DiscoverSpec {
            id: "jadx-mcp",
            name: "jadx-mcp",
            author: "JADX Community",
            direction: "移动 APK 逆向",
            connection_badge: "stdio",
            dependency_badge: "需本地本体",
            description: "直接检索反编译后的 Android APK 类、方法、Manifest 与资源文件，支持一键前往官方开源 Release 下载。",
            transport: "stdio",
            command_or_url: "jadx-mcp",
            args: &[],
            required_runtime: &[],
            requires_host_app: true,
            download_url: "https://github.com/skylot/jadx/releases",
            host_hint: "本地 JADX / jadx-gui 或 jadx-mcp 可执行文件",
        },
    ]
}

fn detect_local_host_app_path(spec_id: &str) -> Option<String> {
    match spec_id {
        "trivy-mcp" => {
            if binary_in_path("trivy") {
                return Some("trivy (PATH)".to_string());
            }
            None
        }
        "yakit-mcp" => {
            let addr: SocketAddr = "127.0.0.1:11432".parse().ok()?;
            if TcpStream::connect_timeout(&addr, Duration::from_millis(350)).is_ok() {
                return Some("http://127.0.0.1:11432/sse".to_string());
            }
            None
        }
        "jadx-mcp" => {
            for bin in ["jadx-mcp", "jadx", "jadx-gui"] {
                if binary_in_path(bin) {
                    return Some(format!("{bin} (PATH)"));
                }
            }
            None
        }
        "re-mcp" => {
            for bin in ["ida64", "ida", "ghidraRun"] {
                if binary_in_path(bin) {
                    return Some(format!("{bin} (PATH)"));
                }
            }
            let win_candidates = [
                r"C:\Program Files\IDA Professional 9.0\ida64.exe",
                r"C:\Program Files\IDA Pro 9.0\ida64.exe",
                r"C:\Program Files\IDA Pro 8.4\ida64.exe",
            ];
            for p in win_candidates {
                if Path::new(p).is_file() {
                    return Some(p.to_string());
                }
            }
            None
        }
        "rea-mcp" => {
            if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
                let cand = PathBuf::from(home).join("rea").join("dist").join("index.js");
                if cand.is_file() {
                    return Some(cand.display().to_string());
                }
            }
            None
        }
        _ => None,
    }
}

fn is_agent_allowed(allowed_agents: &[String], caller_agent: &str) -> bool {
    if allowed_agents.is_empty() || allowed_agents.iter().any(|a| a == "*") {
        return true;
    }
    let norm = caller_agent.trim().to_ascii_lowercase();
    allowed_agents
        .iter()
        .any(|a| a.trim().eq_ignore_ascii_case(&norm))
}

/// Live Gateway `/mcp` delegate wiring `DesktopState`'s builtin & external MCP library
/// to external Agents (`claude`, `codex`, `grok`, `cyberstrike`, `opencode`) with call logging.
pub struct DesktopMcpRouterDelegate {
    state: DesktopState,
}

impl DesktopMcpRouterDelegate {
    pub fn new(state: DesktopState) -> Self {
        Self { state }
    }
}

#[async_trait::async_trait]
impl McpRouterDelegate for DesktopMcpRouterDelegate {
    async fn handle_mcp_jsonrpc(&self, caller_agent: &str, payload: Value) -> Value {
        let req_id = payload.get("id").cloned().unwrap_or(Value::Null);
        let method = payload
            .get("method")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let params = payload.get("params").cloned().unwrap_or_else(|| json!({}));

        match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": {
                        "name": "handler-mcp-router",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            "notifications/initialized" | "ping" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {}
            }),
            "tools/list" => {
                let servers = self.state.load_mcp_v2_servers();
                let mut tools = Vec::new();
                for srv in servers {
                    if !srv.enabled || !is_agent_allowed(&srv.allowed_agents, caller_agent) {
                        continue;
                    }
                    if let Some(builtin) = self.state.resolve_builtin_mcp_server(&srv.id) {
                        for info in builtin.list_tools() {
                            tools.push(json!({
                                "name": format!("{}__{}", srv.id, info.name),
                                "description": format!("[{}] {}", srv.name, info.description),
                                "inputSchema": info.input_schema
                            }));
                        }
                    }
                }
                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": { "tools": tools }
                })
            }
            "tools/call" => {
                let started = Instant::now();
                let raw_name = params
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));

                let (server_id, tool_name) = if let Some((sid, tname)) = raw_name.split_once("__") {
                    (sid.to_string(), tname.to_string())
                } else {
                    ("cve".to_string(), raw_name.to_string())
                };

                let servers = self.state.load_mcp_v2_servers();
                let matched = servers
                    .iter()
                    .find(|s| s.id.eq_ignore_ascii_case(&server_id) || s.name.eq_ignore_ascii_case(&server_id));
                let Some(srv) = matched else {
                    return json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": { "code": -32602, "message": format!("Unknown MCP server `{server_id}`") }
                    });
                };
                if !srv.enabled || !is_agent_allowed(&srv.allowed_agents, caller_agent) {
                    return json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": { "code": -32003, "message": format!("Agent `{caller_agent}` is not authorized to access `{}`", srv.name) }
                    });
                }

                let call_res: Result<String, String> =
                    if let Some(builtin) = self.state.resolve_builtin_mcp_server(&srv.id) {
                        match builtin.call_tool(&tool_name, args).await {
                            Ok(res) => {
                                let txt = res
                                    .content
                                    .into_iter()
                                    .filter_map(|c| c.text)
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                if res.is_error {
                                    Err(txt)
                                } else {
                                    Ok(txt)
                                }
                            }
                            Err(e) => Err(e.to_string()),
                        }
                    } else {
                        Err(format!(
                            "External MCP `{}` requires direct stdio/SSE session probe first.",
                            srv.name
                        ))
                    };

                let elapsed_ms = started.elapsed().as_millis() as i64;
                let (ok, output_text, err_opt) = match call_res {
                    Ok(mut body) => {
                        if body.len() > GLOBAL_MCP_CAPTURE_GUARD_BYTES {
                            body.truncate(GLOBAL_MCP_CAPTURE_GUARD_BYTES);
                            body.push_str("\n...[ARTEX 16KB output guard truncated]");
                        }
                        (true, body, None)
                    }
                    Err(err_msg) => (false, err_msg.clone(), Some(err_msg)),
                };

                if let Ok(store) = GraphStore::open(&self.state.orchestration_db_path()) {
                    let _ = store.record_mcp_call_log(
                        &srv.id,
                        &tool_name,
                        caller_agent,
                        elapsed_ms,
                        ok,
                        err_opt.as_deref(),
                    );
                }

                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {
                        "content": [{ "type": "text", "text": output_text }],
                        "isError": !ok
                    }
                })
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": { "code": -32601, "message": format!("Method `{method}` not supported") }
            }),
        }
    }
}

impl DesktopState {
    fn mcp_router_state_path(&self) -> PathBuf {
        self.handler_home().join("mcp_router_state.json")
    }

    pub fn load_mcp_router_disk_state(&self) -> McpRouterDiskState {
        fs::read_to_string(self.mcp_router_state_path())
            .ok()
            .and_then(|s| serde_json::from_str::<McpRouterDiskState>(&s).ok())
            .unwrap_or_default()
    }

    fn save_mcp_router_disk_state(&self, st: &McpRouterDiskState) -> anyhow::Result<()> {
        let p = self.mcp_router_state_path();
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(p, serde_json::to_string_pretty(st)?)?;
        Ok(())
    }

    pub fn init_mcp_router_on_gateway(&self) {
        let disk = self.load_mcp_router_disk_state();
        self.gateway.set_mcp_router_enabled(disk.enabled);
        let delegate = Arc::new(DesktopMcpRouterDelegate::new(
            self.clone_lightweight_for_swarm(),
        ));
        self.gateway.set_mcp_router_delegate(delegate);
    }

    pub fn resolve_builtin_mcp_server(&self, id: &str) -> Option<Arc<dyn BuiltinMcpServer>> {
        match id.trim().to_ascii_lowercase().as_str() {
            "cve" | "cve-mcp" => Some(Arc::clone(&self.cve_server) as Arc<dyn BuiltinMcpServer>),
            "kb" | "kb-mcp" | "知识库-mcp" => Some(Arc::new(KnowledgeBaseMcpServer::new(Arc::clone(
                &self.kb_engine,
            ))) as Arc<dyn BuiltinMcpServer>),
            "docker" | "docker-mcp" => Some(Arc::new(DockerMcpServer::new(Arc::clone(
                &self.docker_engine,
            ))) as Arc<dyn BuiltinMcpServer>),
            "cyberchef" | "cyberchef-mcp" => {
                Some(Arc::clone(&self.cyberchef_server) as Arc<dyn BuiltinMcpServer>)
            }
            "kali_mcp" | "kali-mcp" => {
                Some(Arc::clone(&self.kali_server) as Arc<dyn BuiltinMcpServer>)
            }
            _ => None,
        }
    }

    pub fn probe_docker_env_capabilities(&self) -> DockerEnvProbeDto {
        let wsl_available = self.probe_wsl_kali_available();
        let kali_available = wsl_available || (!cfg!(windows) && Path::new("/etc/os-release").is_file());
        let (docker_available, docker_ver, _) = self.docker_engine.check_daemon();
        let linux_native = !cfg!(windows);

        let mut parts = Vec::new();
        if wsl_available && cfg!(windows) {
            parts.push("WSL2 已就绪".to_string());
        }
        if kali_available {
            parts.push("Kali 工具链已感知".to_string());
        }
        if docker_available {
            parts.push(format!(
                "Docker Desktop 在线 ({})",
                docker_ver.unwrap_or_else(|| "ready".to_string())
            ));
        } else {
            parts.push("Docker 未启动（自动优雅降级至 WSL/本机终端）".to_string());
        }
        if linux_native {
            parts.push("Linux 原生环境".to_string());
        }

        DockerEnvProbeDto {
            wsl_available,
            kali_available,
            docker_available,
            linux_native,
            summary: parts.join(" · "),
        }
    }

    pub fn load_mcp_v2_servers(&self) -> Vec<McpServerV2Record> {
        let Ok(store) = GraphStore::open(&self.orchestration_db_path()) else {
            return handler_store::default_builtin_mcp_servers_v2();
        };
        let _ = store.seed_default_builtin_mcps();
        let mut list = store
            .list_mcp_servers_v2()
            .unwrap_or_else(|_| handler_store::default_builtin_mcp_servers_v2());

        // Also mirror any user-added handler.toml external MCPs not yet in mcp_servers_v2
        let legacy_mcps = lock_or_recover(&self.config).mcp_servers.clone();
        let existing_ids: HashSet<String> = list
            .iter()
            .flat_map(|s| vec![s.id.to_ascii_lowercase(), s.name.to_ascii_lowercase()])
            .collect();
        for m in legacy_mcps {
            let low = m.name.to_ascii_lowercase();
            if existing_ids.contains(&low)
                || matches!(low.as_str(), "cve" | "kb" | "docker")
            {
                continue;
            }
            let cmd_or_url = m
                .command
                .clone()
                .or(m.url.clone())
                .unwrap_or_else(|| "configured".to_string());
            let rec = McpServerV2Record {
                id: low.clone(),
                name: m.name.clone(),
                source: "custom".to_string(),
                transport: m.transport.clone(),
                command_or_url: cmd_or_url,
                args: m.args.clone(),
                env: m.env.clone().into_iter().collect(),
                enabled: true,
                host_app_path: None,
                allowed_agents: vec!["*".to_string()],
                last_probe_status: Some("ok".to_string()),
                last_tool_count: 0,
                updated_at: Utc::now().timestamp(),
            };
            let _ = store.upsert_mcp_server_v2(&rec);
            list.push(rec);
        }
        list
    }

    pub fn mcp_bus_get_state(&self) -> anyhow::Result<McpBusStateDto> {
        let gw_listen = lock_or_recover(&self.gateway_listen).clone();
        let router_http_endpoint = format!("http://{gw_listen}/mcp");
        let router_stdio_command = format!(
            "handler-cli mcp-proxy --url {router_http_endpoint}"
        );
        let disk = self.load_mcp_router_disk_state();
        let servers = self.load_mcp_v2_servers();
        let docker_env = self.probe_docker_env_capabilities();

        let installed_ids: HashSet<String> = servers
            .iter()
            .flat_map(|s| vec![s.id.to_ascii_lowercase(), s.name.to_ascii_lowercase()])
            .collect();

        let mut library = Vec::with_capacity(servers.len());
        for srv in servers {
            let mut tools = Vec::new();
            let mut probe_status = srv
                .last_probe_status
                .clone()
                .unwrap_or_else(|| "ok".to_string());
            let mut tool_count = srv.last_tool_count.max(0) as usize;
            let mut summary_hint = if srv.args.is_empty() {
                srv.command_or_url.clone()
            } else {
                format!("{} {}", srv.command_or_url, srv.args.join(" "))
            };
            let mut d_env = None;

            if let Some(builtin) = self.resolve_builtin_mcp_server(&srv.id) {
                tools = builtin.list_tools().into_iter().map(|t| t.name).collect();
                tool_count = tools.len();
                probe_status = "ok".to_string();
                match srv.id.as_str() {
                    "cve" => {
                        summary_hint = "Rust 原生漏洞情报（NVD/EPSS/KEV/OSV + 24h SQLite 缓存）".to_string();
                    }
                    "kb" => {
                        summary_hint = "5 文件夹离线知识库 + FTS5 全文检索与 CRUD".to_string();
                    }
                    "docker" => {
                        summary_hint = docker_env.summary.clone();
                        if !docker_env.docker_available {
                            probe_status = "host_app_stopped".to_string();
                        }
                        d_env = Some(docker_env.clone());
                    }
                    "cyberchef-mcp" => {
                        summary_hint = "Handler 原生 Rust CyberChef 引擎（零 Docker 依赖）".to_string();
                    }
                    "kali-mcp" => {
                        summary_hint = "WSL Kali / 本机综合渗透工具总线".to_string();
                    }
                    _ => {}
                }
            }

            library.push(McpLibraryItemDto {
                id: srv.id,
                name: srv.name,
                source: srv.source,
                transport: srv.transport,
                command_or_url: srv.command_or_url,
                args: srv.args,
                env: srv.env,
                enabled: srv.enabled,
                host_app_path: srv.host_app_path,
                allowed_agents: srv.allowed_agents,
                last_probe_status: probe_status,
                last_tool_count: tool_count,
                tools,
                summary_hint,
                docker_env: d_env,
            });
        }

        let discover: Vec<McpDiscoverItemDto> = curated_12_mcp_specs()
            .into_iter()
            .map(|sp| McpDiscoverItemDto {
                id: sp.id.to_string(),
                name: sp.name.to_string(),
                author: sp.author.to_string(),
                direction: sp.direction.to_string(),
                connection_badge: sp.connection_badge.to_string(),
                dependency_badge: sp.dependency_badge.to_string(),
                description: sp.description.to_string(),
                transport: sp.transport.to_string(),
                command_or_url: sp.command_or_url.to_string(),
                args: sp.args.iter().map(|s| (*s).to_string()).collect(),
                download_url: sp.download_url.to_string(),
                host_hint: sp.host_hint.to_string(),
                installed: installed_ids.contains(&sp.id.to_ascii_lowercase()),
            })
            .collect();

        let seven_days_ago = Utc::now().timestamp() - 7 * 86_400;
        let (call_stats_7d, recent_logs) =
            if let Ok(store) = GraphStore::open(&self.orchestration_db_path()) {
                (
                    store.summarize_mcp_call_logs(seven_days_ago).unwrap_or_default(),
                    store.list_mcp_call_logs(seven_days_ago, 50).unwrap_or_default(),
                )
            } else {
                (Vec::new(), Vec::new())
            };

        Ok(McpBusStateDto {
            router_enabled: disk.enabled,
            router_mode: disk.mode,
            router_http_endpoint,
            router_stdio_command,
            wired_agents: disk.wired_agents,
            library,
            discover,
            call_stats_7d,
            recent_logs,
        })
    }

    pub fn mcp_router_toggle(
        &self,
        enabled: bool,
        mode: Option<&str>,
    ) -> anyhow::Result<McpBusStateDto> {
        let mut disk = self.load_mcp_router_disk_state();
        let next_mode = mode
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&disk.mode)
            .to_string();
        disk.enabled = enabled;
        disk.mode = next_mode.clone();

        let gw_listen = lock_or_recover(&self.gateway_listen).clone();
        let mcp_url = format!("http://{gw_listen}/mcp");
        let cli_bin = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join(if cfg!(windows) { "handler-cli.exe" } else { "handler-cli" })))
            .filter(|p| p.is_file())
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "handler-cli".to_string());

        if enabled {
            if next_mode == "global_write" {
                let installed_agent_ids: Vec<String> = self
                    .detect_external_agents()
                    .into_iter()
                    .filter(|a| a.installed)
                    .map(|a| a.id)
                    .collect();
                let wired = crate::agent_wiring::apply_mcp_router_to_external_agents(
                    &installed_agent_ids,
                    &mcp_url,
                    &cli_bin,
                    &self.handler_home(),
                    &self.user_home_dir,
                )?;
                disk.wired_agents = wired;
            } else {
                // Single-process injection mode: restore any prior global takeover cleanly
                let _ = crate::agent_wiring::restore_mcp_router_external_agents(&self.handler_home());
                disk.wired_agents.clear();
            }
        } else {
            let _ = crate::agent_wiring::restore_mcp_router_external_agents(&self.handler_home());
            disk.wired_agents.clear();
        }

        self.save_mcp_router_disk_state(&disk)?;
        self.gateway.set_mcp_router_enabled(enabled);
        self.mcp_bus_get_state()
    }

    pub fn mcp_library_toggle(&self, id: &str, enabled: bool) -> anyhow::Result<McpBusStateDto> {
        let store = GraphStore::open(&self.orchestration_db_path())?;
        let _ = store.seed_default_builtin_mcps();
        store.set_mcp_server_v2_enabled(id, enabled)?;
        if id.eq_ignore_ascii_case("cve") {
            let _ = self.cve_set_settings(super::dto::UpdateCveSettingsRequest {
                enabled,
                nvd_api_key: None,
                github_token: None,
            });
        }
        self.mcp_bus_get_state()
    }

    pub fn mcp_library_set_agents(
        &self,
        id: &str,
        allowed_agents: Vec<String>,
    ) -> anyhow::Result<McpBusStateDto> {
        let store = GraphStore::open(&self.orchestration_db_path())?;
        store.set_mcp_server_v2_allowed_agents(id, &allowed_agents)?;
        self.mcp_bus_get_state()
    }

    pub fn mcp_library_delete(&self, id: &str) -> anyhow::Result<McpBusStateDto> {
        let store = GraphStore::open(&self.orchestration_db_path())?;
        let _ = store.delete_mcp_server_v2(id)?;
        let _ = self.delete_mcp_server(id);
        self.mcp_bus_get_state()
    }

    /// Runs the 1-second pre-flight dependency & local host-app check before adding a Discover MCP.
    pub fn mcp_preflight_discover(&self, id: &str) -> anyhow::Result<McpPreflightCheckDto> {
        let spec = curated_12_mcp_specs()
            .into_iter()
            .find(|s| s.id.eq_ignore_ascii_case(id))
            .ok_or_else(|| anyhow::anyhow!("未找到发现库 MCP `{id}`"))?;

        let mut missing_runtime = Vec::new();
        for rt in spec.required_runtime {
            let ok = if *rt == "wsl" {
                self.probe_wsl_kali_available()
            } else {
                binary_in_path(rt)
            };
            if !ok {
                missing_runtime.push((*rt).to_string());
            }
        }

        let detected_host_path = if spec.requires_host_app {
            detect_local_host_app_path(spec.id)
        } else {
            None
        };
        let missing_host_app = spec.requires_host_app && detected_host_path.is_none();
        let ready = missing_runtime.is_empty() && !missing_host_app;

        let message = if ready {
            format!("前置体检通过：`{}` 所需运行时与本体均已就绪，可直接一键添加到资源库。", spec.name)
        } else if missing_host_app {
            format!(
                "未在本机检测到 `{}` 依赖的本地本体（{}）。你可以：① 手动指定已有本体路径；② 前往官方下载页获取；③ 先以关闭状态加入资源库，装好本体后再点击「探测」亮灯。",
                spec.name, spec.host_hint
            )
        } else {
            format!(
                "缺少前置运行时 `{}`（{}），可先安装运行时或以关闭状态加入资源库。",
                missing_runtime.join(", "),
                spec.host_hint
            )
        };

        Ok(McpPreflightCheckDto {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            ready,
            missing_runtime,
            missing_host_app,
            detected_host_path,
            download_url: spec.download_url.to_string(),
            host_hint: spec.host_hint.to_string(),
            message,
        })
    }

    /// Installs a Discover MCP into `mcp_servers_v2` (and `handler.toml` for external servers)
    /// with ARTEX SSE same-origin validation and graceful handling when the host app is stopped.
    pub async fn mcp_install_discover(
        &self,
        req: McpInstallDiscoverRequest,
    ) -> anyhow::Result<McpBusStateDto> {
        let spec = curated_12_mcp_specs()
            .into_iter()
            .find(|s| s.id.eq_ignore_ascii_case(&req.id))
            .ok_or_else(|| anyhow::anyhow!("未找到发现库 MCP `{}`", req.id))?;

        // ARTEX SSE same-origin check for SSE transport servers
        if spec.transport == "sse" {
            validate_sse_endpoint_origin(spec.command_or_url, spec.command_or_url)
                .map_err(|e| anyhow::anyhow!("ARTEX 安全校验失败: {e}"))?;
        }

        let mut command_or_url = spec.command_or_url.to_string();
        let mut args: Vec<String> = spec.args.iter().map(|s| (*s).to_string()).collect();
        let mut transport = spec.transport.to_string();

        if req.use_docker_variant && spec.id == "cyberchef-mcp" {
            transport = "stdio".to_string();
            command_or_url = "docker".to_string();
            args = vec![
                "run".to_string(),
                "-i".to_string(),
                "--rm".to_string(),
                "ghcr.io/gchq/cyberchef-mcp:latest".to_string(),
            ];
        } else if let Some(ref custom_path) = req.host_app_path {
            let trimmed = custom_path.trim();
            if !trimmed.is_empty() {
                if spec.id == "rea-mcp" {
                    let p = Path::new(trimmed);
                    let entry = if p.is_dir() {
                        p.join("dist").join("index.js")
                    } else {
                        p.to_path_buf()
                    };
                    args = vec![entry.display().to_string()];
                } else if matches!(spec.id, "trivy-mcp" | "jadx-mcp") {
                    command_or_url = trimmed.to_string();
                }
            }
        }

        let enabled = !req.install_disabled;
        let initial_probe = if req.install_disabled {
            "host_app_stopped".to_string()
        } else if transport == "builtin_rust" {
            "ok".to_string()
        } else {
            "ok".to_string()
        };

        let rec = McpServerV2Record {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            source: "discover".to_string(),
            transport: transport.clone(),
            command_or_url: command_or_url.clone(),
            args: args.clone(),
            env: BTreeMap::new(),
            enabled,
            host_app_path: req.host_app_path.clone(),
            allowed_agents: vec!["*".to_string()],
            last_probe_status: Some(initial_probe),
            last_tool_count: 0,
            updated_at: Utc::now().timestamp(),
        };

        let store = GraphStore::open(&self.orchestration_db_path())?;
        store.upsert_mcp_server_v2(&rec)?;

        // Sync external stdio/sse servers to handler.toml so McpHub / agent loop sees them seamlessly
        if transport != "builtin_rust" {
            let cfg_entry = McpServerConfig {
                name: spec.id.to_string(),
                transport: transport.clone(),
                command: if transport == "stdio" {
                    Some(command_or_url.clone())
                } else {
                    None
                },
                args: args.clone(),
                url: if transport != "stdio" {
                    Some(command_or_url.clone())
                } else {
                    None
                },
                env: BTreeMap::new(),
                headers: BTreeMap::new(),
                offline_safe: !matches!(spec.id, "osint-mcp-server" | "cloud-audit-mcp"),
            };
            let _ = self.upsert_mcp_server(cfg_entry);
        }

        // Probe immediately if enabled to populate exact tool count & graceful status
        if enabled {
            let _ = self.mcp_library_probe(spec.id).await;
        }

        self.mcp_bus_get_state()
    }

    pub async fn mcp_library_probe(&self, id: &str) -> anyhow::Result<McpLibraryProbeResultDto> {
        let started = Instant::now();
        let store = GraphStore::open(&self.orchestration_db_path())?;
        let _ = store.seed_default_builtin_mcps();
        let srv = store
            .get_mcp_server_v2(id)?
            .ok_or_else(|| anyhow::anyhow!("未找到资源库 MCP `{id}`"))?;

        if let Some(builtin) = self.resolve_builtin_mcp_server(&srv.id) {
            let tools: Vec<String> = builtin.list_tools().into_iter().map(|t| t.name).collect();
            let status = if srv.id == "docker" && !self.docker_engine.check_daemon().0 {
                "host_app_stopped"
            } else {
                "ok"
            };
            let _ = store.update_mcp_server_v2_probe(&srv.id, status, tools.len() as i64);
            return Ok(McpLibraryProbeResultDto {
                id: srv.id,
                status: status.to_string(),
                tool_count: tools.len(),
                tools,
                latency_ms: started.elapsed().as_millis() as u64,
                message: if status == "ok" {
                    "内置 Rust MCP 握手就绪".to_string()
                } else {
                    "Docker Desktop 未启动（已优雅提示，可在启动后重新探测）".to_string()
                },
            });
        }

        // For SSE servers, first do fast TCP reachability check so stopped host apps show amber `host_app_stopped`
        if srv.transport == "sse" || srv.transport == "streamable_http" {
            if let Ok(parsed) = url::Url::parse(&srv.command_or_url) {
                if let (Some(host), Some(port)) = (parsed.host_str(), parsed.port_or_known_default()) {
                    let target = format!("{host}:{port}");
                    let reachable = tokio::time::timeout(
                        Duration::from_millis(600),
                        tokio::net::TcpStream::connect(&target),
                    )
                    .await
                    .is_ok_and(|r| r.is_ok());
                    if !reachable {
                        let _ = store.update_mcp_server_v2_probe(&srv.id, "host_app_stopped", 0);
                        return Ok(McpLibraryProbeResultDto {
                            id: srv.id,
                            status: "host_app_stopped".to_string(),
                            tool_count: 0,
                            tools: Vec::new(),
                            latency_ms: started.elapsed().as_millis() as u64,
                            message: format!("等待本地本体启动（未检测到 {} 监听）", target),
                        });
                    }
                }
            }
        }

        let cfg = McpServerConfig {
            name: srv.id.clone(),
            transport: srv.transport.clone(),
            command: if srv.transport == "stdio" {
                Some(srv.command_or_url.clone())
            } else {
                None
            },
            args: srv.args.clone(),
            url: if srv.transport != "stdio" {
                Some(srv.command_or_url.clone())
            } else {
                None
            },
            env: srv.env.clone(),
            headers: BTreeMap::new(),
            offline_safe: true,
        };
        let mode = lock_or_recover(&self.config).runtime.mode;
        let wd = self
            .config_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf);

        match McpHub::connect_from_configs(std::slice::from_ref(&cfg), mode, 8, wd.as_deref()).await {
            Ok(hub) => {
                let tools: Vec<String> = hub
                    .list_tools()
                    .into_iter()
                    .map(|t| t.tool_name.clone())
                    .collect();
                let _ = hub.shutdown_all().await;
                let _ = store.update_mcp_server_v2_probe(&srv.id, "ok", tools.len() as i64);
                Ok(McpLibraryProbeResultDto {
                    id: srv.id,
                    status: "ok".to_string(),
                    tool_count: tools.len(),
                    tools,
                    latency_ms: started.elapsed().as_millis() as u64,
                    message: "MCP 实时握手成功".to_string(),
                })
            }
            Err(err) => {
                let err_str = err.to_string();
                let low = err_str.to_ascii_lowercase();
                let is_stopped = low.contains("connection refused")
                    || low.contains("not found")
                    || low.contains("cannot find the file")
                    || low.contains("os error 2");
                let status = if is_stopped {
                    "host_app_stopped"
                } else {
                    "error"
                };
                let _ = store.update_mcp_server_v2_probe(&srv.id, status, 0);
                Ok(McpLibraryProbeResultDto {
                    id: srv.id,
                    status: status.to_string(),
                    tool_count: 0,
                    tools: Vec::new(),
                    latency_ms: started.elapsed().as_millis() as u64,
                    message: if is_stopped {
                        format!("等待本体或运行时就绪（{err_str}）")
                    } else {
                        err_str
                    },
                })
            }
        }
    }
}
