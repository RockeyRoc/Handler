use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use handler_core::ShellConfig;
use serde::{Deserialize, Serialize};

use crate::error::RunnerResult;
use crate::process::hidden_command;

/// Seven security tool domains defined in Handler v0.4 (`design_v0_4.md` §6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCategory {
    ReconAsset,
    WebEnum,
    VulnScan,
    AuthCrypto,
    PwnBinary,
    LateralAd,
    TrafficAux,
}

impl ToolCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ReconAsset => "recon_asset",
            Self::WebEnum => "web_enum",
            Self::VulnScan => "vuln_scan",
            Self::AuthCrypto => "auth_crypto",
            Self::PwnBinary => "pwn_binary",
            Self::LateralAd => "lateral_ad",
            Self::TrafficAux => "traffic_aux",
        }
    }

    pub fn label_zh(&self) -> &'static str {
        match self {
            Self::ReconAsset => "资产测绘",
            Self::WebEnum => "Web 枚举",
            Self::VulnScan => "漏洞扫描",
            Self::AuthCrypto => "密码认证",
            Self::PwnBinary => "二进制与 Pwn",
            Self::LateralAd => "内网横向",
            Self::TrafficAux => "流量辅助",
        }
    }

    pub fn all() -> [Self; 7] {
        [
            Self::ReconAsset,
            Self::WebEnum,
            Self::VulnScan,
            Self::AuthCrypto,
            Self::PwnBinary,
            Self::LateralAd,
            Self::TrafficAux,
        ]
    }
}

/// Static specification for a built-in or user-registered penetration tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityToolSpec {
    pub id: String,
    pub name: String,
    pub binary: String,
    pub category: ToolCategory,
    pub safe_args_template: String,
    pub description: String,
    #[serde(default)]
    pub version_flag: Option<String>,
    #[serde(default)]
    pub is_custom: bool,
}

/// Live probed status of a security tool in WSL2 Kali or Host environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityToolStatus {
    pub id: String,
    pub name: String,
    pub binary: String,
    pub category: ToolCategory,
    pub category_label: String,
    pub installed: bool,
    pub version: Option<String>,
    pub location: Option<String>,
    pub exec_env: String,
    pub safe_args_template: String,
    pub description: String,
    pub is_custom: bool,
}

/// Registry of real penetration testing binaries across 7 security categories.
pub struct ToolRegistry;

