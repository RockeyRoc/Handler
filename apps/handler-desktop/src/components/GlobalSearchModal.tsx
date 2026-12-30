import React, { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  BookOpen,
  CornerDownLeft,
  Folder,
  GitBranch,
  Play,
  Plug,
  Wrench,
  X,
} from "lucide-react";
import {
  v080Rpc,
  type McpCatalogItemDto,
  type SkillCatalogItemDto,
  type ToolCatalogItemDto,
} from "../api/v080Rpc";
import type {
  GraphNode,
  RunRecord,
  SkillIndexEntry,
  StandaloneRunItemDto,
  WorkspaceSummaryDto,
} from "../types/handler";

interface GlobalSearchModalProps {
  open: boolean;
  onClose: () => void;
  workspaces: WorkspaceSummaryDto[];
  runs: RunRecord[];
  standaloneRuns?: StandaloneRunItemDto[];
  selectedWorkspace?: string;
  nodes: GraphNode[];
  skills: SkillIndexEntry[];
  onSelectWorkspace: (wsPath: string) => void;
  onSelectRun: (runId: string, workspacePath?: string) => void;
  onSelectNode?: (node: GraphNode) => void;
  onInsertSkill: (skillName: string) => void;
  onInsertSlashText?: (text: string) => void;
}

type SearchHitGroup = "workspace" | "run" | "node" | "skill" | "mcp" | "tool";
type SearchCategoryFilter = "all" | SearchHitGroup;

interface SearchHit {
  key: string;
  group: SearchHitGroup;
  title: string;
  subtitle?: string;
  badge?: string;
  statusDot?: "green" | "muted" | "red";
  onActivate: () => void;
}

const SEARCH_CATEGORY_TABS: Array<{ id: SearchCategoryFilter; label: string }> = [
  { id: "all", label: "全部" },
  { id: "run", label: "会话" },
  { id: "node", label: "产物" },
  { id: "workspace", label: "项目" },
  { id: "skill", label: "技能" },
  { id: "mcp", label: "MCP" },
  { id: "tool", label: "工具" },
];

/**
 * M9: Unified Global Search Modal (Figure 8 upgrade).
 * - 7 filter capsules: 全部 | 会话 | 产物 | 项目 | 技能 | MCP | 工具
 * - Connects directly to authoritative `skills/catalog`, `mcp/catalog`, and `tools/catalog` RPCs
 * - Removes `.slice(0, 6)` hard cap: all 100+ real installed skills & live MCP/Tools are searchable
 */
