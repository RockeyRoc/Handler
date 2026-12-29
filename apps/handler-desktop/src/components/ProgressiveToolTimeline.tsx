import React, { useMemo, useState } from "react";
import {
  Ban,
  Check,
  ChevronDown,
  ChevronRight,
  Clock,
  FileCode2,
  Loader2,
  Minimize2,
  Terminal,
  XCircle,
} from "lucide-react";
import type { TimelineToolStepV090, ToolStatusV090 } from "../types/protocolV090";
import { relativizeWorkspacePath } from "../hooks/useProtocolSwr";

interface ProgressiveToolTimelineProps {
  steps: TimelineToolStepV090[];
  workspaceRoot?: string | null;
  onLoadBlob?: (sha256: string) => Promise<string>;
}

const STATUS_META: Record<
  ToolStatusV090,
  { label: string; className: string; icon: React.ReactNode }
> = {
  succeeded: {
    label: "成功",
    className: "text-emerald-300 bg-emerald-500/10 border-emerald-500/30",
    icon: <Check className="w-3 h-3" />,
  },
  failed: {
    label: "失败",
    className: "text-rose-300 bg-rose-500/10 border-rose-500/30",
    icon: <XCircle className="w-3 h-3" />,
  },
  denied: {
    label: "已拒绝",
    className: "text-amber-300 bg-amber-500/10 border-amber-500/30",
    icon: <Ban className="w-3 h-3" />,
  },
  timed_out: {
    label: "超时",
    className: "text-orange-300 bg-orange-500/10 border-orange-500/30",
    icon: <Clock className="w-3 h-3" />,
  },
  cancelled: {
    label: "已取消",
    className: "text-zinc-300 bg-zinc-500/15 border-zinc-500/30",
    icon: <XCircle className="w-3 h-3" />,
  },
  // UI-2 & T104 redline: NEVER render async_started as completed!
  async_started: {
    label: "后台运行中",
    className: "text-sky-300 bg-sky-500/10 border-sky-500/30",
    icon: <Loader2 className="w-3 h-3 animate-spin" />,
  },
};

function summarizeStepGroup(steps: TimelineToolStepV090[]): string {
  let reads = 0;
  let cmds = 0;
  let other = 0;
  for (const s of steps) {
    const n = s.tool_name.toLowerCase();
    if (n.includes("read") || n.includes("grep") || n.includes("glob")) {
      reads += 1;
    } else if (n.includes("bash") || n.includes("shell") || n.includes("exec")) {
      cmds += 1;
    } else {
      other += 1;
    }
  }
  const parts: string[] = [];
  if (reads > 0) parts.push(`读取 ${reads} 个文件`);
  if (cmds > 0) parts.push(`运行 ${cmds} 条命令`);
  if (other > 0) parts.push(`执行 ${other} 项操作`);
  return parts.join(" · ") || `${steps.length} 个步骤`;
}

/**
 * Claude-style two-level progressive collapsible tool timeline (`design-v0-9-0.md` §7.3.1 & UI-2).
 * Level 0: Single quiet merged summary line (+ up to 2 artifact pills + `+N`).
 * Level 1: Individual step rows with `attempt_id` & honest 6-state badges.
 * Level 2: Structured Request/Response or lazy-loaded `blobs/<sha256>` raw output.
 */
