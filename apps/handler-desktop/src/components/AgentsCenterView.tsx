import React, { useCallback, useEffect, useMemo, useState } from "react";
import { Bot, Plus, RefreshCw, Shield } from "lucide-react";
import type { AgentProfileDto } from "../api/v080Rpc";
import { v080Rpc } from "../api/v080Rpc";
import { AgentDetailDrawer, type SkillOption } from "./agents/AgentDetailDrawer";
import { CreateAgentModal } from "./agents/CreateAgentModal";

const ARTEX_23_SKILL_OPTIONS: SkillOption[] = [
  { slug: "ad-network-audit", name: "AD 内网域控审计" },
  { slug: "ai-app-security", name: "AI 应用安全审计" },
  { slug: "android-device", name: "Android 真机调试" },
  { slug: "android-surface", name: "Android 攻击面测绘" },
  { slug: "api-recon", name: "API 深度测绘" },
  { slug: "api-security", name: "API 业务逻辑与鉴权审计" },
  { slug: "bbot-recon", name: "BBOT 自动化资产侦察" },
  { slug: "binary-security-review", name: "二进制安全审查" },
  { slug: "cloud-k8s-audit", name: "云原生与 K8s 审计" },
  { slug: "codeaudit", name: "白盒源码审计" },
  { slug: "edr-compat-path-re", name: "EDR 兼容性逆向分析" },
  { slug: "electron-fuses", name: "Electron Fuses 审查" },
  { slug: "finding-evidence", name: "漏洞证据链与 JEV 归档" },
  { slug: "ghidra", name: "Ghidra 无头反编译" },
  { slug: "greybox-source", name: "灰盒源码联合分析" },
  { slug: "gsc-sast", name: "GSC 静态分析" },
  { slug: "homoglyph", name: "Unicode 同形字解析测试" },
  { slug: "nuclei-scan", name: "Nuclei 精准探测" },
  { slug: "patch-diff", name: "安全补丁差分定位" },
  { slug: "playwright-cli", name: "Playwright 浏览器联动" },
  { slug: "rea", name: "REA 逆向工程辅助" },
  { slug: "scopesentry", name: "ScopeSentry 企业资产同步" },
  { slug: "third-party-code-review", name: "第三方组件安全评审" },
  { slug: "writeup-human-craft", name: "人类级漏洞报告交付" },
];