impl ToolRegistry {
    /// Returns the comprehensive v0.6.9 built-in Kali + RE/Pwn + Handler Arsenal tool catalog
    /// spanning all 7 penetration domains (`http_diff.py` intentionally removed).
    pub fn builtin_catalog() -> Vec<SecurityToolSpec> {
        let rows: Vec<(&str, &str, &str, ToolCategory, &str, &str, Option<&str>)> = vec![
            // ---- 1. 资产测绘 (ReconAsset) ----
            ("tscanplus", "TscanPlus (无影)", "TscanPlus_Win_Amd64.exe", ToolCategory::ReconAsset, "TscanPlus_Win_Amd64.exe -m url,poc,dir,js -u {target} -proxy http://127.0.0.1:6521", "无影综合安全测绘与漏扫套件（51873+ 指纹、8800+ POC、多代理池请求、空间测绘、AK 验证与 MCP 原生联动）", None),
            ("handler_cli", "Handler CLI", "handler-cli", ToolCategory::ReconAsset, "handler-cli run --workspace {workspace} --target {target} --goal \"{goal}\"", "Handler 原生终端引擎（与桌面端共享配置、SQLite 图谱与会话）", Some("--version")),
            ("nmap", "Nmap", "nmap", ToolCategory::ReconAsset, "nmap -sV -Pn -T4 {target}", "网络端口与服务指纹探测", Some("--version")),
            ("masscan", "Masscan", "masscan", ToolCategory::ReconAsset, "masscan -p1-65535 --rate=1000 {target}", "高速异步全端口扫描", Some("--version")),
            ("naabu", "Naabu", "naabu", ToolCategory::ReconAsset, "naabu -host {target} -silent", "ProjectDiscovery 高速 SYN/CONNECT 端口发现", Some("-version")),
            ("rustscan", "RustScan", "rustscan", ToolCategory::ReconAsset, "rustscan -a {target} --ulimit 5000", "极速 Rust 端口扫描并联动 Nmap", Some("--version")),
            ("subfinder", "Subfinder", "subfinder", ToolCategory::ReconAsset, "subfinder -d {target} -silent", "被动子域名枚举", Some("-version")),
            ("amass", "Amass", "amass", ToolCategory::ReconAsset, "amass enum -passive -d {target}", "OWASP 资产测绘与子域名深度发现", Some("-version")),
            ("dnsx", "dnsx", "dnsx", ToolCategory::ReconAsset, "dnsx -l domains.txt -a -resp -silent", "高速多记录 DNS 解析与泛解析过滤", Some("-version")),
            ("theharvester", "theHarvester", "theHarvester", ToolCategory::ReconAsset, "theHarvester -d {target} -b all", "OSINT 邮箱、子域与人员信息收集", None),
            ("whois", "Whois", "whois", ToolCategory::ReconAsset, "whois {target}", "域名注册商与 IP ASN 归属查询", None),
            ("dig", "dig", "dig", ToolCategory::ReconAsset, "dig +short ANY {target}", "DNS 记录查询与区域传送测试", None),
            ("arp_scan", "arp-scan", "arp-scan", ToolCategory::ReconAsset, "arp-scan --localnet", "局域网二层 ARP 主机发现", None),
            ("netdiscover", "Netdiscover", "netdiscover", ToolCategory::ReconAsset, "netdiscover -P -r {target}", "主动/被动 ARP 资产网段探测", None),
            // ---- 2. Web 枚举 (WebEnum) ----
            ("httpx", "httpx", "httpx", ToolCategory::WebEnum, "httpx -u {target} -status-code -title -tech-detect", "HTTP 存活探测与技术栈识别", Some("-version")),
            ("katana", "Katana", "katana", ToolCategory::WebEnum, "katana -u {target} -jc -silent", "下一代 Headless/JS Web 爬虫与接口发现", Some("-version")),
            ("ffuf", "ffuf", "ffuf", ToolCategory::WebEnum, "ffuf -u {target}/FUZZ -w /usr/share/wordlists/dirb/common.txt -mc 200,301,302,403", "高速 Web 目录与参数 Fuzz", Some("-V")),
            ("feroxbuster", "Feroxbuster", "feroxbuster", ToolCategory::WebEnum, "feroxbuster -u {target} -q --depth 2", "递归 Web 路径与接口发现", Some("--version")),
            ("gobuster", "Gobuster", "gobuster", ToolCategory::WebEnum, "gobuster dir -u {target} -w /usr/share/wordlists/dirb/common.txt", "目录、DNS 与虚拟主机暴力枚举", Some("version")),
            ("dirsearch", "dirsearch", "dirsearch", ToolCategory::WebEnum, "dirsearch -u {target} -q", "Web 敏感路径与备份文件扫描", None),
            ("wfuzz", "Wfuzz", "wfuzz", ToolCategory::WebEnum, "wfuzz -c -z file,/usr/share/wordlists/dirb/common.txt --hc 404 {target}/FUZZ", "Web 参数/Header/Cookie 模糊测试", None),
            ("whatweb", "WhatWeb", "whatweb", ToolCategory::WebEnum, "whatweb -a 3 {target}", "Web CMS、框架与服务器指纹识别", None),
            ("wafw00f", "WAFW00F", "wafw00f", ToolCategory::WebEnum, "wafw00f {target}", "Web 应用防火墙 (WAF) 指纹探测", None),
            ("wpscan", "WPScan", "wpscan", ToolCategory::WebEnum, "wpscan --url {target} --enumerate vp,u", "WordPress 插件/主题与用户审计", None),
            ("arjun", "Arjun", "arjun", ToolCategory::WebEnum, "arjun -u {target}", "隐藏 HTTP GET/POST/JSON 参数发现", None),
            ("gau", "gau", "gau", ToolCategory::WebEnum, "gau {target}", "历史 URL 聚合 (Wayback/OTX/CommonCrawl)", None),
            // ---- 3. 漏洞扫描 (VulnScan) ----
            ("nuclei", "Nuclei", "nuclei", ToolCategory::VulnScan, "nuclei -u {target} -severity medium,high,critical -silent", "YAML 模板化 CVE 与配置漏洞扫描", Some("-version")),
            ("sqlmap", "sqlmap", "sqlmap", ToolCategory::VulnScan, "sqlmap -u \"{target}\" --batch --level=2 --risk=1", "自动化 SQL 注入检测与取证", Some("--version")),
            ("nikto", "Nikto", "nikto", ToolCategory::VulnScan, "nikto -h {target} -Tuning 123b", "Web 服务器配置与常见漏洞扫描", Some("-Version")),
            ("dalfox", "Dalfox", "dalfox", ToolCategory::VulnScan, "dalfox url \"{target}\" --silence", "参数分析与自动化 XSS 漏洞扫描", None),
            ("commix", "Commix", "commix", ToolCategory::VulnScan, "commix -u \"{target}\" --batch", "自动化操作系统命令注入检测", None),
            ("searchsploit", "SearchSploit", "searchsploit", ToolCategory::VulnScan, "searchsploit {target}", "Exploit-DB 离线漏洞利用库检索", None),
            ("msfconsole", "Metasploit (msfconsole)", "msfconsole", ToolCategory::VulnScan, "msfconsole -q -x \"search {target}; exit\"", "Metasploit 渗透测试框架与模块库", None),
            ("semgrep", "Semgrep", "semgrep", ToolCategory::VulnScan, "semgrep --config auto {target}", "多语言源码静态安全审计 (SAST)", Some("--version")),
            ("trivy", "Trivy", "trivy", ToolCategory::VulnScan, "trivy fs {target}", "容器镜像、依赖与 IaC 漏洞扫描", Some("--version")),
            ("gitleaks", "Gitleaks", "gitleaks", ToolCategory::VulnScan, "gitleaks detect --source {target} --no-git", "代码仓库硬编码密钥与令牌扫描", None),
            // ---- 4. 密码认证 (AuthCrypto) ----
            ("hydra", "Hydra", "hydra", ToolCategory::AuthCrypto, "hydra -L users.txt -P pass.txt {target} ssh", "多协议口令爆破与认证测试", Some("-h")),
            ("john", "John the Ripper", "john", ToolCategory::AuthCrypto, "john --wordlist=/usr/share/wordlists/rockyou.txt hashes.txt", "离线哈希审计与口令恢复", Some("--list=build-info")),
            ("hashcat", "Hashcat", "hashcat", ToolCategory::AuthCrypto, "hashcat -m 0 hashes.txt wordlist.txt", "GPU 加速密码哈希破解", Some("--version")),
            ("medusa", "Medusa", "medusa", ToolCategory::AuthCrypto, "medusa -h {target} -U users.txt -P pass.txt -M ssh", "高并发模块化网络认证测试", None),
            ("jwt_tool", "jwt_tool", "jwt_tool", ToolCategory::AuthCrypto, "jwt_tool {token} -M at", "JWT 签名绕过与弱密钥审计", Some("-h")),
            ("hashid", "HashID", "hashid", ToolCategory::AuthCrypto, "hashid \"{target}\"", "快速识别加密/散列哈希算法类型", None),
            ("cewl", "CeWL", "cewl", ToolCategory::AuthCrypto, "cewl -d 2 -m 5 {target}", "基于目标网站内容定制社工字典", None),
            ("openssl", "OpenSSL", "openssl", ToolCategory::AuthCrypto, "openssl s_client -connect {target}:443", "TLS 证书链检查与加解密工具集", Some("version")),
            // ---- 5. 二进制与 Pwn / RE (PwnBinary — 融合 4nubisr00t RE/Pwn 工具链) ----
            ("gdb", "GDB / pwndbg", "gdb", ToolCategory::PwnBinary, "gdb -q -batch -ex \"info functions\" {binary}", "ELF 动态调试与堆/栈分析", Some("--version")),
            ("gdb_multiarch", "GDB Multiarch", "gdb-multiarch", ToolCategory::PwnBinary, "gdb-multiarch -q {binary}", "ARM/AArch64/MIPS 跨架构远程 GDB 调试", Some("--version")),
            ("radare2", "radare2", "r2", ToolCategory::PwnBinary, "r2 -q -c \"aaa; afl\" {binary}", "反汇编与控制流静态逆向", Some("-v")),
            ("ghidra", "Ghidra", "ghidra", ToolCategory::PwnBinary, "ghidra", "NSA 开源反编译器与多架构二进制逆向平台", None),
            ("checksec", "checksec", "checksec", ToolCategory::PwnBinary, "checksec --file={binary}", "ELF NX/PIE/Canary/RELRO 保护检查", Some("--version")),
            ("ropgadget", "ROPgadget", "ROPgadget", ToolCategory::PwnBinary, "ROPgadget --binary {binary}", "ELF/PE/Mach-O ROP 链 Gadget 检索", None),
            ("ropper", "Ropper", "ropper", ToolCategory::PwnBinary, "ropper --file {binary} --nocolor", "多架构 ROP/JOP/SYS Gadget 检索", Some("--version")),
            ("one_gadget", "one_gadget", "one_gadget", ToolCategory::PwnBinary, "one_gadget libc.so.6", "快速搜索 glibc execve 单点 Gadget", None),
            ("patchelf", "PatchELF", "patchelf", ToolCategory::PwnBinary, "patchelf --set-interpreter {ld} {binary}", "ELF Interpreter / RPATH 修改与调试对齐", Some("--version")),
            ("pwninit", "pwninit", "pwninit", ToolCategory::PwnBinary, "pwninit --bin {binary} --libc libc.so.6", "CTF Pwn 自动对齐 libc/ld 并生成模板", Some("--version")),
            ("seccomp-tools", "Seccomp Tools", "seccomp-tools", ToolCategory::PwnBinary, "seccomp-tools dump {binary}", "Seccomp BPF 沙箱规则转储与审计", Some("--version")),
            ("upx", "UPX", "upx", ToolCategory::PwnBinary, "upx -d {binary}", "UPX 壳快速识别与脱壳", Some("--version")),
            ("binwalk", "Binwalk", "binwalk", ToolCategory::PwnBinary, "binwalk -e {binary}", "固件与嵌套载荷解包提取", Some("--help")),
            ("wasm2wat", "WABT (wasm2wat)", "wasm2wat", ToolCategory::PwnBinary, "wasm2wat {binary} -o out.wat", "WebAssembly 二进制反编译为 WAT 文本", Some("--version")),
            ("apktool", "Apktool", "apktool", ToolCategory::PwnBinary, "apktool d {target} -o out_apk", "Android APK 解包、Smali 与资源提取", Some("--version")),
            ("jadx", "JADX", "jadx", ToolCategory::PwnBinary, "jadx -d out_src {target}", "Android DEX/APK 反编译为 Java 源码", Some("--version")),
            ("pycdc", "pycdc (Decompyle++)", "pycdc", ToolCategory::PwnBinary, "pycdc {target}", "Python .pyc 字节码反编译（支持 3.9–3.13）", None),
            ("frida", "Frida CLI", "frida", ToolCategory::PwnBinary, "frida -U -f {target} -l hook.js", "跨平台动态插桩、Hook 与运行时 Dump", Some("--version")),
            ("qemu-x86_64", "QEMU User", "qemu-x86_64", ToolCategory::PwnBinary, "qemu-x86_64 -g 1234 {binary}", "跨架构用户态仿真执行与 GDB Stub 联调", Some("--version")),
            ("qemu-system-x86_64", "QEMU System (Kernel)", "qemu-system-x86_64", ToolCategory::PwnBinary, "qemu-system-x86_64 -kernel bzImage -s", "Linux 内核态 Pwn 虚拟机与 GDB 联调", Some("--version")),
            ("objdump", "objdump", "objdump", ToolCategory::PwnBinary, "objdump -d -M intel {binary}", "GNU Binutils 快速反汇编与节表检查", None),
            ("readelf", "readelf", "readelf", ToolCategory::PwnBinary, "readelf -a {binary}", "ELF 头、符号表与重定位表解析", None),
            ("strace", "strace", "strace", ToolCategory::PwnBinary, "strace -f {binary}", "Linux 系统调用动态跟踪", None),
            ("ltrace", "ltrace", "ltrace", ToolCategory::PwnBinary, "ltrace {binary}", "动态库函数调用跟踪", None),
            ("exiftool", "ExifTool", "exiftool", ToolCategory::PwnBinary, "exiftool {binary}", "文件元数据与隐写信息提取", None),
            ("steghide", "Steghide", "steghide", ToolCategory::PwnBinary, "steghide info {binary}", "图片/音频隐写数据检测与提取", None),
            // ---- 6. 内网横向 (LateralAd) ----
            ("impacket", "Impacket SecretsDump", "impacket-secretsdump", ToolCategory::LateralAd, "impacket-secretsdump {domain}/{user}:{pass}@{target}", "Windows/AD DCSync 与凭据提取", Some("-h")),
            ("nxc", "NetExec (nxc)", "nxc", ToolCategory::LateralAd, "nxc smb {target} -u {user} -p {pass}", "SMB/WinRM/LDAP 内网横向验证", Some("--version")),
            ("evil_winrm", "Evil-WinRM", "evil-winrm", ToolCategory::LateralAd, "evil-winrm -i {target} -u {user} -p {pass}", "Windows WinRM 远程交互 Shell", None),
            ("responder", "Responder", "responder", ToolCategory::LateralAd, "responder -I eth0 -A", "LLMNR/NBT-NS/mDNS 内网投毒分析", None),
            ("bloodhound_py", "BloodHound Python", "bloodhound-python", ToolCategory::LateralAd, "bloodhound-python -d {domain} -u {user} -p {pass} -c all", "Active Directory 权限图谱采集器", None),
            ("smbclient", "smbclient", "smbclient", ToolCategory::LateralAd, "smbclient -L //{target} -N", "SMB 共享目录枚举与访问", None),
            ("enum4linux", "enum4linux-ng", "enum4linux-ng", ToolCategory::LateralAd, "enum4linux-ng -A {target}", "Windows/Samba SMB/RPC/LDAP 综合枚举", None),
            ("chisel", "Chisel", "chisel", ToolCategory::LateralAd, "chisel client {server} R:socks", "HTTP 隧道与内网 SOCKS 代理", Some("--version")),
            ("proxychains4", "ProxyChains4", "proxychains4", ToolCategory::LateralAd, "proxychains4 nmap -sT -Pn {target}", "透明 SOCKS4/5 与 HTTP 代理链封装", None),
            ("socat", "Socat", "socat", ToolCategory::LateralAd, "socat TCP-LISTEN:8080,fork TCP:{target}:80", "全功能网络端口转发与流量中继", None),
            // ---- 7. 流量辅助与 Handler 武器库软件 (TrafficAux) ----
            ("curl", "cURL", "curl", ToolCategory::TrafficAux, "curl -i -s -k \"{target}\"", "原始 HTTP/HTTPS 请求构造与响应取证", Some("--version")),
            ("mitmproxy", "mitmproxy", "mitmdump", ToolCategory::TrafficAux, "mitmdump -p 8080 -w traffic.flow", "HTTPS 中间人抓包与重放", Some("--version")),
            ("tshark", "TShark", "tshark", ToolCategory::TrafficAux, "tshark -r capture.pcap -Y http -T fields -e http.request.uri", "PCAP 流量解码与特征提取", Some("--version")),
            ("tcpdump", "tcpdump", "tcpdump", ToolCategory::TrafficAux, "tcpdump -i any -w capture.pcap", "轻量级命令行网络抓包工具", None),
            ("burpsuite", "Burp Suite", "burpsuite", ToolCategory::TrafficAux, "burpsuite", "Web 安全测试代理、Repeater 与 Intruder 套件", None),
            ("yakit", "Yakit (Yaklang)", "yakit", ToolCategory::TrafficAux, "yakit", "交互式安全测试平台、MITM 抓包、Web Fuzzer 与插件联动套件", Some("--version")),
            ("jq", "jq", "jq", ToolCategory::TrafficAux, "jq .", "高速命令行 JSON 数据过滤与解析", None),
            ("python3", "Python 3 (pwntools / 武器库运行时)", "python3", ToolCategory::TrafficAux, "python3 -q", "PoC/Exploit 脚本与 pwntools/angr 运行环境", Some("--version")),
            ("docker", "Docker CLI", "docker", ToolCategory::TrafficAux, "docker ps", "隔离安全容器沙箱与靶机运行环境", Some("--version")),
        ];

        rows.into_iter()
            .map(
                |(id, name, binary, category, safe_args_template, description, version_flag)| {
                    SecurityToolSpec {
                        id: id.to_string(),
                        name: name.to_string(),
                        binary: binary.to_string(),
                        category,
                        safe_args_template: safe_args_template.to_string(),
                        description: description.to_string(),
                        version_flag: version_flag.map(ToString::to_string),
                        is_custom: false,
                    }
                },
            )
            .collect()
    }

