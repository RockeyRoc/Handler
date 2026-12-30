import React, { useEffect, useRef, useState } from "react";
import { motion } from "motion/react";
import {
  ArrowLeft,
  ArrowRight,
  Minus,
  Search,
  Shield,
  Square,
  Trophy,
  X,
} from "lucide-react";
import { OverviewPopover } from "./OverviewPopover";
import {
  listPendingGates,
  listSubagents,
  windowClose,
  windowMinimize,
  windowToggleMaximize,
} from "../api/bridge";
import type { DrawerTab, OrchestrationGate, TeamRoomStatus, TopAppMode } from "../types/handler";

export interface OpenTabItem {
  id: string;
  label: string;
  runId: string;
  workspacePath: string;
}

interface TitleBarProps {
  openTabs: OpenTabItem[];
  activeTabId: string | null;
  breadcrumbText?: string | null;
  topAppMode: TopAppMode;
  onChangeTopAppMode: (mode: TopAppMode) => void;
  sidebarWidth?: number;
  runningRunIds?: Set<string>;
  currentSubagentCount?: number;
  currentBackgroundTaskCount?: number;
  sidebarCollapsed?: boolean;
  onToggleSidebar?: () => void;
  canGoBack?: boolean;
  canGoForward?: boolean;
  onGoBack?: () => void;
  onGoForward?: () => void;
  onOpenGlobalSearch?: () => void;
  onSelectTab: (tab: OpenTabItem) => void;
  onCloseTab: (tabId: string) => void;
  rightDrawerOpen: boolean;
  onToggleRightDrawer: () => void;
  bottomTerminalOpen: boolean;
  onToggleBottomTerminal: () => void;
  hasActiveInstall?: boolean;
  onOpenDrawerTab?: (tab: DrawerTab) => void;
  onOpenPlugins?: () => void;
  onOpenSubagents?: () => void;
  onOpenBackgroundTasks?: () => void;
  onStatusToast?: (msg: string) => void;
  teamStatus: TeamRoomStatus;
  gatewayListen: string;
  onOpenTeamModal: () => void;
  updateDownloadProgress?: { version: string; percent: number } | null;
}

