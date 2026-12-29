import React, { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { BookOpen, CornerDownLeft, Folder, GitBranch, Play, X } from "lucide-react";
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
}

interface SearchHit {
  key: string;
  group: "workspace" | "run" | "node" | "skill";
  title: string;
  subtitle?: string;
  badge?: string;
  onActivate: () => void;
}

type SearchCategoryFilter = "all" | "run" | "node" | "workspace" | "skill";

const SEARCH_CATEGORY_TABS: Array<{ id: SearchCategoryFilter; label: string }> = [
  { id: "all", label: "全部" },
  { id: "run", label: "会话" },
  { id: "node", label: "产物" },
  { id: "workspace", label: "项目" },
  { id: "skill", label: "技能" },
];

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
}) => {
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState<SearchCategoryFilter>("all");
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setActiveIndex(0);
      setCategory("all");
      window.setTimeout(() => inputRef.current?.focus(), 0);
    }
  }, [open]);

  const { wsHits, runHits, nodeHits, skillHits, flatHits } = useMemo(() => {
    const q = query.trim().toLowerCase();
    const tokens = q ? q.split(/\s+/).filter(Boolean) : [];
    const matchesAll = (haystack: string) => {
      if (tokens.length === 0) return true;
      const low = haystack.toLowerCase();
      return tokens.every((tok) => low.includes(tok));
    };

    const wsList: SearchHit[] = workspaces
      .filter((w) => !w.is_standalone)
      .filter((w) =>
        matchesAll(`${w.display_name || ""} ${w.slug} ${w.path} ${w.project_mode || ""}`),
      )
      .slice(0, q ? 8 : 4)
      .map((w) => ({
        key: `ws:${w.path}`,
        group: "workspace",
        title: w.display_name || w.slug,
        subtitle: w.slug !== (w.display_name || w.slug) ? w.slug : w.path,
        badge: (w.project_mode || "pentest").toUpperCase(),
        onActivate: () => {
          onSelectWorkspace(w.path);
          onClose();
        },
      }));

    // Merge current project runs + all standalone runs (deduplicated by run.id)
    const seenRunIds = new Set<string>();
    const combinedRuns: Array<{ run: RunRecord; wsPath: string; isStandalone: boolean }> = [];
    for (const r of runs) {
      if (seenRunIds.add(r.id)) {
        combinedRuns.push({ run: r, wsPath: selectedWorkspace, isStandalone: false });
      }
    }
    for (const sr of standaloneRuns) {
      if (seenRunIds.add(sr.run.id)) {
        combinedRuns.push({ run: sr.run, wsPath: sr.workspace_path, isStandalone: true });
      }
    }

    const rList: SearchHit[] = combinedRuns
      .filter(({ run }) =>
        matchesAll(`${run.title || ""} ${run.goal || ""} ${run.target || ""} ${run.id}`),
      )
      .slice(0, q ? 8 : 5)
      .map(({ run, wsPath, isStandalone }) => ({
        key: `run:${run.id}`,
        group: "run",
        title: run.title || run.goal || run.target || run.id,
        subtitle: run.target && run.target !== run.title ? run.target : undefined,
        badge: isStandalone ? "独立任务" : run.id.slice(0, 12),
        onActivate: () => {
          onSelectRun(run.id, wsPath || undefined);
          onClose();
        },
      }));

    const nList: SearchHit[] = nodes
      .filter((n) => matchesAll(`${n.title || ""} ${n.summary || ""} ${n.node_type || ""}`))
      .slice(0, q ? 8 : 5)
      .map((n) => ({
        key: `node:${n.id}`,
        group: "node",
        title: n.title || n.id,
        subtitle: n.summary ? n.summary.slice(0, 80) : undefined,
        badge: n.node_type,
        onActivate: () => {
          if (onSelectNode) {
            onSelectNode(n);
          } else {
            onSelectRun(n.run_id, selectedWorkspace || undefined);
          }
          onClose();
        },
      }));

    const cleanSkillQuery = q.startsWith("/") ? q.slice(1) : q;
    const skillTokens = cleanSkillQuery ? cleanSkillQuery.split(/\s+/).filter(Boolean) : [];
    const sList: SearchHit[] = skills
      .filter((s) => {
        if (skillTokens.length === 0) return true;
        const hay = `${s.meta.name} ${s.meta.summary || ""} ${(s.meta.triggers ?? []).join(" ")} ${s.meta.category || ""}`.toLowerCase();
        return skillTokens.every((tok) => hay.includes(tok));
      })
      .slice(0, q ? 10 : 6)
      .map((s) => ({
        key: `skill:${s.meta.name}`,
        group: "skill",
        title: `/${s.meta.name}`,
        subtitle: s.meta.summary || "",
        onActivate: () => {
          onInsertSkill(s.meta.name);
          onClose();
        },
      }));

    const visWs = category === "all" || category === "workspace" ? wsList : [];
    const visRuns = category === "all" || category === "run" ? rList : [];
    const visNodes = category === "all" || category === "node" ? nList : [];
    const visSkills = category === "all" || category === "skill" ? sList : [];

    return {
      wsHits: visWs,
      runHits: visRuns,
      nodeHits: visNodes,
      skillHits: visSkills,
      flatHits: [...visWs, ...visRuns, ...visNodes, ...visSkills],
    };
  }, [
    query,
    category,
    workspaces,
    runs,
    standaloneRuns,
    selectedWorkspace,
    nodes,
    skills,
    onSelectWorkspace,
    onSelectRun,
    onSelectNode,
    onInsertSkill,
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
      } else if (e.key === "ArrowRight" && !query.trim()) {
        e.preventDefault();
        setCategory((prev) => {
          const i = SEARCH_CATEGORY_TABS.findIndex((t) => t.id === prev);
          return SEARCH_CATEGORY_TABS[(i + 1) % SEARCH_CATEGORY_TABS.length].id;
        });
      } else if (e.key === "ArrowLeft" && !query.trim()) {
        e.preventDefault();
        setCategory((prev) => {
          const i = SEARCH_CATEGORY_TABS.findIndex((t) => t.id === prev);
          return SEARCH_CATEGORY_TABS[(i - 1 + SEARCH_CATEGORY_TABS.length) % SEARCH_CATEGORY_TABS.length].id;
        });
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setActiveIndex((prev) => (flatHits.length === 0 ? 0 : (prev + 1) % flatHits.length));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setActiveIndex((prev) =>
          flatHits.length === 0 ? 0 : (prev - 1 + flatHits.length) % flatHits.length,
        );
      } else if (e.key === "Enter") {
        if (flatHits.length > 0) {
          e.preventDefault();
          const hit = flatHits[Math.min(activeIndex, flatHits.length - 1)];
          hit?.onActivate();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, flatHits, activeIndex, onClose, query]);

  if (!open) return null;

  let runningIndex = 0;
  const renderGroup = (
    label: string,
    items: SearchHit[],
    renderIcon: (item: SearchHit) => React.ReactNode,
  ) => {
    if (items.length === 0) return null;
    return (
      <div className="space-y-1">
        <div className="px-2.5 text-[11px] font-medium text-[var(--text-muted)]">{label}</div>
        {items.map((item) => {
          const idx = runningIndex++;
          const isActive = idx === activeIndex;
          return (
            <button
              key={item.key}
              type="button"
              onMouseEnter={() => setActiveIndex(idx)}
              onClick={item.onActivate}
              className={`w-full px-3 py-2 rounded-xl flex items-center justify-between gap-3 text-left transition ${
                isActive
                  ? "bg-[var(--bg-card-active)] ring-1 ring-[var(--border-strong)]"
                  : "hover:bg-[var(--bg-card)]"
              }`}
            >
              <span
                className={`flex items-center gap-2 min-w-0 ${
                  item.group === "skill"
                    ? "font-mono text-emerald-300 shrink-0 whitespace-nowrap max-w-[44%]"
                    : "text-[var(--text-primary)] flex-1"
                }`}
              >
                <span className="shrink-0">{renderIcon(item)}</span>
                <span className="truncate">{item.title}</span>
              </span>
              {item.subtitle && (
                <span className="text-[11px] text-[var(--text-secondary)] truncate min-w-0 flex-1 text-right">
                  {item.subtitle}
                </span>
              )}
              {item.badge && (
                <span className="font-mono text-[10px] text-[var(--text-muted)] px-1.5 py-0.5 rounded bg-[var(--bg-canvas)] border border-[var(--border-subtle)] shrink-0 whitespace-nowrap">
                  {item.badge}
                </span>
              )}
            </button>
          );
        })}
      </div>
    );
  };

  const modal = (
    <div
      className="fixed inset-0 z-[110] bg-black/55 backdrop-blur-[2px] flex items-start justify-center pt-[16vh] px-4"
      onClick={onClose}
    >
      <div
        className="w-full max-w-[600px] rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="px-4 pt-3.5 pb-2 flex items-center gap-2.5">
          <input
            ref={inputRef}
            autoFocus
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="搜索项目、会话、产物、技能..."
            className="flex-1 bg-transparent text-[14px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none"
          />
          {query && (
            <button
              type="button"
              onClick={() => setQuery("")}
              className="px-2 py-0.5 rounded-md text-[11px] bg-white/[0.06] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            >
              清空
            </button>
          )}
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded-lg hover:bg-white/[0.07] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition-colors"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* UI-6 / Reference Video frame_002 Category Filter Pills */}
        <div className="px-4 pb-3 border-b border-[var(--border-subtle)] flex items-center gap-1.5 overflow-x-auto">
          {SEARCH_CATEGORY_TABS.map((tab) => {
            const active = category === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                onClick={() => setCategory(tab.id)}
                className={`px-2.5 py-1 rounded-lg text-[12px] transition-colors shrink-0 ${
                  active
                    ? "bg-[var(--bg-pill-active)] text-[var(--text-primary)] font-medium"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-white/[0.05]"
                }`}
              >
                {tab.label}
              </button>
            );
          })}
        </div>

        <div className="min-h-[210px] max-h-[380px] overflow-y-auto p-3 space-y-3 text-xs">
          {flatHits.length === 0 ? (
            <div className="py-12 text-center space-y-3">
              <div className="text-[13px] font-medium text-[var(--text-primary)]">
                {query
                  ? `未找到与「${query}」匹配的内容`
                  : `当前分类暂无结果`}
              </div>
              {category !== "all" && (
                <button
                  type="button"
                  onClick={() => setCategory("all")}
                  className="px-3.5 py-1.5 rounded-lg bg-[var(--bg-pill-active)] hover:bg-white/[0.14] text-[12px] font-medium text-[var(--text-primary)] transition-colors"
                >
                  搜索全部
                </button>
              )}
            </div>
          ) : (
            <>
              {renderGroup("项目工作区", wsHits, () => (
                <Folder className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
              ))}
              {renderGroup("任务历史", runHits, () => (
                <Play className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
              ))}
              {renderGroup("图谱产物", nodeHits, () => (
                <GitBranch className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
              ))}
              {renderGroup("Skill 技能包", skillHits, () => (
                <BookOpen className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
              ))}
            </>
          )}
        </div>

        {/* Exact reference video frame_002 keycap footer */}
        <div className="px-4 py-2.5 border-t border-[var(--border-subtle)] bg-black/15 flex items-center justify-between text-[11px] text-[var(--text-muted)]">
          <div className="flex items-center gap-3.5">
            <span className="inline-flex items-center gap-1.5">
              <span>关闭</span>
              <kbd className="kbd-cap">Esc</kbd>
            </span>
            <span className="inline-flex items-center gap-1">
              <span>切类型</span>
              <kbd className="kbd-cap">←</kbd>
              <kbd className="kbd-cap">→</kbd>
            </span>
            <span className="inline-flex items-center gap-1.5">
              <span>筛选</span>
              <kbd className="kbd-cap">/</kbd>
            </span>
          </div>
          <span className="inline-flex items-center gap-1.5">
            <span>打开</span>
            <kbd className="kbd-cap">
              <CornerDownLeft className="w-2.5 h-2.5" />
            </kbd>
          </span>
        </div>
      </div>
    </div>
  );

  if (typeof document !== "undefined") {
    return createPortal(modal, document.body);
  }
  return modal;
};