    /// Returns static catalog entries merged with custom tools without spawning external probes
    /// (suitable for instant < 1.5s bootstrap before async background probing runs).
    pub fn catalog_unprobed(custom: &[SecurityToolSpec], weapons_dir: Option<&Path>) -> Vec<SecurityToolStatus> {
        let mut specs = Self::builtin_catalog();
        for c in custom {
            if !specs.iter().any(|s| s.id == c.id) {
                specs.push(c.clone());
            }
        }
        let bin_names: Vec<&str> = specs.iter().map(|s| s.binary.as_str()).collect();
        let host_bins = resolve_binaries_on_host_path(&bin_names);
        let mut results: Vec<SecurityToolStatus> = specs
            .into_iter()
            .filter(|spec| spec.id != "http_diff" && spec.binary != "http_diff.py")
            .map(|spec| {
                let local_tscan = if spec.id == "tscanplus" {
                    detect_local_tscanplus_binary()
                } else {
                    None
                };
                let host_bin = local_tscan
                    .clone()
                    .or_else(|| host_bins.get(&spec.binary.to_ascii_lowercase()).cloned());
                SecurityToolStatus {
                    id: spec.id,
                    name: spec.name,
                    binary: spec.binary,
                    category: spec.category,
                    category_label: spec.category.label_zh().to_string(),
                    installed: host_bin.is_some(),
                    version: if local_tscan.is_some() {
                        Some("v3.6.1 (GUI+CLI+MCP)".to_string())
                    } else {
                        None
                    },
                    location: host_bin,
                    exec_env: if local_tscan.is_some() {
                        "host_windows"
                    } else if cfg!(windows) {
                        "wsl_kali"
                    } else {
                        "linux_bash"
                    }
                    .to_string(),
                    safe_args_template: spec.safe_args_template,
                    description: spec.description,
                    is_custom: spec.is_custom,
                }
            })
            .collect();
        append_handler_local_weapons(&mut results, weapons_dir);
        results
    }