export const GlobalSearchModal: React.FC<GlobalSearchModalProps> = ({
  open,
  onClose,
  workspaces,
  runs,
  standaloneRuns = [],
  selectedWorkspace = "",
  nodes,
  skills,
  onSelectWorkspace,
  onSelectRun,
  onSelectNode,
  onInsertSkill,
  onInsertSlashText,
}) => {
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState<SearchCategoryFilter>("all");
  const [activeIndex, setActiveIndex] = useState(0);
  const [liveSkills, setLiveSkills] = useState<SkillCatalogItemDto[]>([]);
  const [liveMcps, setLiveMcps] = useState<McpCatalogItemDto[]>([]);
  const [liveTools, setLiveTools] = useState<ToolCatalogItemDto[]>([]);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    setActiveIndex(0);
    setCategory("all");
    window.setTimeout(() => inputRef.current?.focus(), 0);

    // Fetch authoritative live catalogs from single-core backend (zero hardcoded fake items)
    void v080Rpc<{ skills: SkillCatalogItemDto[] }>("skills/catalog", {})
      .then((res) => {
        if (Array.isArray(res?.skills) && res.skills.length > 0) {
          setLiveSkills(res.skills);
        }
      })
      .catch(() => {});
    void v080Rpc<{ servers: McpCatalogItemDto[] }>("mcp/catalog", {})
      .then((res) => setLiveMcps(res?.servers ?? []))
      .catch(() => {});
    void v080Rpc<{ tools: ToolCatalogItemDto[] }>("tools/catalog", {})
      .then((res) => setLiveTools(res?.tools ?? []))
      .catch(() => {});
  }, [open]);

  const effectiveSkills: SkillCatalogItemDto[] = useMemo(() => {
    if (liveSkills.length > 0) return liveSkills;
    return skills.map((s) => ({
      slug: s.meta.name,
      title: s.meta.name,
      summary: s.meta.summary || "",
      category: s.meta.category || "general",
      source: "内置",
      requires_bins: [],
      tags: s.meta.triggers || [],
      skill_md_path: s.skill_md_path || "",
      enabled: true,
    }));
  }, [liveSkills, skills]);

  const { groupedHits, flatHits, counts } = useMemo(() => {
    const q = query.trim().toLowerCase();
    const tokens = q ? q.split(/\s+/).filter(Boolean) : [];
    const matchesAll = (haystack: string) => {
      if (tokens.length === 0) return true;
      const low = haystack.toLowerCase();
      return tokens.every((tok) => low.includes(tok));
    };

    const wsHits: SearchHit[] = workspaces
      .filter((w) => !w.is_standalone)
      .filter((w) => matchesAll(`${w.display_name || ""} ${w.slug} ${w.path}`))
      .map((w) => ({
        key: `ws:${w.path}`,
        group: "workspace",
        title: w.display_name || w.slug,
        subtitle: w.path,
        badge: "项目",
        onActivate: () => {
          onSelectWorkspace(w.path);
          onClose();
        },
      }));

    const seenRunIds = new Set<string>();
    const runHits: SearchHit[] = [];
    for (const r of runs) {
      seenRunIds.add(r.id);
      if (matchesAll(`${r.title || ""} ${r.goal || ""} ${r.target || ""} ${r.id}`)) {
        runHits.push({
          key: `run:${r.id}`,
          group: "run",
          title: r.title || r.goal || r.target || r.id,
          subtitle: r.target || r.id,
          badge: r.status,
          onActivate: () => {
            onSelectRun(r.id, selectedWorkspace || undefined);
            onClose();
          },
        });
      }
    }
    for (const sr of standaloneRuns) {
      if (seenRunIds.has(sr.run.id)) continue;
      if (
        matchesAll(
          `${sr.run.title || ""} ${sr.run.goal || ""} ${sr.run.target || ""} ${sr.run.id}`,
        )
      ) {
        runHits.push({
          key: `srun:${sr.run.id}`,
          group: "run",
          title: sr.run.title || sr.run.goal || sr.run.target || sr.run.id,
          subtitle: sr.workspace_path,
          badge: "独立会话",
          onActivate: () => {
            onSelectRun(sr.run.id, sr.workspace_path);
            onClose();
          },
        });
      }
    }

    const nodeHits: SearchHit[] = nodes
      .filter((n) =>
        matchesAll(`${n.title || ""} ${n.summary || ""} ${n.evidence_path || ""} ${n.node_type}`),
      )
      .map((n) => ({
        key: `node:${n.id}`,
        group: "node",
        title: n.title,
        subtitle: n.evidence_path || n.summary,
        badge: n.node_type,
        onActivate: () => {
          onSelectNode?.(n);
          onClose();
        },
      }));

    // NO `.slice(0, 6)` truncation! All real matched skills are available in full.
    const skillHits: SearchHit[] = effectiveSkills
      .filter((s) =>
        matchesAll(`${s.slug} ${s.title} ${s.summary} ${s.category} ${s.source} ${s.tags.join(" ")}`),
      )
      .map((s) => ({
        key: `skill:${s.slug}`,
        group: "skill",
        title: `/${s.slug}`,
        subtitle: s.summary,
        badge: s.source || s.category,
        onActivate: () => {
          onInsertSkill(s.slug);
          onClose();
        },
      }));

    const mcpHits: SearchHit[] = liveMcps
      .filter((m) =>
        matchesAll(
          `${m.name} ${m.status} ${m.tools.map((t) => `${t.name} ${t.description}`).join(" ")}`,
        ),
      )
      .map((m) => ({
        key: `mcp:${m.id || m.name}`,
        group: "mcp",
        title: m.name,
        subtitle: m.error
          ? `错误: ${m.error}`
          : `${m.tool_count} 个工具 · ${m.connected ? "已连接" : "未连接"}`,
        badge: m.connected ? "已连接" : m.status,
        statusDot: m.connected ? "green" : m.error ? "red" : "muted",
        onActivate: () => {
          onInsertSlashText?.(`/mcp ${m.id || m.name}`);
          onClose();
        },
      }));

    const toolHits: SearchHit[] = liveTools
      .filter((t) =>
        matchesAll(`${t.name} ${t.namespace} ${t.description} ${t.source} ${t.required_ceiling}`),
      )
      .map((t) => ({
        key: `tool:${t.namespace}:${t.name}`,
        group: "tool",
        title: t.name,
        subtitle: t.description,
        badge: t.read_only ? "只读 · 可并发" : t.required_ceiling,
        onActivate: () => {
          onInsertSlashText?.(`使用工具 \`${t.name}\` `);
          onClose();
        },
      }));

    const countsMap: Record<SearchCategoryFilter, number> = {
      all:
        wsHits.length +
        runHits.length +
        nodeHits.length +
        skillHits.length +
        mcpHits.length +
        toolHits.length,
      run: runHits.length,
      node: nodeHits.length,
      workspace: wsHits.length,
      skill: skillHits.length,
      mcp: mcpHits.length,
      tool: toolHits.length,
    };

    const rawGroups: Array<{ group: SearchHitGroup; label: string; items: SearchHit[] }> = [
      { group: "run", label: "会话", items: category === "all" ? runHits.slice(0, 8) : runHits },
      { group: "workspace", label: "项目", items: category === "all" ? wsHits.slice(0, 6) : wsHits },
      { group: "node", label: "产物与节点", items: category === "all" ? nodeHits.slice(0, 6) : nodeHits },
      {
        group: "skill",
        label: `技能 (${skillHits.length})`,
        items: category === "all" ? skillHits.slice(0, q ? 20 : 12) : skillHits,
      },
      {
        group: "mcp",
        label: `MCP 服务 (${mcpHits.length})`,
        items: category === "all" ? mcpHits.slice(0, 12) : mcpHits,
      },
      {
        group: "tool",
        label: `运行工具 (${toolHits.length})`,
        items: category === "all" ? toolHits.slice(0, 12) : toolHits,
      },
    ];
    const allGroups = rawGroups.filter((g) => (category === "all" ? g.items.length > 0 : g.group === category));

    const flat = allGroups.flatMap((g) => g.items);
    return { groupedHits: allGroups, flatHits: flat, counts: countsMap };
  }, [
    query,
    category,
    workspaces,
    runs,
    standaloneRuns,
    selectedWorkspace,
    nodes,
    effectiveSkills,
    liveMcps,
    liveTools,
    onSelectWorkspace,
    onSelectRun,
    onSelectNode,
    onInsertSkill,
    onInsertSlashText,
    onClose,
  ]);

  useEffect(() => {
    setActiveIndex(0);
  }, [query, category]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setActiveIndex((prev) => (flatHits.length === 0 ? 0 : (prev + 1) % flatHits.length));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setActiveIndex((prev) =>
          flatHits.length === 0 ? 0 : (prev - 1 + flatHits.length) % flatHits.length,
        );
      } else if (e.key === "Enter" && flatHits[activeIndex]) {
        e.preventDefault();
        flatHits[activeIndex].onActivate();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, flatHits, activeIndex, onClose]);

  if (!open) return null;

  const iconForGroup = (g: SearchHitGroup) => {
    switch (g) {
      case "workspace":
        return <Folder className="w-3.5 h-3.5 text-[var(--text-muted)]" />;
      case "run":
        return <Play className="w-3.5 h-3.5 text-[var(--text-muted)]" />;
      case "node":
        return <GitBranch className="w-3.5 h-3.5 text-[var(--text-muted)]" />;
      case "skill":
        return <BookOpen className="w-3.5 h-3.5 text-[var(--accent-coral)]" />;
      case "mcp":
        return <Plug className="w-3.5 h-3.5 text-sky-400" />;
      case "tool":
        return <Wrench className="w-3.5 h-3.5 text-emerald-400" />;
    }
  };

  let runningIndex = -1;

  return createPortal(
    <div
      className="fixed inset-0 z-[230] flex items-start justify-center pt-[10vh] bg-black/55 backdrop-blur-[2px] px-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="w-full max-w-[680px] rounded-2xl bg-[#282826] border border-white/[0.08] shadow-2xl overflow-hidden text-[var(--text-primary)] animate-modal-in">
        {/* Search Input */}
        <div className="flex items-center gap-2.5 px-4 py-3 border-b border-white/[0.07]">
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="搜索会话、项目、产物、全量真实技能、MCP 服务或工具..."
            className="flex-1 bg-transparent text-[14px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none"
          />
          {query && (
            <button
              type="button"
              onClick={() => setQuery("")}
              className="p-1 rounded-md text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          )}
          <span className="kbd-cap">ESC</span>
        </div>

        {/* 7 Filter Pills */}
        <div className="px-3.5 py-2 border-b border-white/[0.06] flex items-center gap-1 overflow-x-auto no-scrollbar">
          {SEARCH_CATEGORY_TABS.map((tab) => {
            const active = category === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                onClick={() => setCategory(tab.id)}
                className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-[11.5px] whitespace-nowrap transition ${
                  active
                    ? "bg-[#363632] text-[var(--text-primary)] font-medium"
                    : "text-[var(--text-muted)] hover:text-[var(--text-secondary)] hover:bg-white/[0.04]"
                }`}
              >
                <span>{tab.label}</span>
                <span className="text-[10px] font-mono opacity-70">{counts[tab.id]}</span>
              </button>
            );
          })}
        </div>

        {/* Results List */}
        <div className="max-h-[54vh] overflow-y-auto py-2 px-2 space-y-3">
          {flatHits.length === 0 ? (
            <div className="py-10 text-center text-[12.5px] text-[var(--text-muted)]">
              未找到匹配项
            </div>
          ) : (
            groupedHits.map((grp) => (
              <div key={grp.group} className="space-y-0.5">
                <div className="px-2.5 py-1 text-[11px] font-medium text-[var(--text-muted)]">
                  {grp.label}
                </div>
                {grp.items.map((hit) => {
                  runningIndex += 1;
                  const idx = runningIndex;
                  const isActive = idx === activeIndex;
                  return (
                    <button
                      key={hit.key}
                      type="button"
                      onMouseEnter={() => setActiveIndex(idx)}
                      onClick={() => hit.onActivate()}
                      className={`w-full px-3 py-2 rounded-xl flex items-center justify-between gap-3 text-left transition ${
                        isActive ? "bg-[#343430]" : "hover:bg-white/[0.04]"
                      }`}
                    >
                      <div className="flex items-center gap-2.5 min-w-0">
                        <span className="shrink-0">{iconForGroup(hit.group)}</span>
                        <div className="min-w-0">
                          <div className="flex items-center gap-2">
                            {hit.statusDot && (
                              <span
                                className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                                  hit.statusDot === "green"
                                    ? "bg-emerald-400"
                                    : hit.statusDot === "red"
                                      ? "bg-rose-400"
                                      : "bg-zinc-500"
                                }`}
                              />
                            )}
                            <span className="text-[13px] font-medium text-[var(--text-primary)] truncate">
                              {hit.title}
                            </span>
                          </div>
                          {hit.subtitle && (
                            <p className="text-[11.5px] text-[var(--text-muted)] truncate mt-0.5">
                              {hit.subtitle}
                            </p>
                          )}
                        </div>
                      </div>
                      {hit.badge && (
                        <span className="px-2 py-0.5 rounded-md bg-white/[0.06] text-[10.5px] text-[var(--text-secondary)] shrink-0">
                          {hit.badge}
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            ))
          )}
        </div>

        {/* Footer */}
        <div className="px-4 py-2 border-t border-white/[0.06] bg-[#222220] flex items-center justify-between text-[11px] text-[var(--text-muted)]">
          <div className="flex items-center gap-3">
            <span className="inline-flex items-center gap-1">
              <span className="kbd-cap">↑</span>
              <span className="kbd-cap">↓</span> 选择
            </span>
            <span className="inline-flex items-center gap-1">
              <span className="kbd-cap">
                <CornerDownLeft className="w-2.5 h-2.5" />
              </span>{" "}
              打开 / 插入
            </span>
          </div>
          <span>真实目录实时同步 · 技能 {effectiveSkills.length} · MCP {liveMcps.length} · 工具 {liveTools.length}</span>
        </div>
      </div>
    </div>,
    document.body,
  );
};
