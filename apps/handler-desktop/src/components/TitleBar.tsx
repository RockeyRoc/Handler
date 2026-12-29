import React, { useEffect, useRef, useState } from "react";
import {
  ArrowLeft,
  ArrowRight,
  Minus,
  Search,
  Square,
  Users,
  X,
} from "lucide-react";
import { HandlerLogo } from "./BrandIcons";
import { OverviewPopover } from "./OverviewPopover";
import {
  listPendingGates,
  listSubagents,
  windowClose,
  windowMinimize,
  windowToggleMaximize,
} from "../api/bridge";
import type { DrawerTab, OrchestrationGate, TeamRoomStatus } from "../types/handler";

export interface OpenTabItem {
  id: string;
  label: string;
  runId: string;
  workspacePath: string;
}

interface TitleBarProps {
  openTabs: OpenTabItem[];
  activeTabId: string | null;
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
  teamStatus,
  gatewayListen,
  onOpenTeamModal,
  updateDownloadProgress,
}) => {
  const [isMax, setIsMax] = useState(false);
  const [overviewOpen, setOverviewOpen] = useState(false);
  const [pendingGates, setPendingGates] = useState<OrchestrationGate[]>([]);
  const [subagentCount, setSubagentCount] = useState(0);
  const overviewWrapRef = useRef<HTMLDivElement>(null);

  const activeTabObj =
    openTabs.find((t) => t.id === activeTabId) ?? null;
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
    // Zero-idle polling: only refresh on activeRunId change or when user opens the Overview popover.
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

  return (
    <header
      data-tauri-drag-region
      onDoubleClick={(e) => {
        const el = e.target as HTMLElement | null;
        if (el?.closest(".app-no-drag, button, a, input, select, textarea")) return;
        void handleMaximize();
      }}
      className="app-drag-region relative z-[100] h-10 shrink-0 flex items-center justify-between px-3 select-none bg-[var(--bg-canvas)] border-b border-transparent"
    >
      {/* Left: Quiet Reference-Video Navigation Cluster ([SidebarToggle] [<] [>]) + Breadcrumb */}
      <div className="flex items-center gap-2 min-w-0 flex-1 overflow-hidden">
        <div
          onDoubleClick={(e) => e.stopPropagation()}
          className="app-no-drag flex items-center gap-0.5 shrink-0"
        >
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

        <div className="flex items-center gap-1.5 text-[12px] text-[var(--text-secondary)] min-w-0 pl-1.5">
          <HandlerLogo size={16} />
          <span className="tracking-tight text-[var(--text-primary)] font-medium shrink-0">
            Handler
          </span>
          <span className="text-[10.5px] font-mono text-[var(--text-muted)] shrink-0">
            v0.9.0
          </span>
          {activeTabObj && (
            <>
              <span className="text-[var(--text-muted)]/60 shrink-0">/</span>
              <span className="truncate text-[var(--text-secondary)] max-w-[360px]">
                {activeTabObj.label}
              </span>
            </>
          )}
        </div>
      </div>

      {/* Right: Update Progress Pill + Team Pill + Overview Icon + Drawer Toggle + Native Window Buttons */}
      <div
        onDoubleClick={(e) => e.stopPropagation()}
        className="app-no-drag flex items-center gap-1.5 shrink-0"
      >
        {updateDownloadProgress && (
          <span
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-sky-500/15 border border-sky-500/35 text-[11px] font-mono text-sky-300"
            title={`正在下载 ${updateDownloadProgress.version}`}
          >
            <span>↑ 正在下载... {updateDownloadProgress.percent}%</span>
          </span>
        )}

        <button
          type="button"
          onClick={onOpenTeamModal}
          className={`flex items-center gap-1.5 px-2.5 py-1 rounded-full text-[11px] font-medium border transition ${
            teamStatus.active
              ? "bg-emerald-500/12 border-emerald-500/35 text-emerald-300"
              : "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
          }`}
          title="LAN 团队协作房间状态"
        >
          <Users className="w-3 h-3" />
          {teamStatus.active ? (
            <span>
              {teamStatus.invite_code ? `Host · ${teamStatus.invite_code}` : "Peer"} ·{" "}
              {teamStatus.members.length} 在线
            </span>
          ) : (
            <span className="font-mono">{gatewayListen}</span>
          )}
        </button>

        {/* M7: Global top-bar Situation Map button intentionally removed; Situation Map lives inside 测试项目 */}

        {/* Minimalist Antigravity Overview Icon (Rounded Square with 3 Horizontal Lines) right next to Drawer Toggle */}
        <div ref={overviewWrapRef} className="relative flex items-center">
          <button
            type="button"
            onClick={() => {
              const next = !overviewOpen;
              setOverviewOpen(next);
              if (next) refreshOverviewCounts();
            }}
            className={`relative p-1.5 rounded-full transition ${
              overviewOpen
                ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
            }`}
            title="Overview：审核 / Files / Terminal / Plugins / 后台任务"
          >
            <svg
              viewBox="0 0 18 18"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.6"
              strokeLinecap="round"
              strokeLinejoin="round"
              className="w-4 h-4"
            >
              <rect x="2.2" y="2.2" width="13.6" height="13.6" rx="3" />
              <line x1="5.4" y1="6.2" x2="12.6" y2="6.2" />
              <line x1="5.4" y1="9.1" x2="12.6" y2="9.1" />
              <line x1="5.4" y1="12" x2="9.6" y2="12" />
            </svg>
            {pendingGates.length > 0 && (
              <span className="absolute top-0.5 right-0.5 w-1.5 h-1.5 rounded-full bg-amber-400 animate-pulse" />
            )}
          </button>

          <OverviewPopover
            open={overviewOpen}
            onClose={() => setOverviewOpen(false)}
            pendingGates={pendingGates}
            subagentCount={
              activeRunId
                ? (currentSubagentCount ?? subagentCount)
                : 0
            }
            backgroundTaskCount={
              activeRunId
                ? (currentBackgroundTaskCount ?? 0)
                : 0
            }
            onOpenDrawerTab={(t) => onOpenDrawerTab?.(t)}
            onOpenTerminal={() => {
              if (!bottomTerminalOpen) onToggleBottomTerminal();
            }}
            onOpenPlugins={() => onOpenPlugins?.()}
            onOpenSubagents={() => onOpenSubagents?.()}
            onOpenBackgroundTasks={() => onOpenBackgroundTasks?.()}
            onRefreshOverview={refreshOverviewCounts}
            onStatusToast={(m) => onStatusToast?.(m)}
          />
        </div>

        {/* Bottom Docked Terminal Toggle (Figure 1 & 2: unified 18x18 rounded-rect with up/down chevron) */}
        <button
          type="button"
          onClick={onToggleBottomTerminal}
          className={`relative p-1.5 rounded-full transition ${
            bottomTerminalOpen
              ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
          }`}
          title={bottomTerminalOpen ? "收起底部终端面板" : "展开底部终端面板"}
        >
          <svg
            viewBox="0 0 18 18"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.6"
            strokeLinecap="round"
            strokeLinejoin="round"
            className="w-4 h-4"
          >
            <rect x="2.2" y="2.2" width="13.6" height="13.6" rx="3" />
            <line x1="2.4" y1="11.4" x2="15.6" y2="11.4" />
            {bottomTerminalOpen ? (
              <polyline points="7.1,6.1 9,8 10.9,6.1" />
            ) : (
              <polyline points="7.1,7.9 9,6 10.9,7.9" />
            )}
          </svg>
          {hasActiveInstall && (
            <span className="absolute top-0.5 right-0.5 w-1.5 h-1.5 rounded-full bg-sky-400 animate-pulse" />
          )}
        </button>

        {/* Right Drawer Toggle (unified 18x18 rounded-rect stroke style matching Figure 1) */}
        <button
          type="button"
          onClick={onToggleRightDrawer}
          className={`p-1.5 rounded-full transition ${
            rightDrawerOpen
              ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
          }`}
          title={rightDrawerOpen ? "收起右侧工作抽屉" : "展开右侧工作抽屉"}
        >
          <svg
            viewBox="0 0 18 18"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.6"
            strokeLinecap="round"
            strokeLinejoin="round"
            className="w-4 h-4"
          >
            <rect x="2.2" y="2.2" width="13.6" height="13.6" rx="3" />
            <line x1="11.4" y1="2.4" x2="11.4" y2="15.6" />
            {rightDrawerOpen ? (
              <polyline points="6.4,7.2 8.2,9 6.4,10.8" />
            ) : (
              <polyline points="8,7.2 6.2,9 8,10.8" />
            )}
          </svg>
        </button>

        <div className="h-3.5 w-[1px] bg-[var(--border-subtle)] mx-0.5" />

        <button
          type="button"
          onClick={() => void windowMinimize()}
          className="p-1.5 rounded-md text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          title="最小化"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          onClick={() => void handleMaximize()}
          className="p-1.5 rounded-md text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          title={isMax ? "还原" : "最大化"}
        >
          <Square className="w-3 h-3" />
        </button>
        <button
          type="button"
          onClick={() => void windowClose()}
          className="p-1.5 rounded-md text-[var(--text-secondary)] hover:text-rose-200 hover:bg-rose-500/25 transition"
          title="关闭"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </header>
  );
});
