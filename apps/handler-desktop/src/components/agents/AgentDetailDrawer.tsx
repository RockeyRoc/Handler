import React, { useMemo, useState } from "react";
import { Bot, Check, RotateCcw, Save, Search, Trash2, X } from "lucide-react";
import type { AgentProfileDto } from "../../api/v080Rpc";
import { v080Rpc } from "../../api/v080Rpc";

const AVAILABLE_MCPS = [
  { name: "handler-egress-proxy", transport: "http" },
  { name: "scopesentry-mcp", transport: "http" },
  { name: "ghidra-headless", transport: "stdio" },
  { name: "playwright-browser", transport: "stdio" },
  { name: "nuclei-scanner", transport: "stdio" },
  { name: "bbot-recon", transport: "stdio" },
];

const AVAILABLE_TOOLS = [
  "bash",
  "probe_body_contract",
  "verify_timing",
  "http_replay",
  "kb_get",
  "kb_search",
  "kb_backfill",
  "graph_query",
  "dispatch",
];

const RUNTIME_VAR_CHIPS = ["{{target}}", "{{project}}", "{{mode}}", "{{skills}}", "{{mcps}}"];

export interface SkillOption {
  slug: string;
  name: string;
}

interface Props {
  agent: AgentProfileDto;
  skills: SkillOption[];
  onClose: () => void;
  onSaved: (updated: AgentProfileDto) => void;
  onDeleted: (slug: string) => void;
  onCloned: (created: AgentProfileDto) => void;
}

