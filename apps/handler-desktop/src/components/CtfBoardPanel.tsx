import React, { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  Flag,
  FolderOpen,
  Play,
  RefreshCw,
  Server,
} from "lucide-react";
import {
  getCtfBoardSnapshot,
  isTauriRuntime,
  openLocalPath,
  subscribeRunsUpdated,
  subscribeWorkspacesUpdated,
  type CtfBoardSnapshotDto,
  type CtfChallengeLedgerEntryDto,
} from "../api/bridge";

interface CtfBoardPanelProps {
  workspacePath: string;
  onSelectRun: (runId: string) => void;
  onStatusToast: (message: string) => void;
}

const CATEGORY_ORDER = [
  "web",
  "pwn",
  "reverse",
  "crypto",
  "misc",
  "ai",
  "other",
] as const;

const CATEGORY_LABELS: Record<string, string> = {
  web: "Web",
  pwn: "Pwn",
  reverse: "Reverse",
  crypto: "Crypto",
  misc: "Misc",
  ai: "AI",
  other: "其他",
};

// Remount the state as well as the subscription when the project changes.
// An outstanding request from A can never populate B's panel, even for one frame.
export const CtfBoardPanel: React.FC<CtfBoardPanelProps> = (props) => (
  <WorkspaceBoard key={props.workspacePath} {...props} />
);

