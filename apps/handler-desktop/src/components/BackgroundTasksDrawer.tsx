import React, { useMemo } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  Activity,
  CheckCircle2,
  ExternalLink,
  Loader2,
  PanelRightClose,
  Square,
  Terminal,
  X,
  XCircle,
} from "lucide-react";
import type { RunRecord } from "../types/handler";

export interface BackgroundTaskItem {
  id: string;
  title: string;
  target: string;
  workspacePath: string;
  status: "running" | "completed" | "aborted" | "error";
  modelProfile?: string;
  createdAt?: string;
  preview?: string;
  run?: RunRecord;
}

interface BackgroundTasksDrawerProps {
  open: boolean;
  onClose: () => void;
  tasks: BackgroundTaskItem[];
  onOpenTask: (item: BackgroundTaskItem) => void;
  onCancelTask: (runId: string) => void;
}

function formatRel(iso?: string): string {
  if (!iso) return "";
  const ts = Date.parse(iso);
  if (Number.isNaN(ts)) return "";
  const diff = Math.max(0, Math.floor((Date.now() - ts) / 1000));
  if (diff < 60) return "刚刚";
  if (diff < 3600) return `${Math.floor(diff / 60)}分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}小时前`;
  return `${Math.floor(diff / 86400)}天前`;
}

/**
 * Antigravity-style Background Tasks Drawer:
 * Lists active running background tasks (with live cancel + jump) and recently completed runs.
 */
export interface BackgroundTasksDockedPanelProps {
  tasks: BackgroundTaskItem[];
  onOpenTask: (item: BackgroundTaskItem) => void;
  onCancelTask: (runId: string) => void;
}

/**
 * v0.6.1 Docked Right-Panel view for Background Tasks (no full-screen overlay backdrop).
 */
