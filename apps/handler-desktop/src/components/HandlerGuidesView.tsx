import React, { useState } from "react";
import { ArrowLeft, Compass, Cpu, ShieldCheck, Wrench, X } from "lucide-react";

interface GuideCardSpec {
  id: string;
  title: string;
  subtitle: string;
  icon: React.ReactNode;
  accent: string;
  rows: { badge: string; title: string; detail: string }[];
  illustration: React.ReactNode;
}

const GUIDE_CARDS: GuideCardSpec[] = [
  {
    id: "arsenal-mcp",
    title: "认识 Handler 武器库与 MCP 总线",
    subtitle: "15 工具原生 Rust Kali、五源实时 CVE、CyberChef 自动解码与指纹驱动 Skill。",
    icon: <Wrench className="w-4 h-4 text-emerald-400" />,
    accent: "emerald",
    rows: [
      {
        badge: "原生快路径",
        title: "kali-mcp 15 工具 + 9 大一级直调跨服 MCP",
        detail:
          "HTTP 重放与指纹探测在 Rust 内存连接池直出（<300ms）；cyberchef_magic、cve_search_latest、memory_search、kb_search、osint_recon、aig_audit、semgrep_scan 无需二次发现即可直调。",
      },
      {
        badge: "五源联邦",
        title: "cve-mcp 实时最新漏洞情报（15 分钟短缓存）",
        detail:
          "并发聚合官方 cvelistV5、OSV.dev、GitHub Advisory (GHSA)、CISA KEV/FIRST EPSS 与 NVD 2.0，破解 Day-0 与当年最新 CVE 查不到的滞后难题。",
      },
      {
        badge: "自动路由",
        title: "SkillRouter (<2ms) + 商店多文件完整适配",
        detail:
          "15 套工业级多资产核心技能 + 全量 48 套触发规则 + 商店第三方 Skill 全目录递归拉取与 WSL 路径自动映射，命中指纹即自动激活。",
      },
    ],
    illustration: (
      <svg viewBox="0 0 260 96" className="w-64 h-24 mx-auto">
        <rect x="8" y="14" width="70" height="68" rx="10" fill="#0f1f1a" stroke="#10b981" strokeWidth="1.4" />
        <text x="43" y="45" textAnchor="middle" fill="#6ee7b7" fontSize="10" fontFamily="monospace">kali-mcp</text>
        <text x="43" y="61" textAnchor="middle" fill="#94a3b8" fontSize="8.5" fontFamily="monospace">15 tools</text>
        <rect x="95" y="14" width="70" height="68" rx="10" fill="#171929" stroke="#6366f1" strokeWidth="1.4" />
        <text x="130" y="45" textAnchor="middle" fill="#c7d2fe" fontSize="10" fontFamily="monospace">9 First-Class</text>
        <text x="130" y="61" textAnchor="middle" fill="#94a3b8" fontSize="8.5" fontFamily="monospace">MCP Bus</text>
        <rect x="182" y="14" width="70" height="68" rx="10" fill="#1f1726" stroke="#c084fc" strokeWidth="1.4" />
        <text x="217" y="45" textAnchor="middle" fill="#e9d5ff" fontSize="10" fontFamily="monospace">SkillRouter</text>
        <text x="217" y="61" textAnchor="middle" fill="#94a3b8" fontSize="8.5" fontFamily="monospace">&lt;2ms Auto</text>
        <path d="M78 48 L95 48 M165 48 L182 48" stroke="#64748b" strokeWidth="1.5" />
      </svg>
    ),
  },
  {
    id: "routing-orchestration",
    title: "认识路由组与多智能体编排",
    subtitle: "legion / judge / local 三档分层路由，与单兵 / 主从 / 集群克制并发边界。",
    icon: <Cpu className="w-4 h-4 text-indigo-400" />,
    accent: "indigo",
    rows: [
      {
        badge: "legion",
        title: "军团路由组（指挥官 + 执行兵分层提效）",
        detail:
          "主指挥官负责全局规划、证据融合与关键突破，执行兵并发处理独立子面；主从模式默认上限 3 路并发，集群模式默认 5 路（最高 8 路），并内置 502/503/429 目标背压保护。",
      },
      {
        badge: "judge",
        title: "独立裁决路由组（fork_turns = none 零偏见）",
        detail:
          "专门承接 Track-A/Track-B JEV 独立裁决，与进攻上下文完全隔离，杜绝进攻模型自导自演确认误报。",
      },
      {
        badge: "local",
        title: "本地离线路由组（内网隐私与断网兜底）",
        detail:
          "面向断网/涉密内网环境，直连本地 Ollama / vLLM 推理服务与离线知识库/Shared Memory，实现 100% 零外联运行。",
      },
    ],
    illustration: (
      <svg viewBox="0 0 260 96" className="w-64 h-24 mx-auto">
        <rect x="12" y="10" width="236" height="22" rx="6" fill="#1e1b4b" stroke="#818cf8" />
        <text x="130" y="25" textAnchor="middle" fill="#e0e7ff" fontSize="9.5" fontFamily="monospace">legion · Commander + &lt;=3 Workers</text>
        <rect x="12" y="38" width="236" height="22" rx="6" fill="#064e3b" stroke="#34d399" />
        <text x="130" y="53" textAnchor="middle" fill="#d1fae5" fontSize="9.5" fontFamily="monospace">judge · Independent JEV (fork=none)</text>
        <rect x="12" y="66" width="236" height="22" rx="6" fill="#1e293b" stroke="#64748b" />
        <text x="130" y="81" textAnchor="middle" fill="#cbd5e1" fontSize="9.5" fontFamily="monospace">local · Air-Gapped Privacy Fallback</text>
      </svg>
    ),
  },
  {
    id: "jev-motivation-graph",
    title: "认识 JEV 零薛定谔取证与动机图",
    subtitle: "四态互斥流转、SHA-256 证据锁定、原文锚点防幻觉与完整 Writeup 导出。",
    icon: <ShieldCheck className="w-4 h-4 text-amber-400" />,
    accent: "amber",
    rows: [
      {
        badge: "四态互斥",
        title: "原始线索 (Raw) → 待复核 (Verify) → 已核验 / 已过期",
        detail:
          "所有能力与发现共享单一数据源，严格满足 Total = 已核验 + 待复核 + 已过期 + 原始线索；Raw 草稿禁止污染动机图与长期记忆。",
      },
      {
        badge: "前后双锁",
        title: "反间接提示词注入 + Rust 原文逐字锚定硬校验",
        detail:
          "Pre-JEV 将靶标响应封装在 <untrusted_target_artifact sha256=...> 数据块防止注入；Post-JEV 由 Rust 后端逐字核验 evidence_quotes，编造即驳回。",
      },
      {
        badge: "记忆闭环",
        title: "内置 Rust memory-mcp 三段宽松检索 + 战果自动写回",
        detail:
          "仅将经 JEV 确认的 Confirmed 战果自动凝练为带 [[slug]] 双向图的长期记忆节点，实现跨任务经验复用且零投毒。",
      },
    ],
    illustration: (
      <svg viewBox="0 0 260 96" className="w-64 h-24 mx-auto">
        <rect x="8" y="30" width="52" height="36" rx="8" fill="#27272a" stroke="#71717a" />
        <text x="34" y="52" textAnchor="middle" fill="#d4d4d8" fontSize="9.5" fontFamily="monospace">Raw</text>
        <rect x="74" y="30" width="56" height="36" rx="8" fill="#451a03" stroke="#f59e0b" />
        <text x="102" y="52" textAnchor="middle" fill="#fde68a" fontSize="9.5" fontFamily="monospace">Verify</text>
        <rect x="144" y="14" width="106" height="30" rx="8" fill="#064e3b" stroke="#10b981" />
        <text x="197" y="33" textAnchor="middle" fill="#a7f3d0" fontSize="9.5" fontFamily="monospace">Confirmed ✓</text>
        <rect x="144" y="52" width="106" height="30" rx="8" fill="#4c0519" stroke="#f43f5e" />
        <text x="197" y="71" textAnchor="middle" fill="#fecdd3" fontSize="9.5" fontFamily="monospace">Stale (Hash)</text>
        <path d="M60 48 L74 48 M130 42 L144 30 M130 54 L144 66" stroke="#94a3b8" strokeWidth="1.4" />
      </svg>
    ),
  },
];