    /// Probes ALL penetration tools + dynamic Kali desktop menu tools + Handler arsenal software
    /// in a SINGLE zero-fork batched shell invocation (~50–120ms across WSL2 Kali / Linux Bash).
    pub async fn probe_all(
        shell_cfg: &ShellConfig,
        weapons_dir: Option<&Path>,
        custom: &[SecurityToolSpec],
    ) -> RunnerResult<Vec<SecurityToolStatus>> {
        let mut specs = Self::builtin_catalog();
        for c in custom {
            if c.id == "http_diff" || c.binary == "http_diff.py" {
                continue;
            }
            if let Some(slot) = specs.iter_mut().find(|s| s.id == c.id) {
                *slot = c.clone();
            } else {
                specs.push(c.clone());
            }
        }

        let probe_script = build_batch_probe_script(&specs);
        let raw_stdout = run_probe_script(shell_cfg, &probe_script).await;
        let (probed_map, discovered_kali) = parse_probe_and_kali_output(&raw_stdout);

        let exec_env = if cfg!(windows) || shell_cfg.backend == "wsl_kali" {
            format!("wsl:{}", shell_cfg.wsl_distro)
        } else {
            "host_bash".to_string()
        };

        let mut known_bins: HashSet<String> = HashSet::new();
        let mut results = Vec::with_capacity(specs.len() + discovered_kali.len());
        for spec in specs {
            known_bins.insert(spec.binary.to_ascii_lowercase());
            known_bins.insert(spec.id.to_ascii_lowercase());
            let mut installed = false;
            let mut location: Option<String> = None;
            let mut version: Option<String> = None;

            let mut item_exec_env = exec_env.clone();
            if spec.id == "tscanplus" {
                if let Some(ts_path) = detect_local_tscanplus_binary() {
                    installed = true;
                    location = Some(ts_path);
                    version = Some("v3.6.1 (GUI+CLI+MCP)".to_string());
                    item_exec_env = if cfg!(windows) {
                        "host_windows".to_string()
                    } else {
                        "host_bash".to_string()
                    };
                }
            }

            if !installed {
                if let Some((loc, ver)) = probed_map.get(&spec.id) {
                    installed = true;
                    location = Some(loc.clone());
                    version = ver.clone();
                } else if let Some(host_loc) = binary_on_host_path(&spec.binary) {
                    installed = true;
                    location = Some(host_loc);
                    if cfg!(windows) {
                        item_exec_env = "host_windows".to_string();
                    }
                }
            }

            results.push(SecurityToolStatus {
                id: spec.id,
                name: spec.name,
                binary: spec.binary,
                category: spec.category,
                category_label: spec.category.label_zh().to_string(),
                installed,
                version,
                location,
                exec_env: item_exec_env,
                safe_args_template: spec.safe_args_template,
                description: spec.description,
                is_custom: spec.is_custom,
            });
        }

        // Append dynamically discovered installed Kali security tools (from kali-*.desktop)
        for (bin, name, cat, loc, desc) in discovered_kali {
            let low = bin.to_ascii_lowercase();
            if low == "http_diff.py" || known_bins.contains(&low) {
                continue;
            }
            known_bins.insert(low.clone());
            results.push(SecurityToolStatus {
                id: format!("kali_{}", sanitize_shell_token(&low)),
                name,
                binary: bin.clone(),
                category: cat,
                category_label: cat.label_zh().to_string(),
                installed: true,
                version: Some("Kali".to_string()),
                location: Some(loc),
                exec_env: exec_env.clone(),
                safe_args_template: format!("{bin} --help"),
                description: desc,
                is_custom: false,
            });
        }

        // Append Handler local arsenal software & scripts (weapons/ + ~/.handler/tools/, excluding http_diff.py)
        append_handler_local_weapons(&mut results, weapons_dir);

        Ok(results)
    }
}

