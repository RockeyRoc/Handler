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
      <svg viewBox="0 0 320 140" className="w-full h-full">
        <rect width="320" height="140" fill="#0d131a" />
        <g stroke="#10b981" strokeOpacity="0.25" strokeWidth="1">
          <line x1="20" y1="32" x2="300" y2="32" />
          <line x1="20" y1="72" x2="300" y2="72" />
          <line x1="20" y1="112" x2="300" y2="112" />
        </g>
        <rect x="22" y="18" width="96" height="34" rx="8" fill="#111b24" stroke="#10b981" strokeWidth="1.5" />
        <text x="70" y="39" textAnchor="middle" fill="#a7f3d0" fontSize="10" fontFamily="monospace">/actuator/env</text>
        <rect x="142" y="18" width="76" height="34" rx="8" fill="#111b24" stroke="#38bdf8" strokeWidth="1.2" />
        <text x="180" y="39" textAnchor="middle" fill="#bae6fd" fontSize="10" fontFamily="monospace">CVE-2026</text>
        <rect x="236" y="18" width="64" height="34" rx="8" fill="#064e3b" stroke="#34d399" strokeWidth="1.5" />
        <text x="268" y="39" textAnchor="middle" fill="#ecfdf5" fontSize="10" fontFamily="monospace">JEV ✓</text>
        <path d="M118 35 L142 35 M218 35 L236 35" stroke="#34d399" strokeWidth="1.6" />
        <rect x="22" y="68" width="278" height="54" rx="8" fill="#0f172a" stroke="#1e293b" />
        <text x="34" y="88" fill="#6ee7b7" fontSize="9.5" fontFamily="monospace">GET /actuator/health -&gt; 200 OK (184ms)</text>
        <text x="34" y="106" fill="#94a3b8" fontSize="9.5" fontFamily="monospace">sha256: 9f4c2a1b... · Skill: attack-surface-mapper</text>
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
      <svg viewBox="0 0 320 140" className="w-full h-full">
        <rect width="320" height="140" fill="#10111c" />
        <rect x="20" y="18" width="128" height="44" rx="8" fill="#181a2c" stroke="#6366f1" strokeWidth="1.4" />
        <text x="32" y="36" fill="#c7d2fe" fontSize="10" fontFamily="monospace">SkillRouter 自动激活</text>
        <text x="32" y="52" fill="#818cf8" fontSize="9" fontFamily="monospace">ctf-fast-triage</text>
        <rect x="164" y="18" width="136" height="44" rx="8" fill="#181a2c" stroke="#f59e0b" strokeWidth="1.4" />
        <text x="176" y="36" fill="#fde68a" fontSize="10" fontFamily="monospace">cyberchef_magic</text>
        <text x="176" y="52" fill="#fbbf24" fontSize="9" fontFamily="monospace">JWT / Base64 / Hex</text>
        <rect x="20" y="76" width="280" height="46" rx="8" fill="#0f172a" stroke="#312e81" />
        <text x="32" y="96" fill="#34d399" fontSize="10" fontFamily="monospace">FLAG CAPTURED · Verified by JEV</text>
        <text x="32" y="112" fill="#94a3b8" fontSize="9" fontFamily="monospace">Backpressure: Healthy (3-way cap · 0x 502)</text>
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
      <svg viewBox="0 0 320 140" className="w-full h-full">
        <rect width="320" height="140" fill="#0c1518" />
        <rect x="20" y="20" width="280" height="100" rx="8" fill="#0f1e22" stroke="#14b8a6" strokeOpacity="0.5" />
        <text x="34" y="40" fill="#99f6e4" fontSize="10" fontFamily="monospace">ENDPOINT             ROLE-A   ROLE-B   DIFF</text>
        <line x1="30" y1="48" x2="290" y2="48" stroke="#134e4a" />
        <text x="34" y="66" fill="#e2e8f0" fontSize="9.5" fontFamily="monospace">/api/v1/orders/1042   200      403     SAFE</text>
        <text x="34" y="86" fill="#fca5a5" fontSize="9.5" fontFamily="monospace">/api/v1/export/1042   200      200     VERIFY</text>
        <text x="34" y="106" fill="#6ee7b7" fontSize="9.5" fontFamily="monospace">/api/v1/profile/me    200      401     SAFE</text>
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
      <svg viewBox="0 0 320 140" className="w-full h-full">
        <rect width="320" height="140" fill="#0d1410" />
        <rect x="20" y="18" width="132" height="104" rx="8" fill="#111d16" stroke="#22c55e" strokeOpacity="0.55" />
        <text x="32" y="38" fill="#86efac" fontSize="10" fontFamily="monospace">ELF / APK TRIAGE</text>
        <text x="32" y="58" fill="#d1fae5" fontSize="9" fontFamily="monospace">ARCH:   x86_64</text>
        <text x="32" y="74" fill="#fde68a" fontSize="9" fontFamily="monospace">PIE:    Disabled</text>
        <text x="32" y="90" fill="#d1fae5" fontSize="9" fontFamily="monospace">NX:     Enabled</text>
        <text x="32" y="106" fill="#fda4af" fontSize="9" fontFamily="monospace">RELRO:  Partial</text>
        <rect x="166" y="18" width="134" height="104" rx="8" fill="#111d16" stroke="#1e293b" />
        <text x="178" y="38" fill="#93c5fd" fontSize="10" fontFamily="monospace">0x4011a0 &lt;main&gt;</text>
        <text x="178" y="58" fill="#94a3b8" fontSize="9" fontFamily="monospace">push rbp</text>
        <text x="178" y="74" fill="#94a3b8" fontSize="9" fontFamily="monospace">mov  rbp, rsp</text>
        <text x="178" y="90" fill="#fbbf24" fontSize="9" fontFamily="monospace">call check_auth</text>
        <text x="178" y="106" fill="#94a3b8" fontSize="9" fontFamily="monospace">leave; ret</text>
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
      <svg viewBox="0 0 320 140" className="w-full h-full">
        <rect width="320" height="140" fill="#0b151a" />
        <rect x="20" y="20" width="280" height="44" rx="8" fill="#10212b" stroke="#06b6d4" strokeWidth="1.4" />
        <text x="34" y="39" fill="#67e8f9" fontSize="10" fontFamily="monospace">aig_audit · AI-Infra &amp; Skill Intent Guard</text>
        <text x="34" y="54" fill="#94a3b8" fontSize="9" fontFamily="monospace">Ollama:11434 · vLLM:8000 · ComfyUI:8188 · MCP</text>
        <rect x="20" y="76" width="134" height="44" rx="8" fill="#0f172a" stroke="#164e63" />
        <text x="32" y="96" fill="#34d399" fontSize="9.5" fontFamily="monospace">SKILL.md Intent: PASS</text>
        <text x="32" y="111" fill="#94a3b8" fontSize="8.5" fontFamily="monospace">0 hidden directives</text>
        <rect x="166" y="76" width="134" height="44" rx="8" fill="#0f172a" stroke="#7c2d12" />
        <text x="178" y="96" fill="#fdba74" fontSize="9.5" fontFamily="monospace">CVE Federation</text>
        <text x="178" y="111" fill="#94a3b8" fontSize="8.5" fontFamily="monospace">cvelistV5 + OSV + KEV</text>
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
      <svg viewBox="0 0 320 140" className="w-full h-full">
        <rect width="320" height="140" fill="#17110d" />
        <rect x="20" y="18" width="280" height="104" rx="8" fill="#1e1611" stroke="#f97316" strokeOpacity="0.5" />
        <text x="34" y="38" fill="#fdba74" fontSize="10" fontFamily="monospace">semgrep_scan · OWASP Top 10 + OSV</text>
        <line x1="30" y1="46" x2="290" y2="46" stroke="#431407" />
        <text x="34" y="66" fill="#fca5a5" fontSize="9.5" fontFamily="monospace">[HIGH] src/auth/jwt.py:42  alg=none accepted</text>
        <text x="34" y="84" fill="#fde68a" fontSize="9.5" fontFamily="monospace">[MED]  src/api/dl.py:88   path traversal check</text>
        <text x="34" y="104" fill="#86efac" fontSize="9.5" fontFamily="monospace">[DEPS] OSV + GHSA + KEV checked (15m TTL)</text>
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

      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3.5">
        {PRACTICE_SCENARIOS.map((sc) => (
          <button
            key={sc.id}
            type="button"
            onClick={() => setSelected(sc)}
            className="group rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] overflow-hidden text-left transition flex flex-col"
          >
            <div className="h-32 w-full overflow-hidden border-b border-[var(--border-subtle)] bg-[#0b0f14] relative">
              {sc.previewSvg}
              <span className="absolute top-2 left-2 px-2 py-0.5 rounded-full bg-black/65 border border-white/10 text-[10px] text-zinc-200 backdrop-blur-sm">
                {sc.category}
              </span>
            </div>
            <div className="p-3.5 space-y-1.5 flex-1 flex flex-col justify-between">
              <div className="space-y-1">
                <div className="text-[13px] font-semibold text-[var(--text-primary)] group-hover:text-white transition">
                  {sc.title}
                </div>
                <p className="text-[11.5px] text-[var(--text-secondary)] leading-relaxed line-clamp-2">
                  {sc.subtitle}
                </p>
              </div>
              <div className="flex flex-wrap gap-1 pt-2">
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
            <div className="relative h-48 w-full bg-[#0b0f14] border-b border-[var(--border-subtle)]">
              {selected.previewSvg}
              <button
                type="button"
                onClick={() => setSelected(null)}
                className="absolute top-3 right-3 p-1.5 rounded-full bg-black/60 hover:bg-black/80 text-zinc-300 hover:text-white transition"
                aria-label="关闭预览"
              >
                <X className="w-4 h-4" />
              </button>
              <span className="absolute bottom-3 left-4 px-2.5 py-0.5 rounded-full bg-black/70 border border-white/15 text-[11px] text-zinc-100">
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