export const AgentDetailDrawer: React.FC<Props> = ({
  agent,
  skills,
  onClose,
  onSaved,
  onDeleted,
  onCloned,
}) => {
  const [tab, setTab] = useState<"prompt" | "wrapup" | "mcp" | "skills" | "tools">("prompt");
  const [name, setName] = useState(agent.name);
  const [summary, setSummary] = useState(agent.summary);
  const [modelBinding, setModelBinding] = useState(agent.model_binding || "");
  const [systemPrompt, setSystemPrompt] = useState(agent.system_prompt);
  const [wrapupPrompt, setWrapupPrompt] = useState(agent.wrapup_prompt);
  const [wrapupTurns, setWrapupTurns] = useState(agent.wrapup_max_turns);
  const [mcps, setMcps] = useState<string[]>(agent.mcp_servers);
  const [preloadedSkills, setPreloadedSkills] = useState<string[]>(agent.preloaded_skills);
  const [tools, setTools] = useState<string[]>(agent.allowed_tools);
  const [skillQuery, setSkillQuery] = useState("");
  const [previewText, setPreviewText] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const filteredSkills = useMemo(() => {
    const q = skillQuery.trim().toLowerCase();
    if (!q) return skills;
    return skills.filter(
      (s) => s.slug.toLowerCase().includes(q) || s.name.toLowerCase().includes(q),
    );
  }, [skills, skillQuery]);

  const toggleItem = (list: string[], val: string, setter: (v: string[]) => void) => {
    setter(list.includes(val) ? list.filter((x) => x !== val) : [...list, val]);
  };

  const handleSave = async () => {
    setBusy(true);
    try {
      const updated = await v080Rpc<AgentProfileDto>("agent/edit", {
        slug: agent.slug,
        patch: {
          name,
          summary,
          model_binding: modelBinding.trim() ? modelBinding.trim() : null,
          system_prompt: systemPrompt,
          wrapup_prompt: wrapupPrompt,
          wrapup_max_turns: wrapupTurns,
          mcp_servers: mcps,
          preloaded_skills: preloadedSkills,
          allowed_tools: tools,
        },
      });
      onSaved(updated);
    } finally {
      setBusy(false);
    }
  };

  const handleReset = async () => {
    setBusy(true);
    try {
      const restored = await v080Rpc<AgentProfileDto>("agent/reset", { slug: agent.slug });
      onSaved(restored);
    } finally {
      setBusy(false);
    }
  };

  const handleClone = async () => {
    const newSlug = `${agent.slug}-custom-${Date.now().toString().slice(-4)}`;
    setBusy(true);
    try {
      const created = await v080Rpc<AgentProfileDto>("agent/clone", {
        source_slug: agent.slug,
        new_slug: newSlug,
        new_name: `${agent.name} (自定义副本)`,
      });
      onCloned(created);
    } finally {
      setBusy(false);
    }
  };

  const handleDelete = async () => {
    if (agent.is_builtin) return;
    setBusy(true);
    try {
      await v080Rpc("agent/delete", { slug: agent.slug });
      onDeleted(agent.slug);
    } finally {
      setBusy(false);
    }
  };

  const handlePreview = async () => {
    const rendered = systemPrompt
      .replace(/\{\{target\}\}/g, "api.example.test")
      .replace(/\{\{project\}\}/g, "src-engagement")
      .replace(/\{\{mode\}\}/g, "src")
      .replace(/\{\{skills\}\}/g, preloadedSkills.join(", "))
      .replace(/\{\{mcps\}\}/g, mcps.join(", "));
    setPreviewText(rendered);
  };

  return (
    <div className="fixed inset-y-0 right-0 z-40 w-[560px] max-w-[92vw] bg-[var(--bg-canvas)] border-l border-[var(--border-strong)] shadow-2xl flex flex-col">
      <div className="px-5 py-4 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2">
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <Bot className="w-4 h-4 text-emerald-400 shrink-0" />
            <h3 className="text-sm font-semibold text-[var(--text-primary)] truncate">{agent.name}</h3>
            <span className="font-mono text-[11px] px-1.5 py-0.5 rounded bg-[var(--bg-card)] text-[var(--text-muted)]">
              {agent.slug}
            </span>
            <span
              className={`text-[10px] px-2 py-0.5 rounded-full ${
                agent.is_builtin
                  ? "bg-sky-500/15 text-sky-300 border border-sky-500/30"
                  : "bg-emerald-500/15 text-emerald-300 border border-emerald-500/30"
              }`}
            >
              {agent.is_builtin ? "系统内置" : "自定义"}
            </span>
            {agent.is_modified && (
              <span className="text-[10px] px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300">
                已修改 v{agent.current_version}
              </span>
            )}
          </div>
          <p className="text-[11px] text-[var(--text-muted)] mt-0.5">
            优先级：Agent 绑定模型 &gt; 任务/会话指定 &gt; 全局激活
          </p>
        </div>
        <button type="button" onClick={onClose} className="p-1.5 rounded-lg hover:bg-[var(--bg-card)]">
          <X className="w-4 h-4" />
        </button>
      </div>

      {/* 5-Tab Bar */}
      <div className="px-5 pt-2.5 flex items-center gap-1 border-b border-[var(--border-subtle)]">
        {[
          ["prompt", "配置与提示词"],
          ["wrapup", "收尾提示词"],
          ["mcp", `MCP (${mcps.length})`],
          ["skills", `技能 (${preloadedSkills.length})`],
          ["tools", `工具 (${tools.length})`],
        ].map(([k, lbl]) => (
          <button
            key={k}
            type="button"
            onClick={() => setTab(k as typeof tab)}
            className={`px-3 py-2 text-xs font-medium border-b-2 transition ${
              tab === k
                ? "border-emerald-400 text-[var(--text-primary)]"
                : "border-transparent text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            }`}
          >
            {lbl}
          </button>
        ))}
      </div>

      <div className="flex-1 overflow-y-auto p-5 space-y-4">
        {tab === "prompt" && (
          <>
            <div className="grid grid-cols-2 gap-3">
              <label className="space-y-1 text-xs">
                <span className="text-[var(--text-muted)]">显示名称</span>
                <input
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs"
                />
              </label>
              <label className="space-y-1 text-xs">
                <span className="text-[var(--text-muted)]">绑定模型（留空继承）</span>
                <input
                  value={modelBinding}
                  onChange={(e) => setModelBinding(e.target.value)}
                  placeholder="例如 claude-sonnet / deepseek-r1"
                  className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-mono"
                />
              </label>
            </div>

            <label className="block space-y-1 text-xs">
              <span className="text-[var(--text-muted)]">职责摘要</span>
              <input
                value={summary}
                onChange={(e) => setSummary(e.target.value)}
                className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs"
              />
            </label>

            <div className="space-y-1.5">
              <div className="flex items-center justify-between">
                <span className="text-xs text-[var(--text-muted)]">系统提示词（支持运行时变量）</span>
                <button
                  type="button"
                  onClick={() => void handlePreview()}
                  className="text-[11px] text-emerald-400 hover:underline"
                >
                  渲染预览
                </button>
              </div>
              <div className="flex flex-wrap gap-1.5">
                {RUNTIME_VAR_CHIPS.map((chip) => (
                  <button
                    key={chip}
                    type="button"
                    onClick={() => setSystemPrompt((p) => `${p} ${chip}`)}
                    className="px-2 py-0.5 rounded-full text-[10px] font-mono bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-emerald-400"
                  >
                    {chip}
                  </button>
                ))}
              </div>
              <textarea
                rows={7}
                value={systemPrompt}
                onChange={(e) => setSystemPrompt(e.target.value)}
                className="w-full p-3 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-mono leading-relaxed"
              />
              {previewText !== null && (
                <div className="p-3 rounded-xl bg-emerald-500/10 border border-emerald-500/30 text-[11px] font-mono whitespace-pre-wrap">
                  {previewText}
                </div>
              )}
            </div>

            {/* Version History */}
            <div className="space-y-1.5">
              <span className="text-xs text-[var(--text-muted)]">版本历史（点击回滚内容）</span>
              <div className="space-y-1">
                {agent.versions.map((v) => (
                  <button
                    key={v.version}
                    type="button"
                    onClick={() => {
                      setSystemPrompt(v.system_prompt);
                      setWrapupPrompt(v.wrapup_prompt);
                    }}
                    className="w-full flex items-center justify-between px-3 py-1.5 rounded-lg bg-[var(--bg-card)] hover:bg-[var(--bg-pill-hover)] text-xs text-left"
                  >
                    <span className="font-mono">{v.label}</span>
                    <span className="text-[10px] text-[var(--text-muted)]">{v.updated_at}</span>
                  </button>
                ))}
              </div>
            </div>
          </>
        )}

        {tab === "wrapup" && (
          <div className="space-y-3">
            <label className="block space-y-1 text-xs">
              <span className="text-[var(--text-muted)]">超时/轮次耗尽收尾轮次</span>
              <input
                type="number"
                min={1}
                max={6}
                value={wrapupTurns}
                onChange={(e) => setWrapupTurns(Number(e.target.value) || 2)}
                className="w-28 px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-mono"
              />
            </label>
            <label className="block space-y-1 text-xs">
              <span className="text-[var(--text-muted)]">收尾补写提示词</span>
              <textarea
                rows={6}
                value={wrapupPrompt}
                onChange={(e) => setWrapupPrompt(e.target.value)}
                className="w-full p-3 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-mono"
              />
            </label>
            <div className="p-3 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)]">
              <div className="font-semibold text-[var(--text-secondary)] mb-1">内置默认参考（只读）</div>
              在轮次或时间耗尽前，整理所有已验证证据、未测试攻击面（blocked_missing_auth / untested_at_finish）与下一步建议，禁止编造未验证发现。
            </div>
          </div>
        )}

        {tab === "mcp" && (
          <div className="space-y-2">
            {AVAILABLE_MCPS.map((m) => {
              const checked = mcps.includes(m.name);
              return (
                <button
                  key={m.name}
                  type="button"
                  onClick={() => toggleItem(mcps, m.name, setMcps)}
                  className={`w-full flex items-center justify-between px-3 py-2.5 rounded-xl border text-xs transition ${
                    checked
                      ? "bg-emerald-500/10 border-emerald-500/40 text-[var(--text-primary)]"
                      : "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-secondary)]"
                  }`}
                >
                  <span className="flex items-center gap-2 font-mono">
                    <span className="w-4 h-4 rounded flex items-center justify-center border border-[var(--border-strong)]">
                      {checked && <Check className="w-3 h-3 text-emerald-400" />}
                    </span>
                    {m.name}
                  </span>
                  <span className="text-[10px] font-mono px-2 py-0.5 rounded bg-[var(--bg-canvas)]">
                    {m.transport}
                  </span>
                </button>
              );
            })}
          </div>
        )}

        {tab === "skills" && (
          <div className="space-y-2.5">
            <div className="relative">
              <Search className="w-3.5 h-3.5 absolute left-3 top-2.5 text-[var(--text-muted)]" />
              <input
                value={skillQuery}
                onChange={(e) => setSkillQuery(e.target.value)}
                placeholder="搜索预载技能（中文名 / slug）..."
                className="w-full pl-8 pr-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs"
              />
            </div>
            <div className="max-h-[420px] overflow-y-auto space-y-1.5">
              {filteredSkills.map((s) => {
                const checked = preloadedSkills.includes(s.slug);
                return (
                  <button
                    key={s.slug}
                    type="button"
                    onClick={() => toggleItem(preloadedSkills, s.slug, setPreloadedSkills)}
                    className={`w-full flex items-center justify-between px-3 py-2 rounded-xl border text-xs transition ${
                      checked
                        ? "bg-emerald-500/10 border-emerald-500/40 text-[var(--text-primary)]"
                        : "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-secondary)]"
                    }`}
                  >
                    <span className="flex items-center gap-2 min-w-0">
                      <span className="w-4 h-4 rounded flex items-center justify-center border border-[var(--border-strong)] shrink-0">
                        {checked && <Check className="w-3 h-3 text-emerald-400" />}
                      </span>
                      <span className="truncate">{s.name}</span>
                    </span>
                    <span className="font-mono text-[10px] text-[var(--text-muted)] ml-2 shrink-0">
                      {s.slug}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>
        )}

        {tab === "tools" && (
          <div className="grid grid-cols-2 gap-2">
            {AVAILABLE_TOOLS.map((t) => {
              const checked = tools.includes(t);
              return (
                <button
                  key={t}
                  type="button"
                  onClick={() => toggleItem(tools, t, setTools)}
                  className={`flex items-center gap-2 px-3 py-2 rounded-xl border text-xs font-mono transition ${
                    checked
                      ? "bg-emerald-500/10 border-emerald-500/40 text-[var(--text-primary)]"
                      : "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-secondary)]"
                  }`}
                >
                  <span className="w-4 h-4 rounded flex items-center justify-center border border-[var(--border-strong)]">
                    {checked && <Check className="w-3 h-3 text-emerald-400" />}
                  </span>
                  {t}
                </button>
              );
            })}
          </div>
        )}
      </div>

      {/* Footer Actions */}
      <div className="px-5 py-3 border-t border-[var(--border-subtle)] flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          {agent.is_builtin ? (
            <>
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleReset()}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-[var(--bg-card)] hover:bg-[var(--bg-pill-hover)] text-xs"
              >
                <RotateCcw className="w-3.5 h-3.5" />
                恢复默认
              </button>
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleClone()}
                className="px-3 py-1.5 rounded-lg bg-[var(--bg-card)] hover:bg-[var(--bg-pill-hover)] text-xs"
              >
                克隆为自定义
              </button>
            </>
          ) : (
            <button
              type="button"
              disabled={busy}
              onClick={() => void handleDelete()}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-rose-500/15 text-rose-300 hover:bg-rose-500/25 text-xs"
            >
              <Trash2 className="w-3.5 h-3.5" />
              删除自定义
            </button>
          )}
        </div>
        <button
          type="button"
          disabled={busy}
          onClick={() => void handleSave()}
          className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-lg bg-emerald-500 text-black font-semibold text-xs hover:bg-emerald-400 disabled:opacity-50"
        >
          <Save className="w-3.5 h-3.5" />
          保存配置
        </button>
      </div>
    </div>
  );
};