export const BackgroundTasksDockedPanel: React.FC<BackgroundTasksDockedPanelProps> = ({
  tasks,
  onOpenTask,
  onCancelTask,
}) => {
  const { active, finished } = useMemo(() => {
    const a: BackgroundTaskItem[] = [];
    const f: BackgroundTaskItem[] = [];
    for (const t of tasks) {
      if (t.status === "running") a.push(t);
      else f.push(t);
    }
    return { active: a, finished: f };
  }, [tasks]);

  return (
    <div className="h-full flex flex-col min-h-0">
      <div className="px-3.5 py-2 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 shrink-0">
        <div className="inline-flex items-center gap-2 text-xs font-semibold text-[var(--text-primary)]">
          <Activity className="w-3.5 h-3.5 text-sky-400" />
          <span>后台任务 ({tasks.length})</span>
        </div>
        {active.length > 0 && (
          <span className="px-2 py-0.5 rounded-full bg-sky-500/15 text-sky-300 font-mono text-[10px]">
            {active.length} 运行中
          </span>
        )}
      </div>

      <div className="flex-1 overflow-y-auto px-3.5 py-3.5 space-y-5 text-xs">
        <section className="space-y-2">
          <div className="text-[11px] font-medium text-[var(--text-muted)] flex items-center gap-1.5">
            <span>活跃</span>
            <span>·</span>
            <span className="font-mono">{active.length}</span>
          </div>
          {active.length === 0 ? (
            <div className="text-[11.5px] text-[var(--text-muted)] py-1">
              当前没有运行中的后台任务
            </div>
          ) : (
            <div className="space-y-2">
              {active.map((t) => (
                <div
                  key={t.id}
                  className="p-2.5 rounded-2xl bg-[var(--bg-canvas)] border border-sky-500/30 space-y-1.5"
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="flex items-center gap-2 min-w-0">
                      <Loader2 className="w-3.5 h-3.5 text-sky-400 animate-spin shrink-0" />
                      <span className="text-[12px] font-medium text-[var(--text-primary)] truncate">
                        {t.title}
                      </span>
                    </div>
                    <div className="flex items-center gap-1 shrink-0">
                      <button
                        type="button"
                        onClick={() => onOpenTask(t)}
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-white/10 text-[10px] text-zinc-200 hover:bg-white/15 transition"
                      >
                        <ExternalLink className="w-3 h-3" /> 查看
                      </button>
                      <button
                        type="button"
                        onClick={() => onCancelTask(t.id)}
                        className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-rose-500/15 text-[10px] text-rose-300 hover:bg-rose-500/25 transition"
                      >
                        <Square className="w-2.5 h-2.5 fill-current" /> 停止
                      </button>
                    </div>
                  </div>
                  {t.target && (
                    <div className="text-[10px] font-mono text-[var(--text-muted)] truncate">
                      {t.target}
                    </div>
                  )}
                  {t.preview && (
                    <div className="px-2 py-1.5 rounded-xl bg-[#111113] border border-white/[0.06] font-mono text-[10px] text-zinc-400 line-clamp-2">
                      {t.preview}
                    </div>
                  )}
                </div>
              ))}
            </div>
          )}
        </section>

        <section className="space-y-2">
          <div className="text-[11px] font-medium text-[var(--text-muted)] flex items-center gap-1.5">
            <span>已结束</span>
            <span>·</span>
            <span className="font-mono">{finished.length}</span>
          </div>
          {finished.length === 0 ? (
            <div className="text-[11.5px] text-[var(--text-muted)] py-1">
              暂无近期后台任务记录
            </div>
          ) : (
            <div className="space-y-1">
              {finished.slice(0, 30).map((t) => (
                <button
                  key={t.id}
                  type="button"
                  onClick={() => onOpenTask(t)}
                  className="w-full flex items-center justify-between gap-2.5 px-2.5 py-2 rounded-xl hover:bg-white/[0.05] transition text-left group"
                >
                  <div className="flex items-center gap-2 min-w-0">
                    {t.status === "completed" ? (
                      <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                    ) : t.status === "aborted" || t.status === "error" ? (
                      <XCircle className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                    ) : (
                      <Terminal className="w-3.5 h-3.5 text-zinc-400 shrink-0" />
                    )}
                    <div className="min-w-0">
                      <div className="text-[12px] font-medium text-[var(--text-primary)] truncate group-hover:text-white">
                        {t.title}
                      </div>
                      <div className="text-[10px] font-mono text-[var(--text-muted)] truncate">
                        {t.modelProfile || t.target || t.id}
                      </div>
                    </div>
                  </div>
                  <span className="text-[10.5px] text-[var(--text-muted)] shrink-0">
                    {formatRel(t.createdAt)}
                  </span>
                </button>
              ))}
            </div>
          )}
        </section>
      </div>
    </div>
  );
};

