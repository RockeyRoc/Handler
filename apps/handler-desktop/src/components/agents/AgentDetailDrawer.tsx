import React, { useMemo, useState } from "react";
import { Check, Eye, History, RotateCcw, Save, Search, Trash2, X } from "lucide-react";
import type { AgentProfileDto } from "../../api/v080Rpc";
import { v080Rpc } from "../../api/v080Rpc";
import { AgentRoleLogo } from "./AgentRoleLogo";
import { CapsuleSelect } from "../CapsuleSelect";

export interface McpOption {
  id: string;
  name: string;
  transport: string;
  enabled?: boolean;
}

export interface ToolOption {
  id: string;
  label: string;
  group?: string;
  desc?: string;
  installed?: boolean;
}

export interface SkillOption {
  slug: string;
  name: string;
  category?: string;
  description?: string;
}

const RUNTIME_VAR_CHIPS = [
  "{{.EngagementDescription}}",
  "{{.Asset}}",
  "{{.Mode}}",
  "{{target}}",
  "{{project}}",
  "{{skills}}",
  "{{mcps}}",
];

interface Props {
  agent: AgentProfileDto;
  skills: SkillOption[];
  mcpsList: McpOption[];
  toolsList: ToolOption[];
  availableModels?: string[];
  onClose: () => void;
  onSaved: (updated: AgentProfileDto) => void;
  onDeleted: (slug: string) => void;
  onCloned: (created: AgentProfileDto) => void;
}