interface HandlerGuidesViewProps {
  onBack: () => void;
}

export const HandlerGuidesView: React.FC<HandlerGuidesViewProps> = ({ onBack }) => {
  const [activeGuide, setActiveGuide] = useState<GuideCardSpec | null>(null);

  return (
    <div className="w-full max-w-3xl mx-auto space-y-6">
      <div className="flex items-center justify-between">
        <button
          type="button"
          onClick={onBack}
          className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
        >
          <ArrowLeft className="w-3.5 h-3.5" />
          <span>返回</span>
        </button>
        <span className="text-[11px] font-mono uppercase tracking-wider text-[var(--text-muted)]">
          GUIDES · Handler v0.9.15
        </span>
      </div>

      {/* Compass-style Hero Illustration */}
      <div className="text-center space-y-2.5 pt-1">
        <div className="w-14 h-14 mx-auto rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-center shadow-inner">
          <Compass className="w-7 h-7 text-indigo-400" />
        </div>
        <h2 className="text-xl font-semibold text-[var(--text-primary)]">
          Handler 三大核心能力指南
        </h2>
        <p className="text-xs text-[var(--text-secondary)] max-w-md mx-auto leading-relaxed">
          快速掌握原生多 MCP 武器库、三档路由多智能体编排与零幻觉 JEV 证据闭环。
        </p>
      </div>

      {/* 3 Guide Cards */}
      <div className="grid grid-cols-1 md:grid-cols-3 gap-3.5">
        {GUIDE_CARDS.map((card) => (
          <button
            key={card.id}
            type="button"
            onClick={() => setActiveGuide(card)}
            className="p-4 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-left transition flex flex-col justify-between space-y-3 min-h-[158px]"
          >
            <div className="w-9 h-9 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-center">
              {card.icon}
            </div>
            <div className="space-y-1.5">
              <div className="text-[13px] font-semibold text-[var(--text-primary)]">
                {card.title}
              </div>
              <p className="text-[11.5px] text-[var(--text-secondary)] leading-relaxed">
                {card.subtitle}
              </p>
            </div>
          </button>
        ))}
      </div>

      {/* Centered Guide Detail Modal */}
      {activeGuide && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-sm px-4"
          onClick={() => setActiveGuide(null)}
        >
          <div
            className="w-full max-w-lg rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-5 space-y-4 animate-popover-in"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start justify-between gap-3">
              <div className="space-y-1">
                <h3 className="text-base font-semibold text-[var(--text-primary)]">
                  {activeGuide.title}
                </h3>
                <p className="text-xs text-[var(--text-secondary)]">{activeGuide.subtitle}</p>
              </div>
              <button
                type="button"
                onClick={() => setActiveGuide(null)}
                className="p-1 rounded-lg hover:bg-[var(--bg-card)] text-[var(--text-muted)]"
                aria-label="关闭指南"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)]">
              {activeGuide.illustration}
            </div>

            <div className="space-y-2.5">
              {activeGuide.rows.map((row) => (
                <div
                  key={row.badge}
                  className="p-3 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-1"
                >
                  <div className="flex items-center gap-2">
                    <span className="px-2 py-0.5 rounded-full bg-indigo-500/15 border border-indigo-500/30 text-[10px] font-mono text-indigo-300">
                      {row.badge}
                    </span>
                    <span className="text-xs font-semibold text-[var(--text-primary)]">
                      {row.title}
                    </span>
                  </div>
                  <p className="text-[11.5px] text-[var(--text-secondary)] leading-relaxed">
                    {row.detail}
                  </p>
                </div>
              ))}
            </div>

            <div className="flex justify-end pt-1">
              <button
                type="button"
                onClick={() => setActiveGuide(null)}
                className="px-5 py-1.5 rounded-full bg-[var(--text-primary)] text-[var(--bg-canvas)] text-xs font-semibold hover:opacity-90 transition"
              >
                知道了
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
