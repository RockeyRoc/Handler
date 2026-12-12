import React, { useState } from "react";
import {
  ArrowLeft,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  FileText,
  Loader2,
  XCircle,
} from "lucide-react";
import type { SubagentPartsDto, SubagentSummaryDto } from "../types/handler";
import { SubagentGlyphIcon } from "./BrandIcons";

interface SubagentDetailViewProps {
  summary?: SubagentSummaryDto | null;
  parts: SubagentPartsDto | null;
  loading: boolean;
  onBack: () => void;
  onStatusToast?: (msg: string) => void;
}

function formatElapsedHuman(ms: number): string {
  if (!ms || ms < 1000) return `${Math.max(100, ms || 0)}ms`;
  const totalSec = Math.floor(ms / 1000);
  if (totalSec < 60) return `${totalSec}s`;
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${mins}m ${secs}s`;
}

function formatTimeLabel(epochSecs?: number | null): string {
  if (!epochSecs) return "";
  try {
    const d = new Date(epochSecs * 1000);
    return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  } catch {
    return "";
  }
}

function renderInlineRich(text: string): React.ReactNode {
  const parts = text.split(/(`[^`]+`|\*\*[^*]+\*\*)/g);
  return parts.map((p, i) => {
    if (p.startsWith("`") && p.endsWith("`") && p.length >= 2) {
      return (
        <code
          key={i}
          className="px-1.5 py-0.5 rounded-md bg-white/[0.08] border border-white/10 font-mono text-[11.5px] text-zinc-200 break-all"
        >
          {p.slice(1, -1)}
        </code>
      );
    }
    if (p.startsWith("**") && p.endsWith("**") && p.length >= 4) {
      return (
        <strong key={i} className="font-semibold text-zinc-100">
          {p.slice(2, -2)}
        </strong>
      );
    }
    return <React.Fragment key={i}>{p}</React.Fragment>;
  });
}

