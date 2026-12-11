import React, { useMemo, useState } from "react";
import { BookOpen, Folder, GitBranch, Play, Search, X } from "lucide-react";
import type {
  GraphNode,
  RunRecord,
  SkillIndexEntry,
  WorkspaceSummaryDto,
} from "../types/handler";

interface GlobalSearchModalProps {
  open: boolean;
  onClose: () => void;
  workspaces: WorkspaceSummaryDto[];
  runs: RunRecord[];
  nodes: GraphNode[];
  skills: SkillIndexEntry[];
  onSelectWorkspace: (wsPath: string) => void;
  onSelectRun: (runId: string) => void;
  onInsertSkill: (skillName: string) => void;
}

export const GlobalSearchModal: React.FC<GlobalSearchModalProps> = ({
  open,
  onClose,
  workspaces,
  runs,
  nodes,
  skills,
  onSelectWorkspace,
  onSelectRun,
  onInsertSkill,
}) => {
  const [query, setQuery] = useState("");

  const results = useMemo(() => {
    const q = query.trim().toLowerCase();
    const wsMatches = workspaces
      .filter((w) => !q || w.slug.toLowerCase().includes(q))
      .slice(0, 4);
    const runMatches = runs
      .filter((r) => !q || `${r.goal} ${r.target} ${r.id}`.toLowerCase().includes(q))
      .slice(0, 5);
    const nodeMatches = nodes
      .filter((n) => !q || `${n.title} ${n.summary}`.toLowerCase().includes(q))
      .slice(0, 5);
    const skillMatches = skills
      .filter((s) => !q || `${s.meta.name} ${s.meta.summary}`.toLowerCase().includes(q))
      .slice(0, 5);
    return { wsMatches, runMatches, nodeMatches, skillMatches };
  }, [query, workspaces, runs, nodes, skills]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 bg-black/60 backdrop-blur-sm flex items-start justify-center pt-20 px-4"
      onClick={onClose}
    >
      <div
        className="w-full max-w-2xl rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="px-4 py-3 border-b border-[var(--border-subtle)] flex items-center gap-2.5">
          <Search className="w-4 h-4 text-[var(--text-muted)]" />
          <input
            autoFocus
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="搜索项目、历史任务、图谱节点、/Skill..."
            className="flex-1 bg-transparent text-sm text-[var(--text-primary)] outline-none"
          />
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded hover:bg-[var(--bg-card)] text-[var(--text-muted)]"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="max-h-96 overflow-y-auto p-3 space-y-3 text-xs">
          {results.wsMatches.length > 0 && (
            <div className="space-y-1">
              <div className="px-2 text-[11px] font-medium text-[var(--text-muted)]">
                项目工作区
              </div>
              {results.wsMatches.map((w) => (
                <button
                  key={w.path}
                  type="button"
                  onClick={() => {
                    onSelectWorkspace(w.path);
                    onClose();
                  }}
                  className="w-full px-3.5 py-2 rounded-full hover:bg-[var(--bg-card)] flex items-center gap-2 text-left text-[var(--text-primary)]"
                >
                  <Folder className="w-3.5 h-3.5 text-amber-400" />
                  <span>{w.slug}</span>
                </button>
              ))}
            </div>
          )}

          {results.runMatches.length > 0 && (
            <div className="space-y-1">
              <div className="px-2 text-[11px] font-medium text-[var(--text-muted)]">
                任务历史
              </div>
              {results.runMatches.map((r) => (
                <button
                  key={r.id}
                  type="button"
                  onClick={() => {
                    onSelectRun(r.id);
                    onClose();
                  }}
                  className="w-full px-3.5 py-2 rounded-full hover:bg-[var(--bg-card)] flex items-center justify-between gap-2 text-left"
                >
                  <span className="flex items-center gap-2 text-[var(--text-primary)] truncate">
                    <Play className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                    <span className="truncate">{r.goal || r.target}</span>
                  </span>
                  <span className="font-mono text-[10px] text-[var(--text-muted)]">
                    {r.id}
                  </span>
                </button>
              ))}
            </div>
          )}

          {results.nodeMatches.length > 0 && (
            <div className="space-y-1">
              <div className="px-2 text-[11px] font-medium text-[var(--text-muted)]">
                图谱节点
              </div>
              {results.nodeMatches.map((n) => (
                <button
                  key={n.id}
                  type="button"
                  onClick={() => {
                    onSelectRun(n.run_id);
                    onClose();
                  }}
                  className="w-full px-3.5 py-2 rounded-full hover:bg-[var(--bg-card)] flex items-center justify-between gap-2 text-left"
                >
                  <span className="flex items-center gap-2 text-[var(--text-primary)] truncate">
                    <GitBranch className="w-3.5 h-3.5 text-sky-400 shrink-0" />
                    <span className="truncate">{n.title}</span>
                  </span>
                  <span className="font-mono text-[10px] text-[var(--text-muted)]">
                    {n.node_type}
                  </span>
                </button>
              ))}
            </div>
          )}

          {results.skillMatches.length > 0 && (
            <div className="space-y-1">
              <div className="px-2 text-[11px] font-medium text-[var(--text-muted)]">
                Skill 技能包
              </div>
              {results.skillMatches.map((s) => (
                <button
                  key={s.meta.name}
                  type="button"
                  onClick={() => {
                    onInsertSkill(s.meta.name);
                    onClose();
                  }}
                  className="w-full px-3.5 py-2 rounded-full hover:bg-[var(--bg-card)] flex items-center justify-between gap-2 text-left"
                >
                  <span className="flex items-center gap-2 font-mono text-emerald-300">
                    <BookOpen className="w-3.5 h-3.5" />
                    <span>/{s.meta.name}</span>
                  </span>
                  <span className="text-[11px] text-[var(--text-secondary)] truncate">
                    {s.meta.summary}
                  </span>
                </button>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
