import React, { useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  Activity,
  Bot,
  ChevronDown,
  ChevronRight,
  FileCode2,
  MoreVertical,
  Puzzle,
  ShieldCheck,
  Terminal,
} from "lucide-react";
import { resolveDecisionGate } from "../api/bridge";
import type { DrawerTab, OrchestrationGate } from "../types/handler";

interface OverviewPopoverProps {
  open: boolean;
  onClose: () => void;
  pendingGates: OrchestrationGate[];
  subagentCount: number;
  backgroundTaskCount: number;
  onOpenDrawerTab: (tab: DrawerTab) => void;
  onOpenTerminal?: () => void;
  onOpenPlugins: () => void;
  onOpenSubagents: () => void;
  onOpenBackgroundTasks: () => void;
  onRefreshOverview: () => void;
  onStatusToast: (msg: string) => void;
}

export const OverviewPopover: React.FC<OverviewPopoverProps> = ({
  open,
  onClose,
  pendingGates,
  subagentCount,
  backgroundTaskCount,
  onOpenDrawerTab,
  onOpenTerminal,
  onOpenPlugins,
  onOpenSubagents,
  onOpenBackgroundTasks,
  onRefreshOverview,
  onStatusToast,
}) => {
  const [gatesExpanded, setGatesExpanded] = useState(false);

  const handleGate = async (
    gate: OrchestrationGate,
    decision: "approved" | "rejected",
  ) => {
    try {
      await resolveDecisionGate({
        gate_id: gate.id,
        decision,
        resolver_kind: "human",
        resolver_actor: "desktop-operator",
        note: `Resolved via Overview popover (${decision})`,
        run_verified: true,
      });
      onRefreshOverview();
      onStatusToast(`Decision Gate \`${gate.id}\` 已处理为 ${decision}`);
    } catch (e) {
      onStatusToast(`Gate 裁决失败: ${String(e)}`);
    }
  };

  return (
    <AnimatePresence>
      {open && (
        <motion.div
          initial={{ opacity: 0, scale: 0.92, y: -8 }}
          animate={{ opacity: 1, scale: 1, y: 0 }}
          exit={{ opacity: 0, scale: 0.94, y: -6 }}
          transition={{
            delay: 0.03,
            type: "spring",
            stiffness: 420,
            damping: 24,
            mass: 0.82,
          }}
          style={{ transformOrigin: "top right" }}
          className="absolute right-0 top-9 z-50 w-64 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-2 space-y-1 text-xs"
        >
          {/* Antigravity-style Overview Header */}
          <div className="flex items-center justify-between px-2.5 pt-1 pb-1.5">
            <span className="text-[12px] font-medium text-[var(--text-secondary)]">
              Overview
            </span>
            <button
              type="button"
              onClick={onRefreshOverview}
              className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
              title="刷新总览状态"
            >
              <MoreVertical className="w-3.5 h-3.5" />
            </button>
          </div>

          {/* 审核 (Decision Gates) */}
          <div className="space-y-1">
            <button
              type="button"
              onClick={() => {
                if (pendingGates.length > 0) {
                  setGatesExpanded((v) => !v);
                } else {
                  onOpenDrawerTab("overview");
                  onClose();
                }
              }}
              className="w-full flex items-center justify-between px-3 py-1.5 rounded-full text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
            >
              <span className="inline-flex items-center gap-2.5">
                <ShieldCheck className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                <span>审核</span>
              </span>
              <span className="inline-flex items-center gap-1">
                {pendingGates.length > 0 && (
                  <span className="px-1.5 py-0.5 rounded-full bg-amber-500/20 text-amber-300 font-mono text-[10px]">
                    {pendingGates.length}
                  </span>
                )}
                {pendingGates.length > 0 &&
                  (gatesExpanded ? (
                    <ChevronDown className="w-3 h-3 text-[var(--text-muted)]" />
                  ) : (
                    <ChevronRight className="w-3 h-3 text-[var(--text-muted)]" />
                  ))}
              </span>
            </button>

            <AnimatePresence>
              {gatesExpanded && pendingGates.length > 0 && (
                <motion.div
                  initial={{ opacity: 0, height: 0 }}
                  animate={{ opacity: 1, height: "auto" }}
                  exit={{ opacity: 0, height: 0 }}
                  transition={{ type: "spring", stiffness: 380, damping: 28 }}
                  className="overflow-hidden px-1 space-y-1.5"
                >
                  {pendingGates.slice(0, 3).map((g) => (
                    <div
                      key={g.id}
                      className="p-2 rounded-2xl bg-[var(--bg-canvas)] border border-amber-500/30 space-y-1"
                    >
                      <div className="text-[11px] font-medium text-[var(--text-primary)] truncate">
                        {g.kind}
                      </div>
                      <div className="text-[10px] text-[var(--text-secondary)] truncate">
                        {g.reason}
                      </div>
                      <div className="flex justify-end gap-1.5 pt-0.5">
                        <button
                          type="button"
                          onClick={() => void handleGate(g, "rejected")}
                          className="px-2.5 py-0.5 rounded-full bg-rose-500/15 text-rose-300 text-[10px] hover:bg-rose-500/25 transition"
                        >
                          拒绝
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleGate(g, "approved")}
                          className="px-2.5 py-0.5 rounded-full bg-emerald-500/20 text-emerald-300 text-[10px] hover:bg-emerald-500/30 transition"
                        >
                          批准
                        </button>
                      </div>
                    </div>
                  ))}
                </motion.div>
              )}
            </AnimatePresence>
          </div>

          <button
            type="button"
            onClick={() => {
              onOpenDrawerTab("files");
              onClose();
            }}
            className="w-full flex items-center justify-between px-3 py-1.5 rounded-full text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          >
            <span className="inline-flex items-center gap-2.5">
              <FileCode2 className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
              <span>Files</span>
            </span>
          </button>

          <button
            type="button"
            onClick={() => {
              if (onOpenTerminal) {
                onOpenTerminal();
              } else {
                onOpenDrawerTab("terminal");
              }
              onClose();
            }}
            className="w-full flex items-center justify-between px-3 py-1.5 rounded-full text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          >
            <span className="inline-flex items-center gap-2.5">
              <Terminal className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
              <span>Terminal</span>
            </span>
          </button>

          <button
            type="button"
            onClick={() => {
              onOpenPlugins();
              onClose();
            }}
            className="w-full flex items-center justify-between px-3 py-1.5 rounded-full text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          >
            <span className="inline-flex items-center gap-2.5">
              <Puzzle className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
              <span>Plugins</span>
            </span>
            <ChevronRight className="w-3.5 h-3.5 text-[var(--text-muted)]" />
          </button>

          <div className="my-1 border-t border-[var(--border-subtle)]" />

          <button
            type="button"
            onClick={() => {
              onOpenSubagents();
              onClose();
            }}
            className="w-full flex items-center justify-between px-3 py-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          >
            <span className="inline-flex items-center gap-2.5">
              <Bot className="w-3.5 h-3.5 text-[var(--text-muted)]" />
              <span>子智能体</span>
            </span>
            <span className="font-mono text-[11px] text-[var(--text-muted)]">
              {subagentCount}
            </span>
          </button>

          <button
            type="button"
            onClick={() => {
              onOpenBackgroundTasks();
              onClose();
            }}
            className="w-full flex items-center justify-between px-3 py-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          >
            <span className="inline-flex items-center gap-2.5">
              <Activity className="w-3.5 h-3.5 text-[var(--text-muted)]" />
              <span>后台任务</span>
            </span>
            <span className="font-mono text-[11px] text-[var(--text-muted)]">
              {backgroundTaskCount}
            </span>
          </button>
        </motion.div>
      )}
    </AnimatePresence>
  );
};
