import React, { useMemo, useState } from "react";
import { Check, Search, X } from "lucide-react";
import type { AgentProfileDto } from "../../api/v080Rpc";
import { v080Rpc } from "../../api/v080Rpc";
import type { SkillOption } from "./AgentDetailDrawer";

const MCP_LIST = ["handler-egress-proxy", "scopesentry-mcp", "ghidra-headless", "playwright-browser", "nuclei-scanner", "bbot-recon"];

interface Props {
  open: boolean;
  skills: SkillOption[];
  onClose: () => void;
  onCreated: (agent: AgentProfileDto) => void;
}

export const CreateAgentModal: React.FC<Props> = ({ open, skills, onClose, onCreated }) => {
  const [slug, setSlug] = useState("");
  const [name, setName] = useState("");
  const [summary, setSummary] = useState("");
  const [systemPrompt, setSystemPrompt] = useState("你是一个专职安全审计智能体，所有结论必须绑定原始流量或复现证据。");
  const [mcps, setMcps] = useState<string[]>(["handler-egress-proxy"]);
  const [selectedSkills, setSelectedSkills] = useState<string[]>(["api-recon", "finding-evidence"]);
  const [skillQuery, setSkillQuery] = useState("");
  const [err, setErr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const filtered = useMemo(() => {
    const q = skillQuery.trim().toLowerCase();
    return q
      ? skills.filter((s) => s.slug.toLowerCase().includes(q) || s.name.toLowerCase().includes(q))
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
        summary: summary.trim() || "自定义专职安全智能体",
        system_prompt: systemPrompt,
        mcp_servers: mcps,
        preloaded_skills: selectedSkills,
        allowed_tools: ["bash", "http_replay", "kb_get", "probe_body_contract", "verify_timing"],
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
    <div className="fixed inset-0 z-50 bg-black/60 backdrop-blur-sm flex items-center justify-center p-4">
      <div className="w-[620px] max-w-full max-h-[88vh] rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-strong)] shadow-2xl flex flex-col">
        <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] flex items-center justify-between">
          <h3 className="text-sm font-semibold">创建自定义智能体</h3>
          <button type="button" onClick={onClose} className="p-1 rounded hover:bg-[var(--bg-card)]">
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-5 space-y-4 text-xs">
          {err && <div className="p-2.5 rounded-lg bg-rose-500/15 text-rose-300">{err}</div>}
          <div className="grid grid-cols-2 gap-3">
            <label className="space-y-1">
              <span className="text-[var(--text-muted)]">唯一标识 (slug)</span>
              <input
                value={slug}
                onChange={(e) => setSlug(e.target.value)}
                placeholder="例如 api-idor-hunter"
                className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[var(--text-muted)]">名称</span>
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="例如 API 越权专员"
                className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)]"
              />
            </label>
          </div>
          <label className="block space-y-1">
            <span className="text-[var(--text-muted)]">职责描述</span>
            <input
              value={summary}
              onChange={(e) => setSummary(e.target.value)}
              className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)]"
            />
          </label>
          <label className="block space-y-1">
            <span className="text-[var(--text-muted)]">系统提示词</span>
            <textarea
              rows={4}
              value={systemPrompt}
              onChange={(e) => setSystemPrompt(e.target.value)}
              className="w-full p-2.5 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono"
            />
          </label>

          <div className="space-y-1.5">
            <span className="text-[var(--text-muted)]">绑定 MCP 服务器（{mcps.length}）</span>
            <div className="flex flex-wrap gap-1.5">
              {MCP_LIST.map((m) => {
                const on = mcps.includes(m);
                return (
                  <button
                    key={m}
                    type="button"
                    onClick={() => toggle(mcps, m, setMcps)}
                    className={`px-2.5 py-1 rounded-full font-mono text-[11px] border ${
                      on ? "bg-emerald-500/15 border-emerald-500/40 text-emerald-300" : "bg-[var(--bg-card)] border-[var(--border-subtle)]"
                    }`}
                  >
                    {m}
                  </button>
                );
              })}
            </div>
          </div>

          <div className="space-y-1.5">
            <span className="text-[var(--text-muted)]">预载技能（可搜索多选，已选 {selectedSkills.length}）</span>
            <div className="relative">
              <Search className="w-3.5 h-3.5 absolute left-3 top-2 text-[var(--text-muted)]" />
              <input
                value={skillQuery}
                onChange={(e) => setSkillQuery(e.target.value)}
                placeholder="筛选预载技能..."
                className="w-full pl-8 pr-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)]"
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
                    className={`flex items-center justify-between px-2.5 py-1.5 rounded-lg border text-left ${
                      on ? "bg-emerald-500/15 border-emerald-500/40" : "bg-[var(--bg-card)] border-[var(--border-subtle)]"
                    }`}
                  >
                    <span className="truncate flex items-center gap-1.5">
                      {on && <Check className="w-3 h-3 text-emerald-400 shrink-0" />}
                      <span className="truncate">{s.name}</span>
                    </span>
                    <span className="font-mono text-[10px] text-[var(--text-muted)] ml-1">{s.slug}</span>
                  </button>
                );
              })}
            </div>
          </div>
        </div>

        <div className="px-5 py-3 border-t border-[var(--border-subtle)] flex justify-end gap-2">
          <button type="button" onClick={onClose} className="px-3 py-1.5 rounded-lg bg-[var(--bg-card)] text-xs">
            取消
          </button>
          <button
            type="button"
            disabled={busy || !slug.trim()}
            onClick={() => void submit()}
            className="px-4 py-1.5 rounded-lg bg-emerald-500 text-black font-semibold text-xs hover:bg-emerald-400 disabled:opacity-50"
          >
            创建并落盘
          </button>
        </div>
      </div>
    </div>
  );
};