fn append_handler_local_weapons(results: &mut Vec<SecurityToolStatus>, weapons_dir: Option<&Path>) {
    let mut existing: HashSet<String> = results
        .iter()
        .map(|r| r.binary.to_ascii_lowercase())
        .collect();

    let mut scan_dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Some(d) = weapons_dir {
        scan_dirs.push(d.to_path_buf());
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let tools_dir = std::path::PathBuf::from(home).join(".handler").join("tools");
        if tools_dir.is_dir() {
            scan_dirs.push(tools_dir);
        }
    }

    for dir in scan_dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for ent in entries.flatten() {
            let p = ent.path();
            if !p.is_file() {
                continue;
            }
            let fname = ent.file_name().to_string_lossy().to_string();
            let low = fname.to_ascii_lowercase();
            if low == "http_diff.py"
                || low.starts_with('.')
                || low.ends_with(".md")
                || low.ends_with(".json")
                || low.ends_with(".txt")
                || existing.contains(&low)
            {
                continue;
            }
            let is_weapon = low.ends_with(".py")
                || low.ends_with(".exe")
                || low.ends_with(".sh")
                || low.ends_with(".ps1");
            if !is_weapon {
                continue;
            }
            existing.insert(low.clone());
            let (desc, tpl) = if low.ends_with(".py") {
                (
                    format!("Handler 武器库脚本 ({fname})"),
                    format!("python3 \"{}\"", p.display()),
                )
            } else {
                (
                    format!("Handler 本地武器库软件 ({fname})"),
                    format!("\"{}\" --help", p.display()),
                )
            };
            results.push(SecurityToolStatus {
                id: format!("arsenal_{}", sanitize_shell_token(&low.replace('.', "_"))),
                name: fname.clone(),
                binary: fname,
                category: ToolCategory::TrafficAux,
                category_label: ToolCategory::TrafficAux.label_zh().to_string(),
                installed: true,
                version: Some("Handler 武器库".to_string()),
                location: Some(p.display().to_string()),
                exec_env: if cfg!(windows) {
                    "host_windows".to_string()
                } else {
                    "host_bash".to_string()
                },
                safe_args_template: tpl,
                description: desc,
                is_custom: false,
            });
        }
    }
}

