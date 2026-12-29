import React from "react";
import { AlertTriangle, RefreshCw, RotateCcw, ShieldAlert, ShieldCheck, X } from "lucide-react";
import type { ApprovalEnvelopeV090, HonestSystemStatusV090 } from "../types/protocolV090";

interface ScopedApprovalModalProps {
  approval: ApprovalEnvelopeV090 | null;
  onDecide: (decision: "deny" | "allow_once" | "allow_in_scope") => void;
}

/**
 * Restrained Centered Scoped Approval Card (`design-v0-9-0.md` §7.3.3 & UI-5).
 * - Displays tool + action, canonical resource, workspace/topic, policy_revision, and HONEST isolation level.
 * - Explicitly marks `未隔离 (Unisolated)` when no OS sandbox backend is active.
 * - Forbids cross-topic / persistent allow buttons for immutable redlines or post-rewrite re-approvals.
 */
export const ScopedApprovalModal: React.FC<ScopedApprovalModalProps> = ({
  approval,
  onDecide,
}) => {
  if (!approval) return null;

  const isUnisolated = approval.isolation_level === "unisolated";
  const allowScopedButton = !approval.non_escalatable && !approval.rewritten_by_hook;

  return (
    <div className="fixed inset-0 z-[120] bg-black/60 backdrop-blur-sm flex items-center justify-center p-4">
      <div className="w-full max-w-lg rounded-2xl border border-[var(--border-strong)] bg-[var(--bg-popover)] shadow-2xl overflow-hidden">
        <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            {isUnisolated ? (
              <ShieldAlert className="w-4 h-4 text-amber-400 shrink-0" />
            ) : (
              <ShieldCheck className="w-4 h-4 text-emerald-400 shrink-0" />
            )}
            <h3 className="text-sm font-semibold text-[var(--text-primary)] truncate">
              允许 Handler 在 “{approval.topic_id || approval.workspace_id}” 执行 {approval.tool_name}？
            </h3>
          </div>
          <button
            type="button"
            onClick={() => onDecide("deny")}
            className="p-1 rounded-lg hover:bg-[var(--bg-card)] text-[var(--text-muted)]"
            aria-label="拒绝并关闭"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-5 space-y-3 text-xs">
          {isUnisolated && (
            <div className="px-3 py-2 rounded-xl border border-amber-500/35 bg-amber-500/10 text-amber-200 flex items-start gap-2">
              <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
              <div>
                <div className="font-semibold">当前环境隔离等级：未隔离 (Unisolated)</div>
                <div className="text-[11px] opacity-90">
                  宿主无可用 OS 沙箱后端，仅启用参数与作用域护栏，请谨慎核对命令目标。
                </div>
              </div>
            </div>
          )}

          {approval.rewritten_by_hook && (
            <div className="px-3 py-2 rounded-xl border border-sky-500/35 bg-sky-500/10 text-sky-200 text-[11px]">
              参数已被 PreToolUse Hook 改写并重新校验，旧审批已作废，仅允许单次确认。
            </div>
          )}

          <dl className="grid grid-cols-[110px_1fr] gap-y-2 gap-x-3 text-[11.5px] bg-[var(--bg-canvas)]/70 p-3 rounded-xl border border-[var(--border-subtle)]">
            <dt className="text-[var(--text-muted)]">工具 / 动作</dt>
            <dd className="font-mono text-[var(--text-primary)]">
              {approval.tool_name} · {approval.action}
            </dd>
            <dt className="text-[var(--text-muted)]">规范化资源</dt>
            <dd className="font-mono text-[var(--text-primary)] break-all">{approval.resource}</dd>
            <dt className="text-[var(--text-muted)]">作用域</dt>
            <dd className="font-mono text-[var(--text-secondary)]">
              ws={approval.workspace_id}
              {approval.topic_id ? ` / topic=${approval.topic_id}` : ""} / agent={approval.agent_id}
            </dd>
            <dt className="text-[var(--text-muted)]">策略版本 / 摘要</dt>
            <dd className="font-mono text-[var(--text-muted)]">
              rev={approval.policy_revision} · {approval.args_digest.slice(0, 14)}…
            </dd>
            {approval.parent_tool_use_id && (
              <>
                <dt className="text-[var(--text-muted)]">父调用溯源</dt>
                <dd className="font-mono text-sky-300">{approval.parent_tool_use_id}</dd>
              </>
            )}
          </dl>
        </div>

        <div className="px-5 py-3 border-t border-[var(--border-subtle)] bg-[var(--bg-rail)]/60 flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={() => onDecide("deny")}
            className="px-3 py-1.5 rounded-lg border border-[var(--border-strong)] text-xs text-[var(--text-secondary)] hover:bg-[var(--bg-card)]"
          >
            拒绝
          </button>
          {!approval.non_escalatable && (
            <button
              type="button"
              onClick={() => onDecide("allow_once")}
              className="px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-strong)] text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-card-active)]"
            >
              仅本次允许
            </button>
          )}
          {allowScopedButton && (
            <button
              type="button"
              onClick={() => onDecide("allow_in_scope")}
              className="px-3 py-1.5 rounded-lg bg-emerald-600 hover:bg-emerald-500 text-xs font-medium text-white"
            >
              当前作用域允许
            </button>
          )}
        </div>
      </div>
    </div>
  );
};