function renderSummaryMarkdown(md: string): React.ReactNode {
  const lines = md.split(/\r?\n/);
  return (
    <div className="space-y-2 text-[13px] leading-6 text-zinc-200 break-words">
      {lines.map((line, idx) => {
        const trimmed = line.trim();
        if (!trimmed) return <div key={idx} className="h-1" />;
        if (trimmed.startsWith("### ")) {
          return (
            <h5 key={idx} className="text-[12.5px] font-semibold text-sky-300 pt-1">
              {renderInlineRich(trimmed.slice(4))}
            </h5>
          );
        }
        if (trimmed.startsWith("## ") || trimmed.startsWith("# ")) {
          return (
            <h4 key={idx} className="text-[13.5px] font-semibold text-zinc-100 pt-1.5">
              {renderInlineRich(trimmed.replace(/^#+\s*/, ""))}
            </h4>
          );
        }
        if (/^[-*•]\s+/.test(trimmed)) {
          return (
            <div key={idx} className="flex items-start gap-2 pl-1">
              <span className="text-zinc-400 mt-0.5 select-none">•</span>
              <span className="flex-1">{renderInlineRich(trimmed.replace(/^[-*•]\s+/, ""))}</span>
            </div>
          );
        }
        return <p key={idx}>{renderInlineRich(line)}</p>;
      })}
    </div>
  );
}

export const SubagentDetailView: React.FC<SubagentDetailViewProps> = ({
  summary,
  parts,
  loading,
  onBack,
  onStatusToast,
}) => {
  const [stepsExpanded, setStepsExpanded] = useState(
    () => summary?.status === "running" || (parts?.steps.length ?? 0) > 1,
  );
  const [copied, setCopied] = useState(false);

  const roleKind = parts?.role || summary?.worker_kind || parts?.worker_id || "specialist";
  const displayTitle = (() => {
    const raw = (parts?.objective || summary?.objective || roleKind).trim();
    const firstLine = raw.split(/\r?\n/)[0].replace(/^[#*\-\s]+/, "").trim();
    return firstLine.length > 42 ? `${firstLine.slice(0, 42)}…` : firstLine;
  })();

  const durationMs =
    summary?.duration_ms ??
    parts?.steps.reduce((acc, s) => acc + (s.elapsed_ms ?? 0), 0) ??
    0;

  const handleCopy = () => {
    const text = parts?.summary || summary?.summary || "";
    if (!text) return;
    void navigator.clipboard?.writeText(text).then(() => {
      setCopied(true);
      onStatusToast?.("已复制子智能体结论");
      window.setTimeout(() => setCopied(false), 1600);
    });
  };

  return (
    <div className="h-full flex flex-col min-h-0">
      {/* Figure 4 Subheader: Back arrow + Glyph + Title on left, Model · Effort on right */}
      <div className="px-4 py-3 border-b border-[var(--border-subtle)] flex items-center justify-between gap-3 shrink-0">
        <div className="flex items-center gap-2.5 min-w-0">
          <button
            type="button"
            onClick={onBack}
            className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-white/10 transition shrink-0"
            title="返回子智能体列表"
          >
            <ArrowLeft className="w-4 h-4" />
          </button>
          <SubagentGlyphIcon kind={roleKind} size={22} />
          <span
            className="text-[13.5px] font-semibold text-zinc-100 truncate"
            title={parts?.objective || summary?.objective || displayTitle}
          >
            {displayTitle}
          </span>
        </div>
        <div className="text-[11px] font-mono text-[var(--text-muted)] shrink-0 truncate max-w-[180px]">
          {summary?.model_id || roleKind}
          {summary?.effort ? ` · ${summary.effort}` : ""}
        </div>
      </div>

      {loading ? (
        <div className="flex-1 flex items-center justify-center gap-2 text-xs text-[var(--text-secondary)]">
          <Loader2 className="w-4 h-4 animate-spin text-sky-400" />
          <span>正在加载子智能体执行报告...</span>
        </div>
      ) : !parts ? (
        <div className="flex-1 flex items-center justify-center text-xs text-[var(--text-muted)]">
          未找到该子智能体的执行明细。
        </div>
      ) : (
        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-4">
          {/* Collapsible "用时 Xm Ys >" block like Figure 4 */}
          <div>
            <button
              type="button"
              onClick={() => setStepsExpanded((v) => !v)}
              className="inline-flex items-center gap-1.5 text-[12px] text-zinc-400 hover:text-zinc-200 transition"
            >
              <span>用时 {formatElapsedHuman(durationMs)}</span>
              {parts.steps.length > 0 && (
                <span className="text-[11px] text-zinc-500">({parts.steps.length} 步)</span>
              )}
              {stepsExpanded ? (
                <ChevronDown className="w-3.5 h-3.5" />
              ) : (
                <ChevronRight className="w-3.5 h-3.5" />
              )}
            </button>

            {stepsExpanded && (
              <div className="mt-2.5 space-y-2 pl-2 border-l border-white/10">
                <div className="text-[11px] text-zinc-400 bg-white/[0.03] rounded-xl p-2.5 border border-white/[0.06]">
                  <span className="text-zinc-500">任务目标：</span>
                  {parts.objective}
                </div>
                {parts.steps.length === 0 ? (
                  <div className="text-[11px] text-zinc-500 py-1">
                    无细粒度子步骤记录（单步或外部 CLI 完整返回）。
                  </div>
                ) : (
                  parts.steps.map((st) => (
                    <div
                      key={st.id}
                      className="p-2.5 rounded-xl bg-white/[0.03] border border-white/[0.06] space-y-1"
                    >
                      <div className="flex items-center justify-between gap-2 text-[11.5px]">
                        <span className="inline-flex items-center gap-1.5 font-medium text-zinc-200 truncate">
                          {st.status === "error" || st.status === "blocked" ? (
                            <XCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />
                          ) : (
                            <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                          )}
                          <span className="truncate">{st.title}</span>
                        </span>
                        <span className="text-[10px] font-mono text-zinc-500 shrink-0">
                          {st.elapsed_ms ? `${st.elapsed_ms}ms` : st.kind}
                        </span>
                      </div>
                      {st.output_preview && (
                        <pre className="p-2 rounded-lg bg-[#111113] font-mono text-[10.5px] text-zinc-400 whitespace-pre-wrap max-h-36 overflow-y-auto">
                          {st.output_preview}
                        </pre>
                      )}
                    </div>
                  ))
                )}
              </div>
            )}
          </div>

          {/* Main Completed Task Report Body (Figure 4 layout) */}
          <div className="space-y-3">
            {renderSummaryMarkdown(parts.summary || "任务已完成。")}

            {parts.evidence_path && (
              <div className="pt-1">
                <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-white/[0.06] border border-white/10 font-mono text-[11px] text-emerald-300 break-all">
                  <FileText className="w-3 h-3 shrink-0" />
                  <span>{parts.evidence_path}</span>
                </span>
              </div>
            )}
          </div>

          {/* Subtle Action Footer (Copy + Timestamp like Figure 4) */}
          <div className="pt-2 flex items-center gap-3 text-[11px] text-zinc-500">
            <button
              type="button"
              onClick={handleCopy}
              className="inline-flex items-center gap-1 px-2 py-1 rounded-full hover:bg-white/[0.07] hover:text-zinc-200 transition"
              title="复制输出"
            >
              {copied ? <Check className="w-3.5 h-3.5 text-emerald-400" /> : <Copy className="w-3.5 h-3.5" />}
            </button>
            <span className="font-mono text-[10.5px]">{parts.worker_id}</span>
            {summary?.finished_at && <span>{formatTimeLabel(summary.finished_at)}</span>}
          </div>
        </div>
      )}
    </div>
  );
};