export const AgentDetailDrawer: React.FC<Props> = ({
  agent,
  skills,
  mcpsList,
  toolsList,
  availableModels = [],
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
  const [mcpQuery, setMcpQuery] = useState("");
  const [skillQuery, setSkillQuery] = useState("");
  const [toolQuery, setToolQuery] = useState("");
  const [previewText, setPreviewText] = useState<string | null>(null);
  const [showVersions, setShowVersions] = useState(false);
  const [busy, setBusy] = useState(false);

  const filteredMcps = useMemo(() => {
    const q = mcpQuery.trim().toLowerCase();
    if (!q) return mcpsList;
    return mcpsList.filter(
      (m) =>
        m.id.toLowerCase().includes(q) ||
        m.name.toLowerCase().includes(q) ||
        m.transport.toLowerCase().includes(q),
    );
  }, [mcpsList, mcpQuery]);

  const filteredTools = useMemo(() => {
    const q = toolQuery.trim().toLowerCase();
    if (!q) return toolsList;
    return toolsList.filter(
      (t) =>
        t.id.toLowerCase().includes(q) ||
        t.label.toLowerCase().includes(q) ||
        (t.group || "").toLowerCase().includes(q) ||
        (t.desc || "").toLowerCase().includes(q),
    );
  }, [toolsList, toolQuery]);

  const modelOptions = useMemo(() => {
    const opts = [{ value: "", label: "跟随项目 / 系统默认配置" }];
    const seen = new Set<string>([""]);
    for (const m of availableModels) {
      if (m && !seen.has(m)) {
        seen.add(m);
        opts.push({ value: m, label: m });
      }
    }
    if (modelBinding && !seen.has(modelBinding)) {
      opts.push({ value: modelBinding, label: modelBinding });
    }
    return opts;
  }, [availableModels, modelBinding]);

  const filteredSkills = useMemo(() => {
    const q = skillQuery.trim().toLowerCase();
    if (!q) return skills;
    return skills.filter(
      (s) =>
        s.slug.toLowerCase().includes(q) ||
        s.name.toLowerCase().includes(q) ||
        (s.description || "").toLowerCase().includes(q),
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

  const handlePreview = () => {
    if (previewText !== null) {
      setPreviewText(null);
      return;
    }
    const rendered = systemPrompt
      .replace(/\{\{\.EngagementDescription\}\}/g, "Authorized Web/API Security Assessment")
      .replace(/\{\{\.Asset\}\}/g, "api.example.test")
      .replace(/\{\{\.Mode\}\}/g, "src")
      .replace(/\{\{target\}\}/g, "api.example.test")
      .replace(/\{\{project\}\}/g, "src-engagement")
      .replace(/\{\{mode\}\}/g, "src")
      .replace(/\{\{skills\}\}/g, preloadedSkills.join(", "))
      .replace(/\{\{mcps\}\}/g, mcps.join(", "));
    setPreviewText(rendered);
  };

  return (
    <div
      className="fixed top-9 inset-x-0 bottom-0 z-40 bg-black/45 backdrop-blur-xs flex justify-end"
      onClick={onClose}
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-[620px] max-w-[92vw] h-full bg-[var(--bg-canvas)] border-l border-[var(--border-strong)] shadow-2xl flex flex-col"
      >
        {/* Header matching Video 2 */}
        <div className="px-5 py-4 border-b border-[var(--border-subtle)] flex items-start justify-between gap-2">
          <div className="flex items-start gap-2.5 min-w-0">
            <AgentRoleLogo slug={agent.slug} icon={agent.icon} size="sm" />
            <div className="min-w-0">
              <div className="flex items-center gap-2 flex-wrap">
                <h3 className="text-sm font-semibold text-[var(--text-primary)] truncate">
                  {agent.name}
                </h3>
                <span className="font-mono text-[11px] text-[var(--text-muted)]">
                  {agent.slug}
                </span>
                {agent.is_modified && (
                  <span className="text-[10px] px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300">
                    已修改 v{agent.current_version}
                  </span>
                )}
              </div>
              <p className="text-[11px] text-[var(--text-muted)] mt-0.5 line-clamp-1">
                {agent.summary}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-muted)]"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* 5-Tab Capsule Strip matching Video 2 */}
        <div className="px-5 py-2.5 border-b border-[var(--border-subtle)] flex items-center gap-1 overflow-x-auto">
          {[
            ["prompt", "配置与提示词"],
            ["wrapup", "收尾提示词"],
            ["mcp", `MCP ${mcps.length > 0 ? mcps.length : ""}`],
            ["skills", `技能 ${preloadedSkills.length}`],
            ["tools", `工具 ${tools.length}`],
          ].map(([k, lbl]) => (
            <button
              key={k}
              type="button"
              onClick={() => setTab(k as typeof tab)}
              className={`px-3 py-1 rounded-full text-xs font-medium whitespace-nowrap transition ${
                tab === k
                  ? "bg-[var(--bg-popover)] text-[var(--text-primary)]"
                  : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
              }`}
            >
              {lbl}
            </button>
          ))}
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto p-5 space-y-4">
          {tab === "prompt" && (
            <>
              <div className="space-y-1.5 text-xs">
                <div className="font-medium text-[var(--text-primary)]">
                  模型配置 <span className="text-[var(--text-muted)] font-normal">(点击展开)</span>
                </div>
                <CapsuleSelect
                  value={modelBinding}
                  onChange={setModelBinding}
                  options={modelOptions}
                  className="w-full"
                />
                <p className="text-[11px] text-[var(--text-muted)]">
                  为该 Agent 指定独立的模型配置，优先级：Agent 配置 &gt; 任务/项目配置 &gt; 全局默认配置。
                </p>
              </div>

              <div className="grid grid-cols-2 gap-3 text-xs">
                <label className="space-y-1">
                  <span className="text-[var(--text-muted)]">显示名称</span>
                  <input
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                    className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs outline-none focus:border-[var(--border-strong)]"
                  />
                </label>
                <label className="space-y-1">
                  <span className="text-[var(--text-muted)]">职责摘要</span>
                  <input
                    value={summary}
                    onChange={(e) => setSummary(e.target.value)}
                    className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs outline-none focus:border-[var(--border-strong)]"
                  />
                </label>
              </div>

              <div className="space-y-2">
                <div className="text-xs font-medium text-[var(--text-primary)]">系统提示词</div>
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="text-[10.5px] text-[var(--text-muted)]">可用变量：</span>
                  {RUNTIME_VAR_CHIPS.map((chip) => (
                    <button
                      key={chip}
                      type="button"
                      onClick={() => setSystemPrompt((p) => `${p} ${chip}`)}
                      className="px-2.5 py-0.5 rounded-full text-[10px] font-mono bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-secondary)]"
                    >
                      {chip}
                    </button>
                  ))}
                </div>
                <textarea
                  rows={11}
                  value={systemPrompt}
                  onChange={(e) => setSystemPrompt(e.target.value)}
                  className="w-full p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-mono leading-relaxed outline-none focus:border-[var(--border-strong)]"
                />

                {/* Inline Action Pills matching Video 2 */}
                <div className="flex flex-wrap items-center gap-2 pt-1">
                  {agent.is_builtin && (
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleReset()}
                      className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs"
                    >
                      <RotateCcw className="w-3.5 h-3.5" />
                      <span>恢复默认</span>
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => setShowVersions((v) => !v)}
                    className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full border text-xs ${
                      showVersions
                        ? "bg-[var(--bg-popover)] border-[var(--border-strong)]"
                        : "bg-[var(--bg-card)] border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                    }`}
                  >
                    <History className="w-3.5 h-3.5" />
                    <span>版本历史</span>
                  </button>
                  <button
                    type="button"
                    onClick={handlePreview}
                    className={`inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full border text-xs ${
                      previewText !== null
                        ? "bg-[var(--bg-popover)] border-[var(--border-strong)]"
                        : "bg-[var(--bg-card)] border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                    }`}
                  >
                    <Eye className="w-3.5 h-3.5" />
                    <span>渲染预览</span>
                  </button>
                </div>

                {previewText !== null && (
                  <div className="p-3.5 rounded-2xl bg-emerald-500/10 border border-emerald-500/30 text-[11px] font-mono whitespace-pre-wrap">
                    {previewText}
                  </div>
                )}

                {showVersions && (
                  <div className="space-y-1.5 pt-1">
                    <div className="text-[11px] text-[var(--text-muted)]">点击任一版本即可回填提示词</div>
                    {agent.versions.map((v) => (
                      <button
                        key={v.version}
                        type="button"
                        onClick={() => {
                          setSystemPrompt(v.system_prompt);
                          setWrapupPrompt(v.wrapup_prompt);
                        }}
                        className="w-full flex items-center justify-between px-3.5 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs text-left"
                      >
                        <span className="font-mono">
                          v{v.version} · {v.label}
                        </span>
                        <span className="text-[10px] text-[var(--text-muted)]">{v.updated_at}</span>
                      </button>
                    ))}
                  </div>
                )}
              </div>
            </>
          )}

          {tab === "wrapup" && (
            <div className="space-y-3.5 text-xs">
              <label className="block space-y-1.5">
                <span className="text-[var(--text-muted)]">超时 / 轮次耗尽收尾轮次</span>
                <input
                  type="number"
                  min={1}
                  max={6}
                  value={wrapupTurns}
                  onChange={(e) => setWrapupTurns(Number(e.target.value) || 2)}
                  className="w-28 px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-mono"
                />
              </label>
              <label className="block space-y-1.5">
                <span className="text-[var(--text-muted)]">收尾补写提示词</span>
                <textarea
                  rows={8}
                  value={wrapupPrompt}
                  onChange={(e) => setWrapupPrompt(e.target.value)}
                  className="w-full p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-mono"
                />
              </label>
              <div className="p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)]">
                <div className="font-semibold text-[var(--text-secondary)] mb-1">内置默认参考（只读）</div>
                在轮次或时间耗尽前，整理所有已验证证据、未测试攻击面（blocked_missing_auth / untested_at_finish）与下一步建议，禁止编造未验证发现。
              </div>
            </div>
          )}

          {tab === "mcp" && (
            <div className="space-y-2.5">
              <div className="text-[11px] text-[var(--text-muted)]">
                与武器库 MCP 服务实时同步（共 {mcpsList.length} 项，已绑定 {mcps.length} 项）
              </div>
              <div className="relative">
                <Search className="w-3.5 h-3.5 absolute left-3.5 top-1/2 -translate-y-1/2 text-[var(--text-muted)]" />
                <input
                  value={mcpQuery}
                  onChange={(e) => setMcpQuery(e.target.value)}
                  placeholder="搜索 MCP 服务器（id / 名称）..."
                  className="w-full pl-9 pr-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs outline-none focus:border-[var(--border-strong)]"
                />
              </div>
              <div className="space-y-1.5">
                {filteredMcps.map((m) => {
                  const checked = mcps.includes(m.id);
                  return (
                    <button
                      key={m.id}
                      type="button"
                      onClick={() => toggleItem(mcps, m.id, setMcps)}
                      className={`w-full flex items-center justify-between gap-2 px-3.5 py-2.5 rounded-2xl border text-xs transition ${
                        checked
                          ? "bg-emerald-500/10 border-emerald-500/40 text-[var(--text-primary)]"
                          : "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:border-[var(--border-strong)]"
                      }`}
                    >
                      <span className="flex items-center gap-2.5 min-w-0">
                        <span className="w-4 h-4 rounded-full flex items-center justify-center border border-[var(--border-strong)] shrink-0">
                          {checked && <Check className="w-3 h-3 text-emerald-400" />}
                        </span>
                        <span className="font-mono font-medium truncate">{m.id}</span>
                        {m.name !== m.id && (
                          <span className="text-[11px] text-[var(--text-muted)] truncate">
                            {m.name}
                          </span>
                        )}
                      </span>
                      <span className="flex items-center gap-1.5 shrink-0">
                        {m.enabled !== undefined && (
                          <span
                            className={`text-[10px] px-2 py-0.5 rounded-full ${
                              m.enabled
                                ? "bg-emerald-500/15 text-emerald-300"
                                : "bg-zinc-500/15 text-zinc-400"
                            }`}
                          >
                            {m.enabled ? "已启用" : "未启用"}
                          </span>
                        )}
                        <span className="text-[10px] font-mono px-2.5 py-0.5 rounded-full bg-[var(--bg-canvas)]">
                          {m.transport}
                        </span>
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {tab === "skills" && (
            <div className="space-y-2.5">
              <div className="text-[11px] text-[var(--text-muted)]">
                选择该 Agent 可调用的预载技能（共 {skills.length} 项）
              </div>
              <div className="relative">
                <Search className="w-3.5 h-3.5 absolute left-3.5 top-1/2 -translate-y-1/2 text-[var(--text-muted)]" />
                <input
                  value={skillQuery}
                  onChange={(e) => setSkillQuery(e.target.value)}
                  placeholder="搜索预载技能（名称 / slug）..."
                  className="w-full pl-9 pr-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs outline-none focus:border-[var(--border-strong)]"
                />
              </div>
              <div className="space-y-1.5">
                {filteredSkills.map((s) => {
                  const checked = preloadedSkills.includes(s.slug);
                  return (
                    <button
                      key={s.slug}
                      type="button"
                      onClick={() => toggleItem(preloadedSkills, s.slug, setPreloadedSkills)}
                      className={`w-full flex items-center justify-between gap-3 px-3.5 py-2.5 rounded-2xl border text-xs text-left transition ${
                        checked
                          ? "bg-emerald-500/10 border-emerald-500/40 text-[var(--text-primary)]"
                          : "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:border-[var(--border-strong)]"
                      }`}
                    >
                      <span className="flex items-center gap-2.5 min-w-0">
                        <span className="w-4 h-4 rounded-full flex items-center justify-center border border-[var(--border-strong)] shrink-0">
                          {checked && <Check className="w-3 h-3 text-emerald-400" />}
                        </span>
                        <span className="font-mono font-medium text-[var(--text-primary)] shrink-0">
                          {s.slug}
                        </span>
                      </span>
                      <span className="text-[11px] text-[var(--text-muted)] truncate">
                        {s.description || s.name}
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {tab === "tools" && (
            <div className="space-y-2.5">
              <div className="text-[11px] text-[var(--text-muted)]">
                与运行时内核及武器库工具实时同步（共 {toolsList.length} 项，已授权 {tools.length} 项）
              </div>
              <div className="relative">
                <Search className="w-3.5 h-3.5 absolute left-3.5 top-1/2 -translate-y-1/2 text-[var(--text-muted)]" />
                <input
                  value={toolQuery}
                  onChange={(e) => setToolQuery(e.target.value)}
                  placeholder="搜索工具（名称 / 分类 / 描述）..."
                  className="w-full pl-9 pr-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs outline-none focus:border-[var(--border-strong)]"
                />
              </div>
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                {filteredTools.map((t) => {
                  const checked = tools.includes(t.id);
                  return (
                    <button
                      key={t.id}
                      type="button"
                      onClick={() => toggleItem(tools, t.id, setTools)}
                      title={t.desc || t.label}
                      className={`flex items-center justify-between gap-2 px-3 py-2 rounded-2xl border text-xs text-left transition ${
                        checked
                          ? "bg-emerald-500/10 border-emerald-500/40 text-[var(--text-primary)]"
                          : "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:border-[var(--border-strong)]"
                      }`}
                    >
                      <span className="flex items-center gap-2 min-w-0">
                        <span className="w-4 h-4 rounded-full flex items-center justify-center border border-[var(--border-strong)] shrink-0">
                          {checked && <Check className="w-3 h-3 text-emerald-400" />}
                        </span>
                        <span className="font-mono truncate">{t.id}</span>
                      </span>
                      <span className="text-[10px] px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] text-[var(--text-muted)] whitespace-nowrap shrink-0">
                        {t.installed === false ? "未装" : t.group || "工具"}
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}
        </div>

        {/* Footer matching Video 2 */}
        <div className="px-5 py-3 border-t border-[var(--border-subtle)] flex items-center justify-between gap-2 text-xs">
          <div className="flex items-center gap-2">
            <span className="px-2.5 py-0.5 rounded-full bg-[var(--bg-card)] font-mono text-[10.5px] text-[var(--text-muted)]">
              v{agent.current_version} {agent.is_builtin && !agent.is_modified ? "built-in default" : "override"}
            </span>
            {agent.is_builtin ? (
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleClone()}
                className="px-3 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px]"
              >
                克隆为自定义
              </button>
            ) : (
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleDelete()}
                className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-rose-500/15 text-rose-300 hover:bg-rose-500/25 text-[11px]"
              >
                <Trash2 className="w-3 h-3" />
                <span>删除</span>
              </button>
            )}
          </div>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleSave()}
            className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold text-xs hover:opacity-90 disabled:opacity-50"
          >
            <Save className="w-3.5 h-3.5" />
            <span>保存配置</span>
          </button>
        </div>
      </div>
    </div>
  );
};