export const ProgressiveToolTimeline: React.FC<ProgressiveToolTimelineProps> = ({
  steps,
  workspaceRoot,
  onLoadBlob,
}) => {
  const [groupOpen, setGroupOpen] = useState(false);
  const [expandedStepIds, setExpandedStepIds] = useState<Record<string, boolean>>({});
  const [loadedBlobs, setLoadedBlobs] = useState<Record<string, string>>({});
  const [loadingBlobSha, setLoadingBlobSha] = useState<string | null>(null);

  const artifacts = useMemo(() => {
    const names = steps
      .map((s) => s.artifact_name)
      .filter((n): n is string => Boolean(n && n.trim()));
    return Array.from(new Set(names));
  }, [steps]);

  const hasNonOk = useMemo(
    () => steps.some((s) => s.status !== "succeeded"),
    [steps],
  );

  if (steps.length === 0) return null;

  const toggleStep = async (step: TimelineToolStepV090) => {
    const key = `${step.tool_call_id}:${step.attempt_id}`;
    const nextOpen = !expandedStepIds[key];
    setExpandedStepIds((prev) => ({ ...prev, [key]: nextOpen }));
    if (nextOpen && step.blob_sha256 && !loadedBlobs[step.blob_sha256] && onLoadBlob) {
      setLoadingBlobSha(step.blob_sha256);
      try {
        const raw = await onLoadBlob(step.blob_sha256);
        setLoadedBlobs((prev) => ({ ...prev, [step.blob_sha256!]: raw }));
      } catch {
        setLoadedBlobs((prev) => ({
          ...prev,
          [step.blob_sha256!]: "[无法加载外部产物 blobs/<sha256>]",
        }));
      } finally {
        setLoadingBlobSha(null);
      }
    }
  };

  return (
    <div className="my-1.5 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-card)]/40 overflow-hidden">
      <button
        type="button"
        onClick={() => setGroupOpen((v) => !v)}
        className="w-full px-3 py-1.5 flex items-center justify-between gap-2 text-left text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]/70 transition-colors"
      >
        <span className="inline-flex items-center gap-1.5 min-w-0">
          {groupOpen ? (
            <ChevronDown className="w-3.5 h-3.5 shrink-0 text-[var(--text-muted)]" />
          ) : (
            <ChevronRight className="w-3.5 h-3.5 shrink-0 text-[var(--text-muted)]" />
          )}
          <Terminal className="w-3.5 h-3.5 shrink-0 text-[var(--text-muted)]" />
          <span className="truncate">{summarizeStepGroup(steps)}</span>
          {hasNonOk && (
            <span className="px-1.5 py-0.2 rounded-full text-[10px] border border-amber-500/30 bg-amber-500/10 text-amber-300 shrink-0">
              含异常/运行中
            </span>
          )}
        </span>

        {artifacts.length > 0 && (
          <span className="inline-flex items-center gap-1 shrink-0">
            {artifacts.slice(0, 2).map((a) => (
              <span
                key={a}
                title={a}
                className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] font-mono text-[var(--text-muted)] max-w-[120px] truncate"
              >
                <FileCode2 className="w-2.5 h-2.5 shrink-0" />
                <span className="truncate">{relativizeWorkspacePath(a, workspaceRoot)}</span>
              </span>
            ))}
            {artifacts.length > 2 && (
              <span className="text-[10px] font-mono text-[var(--text-muted)]">
                +{artifacts.length - 2}
              </span>
            )}
          </span>
        )}
      </button>

      {groupOpen && (
        <div className="border-t border-[var(--border-subtle)] divide-y divide-[var(--border-subtle)]/60">
          {steps.map((step) => {
            const key = `${step.tool_call_id}:${step.attempt_id}`;
            const isStepOpen = Boolean(expandedStepIds[key]);
            const st = STATUS_META[step.status];
            return (
              <div key={key} className="text-[11.5px]">
                <button
                  type="button"
                  onClick={() => void toggleStep(step)}
                  className="w-full px-3 py-1.5 flex items-center justify-between gap-2 text-left hover:bg-[var(--bg-card)]/60 transition-colors"
                >
                  <span className="inline-flex items-center gap-1.5 min-w-0">
                    {isStepOpen ? (
                      <ChevronDown className="w-3 h-3 shrink-0 text-[var(--text-muted)]" />
                    ) : (
                      <ChevronRight className="w-3 h-3 shrink-0 text-[var(--text-muted)]" />
                    )}
                    <span
                      title={step.label}
                      className="truncate text-[var(--text-primary)] font-mono text-[11px]"
                    >
                      {relativizeWorkspacePath(step.label, workspaceRoot)}
                    </span>
                    <span className="text-[10px] font-mono text-[var(--text-muted)] shrink-0">
                      {step.attempt_id}
                    </span>
                  </span>
                  <span className="inline-flex items-center gap-1.5 shrink-0">
                    {typeof step.elapsed_ms === "number" && (
                      <span className="text-[10px] font-mono text-[var(--text-muted)]">
                        {step.elapsed_ms}ms
                      </span>
                    )}
                    <span
                      className={`inline-flex items-center gap-1 px-1.5 py-0.5 rounded-full border text-[10px] ${st.className}`}
                    >
                      {st.icon}
                      <span>{st.label}</span>
                    </span>
                  </span>
                </button>

                {isStepOpen && (
                  <div className="px-4 py-2 bg-[var(--bg-canvas)]/70 space-y-2 border-t border-[var(--border-subtle)]/50">
                    {step.request_preview && (
                      <div>
                        <div className="text-[10px] uppercase tracking-wider text-[var(--text-muted)] mb-0.5">
                          Request
                        </div>
                        <pre className="p-2 rounded-lg bg-black/30 text-[11px] font-mono text-[var(--text-secondary)] overflow-x-auto whitespace-pre-wrap break-all">
                          {step.request_preview}
                        </pre>
                      </div>
                    )}
                    <div>
                      <div className="flex items-center justify-between text-[10px] uppercase tracking-wider text-[var(--text-muted)] mb-0.5">
                        <span>
                          Response{" "}
                          {typeof step.exit_code === "number" ? `(exit ${step.exit_code})` : ""}
                        </span>
                        {step.blob_sha256 && (
                          <span className="font-mono lowercase">
                            blobs/{step.blob_sha256.slice(0, 12)}…
                            {step.blob_byte_len ? ` (${step.blob_byte_len}B)` : ""}
                          </span>
                        )}
                      </div>
                      <pre className="p-2 rounded-lg bg-black/30 text-[11px] font-mono text-[var(--text-secondary)] max-h-60 overflow-auto whitespace-pre-wrap break-all">
                        {step.blob_sha256 && loadingBlobSha === step.blob_sha256
                          ? "按需加载原始输出中…"
                          : step.blob_sha256 && loadedBlobs[step.blob_sha256]
                            ? loadedBlobs[step.blob_sha256]
                            : step.response_preview || "(无输出)"}
                      </pre>
                    </div>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
};

interface CompactionDividerProps {
  keptAnchors: number;
  prunedItems: number;
  summary: string;
}

export const CompactionDivider: React.FC<CompactionDividerProps> = ({
  keptAnchors,
  prunedItems,
  summary,
}) => {
  const [expanded, setExpanded] = useState(false);
  return (
    <div className="my-3">
      <button
        type="button"
        onClick={() => setExpanded((v) => !v)}
        className="w-full flex items-center gap-2 text-[11px] text-[var(--text-muted)] hover:text-[var(--text-secondary)] transition-colors"
      >
        <span className="h-px flex-1 bg-[var(--border-subtle)]" />
        <span className="inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full border border-[var(--border-subtle)] bg-[var(--bg-card)]/60">
          <Minimize2 className="w-3 h-3" />
          <span>Compacted conversation</span>
          <span className="font-mono text-[10px]">
            保留 {keptAnchors} 锚点 · 清理 {prunedItems} 项
          </span>
        </span>
        <span className="h-px flex-1 bg-[var(--border-subtle)]" />
      </button>
      {expanded && (
        <div className="mt-1.5 px-3 py-2 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-card)]/50 text-[11.5px] text-[var(--text-secondary)] whitespace-pre-wrap">
          {summary}
        </div>
      )}
    </div>
  );
};