const WorkspaceBoard: React.FC<CtfBoardPanelProps> = ({
  workspacePath,
  onSelectRun,
  onStatusToast,
}) => {
  const [snapshot, setSnapshot] = useState<CtfBoardSnapshotDto | null>(null);
  const [activeCategory, setActiveCategory] = useState<string>("all");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const refresh = useRef<() => void>(() => {});

  useEffect(() => {
    if (!workspacePath || !isTauriRuntime()) {
      setError(workspacePath ? "预览模式不读取本地赛题数据" : "尚未选择工作区");
      return;
    }
    let disposed = false;
    let inFlight = false;
    let pending = false;
    let timer: number | undefined;
    let lastSuccess = "";
    let previous = "";
    const unsubscribers: Array<() => void> = [];
    const subscribe = (subscription: Promise<() => void>) => {
      void subscription.then((unsubscribe) => {
        if (disposed) unsubscribe();
        else unsubscribers.push(unsubscribe);
      }).catch(() => { /* Visible-only polling still tracks local edits. */ });
    };
    const load = async (manual = false) => {
      window.clearTimeout(timer);
      if (disposed || document.hidden) return;
      if (inFlight) {
        pending = true;
        return;
      }
      inFlight = true;
      if (manual) setLoading(true);
      try {
        const data = await getCtfBoardSnapshot(workspacePath);
        if (disposed) return;
        const serialized = JSON.stringify(data);
        if (serialized !== previous) {
          previous = serialized;
          setSnapshot(data);
        }
        lastSuccess = new Date().toLocaleTimeString();
        setError("");
      } catch (e) {
        if (!disposed) {
          const suffix = lastSuccess ? ` · 保留 ${lastSuccess} 的快照` : "";
          setError(`看板读取失败：${String(e)}${suffix}`);
        }
      } finally {
        inFlight = false;
        if (!disposed) {
          if (manual) setLoading(false);
          // Never accumulate concurrent requests on slow network filesystems.
          if (!document.hidden) timer = window.setTimeout(() => void load(), pending ? 150 : 5000);
          pending = false;
        }
      }
    };
    const invalidate = () => {
      window.clearTimeout(timer);
      if (disposed || document.hidden) return;
      if (inFlight) {
        pending = true;
        return;
      }
      timer = window.setTimeout(() => void load(), 120);
    };
    refresh.current = () => void load(true);
    subscribe(listen<{ workspace_path: string }>("handler://ctf-board-updated", ({ payload }) => {
      if (payload.workspace_path === workspacePath) invalidate();
    }));
    subscribe(subscribeRunsUpdated(({ workspace_path }) => {
      if (!workspace_path || workspace_path === workspacePath) invalidate();
    }));
    subscribe(subscribeWorkspacesUpdated(({ path }) => {
      if (!path || path === workspacePath) invalidate();
    }));
    document.addEventListener("visibilitychange", invalidate);
    window.addEventListener("focus", invalidate);
    refresh.current();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", invalidate);
      window.removeEventListener("focus", invalidate);
      for (const unsubscribe of unsubscribers) unsubscribe();
    };
  }, [workspacePath]);

  const challenges: CtfChallengeLedgerEntryDto[] = snapshot?.challenges ?? [];
  const filteredChallenges =
    activeCategory === "all"
      ? challenges
      : challenges.filter((c) => c.category === activeCategory);

  const hasKnownTotal =
    typeof snapshot?.known_total_challenges === "number" &&
    snapshot.known_total_challenges > 0;

  const headerMetric = hasKnownTotal
    ? `已解 ${snapshot?.solved_count ?? 0} / ${snapshot?.known_total_challenges} · 总得分 ${snapshot?.earned_score ?? 0}${
        snapshot?.known_max_score ? ` / ${snapshot.known_max_score}` : ""
      } · 活跃容器 ${snapshot?.active_containers ?? 0}/${snapshot?.max_containers ?? 3}`
    : `已记录 ${snapshot?.recorded_count ?? 0} 题 · 已拿 Flag ${snapshot?.total_verified_flags ?? 0}`;

  const renderStatusBadge = (ch: CtfChallengeLedgerEntryDto) => {
    const verifiedCount = ch.verified_flags?.length ?? 0;
    const totalFlags = Math.max(1, ch.total_flags || 1);
    const isVerifiedSolved = verifiedCount > 0 && verifiedCount >= totalFlags;
    const isPartial = verifiedCount > 0 && verifiedCount < totalFlags;
    if (isVerifiedSolved) {
      return (
        <span className="shrink-0 px-1.5 py-0.5 rounded-full border text-[9.5px] font-medium bg-emerald-500/15 text-emerald-400 border-emerald-500/35">
          已确认 Flag
        </span>
      );
    }
    if (isPartial) {
      return (
        <span className="shrink-0 px-1.5 py-0.5 rounded-full border text-[9.5px] font-medium bg-amber-500/15 text-amber-300 border-amber-500/35">
          {verifiedCount}/{totalFlags}
        </span>
      );
    }
    if (ch.status === "closed") {
      return (
        <span className="shrink-0 px-1.5 py-0.5 rounded-full border text-[9.5px] font-medium bg-zinc-500/15 text-zinc-400 border-zinc-500/35">
          已关闭
        </span>
      );
    }
    if (ch.status === "stalled") {
      return (
        <span className="shrink-0 px-1.5 py-0.5 rounded-full border text-[9.5px] font-medium bg-rose-500/15 text-rose-400 border-rose-500/35">
          已挂起
        </span>
      );
    }
    return (
      <span className="shrink-0 px-1.5 py-0.5 rounded-full border text-[9.5px] font-medium bg-sky-500/15 text-sky-400 border-sky-500/35">
        {ch.status === "solving" ? "解题中" : "待解"}
      </span>
    );
  };

  const joinPath = (base: string, rel: string) => {
    const sep = base.includes("\\") ? "\\" : "/";
    return `${base.replace(/[\\/]+$/, "")}${sep}${rel.replace(/[\\/]+/g, sep)}`;
  };

  return (
    <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-3">
      <div className="flex items-center justify-between gap-2">
        <span className="text-xs font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
          <Flag className="w-3.5 h-3.5 text-emerald-400" />
          <span>赛题进度看板</span>
          <span className="px-1.5 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-[9px] font-mono text-emerald-300 uppercase">
            CTF · 7 类
          </span>
        </span>
        <button
          type="button"
          onClick={() => refresh.current()}
          disabled={loading}
          className="p-1 rounded-full hover:bg-[var(--bg-canvas)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
          title="刷新赛题账本"
        >
          <RefreshCw className={`w-3 h-3 ${loading ? "animate-spin" : ""}`} />
        </button>
      </div>

      {error && (
        <div role="status" className="text-[11px] text-amber-500 break-words">{error}</div>
      )}
      {!snapshot && !error && <div className="text-xs text-[var(--text-muted)]">正在读取赛题目录和账本…</div>}
      {snapshot && (
        <>
          <div className="text-[10.5px] font-mono text-[var(--text-secondary)] px-2.5 py-1.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)]">
            {headerMetric}
          </div>

          {/* 7 Standard Categories + All */}
          <div className="flex flex-wrap gap-1">
            <button
              type="button"
              onClick={() => setActiveCategory("all")}
              className={`px-2 py-0.5 rounded-full text-[10px] border transition ${
                activeCategory === "all"
                  ? "bg-emerald-500/20 border-emerald-500/45 text-emerald-300"
                  : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              }`}
            >
              全部 {snapshot?.recorded_count ?? 0}
            </button>
            {CATEGORY_ORDER.map((cat) => {
              const item = snapshot?.categories.find((c) => c.category === cat);
              const solved = item?.solved ?? 0;
              const recorded = item?.recorded ?? 0;
              const knownTotal = item?.known_total;
              const countText =
                typeof knownTotal === "number" && knownTotal > 0
                  ? `${solved}/${knownTotal}`
                  : `${solved}/${recorded}`;
              return (
                <button
                  key={cat}
                  type="button"
                  onClick={() => setActiveCategory(cat)}
                  className={`px-2 py-0.5 rounded-full text-[10px] border transition ${
                    activeCategory === cat
                      ? "bg-emerald-500/20 border-emerald-500/45 text-emerald-300"
                      : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  {CATEGORY_LABELS[cat]} <span className="font-mono">{countText}</span>
                </button>
              );
            })}
          </div>

          {filteredChallenges.length === 0 ? (
            <div className="py-4 px-3 rounded-xl bg-[var(--bg-canvas)] border border-dashed border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)] text-center">
              当前分类暂无赛题。看板读取本地赛题目录和账本，完成对话不代表平台已确认。
            </div>
          ) : (
            <div className="space-y-1.5 max-h-[280px] overflow-y-auto pr-0.5">
              {filteredChallenges.map((ch) => {
                const totalFlags = Math.max(1, ch.total_flags || 1);
                const catLabel = CATEGORY_LABELS[ch.category] ?? ch.category;
                return (
                  <div
                    key={ch.challenge_id}
                    className="p-2.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] transition space-y-1.5"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <div className="min-w-0 flex items-center gap-1.5">
                        <span className="shrink-0 px-1.5 py-0.2 rounded bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[9px] font-mono text-[var(--text-muted)]">
                          {catLabel}
                        </span>
                        <button
                          type="button"
                          onClick={() => {
                            if (ch.run_id) onSelectRun(ch.run_id);
                          }}
                          className="text-left text-[11.5px] font-medium text-[var(--text-primary)] truncate hover:underline"
                          title={ch.title || ch.challenge_id}
                        >
                          {ch.title || ch.challenge_id}
                        </button>
                      </div>
                      {renderStatusBadge(ch)}
                    </div>

                    <div className="flex items-center justify-between gap-2 text-[10px] text-[var(--text-muted)]">
                      <div className="flex items-center gap-2 min-w-0">
                        {ch.score > 0 && (
                          <span className="font-mono text-[var(--text-secondary)]">{ch.score} pts</span>
                        )}
                        {totalFlags > 1 && (
                          <span className="font-mono">
                            Flag {ch.verified_flags.length}/{totalFlags}
                          </span>
                        )}
                        <span className="inline-flex items-center gap-0.5">
                          <Server className="w-2.5 h-2.5" />
                          {ch.container_state === "running"
                            ? "运行中"
                            : ch.container_state === "closed"
                              ? "已关闭"
                              : "未启动"}
                        </span>
                      </div>

                      <div className="flex items-center gap-1 shrink-0">
                        {ch.verified_flags.length > 0 && (
                          <span className="text-emerald-500">内容已隐藏</span>
                        )}
                        {ch.challenge_dir && (
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              void openLocalPath(joinPath(workspacePath, ch.challenge_dir!))
                                .catch(() => onStatusToast("无法打开赛题目录，请刷新看板"));
                            }}
                            className="p-1 rounded-md hover:bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                            title={`打开独立赛题目录: ${ch.challenge_dir}`}
                          >
                            <FolderOpen className="w-3 h-3" />
                          </button>
                        )}
                        {ch.run_id && (
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              onSelectRun(ch.run_id!);
                            }}
                            className="p-1 rounded-md hover:bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                            title="跳转该题独立会话"
                          >
                            <Play className="w-3 h-3" />
                          </button>
                        )}
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </>
      )}
    </div>
  );
};