export const TitleBar: React.FC<TitleBarProps> = React.memo(({
  openTabs,
  activeTabId,
  breadcrumbText,
  topAppMode,
  onChangeTopAppMode,
  sidebarWidth = 256,
  currentSubagentCount,
  currentBackgroundTaskCount,
  sidebarCollapsed = false,
  onToggleSidebar,
  canGoBack = false,
  canGoForward = false,
  onGoBack,
  onGoForward,
  onOpenGlobalSearch,
  rightDrawerOpen,
  onToggleRightDrawer,
  bottomTerminalOpen,
  onToggleBottomTerminal,
  hasActiveInstall = false,
  onOpenDrawerTab,
  onOpenPlugins,
  onOpenSubagents,
  onOpenBackgroundTasks,
  onStatusToast,
  updateDownloadProgress,
}) => {
  const [isMax, setIsMax] = useState(false);
  const [overviewOpen, setOverviewOpen] = useState(false);
  const [pendingGates, setPendingGates] = useState<OrchestrationGate[]>([]);
  const [subagentCount, setSubagentCount] = useState(0);
  const overviewWrapRef = useRef<HTMLDivElement>(null);

  const activeTabObj = openTabs.find((t) => t.id === activeTabId) ?? null;
  const activeRunId = activeTabObj?.runId ?? activeTabId ?? null;

  const refreshOverviewCounts = () => {
    if (!activeRunId) {
      setPendingGates([]);
      setSubagentCount(0);
      return;
    }
    const targetRid = activeRunId;
    void Promise.all([listPendingGates(targetRid), listSubagents(targetRid)])
      .then(([gates, subs]) => {
        setPendingGates(gates);
        setSubagentCount(subs.length);
      })
      .catch(() => {});
  };

  useEffect(() => {
    refreshOverviewCounts();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeRunId]);

  useEffect(() => {
    const onDocDown = (e: MouseEvent) => {
      if (overviewWrapRef.current && !overviewWrapRef.current.contains(e.target as Node)) {
        setOverviewOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocDown);
    return () => document.removeEventListener("mousedown", onDocDown);
  }, []);

  const handleMaximize = async () => {
    const next = await windowToggleMaximize();
    setIsMax(next);
  };

  const leftClusterWidth = sidebarCollapsed ? undefined : Math.max(210, Math.min(340, sidebarWidth - 12));
  const quietBreadcrumb = breadcrumbText?.trim() || (activeTabObj ? activeTabObj.label : "");

  return (
    <header
      data-tauri-drag-region
      onDoubleClick={(e) => {
        const el = e.target as HTMLElement | null;
        if (el?.closest(".app-no-drag, button, a, input, select, textarea")) return;
        void handleMaximize();
      }}
      className="app-drag-region relative z-[100] h-10 shrink-0 flex items-center justify-between px-3 select-none bg-[var(--bg-canvas)] border-b border-[var(--border-subtle)]/50"
    >
      {/* Left: Aligned with Sidebar width — [SidebarToggle] [←] [→] + [🏆 比赛 | 🛡 渗透] */}
      <div className="flex items-center gap-3 min-w-0 flex-1 overflow-hidden">
        <div
          onDoubleClick={(e) => e.stopPropagation()}
          style={leftClusterWidth ? { width: leftClusterWidth } : undefined}
          className="app-no-drag flex items-center justify-between gap-1.5 shrink-0 pr-1"
        >
          <div className="flex items-center gap-0.5">
            <button
              type="button"
              onClick={() => onToggleSidebar?.()}
              className={`p-1.5 rounded-lg transition ${
                sidebarCollapsed
                  ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                  : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
              }`}
              title={sidebarCollapsed ? "展开侧边栏" : "收起侧边栏"}
            >
              <svg
                viewBox="0 0 18 18"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
                className="w-4 h-4"
              >
                <rect x="2.2" y="2.2" width="13.6" height="13.6" rx="3" />
                <line x1="6.6" y1="2.4" x2="6.6" y2="15.6" />
                {sidebarCollapsed ? (
                  <polyline points="10,7.2 11.8,9 10,10.8" />
                ) : (
                  <polyline points="11.6,7.2 9.8,9 11.6,10.8" />
                )}
              </svg>
            </button>

            <button
              type="button"
              disabled={!canGoBack}
              onClick={() => onGoBack?.()}
              className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] disabled:opacity-30 disabled:pointer-events-none transition"
              title="后退"
            >
              <ArrowLeft className="w-3.5 h-3.5" />
            </button>

            <button
              type="button"
              disabled={!canGoForward}
              onClick={() => onGoForward?.()}
              className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] disabled:opacity-30 disabled:pointer-events-none transition"
              title="前进"
            >
              <ArrowRight className="w-3.5 h-3.5" />
            </button>

            <button
              type="button"
              onClick={() => onOpenGlobalSearch?.()}
              className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
              title="全局搜索 (Ctrl+K)"
            >
              <Search className="w-3.5 h-3.5" />
            </button>
          </div>

          {/* Dual-Mode Segmented Pill [🏆 比赛 | 🛡 渗透] with smooth spring layoutId animation */}
          <div
            role="tablist"
            aria-label="工作台模式切换"
            className="relative inline-flex items-center rounded-lg bg-[var(--bg-card)] p-0.5 border border-[var(--border-subtle)]"
          >
            {(
              [
                {
                  id: "contest" as const,
                  label: "比赛",
                  title: "比赛模式（项目树 / 独立会话 / CTF 与科研协同）",
                  Icon: Trophy,
                },
                {
                  id: "pentest" as const,
                  label: "渗透",
                  title: "渗透模式（企业目标 / 态势图 / 资产 / 发现 / 工具执行 / 流量 / 防护审批）",
                  Icon: Shield,
                },
              ] as const
            ).map(({ id, label, title, Icon }) => {
              const active = topAppMode === id;
              return (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  onClick={() => onChangeTopAppMode(id)}
                  title={title}
                  className={`relative z-10 inline-flex items-center gap-1 px-2.5 py-1 rounded-md text-[11px] font-medium transition-colors duration-150 ${
                    active
                      ? "text-[var(--text-primary)]"
                      : "text-[var(--text-muted)] hover:text-[var(--text-secondary)]"
                  }`}
                >
                  {active && (
                    <motion.span
                      layoutId="topAppModeActivePill"
                      transition={{ type: "spring", stiffness: 520, damping: 36, mass: 0.7 }}
                      className="absolute inset-0 -z-10 rounded-md bg-[var(--bg-pill-active)] shadow-sm border border-[var(--border-subtle)]"
                    />
                  )}
                  <Icon className="w-3.5 h-3.5 stroke-[1.75]" />
                  <span>{label}</span>
                </button>
              );
            })}
          </div>
        </div>

        {/* Center: Quiet Plain-Text Breadcrumb (blank on WelcomeView) */}
        {quietBreadcrumb && (
          <div className="min-w-0 flex-1 text-[12px] text-[var(--text-secondary)] truncate pl-1">
            {quietBreadcrumb}
          </div>
        )}
      </div>

      {/* Right: Minimal Controls ([Overview] [RightDrawer] [BottomTerminal] + Native Window Buttons) */}
      <div
        onDoubleClick={(e) => e.stopPropagation()}
        className="app-no-drag flex items-center gap-1 shrink-0"
      >
        {updateDownloadProgress && (
          <span
            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-sky-500/15 border border-sky-500/35 text-[11px] font-mono text-sky-300"
            title={`正在下载 ${updateDownloadProgress.version}`}
          >
            <span>↑ {updateDownloadProgress.percent}%</span>
          </span>
        )}

        <div ref={overviewWrapRef} className="relative">
          <button
            type="button"
            onClick={() => {
              const next = !overviewOpen;
              setOverviewOpen(next);
              if (next) refreshOverviewCounts();
            }}
            className={`relative p-1.5 rounded-lg transition ${
              overviewOpen
                ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
            }`}
            title="运行状态总览（审批门 / 子智能体 / 后台任务）"
          >
            <svg viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth="1.6" className="w-4 h-4">
              <circle cx="9" cy="9" r="6.2" />
              <circle cx="9" cy="9" r="2" fill="currentColor" />
            </svg>
            {(pendingGates.length > 0 || (currentSubagentCount ?? subagentCount) > 0 || hasActiveInstall) && (
              <span className="absolute top-1 right-1 w-1.5 h-1.5 rounded-full bg-[var(--accent-coral)]" />
            )}
          </button>

          {overviewOpen && (
            <OverviewPopover
              open={overviewOpen}
              onClose={() => setOverviewOpen(false)}
              pendingGates={pendingGates}
              subagentCount={currentSubagentCount ?? subagentCount}
              backgroundTaskCount={currentBackgroundTaskCount ?? 0}
              onRefreshOverview={refreshOverviewCounts}
              onOpenDrawerTab={onOpenDrawerTab ?? (() => {})}
              onOpenPlugins={onOpenPlugins ?? (() => {})}
              onOpenSubagents={onOpenSubagents ?? (() => {})}
              onOpenBackgroundTasks={onOpenBackgroundTasks ?? (() => {})}
              onStatusToast={onStatusToast ?? (() => {})}
            />
          )}
        </div>

        <button
          type="button"
          onClick={onToggleRightDrawer}
          className={`p-1.5 rounded-lg transition ${
            rightDrawerOpen
              ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
              : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
          }`}
          title={rightDrawerOpen ? "收起右侧抽屉" : "展开右侧抽屉"}
        >
          <svg viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" className="w-4 h-4">
            <rect x="2.2" y="2.2" width="13.6" height="13.6" rx="3" />
            <line x1="11.4" y1="2.4" x2="11.4" y2="15.6" />
          </svg>
        </button>

        <button
          type="button"
          onClick={onToggleBottomTerminal}
          className={`p-1.5 rounded-lg transition ${
            bottomTerminalOpen
              ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
              : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
          }`}
          title={bottomTerminalOpen ? "收起底部终端" : "展开底部终端"}
        >
          <svg viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" className="w-4 h-4">
            <rect x="2.2" y="2.2" width="13.6" height="13.6" rx="3" />
            <line x1="2.4" y1="11.4" x2="15.6" y2="11.4" />
          </svg>
        </button>

        <div className="flex items-center ml-1 pl-1 border-l border-[var(--border-subtle)]">
          <button
            type="button"
            onClick={() => void windowMinimize()}
            className="p-1.5 rounded-md text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
            title="最小化"
          >
            <Minus className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => void handleMaximize()}
            className="p-1.5 rounded-md text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
            title={isMax ? "还原窗口" : "最大化"}
          >
            <Square className="w-3 h-3" />
          </button>
          <button
            type="button"
            onClick={() => void windowClose()}
            className="p-1.5 rounded-md text-[var(--text-muted)] hover:text-rose-400 hover:bg-rose-500/15 transition"
            title="关闭"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>
    </header>
  );
});
