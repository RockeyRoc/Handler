import React, { useMemo, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  FileText,
  Loader2,
  Sparkles,
  Terminal,
  Wrench,
} from "lucide-react";
import type { TimelineToolStepV090 } from "../types/protocolV090";
import type { SkillCatalogItemDto } from "../api/v080Rpc";
import { relativizeWorkspacePath } from "../hooks/useProtocolSwr";

/**
 * Strips leaked internal backend debug markers (such as `[fork_turns=none | outcome=unknown]`)
 * before rendering assistant text or tool summaries in the main conversation stream (M6 & M7).
 */
export function stripInternalDebugTags(text: string): string {
  if (!text) return "";
  return text
    .replace(/\[fork_turns=[^\]]*\]/gi, "")
    .replace(/\[SkillRouter\s*轻量指针\]/gi, "")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

interface ProgressiveToolTimelineProps {
  steps: TimelineToolStepV090[];
  workspaceRoot?: string;
  onLoadBlob?: (blobSha256: string) => Promise<string>;
  onOpenArtifact?: (path: string) => void;
  onSelectSubagent?: (subagentId: string) => void;
}

interface CoalescedStep {
  primary: TimelineToolStepV090;
  repeatCount: number;
}

/**
 * M6: 3-Layer Progressive Tool Disclosure Timeline (1:1 Reference Video + Figure 7 Dual-Box):
 * - Level 0: Frameless single-line aggregate summary (`读取 2 个文件，运行 4 条命令 >`) + artifact micro-chips
 * - Level 1: Minimal `1px` vertical hairline list (coalesces repetitive `check_background_task` polls)
 * - Level 2: Figure 7 `Request / Response` dual-box command view (`exit=0`, copyable command, scrollable output)
 */