fn build_batch_probe_script(specs: &[SecurityToolSpec]) -> String {
    let mut lines = Vec::with_capacity(specs.len() + 24);
    lines.push("export PATH=\"$PATH:/usr/local/bin:/usr/sbin:/sbin:$HOME/.local/bin:$HOME/go/bin:$HOME/.cargo/bin:/opt/bin\"".to_string());
    // Fast zero-fork `command -v` probe for all curated tools (~20ms total vs 5000ms with --version forks!)
    for spec in specs {
        let bin = sanitize_shell_token(&spec.binary);
        let id = sanitize_shell_token(&spec.id);
        if bin.is_empty() || bin == "http_diff.py" {
            continue;
        }
        lines.push(format!(
            "if p=$(command -v {bin} 2>/dev/null); then printf 'T\\t%s\\t%s\\n' '{id}' \"$p\"; fi"
        ));
    }
    // Dynamic full-Kali discovery from official /usr/share/applications/kali-*.desktop menu entries
    lines.push(
        r#"if [ -d /usr/share/applications ]; then
  for f in /usr/share/applications/kali-*.desktop; do
    [ -f "$f" ] || continue
    _n=$(grep -m1 '^Name=' "$f" | cut -d= -f2- | tr '\t\r\n' '   ')
    _c=$(grep -m1 '^Categories=' "$f" | cut -d= -f2- | tr '\t\r\n' '   ')
    _d=$(grep -m1 '^Comment=' "$f" | cut -d= -f2- | tr '\t\r\n' '   ')
    _b=$(basename "$f" .desktop | sed 's/^kali-//')
    if _p=$(command -v "$_b" 2>/dev/null); then
      printf 'K\t%s\t%s\t%s\t%s\t%s\n' "$_b" "$_n" "$_c" "$_p" "$_d"
    fi
  done
fi"#
        .to_string(),
    );
    lines.join("\n") + "\n"
}

