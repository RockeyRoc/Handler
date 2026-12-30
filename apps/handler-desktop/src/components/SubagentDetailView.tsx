import React, { useMemo, useState } from "react";
import {
  ArrowLeft,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  FileText,
  Loader2,
  Send,
  ShieldAlert,
  Square,
  XCircle,
} from "lucide-react";
import type { SubagentPartsDto, SubagentSummaryDto } from "../types/handler";
import type { TimelineToolStepV090 } from "../types/protocolV090";
import { AgentRoleLogo } from "./agents/AgentRoleLogo";
import { ProgressiveToolTimeline, stripInternalDebugTags } from "./ProgressiveToolTimeline";

interface SubagentDetailViewProps {
  summary?: SubagentSummaryDto | null;
  parts: SubagentPartsDto | null;
  loading: boolean;
  onBack: () => void;
  onInterrupt?: (dispatchId: string) => void;
  onSendMessage?: (dispatchId: string, text: string) => Promise<void> | void;
  onOpenFile?: (path: string) => void;
  onStatusToast?: (msg: string) => void;
}

function formatDurationZh(ms: number): string {
  if (!ms || ms < 1000) return `${Math.max(100, ms || 0)} 毫秒`;
  const totalSec = Math.floor(ms / 1000);
  if (totalSec < 60) return `${totalSec} 秒`;
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${mins} 分钟 ${secs} 秒`;
}

function renderInlineRich(text: string, onOpenFile?: (path: string) => void): React.ReactNode {
  const clean = stripInternalDebugTags(text);
  const tokens = clean.split(/(`[^`]+`|\*\*[^*]+\*\*)/g);
  return tokens.map((tok, i) => {
    if (tok.startsWith("`") && tok.endsWith("`") && tok.length >= 2) {
      const inner = tok.slice(1, -1);
      const looksLikeFile = /\.(md|rs|ts|tsx|py|json|toml|log|txt|http)(:\d+)?$/i.test(inner);
      if (looksLikeFile && onOpenFile) {
        return (
          <button
            key={i}
            type="button"
            onClick={() => onOpenFile(inner.replace(/:\d+$/, ""))}
            className="inline-flex items-center gap-1 px-1.5 py-0.5 mx-0.5 rounded-md bg-white/[0.07] border border-white/[0.08] font-mono text-[11.5px] text-[var(--text-primary)] hover:bg-white/[0.12] transition"
          >
            <FileText className="w-3 h-3 text-[var(--text-muted)]" />
            <span>{inner}</span>
          </button>
        );
      }
      return (
        <code
          key={i}
          className="px-1.5 py-0.5 rounded-md bg-[var(--bg-code-inline)] font-mono text-[11.5px] text-[var(--text-code-inline)] break-all"
        >
          {inner}
        </code>
      );
    }
    if (tok.startsWith("**") && tok.endsWith("**") && tok.length >= 4) {
      return (
        <strong key={i} className="font-semibold text-[var(--text-primary)]">
          {tok.slice(2, -2)}
        </strong>
      );
    }
    return <React.Fragment key={i}>{tok}</React.Fragment>;
  });
}

/**
 * M7 §8.2: 1:1 Figure 6 Subagent Session Detail View.
 * - Top bar: `←` back + uniform `AgentRoleLogo` + concise task title + right `model · effort` + `中断`
 * - Quiet `用时 X 分钟 Y 秒 ⌄` header
 * - Reuses M6 `ProgressiveToolTimeline` (Level 0/1/2 Figure 7 dual-box)
 * - Structured conclusion with clickable file chips + honest JEV verification state + bottom `send_message` input
 */
