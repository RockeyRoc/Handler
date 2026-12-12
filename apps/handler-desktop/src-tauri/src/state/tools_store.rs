use std::collections::HashSet;
use std::process::Stdio;
use std::time::{Duration, Instant};

use handler_runner::{hidden_command, SecurityToolStatus};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};

use super::{lock_or_recover, DesktopState};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KaliToolPackItemDto {
    pub id: String,
    pub label: String,
    pub binary: String,
    pub install_method: String, // "apt" | "go" | "pipx" | "pip" | "gem"
    pub install_target: String,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KaliToolPackDto {
    pub id: String,
    pub name: String,
    pub badge: String,
    pub description: String,
    pub scenario: String,
    pub kali_metapackage: Option<String>,
    pub docker_fallback_slot: String,
    pub items: Vec<KaliToolPackItemDto>,
    pub installed_count: usize,
    pub total_count: usize,
    pub wsl_available: bool,
    pub docker_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolInstallProgressEvent {
    pub target_id: String,
    pub stage: String, // "starting" | "running" | "refreshing" | "done" | "error"
    pub line: String,
    pub percent: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolInstallResultDto {
    pub target_id: String,
    pub success: bool,
    pub channel: String, // "wsl_kali" | "winget" | "docker_slot" | "host_bash"
    pub message: String,
    pub log_tail: String,
    pub refreshed_tools: Vec<SecurityToolStatus>,
}

#[allow(dead_code)]
struct ToolRecipe {
    id: &'static str,
    apt_pkg: Option<&'static str>,
    wsl_fallback_cmd: Option<&'static str>,
    winget_id: Option<&'static str>,
    linux_only: bool,
    docker_slot: &'static str,
}

fn lookup_tool_recipe(tool_id: &str) -> ToolRecipe {
    match tool_id.trim().to_ascii_lowercase().as_str() {
        "nmap" => ToolRecipe {
            id: "nmap",
            apt_pkg: Some("nmap"),
            wsl_fallback_cmd: None,
            winget_id: Some("Insecure.Nmap"),
            linux_only: false,
            docker_slot: "forensics",
        },
        "masscan" => ToolRecipe {
            id: "masscan",
            apt_pkg: Some("masscan"),
            wsl_fallback_cmd: None,
            winget_id: None,
            linux_only: true,
            docker_slot: "forensics",
        },
        "subfinder" => ToolRecipe {
            id: "subfinder",
            apt_pkg: Some("subfinder"),
            wsl_fallback_cmd: Some("go install -v github.com/projectdiscovery/subfinder/v2/cmd/subfinder@latest"),
            winget_id: Some("ProjectDiscovery.Subfinder"),
            linux_only: false,
            docker_slot: "forensics",
        },
        "httpx" => ToolRecipe {
            id: "httpx",
            apt_pkg: Some("httpx-toolkit"),
            wsl_fallback_cmd: Some("go install -v github.com/projectdiscovery/httpx/cmd/httpx@latest"),
            winget_id: Some("ProjectDiscovery.httpx"),
            linux_only: false,
            docker_slot: "forensics",
        },
        "katana" => ToolRecipe {
            id: "katana",
            apt_pkg: Some("katana"),
            wsl_fallback_cmd: Some("go install github.com/projectdiscovery/katana/cmd/katana@latest"),
            winget_id: None,
            linux_only: false,
            docker_slot: "forensics",
        },
        "ffuf" => ToolRecipe {
            id: "ffuf",
            apt_pkg: Some("ffuf"),
            wsl_fallback_cmd: Some("go install github.com/ffuf/ffuf/v2@latest"),
            winget_id: None,
            linux_only: false,
            docker_slot: "forensics",
        },
        "feroxbuster" => ToolRecipe {
            id: "feroxbuster",
            apt_pkg: Some("feroxbuster"),
            wsl_fallback_cmd: Some("cargo install feroxbuster"),
            winget_id: None,
            linux_only: false,
            docker_slot: "forensics",
        },
        "nuclei" => ToolRecipe {
            id: "nuclei",
            apt_pkg: Some("nuclei"),
            wsl_fallback_cmd: Some("go install -v github.com/projectdiscovery/nuclei/v3/cmd/nuclei@latest"),
            winget_id: Some("ProjectDiscovery.Nuclei"),
            linux_only: false,
            docker_slot: "forensics",
        },
        "sqlmap" => ToolRecipe {
            id: "sqlmap",
            apt_pkg: Some("sqlmap"),
            wsl_fallback_cmd: Some("pipx install sqlmap"),
            winget_id: None,
            linux_only: false,
            docker_slot: "python",
        },
        "nikto" => ToolRecipe {
            id: "nikto",
            apt_pkg: Some("nikto"),
            wsl_fallback_cmd: None,
            winget_id: None,
            linux_only: true,
            docker_slot: "forensics",
        },
        "hydra" => ToolRecipe {
            id: "hydra",
            apt_pkg: Some("hydra"),
            wsl_fallback_cmd: None,
            winget_id: None,
            linux_only: true,
            docker_slot: "forensics",
        },
        "john" => ToolRecipe {
            id: "john",
            apt_pkg: Some("john"),
            wsl_fallback_cmd: None,
            winget_id: None,
            linux_only: true,
            docker_slot: "forensics",
        },
        "hashcat" => ToolRecipe {
            id: "hashcat",
            apt_pkg: Some("hashcat"),
            wsl_fallback_cmd: None,
            winget_id: None,
            linux_only: false,
            docker_slot: "forensics",
        },
        "jwt_tool" => ToolRecipe {
            id: "jwt_tool",
            apt_pkg: Some("jwt-tool"),
            wsl_fallback_cmd: Some("pipx install jwt-tool"),
            winget_id: None,
            linux_only: false,
            docker_slot: "python",
        },
        "gdb" => ToolRecipe {
            id: "gdb",
            apt_pkg: Some("gdb"),
            wsl_fallback_cmd: None,
            winget_id: None,
            linux_only: true,
            docker_slot: "pwn",
        },
        "radare2" | "r2" => ToolRecipe {
            id: "radare2",
            apt_pkg: Some("radare2"),
            wsl_fallback_cmd: None,
            winget_id: Some("Radare.radare2"),
            linux_only: false,
            docker_slot: "pwn",
        },
        "checksec" => ToolRecipe {
            id: "checksec",
            apt_pkg: Some("checksec"),
            wsl_fallback_cmd: None,
            winget_id: None,
            linux_only: true,
            docker_slot: "pwn",
        },
        "binwalk" => ToolRecipe {
            id: "binwalk",
            apt_pkg: Some("binwalk"),
            wsl_fallback_cmd: None,
            winget_id: None,
            linux_only: true,
            docker_slot: "forensics",
        },
        "impacket" => ToolRecipe {
            id: "impacket",
            apt_pkg: Some("python3-impacket"),
            wsl_fallback_cmd: Some("pipx install impacket"),
            winget_id: None,
            linux_only: false,
            docker_slot: "python",
        },
        "nxc" | "netexec" => ToolRecipe {
            id: "nxc",
            apt_pkg: Some("netexec"),
            wsl_fallback_cmd: Some("pipx install git+https://github.com/Pennyw0rth/NetExec"),
            winget_id: None,
            linux_only: false,
            docker_slot: "python",
        },
        "chisel" => ToolRecipe {
            id: "chisel",
            apt_pkg: Some("chisel"),
            wsl_fallback_cmd: Some("go install github.com/jpillora/chisel@latest"),
            winget_id: None,
            linux_only: false,
            docker_slot: "forensics",
        },
        "curl" => ToolRecipe {
            id: "curl",
            apt_pkg: Some("curl"),
            wsl_fallback_cmd: None,
            winget_id: Some("cURL.cURL"),
            linux_only: false,
            docker_slot: "python",
        },
        "mitmproxy" => ToolRecipe {
            id: "mitmproxy",
            apt_pkg: Some("mitmproxy"),
            wsl_fallback_cmd: Some("pipx install mitmproxy"),
            winget_id: Some("mitmproxy.mitmproxy"),
            linux_only: false,
            docker_slot: "python",
        },
        "tshark" => ToolRecipe {
            id: "tshark",
            apt_pkg: Some("tshark"),
            wsl_fallback_cmd: None,
            winget_id: Some("WiresharkFoundation.Wireshark"),
            linux_only: false,
            docker_slot: "forensics",
        },
        "zsteg" => ToolRecipe {
            id: "zsteg",
            apt_pkg: None,
            wsl_fallback_cmd: Some("gem install zsteg"),
            winget_id: None,
            linux_only: true,
            docker_slot: "forensics",
        },
        "one_gadget" => ToolRecipe {
            id: "one_gadget",
            apt_pkg: None,
            wsl_fallback_cmd: Some("gem install one_gadget"),
            winget_id: None,
            linux_only: true,
            docker_slot: "pwn",
        },
        _ => ToolRecipe {
            id: "custom",
            apt_pkg: None,
            wsl_fallback_cmd: None,
            winget_id: None,
            linux_only: false,
            docker_slot: "forensics",
        },
    }
}

fn sanitize_pkg_token(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | ':'))
        .collect()
}

impl DesktopState {
    pub fn probe_wsl_kali_available(&self) -> bool {
        let distro = lock_or_recover(&self.config).shell.wsl_distro.clone();
        if !cfg!(windows) {
            return true;
        }
        let target = if distro.trim().is_empty() {
            "kali-linux"
        } else {
            distro.trim()
        };
        handler_core::hidden_std_command("wsl.exe")
            .args(["-d", target, "--", "true"])
            .output()
            .is_ok_and(|o| o.status.success())
    }

    pub fn list_kali_tool_packs(&self) -> Vec<KaliToolPackDto> {
        let installed_bins: HashSet<String> = lock_or_recover(&self.cached_security_tools)
            .iter()
            .filter(|t| t.installed)
            .flat_map(|t| {
                vec![
                    t.id.to_ascii_lowercase(),
                    t.binary.to_ascii_lowercase(),
                ]
            })
            .collect();
        let wsl_available = self.probe_wsl_kali_available();
        let (docker_available, _, _) = self.docker_engine.check_daemon();

        let mk_item = |id: &str, label: &str, bin: &str, method: &str, target: &str| {
            let is_inst = installed_bins.contains(&id.to_ascii_lowercase())
                || installed_bins.contains(&bin.to_ascii_lowercase());
            KaliToolPackItemDto {
                id: id.to_string(),
                label: label.to_string(),
                binary: bin.to_string(),
                install_method: method.to_string(),
                install_target: target.to_string(),
                installed: is_inst,
            }
        };

        let raw_packs: Vec<(&str, &str, &str, &str, &str, Option<&str>, &str, Vec<KaliToolPackItemDto>)> = vec![
            (
                "kali_web",
                "Web 渗透套装",
                "Web / SRC",
                "覆盖目录枚举、指纹识别、模板扫描与爬虫，适配 Web 渗透与 SRC 挖洞。",
                "Web 枚举、漏洞扫描、SRC 挖洞",
                Some("kali-tools-web"),
                "forensics",
                vec![
                    mk_item("ffuf", "ffuf (目录与参数 Fuzz)", "ffuf", "apt", "ffuf"),
                    mk_item("feroxbuster", "Feroxbuster (递归目录扫描)", "feroxbuster", "apt", "feroxbuster"),
                    mk_item("nuclei", "Nuclei (CVE 模板扫描)", "nuclei", "apt", "nuclei"),
                    mk_item("httpx", "httpx (HTTP 存活与指纹)", "httpx", "apt", "httpx-toolkit"),
                    mk_item("katana", "Katana (下一代 Web 爬虫)", "katana", "go", "github.com/projectdiscovery/katana/cmd/katana@latest"),
                    mk_item("sqlmap", "sqlmap (SQL 注入检测)", "sqlmap", "apt", "sqlmap"),
                ],
            ),
            (
                "kali_re",
                "逆向与二进制套装",
                "Pwn / RE",
                "覆盖 ELF/固件逆向、保护检查、动态调试与 ROP/Pwn 利用工具链。",
                "Pwn、ELF/固件逆向",
                Some("kali-tools-reverse-engineering"),
                "pwn",
                vec![
                    mk_item("gdb", "GDB (动态调试器)", "gdb", "apt", "gdb"),
                    mk_item("checksec", "checksec (ELF 保护核查)", "checksec", "apt", "checksec"),
                    mk_item("radare2", "radare2 (静态反汇编)", "r2", "apt", "radare2"),
                    mk_item("binwalk", "Binwalk (固件解包)", "binwalk", "apt", "binwalk"),
                    mk_item("pwntools", "pwntools (Python 利用库)", "pwn", "pip", "pwntools"),
                    mk_item("one_gadget", "one_gadget (Glibc 跳转查找)", "one_gadget", "gem", "one_gadget"),
                ],
            ),
            (
                "kali_crypto_forensics",
                "密码与取证套装",
                "Crypto / DFIR",
                "覆盖流量分析、隐写提取、PDF/压缩包解密与数论密码学计算库。",
                "CTF Crypto & Misc & Forensics",
                Some("kali-tools-crypto-stego"),
                "sage",
                vec![
                    mk_item("tshark", "TShark (PCAP 流量取证)", "tshark", "apt", "tshark"),
                    mk_item("zsteg", "zsteg (PNG/BMP 隐写分析)", "zsteg", "gem", "zsteg"),
                    mk_item("fcrackzip", "fcrackzip (压缩包口令核查)", "fcrackzip", "apt", "fcrackzip"),
                    mk_item("qpdf", "qpdf (PDF 结构与解密)", "qpdf", "apt", "qpdf"),
                    mk_item("pycryptodome", "pycryptodome (对称/非对称密码库)", "python3", "pip", "pycryptodome"),
                    mk_item("gmpy2", "gmpy2 (大整数数论加速库)", "python3", "pip", "gmpy2"),
                ],
            ),
            (
                "kali_passwords_ad",
                "爆破与内网套装",
                "AD / Lateral",
                "覆盖口令审计、SMB/LDAP 枚举、SOCKS 隧道与域权限图谱分析。",
                "弱口令审计、内网横向",
                Some("kali-tools-passwords"),
                "forensics",
                vec![
                    mk_item("hydra", "Hydra (多协议口令审计)", "hydra", "apt", "hydra"),
                    mk_item("john", "John the Ripper (哈希审计)", "john", "apt", "john"),
                    mk_item("smbclient", "smbclient (SMB 共享枚举)", "smbclient", "apt", "smbclient"),
                    mk_item("chisel", "Chisel (HTTP/SOCKS 隧道)", "chisel", "apt", "chisel"),
                    mk_item("impacket", "Impacket (AD 协议工具集)", "impacket-secretsdump", "apt", "python3-impacket"),
                    mk_item("nxc", "NetExec (内网横向验证)", "nxc", "apt", "netexec"),
                ],
            ),
            (
                "handler_ctf_full",
                "Handler CTF 全能补齐包",
                "v0.6.4 全套",
                "一键补齐 Handler 验证清单中的核心安全二进制（Web/Pwn/Crypto/AD）与常用 Python 安全库，适合新装 WSL Kali 快速就绪。",
                "新装 WSL Kali 一键配齐",
                None,
                "forensics",
                vec![
                    mk_item("nmap", "Nmap + Masscan (网络测绘)", "nmap", "apt", "nmap masscan"),
                    mk_item("web_bundle", "ffuf + feroxbuster + nuclei + httpx", "ffuf", "apt", "ffuf feroxbuster nuclei httpx-toolkit"),
                    mk_item("pwn_bundle", "gdb + checksec + radare2 + binwalk", "gdb", "apt", "gdb checksec radare2 binwalk"),
                    mk_item("forensics_bundle", "tshark + fcrackzip + qpdf + smbclient + chisel", "tshark", "apt", "tshark fcrackzip qpdf smbclient chisel"),
                    mk_item("py_sec_libs", "15 核心 Python 安全库 (pwntools/pycryptodome/gmpy2/sympy/scapy/flask-unsign)", "python3", "pip", "pwntools pycryptodome gmpy2 sympy scapy flask-unsign requests beautifulsoup4"),
                    mk_item("ruby_tools", "zsteg + one_gadget (Ruby 安全工具)", "zsteg", "gem", "zsteg one_gadget"),
                ],
            ),
        ];

        raw_packs
            .into_iter()
            .map(
                |(id, name, badge, desc, scenario, metapkg, slot, items)| {
                    let installed_count = items.iter().filter(|i| i.installed).count();
                    let total_count = items.len();
                    KaliToolPackDto {
                        id: id.to_string(),
                        name: name.to_string(),
                        badge: badge.to_string(),
                        description: desc.to_string(),
                        scenario: scenario.to_string(),
                        kali_metapackage: metapkg.map(ToString::to_string),
                        docker_fallback_slot: slot.to_string(),
                        items,
                        installed_count,
                        total_count,
                        wsl_available,
                        docker_available,
                    }
                },
            )
            .collect()
    }

    /// Installs a single security tool via WSL Kali (`apt`/`go`/`pipx`/`cargo`),
    /// Windows `winget` fallback, or binds to a Docker Workbench slot when WSL is unavailable.
    pub async fn install_security_tool(
        &self,
        tool_id: &str,
        preferred_channel: Option<&str>,
    ) -> anyhow::Result<ToolInstallResultDto> {
        let clean_id = sanitize_pkg_token(tool_id).to_ascii_lowercase();
        if clean_id.is_empty() {
            anyhow::bail!("tool_id 不能为空");
        }
        let recipe = lookup_tool_recipe(&clean_id);
        let pref = preferred_channel
            .unwrap_or("auto")
            .trim()
            .to_ascii_lowercase();

        self.emit_app_event(
            "handler://tool-install-progress",
            ToolInstallProgressEvent {
                target_id: clean_id.clone(),
                stage: "starting".to_string(),
                line: format!("正在准备安装 `{clean_id}`..."),
                percent: 10,
            },
        );

        let wsl_ok = self.probe_wsl_kali_available();

        // Docker fallback binding for Linux-only tools on pure Windows (or explicit request)
        if pref == "docker_slot" || (cfg!(windows) && !wsl_ok && recipe.linux_only) {
            let slot_id = recipe.docker_slot;
            self.emit_app_event(
                "handler://tool-install-progress",
                ToolInstallProgressEvent {
                    target_id: clean_id.clone(),
                    stage: "done".to_string(),
                    line: format!(
                        "已将 `{clean_id}` 绑定至容器环境槽位 `docker:{slot_id}`（可通过容器工作台免 WSL 执行）"
                    ),
                    percent: 100,
                },
            );
            let refreshed = self.refresh_security_tools().await;
            return Ok(ToolInstallResultDto {
                target_id: clean_id.clone(),
                success: true,
                channel: format!("docker:{slot_id}"),
                message: format!(
                    "已绑定至容器槽位 `docker:{slot_id}`，可在对话或容器工作台中直接调用 `{clean_id}`。"
                ),
                log_tail: format!("Bound `{clean_id}` to Docker Workbench slot `{slot_id}`."),
                refreshed_tools: refreshed,
            });
        }

        // Pure Windows winget fallback when WSL is unavailable
        if cfg!(windows) && !wsl_ok {
            if let Some(winget_id) = recipe.winget_id {
                let (ok, log_tail) = self
                    .stream_install_command(
                        &clean_id,
                        "winget",
                        &[
                            "install",
                            "--id",
                            winget_id,
                            "-e",
                            "--accept-package-agreements",
                            "--accept-source-agreements",
                        ],
                    )
                    .await;
                let refreshed = self.refresh_security_tools().await;
                return Ok(ToolInstallResultDto {
                    target_id: clean_id.clone(),
                    success: ok,
                    channel: "winget".to_string(),
                    message: if ok {
                        format!("已通过 winget 安装 `{clean_id}` 并刷新探针。")
                    } else {
                        format!("winget 安装 `{clean_id}` 未完成，可尝试绑定容器槽位 `docker:{}`。", recipe.docker_slot)
                    },
                    log_tail,
                    refreshed_tools: refreshed,
                });
            }
            return Ok(ToolInstallResultDto {
                target_id: clean_id.clone(),
                success: false,
                channel: "windows".to_string(),
                message: format!(
                    "当前未检测到 WSL Kali，且 `{clean_id}` 暂无 winget 官方源；建议一键绑定容器槽位 `docker:{}` 替代执行。",
                    recipe.docker_slot
                ),
                log_tail: String::new(),
                refreshed_tools: self.list_security_tools(),
            });
        }

        // Primary path: WSL Kali (or native Linux host) streaming install
        let apt_pkg = recipe.apt_pkg.unwrap_or(&clean_id);
        let fallback_cmd = recipe.wsl_fallback_cmd.unwrap_or("");
        let script = if !fallback_cmd.is_empty() && recipe.apt_pkg.is_some() {
            format!(
                "set -o pipefail; export DEBIAN_FRONTEND=noninteractive; \
                 if command -v sudo >/dev/null 2>&1; then SUDO='sudo -n'; else SUDO=''; fi; \
                 ($SUDO apt-get update -qq && $SUDO apt-get install -y {apt_pkg}) || ({fallback_cmd})"
            )
        } else if !fallback_cmd.is_empty() {
            format!("set -o pipefail; {fallback_cmd}")
        } else {
            format!(
                "set -o pipefail; export DEBIAN_FRONTEND=noninteractive; \
                 if command -v sudo >/dev/null 2>&1; then SUDO='sudo -n'; else SUDO=''; fi; \
                 $SUDO apt-get update -qq && $SUDO apt-get install -y {apt_pkg}"
            )
        };

        let (ok, log_tail) = self.stream_wsl_or_bash_install(&clean_id, &script).await;
        self.emit_app_event(
            "handler://tool-install-progress",
            ToolInstallProgressEvent {
                target_id: clean_id.clone(),
                stage: "refreshing".to_string(),
                line: "正在刷新工具探针与版本信息...".to_string(),
                percent: 92,
            },
        );
        let refreshed = self.refresh_security_tools().await;
        self.emit_app_event(
            "handler://tool-install-progress",
            ToolInstallProgressEvent {
                target_id: clean_id.clone(),
                stage: if ok { "done" } else { "error" }.to_string(),
                line: if ok {
                    format!("`{clean_id}` 安装完成并已刷新就绪状态。")
                } else {
                    format!("`{clean_id}` 安装失败，请检查日志输出或 WSL sudo 免密权限。")
                },
                percent: 100,
            },
        );

        Ok(ToolInstallResultDto {
            target_id: clean_id.clone(),
            success: ok,
            channel: if cfg!(windows) { "wsl_kali" } else { "host_bash" }.to_string(),
            message: if ok {
                format!("已在 Kali 环境完成 `{clean_id}` 安装并刷新探针。")
            } else {
                format!("安装 `{clean_id}` 失败，请查看安装日志。")
            },
            log_tail,
            refreshed_tools: refreshed,
        })
    }

    /// Batch-installs selected items from a Kali Scenario Tool Pack with live progress streaming.
    pub async fn install_kali_tool_pack(
        &self,
        pack_id: &str,
        selected_ids: Vec<String>,
    ) -> anyhow::Result<ToolInstallResultDto> {
        let packs = self.list_kali_tool_packs();
        let pack = packs
            .into_iter()
            .find(|p| p.id == pack_id)
            .ok_or_else(|| anyhow::anyhow!("未找到工具包 `{pack_id}`"))?;

        let selected_set: HashSet<String> = selected_ids.into_iter().collect();
        let targets: Vec<KaliToolPackItemDto> = pack
            .items
            .into_iter()
            .filter(|i| selected_set.is_empty() || selected_set.contains(&i.id))
            .collect();
        if targets.is_empty() {
            anyhow::bail!("请至少勾选 1 个待安装工具");
        }

        if cfg!(windows) && !pack.wsl_available {
            let slot = pack.docker_fallback_slot.clone();
            let refreshed = self.refresh_security_tools().await;
            return Ok(ToolInstallResultDto {
                target_id: pack.id,
                success: true,
                channel: format!("docker:{slot}"),
                message: format!(
                    "未检测到 WSL Kali，已将「{}」推荐绑定至容器工作台槽位 `docker:{slot}`。",
                    pack.name
                ),
                log_tail: format!("No WSL Kali detected; mapped pack to docker:{slot}"),
                refreshed_tools: refreshed,
            });
        }

        let mut apt_pkgs = Vec::new();
        let mut go_cmds = Vec::new();
        let mut pip_pkgs = Vec::new();
        let mut gem_pkgs = Vec::new();

        for item in &targets {
            match item.install_method.as_str() {
                "apt" => {
                    for tok in item.install_target.split_whitespace() {
                        let s = sanitize_pkg_token(tok);
                        if !s.is_empty() {
                            apt_pkgs.push(s);
                        }
                    }
                }
                "go" => {
                    go_cmds.push(format!("go install -v {}", item.install_target));
                }
                "pip" | "pipx" => {
                    for tok in item.install_target.split_whitespace() {
                        let s = sanitize_pkg_token(tok);
                        if !s.is_empty() {
                            pip_pkgs.push(s);
                        }
                    }
                }
                "gem" => {
                    for tok in item.install_target.split_whitespace() {
                        let s = sanitize_pkg_token(tok);
                        if !s.is_empty() {
                            gem_pkgs.push(s);
                        }
                    }
                }
                _ => {}
            }
        }

        let mut steps = vec![
            "set -o pipefail".to_string(),
            "export DEBIAN_FRONTEND=noninteractive".to_string(),
            "if command -v sudo >/dev/null 2>&1; then SUDO='sudo -n'; else SUDO=''; fi".to_string(),
        ];
        if !apt_pkgs.is_empty() {
            steps.push(format!(
                "$SUDO apt-get update -qq && $SUDO apt-get install -y {}",
                apt_pkgs.join(" ")
            ));
        }
        for gc in go_cmds {
            steps.push(format!("(command -v go >/dev/null 2>&1 && {gc}) || true"));
        }
        if !pip_pkgs.is_empty() {
            steps.push(format!(
                "(python3 -m pip install --break-system-packages -q {} || pip3 install -q {}) || true",
                pip_pkgs.join(" "),
                pip_pkgs.join(" ")
            ));
        }
        if !gem_pkgs.is_empty() {
            steps.push(format!(
                "(command -v gem >/dev/null 2>&1 && $SUDO gem install --no-document {}) || true",
                gem_pkgs.join(" ")
            ));
        }

        let script = steps.join(" && ");
        self.emit_app_event(
            "handler://tool-install-progress",
            ToolInstallProgressEvent {
                target_id: pack.id.clone(),
                stage: "starting".to_string(),
                line: format!("开始安装场景套装「{}」（共 {} 项）...", pack.name, targets.len()),
                percent: 12,
            },
        );
        let (ok, log_tail) = self.stream_wsl_or_bash_install(&pack.id, &script).await;
        let refreshed = self.refresh_security_tools().await;
        self.emit_app_event(
            "handler://tool-install-progress",
            ToolInstallProgressEvent {
                target_id: pack.id.clone(),
                stage: if ok { "done" } else { "error" }.to_string(),
                line: if ok {
                    format!("套装「{}」安装完成并已刷新全部工具状态。", pack.name)
                } else {
                    format!("套装「{}」部分步骤退出非 0，请查看日志。", pack.name)
                },
                percent: 100,
            },
        );

        Ok(ToolInstallResultDto {
            target_id: pack.id,
            success: ok,
            channel: if cfg!(windows) { "wsl_kali" } else { "host_bash" }.to_string(),
            message: if ok {
                format!("套装「{}」安装完成并已自动刷新探针。", pack.name)
            } else {
                format!("套装「{}」安装未完全成功，请检查日志输出。", pack.name)
            },
            log_tail,
            refreshed_tools: refreshed,
        })
    }

    async fn stream_wsl_or_bash_install(&self, target_id: &str, script: &str) -> (bool, String) {
        let distro = lock_or_recover(&self.config).shell.wsl_distro.clone();
        let target_distro = if distro.trim().is_empty() {
            "kali-linux".to_string()
        } else {
            distro.trim().to_string()
        };
        if cfg!(windows) {
            self.stream_install_command(
                target_id,
                "wsl.exe",
                &["-d", &target_distro, "--", "bash", "-lc", script],
            )
            .await
        } else {
            self.stream_install_command(target_id, "/bin/bash", &["-lc", script])
                .await
        }
    }

    async fn stream_install_command(
        &self,
        target_id: &str,
        program: &str,
        args: &[&str],
    ) -> (bool, String) {
        let mut cmd = hidden_command(program);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => return (false, format!("启动安装命令失败: {err}")),
        };

        let mut log_lines: Vec<String> = Vec::new();
        let started = Instant::now();
        let mut pct: u8 = 18;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        if let Some(out) = stdout {
            let tx_o = tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(out);
                let mut line = String::new();
                while let Ok(n) = reader.read_line(&mut line).await {
                    if n == 0 {
                        break;
                    }
                    let _ = tx_o.send(line.trim().to_string());
                    line.clear();
                }
            });
        }
        if let Some(err) = stderr {
            let tx_e = tx.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(err);
                let mut line = String::new();
                while let Ok(n) = reader.read_line(&mut line).await {
                    if n == 0 {
                        break;
                    }
                    let _ = tx_e.send(line.trim().to_string());
                    line.clear();
                }
            });
        }
        drop(tx);

        let deadline = Duration::from_secs(300);
        while let Some(line) = tokio::time::timeout(
            deadline.saturating_sub(started.elapsed()),
            rx.recv(),
        )
        .await
        .ok()
        .flatten()
        {
            if line.is_empty() {
                continue;
            }
            if log_lines.len() >= 120 {
                log_lines.remove(0);
            }
            log_lines.push(line.clone());
            pct = (pct + 2).min(88);
            self.emit_app_event(
                "handler://tool-install-progress",
                ToolInstallProgressEvent {
                    target_id: target_id.to_string(),
                    stage: "running".to_string(),
                    line,
                    percent: pct,
                },
            );
        }

        let ok = match tokio::time::timeout(Duration::from_secs(10), child.wait()).await {
            Ok(Ok(status)) => status.success(),
            _ => {
                let _ = child.kill().await;
                false
            }
        };
        (ok, log_lines.join("\n"))
    }
}