export const BackgroundTasksDrawer: React.FC<BackgroundTasksDrawerProps> = ({
  open,
  onClose,
  tasks,
  onOpenTask,
  onCancelTask,
}) => {
  const { active, finished } = useMemo(() => {
    const a: BackgroundTaskItem[] = [];
    const f: BackgroundTaskItem[] = [];
    for (const t of tasks) {
      if (t.status === "running") a.push(t);
      else f.push(t);
    }
    return { active: a, finished: f };
  }, [tasks]);

  return (
    <AnimatePresence>
      {open && (
        <div
          className="fixed inset-0 z-50 flex justify-end bg-black/45"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) onClose();
          }}
        >
          <motion.div
            initial={{ opacity: 0, x: 42, scale: 0.985 }}
            animate={{ opacity: 1, x: 0, scale: 1 }}
            exit={{ opacity: 0, x: 42, scale: 0.985 }}
            transition={{
              delay: 0.03,
              type: "spring",
              stiffness: 380,
              damping: 26,
              mass: 0.85,
            }}
            className="w-full max-w-lg h-full bg-[#19191b] border-l border-[var(--border-strong)] shadow-2xl flex flex-col"
          >
            {/* Header */}
            <div className="px-3.5 py-2.5 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 shrink-0">
              <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-medium text-[var(--text-primary)]">
                <Activity className="w-3.5 h-3.5 text-sky-400" />
                <span>后台任务</span>
                <button
                  type="button"
                  onClick={onClose}
                  className="ml-1 p-0.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-white/10 transition"
                >
                  <X className="w-3 h-3" />
                </button>
              </div>
              <button
                type="button"
                onClick={onClose}
                className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                title="收起面板"
              >
                <PanelRightClose className="w-3.5 h-3.5" />
              </button>
            </div>

            <div className="flex-1 overflow-y-auto px-4 py-4 space-y-6 text-xs">
              {/* 活跃 · N */}
              <section className="space-y-2.5">
                <div className="text-[11.5px] font-medium text-[var(--text-muted)] flex items-center gap-1.5">
                  <span>活跃</span>
                  <span>·</span>
                  <span className="font-mono">{active.length}</span>
                </div>
                {active.length === 0 ? (
                  <div className="text-[12px] text-[var(--text-muted)] py-1">
                    当前没有运行中的后台任务
                  </div>
                ) : (
                  <div className="space-y-2">
                    {active.map((t) => (
                      <div
                        key={t.id}
                        className="p-3 rounded-2xl bg-[var(--bg-canvas)] border border-sky-500/30 space-y-2"
                      >
                        <div className="flex items-start justify-between gap-2">
                          <div className="flex items-center gap-2 min-w-0">
                            <Loader2 className="w-3.5 h-3.5 text-sky-400 animate-spin shrink-0" />
                            <span className="text-[12.5px] font-medium text-[var(--text-primary)] truncate">
                              {t.title}
                            </span>
                          </div>
                          <div className="flex items-center gap-1 shrink-0">
                            <button
                              type="button"
                              onClick={() => {
                                onOpenTask(t);
                                onClose();
                              }}
                              className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-white/10 text-[10.5px] text-zinc-200 hover:bg-white/15 transition"
                            >
                              <ExternalLink className="w-3 h-3" /> 查看
                            </button>
                            <button
                              type="button"
                              onClick={() => onCancelTask(t.id)}
                              className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-rose-500/15 text-[10.5px] text-rose-300 hover:bg-rose-500/25 transition"
                            >
                              <Square className="w-2.5 h-2.5 fill-current" /> 停止
                            </button>
                          </div>
                        </div>
                        {t.target && (
                          <div className="text-[10.5px] font-mono text-[var(--text-muted)] truncate">
                            {t.target}
                          </div>
                        )}
                        {t.preview && (
                          <div className="px-2.5 py-1.5 rounded-xl bg-[#111113] border border-white/[0.06] font-mono text-[10.5px] text-zinc-400 line-clamp-2">
                            {t.preview}
                          </div>
                        )}
                      </div>
                    ))}
                  </div>
                )}
              </section>

              {/* 已结束 · N */}
              <section className="space-y-2.5">
                <div className="text-[11.5px] font-medium text-[var(--text-muted)] flex items-center gap-1.5">
                  <span>已结束</span>
                  <span>·</span>
                  <span className="font-mono">{finished.length}</span>
                </div>
                {finished.length === 0 ? (
                  <div className="text-[12px] text-[var(--text-muted)] py-1">
                    暂无近期后台任务记录
                  </div>
                ) : (
                  <div className="space-y-1">
                    {finished.slice(0, 30).map((t) => (
                      <button
                        key={t.id}
                        type="button"
                        onClick={() => {
                          onOpenTask(t);
                          onClose();
                        }}
                        className="w-full flex items-center justify-between gap-3 px-2.5 py-2.5 rounded-xl hover:bg-white/[0.05] transition text-left group"
                      >
                        <div className="flex items-center gap-2.5 min-w-0">
                          {t.status === "completed" ? (
                            <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
                          ) : t.status === "aborted" || t.status === "error" ? (
                            <XCircle className="w-4 h-4 text-amber-400 shrink-0" />
                          ) : (
                            <Terminal className="w-4 h-4 text-zinc-400 shrink-0" />
                          )}
                          <div className="min-w-0">
                            <div className="text-[12.5px] font-medium text-[var(--text-primary)] truncate group-hover:text-white">
                              {t.title}
                            </div>
                            <div className="text-[10.5px] font-mono text-[var(--text-muted)] truncate">
                              {t.modelProfile || t.target || t.id}
                            </div>
                          </div>
                        </div>
                        <span className="text-[11px] text-[var(--text-muted)] shrink-0">
                          {formatRel(t.createdAt)}
                        </span>
                      </button>
                    ))}
                  </div>
                )}
              </section>
            </div>
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
};
