import React, { useMemo, useState } from "react";
import { Check, Search, X } from "lucide-react";
import type { AgentProfileDto } from "../../api/v080Rpc";
import { v080Rpc } from "../../api/v080Rpc";
import { AgentRoleLogo, ICON_KEY_MAP } from "./AgentRoleLogo";
import type { McpOption, SkillOption, ToolOption } from "./AgentDetailDrawer";

const ICON_KEYS = Object.keys(ICON_KEY_MAP);

interface Props {
  open: boolean;
  skills: SkillOption[];
  mcpsList: McpOption[];
  toolsList: ToolOption[];
  onClose: () => void;
  onCreated: (agent: AgentProfileDto) => void;
}

export const CreateAgentModal: React.FC<Props> = ({
  open,
  skills,
  mcpsList,
  toolsList,
  onClose,
  onCreated,
}) => {
  const [slug, setSlug] = useState("");
  const [name, setName] = useState("");
  const [icon, setIcon] = useState("cpu");
  const [summary, setSummary] = useState("");
  const [systemPrompt, setSystemPrompt] = useState(
    "你是一个专职安全审计智能体，所有结论必须绑定原始流量或复现证据。",
  );
  const [mcps, setMcps] = useState<string[]>(["kali-mcp", "kb", "memory"]);
  const [selectedSkills, setSelectedSkills] = useState<string[]>(["api-recon", "finding-evidence"]);
  const [selectedTools, setSelectedTools] = useState<string[]>([
    "run_shell",
    "Read",
    "Write",
    "Grep",
    "Glob",
    "Skill",
    "mcp_discover_tools",
    "mcp_call_server",
    "kb_search",
    "kb_read",
    "memory_search",
    "report_asset",
    "report_finding",
  ]);
  const [skillQuery, setSkillQuery] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const filtered = useMemo(() => {
    const q = skillQuery.trim().toLowerCase();
    return q
      ? skills.filter(
          (s) => s.slug.toLowerCase().includes(q) || s.name.toLowerCase().includes(q),
        )
      : skills;
  }, [skills, skillQuery]);

  if (!open) return null;

  const toggle = (arr: string[], val: string, set: (v: string[]) => void) =>
    set(arr.includes(val) ? arr.filter((x) => x !== val) : [...arr, val]);

  const submit = async () => {
    setErr(null);
    setBusy(true);
    try {
      const created = await v080Rpc<AgentProfileDto>("agent/create", {
        slug: slug.trim().toLowerCase(),
        name: name.trim() || slug.trim(),
        icon,
        summary: summary.trim() || "自定义专职安全智能体",
        system_prompt: systemPrompt,
        mcp_servers: mcps,
        preloaded_skills: selectedSkills,
        allowed_tools: selectedTools,
      });
      onCreated(created);
      onClose();
    } catch (e) {
      setErr(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="fixed top-9 inset-x-0 bottom-0 z-50 bg-black/60 backdrop-blur-sm flex items-center justify-center p-4">
      <div className="w-[620px] max-w-full max-h-[88vh] rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-strong)] shadow-2xl flex flex-col">
        <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] flex items-center justify-between">
          <h3 className="text-sm font-semibold">创建自定义智能体</h3>
          <button type="button" onClick={onClose} className="p-1.5 rounded-full hover:bg-[var(--bg-card)]">
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-5 space-y-4 text-xs">
          {err && <div className="p-2.5 rounded-2xl bg-rose-500/15 text-rose-300">{err}</div>}
          <div className="grid grid-cols-2 gap-3">
            <label className="space-y-1">
              <span className="text-[var(--text-muted)]">唯一标识 (slug)</span>
              <input
                value={slug}
                onChange={(e) => setSlug(e.target.value)}
                placeholder="例如 api-idor-hunter"
                className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono outline-none focus:border-[var(--border-strong)]"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[var(--text-muted)]">名称</span>
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="例如 API 越权专员"
                className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] outline-none focus:border-[var(--border-strong)]"
              />
            </label>
          </div>

          <div className="space-y-1.5">
            <span className="text-[var(--text-muted)]">Logo 图标</span>
            <div className="flex flex-wrap gap-1.5">
              {ICON_KEYS.map((k) => (
                <button
                  key={k}
                  type="button"
                  onClick={() => setIcon(k)}
                  className={`p-1 rounded-xl border transition ${
                    icon === k
                      ? "border-emerald-400 bg-emerald-500/10"
                      : "border-transparent hover:border-[var(--border-strong)]"
                  }`}
                  title={k}
                >
                  <AgentRoleLogo slug="__custom__" icon={k} size="sm" />
                </button>
              ))}
            </div>
          </div>

          <label className="block space-y-1">
            <span className="text-[var(--text-muted)]">职责描述</span>
            <input
              value={summary}
              onChange={(e) => setSummary(e.target.value)}
              className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] outline-none focus:border-[var(--border-strong)]"
            />
          </label>
          <label className="block space-y-1">
            <span className="text-[var(--text-muted)]">系统提示词</span>
            <textarea
              rows={4}
              value={systemPrompt}
              onChange={(e) => setSystemPrompt(e.target.value)}
              className="w-full p-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono outline-none focus:border-[var(--border-strong)]"
            />
          </label>

          <div className="space-y-1.5">
            <span className="text-[var(--text-muted)]">绑定武器库 MCP 服务器（{mcps.length}）</span>
            <div className="flex flex-wrap gap-1.5 max-h-28 overflow-y-auto">
              {mcpsList.map((m) => {
                const on = mcps.includes(m.id);
                return (
                  <button
                    key={m.id}
                    type="button"
                    onClick={() => toggle(mcps, m.id, setMcps)}
                    className={`px-3 py-1 rounded-full font-mono text-[11px] border ${
                      on
                        ? "bg-emerald-500/15 border-emerald-500/40 text-emerald-300"
                        : "bg-[var(--bg-card)] border-[var(--border-subtle)]"
                    }`}
                  >
                    {m.id}
                  </button>
                );
              })}
            </div>
          </div>

          <div className="space-y-1.5">
            <span className="text-[var(--text-muted)]">授权调用工具（{selectedTools.length}）</span>
            <div className="flex flex-wrap gap-1.5 max-h-24 overflow-y-auto">
              {toolsList.slice(0, 32).map((t) => {
                const on = selectedTools.includes(t.id);
                return (
                  <button
                    key={t.id}
                    type="button"
                    onClick={() => toggle(selectedTools, t.id, setSelectedTools)}
                    className={`px-2.5 py-0.5 rounded-full font-mono text-[10.5px] border ${
                      on
                        ? "bg-sky-500/15 border-sky-500/40 text-sky-300"
                        : "bg-[var(--bg-card)] border-[var(--border-subtle)]"
                    }`}
                  >
                    {t.id}
                  </button>
                );
              })}
            </div>
          </div>

          <div className="space-y-1.5">
            <span className="text-[var(--text-muted)]">
              预载技能（可搜索多选，已选 {selectedSkills.length}）
            </span>
            <div className="relative">
              <Search className="w-3.5 h-3.5 absolute left-3.5 top-1/2 -translate-y-1/2 text-[var(--text-muted)]" />
              <input
                value={skillQuery}
                onChange={(e) => setSkillQuery(e.target.value)}
                placeholder="筛选预载技能..."
                className="w-full pl-9 pr-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] outline-none"
              />
            </div>
            <div className="max-h-40 overflow-y-auto grid grid-cols-2 gap-1.5">
              {filtered.map((s) => {
                const on = selectedSkills.includes(s.slug);
                return (
                  <button
                    key={s.slug}
                    type="button"
                    onClick={() => toggle(selectedSkills, s.slug, setSelectedSkills)}
                    className={`flex items-center justify-between px-3 py-1.5 rounded-full border text-left ${
                      on
                        ? "bg-emerald-500/15 border-emerald-500/40"
                        : "bg-[var(--bg-card)] border-[var(--border-subtle)]"
                    }`}
                  >
                    <span className="truncate flex items-center gap-1.5">
                      {on && <Check className="w-3 h-3 text-emerald-400 shrink-0" />}
                      <span className="truncate">{s.name}</span>
                    </span>
                    <span className="font-mono text-[10px] text-[var(--text-muted)] ml-1 shrink-0">
                      {s.slug}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>
        </div>

        <div className="px-5 py-3 border-t border-[var(--border-subtle)] flex justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs"
          >
            取消
          </button>
          <button
            type="button"
            disabled={busy || !slug.trim()}
            onClick={() => void submit()}
            className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold text-xs hover:opacity-90 disabled:opacity-50"
          >
            创建并落盘
          </button>
        </div>
      </div>
    </div>
  );
};
