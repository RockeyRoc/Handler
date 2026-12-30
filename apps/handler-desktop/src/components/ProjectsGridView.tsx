import React, { useEffect, useMemo, useState } from "react";
import {
  ArrowDownUp,
  Coins,
  Folder,
  Pin,
  Plus,
  Search,
  Sparkles,
} from "lucide-react";
import { v080Rpc, type ProjectUsageSummaryDto } from "../api/v080Rpc";
import type { WorkspaceSummaryDto } from "../types/handler";

export interface ProjectGridCardItem extends WorkspaceSummaryDto {
  name?: string;
  project_slug?: string;
  updated_at?: string;
}

interface ProjectsGridViewProps {
  workspaces: ProjectGridCardItem[];
  activeWorkspacePath: string;
  pinnedPaths: string[];
  onTogglePin: (workspacePath: string) => void;
  onSelectWorkspace: (ws: ProjectGridCardItem) => void;
  onOpenCreateProject: () => void;
}

function formatCompactTokens(n: number): string {
  if (!n || n <= 0) return "0";
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(2)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}k`;
  return String(n);
}

/**
 * M5 §6.2: Projects 2-Column Overview Page (aligned with Claude Projects layout).
 * Features editorial serif heading, search/sort/create controls, pin thumbtack,
 * and live M8 Token Usage badge per project.
 */
export const ProjectsGridView: React.FC<ProjectsGridViewProps> = ({
  workspaces,
  activeWorkspacePath,
  pinnedPaths,
  onTogglePin,
  onSelectWorkspace,
  onOpenCreateProject,
}) => {
  const [query, setQuery] = useState("");
  const [sortBy, setSortBy] = useState<"recent" | "name" | "tokens">("recent");
  const [usageMap, setUsageMap] = useState<Record<string, ProjectUsageSummaryDto>>({});

  useEffect(() => {
    let alive = true;
    const slugs = workspaces.map((w) => w.project_slug || w.slug || w.display_name || "").filter(Boolean).slice(0, 40);
    Promise.all(
      slugs.map((slug) =>
        v080Rpc<ProjectUsageSummaryDto>("usage/project_summary", {
          project_id: slug,
          range: "all",
        })
          .then((res) => [slug, res] as const)
          .catch(() => null),
      ),
    ).then((pairs) => {
      if (!alive) return;
      const next: Record<string, ProjectUsageSummaryDto> = {};
      for (const p of pairs) {
        if (p) next[p[0]] = p[1];
      }
      setUsageMap(next);
    });
    return () => {
      alive = false;
    };
  }, [workspaces]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = workspaces.filter((ws) => {
      if (!q) return true;
      return (
        (ws.name || ws.display_name || ws.slug).toLowerCase().includes(q) ||
        ws.path.toLowerCase().includes(q) ||
        (ws.project_slug || ws.slug || "").toLowerCase().includes(q)
      );
    });
    const pinnedSet = new Set(pinnedPaths);
    return [...list].sort((a, b) => {
      const ap = pinnedSet.has(a.path) ? 1 : 0;
      const bp = pinnedSet.has(b.path) ? 1 : 0;
      if (ap !== bp) return bp - ap;
      if (sortBy === "name") return (a.name || a.display_name || a.slug).localeCompare(b.name || b.display_name || b.slug);
      if (sortBy === "tokens") {
        const at = usageMap[a.project_slug || a.slug || a.name || ""]?.total_tokens ?? 0;
        const bt = usageMap[b.project_slug || b.slug || b.name || ""]?.total_tokens ?? 0;
        return bt - at;
      }
      return (b.updated_at || "").localeCompare(a.updated_at || "");
    });
  }, [workspaces, query, sortBy, pinnedPaths, usageMap]);

  return (
    <div className="h-full overflow-y-auto px-8 py-7 bg-[var(--bg-canvas)] text-[var(--text-primary)] animate-view-enter">
      <div className="max-w-[960px] mx-auto space-y-6">
        {/* Header */}
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div>
            <h1 className="font-editorial-serif text-[30px] leading-tight tracking-tight text-[var(--text-primary)]">
              项目
            </h1>
            <p className="text-[12.5px] text-[var(--text-muted)] mt-1">
              统一管理工作区目录、上下文记忆与全链路 Token 用量 · 共 {workspaces.length} 个项目
            </p>
          </div>
          <div className="flex items-center gap-2">
            <div className="relative">
              <Search className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-3 top-1/2 -translate-y-1/2" />
              <input
                type="text"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="搜索项目..."
                className="pl-8 pr-3 py-1.5 w-52 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[12.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none focus:border-[var(--ring-card-focus)]"
              />
            </div>

            <button
              type="button"
              onClick={() =>
                setSortBy((prev) =>
                  prev === "recent" ? "name" : prev === "name" ? "tokens" : "recent",
                )
              }
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
              title="切换排序方式"
            >
              <ArrowDownUp className="w-3.5 h-3.5" />
              <span>
                {sortBy === "recent" ? "最近活跃" : sortBy === "name" ? "名称" : "Token 用量"}
              </span>
            </button>

            <button
              type="button"
              onClick={onOpenCreateProject}
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[12.5px] font-medium hover:opacity-90 transition"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>新建项目</span>
            </button>
          </div>
        </div>

        {/* 2-Column Project Cards Grid */}
        {filtered.length === 0 ? (
          <div className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-card)] p-12 text-center">
            <Folder className="w-8 h-8 text-[var(--text-muted)] mx-auto mb-3 stroke-[1.5]" />
            <div className="text-[14px] text-[var(--text-primary)] font-medium">
              {query ? "未找到匹配的项目" : "还没有项目"}
            </div>
            <p className="text-[12px] text-[var(--text-muted)] mt-1">
              点击右上角「新建项目」绑定本地目录，立即开始对话与任务编排。
            </p>
          </div>
        ) : (
          <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
            {filtered.map((ws) => {
              const isPinned = pinnedPaths.includes(ws.path);
              const isActive = ws.path === activeWorkspacePath;
              const usage = usageMap[ws.project_slug || ws.slug || ws.name || ""];
              const totalTok = usage?.total_tokens ?? 0;
              const cachePct = usage?.cache_hit_pct ?? 0;

              return (
                <div
                  key={ws.path}
                  onClick={() => onSelectWorkspace(ws)}
                  className={`group relative rounded-2xl border p-5 cursor-pointer transition-all duration-150 bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] ${
                    isActive
                      ? "border-[var(--ring-card-focus)]"
                      : "border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                  }`}
                >
                  <div className="flex items-start justify-between gap-3">
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <Folder className="w-4 h-4 text-[var(--text-secondary)] shrink-0 stroke-[1.75]" />
                        <h3 className="text-[15px] font-medium text-[var(--text-primary)] truncate">
                          {ws.name}
                        </h3>
                      </div>
                      <p className="text-[11.5px] font-mono text-[var(--text-muted)] truncate mt-1.5">
                        {ws.path}
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        onTogglePin(ws.path);
                      }}
                      title={isPinned ? "取消置顶" : "置顶项目"}
                      className={`p-1.5 rounded-lg transition ${
                        isPinned
                          ? "text-[var(--accent-coral)] bg-[var(--bg-pill-active)]"
                          : "text-[var(--text-muted)] opacity-0 group-hover:opacity-100 hover:bg-[var(--bg-pill-hover)]"
                      }`}
                    >
                      <Pin className="w-3.5 h-3.5" />
                    </button>
                  </div>

                  <div className="mt-4 pt-3 border-t border-[var(--border-subtle)] flex items-center justify-between text-[11.5px] text-[var(--text-muted)]">
                    <div className="flex items-center gap-3">
                      <span className="inline-flex items-center gap-1">
                        <Coins className="w-3 h-3" />
                        <span>{totalTok > 0 ? `${formatCompactTokens(totalTok)} tok` : "暂无用量"}</span>
                      </span>
                      {totalTok > 0 && (
                        <span className="inline-flex items-center gap-1 text-emerald-400/90">
                          <Sparkles className="w-3 h-3" />
                          <span>Cache {cachePct.toFixed(1)}%</span>
                        </span>
                      )}
                    </div>
                    <span>{ws.updated_at ? ws.updated_at.slice(0, 10) : ""}</span>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
};