export const ProgressiveToolTimeline: React.FC<ProgressiveToolTimelineProps> = ({
  steps,
  workspaceRoot,
  onLoadBlob,
  onOpenArtifact,
  onSelectSubagent,
}) => {
  const [expanded, setExpanded] = useState(false);
  const [openStepIds, setOpenStepIds] = useState<Record<string, boolean>>({});
  const [blobCache, setBlobCache] = useState<Record<string, string>>({});
  const [loadingBlobs, setLoadingBlobs] = useState<Record<string, boolean>>({});
  const [copiedId, setCopiedId] = useState<string | null>(null);

  // Coalesce consecutive repetitive `check_background_task` polling into single quiet rows (M6 §7.3)
  const coalesced = useMemo<CoalescedStep[]>(() => {
    const out: CoalescedStep[] = [];
    for (const step of steps) {
      const lowerName = (step.tool_name || "").toLowerCase();
      const prev = out[out.length - 1];
      if (
        prev &&
        lowerName.includes("check_background_task") &&
        (prev.primary.tool_name || "").toLowerCase().includes("check_background_task")
      ) {
        prev.repeatCount += 1;
        prev.primary = step; // keep freshest status/output
      } else {
        out.push({ primary: step, repeatCount: 1 });
      }
    }
    return out;
  }, [steps]);

  const summary = useMemo(() => {
    let readCount = 0;
    let editCount = 0;
    let cmdCount = 0;
    let skillCount = 0;
    let subagentCount = 0;
    let bgPollCount = 0;
    let runningCount = 0;
    let failedCount = 0;
    const artifacts: string[] = [];

    for (const { primary: s, repeatCount } of coalesced) {
      const n = (s.tool_name || "").toLowerCase();
      if (n.includes("check_background_task")) {
        bgPollCount += repeatCount;
      } else if (n === "read" || n === "read_file" || n === "glob" || n === "grep" || n === "grep_files" || n === "list_dir") {
        readCount += 1;
      } else if (n === "write" || n === "write_file" || n === "edit" || n === "edit_file") {
        editCount += 1;
      } else if (n.includes("skill")) {
        skillCount += 1;
      } else if (n.includes("subagent") || n.includes("delegate") || n.includes("swarm")) {
        subagentCount += 1;
      } else {
        cmdCount += 1;
      }

      if (s.status === "async_started") runningCount += 1;
      if (s.status === "failed" || s.status === "denied" || s.status === "timed_out") failedCount += 1;
      if (s.artifact_name && !artifacts.includes(s.artifact_name)) {
        artifacts.push(s.artifact_name);
      }
    }

    const parts: string[] = [];
    if (readCount > 0) parts.push(`读取 ${readCount} 个文件`);
    if (editCount > 0) parts.push(`编辑 ${editCount} 个文件`);
    if (cmdCount > 0) parts.push(`运行 ${cmdCount} 条命令`);
    if (skillCount > 0) parts.push(`加载 ${skillCount} 个技能`);
    if (subagentCount > 0) parts.push(`派发 ${subagentCount} 个子智能体`);
    if (bgPollCount > 0) parts.push(`轮询后台任务 ${bgPollCount} 次`);

    const label =
      runningCount > 0
        ? parts.length > 0
          ? `正在执行 · ${parts.join("，")}`
          : "正在运行命令..."
        : parts.join("，") || `完成 ${steps.length} 项操作`;

    return { label, runningCount, failedCount, artifacts };
  }, [coalesced, steps.length]);

  if (steps.length === 0) return null;

  const toggleStep = async (step: TimelineToolStepV090) => {
    const key = `${step.tool_call_id}:${step.attempt_id}`;
    const next = !openStepIds[key];
    setOpenStepIds((prev) => ({ ...prev, [key]: next }));
    if (next && step.blob_sha256 && !blobCache[step.blob_sha256] && onLoadBlob) {
      setLoadingBlobs((prev) => ({ ...prev, [step.blob_sha256!]: true }));
      try {
        const text = await onLoadBlob(step.blob_sha256);
        setBlobCache((prev) => ({ ...prev, [step.blob_sha256!]: text }));
      } catch (e) {
        setBlobCache((prev) => ({ ...prev, [step.blob_sha256!]: `加载失败: ${String(e)}` }));
      } finally {
        setLoadingBlobs((prev) => ({ ...prev, [step.blob_sha256!]: false }));
      }
    }
  };

  return (
    <div className="my-1.5 select-text">
      {/* Level 0: Frameless single-line summary + artifact micro-chips */}
      <div className="flex items-center justify-between gap-3 py-1">
        <button
          type="button"
          onClick={() => setExpanded((v) => !v)}
          className="group inline-flex items-center gap-1.5 text-[12.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition-colors text-left"
        >
          {summary.runningCount > 0 ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--text-muted)] shrink-0" />
          ) : null}
          <span className={summary.runningCount > 0 ? "shimmer-text" : ""}>{summary.label}</span>
          {summary.runningCount > 0 && (
            <span className="text-[11px] text-[var(--text-muted)] ml-1">运行中</span>
          )}
          {summary.failedCount > 0 && (
            <span className="text-[11px] text-rose-400/85 ml-1">含失败</span>
          )}
          {expanded ? (
            <ChevronDown className="w-3.5 h-3.5 text-[var(--text-muted)] group-hover:text-[var(--text-primary)]" />
          ) : (
            <ChevronRight className="w-3.5 h-3.5 text-[var(--text-muted)] group-hover:text-[var(--text-primary)]" />
          )}
        </button>

        {summary.artifacts.length > 0 && (
          <div className="flex items-center gap-1.5 shrink-0">
            {summary.artifacts.slice(0, 2).map((p) => {
              const short = relativizeWorkspacePath(p, workspaceRoot);
              const base = short.split(/[\\/]/).pop() || short;
              return (
                <button
                  key={p}
                  type="button"
                  onClick={() => onOpenArtifact?.(p)}
                  title={short}
                  className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                >
                  <FileText className="w-3 h-3 text-[var(--text-muted)]" />
                  <span className="max-w-[120px] truncate">{base}</span>
                </button>
              );
            })}
          </div>
        )}
      </div>

      {/* Level 1 & Level 2: Image 3 Claude Desktop Collapsible Container */}
      {expanded && (
        <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)]/60 divide-y divide-[var(--border-subtle)] overflow-hidden">
          {coalesced.map(({ primary: step, repeatCount }) => {
            const key = `${step.tool_call_id}:${step.attempt_id}`;
            const isOpen = !!openStepIds[key];
            const isFailed =
              step.status === "failed" || step.status === "denied" || step.status === "timed_out";
            const isRunning = step.status === "async_started";
            const lowerName = (step.tool_name || "").toLowerCase();
            const isSubagent = lowerName.includes("subagent");
            const isSkillLoad = lowerName.includes("load_skill") || lowerName.includes("find_skill") || lowerName.startsWith("skill:");
            const isCommandStep =
              lowerName === "run_shell" ||
              lowerName === "code_mode" ||
              lowerName === "run_python" ||
              lowerName.startsWith("shell:") ||
              lowerName === "bash";
            const cleanSummary = stripInternalDebugTags(step.label || step.tool_name);
            const displayLine =
              repeatCount > 1 ? `${cleanSummary}（${repeatCount} 次）` : cleanSummary;
            const fullOutput =
              (step.blob_sha256 && blobCache[step.blob_sha256]) ||
              step.response_preview ||
              "";

            return (
              <div key={key} className="px-3 py-2 space-y-2">
                <div className="flex items-center justify-between gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      if (isSubagent && onSelectSubagent) {
                        onSelectSubagent(step.tool_call_id);
                      } else {
                        void toggleStep(step);
                      }
                    }}
                    className={`group inline-flex items-center gap-2 text-[12.5px] transition-colors text-left min-w-0 focus:outline-none focus-visible:outline-none ${
                      isCommandStep && isOpen
                        ? "px-2 py-0.5 -ml-2 rounded-lg bg-white/[0.04] text-[var(--text-primary)]"
                        : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    {isRunning ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--text-muted)] shrink-0" />
                    ) : isSkillLoad ? (
                      <span className="text-[11.5px] text-[var(--text-muted)] shrink-0">Loaded skill</span>
                    ) : isCommandStep ? (
                      <Terminal className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                    ) : (
                      <Wrench className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                    )}
                    <span className={`truncate ${isSkillLoad ? "font-mono text-[var(--text-primary)]" : ""}`}>
                      {displayLine}
                    </span>
                    {isFailed && (
                      <span className="text-[11px] text-rose-400/90 shrink-0">· 失败</span>
                    )}
                    {isRunning && (
                      <span className="text-[11px] text-[var(--text-muted)] shrink-0">· 运行中</span>
                    )}
                    {isOpen ? (
                      <ChevronDown className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                    ) : (
                      <ChevronRight className="w-3.5 h-3.5 text-[var(--text-muted)] opacity-60 group-hover:opacity-100 shrink-0" />
                    )}
                  </button>
                  {typeof step.elapsed_ms === "number" && (
                    <span className="text-[10.5px] font-mono text-[var(--text-muted)] shrink-0">
                      {step.elapsed_ms}ms
                    </span>
                  )}
                </div>

                {/* Level 2: Image 3 / Figure 7 Collapsible Request / Response Code Boxes */}
                {isOpen && (
                  <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-code-block)] p-2.5 space-y-2">
                    {/* Request Box */}
                    {step.request_preview && (
                      <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] overflow-hidden">
                        <div className="px-3 py-1.5 border-b border-[var(--border-subtle)] flex items-center justify-between text-[11px] text-[var(--text-muted)]">
                          <span>Request</span>
                          <button
                            type="button"
                            onClick={() => {
                              void navigator.clipboard?.writeText(step.request_preview || "");
                              setCopiedId(key);
                              setTimeout(() => setCopiedId(null), 1500);
                            }}
                            className="inline-flex items-center gap-1 hover:text-[var(--text-primary)] transition"
                          >
                            {copiedId === key ? (
                              <>
                                <Check className="w-3 h-3 text-emerald-400" />
                                <span>已复制</span>
                              </>
                            ) : (
                              <>
                                <Copy className="w-3 h-3" />
                                <span>复制</span>
                              </>
                            )}
                          </button>
                        </div>
                        <pre className="p-3 text-[12px] font-mono leading-relaxed text-[#7ec699] whitespace-pre-wrap break-all max-h-60 overflow-y-auto">
                          {step.request_preview}
                        </pre>
                      </div>
                    )}

                    {/* Response Box */}
                    <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] overflow-hidden">
                      <div className="px-3 py-1.5 border-b border-[var(--border-subtle)] flex items-center justify-between text-[11px] text-[var(--text-muted)]">
                        <span>Response</span>
                        <span className="font-mono">
                          {typeof step.exit_code === "number"
                            ? `exit=${step.exit_code}`
                            : step.status}
                        </span>
                      </div>
                      <pre className="p-3 text-[11.5px] font-mono leading-relaxed text-[var(--text-secondary)] whitespace-pre-wrap break-words max-h-64 overflow-y-auto">
                        {step.blob_sha256 && loadingBlobs[step.blob_sha256]
                          ? "正在从 blobs/ 懒加载完整输出..."
                          : fullOutput || "(无输出)"}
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

/**
 * M4: Warm-Charcoal `/find-skill` Discovery Card inside the chat stream.
 * Lists real installed skills with `/<slug>`, summary, source badge, and one-click `使用`.
 */
export const FindSkillDiscoveryCard: React.FC<{
  query: string;
  skills: SkillCatalogItemDto[];
  onUseSkill: (slug: string) => void;
}> = ({ query, skills, onUseSkill }) => {
  return (
    <div className="my-2 rounded-2xl border border-white/[0.08] bg-[#262624] overflow-hidden">
      <div className="px-4 py-2.5 border-b border-white/[0.06] flex items-center justify-between">
        <div className="flex items-center gap-2 text-[12.5px] font-medium text-[var(--text-primary)]">
          <Sparkles className="w-3.5 h-3.5 text-[var(--accent-coral)]" />
          <span>Skills 发现{query ? ` · “${query}”` : ""}</span>
        </div>
        <span className="text-[11px] text-[var(--text-muted)]">{skills.length} 项匹配</span>
      </div>
      {skills.length === 0 ? (
        <div className="px-4 py-4 text-[12px] text-[var(--text-muted)]">
          未找到匹配的已安装技能，可前往武器库安装或换个关键词重试。
        </div>
      ) : (
        <div className="divide-y divide-white/[0.05] max-h-72 overflow-y-auto">
          {skills.map((s) => (
            <div
              key={s.slug}
              className="px-4 py-2.5 flex items-center justify-between gap-3 hover:bg-white/[0.03] transition"
            >
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <span className="font-mono text-[12px] font-medium text-[var(--text-primary)]">
                    /{s.slug}
                  </span>
                  <span className="px-1.5 py-0.5 rounded text-[10px] bg-white/[0.06] text-[var(--text-muted)]">
                    {s.source}
                  </span>
                </div>
                <p className="text-[11.5px] text-[var(--text-secondary)] truncate mt-0.5">
                  {s.summary}
                </p>
              </div>
              <button
                type="button"
                onClick={() => onUseSkill(s.slug)}
                className="px-2.5 py-1 rounded-lg bg-white/[0.08] hover:bg-white/[0.14] text-[11.5px] font-medium text-[var(--text-primary)] shrink-0 transition"
              >
                使用
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
};

export const CompactionDivider: React.FC<{
  beforeTokens: number;
  afterTokens: number;
  preservedCount?: number;
}> = ({ beforeTokens, afterTokens, preservedCount = 0 }) => (
  <div className="my-3 flex items-center gap-3 text-[11px] text-[var(--text-muted)]">
    <div className="h-px flex-1 bg-white/[0.07]" />
    <span>
      上下文已压缩（{Math.round(beforeTokens / 1000)}k → {Math.round(afterTokens / 1000)}k tokens
      {preservedCount > 0 ? ` · 保留 ${preservedCount} 项锚点` : ""}）
    </span>
    <div className="h-px flex-1 bg-white/[0.07]" />
  </div>
);
