import React, { useState } from "react";
import { ArrowLeft, Check, Crosshair, X } from "lucide-react";

export interface PracticeScenarioItem {
  id: string;
  category: string;
  title: string;
  subtitle: string;
  description: string;
  recommendedMode: "solo" | "master_worker" | "swarm";
  prompt: string;
  accent: string;
  tags: string[];
  previewSvg: React.ReactNode;
}

const PRACTICE_SCENARIOS: PracticeScenarioItem[] = [
  {
    id: "spring-boot-audit",
    category: "Web / 微服务",
    title: "Spring Boot 暴露面深度审计",
    subtitle: "自动识别 Actuator 端点、组件版本 CVE 联邦检索与 JEV 双坐标取证。",
    description:
      "针对 Spring Boot / Java 微服务靶标，先通过原生 Rust `kali_web_fingerprint` 快速测绘暴露面与 `/actuator/*` 端点，识别版本号后自动联动五源实时 `cve_search_latest` 排查公开漏洞，所有发现经 `CapabilitySanitizer` 清洗并完成 SHA-256 证据锁定。",
    recommendedMode: "master_worker",
    prompt:
      "对目标 Spring Boot 服务 [填写目标 URL，如 http://127.0.0.1:8080] 执行暴露面与 Actuator 安全审计：1）使用 kali_web_fingerprint 识别技术栈与管理端点；2）发现组件版本后调用 cve_search_latest 检索最新公开 CVE；3）按基线对比标准验证关键风险并输出带 SHA-256 证据的中文报告。",
    accent: "#10b981",
    tags: ["Spring Boot", "Actuator", "CVE 联邦"],
    previewSvg: (
      <svg viewBox="0 0 360 176" className="w-full h-full" preserveAspectRatio="xMidYMid slice">
        <defs>
          <radialGradient id="sc-spring-bg" cx="50%" cy="48%" r="65%">
            <stop offset="0%" stopColor="#10b981" stopOpacity="0.22" />
            <stop offset="60%" stopColor="#0f1b1a" stopOpacity="0.95" />
            <stop offset="100%" stopColor="#090d11" />
          </radialGradient>
          <linearGradient id="sc-spring-line" x1="0%" y1="0%" x2="100%" y2="0%">
            <stop offset="0%" stopColor="#34d399" stopOpacity="0.25" />
            <stop offset="50%" stopColor="#34d399" stopOpacity="0.9" />
            <stop offset="100%" stopColor="#38bdf8" stopOpacity="0.9" />
          </linearGradient>
        </defs>
        <rect width="360" height="176" fill="url(#sc-spring-bg)" />
        {/* Architectural isometric grid */}
        <g stroke="#34d399" strokeOpacity="0.09" strokeWidth="1">
          <path d="M0 44h360M0 88h360M0 132h360M60 0v176M120 0v176M180 0v176M240 0v176M300 0v176" />
        </g>
        {/* Radar sweep rings */}
        <g fill="none" stroke="#34d399" strokeOpacity="0.24">
          <circle cx="180" cy="88" r="56" strokeDasharray="3 4" />
          <circle cx="180" cy="88" r="36" strokeOpacity="0.38" />
        </g>
        {/* Connecting topology beams */}
        <g fill="none" stroke="url(#sc-spring-line)" strokeWidth="1.6" strokeLinecap="round">
          <path d="M74 62 C110 62, 118 88, 146 88" />
          <path d="M74 114 C110 114, 118 88, 146 88" />
          <path d="M214 88 C242 88, 248 64, 282 64" />
          <path d="M214 88 C242 88, 248 112, 282 112" />
        </g>
        {/* Left Microservice Endpoint Nodes */}
        <g>
          <rect x="26" y="46" width="52" height="32" rx="8" fill="#0d1917" stroke="#34d399" strokeOpacity="0.7" strokeWidth="1.3" />
          <circle cx="40" cy="62" r="4" fill="#34d399" />
          <path d="M49 59h20M49 65h14" stroke="#a7f3d0" strokeWidth="1.4" strokeLinecap="round" />
          <rect x="26" y="98" width="52" height="32" rx="8" fill="#0d1917" stroke="#34d399" strokeOpacity="0.55" strokeWidth="1.3" />
          <circle cx="40" cy="114" r="4" fill="#38bdf8" />
          <path d="M49 111h20M49 117h12" stroke="#bae6fd" strokeWidth="1.4" strokeLinecap="round" />
        </g>
        {/* Center Spring Hexagonal Core */}
        <g transform="translate(180 88)">
          <polygon points="0,-32 28,-16 28,16 0,32 -28,16 -28,-16" fill="#091a16" stroke="#34d399" strokeWidth="1.8" />
          <polygon points="0,-22 19,-11 19,11 0,22 -19,11 -19,-11" fill="#10b981" fillOpacity="0.16" stroke="#6ee7b7" strokeWidth="1" />
          {/* Spring leaf motif */}
          <path d="M-8 6 C-8 -6, 6 -12, 11 -8 C11 2, 2 10, -8 6 Z" fill="#34d399" fillOpacity="0.85" />
          <path d="M-7 6 L7 -5" stroke="#06221b" strokeWidth="1.5" strokeLinecap="round" />
        </g>
        {/* Right CVE & JEV Verified Shield Nodes */}
        <g>
          <rect x="282" y="48" width="52" height="32" rx="8" fill="#0d1722" stroke="#38bdf8" strokeOpacity="0.75" strokeWidth="1.3" />
          <path d="M294 64h28" stroke="#38bdf8" strokeOpacity="0.4" strokeWidth="1" />
          <circle cx="297" cy="58" r="2.5" fill="#fbbf24" />
          <path d="M304 58h18M295 70h26" stroke="#bae6fd" strokeWidth="1.4" strokeLinecap="round" />

          <rect x="282" y="96" width="52" height="32" rx="8" fill="#072119" stroke="#34d399" strokeWidth="1.5" />
          <path d="M308 103 l10 4 v6 c0 5-4 8-10 10 c-6-2-10-5-10-10 v-6 z" fill="#10b981" fillOpacity="0.22" stroke="#34d399" strokeWidth="1.3" />
          <path d="M304 112 l3 3 5-6" stroke="#a7f3d0" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
        </g>
        {/* Subtle pulse dots */}
        <circle cx="116" cy="76" r="2.5" fill="#6ee7b7" />
        <circle cx="246" cy="100" r="2.5" fill="#7dd3fc" />
      </svg>
    ),
  },
  {
    id: "ctf-fast-triage",
    category: "CTF 夺旗",
    title: "CTF Web / Pwn 极速解题",
    subtitle: "5 分钟快速定性分流、自动触发 CyberChef 解码与防 502 克制并发。",
    description:
      "面向单节点 CTF 题目环境，自动启用 `ctf-fast-triage` 技能、先查 `memory_search` + `kb_search` 复用历史套路；遇到多层 Base64/Hex/JWT 自动调用 `cyberchef_magic` 解码，并受目标健康度背压器保护防止打崩靶机 502。",
    recommendedMode: "master_worker",
    prompt:
      "快速定性并求解 CTF 题目 [填写题目地址或本地附件路径]：先用 ctf-fast-triage 识别题型与技术栈，检索 memory_search 与 kb_search；遇到编码/Token 优先调用 cyberchef_magic；保持克制并发避免靶机 502，获取真实 Flag 后留存证据并输出 Writeup。",
    accent: "#6366f1",
    tags: ["CTF", "CyberChef", "防 502 背压"],
    previewSvg: (
      <svg viewBox="0 0 360 176" className="w-full h-full" preserveAspectRatio="xMidYMid slice">
        <defs>
          <radialGradient id="sc-ctf-bg" cx="55%" cy="42%" r="68%">
            <stop offset="0%" stopColor="#6366f1" stopOpacity="0.28" />
            <stop offset="58%" stopColor="#121324" stopOpacity="0.96" />
            <stop offset="100%" stopColor="#0a0b12" />
          </radialGradient>
          <linearGradient id="sc-ctf-flag" x1="0%" y1="0%" x2="100%" y2="100%">
            <stop offset="0%" stopColor="#a5b4fc" />
            <stop offset="100%" stopColor="#6366f1" />
          </linearGradient>
        </defs>
        <rect width="360" height="176" fill="url(#sc-ctf-bg)" />
        {/* Orbital cipher rings */}
        <g fill="none" stroke="#818cf8">
          <ellipse cx="180" cy="112" rx="116" ry="30" strokeOpacity="0.18" strokeWidth="1.2" />
          <ellipse cx="180" cy="112" rx="80" ry="20" strokeOpacity="0.34" strokeWidth="1.2" strokeDasharray="4 4" />
          <ellipse cx="180" cy="112" rx="46" ry="12" strokeOpacity="0.55" strokeWidth="1.3" />
        </g>
        {/* Isometric stacked prism layers (multi-layer cipher decode) */}
        <g strokeWidth="1.4" strokeLinejoin="round">
          <polygon points="180,104 236,120 180,136 124,120" fill="#1e1b4b" fillOpacity="0.7" stroke="#6366f1" strokeOpacity="0.7" />
          <polygon points="180,90 224,103 180,116 136,103" fill="#312e81" fillOpacity="0.65" stroke="#818cf8" />
          <polygon points="180,78 212,88 180,98 148,88" fill="#4338ca" fillOpacity="0.55" stroke="#a5b4fc" />
        </g>
        {/* Glowing CTF Flag Pole & Pennant */}
        <g>
          <line x1="180" y1="88" x2="180" y2="26" stroke="#e0e7ff" strokeWidth="2.2" strokeLinecap="round" />
          <path d="M181 28 L234 42 L181 58 Z" fill="url(#sc-ctf-flag)" fillOpacity="0.92" stroke="#e0e7ff" strokeWidth="1.1" strokeLinejoin="round" />
          <circle cx="180" cy="25" r="3.2" fill="#fde68a" />
        </g>
        {/* CyberChef amber signal wave & backpressure meter */}
        <path
          d="M28 146 L68 146 L82 132 L96 154 L112 138 L128 146 L168 146"
          fill="none"
          stroke="#fbbf24"
          strokeOpacity="0.78"
          strokeWidth="1.6"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        <g stroke="#818cf8" strokeOpacity="0.65" strokeWidth="1.2" strokeLinecap="round">
          <path d="M62 42v8M58 46h8" />
          <path d="M294 52v6M291 55h6" />
          <circle cx="298" cy="134" r="14" fill="#1e1b4b" fillOpacity="0.45" stroke="#34d399" strokeOpacity="0.75" />
          <path d="M292 134 l4 4 8-8" stroke="#6ee7b7" strokeWidth="1.7" />
        </g>
      </svg>
    ),
  },
  {
    id: "api-idor-matrix",
    category: "API 安全",
    title: "API 越权与多租户认证矩阵测试",
    subtitle: "JWT / OAuth 配置核查 + Role A / Role B 越权访问矩阵自动化对照。",
    description:
      "结合 `jwt-key-audit` 与 `idor-tenant-matrix` 技能，解析 JWT Header/Claims 校验策略，构建跨用户/跨租户 GET/POST/PUT/DELETE 权限矩阵，以三门禁差分证明越权边界并生成可复现证据。",
    recommendedMode: "master_worker",
    prompt:
      "对目标 API [填写 API 基址与测试账号/Token 信息] 执行认证与多租户越权审计：1）使用 cyberchef_magic 与 kali_jwt_cookie_audit 检查令牌与会话安全；2）按 Role A vs Role B 构建资源访问控制矩阵；3）仅上报经基线差分证实的越权点并锁定证据。",
    accent: "#14b8a6",
    tags: ["IDOR / BOLA", "JWT", "三门禁差分"],
    previewSvg: (
      <svg viewBox="0 0 360 176" className="w-full h-full" preserveAspectRatio="xMidYMid slice">
        <defs>
          <radialGradient id="sc-api-bg" cx="50%" cy="50%" r="65%">
            <stop offset="0%" stopColor="#14b8a6" stopOpacity="0.22" />
            <stop offset="60%" stopColor="#0d181b" stopOpacity="0.96" />
            <stop offset="100%" stopColor="#080d10" />
          </radialGradient>
        </defs>
        <rect width="360" height="176" fill="url(#sc-api-bg)" />
        {/* Dual Tenant Rings (Left Role A, Right Role B) */}
        <g fill="none">
          <circle cx="66" cy="88" r="30" fill="#14b8a6" fillOpacity="0.1" stroke="#2dd4bf" strokeWidth="1.6" />
          <circle cx="66" cy="88" r="18" stroke="#5eead4" strokeOpacity="0.55" strokeDasharray="3 3" />
          <circle cx="66" cy="80" r="6" stroke="#99f6e4" strokeWidth="1.5" />
          <path d="M55 99 c2-7 20-7 22 0" stroke="#99f6e4" strokeWidth="1.5" strokeLinecap="round" />

          <circle cx="294" cy="88" r="30" fill="#f43f5e" fillOpacity="0.08" stroke="#fb7185" strokeWidth="1.6" />
          <circle cx="294" cy="88" r="18" stroke="#fda4af" strokeOpacity="0.5" strokeDasharray="3 3" />
          <circle cx="294" cy="80" r="6" stroke="#fecdd3" strokeWidth="1.5" />
          <path d="M283 99 c2-7 20-7 22 0" stroke="#fecdd3" strokeWidth="1.5" strokeLinecap="round" />
        </g>
        {/* Center 3x3 Access Control Diff Matrix */}
        <g transform="translate(132 40)">
          <rect x="0" y="0" width="96" height="96" rx="12" fill="#0b1719" stroke="#2dd4bf" strokeOpacity="0.65" strokeWidth="1.4" />
          {[0, 1, 2].map((r) =>
            [0, 1, 2].map((c) => {
              const isAnomaly = r === 1 && c === 2;
              const isAllowed = r === c;
              return (
                <rect
                  key={`${r}-${c}`}
                  x={12 + c * 26}
                  y={12 + r * 26}
                  width="20"
                  height="20"
                  rx="5"
                  fill={isAnomaly ? "#f43f5e" : isAllowed ? "#14b8a6" : "#13292e"}
                  fillOpacity={isAnomaly ? 0.72 : isAllowed ? 0.52 : 0.75}
                  stroke={isAnomaly ? "#fda4af" : isAllowed ? "#5eead4" : "#1f454c"}
                  strokeWidth="1.2"
                />
              );
            }),
          )}
        </g>
        {/* Cross-boundary differential probe beams */}
        <g fill="none" strokeWidth="1.5" strokeLinecap="round">
          <path d="M96 88 H132" stroke="#2dd4bf" />
          <path d="M228 88 H264" stroke="#fb7185" strokeDasharray="4 3" />
          <circle cx="246" cy="88" r="3.5" fill="#fb7185" />
        </g>
      </svg>
    ),
  },
  {
    id: "binary-apk-re",
    category: "二进制与移动",
    title: "二进制 ELF / APK 自动化逆向",
    subtitle: "保护机制分诊、符号/交叉引用分析与 JADX AndroidManifest 深度审计。",
    description:
      "针对 ELF 二进制或 Android APK 样本，自动激活 `elf-got-plt-triage` 或 `apk-manifest-deeplink`，调用 `kali_binary_triage` / `kali_disasm_symbols` / `jadx-mcp` 提取保护位、导出组件、DeepLink 与敏感逻辑。",
    recommendedMode: "solo",
    prompt:
      "分析工作区中的二进制/移动样本 [填写本地文件路径，如 ./app.apk 或 ./chal.elf]：1）先执行保护机制与架构分诊（kali_binary_triage / jadx-mcp）；2）定位关键入口函数、导出组件与可疑逻辑；3）将符号分析与验证结果归档至 artifacts/ 并输出结构化逆向笔记。",
    accent: "#22c55e",
    tags: ["ELF Pwn", "APK / JADX", "符号审计"],
    previewSvg: (
      <svg viewBox="0 0 360 176" className="w-full h-full" preserveAspectRatio="xMidYMid slice">
        <defs>
          <radialGradient id="sc-bin-bg" cx="46%" cy="50%" r="65%">
            <stop offset="0%" stopColor="#22c55e" stopOpacity="0.22" />
            <stop offset="60%" stopColor="#0d1711" stopOpacity="0.96" />
            <stop offset="100%" stopColor="#080d0a" />
          </radialGradient>
        </defs>
        <rect width="360" height="176" fill="url(#sc-bin-bg)" />
        {/* PCB circuit traces */}
        <g fill="none" stroke="#22c55e" strokeOpacity="0.28" strokeWidth="1.3" strokeLinecap="round">
          <path d="M26 52 H78 L94 68 H120" />
          <path d="M26 88 H120" />
          <path d="M26 124 H78 L94 108 H120" />
          <path d="M210 68 H246 L264 50 H330" />
          <path d="M210 88 H330" />
          <path d="M210 108 H246 L264 126 H330" />
        </g>
        {/* Central Silicon Die / ELF Binary Core */}
        <g transform="translate(120 44)">
          <rect x="0" y="0" width="90" height="88" rx="14" fill="#0a1911" stroke="#4ade80" strokeWidth="1.7" />
          <rect x="12" y="12" width="66" height="64" rx="8" fill="#14532d" fillOpacity="0.32" stroke="#86efac" strokeOpacity="0.55" strokeWidth="1.1" />
          {/* Memory segment bars inside silicon core */}
          <rect x="20" y="21" width="50" height="8" rx="3" fill="#4ade80" fillOpacity="0.72" />
          <rect x="20" y="34" width="38" height="8" rx="3" fill="#fbbf24" fillOpacity="0.78" />
          <rect x="20" y="47" width="46" height="8" rx="3" fill="#38bdf8" fillOpacity="0.65" />
          <rect x="20" y="60" width="28" height="8" rx="3" fill="#fb7185" fillOpacity="0.7" />
        </g>
        {/* Right Call-Graph Constellation */}
        <g>
          <circle cx="286" cy="50" r="8" fill="#0c1f14" stroke="#86efac" strokeWidth="1.4" />
          <circle cx="312" cy="88" r="10" fill="#14532d" fillOpacity="0.65" stroke="#4ade80" strokeWidth="1.6" />
          <circle cx="286" cy="126" r="8" fill="#0c1f14" stroke="#fbbf24" strokeWidth="1.4" />
          <path d="M292 56 L306 80 M306 96 L292 120" stroke="#86efac" strokeOpacity="0.6" strokeWidth="1.3" />
          <circle cx="312" cy="88" r="3" fill="#dcfce7" />
        </g>
      </svg>
    ),
  },
  {
    id: "ai-infra-mcp-audit",
    category: "AI 安全",
    title: "AI 基础设施与 MCP 投毒体检",
    subtitle: "Ollama / vLLM / Dify 端口指纹 + SKILL.md / MCP 意图一致性安全扫描。",
    description:
      "直调 `aig_audit` 与 `cve_search_latest`，全面检测 Ollama、vLLM、Dify、ComfyUI 等 AI 服务暴露面与未授权接口，并审查本地或第三方 MCP 配置与 Skill 包是否存在隐藏提示词注入或越权外传行为。",
    recommendedMode: "solo",
    prompt:
      "对目标 AI 基础设施或本地 MCP/Skill 目录 [填写主机 IP 或本地路径] 执行 A.I.G 安全体检：1）调用 aig_audit 探测 AI 服务暴露面并检查 SKILL.md / mcp.json 意图一致性；2）联动 cve_search_latest 核查已知高危漏洞；3）输出风险分级清单与加固建议。",
    accent: "#06b6d4",
    tags: ["A.I.G", "Ollama / vLLM", "MCP 审计"],
    previewSvg: (
      <svg viewBox="0 0 360 176" className="w-full h-full" preserveAspectRatio="xMidYMid slice">
        <defs>
          <radialGradient id="sc-ai-bg" cx="50%" cy="46%" r="65%">
            <stop offset="0%" stopColor="#06b6d4" stopOpacity="0.26" />
            <stop offset="60%" stopColor="#0c1820" stopOpacity="0.96" />
            <stop offset="100%" stopColor="#070c11" />
          </radialGradient>
        </defs>
        <rect width="360" height="176" fill="url(#sc-ai-bg)" />
        {/* Neural MCP Mesh Connections */}
        <g stroke="#22d3ee" strokeOpacity="0.32" strokeWidth="1.3">
          <line x1="72" y1="52" x2="180" y2="88" />
          <line x1="72" y1="124" x2="180" y2="88" />
          <line x1="288" y1="52" x2="180" y2="88" />
          <line x1="288" y1="124" x2="180" y2="88" />
          <line x1="72" y1="52" x2="72" y2="124" strokeDasharray="3 3" />
          <line x1="288" y1="52" x2="288" y2="124" strokeDasharray="3 3" />
        </g>
        {/* Outer AI Service / MCP Nodes */}
        {[
          { cx: 72, cy: 52, color: "#38bdf8" },
          { cx: 72, cy: 124, color: "#a78bfa" },
          { cx: 288, cy: 52, color: "#34d399" },
          { cx: 288, cy: 124, color: "#fbbf24" },
        ].map((n, i) => (
          <g key={i}>
            <circle cx={n.cx} cy={n.cy} r="16" fill="#09151d" stroke={n.color} strokeOpacity="0.7" strokeWidth="1.4" />
            <circle cx={n.cx} cy={n.cy} r="5.5" fill={n.color} fillOpacity="0.88" />
          </g>
        ))}
        {/* Center A.I.G Hexagonal Guardian Shield */}
        <g transform="translate(180 88)">
          <circle cx="0" cy="0" r="46" fill="none" stroke="#22d3ee" strokeOpacity="0.22" strokeDasharray="4 4" />
          <path
            d="M0 -34 L30 -20 V4 C30 22, 16 34, 0 40 C-16 34, -30 22, -30 4 V-20 Z"
            fill="#0a222d"
            stroke="#22d3ee"
            strokeWidth="1.8"
          />
          <circle cx="0" cy="-2" r="10" fill="#06b6d4" fillOpacity="0.25" stroke="#67e8f9" strokeWidth="1.4" />
          <circle cx="0" cy="-2" r="3.5" fill="#ecfeff" />
          <path d="M-12 18 H12" stroke="#67e8f9" strokeOpacity="0.7" strokeWidth="1.5" strokeLinecap="round" />
        </g>
      </svg>
    ),
  },
  {
    id: "source-sast-supply-chain",
    category: "白盒与供应链",
    title: "源码仓库 SAST 与供应链漏洞排查",
    subtitle: "内置 Semgrep OWASP 静态扫描 + OSV / Trivy 依赖漏洞与修复优先级。",
    description:
      "面向本地项目或刚克隆的 Git 仓库，直接调用 `semgrep_scan` 进行零依赖 OWASP Top 10 白盒扫描，结合 `cve_search_latest` / `trivy-mcp` 检查第三方依赖组件漏洞，并按文件行号与原文摘录输出可执行修复方案。",
    recommendedMode: "master_worker",
    prompt:
      "对当前工作区源码仓库执行白盒 SAST 与供应链安全审计：1）先梳理技术栈与关键入口路由；2）调用 semgrep_scan 扫描认证、反序列化、模板渲染与 SQL 拼接风险；3）核查依赖清单中的已知 CVE 并按严重度输出带文件行号与修复建议的审计报告。",
    accent: "#f97316",
    tags: ["Semgrep SAST", "OSV / Trivy", "白盒审计"],
    previewSvg: (
      <svg viewBox="0 0 360 176" className="w-full h-full" preserveAspectRatio="xMidYMid slice">
        <defs>
          <radialGradient id="sc-sast-bg" cx="56%" cy="48%" r="65%">
            <stop offset="0%" stopColor="#f97316" stopOpacity="0.24" />
            <stop offset="60%" stopColor="#1b140f" stopOpacity="0.96" />
            <stop offset="100%" stopColor="#0d0a08" />
          </radialGradient>
        </defs>
        <rect width="360" height="176" fill="url(#sc-sast-bg)" />
        {/* Left stylized source code window */}
        <g transform="translate(30 30)">
          <rect x="0" y="0" width="152" height="116" rx="12" fill="#130f0c" stroke="#fb923c" strokeOpacity="0.55" strokeWidth="1.4" />
          <path d="M0 24 H152" stroke="#fb923c" strokeOpacity="0.25" />
          <circle cx="14" cy="12" r="2.6" fill="#fb7185" />
          <circle cx="24" cy="12" r="2.6" fill="#fbbf24" />
          <circle cx="34" cy="12" r="2.6" fill="#34d399" />
          {/* Abstract code syntax bars */}
          <rect x="16" y="38" width="54" height="6" rx="3" fill="#fdba74" fillOpacity="0.55" />
          <rect x="78" y="38" width="44" height="6" rx="3" fill="#94a3b8" fillOpacity="0.35" />
          <rect x="26" y="54" width="84" height="6" rx="3" fill="#94a3b8" fillOpacity="0.35" />
          {/* Highlighted vulnerable AST line */}
          <rect x="12" y="68" width="128" height="16" rx="5" fill="#ef4444" fillOpacity="0.18" stroke="#f87171" strokeOpacity="0.7" strokeWidth="1" />
          <rect x="26" y="73" width="68" height="6" rx="3" fill="#fca5a5" />
          <rect x="102" y="73" width="28" height="6" rx="3" fill="#fbbf24" />
          <rect x="16" y="96" width="62" height="6" rx="3" fill="#86efac" fillOpacity="0.55" />
        </g>
        {/* Right Dependency Supply-Chain Tree + Inspection Lens */}
        <g fill="none" stroke="#fdba74" strokeWidth="1.5" strokeLinecap="round">
          <path d="M182 76 C210 76, 214 54, 244 54" stroke="#f87171" />
          <path d="M182 76 C210 76, 214 114, 244 114" stroke="#34d399" strokeOpacity="0.75" />
          <path d="M262 54 L296 76 M262 114 L296 76" strokeOpacity="0.45" />
        </g>
        <g>
          <circle cx="254" cy="54" r="11" fill="#2b1212" stroke="#f87171" strokeWidth="1.6" />
          <circle cx="254" cy="54" r="4" fill="#fca5a5" />
          <circle cx="254" cy="114" r="11" fill="#0d2219" stroke="#34d399" strokeWidth="1.6" />
          <path d="M249 114 l3.5 3.5 6.5-7" stroke="#6ee7b7" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" fill="none" />
          {/* Magnifier lens over supply-chain root */}
          <circle cx="302" cy="80" r="18" fill="#1e150e" stroke="#fb923c" strokeWidth="1.8" />
          <circle cx="302" cy="80" r="9" fill="#f97316" fillOpacity="0.22" stroke="#fdba74" strokeWidth="1.2" />
          <line x1="315" y1="93" x2="332" y2="110" stroke="#fdba74" strokeWidth="2.8" strokeLinecap="round" />
        </g>
      </svg>
    ),
  },
];

