import React, { useMemo, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Bot, Maximize2, PanelRightClose, Plus, RefreshCw, X } from "lucide-react";
import { getSubagentParts } from "../api/bridge";
import type { SubagentPartsDto, SubagentSummaryDto } from "../types/handler";
import { SubagentGlyphIcon } from "./BrandIcons";
import { SubagentDetailView } from "./SubagentDetailView";

interface SubagentDrawerProps {
  open: boolean;
  onClose: () => void;
  subagents: SubagentSummaryDto[];
  onRefresh?: () => void;
  onStatusToast: (msg: string) => void;
}

function formatRelativeTime(epochSecs: number): string {
  if (!epochSecs) return "";
  const nowSec = Math.floor(Date.now() / 1000);
  const diff = Math.max(0, nowSec - epochSecs);
  if (diff < 60) return "刚刚";
  if (diff < 3600) return `${Math.floor(diff / 60)}分钟前`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}小时前`;
  return `${Math.floor(diff / 86400)}天前`;
}

function buildDisplayTitle(s: SubagentSummaryDto): string {
  const raw = (s.objective || s.summary || "").trim();
  if (raw) {
    const firstLine = raw.split(/\r?\n/)[0].replace(/^[#*\-\s]+/, "").trim();
    if (firstLine.length > 0) {
      return firstLine.length > 48 ? `${firstLine.slice(0, 48)}…` : firstLine;
    }
  }
  return `${s.worker_kind || "Specialist"} · ${s.dispatch_id.slice(0, 10)}`;
}

export interface SubagentsDockedPanelProps {
  subagents: SubagentSummaryDto[];
  onRefresh?: () => void;
  onStatusToast: (msg: string) => void;
}

/**
 * v0.6.1 Docked Right-Panel view for Subagents (no full-screen overlay backdrop).
 */
export const SubagentsDockedPanel: React.FC<SubagentsDockedPanelProps> = ({
  subagents,
  onRefresh,
  onStatusToast,
}) => {
  const [selectedSummary, setSelectedSummary] = useState<SubagentSummaryDto | null>(null);
  const [selectedParts, setSelectedParts] = useState<SubagentPartsDto | null>(null);
  const [detailMode, setDetailMode] = useState(false);
  const [loadingParts, setLoadingParts] = useState(false);

  const { activeList, waitingApprovalList, finishedList } = useMemo(() => {
    const active: SubagentSummaryDto[] = [];
    const waitingApproval: SubagentSummaryDto[] = [];
    const finished: SubagentSummaryDto[] = [];
    for (const s of subagents) {
      const st = (s.status || "").toLowerCase();
      if (st === "waiting_approval" || st === "awaiting_approval") {
        waitingApproval.push(s);
      } else if (
        st === "running" ||
        st === "queued" ||
        st === "active" ||
        st === "async_started" ||
        st === "started"
      ) {
        // UI-3 & T104: `async_started` MUST stay visibly running until terminal status!
        active.push(s);
      } else {
        finished.push(s);
      }
    }
    return { activeList: active, waitingApprovalList: waitingApproval, finishedList: finished };
  }, [subagents]);

  const handleOpenDetail = async (item: SubagentSummaryDto) => {
    setSelectedSummary(item);
    setDetailMode(true);
    setSelectedParts(null);
    setLoadingParts(true);
    try {
      const parts = await getSubagentParts(item.dispatch_id);
      setSelectedParts(parts);
    } catch (e) {
      setSelectedParts({
        dispatch_id: item.dispatch_id,
        worker_id: item.worker_id || item.worker_kind,
        role: item.worker_kind,
        objective: item.objective || buildDisplayTitle(item),
        summary: item.summary || "该子智能体已完成执行，暂无更多持久化文本摘要。",
        evidence_path: null,
        bounce_count: 0,
        steps: [],
      });
      onStatusToast(`已使用摘要回退加载详情 (${String(e).slice(0, 60)})`);
    } finally {
      setLoadingParts(false);
    }
  };

  if (detailMode) {
    return (
      <div className="h-full flex flex-col min-h-0">
        <SubagentDetailView
          summary={selectedSummary}
          parts={selectedParts}
          loading={loadingParts}
          onBack={() => setDetailMode(false)}
          onStatusToast={onStatusToast}
        />
      </div>
    );
  }

  return (
    <div className="h-full flex flex-col min-h-0">
      <div className="px-3.5 py-2 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 shrink-0">
        <div className="inline-flex items-center gap-2 text-xs font-semibold text-[var(--text-primary)]">
          <Bot className="w-3.5 h-3.5 text-sky-400" />
          <span>子智能体 ({subagents.length})</span>
        </div>
        {onRefresh && (
          <button
            type="button"
            onClick={onRefresh}
            className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
            title="刷新子智能体列表"
          >
            <RefreshCw className="w-3.5 h-3.5" />
          </button>
        )}
      </div>

      <div className="flex-1 overflow-y-auto px-3.5 py-3.5 space-y-5 text-xs">
        {waitingApprovalList.length > 0 && (
          <section className="space-y-2">
            <div className="text-[11px] font-medium text-amber-300 flex items-center gap-1.5">
              <span>等待审批</span>
              <span>·</span>
              <span className="font-mono">{waitingApprovalList.length}</span>
            </div>
            <div className="space-y-1">
              {waitingApprovalList.map((s) => (
                <button
                  key={s.dispatch_id}
                  type="button"
                  onClick={() => void handleOpenDetail(s)}
                  className="w-full flex items-center justify-between gap-2.5 px-2.5 py-2 rounded-xl border border-amber-500/35 bg-amber-500/10 hover:bg-amber-500/15 transition text-left"
                >
                  <div className="min-w-0">
                    <div className="text-[12px] font-medium text-amber-200 truncate">
                      {buildDisplayTitle(s)}
                    </div>
                    <div className="text-[10px] text-amber-300/80 font-mono truncate">
                      {s.worker_kind} · 待审批桥确认
                    </div>
                  </div>
                  <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-amber-500/20 text-amber-200 font-mono shrink-0">
                    待审批
                  </span>
                </button>
              ))}
            </div>
          </section>
        )}

        <section className="space-y-2">
          <div className="text-[11px] font-medium text-[var(--text-muted)] flex items-center gap-1.5">
            <span>运行中</span>
            <span>·</span>
            <span className="font-mono">{activeList.length}</span>
          </div>
          {activeList.length === 0 ? (
            <div className="text-[11.5px] text-[var(--text-muted)] py-1">
              没有运行中的子智能体
            </div>
          ) : (
            <div className="space-y-1">
              {activeList.map((s) => (
                <button
                  key={s.dispatch_id}
                  type="button"
                  onClick={() => void handleOpenDetail(s)}
                  className="w-full flex items-center justify-between gap-2.5 px-2.5 py-2 rounded-xl hover:bg-white/[0.05] transition text-left group"
                >
                  <div className="flex items-center gap-2.5 min-w-0">
                    <div className="relative shrink-0">
                      <SubagentGlyphIcon kind={s.worker_kind || s.worker_id || "specialist"} size={20} />
                      <span className="absolute -bottom-0.5 -right-0.5 w-2 h-2 rounded-full bg-sky-400 animate-pulse ring-2 ring-[var(--bg-rail)]" />
                    </div>
                    <div className="min-w-0">
                      <div className="text-[12px] font-medium text-[var(--text-primary)] truncate group-hover:text-white">
                        {buildDisplayTitle(s)}
                      </div>
                      <div className="text-[10px] text-sky-300/90 font-mono truncate">
                        {s.worker_kind} · {s.model_id || s.host_id}
                      </div>
                    </div>
                  </div>
                  <span className="text-[10.5px] text-sky-300 shrink-0 font-mono">
                    执行中
                  </span>
                </button>
              ))}
            </div>
          )}
        </section>

        <section className="space-y-2">
          <div className="text-[11px] font-medium text-[var(--text-muted)] flex items-center gap-1.5">
            <span>已结束</span>
            <span>·</span>
            <span className="font-mono">{finishedList.length}</span>
          </div>
          {finishedList.length === 0 ? (
            <div className="py-4 text-[11.5px] text-[var(--text-muted)] flex items-center gap-2">
              <Plus className="w-3.5 h-3.5 opacity-60 shrink-0" />
              <span>在「主从」或「集群」模式下委派子智能体后，将在此停靠展示轨迹与详情。</span>
            </div>
          ) : (
            <div className="space-y-1">
              {finishedList.map((s) => (
                <button
                  key={s.dispatch_id}
                  type="button"
                  onClick={() => void handleOpenDetail(s)}
                  className="w-full flex items-center justify-between gap-2.5 px-2.5 py-2 rounded-xl hover:bg-white/[0.05] transition text-left group"
                >
                  <div className="flex items-center gap-2.5 min-w-0">
                    <SubagentGlyphIcon
                      kind={s.worker_kind || s.worker_id || "specialist"}
                      size={20}
                    />
                    <div className="min-w-0">
                      <div className="text-[12px] font-medium text-[var(--text-primary)] truncate group-hover:text-white">
                        {buildDisplayTitle(s)}
                      </div>
                      <div className="text-[10px] text-[var(--text-muted)] truncate flex items-center gap-1.5">
                        <span className="font-mono text-zinc-400">{s.worker_kind}</span>
                        {s.model_id && (
                          <>
                            <span>·</span>
                            <span className="font-mono truncate">{s.model_id}</span>
                          </>
                        )}
                      </div>
                    </div>
                  </div>
                  <span className="text-[10.5px] text-[var(--text-muted)] shrink-0">
                    {formatRelativeTime(s.finished_at ?? s.started_at)}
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

export const SubagentDrawer: React.FC<SubagentDrawerProps> = ({
  open,
  onClose,
  subagents,
  onRefresh,
  onStatusToast,
}) => {
  const [selectedSummary, setSelectedSummary] = useState<SubagentSummaryDto | null>(null);
  const [selectedParts, setSelectedParts] = useState<SubagentPartsDto | null>(null);
  const [detailMode, setDetailMode] = useState(false);
  const [loadingParts, setLoadingParts] = useState(false);
  const [wide, setWide] = useState(false);

  const { activeList, waitingApprovalList, finishedList } = useMemo(() => {
    const active: SubagentSummaryDto[] = [];
    const waitingApproval: SubagentSummaryDto[] = [];
    const finished: SubagentSummaryDto[] = [];
    for (const s of subagents) {
      const st = (s.status || "").toLowerCase();
      if (st === "waiting_approval" || st === "awaiting_approval") {
        waitingApproval.push(s);
      } else if (
        st === "running" ||
        st === "queued" ||
        st === "active" ||
        st === "async_started" ||
        st === "started"
      ) {
        // UI-3 & T104: `async_started` MUST stay visibly running until terminal status!
        active.push(s);
      } else {
        finished.push(s);
      }
    }
    return { activeList: active, waitingApprovalList: waitingApproval, finishedList: finished };
  }, [subagents]);

  const handleOpenDetail = async (item: SubagentSummaryDto) => {
    setSelectedSummary(item);
    setDetailMode(true);
    setSelectedParts(null);
    setLoadingParts(true);
    try {
      const parts = await getSubagentParts(item.dispatch_id);
      setSelectedParts(parts);
    } catch (e) {
      // Fallback synthetic detail from summary row so detail view is never blank
      setSelectedParts({
        dispatch_id: item.dispatch_id,
        worker_id: item.worker_id || item.worker_kind,
        role: item.worker_kind,
        objective: item.objective || buildDisplayTitle(item),
        summary: item.summary || "该子智能体已完成执行，暂无更多持久化文本摘要。",
        evidence_path: null,
        bounce_count: 0,
        steps: [],
      });
      onStatusToast(`已使用摘要回退加载详情 (${String(e).slice(0, 60)})`);
    } finally {
      setLoadingParts(false);
    }
  };

  return (
    <AnimatePresence>
      {open && (
        <div
          className="fixed top-9 inset-x-0 bottom-0 z-50 flex justify-end bg-black/45"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) {
              setDetailMode(false);
              onClose();
            }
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
            className={`${wide ? "max-w-2xl" : "max-w-lg"} w-full h-full bg-[#19191b] border-l border-[var(--border-strong)] shadow-2xl flex flex-col transition-[max-width] duration-200`}
          >
            {/* Figure 3 / 4 Top Tab Chrome */}
            <div className="px-3.5 py-2.5 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 shrink-0">
              <div className="flex items-center gap-2 min-w-0">
                <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-medium text-[var(--text-primary)]">
                  <Bot className="w-3.5 h-3.5 text-zinc-300" />
                  <span>子智能体</span>
                  <button
                    type="button"
                    onClick={() => {
                      setDetailMode(false);
                      onClose();
                    }}
                    className="ml-1 p-0.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-white/10 transition"
                    title="关闭"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
                {onRefresh && (
                  <button
                    type="button"
                    onClick={onRefresh}
                    className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                    title="刷新子智能体列表"
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                  </button>
                )}
              </div>

              <div className="flex items-center gap-1">
                <button
                  type="button"
                  onClick={() => setWide((v) => !v)}
                  className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                  title={wide ? "还原宽度" : "加宽视图"}
                >
                  <Maximize2 className="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setDetailMode(false);
                    onClose();
                  }}
                  className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                  title="收起面板"
                >
                  <PanelRightClose className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            {detailMode ? (
              <SubagentDetailView
                summary={selectedSummary}
                parts={selectedParts}
                loading={loadingParts}
                onBack={() => setDetailMode(false)}
                onStatusToast={onStatusToast}
              />
            ) : (
              <div className="flex-1 overflow-y-auto px-4 py-4 space-y-6 text-xs">
                {waitingApprovalList.length > 0 && (
                  <section className="space-y-2">
                    <div className="text-[11.5px] font-medium text-amber-300 flex items-center gap-1.5">
                      <span>等待审批</span>
                      <span>·</span>
                      <span className="font-mono">{waitingApprovalList.length}</span>
                    </div>
                    <div className="space-y-1">
                      {waitingApprovalList.map((s) => (
                        <button
                          key={s.dispatch_id}
                          type="button"
                          onClick={() => void handleOpenDetail(s)}
                          className="w-full flex items-center justify-between gap-2.5 px-2.5 py-2 rounded-xl border border-amber-500/35 bg-amber-500/10 hover:bg-amber-500/15 transition text-left"
                        >
                          <div className="min-w-0">
                            <div className="text-[12px] font-medium text-amber-200 truncate">
                              {buildDisplayTitle(s)}
                            </div>
                            <div className="text-[10px] text-amber-300/80 font-mono truncate">
                              {s.worker_kind} · 待审批桥确认
                            </div>
                          </div>
                          <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-amber-500/20 text-amber-200 font-mono shrink-0">
                            待审批
                          </span>
                        </button>
                      ))}
                    </div>
                  </section>
                )}

                {/* 运行中 · N */}
                <section className="space-y-2.5">
                  <div className="text-[11.5px] font-medium text-[var(--text-muted)] flex items-center gap-1.5">
                    <span>运行中</span>
                    <span>·</span>
                    <span className="font-mono">{activeList.length}</span>
                  </div>
                  {activeList.length === 0 ? (
                    <div className="text-[12px] text-[var(--text-muted)] py-1">
                      没有已开启的子代理
                    </div>
                  ) : (
                    <div className="space-y-1">
                      {activeList.map((s) => (
                        <button
                          key={s.dispatch_id}
                          type="button"
                          onClick={() => void handleOpenDetail(s)}
                          className="w-full flex items-center justify-between gap-3 px-2.5 py-2.5 rounded-xl hover:bg-white/[0.05] transition text-left group"
                        >
                          <div className="flex items-center gap-3 min-w-0">
                            <div className="relative">
                              <SubagentGlyphIcon kind={s.worker_kind || s.worker_id || "specialist"} size={22} />
                              <span className="absolute -bottom-0.5 -right-0.5 w-2 h-2 rounded-full bg-sky-400 animate-pulse ring-2 ring-[#19191b]" />
                            </div>
                            <div className="min-w-0">
                              <div className="text-[13px] font-medium text-[var(--text-primary)] truncate group-hover:text-white">
                                {buildDisplayTitle(s)}
                              </div>
                              <div className="text-[10.5px] text-sky-300/90 font-mono truncate">
                                {s.worker_kind} · {s.model_id || s.host_id}
                              </div>
                            </div>
                          </div>
                          <span className="text-[11px] text-sky-300 shrink-0 font-mono">
                            执行中
                          </span>
                        </button>
                      ))}
                    </div>
                  )}
                </section>

                {/* 已结束 · N */}
                <section className="space-y-2.5">
                  <div className="text-[11.5px] font-medium text-[var(--text-muted)] flex items-center gap-1.5">
                    <span>已结束</span>
                    <span>·</span>
                    <span className="font-mono">{finishedList.length}</span>
                  </div>
                  {finishedList.length === 0 ? (
                    <div className="py-6 text-[12px] text-[var(--text-muted)] flex items-center gap-2">
                      <Plus className="w-3.5 h-3.5 opacity-60" />
                      <span>在「主从」或「集群」模式下委派子智能体后，将在此按角色与任务展示。</span>
                    </div>
                  ) : (
                    <div className="space-y-1">
                      {finishedList.map((s) => (
                        <button
                          key={s.dispatch_id}
                          type="button"
                          onClick={() => void handleOpenDetail(s)}
                          className="w-full flex items-center justify-between gap-3 px-2.5 py-2.5 rounded-xl hover:bg-white/[0.05] transition text-left group"
                        >
                          <div className="flex items-center gap-3 min-w-0">
                            <SubagentGlyphIcon
                              kind={s.worker_kind || s.worker_id || "specialist"}
                              size={22}
                            />
                            <div className="min-w-0">
                              <div className="text-[13px] font-medium text-[var(--text-primary)] truncate group-hover:text-white">
                                {buildDisplayTitle(s)}
                              </div>
                              <div className="text-[10.5px] text-[var(--text-muted)] truncate flex items-center gap-1.5">
                                <span className="font-mono text-zinc-400">
                                  {s.worker_kind}
                                </span>
                                {s.model_id && (
                                  <>
                                    <span>·</span>
                                    <span className="font-mono truncate">{s.model_id}</span>
                                  </>
                                )}
                              </div>
                            </div>
                          </div>
                          <span className="text-[11px] text-[var(--text-muted)] shrink-0">
                            {formatRelativeTime(s.finished_at ?? s.started_at)}
                          </span>
                        </button>
                      ))}
                    </div>
                  )}
                </section>
              </div>
            )}
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
};