interface HonestStatusStripProps {
  status: HonestSystemStatusV090;
  onRebuildMemoryIndex?: () => void;
}

/**
 * Quiet, neutral status strip (`design-v0-9-0.md` §7.1.5 & UI-5) surfacing honest system
 * degradations without disguising them as success:
 * - Unisolated OS backend
 * - Hook callback degradation (T112)
 * - Partial memory index failure `indexNotUpdated` + Rebuild button (T114)
 * - Active `AsyncStarted` subagent count (T104)
 */
export const HonestStatusStrip: React.FC<HonestStatusStripProps> = ({
  status,
  onRebuildMemoryIndex,
}) => {
  const showUnisolated = status.isolation?.isolation_level === "unisolated";
  const hasHooksWarn = status.hookDegradedWarnings.length > 0;
  const hasIdxFault = Boolean(status.memoryIndexNotUpdated);
  const hasAsync = status.activeAsyncTaskCount > 0;

  if (!showUnisolated && !hasHooksWarn && !hasIdxFault && !hasAsync) return null;

  return (
    <div className="px-3 py-1.5 flex flex-wrap items-center gap-2 text-[11px] border-b border-[var(--border-subtle)] bg-[var(--bg-rail)]/50">
      {showUnisolated && (
        <span
          title={status.isolation?.detail}
          className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full border border-zinc-500/40 bg-zinc-500/15 text-zinc-200"
        >
          <ShieldAlert className="w-3 h-3 text-amber-400" />
          <span>未隔离 (Unisolated)</span>
        </span>
      )}
      {hasHooksWarn && (
        <span
          title={status.hookDegradedWarnings.join("; ")}
          className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full border border-amber-500/35 bg-amber-500/10 text-amber-200"
        >
          <AlertTriangle className="w-3 h-3" />
          <span>Hook 降级 ({status.hookDegradedWarnings.length})</span>
        </span>
      )}
      {hasIdxFault && status.memoryIndexNotUpdated && (
        <span className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-full border border-amber-500/40 bg-amber-500/10 text-amber-200">
          <span>索引未更新 (indexNotUpdated · rev {status.memoryIndexNotUpdated.revision})</span>
          {onRebuildMemoryIndex && (
            <button
              type="button"
              onClick={onRebuildMemoryIndex}
              className="inline-flex items-center gap-0.5 underline hover:text-white"
            >
              <RefreshCw className="w-2.5 h-2.5" />
              <span>重建索引</span>
            </button>
          )}
        </span>
      )}
      {hasAsync && (
        <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full border border-sky-500/35 bg-sky-500/10 text-sky-200">
          <span>后台子任务运行中 ({status.activeAsyncTaskCount})</span>
        </span>
      )}
    </div>
  );
};

interface RewindConfirmBannerProps {
  externalSideEffects: string[];
  onConfirm: () => void;
  onCancel: () => void;
}

/**
 * Honest File Rewind boundary notice (`design-v0-9-0.md` §7.5 & T116):
 * Explicitly warns that Rewind restores ONLY tracked files and cannot undo external network/API side effects.
 */
export const RewindConfirmBanner: React.FC<RewindConfirmBannerProps> = ({
  externalSideEffects,
  onConfirm,
  onCancel,
}) => (
  <div className="p-3 rounded-xl border border-amber-500/35 bg-amber-500/10 text-xs space-y-2">
    <div className="flex items-start gap-2 text-amber-200">
      <RotateCcw className="w-4 h-4 shrink-0 mt-0.5" />
      <div>
        <div className="font-semibold">文件 Rewind 边界提示</div>
        <div className="text-[11px] opacity-90">
          仅恢复已跟踪的工作区文件，不会撤销已经发生的外部网络/API 副作用，也不会删除未跟踪或子智能体航道产物。
        </div>
        {externalSideEffects.length > 0 && (
          <ul className="mt-1 list-disc list-inside text-[10.5px] font-mono opacity-85">
            {externalSideEffects.slice(0, 3).map((e) => (
              <li key={e}>{e}</li>
            ))}
          </ul>
        )}
      </div>
    </div>
    <div className="flex justify-end gap-2">
      <button
        type="button"
        onClick={onCancel}
        className="px-2.5 py-1 rounded-lg border border-[var(--border-subtle)] text-[var(--text-secondary)]"
      >
        取消
      </button>
      <button
        type="button"
        onClick={onConfirm}
        className="px-2.5 py-1 rounded-lg bg-amber-600 hover:bg-amber-500 text-white font-medium"
      >
        确认恢复已跟踪文件
      </button>
    </div>
  </div>
);