export const SubagentDetailView: React.FC<SubagentDetailViewProps> = ({
  summary,
  parts,
  loading,
  onBack,
  onInterrupt,
  onSendMessage,
  onOpenFile,
  onStatusToast,
}) => {
  const [reasoningOpen, setReasoningOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const [followText, setFollowText] = useState("");
  const [sendingFollow, setSendingFollow] = useState(false);

  const roleSlug = parts?.role || summary?.worker_kind || "worker";
  const taskTitle = stripInternalDebugTags(
    parts?.objective || summary?.objective || summary?.worker_kind || "子智能体会话",
  );
  const status = summary?.status || "completed";
  const isRunning = status === "running" || status === "async_started" || status === "started";
  const isFailed = status === "failed" || status === "error" || status === "denied";
  const elapsedMs = useMemo(() => {
    const startVal = summary?.started_at;
    const endVal = summary?.finished_at;
    if (typeof startVal === "number" && typeof endVal === "number" && endVal >= startVal) {
      const diff = endVal - startVal;
      return endVal > 1e11 ? diff : diff * 1000;
    }
    return (parts?.steps ?? []).reduce((acc, s) => acc + (s.elapsed_ms ?? 0), 0);
  }, [summary?.started_at, summary?.finished_at, parts?.steps]);
  const modelLabel = summary?.model_id || "default";

  // Adapt subagent steps into M6 ProgressiveToolTimeline steps
  const timelineSteps = useMemo<TimelineToolStepV090[]>(() => {
    const raw = parts?.steps ?? [];
    return raw.map((st, idx) => ({
      tool_call_id: st.id || `sub_step_${idx}`,
      attempt_id: "1",
      tool_name: st.kind || "run_shell",
      read_only: /^(read|glob|grep|list|find_skill|load_skill|kb_|memory_)/i.test(st.kind || ""),
      label: stripInternalDebugTags(st.title || st.detail || st.kind || "执行步骤"),
      status:
        st.status === "failed" || st.status === "error"
          ? "failed"
          : st.status === "running"
            ? "async_started"
            : "succeeded",
      request_preview: st.detail || st.title || "",
      response_preview: st.output_preview || "",
      exit_code: st.exit_code ?? undefined,
      elapsed_ms: st.elapsed_ms ?? undefined,
      artifact_name: st.evidence_path ?? undefined,
    }));
  }, [parts?.steps]);

  const jevConfirmed = useMemo(() => {
    const rawText = `${parts?.summary || ""} ${summary?.status || ""}`.toLowerCase();
    return rawText.includes("jev confirmed") || rawText.includes("jev_confirmed");
  }, [parts?.summary, summary?.status]);

  const handleSendFollowup = async (e: React.FormEvent) => {
    e.preventDefault();
    const text = followText.trim();
    const dispatchId = parts?.dispatch_id || summary?.dispatch_id;
    if (!text || !dispatchId || !onSendMessage) return;
    setSendingFollow(true);
    try {
      await onSendMessage(dispatchId, text);
      setFollowText("");
      onStatusToast?.("已通过 Mailbox 向该子智能体发送补充指令");
    } finally {
      setSendingFollow(false);
    }
  };

  return (
    <div className="h-full flex flex-col bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* Top Header Bar (1:1 Figure 6) */}
      <div className="shrink-0 px-3.5 py-2.5 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 bg-[var(--bg-rail)]">
        <div className="flex items-center gap-2 min-w-0">
          <button
            type="button"
            onClick={onBack}
            className="p-1 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition shrink-0"
            title="返回子智能体清单"
          >
            <ArrowLeft className="w-4 h-4" />
          </button>
          <AgentRoleLogo slug={roleSlug} size="sm" />
          <span className="text-[13px] font-medium text-[var(--text-primary)] truncate">
            {taskTitle}
          </span>
        </div>

        <div className="flex items-center gap-2 shrink-0">
          <span className="hidden sm:inline font-mono text-[11px] text-[var(--text-muted)]">
            {String(modelLabel)}
          </span>
          {isRunning && onInterrupt && (parts?.dispatch_id || summary?.dispatch_id) && (
            <button
              type="button"
              onClick={() => onInterrupt((parts?.dispatch_id || summary?.dispatch_id)!)}
              className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-rose-500/15 border border-rose-500/30 text-[11px] text-rose-300 hover:bg-rose-500/25 transition"
            >
              <Square className="w-2.5 h-2.5" />
              <span>中断</span>
            </button>
          )}
        </div>
      </div>

      {/* Main Session Body */}
      <div className="flex-1 overflow-y-auto px-4 py-4 space-y-4">
        {/* Quiet Elapsed Duration Header */}
        <button
          type="button"
          onClick={() => setReasoningOpen((v) => !v)}
          className="inline-flex items-center gap-1.5 text-[12px] text-[var(--text-muted)] hover:text-[var(--text-secondary)] transition"
        >
          {isRunning ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
          ) : isFailed ? (
            <XCircle className="w-3.5 h-3.5 text-rose-400" />
          ) : (
            <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400/80" />
          )}
          <span>
            {isRunning ? "运行中 · " : ""}用时 {formatDurationZh(elapsedMs)}
          </span>
          {reasoningOpen ? (
            <ChevronDown className="w-3.5 h-3.5" />
          ) : (
            <ChevronRight className="w-3.5 h-3.5" />
          )}
        </button>

        {loading && !parts ? (
          <div className="py-10 text-center text-[12.5px] text-[var(--text-muted)]">
            正在加载子智能体执行轨迹...
          </div>
        ) : (
          <>
            {/* Reused M6 ProgressiveToolTimeline */}
            {timelineSteps.length > 0 && (
              <ProgressiveToolTimeline
                steps={timelineSteps}
                onOpenArtifact={onOpenFile}
              />
            )}

            {/* Structured Final Conclusion */}
            {parts?.summary && (
              <div className="space-y-2.5 pt-1">
                <div className="flex items-center justify-between">
                  <div className="inline-flex items-center gap-1.5 text-[11.5px]">
                    {jevConfirmed ? (
                      <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-emerald-500/12 border border-emerald-500/30 text-emerald-300">
                        <CheckCircle2 className="w-3 h-3" />
                        已 JEV Confirmed
                      </span>
                    ) : (
                      <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-white/[0.06] border border-white/[0.08] text-[var(--text-secondary)]">
                        <ShieldAlert className="w-3 h-3 text-amber-400/80" />
                        子代理自述（待主控 / JEV 核验）
                      </span>
                    )}
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      void navigator.clipboard?.writeText(stripInternalDebugTags(parts.summary || ""));
                      setCopied(true);
                      setTimeout(() => setCopied(false), 1500);
                      onStatusToast?.("已复制子智能体结论");
                    }}
                    className="inline-flex items-center gap-1 text-[11px] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  >
                    {copied ? <Check className="w-3 h-3 text-emerald-400" /> : <Copy className="w-3 h-3" />}
                    <span>{copied ? "已复制" : "复制"}</span>
                  </button>
                </div>

                <div className="space-y-2 text-[13px] leading-[1.65] text-[var(--text-markdown)] break-words">
                  {stripInternalDebugTags(parts.summary)
                    .split(/\r?\n/)
                    .map((line, idx) => {
                      const t = line.trim();
                      if (!t) return <div key={idx} className="h-1" />;
                      if (t.startsWith("### ") || t.startsWith("## ") || t.startsWith("# ")) {
                        return (
                          <h4 key={idx} className="text-[13.5px] font-semibold text-[var(--text-primary)] pt-1">
                            {renderInlineRich(t.replace(/^#+\s*/, ""), onOpenFile)}
                          </h4>
                        );
                      }
                      if (/^[-*•]\s+/.test(t)) {
                        return (
                          <div key={idx} className="flex items-start gap-2 pl-1">
                            <span className="text-[var(--text-muted)]">•</span>
                            <span className="flex-1">
                              {renderInlineRich(t.replace(/^[-*•]\s+/, ""), onOpenFile)}
                            </span>
                          </div>
                        );
                      }
                      return <p key={idx}>{renderInlineRich(line, onOpenFile)}</p>;
                    })}
                </div>
              </div>
            )}

            {parts?.evidence_path && (
              <div className="pt-2 border-t border-[var(--border-subtle)] flex items-center justify-between text-[11.5px]">
                <button
                  type="button"
                  onClick={() => onOpenFile?.(parts.evidence_path!)}
                  className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                >
                  <FileText className="w-3.5 h-3.5 text-[var(--text-muted)]" />
                  <span className="truncate max-w-[260px]">{parts.evidence_path}</span>
                </button>
              </div>
            )}
          </>
        )}
      </div>

      {/* Bottom Compact Mailbox Follow-up Input (`send_message`) */}
      <form
        onSubmit={(e) => void handleSendFollowup(e)}
        className="shrink-0 p-2.5 border-t border-[var(--border-subtle)] bg-[var(--bg-rail)]"
      >
        <div className="flex items-center gap-2 px-3 py-1.5 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] focus-within:border-[var(--ring-card-focus)]">
          <input
            value={followText}
            onChange={(e) => setFollowText(e.target.value)}
            placeholder="向当前子智能体发送补充指令 (Mailbox send_message)..."
            className="flex-1 bg-transparent text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none"
          />
          <button
            type="submit"
            disabled={!followText.trim() || sendingFollow || !onSendMessage}
            className="p-1 rounded-lg bg-[var(--accent-primary)] text-[var(--accent-fg)] disabled:opacity-35 transition"
            title="发送补充指令"
          >
            <Send className="w-3 h-3" />
          </button>
        </div>
      </form>
    </div>
  );
};