fn sanitize_shell_token(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '='))
        .collect()
}

fn classify_kali_categories(cats: &str, bin: &str) -> ToolCategory {
    let low = format!("{} {}", cats.to_ascii_lowercase(), bin.to_ascii_lowercase());
    if low.contains("01-info") || low.contains("recon") || low.contains("dns") || low.contains("osint") {
        ToolCategory::ReconAsset
    } else if low.contains("03-webapp") || low.contains("web") || low.contains("dir") || low.contains("fuzz") {
        ToolCategory::WebEnum
    } else if low.contains("02-vuln") || low.contains("08-exploit") || low.contains("vuln") || low.contains("sql") {
        ToolCategory::VulnScan
    } else if low.contains("05-password") || low.contains("crypto") || low.contains("crack") || low.contains("hash") {
        ToolCategory::AuthCrypto
    } else if low.contains("07-reverse") || low.contains("11-forensic") || low.contains("pwn") || low.contains("debug") || low.contains("elf") {
        ToolCategory::PwnBinary
    } else if low.contains("06-wireless") || low.contains("10-maintain") || low.contains("smb") || low.contains("ad") || low.contains("pivot") {
        ToolCategory::LateralAd
    } else {
        ToolCategory::TrafficAux
    }
}

fn parse_probe_and_kali_output(
    raw: &str,
) -> (
    HashMap<String, (String, Option<String>)>,
    Vec<(String, String, ToolCategory, String, String)>,
) {
    let mut map = HashMap::new();
    let mut discovered = Vec::new();
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("T\t") {
            let mut parts = rest.splitn(3, '\t');
            let Some(id) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let Some(loc) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            let ver = parts
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            map.insert(id.to_string(), (loc.to_string(), ver));
        } else if let Some(rest) = line.strip_prefix("K\t") {
            let parts: Vec<&str> = rest.splitn(5, '\t').collect();
            if parts.len() >= 4 {
                let bin = parts[0].trim().to_string();
                let name = if parts[1].trim().is_empty() {
                    bin.clone()
                } else {
                    parts[1].trim().to_string()
                };
                let cat = classify_kali_categories(parts[2], &bin);
                let loc = parts[3].trim().to_string();
                let desc = parts
                    .get(4)
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .unwrap_or_else(|| format!("Kali Linux 已安装安全工具 ({bin})"));
                if !bin.is_empty() && !loc.is_empty() {
                    discovered.push((bin, name, cat, loc, desc));
                }
            }
        }
    }
    (map, discovered)
}

async fn run_probe_script(shell_cfg: &ShellConfig, script: &str) -> String {
    let use_wsl = shell_cfg.backend == "wsl_kali" || (cfg!(windows) && shell_cfg.backend == "auto");
    let mut cmd = if use_wsl {
        let mut c = hidden_command("wsl.exe");
        c.arg("-d")
            .arg(&shell_cfg.wsl_distro)
            .arg("--")
            .arg("bash")
            .arg("-s");
        c
    } else {
        let mut c = hidden_command("/bin/bash");
        c.arg("-s");
        c
    };

    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);

    let Ok(mut child) = cmd.spawn() else {
        return String::new();
    };
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let _ = stdin.write_all(script.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }

    match tokio::time::timeout(std::time::Duration::from_secs(4), child.wait_with_output()).await {
        Ok(Ok(out)) => String::from_utf8_lossy(&out.stdout).to_string(),
        _ => String::new(),
    }
}