export const AgentsCenterView: React.FC = () => {
  const [agents, setAgents] = useState<AgentProfileDto[]>([]);
  const [filter, setFilter] = useState<"all" | "builtin" | "custom">("all");
  const [selected, setSelected] = useState<AgentProfileDto | null>(null);
  const [createOpen, setCreateOpen] = useState(false);
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const list = await v080Rpc<AgentProfileDto[]>("agent/list", {});
      setAgents(list);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const visible = useMemo(() => {
    if (filter === "builtin") return agents.filter((a) => a.is_builtin);
    if (filter === "custom") return agents.filter((a) => !a.is_builtin);
    return agents;
  }, [agents, filter]);

  const builtinCount = agents.filter((a) => a.is_builtin).length;
  const customCount = agents.filter((a) => !a.is_builtin).length;

  return (
    <div className="flex-1 h-full flex flex-col overflow-hidden bg-[var(--bg-canvas)]">
      {/* Header */}
      <div className="px-6 py-4 border-b border-[var(--border-subtle)] flex items-center justify-between gap-4">
        <div>
          <div className="flex items-center gap-2">
            <h1 className="text-base font-semibold text-[var(--text-primary)]">智能体中心</h1>
            <span className="text-[11px] font-mono px-2 py-0.5 rounded-full bg-[var(--bg-card)] text-[var(--text-secondary)]">
              内置 {builtinCount} · 自定义 {customCount}
            </span>
          </div>
          <p className="text-xs text-[var(--text-muted)] mt-0.5">
            全部 13 个系统内置角色防误删保护（支持 Overlay 覆写与一键恢复默认），可绑定 MCP 与预载 ARTEX 23 项实战技能
          </p>
        </div>

        <div className="flex items-center gap-2">
          <div className="flex items-center rounded-full bg-[var(--bg-card)] p-0.5 border border-[var(--border-subtle)] text-xs">
            {[
              ["all", `全部 (${agents.length})`],
              ["builtin", `系统内置 (${builtinCount})`],
              ["custom", `自定义 (${customCount})`],
            ].map(([k, lbl]) => (
              <button
                key={k}
                type="button"
                onClick={() => setFilter(k as typeof filter)}
                className={`px-3 py-1 rounded-full transition ${
                  filter === k
                    ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-medium"
                    : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                {lbl}
              </button>
            ))}
          </div>

          <button
            type="button"
            onClick={() => void load()}
            className="p-2 rounded-lg bg-[var(--bg-card)] hover:bg-[var(--bg-pill-hover)]"
            title="刷新"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
          </button>

          <button
            type="button"
            onClick={() => setCreateOpen(true)}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-emerald-500 text-black text-xs font-semibold hover:bg-emerald-400"
          >
            <Plus className="w-3.5 h-3.5" />
            创建智能体
          </button>
        </div>
      </div>

      {/* Cards Grid */}
      <div className="flex-1 overflow-y-auto p-6">
        <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-3.5">
          {visible.map((agent) => (
            <button
              key={agent.slug}
              type="button"
              onClick={() => setSelected(agent)}
              className="text-left p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-emerald-500/40 transition flex flex-col gap-2.5"
            >
              <div className="flex items-start justify-between gap-2">
                <div className="flex items-center gap-2 min-w-0">
                  <span className="w-8 h-8 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-center shrink-0">
                    {agent.is_builtin ? (
                      <Shield className="w-4 h-4 text-sky-400" />
                    ) : (
                      <Bot className="w-4 h-4 text-emerald-400" />
                    )}
                  </span>
                  <div className="min-w-0">
                    <div className="text-xs font-semibold text-[var(--text-primary)] truncate">
                      {agent.name}
                    </div>
                    <div className="text-[10px] font-mono text-[var(--text-muted)] truncate">
                      {agent.slug}
                    </div>
                  </div>
                </div>
                <div className="flex items-center gap-1 shrink-0">
                  <span
                    className={`text-[10px] px-2 py-0.5 rounded-full ${
                      agent.is_builtin
                        ? "bg-sky-500/15 text-sky-300"
                        : "bg-emerald-500/15 text-emerald-300"
                    }`}
                  >
                    {agent.is_builtin ? "系统内置" : "自定义"}
                  </span>
                  {agent.is_modified && (
                    <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-amber-500/15 text-amber-300">
                      已修改
                    </span>
                  )}
                </div>
              </div>

              <p className="text-[11px] text-[var(--text-secondary)] line-clamp-2 leading-relaxed">
                {agent.summary}
              </p>

              <div className="mt-auto pt-2 border-t border-[var(--border-subtle)] flex items-center justify-between text-[10px] font-mono text-[var(--text-muted)]">
                <span>
                  MCP {agent.mcp_servers.length} · 技能 {agent.preloaded_skills.length} · 工具{" "}
                  {agent.allowed_tools.length}
                </span>
                <span>v{agent.current_version}</span>
              </div>
            </button>
          ))}
        </div>
      </div>

      {selected && (
        <AgentDetailDrawer
          key={selected.slug + ":" + selected.current_version}
          agent={selected}
          skills={ARTEX_23_SKILL_OPTIONS}
          onClose={() => setSelected(null)}
          onSaved={(u) => {
            setSelected(u);
            void load();
          }}
          onDeleted={() => {
            setSelected(null);
            void load();
          }}
          onCloned={(c) => {
            setSelected(c);
            void load();
          }}
        />
      )}

      <CreateAgentModal
        open={createOpen}
        skills={ARTEX_23_SKILL_OPTIONS}
        onClose={() => setCreateOpen(false)}
        onCreated={(c) => {
          setSelected(c);
          void load();
        }}
      />
    </div>
  );
};