interface PracticeGalleryViewProps {
  onBack: () => void;
  onUseScenario: (prompt: string, mode: "solo" | "master_worker" | "swarm") => void;
}

export const PracticeGalleryView: React.FC<PracticeGalleryViewProps> = ({
  onBack,
  onUseScenario,
}) => {
  const [selected, setSelected] = useState<PracticeScenarioItem | null>(null);

  return (
    <div className="w-full max-w-4xl mx-auto space-y-5">
      <div className="flex items-center justify-between">
        <button
          type="button"
          onClick={onBack}
          className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
        >
          <ArrowLeft className="w-3.5 h-3.5" />
          <span>返回</span>
        </button>
        <div className="text-right">
          <div className="text-sm font-semibold text-[var(--text-primary)] flex items-center justify-end gap-1.5">
            <Crosshair className="w-4 h-4 text-emerald-400" />
            <span>实战场景画廊（SCENARIOS）</span>
          </div>
          <div className="text-[11px] text-[var(--text-muted)]">
            选择一个高频攻防场景预览，点击「用这个例子」即可一键注入结构化提示词
          </div>
        </div>
      </div>

      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-4">
        {PRACTICE_SCENARIOS.map((sc) => (
          <button
            key={sc.id}
            type="button"
            onClick={() => setSelected(sc)}
            className="group rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] overflow-hidden text-left transition flex flex-col"
          >
            <div className="h-36 w-full overflow-hidden border-b border-[var(--border-subtle)] bg-[#0b0f14] relative">
              <div className="w-full h-full transition-transform duration-300 group-hover:scale-[1.03]">
                {sc.previewSvg}
              </div>
              <span className="absolute top-2.5 left-2.5 px-2.5 py-0.5 rounded-full bg-black/65 border border-white/10 text-[10px] font-medium text-zinc-100 backdrop-blur-md">
                {sc.category}
              </span>
            </div>
            <div className="p-4 space-y-1.5 flex-1 flex flex-col justify-between">
              <div className="space-y-1">
                <div className="text-[13.5px] font-semibold text-[var(--text-primary)] group-hover:text-white transition">
                  {sc.title}
                </div>
                <p className="text-[12px] text-[var(--text-secondary)] leading-relaxed line-clamp-2">
                  {sc.subtitle}
                </p>
              </div>
              <div className="flex flex-wrap gap-1.5 pt-2.5">
                {sc.tags.map((t) => (
                  <span
                    key={t}
                    className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] text-[var(--text-muted)]"
                  >
                    {t}
                  </span>
                ))}
              </div>
            </div>
          </button>
        ))}
      </div>

      {/* Centered Scenario Preview Modal */}
      {selected && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-sm px-4"
          onClick={() => setSelected(null)}
        >
          <div
            className="w-full max-w-xl rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden animate-popover-in"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="relative h-52 w-full bg-[#0b0f14] border-b border-[var(--border-subtle)]">
              {selected.previewSvg}
              <button
                type="button"
                onClick={() => setSelected(null)}
                className="absolute top-3 right-3 p-1.5 rounded-full bg-black/60 hover:bg-black/80 text-zinc-300 hover:text-white transition"
                aria-label="关闭预览"
              >
                <X className="w-4 h-4" />
              </button>
              <span className="absolute bottom-3 left-4 px-2.5 py-0.5 rounded-full bg-black/70 border border-white/15 text-[11px] text-zinc-100 backdrop-blur-md">
                {selected.category}
              </span>
            </div>
            <div className="p-5 space-y-3.5">
              <div>
                <h3 className="text-base font-semibold text-[var(--text-primary)]">
                  {selected.title}
                </h3>
                <p className="mt-1.5 text-xs text-[var(--text-secondary)] leading-relaxed">
                  {selected.description}
                </p>
              </div>
              <div className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-3 text-[11.5px] font-mono text-[var(--text-secondary)] leading-relaxed">
                {selected.prompt}
              </div>
              <div className="flex items-center justify-end gap-2 pt-1">
                <button
                  type="button"
                  onClick={() => setSelected(null)}
                  className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-xs text-[var(--text-secondary)] transition"
                >
                  取消
                </button>
                <button
                  type="button"
                  onClick={() => {
                    const p = selected.prompt;
                    const m = selected.recommendedMode;
                    setSelected(null);
                    onUseScenario(p, m);
                  }}
                  className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-emerald-500 hover:bg-emerald-400 text-zinc-950 text-xs font-semibold transition"
                >
                  <Check className="w-3.5 h-3.5" />
                  <span>用这个例子</span>
                </button>
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