fn resolve_binaries_on_host_path(binaries: &[&str]) -> HashMap<String, String> {
    let Some(path_var) = std::env::var_os("PATH") else {
        return HashMap::new();
    };
    let mut keys: Vec<String> = binaries
        .iter()
        .map(|b| b.to_ascii_lowercase())
        .collect();
    keys.sort();
    keys.dedup();

    static HOST_BIN_CACHE: OnceLock<Mutex<Option<(Instant, OsString, String, HashMap<String, String>)>>> =
        OnceLock::new();
    let cache_key = keys.join(",");
    let lock = HOST_BIN_CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((ts, ref cached_path, ref cached_bins, ref map)) = *guard {
        if cached_path == &path_var
            && cached_bins == &cache_key
            && ts.elapsed() < Duration::from_secs(15)
        {
            return map.clone();
        }
    }

    let wanted: HashSet<String> = keys.into_iter().collect();
    let mut found: HashMap<String, String> = HashMap::new();
    for dir in std::env::split_paths(&path_var) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let lower = file_name.to_string_lossy().to_ascii_lowercase();
            let stem = if cfg!(windows) {
                lower
                    .strip_suffix(".exe")
                    .or_else(|| lower.strip_suffix(".cmd"))
                    .or_else(|| lower.strip_suffix(".bat"))
                    .unwrap_or(&lower)
            } else {
                lower.as_str()
            };
            if wanted.contains(stem) && !found.contains_key(stem) {
                found.insert(stem.to_string(), entry.path().display().to_string());
            }
        }
        if found.len() == wanted.len() {
            break;
        }
    }
    *guard = Some((Instant::now(), path_var, cache_key, found.clone()));
    found
}

fn binary_on_host_path(binary: &str) -> Option<String> {
    resolve_binaries_on_host_path(&[binary])
        .get(&binary.to_ascii_lowercase())
        .cloned()
}

/// Scans standard Windows/Linux security tool directories & PATH for a local `TscanPlus` binary (cached).
pub fn detect_local_tscanplus_binary() -> Option<String> {
    static CACHED_TSCAN: OnceLock<Option<String>> = OnceLock::new();
    CACHED_TSCAN
        .get_or_init(|| {
            for bin in ["TscanPlus_Win_Amd64.exe", "TscanPlus_Win_Amd64", "TscanPlus.exe", "TscanPlus"] {
                if let Some(p) = binary_on_host_path(bin) {
                    return Some(p);
                }
            }
            let mut roots: Vec<std::path::PathBuf> = Vec::new();
            if let Ok(tools_root) = std::env::var("HANDLER_TOOLS_ROOT") {
                if !tools_root.trim().is_empty() {
                    roots.push(std::path::PathBuf::from(tools_root.trim()));
                }
            }
            if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
                roots.push(std::path::PathBuf::from(&home).join("Tools"));
            }
            for generic_root in [
                "D:/Security/Tools",
                "C:/Security/Tools",
                "E:/Security/Tools",
                "D:/Tools",
                "C:/Tools",
            ] {
                let p = std::path::PathBuf::from(generic_root);
                if p.is_dir() {
                    roots.push(p);
                }
            }
            let mut candidates: Vec<std::path::PathBuf> = Vec::new();
            for root in roots {
                let Ok(entries) = std::fs::read_dir(&root) else {
                    continue;
                };
                for ent in entries.flatten() {
                    let p = ent.path();
                    let name_low = ent.file_name().to_string_lossy().to_ascii_lowercase();
                    if p.is_file() && name_low.starts_with("tscanplus") && name_low.ends_with(".exe") {
                        candidates.push(p);
                        continue;
                    }
                    if !p.is_dir() || !name_low.contains("tscanplus") {
                        continue;
                    }
                    if let Ok(sub) = std::fs::read_dir(&p) {
                        for s in sub.flatten() {
                            let sp = s.path();
                            let sname = s.file_name().to_string_lossy().to_ascii_lowercase();
                            if sp.is_file()
                                && sname.starts_with("tscanplus")
                                && (sname.ends_with(".exe") || !sname.contains('.'))
                            {
                                candidates.push(sp);
                            } else if sp.is_dir() && sname.contains("tscanplus") {
                                if let Ok(ssub) = std::fs::read_dir(&sp) {
                                    for ss in ssub.flatten() {
                                        let ssp = ss.path();
                                        let ssname = ss.file_name().to_string_lossy().to_ascii_lowercase();
                                        if ssp.is_file()
                                            && ssname.starts_with("tscanplus")
                                            && (ssname.ends_with(".exe") || !ssname.contains('.'))
                                        {
                                            candidates.push(ssp);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            candidates.sort();
            candidates.pop().map(|p| p.display().to_string())
        })
        .clone()
}
