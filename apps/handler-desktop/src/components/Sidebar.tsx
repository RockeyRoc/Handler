import React, { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  Archive,
  ArrowLeft,
  BarChart3,
  BookOpen,
  Bot,
  Box,
  Check,
  ChevronDown,
  ChevronRight,
  ChevronsUpDown,
  Clock,
  Flag,
  Folder,
  FolderPlus,
  HelpCircle,
  Layers,
  LayoutGrid,
  Lock,
  MoreHorizontal,
  Network,
  Palette,
  Pencil,
  Pin,
  PinOff,
  Plus,
  Radio,
  Search,
  Server,
  Settings,
  Shield,
  SlidersHorizontal,
  SquarePen,
  Target,
  Terminal,
  Trash2,
  User,
  Users,
  Wifi,
  Wrench,
} from "lucide-react";
import { listRuns } from "../api/bridge";
import type { PentestSubView } from "./pentest/PentestWorkbenchView";
import type { SettingsModalSectionId } from "./SettingsModal";
import { PortalPopover } from "./PortalPopover";
import type {
  AppSurface,
  GatewayStatusDto,
  RunMode,
  RunRecord,
  SpaceMode,
  StandaloneRunItemDto,
  TeamRoomStatus,
  TeamSharedProject,
  TopAppMode,
  UserProfileDto,
  WorkspaceSummaryDto,
} from "../types/handler";

interface SidebarProps {
  collapsed: boolean;
  width?: number;
  isResizing?: boolean;
  sidebarRef?: React.RefObject<HTMLElement | null>;
  onToggleCollapse?: () => void;
  spaceMode: SpaceMode;
  onSwitchSpaceMode: (mode: SpaceMode) => void;
  onOpenTeamModal: () => void;
  onOpenTeamCreateJoin?: () => void;
  onOpenTeamManage?: () => void;
  onOpenProfileModal?: () => void;
  onSelectTeamProject?: (project: TeamSharedProject) => void;
  userProfile?: UserProfileDto | null;
  teamStatus: TeamRoomStatus;
  surface: AppSurface;
  onSelectSurface: (surface: AppSurface) => void;
  topAppMode?: TopAppMode;
  pentestSubView?: PentestSubView;
  onSelectPentestSubView?: (view: PentestSubView) => void;
  pentestExtraView?: "tools" | "traffic" | "guard" | null;
  onSelectPentestExtraView?: (view: "tools" | "traffic" | "guard" | null) => void;
  pentestAllEnterprises?: boolean;
  onSelectPentestAllEnterprises?: () => void;
  onManageEnterprises?: () => void;
  onOpenSettingsModal?: (section?: SettingsModalSectionId) => void;
  onToggleEgressLock?: () => void;
  onExitHostsMode?: () => void;
  hostPoolSidebarNode?: React.ReactNode;
  onNewStandaloneTask: () => void;
  onOpenGlobalSearch?: () => void;
  workspaces: WorkspaceSummaryDto[];
  selectedWorkspace: string;
  drilledProjectPath: string | null;
  onExitProjectDrilldown: () => void;
  onSelectWorkspaceProject: (wsPath: string) => void;
  onOpenCreateProjectModal: () => void;
  onQuickNewTaskInProject: (wsPath: string) => void;
  onOpenProjectSettings: (wsPath: string) => void;
  onRenameWorkspace: (wsPath: string, displayName: string) => Promise<void>;
  onDeleteWorkspace: (wsPath: string, removeFiles: boolean) => Promise<void>;
  onReorderWorkspaces: (orderedPaths: string[]) => Promise<void>;
  runs: RunRecord[];
  standaloneRuns?: StandaloneRunItemDto[];
  runningRunIds?: Set<string>;
  selectedRunId: string | null;
  onSelectRun: (runId: string) => void;
  onSelectStandaloneRun?: (
    workspacePath: string,
    runId: string,
    label?: string,
  ) => void;
  onRenameRun: (runId: string, title: string) => Promise<void>;
  onTogglePinRun: (runId: string, pinned: boolean) => Promise<void>;
  archivedRunIds?: Set<string>;
  onToggleArchiveRun?: (runId: string, archived: boolean) => Promise<void> | void;
  onDeleteRun: (runId: string) => Promise<void>;
  onRenameStandaloneRun?: (
    workspacePath: string,
    runId: string,
    title: string,
  ) => Promise<void>;
  onTogglePinStandaloneRun?: (
    workspacePath: string,
    runId: string,
    pinned: boolean,
  ) => Promise<void>;
  onDeleteStandaloneRun?: (
    workspacePath: string,
    runId: string,
  ) => Promise<void>;
  onReorderRuns: (orderedIds: string[]) => Promise<void>;
  gatewayStatus: GatewayStatusDto;
  runtimeMode: RunMode;
}

export const Sidebar: React.FC<SidebarProps> = React.memo(({
  collapsed,
  width = 260,
  isResizing = false,
  sidebarRef,
  spaceMode,
  onSwitchSpaceMode,
  onOpenTeamModal,
  onOpenTeamCreateJoin,
  onOpenTeamManage,
  onOpenProfileModal: _onOpenProfileModal,
  onSelectTeamProject,
  userProfile,
  teamStatus,
  surface,
  onSelectSurface,
  topAppMode = "contest",
  pentestSubView = "home",
  onSelectPentestSubView,
  pentestExtraView = null,
  onSelectPentestExtraView,
  pentestAllEnterprises = false,
  onSelectPentestAllEnterprises,
  onManageEnterprises,
  onOpenSettingsModal,
  onToggleEgressLock,
  onExitHostsMode,
  hostPoolSidebarNode,
  onNewStandaloneTask,
  onOpenGlobalSearch: _onOpenGlobalSearch,
  workspaces,
  selectedWorkspace,
  drilledProjectPath,
  onExitProjectDrilldown,
  onSelectWorkspaceProject,
  onOpenCreateProjectModal,
  onQuickNewTaskInProject,
  onOpenProjectSettings,
  onRenameWorkspace,
  onDeleteWorkspace,
  onReorderWorkspaces,
  runs,
  standaloneRuns = [],
  runningRunIds,
  selectedRunId,
  onSelectRun,
  onSelectStandaloneRun,
  onRenameRun,
  onTogglePinRun,
  archivedRunIds,
  onToggleArchiveRun,
  onDeleteRun,
  onRenameStandaloneRun,
  onTogglePinStandaloneRun,
  onDeleteStandaloneRun,
  onReorderRuns,
  gatewayStatus,
  runtimeMode,
}) => {
  const [projectsOpen, setProjectsOpen] = useState(true);
  const [standaloneOpen, setStandaloneOpen] = useState(true);
  const [tasksOpen, setTasksOpen] = useState(true);
  const [showAllProjectRuns, setShowAllProjectRuns] = useState(false);
  const [showAllStandaloneRuns, setShowAllStandaloneRuns] = useState(false);
  const MAX_VISIBLE_TASKS = 5;
  const projectWorkspaces = workspaces.filter((w) => !w.is_standalone);
  const [spaceMenuOpen, setSpaceMenuOpen] = useState(false);
  const spaceMenuRef = useRef<HTMLDivElement>(null);
  const [moreMenuOpen, setMoreMenuOpen] = useState(false);
  const moreMenuRef = useRef<HTMLButtonElement>(null);
  const [pentestProjectMenuOpen, setPentestProjectMenuOpen] = useState(false);
  const [enterpriseQuery, setEnterpriseQuery] = useState("");
  const pentestProjectBtnRef = useRef<HTMLButtonElement>(null);

  // Image 1 (Claude Desktop style): expandable per-project nested session tree
  const [expandedProjectPaths, setExpandedProjectPaths] = useState<Record<string, boolean>>({});
  const [projectRunsCache, setProjectRunsCache] = useState<Record<string, RunRecord[]>>({});

  useEffect(() => {
    if (selectedWorkspace && !projectWorkspaces.every((w) => w.path !== selectedWorkspace)) {
      setExpandedProjectPaths((prev) =>
        prev[selectedWorkspace] === undefined ? { ...prev, [selectedWorkspace]: true } : prev,
      );
      setProjectRunsCache((prev) => ({ ...prev, [selectedWorkspace]: runs }));
    }
  }, [selectedWorkspace, runs]);

  const toggleProjectTreeExpand = (wsPath: string) => {
    const nextOpen = !expandedProjectPaths[wsPath];
    setExpandedProjectPaths((prev) => ({ ...prev, [wsPath]: nextOpen }));
    if (nextOpen && !projectRunsCache[wsPath]) {
      if (wsPath === selectedWorkspace) {
        setProjectRunsCache((prev) => ({ ...prev, [wsPath]: runs }));
      } else {
        void listRuns(wsPath)
          .then((list) => setProjectRunsCache((prev) => ({ ...prev, [wsPath]: list })))
          .catch(() => {});
      }
    }
  };

  const filteredEnterprises = useMemo(() => {
    const q = enterpriseQuery.trim().toLowerCase();
    if (!q) return projectWorkspaces;
    return projectWorkspaces.filter((w) =>
      `${w.display_name || ""} ${w.slug}`.toLowerCase().includes(q),
    );
  }, [projectWorkspaces, enterpriseQuery]);

  const [menuWs, setMenuWs] = useState<WorkspaceSummaryDto | null>(null);
  const menuAnchorRef = useRef<HTMLButtonElement | null>(null);
  const [renamingWs, setRenamingWs] = useState<WorkspaceSummaryDto | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [deletingWs, setDeletingWs] = useState<WorkspaceSummaryDto | null>(null);
  const [deleteFilesToo, setDeleteFilesToo] = useState(true);

  const [draggedWsPath, setDraggedWsPath] = useState<string | null>(null);
  const [dragOverWsPath, setDragOverWsPath] = useState<string | null>(null);

  type RunActionTarget = {
    run: RunRecord;
    workspacePath?: string;
    isStandalone?: boolean;
  };
  const [menuRun, setMenuRun] = useState<RunActionTarget | null>(null);
  const runMenuAnchorRef = useRef<HTMLButtonElement | null>(null);
  const [renamingRun, setRenamingRun] = useState<RunActionTarget | null>(null);
  const [runRenameDraft, setRunRenameDraft] = useState("");
  const [deletingRun, setDeletingRun] = useState<RunActionTarget | null>(null);

  const [draggedRunId, setDraggedRunId] = useState<string | null>(null);
  const [dragOverRunId, setDragOverRunId] = useState<string | null>(null);

  const spaceBadge = teamStatus.active
    ? teamStatus.invite_code
      ? "Host"
      : "Peer"
    : runtimeMode === "offline_solo"
      ? "Local"
      : "Cluster";

  const spaceTitle =
    spaceMode === "team" || teamStatus.active
      ? teamStatus.project_slug || "LAN Team"
      : "个人";

  return (
    <aside
      ref={sidebarRef}
      style={{ width: `${collapsed ? 56 : width}px` }}
      className={`shrink-0 h-full relative bg-[var(--bg-rail)] select-none overflow-hidden ${
        isResizing ? "will-change-[width] transition-none" : "transition-[width] duration-200 ease-out"
      }`}
    >
      {/* Collapsed Icon Rail Layer (Sidebar toggle & Search now live in top TitleBar per Image 11) */}
      <div
        aria-hidden={!collapsed}
        className={`absolute inset-y-0 left-0 w-[56px] flex flex-col items-center py-3 gap-2 transition-opacity duration-200 ${
          collapsed
            ? "opacity-100 pointer-events-auto"
            : "opacity-0 pointer-events-none"
        }`}
      >
        <button
          type="button"
          onClick={onNewStandaloneTask}
          className="p-2 rounded-full bg-[var(--bg-pill-hover)] text-[var(--text-primary)] hover:bg-[var(--bg-pill-selected)] transition"
          title="新任务"
        >
          <Plus className="w-4 h-4" />
        </button>

        <button
          type="button"
          onClick={() => onSelectSurface("hosts")}
          className={`p-2 rounded-full transition ${
            surface === "hosts"
              ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
          }`}
          title="主机 Hosts"
        >
          <Server className="w-4 h-4" />
        </button>

        <button
          type="button"
          onClick={() => onSelectSurface("agents")}
          className={`p-2 rounded-full transition ${
            surface === "agents"
              ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
          }`}
          title="智能体 Agents"
        >
          <Bot className="w-4 h-4" />
        </button>

        <button
          type="button"
          onClick={() => onSelectSurface("arsenal")}
          className={`p-2 rounded-full transition ${
            surface === "arsenal"
              ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
          }`}
          title="武器库 Arsenal"
        >
          <Wrench className="w-4 h-4" />
        </button>

        <button
          type="button"
          onClick={() => onSelectSurface("kb")}
          className={`p-2 rounded-full transition ${
            surface === "kb"
              ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
          }`}
          title="知识库 KB"
        >
          <BookOpen className="w-4 h-4" />
        </button>

        <div className="mt-auto flex flex-col items-center gap-2">
          <button
            type="button"
            onClick={onOpenTeamModal}
            className={`p-2 rounded-full transition ${
              teamStatus.active
                ? "text-emerald-300 bg-emerald-500/15"
                : "text-[var(--text-secondary)] hover:bg-[var(--bg-pill-hover)]"
            }`}
            title="团队与个人空间"
          >
            <Users className="w-4 h-4" />
          </button>
          <button
            type="button"
            onClick={() => onSelectSurface("settings")}
            className={`p-2 rounded-full transition ${
              surface === "settings"
                ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
            }`}
            title="设置"
          >
            <Settings className="w-4 h-4" />
          </button>
        </div>
      </div>

      {/* Expanded Sidebar Content Layer (fixed inner width prevents text wrapping jitter during smooth glide) */}
      <div
        aria-hidden={collapsed}
        style={isResizing ? { width: "100%" } : { width: `${width}px` }}
        className={`h-full flex flex-col px-2.5 py-2.5 gap-2 overflow-hidden transition-opacity duration-200 ${
          collapsed
            ? "opacity-0 pointer-events-none"
            : "opacity-100 pointer-events-auto"
        }`}
      >
      {/* Primary Nav — Competition Mode (default, exact 7 items) OR Pentest Mode (ARTEX Figure 10 + Tools + Traffic) */}
      <AnimatePresence mode="wait" initial={false}>
      {topAppMode === "pentest" ? (
        <motion.div
          key="sidebar-pentest-nav"
          initial={{ opacity: 0, y: 4 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: -4 }}
          transition={{ duration: 0.16, ease: [0.22, 1, 0.36, 1] }}
          className="space-y-1"
        >
          {/* Image 10: ARTEX Enterprise / Target Selector Dropdown (`全部企业 / 显示全部目标`) */}
          <button
            ref={pentestProjectBtnRef}
            type="button"
            onClick={() => setPentestProjectMenuOpen((v) => !v)}
            className="w-full flex items-center justify-between gap-2.5 px-3 py-2 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-left transition"
          >
            <span className="flex items-center gap-2.5 min-w-0">
              <Layers className="w-4 h-4 text-[var(--text-primary)] shrink-0 stroke-[1.75]" />
              <span className="min-w-0 flex flex-col leading-tight">
                <span className="text-[13px] font-medium text-[var(--text-primary)] truncate">
                  {pentestAllEnterprises
                    ? "全部企业"
                    : projectWorkspaces.find((w) => w.path === selectedWorkspace)?.display_name ||
                      projectWorkspaces[0]?.display_name ||
                      "全部企业"}
                </span>
                <span className="text-[11px] text-[var(--text-muted)] truncate mt-0.5">
                  {pentestAllEnterprises || projectWorkspaces.length === 0
                    ? "显示全部目标"
                    : "当前评估企业"}
                </span>
              </span>
            </span>
            <ChevronsUpDown className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
          </button>

          <PortalPopover
            open={pentestProjectMenuOpen}
            anchorRef={pentestProjectBtnRef}
            onClose={() => setPentestProjectMenuOpen(false)}
            placement="bottom-start"
            offset={6}
            className="w-[244px] rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden"
          >
            <div className="p-2 space-y-1.5">
              <div className="relative">
                <Search className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-2.5 top-1/2 -translate-y-1/2" />
                <input
                  value={enterpriseQuery}
                  onChange={(e) => setEnterpriseQuery(e.target.value)}
                  placeholder="搜索企业..."
                  className="w-full pl-8 pr-2.5 py-1.5 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--border-strong)]"
                />
              </div>

              <div className="max-h-56 overflow-y-auto space-y-0.5">
                <button
                  type="button"
                  onClick={() => {
                    setPentestProjectMenuOpen(false);
                    onSelectPentestAllEnterprises?.();
                  }}
                  className={`w-full flex items-center justify-between px-2.5 py-2 rounded-xl text-[12.5px] text-left transition ${
                    pentestAllEnterprises
                      ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-medium"
                      : "text-[var(--text-secondary)] hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  <span className="flex items-center gap-2 truncate">
                    <Layers className="w-3.5 h-3.5 shrink-0 stroke-[1.75]" />
                    <span>全部企业</span>
                  </span>
                  {pentestAllEnterprises && <Check className="w-3.5 h-3.5 shrink-0" />}
                </button>

                {filteredEnterprises.map((ws) => {
                  const isSel = !pentestAllEnterprises && ws.path === selectedWorkspace;
                  return (
                    <button
                      key={ws.path}
                      type="button"
                      onClick={() => {
                        setPentestProjectMenuOpen(false);
                        onSelectWorkspaceProject(ws.path);
                      }}
                      className={`w-full flex items-center justify-between px-2.5 py-1.5 rounded-xl text-[12px] text-left transition ${
                        isSel
                          ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-medium"
                          : "text-[var(--text-secondary)] hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <span className="truncate">{ws.display_name || ws.slug}</span>
                      {isSel && <Check className="w-3.5 h-3.5 shrink-0" />}
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="border-t border-[var(--border-subtle)] p-1.5">
              <button
                type="button"
                onClick={() => {
                  setPentestProjectMenuOpen(false);
                  if (onManageEnterprises) {
                    onManageEnterprises();
                  } else {
                    onSelectSurface("projects");
                  }
                }}
                className="w-full px-2.5 py-1.5 rounded-lg text-left text-[12px] text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)] transition"
              >
                管理企业
              </button>
            </div>
          </PortalPopover>

          <button
            type="button"
            onClick={() => {
              onSelectPentestExtraView?.(null);
              if (selectedWorkspace) {
                onQuickNewTaskInProject(selectedWorkspace);
              } else {
                onNewStandaloneTask();
              }
            }}
            className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] text-[13px] text-[var(--text-primary)] transition"
          >
            <SquarePen className="w-3.5 h-3.5 text-[var(--text-secondary)] stroke-[1.75]" />
            <span>新建测试任务</span>
          </button>

          {[
            { id: "home" as const, label: "控制台", Icon: BarChart3 },
            { id: "graph" as const, label: "态势图", Icon: Network },
            { id: "assets" as const, label: "资产", Icon: Target },
            { id: "findings" as const, label: "发现", Icon: Flag },
          ].map(({ id, label, Icon }) => {
            const active = surface === "project" && !pentestExtraView && pentestSubView === id;
            return (
              <button
                key={id}
                type="button"
                onClick={() => {
                  onSelectPentestExtraView?.(null);
                  onSelectPentestSubView?.(id);
                  onSelectSurface("project");
                }}
                className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[13px] transition-colors ${
                  active
                    ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-medium"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
                }`}
              >
                <Icon className="w-3.5 h-3.5 stroke-[1.75]" />
                <span>{label}</span>
              </button>
            );
          })}

          <button
            type="button"
            onClick={() => {
              onSelectPentestExtraView?.("tools");
              onSelectSurface("project");
            }}
            className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[13px] transition-colors ${
              surface === "project" && pentestExtraView === "tools"
                ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-medium"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
            }`}
          >
            <Terminal className="w-3.5 h-3.5 stroke-[1.75]" />
            <span>工具执行</span>
          </button>

          <button
            type="button"
            onClick={() => {
              onSelectPentestExtraView?.("traffic");
              onSelectSurface("project");
            }}
            className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[13px] transition-colors ${
              surface === "project" && pentestExtraView === "traffic"
                ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-medium"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
            }`}
          >
            <Radio className="w-3.5 h-3.5 stroke-[1.75]" />
            <span>流量</span>
          </button>

          <button
            type="button"
            onClick={() => {
              onSelectPentestExtraView?.("guard");
              onSelectSurface("project");
            }}
            className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[13px] transition-colors ${
              surface === "project" && pentestExtraView === "guard"
                ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-medium"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
            }`}
          >
            <Shield className="w-3.5 h-3.5 stroke-[1.75]" />
            <span>防护与审批</span>
          </button>

          <button
            ref={moreMenuRef}
            type="button"
            onClick={() => setMoreMenuOpen((v) => !v)}
            className="w-full flex items-center justify-between px-2.5 py-1.5 rounded-lg text-[13px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)] transition-colors"
          >
            <span className="flex items-center gap-2.5">
              <LayoutGrid className="w-3.5 h-3.5 stroke-[1.75]" />
              <span>能力与更多</span>
            </span>
            <ChevronRight className="w-3 h-3 opacity-60" />
          </button>
        </motion.div>
      ) : (
        /* Competition Mode (Default): Exact 7 items — 新任务 / 项目 / 主机 / 智能体 / 武器库 / 知识库 / 更多(定时任务) */
        <motion.div
          key="sidebar-contest-nav"
          initial={{ opacity: 0, y: 4 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: -4 }}
          transition={{ duration: 0.16, ease: [0.22, 1, 0.36, 1] }}
          className="space-y-0.5"
        >
          <button
            type="button"
            onClick={onNewStandaloneTask}
            className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] text-[13px] font-normal text-[var(--text-primary)] transition-colors duration-150"
          >
            <SquarePen className="w-3.5 h-3.5 text-[var(--text-secondary)] stroke-[1.75]" />
            <span>新任务</span>
          </button>

          <button
            type="button"
            onClick={() => onSelectSurface("projects")}
            className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[13px] font-normal transition-colors duration-150 ${
              surface === "projects"
                ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
            }`}
          >
            <Box className="w-3.5 h-3.5 stroke-[1.75]" />
            <span>项目</span>
          </button>

          <button
            type="button"
            onClick={() => onSelectSurface("hosts")}
            className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[13px] font-normal transition-colors duration-150 ${
              surface === "hosts"
                ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
            }`}
          >
            <Server className="w-3.5 h-3.5 stroke-[1.75]" />
            <span>主机</span>
          </button>

          <button
            type="button"
            onClick={() => onSelectSurface("agents")}
            className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[13px] font-normal transition-colors duration-150 ${
              surface === "agents"
                ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
            }`}
          >
            <Bot className="w-3.5 h-3.5 stroke-[1.75]" />
            <span>智能体</span>
          </button>

          <button
            type="button"
            onClick={() => onSelectSurface("arsenal")}
            className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[13px] font-normal transition-colors duration-150 ${
              surface === "arsenal"
                ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
            }`}
          >
            <Wrench className="w-3.5 h-3.5 stroke-[1.75]" />
            <span>武器库</span>
          </button>

          <button
            type="button"
            onClick={() => onSelectSurface("kb")}
            className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[13px] font-normal transition-colors duration-150 ${
              surface === "kb"
                ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
            }`}
          >
            <BookOpen className="w-3.5 h-3.5 stroke-[1.75]" />
            <span>知识库</span>
          </button>

          <button
            ref={moreMenuRef}
            type="button"
            onClick={() => setMoreMenuOpen((v) => !v)}
            className={`w-full flex items-center justify-between px-2.5 py-1.5 rounded-lg text-[13px] font-normal transition-colors duration-150 ${
              surface === "scheduled"
                ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
            }`}
          >
            <span className="flex items-center gap-2.5">
              <LayoutGrid className="w-3.5 h-3.5 stroke-[1.75]" />
              <span>更多</span>
            </span>
            <ChevronRight className="w-3 h-3 opacity-60" />
          </button>
        </motion.div>
      )}
      </AnimatePresence>

      {/* Image 2: Monochrome "更多" Popover (no rainbow icons, overflow-hidden eliminates white edge line) */}
      <PortalPopover
        open={moreMenuOpen}
        anchorRef={moreMenuRef}
        onClose={() => setMoreMenuOpen(false)}
        placement="right-start"
        offset={8}
        className="w-52 rounded-xl bg-[var(--bg-popover)] border border-[var(--border-subtle)] shadow-2xl p-1.5 space-y-0.5 text-[12.5px] overflow-hidden"
      >
        <button
          type="button"
          onClick={() => {
            setMoreMenuOpen(false);
            onSelectSurface("scheduled");
          }}
          className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
        >
          <Clock className="w-3.5 h-3.5 text-[var(--text-secondary)] stroke-[1.75]" />
          <span>定时任务 (Scheduled)</span>
        </button>
        <button
          type="button"
          onClick={() => {
            setMoreMenuOpen(false);
            onOpenTeamModal();
          }}
          className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
        >
          <Users className="w-3.5 h-3.5 text-[var(--text-secondary)] stroke-[1.75]" />
          <span>局域网红队房间</span>
        </button>
        {topAppMode === "pentest" && (
          <>
            <div className="my-1 border-t border-[var(--border-subtle)]" />
            <button
              type="button"
              onClick={() => {
                setMoreMenuOpen(false);
                onSelectSurface("hosts");
              }}
              className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
            >
              <Server className="w-3.5 h-3.5" />
              <span>主机</span>
            </button>
            <button
              type="button"
              onClick={() => {
                setMoreMenuOpen(false);
                onSelectSurface("agents");
              }}
              className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
            >
              <Bot className="w-3.5 h-3.5" />
              <span>智能体</span>
            </button>
            <button
              type="button"
              onClick={() => {
                setMoreMenuOpen(false);
                onSelectSurface("arsenal");
              }}
              className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
            >
              <Wrench className="w-3.5 h-3.5" />
              <span>武器库</span>
            </button>
            <button
              type="button"
              onClick={() => {
                setMoreMenuOpen(false);
                onSelectSurface("kb");
              }}
              className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
            >
              <BookOpen className="w-3.5 h-3.5" />
              <span>知识库</span>
            </button>
          </>
        )}
      </PortalPopover>

      {/* Projects & Tasks Tree (OR Host Pool Sidebar when in 主机 surface — Figure 11 & 12) */}
      <div className="flex-1 overflow-y-auto space-y-3 pt-1 pr-0.5">
        {surface === "hosts" && hostPoolSidebarNode ? (
          <div className="space-y-2.5">
            <button
              type="button"
              onClick={() => (onExitHostsMode ? onExitHostsMode() : onSelectSurface("welcome"))}
              className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]/60 transition"
            >
              <ArrowLeft className="w-3.5 h-3.5" />
              <span>返回</span>
            </button>
            {hostPoolSidebarNode}
          </div>
        ) : spaceMode === "team" ? (
          /* Strict Cobalt Strike Team Space Isolation: ZERO personal tasks or personal projects shown */
          <div className="space-y-4 px-1">
            {!teamStatus.active ? (
              <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2.5 text-center">
                <div className="text-xs font-semibold text-[var(--text-primary)]">
                  尚未连接局域网红队房间
                </div>
                <p className="text-[11px] text-[var(--text-muted)]">
                  切入团队空间后个人任务与个人项目完全隔离隐藏
                </p>
                <button
                  type="button"
                  onClick={() => (onOpenTeamCreateJoin || onOpenTeamModal)()}
                  className="w-full py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium"
                >
                  创建 / 加入局域网团队
                </button>
              </div>
            ) : (
              <>
                {/* 1. Team Shared Projects */}
                <div className="space-y-1.5">
                  <div className="flex items-center justify-between px-1.5">
                    <span className="text-[11px] font-semibold text-[var(--text-muted)] uppercase tracking-wider">
                      团队共享项目 ({(teamStatus.shared_projects ?? []).filter((p) => !p.hidden).length})
                    </span>
                    <button
                      type="button"
                      onClick={() => (onOpenTeamManage || onOpenTeamModal)()}
                      className="text-[10.5px] text-emerald-400 hover:underline"
                    >
                      管理
                    </button>
                  </div>
                  {(teamStatus.shared_projects ?? []).filter((p) => !p.hidden).length === 0 ? (
                    <div className="px-2.5 py-2 rounded-xl bg-[var(--bg-card)]/60 border border-dashed border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)]">
                      暂无共享项目，点击右上「管理」发布或新建
                    </div>
                  ) : (
                    (teamStatus.shared_projects ?? [])
                      .filter((p) => !p.hidden)
                      .map((proj) => (
                        <button
                          key={proj.slug}
                          type="button"
                          onClick={() => onSelectTeamProject?.(proj)}
                          className={`w-full flex items-center justify-between gap-2 px-2.5 py-2 rounded-xl text-left text-xs transition ${
                            selectedWorkspace === proj.path
                              ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-semibold"
                              : "text-[var(--text-secondary)] hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)]"
                          }`}
                        >
                          <span className="flex items-center gap-2 min-w-0">
                            <Folder className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                            <span className="truncate">{proj.display_name}</span>
                          </span>
                          <span className="px-1.5 py-0.5 rounded-full bg-emerald-500/15 text-[9px] font-mono uppercase text-emerald-300 shrink-0">
                            {proj.project_mode}
                          </span>
                        </button>
                      ))
                  )}
                </div>

                {/* 2. Online Red Team Operators & Claim Locks */}
                <div className="space-y-1.5">
                  <div className="px-1.5 text-[11px] font-semibold text-[var(--text-muted)] uppercase tracking-wider">
                    在线红队成员 ({teamStatus.members.length}) · 锁 ({teamStatus.claims.length})
                  </div>
                  <div className="space-y-1">
                    {teamStatus.members.map((m) => {
                      const locks = teamStatus.claims.filter((c) => c.member_name === m.name).length;
                      return (
                        <div
                          key={m.member_id}
                          className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-xl bg-[var(--bg-card)]/60 text-[11.5px]"
                        >
                          <span className="flex items-center gap-2 min-w-0">
                            <span className="w-2 h-2 rounded-full bg-emerald-400 shrink-0" />
                            <span className="truncate text-[var(--text-primary)] font-medium">
                              {m.name}
                            </span>
                            <span className="text-[9.5px] font-mono uppercase text-[var(--text-muted)]">
                              {m.role}
                            </span>
                          </span>
                          {locks > 0 && (
                            <span className="inline-flex items-center gap-0.5 text-[10px] font-mono text-amber-300 shrink-0">
                              <Lock className="w-2.5 h-2.5" />
                              {locks}
                            </span>
                          )}
                        </div>
                      );
                    })}
                  </div>
                </div>

                {/* 3. Global Red Team Event Log */}
                <div className="space-y-1.5">
                  <div className="px-1.5 text-[11px] font-semibold text-[var(--text-muted)] uppercase tracking-wider">
                    红队 Event Log
                  </div>
                  <div className="p-2.5 rounded-xl bg-[var(--bg-card)]/70 border border-[var(--border-subtle)] space-y-1.5 max-h-48 overflow-y-auto font-mono text-[10px]">
                    {(teamStatus.event_log ?? []).length === 0 ? (
                      <div className="text-[var(--text-muted)]">等待局域网团队事件...</div>
                    ) : (
                      (teamStatus.event_log ?? [])
                        .slice(-12)
                        .reverse()
                        .map((ev) => (
                          <div key={ev.seq} className="leading-snug text-[var(--text-secondary)]">
                            <span className="text-emerald-400">[{ev.actor}]</span> {ev.message}
                          </div>
                        ))
                    )}
                  </div>
                </div>
              </>
            )}
          </div>
        ) : (() => {
          const drilledWs = drilledProjectPath
            ? projectWorkspaces.find((w) => w.path === drilledProjectPath) ?? null
            : null;
          if (drilledWs) {
            const label = drilledWs.display_name || drilledWs.slug;
            const isCtfProject = drilledWs.project_mode === "ctf";
            const isTestProject =
              drilledWs.project_mode === "src" ||
              drilledWs.project_mode === "pentest" ||
              isCtfProject;
            const archivedCount = runs.filter((r) => archivedRunIds?.has(r.id)).length;
            const activeProjectRuns = isTestProject
              ? runs.filter((r) => !archivedRunIds?.has(r.id))
              : runs;
            return (
              <div className="space-y-3">
                {/* Back to root Projects + Standalone Tasks */}
                <button
                  type="button"
                  onClick={onExitProjectDrilldown}
                  className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]/60 transition"
                >
                  <ArrowLeft className="w-3.5 h-3.5" />
                  <span>返回</span>
                </button>

                {/* Active Project Card:
                    - Opens Project Settings when ALREADY on Project Home (surface === "project" && pentestSubView === "home").
                    - Otherwise navigates cleanly back to Project Home (with Image 1 Console)! */}
                <button
                  type="button"
                  onClick={() => {
                    if (surface === "project" && pentestSubView === "home") {
                      onOpenProjectSettings(drilledWs.path);
                    } else {
                      onSelectPentestSubView?.("home");
                      onSelectWorkspaceProject(drilledWs.path);
                    }
                  }}
                  title={
                    surface === "project" && pentestSubView === "home"
                      ? "点击打开项目设置"
                      : "点击返回项目首页"
                  }
                  className="w-full text-left px-3 py-2.5 rounded-2xl bg-[var(--bg-card)]/80 hover:bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] transition space-y-1 group"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="flex items-center gap-2 min-w-0">
                      <Folder className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                      <span className="text-xs font-semibold text-[var(--text-primary)] truncate">
                        {label}
                      </span>
                    </span>
                    {surface === "project" && pentestSubView === "home" && (
                      <Settings className="w-3.5 h-3.5 text-[var(--text-muted)] group-hover:text-[var(--text-primary)] shrink-0 transition" />
                    )}
                  </div>
                  <div className="flex items-center justify-between text-[10px] text-[var(--text-muted)] pl-5">
                    <span>
                      {activeProjectRuns.length} 个任务
                      {archivedCount > 0 ? ` · ${archivedCount} 已归档` : ""}
                    </span>
                    <span className="font-mono truncate max-w-[100px]">
                      {drilledWs.default_host || "local"}
                    </span>
                  </div>
                </button>

                {/* Removed legacy 「竞赛项目」 workbench subgroup per v0.9.1 M5 §6.2; Pentest sub-views live cleanly under TopBar 渗透 mode */}

                {/* Project Tasks Only */}
                <div>
                  <div className="flex items-center justify-between px-2 py-1 text-[11px] font-medium text-[var(--text-muted)]">
                    <button
                      type="button"
                      onClick={() => setTasksOpen((v) => !v)}
                      className="flex items-center gap-1 hover:text-[var(--text-primary)] transition"
                    >
                      {tasksOpen ? (
                        <ChevronDown className="w-3 h-3" />
                      ) : (
                        <ChevronRight className="w-3 h-3" />
                      )}
                      <span>项目任务</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => onQuickNewTaskInProject(drilledWs.path)}
                      className="p-1 rounded-full hover:bg-[var(--bg-card)] hover:text-[var(--text-primary)] transition"
                      title="在此项目新建任务"
                    >
                      <SquarePen className="w-3.5 h-3.5" />
                    </button>
                  </div>

                  {tasksOpen && (
                    <div className="space-y-0.5 mt-0.5">
                      {activeProjectRuns.length === 0 ? (
                        <div className="px-3 py-2 text-[11px] text-[var(--text-muted)]">
                          {archivedCount > 0
                            ? `全部 ${archivedCount} 个任务已归档`
                            : "当前项目暂无任务"}
                        </div>
                      ) : (
                        <>
                        {(showAllProjectRuns
                          ? activeProjectRuns
                          : activeProjectRuns.slice(0, MAX_VISIBLE_TASKS)
                        ).map((run) => {
                          const active = run.id === selectedRunId && surface === "task";
                          const isLive =
                            Boolean(runningRunIds?.has(run.id)) ||
                            run.status === "running";
                          const statusDot = isLive
                            ? "bg-amber-400 animate-pulse"
                            : run.status === "completed"
                              ? "bg-emerald-400"
                              : "bg-zinc-500";
                          const displayTitle =
                            (run.title && run.title.trim()) || run.goal || run.target;
                          const isDropTarget =
                            dragOverRunId === run.id && draggedRunId !== run.id;
                          return (
                            <div
                              key={run.id}
                              draggable
                              onDragStart={(e) => {
                                setDraggedRunId(run.id);
                                e.dataTransfer.effectAllowed = "move";
                                e.dataTransfer.setData("text/plain", run.id);
                              }}
                              onDragOver={(e) => {
                                if (!draggedRunId || draggedRunId === run.id) return;
                                e.preventDefault();
                                setDragOverRunId(run.id);
                              }}
                              onDragLeave={() => {
                                if (dragOverRunId === run.id) setDragOverRunId(null);
                              }}
                              onDrop={(e) => {
                                e.preventDefault();
                                const src = draggedRunId;
                                setDraggedRunId(null);
                                setDragOverRunId(null);
                                if (!src || src === run.id) return;
                                const list = runs.map((r) => r.id);
                                const fromIdx = list.indexOf(src);
                                const toIdx = list.indexOf(run.id);
                                if (fromIdx < 0 || toIdx < 0) return;
                                list.splice(fromIdx, 1);
                                list.splice(toIdx, 0, src);
                                void onReorderRuns(list);
                              }}
                              onDragEnd={() => {
                                setDraggedRunId(null);
                                setDragOverRunId(null);
                              }}
                              className={`group relative flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl text-xs transition-colors duration-150 cursor-grab active:cursor-grabbing ${
                                isDropTarget
                                  ? "ring-1 ring-[var(--border-strong)] bg-[var(--bg-pill-selected)]"
                                  : ""
                              } ${
                                active
                                  ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-medium"
                                  : "text-[var(--text-secondary)] hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)]"
                              }`}
                            >
                              <button
                                type="button"
                                onClick={() => onSelectRun(run.id)}
                                className="flex-1 min-w-0 flex items-center gap-2 text-left"
                              >
                                <span
                                  className={`w-1.5 h-1.5 rounded-full shrink-0 ${statusDot}`}
                                />
                                {run.pinned && (
                                  <Pin className="w-3 h-3 text-amber-400 shrink-0" />
                                )}
                                <span
                                  className={`block min-w-0 flex-1 whitespace-nowrap overflow-hidden ${
                                    Array.from(displayTitle).reduce(
                                      (acc, ch) => acc + (ch.charCodeAt(0) > 127 ? 1 : 0.56),
                                      0,
                                    ) > 11
                                      ? "fade-text-right"
                                      : ""
                                  }`}
                                >
                                  {displayTitle}
                                </span>
                              </button>

                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  runMenuAnchorRef.current = e.currentTarget;
                                  setMenuRun((prev) =>
                                    prev?.run.id === run.id
                                      ? null
                                      : { run, isStandalone: false },
                                  );
                                }}
                                title="任务操作"
                                className="opacity-0 group-hover:opacity-100 p-1 rounded-full hover:bg-[var(--bg-popover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition-opacity shrink-0"
                              >
                                <MoreHorizontal className="w-3.5 h-3.5" />
                              </button>
                            </div>
                          );
                        })}
                        {activeProjectRuns.length > MAX_VISIBLE_TASKS && (
                          <button
                            type="button"
                            onClick={() => setShowAllProjectRuns((v) => !v)}
                            className="w-full mt-1 px-3 py-1.5 rounded-xl bg-[var(--bg-card)]/70 hover:bg-[var(--bg-card)] text-left text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                          >
                            {showAllProjectRuns
                              ? "收起任务列表"
                              : `再显示 ${activeProjectRuns.length - MAX_VISIBLE_TASKS} 项`}
                          </button>
                        )}
                        </>
                      )}
                    </div>
                  )}
                </div>
              </div>
            );
          }

          /* Root Mode (Image 2): 项目 + 独立任务 */
          return (
            <>
              <div>
                <div className="flex items-center justify-between px-2 py-1 text-[11px] font-medium text-[var(--text-muted)]">
                  <button
                    type="button"
                    onClick={() => setProjectsOpen((v) => !v)}
                    className="flex items-center gap-1 hover:text-[var(--text-primary)] transition"
                  >
                    {projectsOpen ? (
                      <ChevronDown className="w-3 h-3" />
                    ) : (
                      <ChevronRight className="w-3 h-3" />
                    )}
                    <span>项目</span>
                  </button>
                  <button
                    type="button"
                    onClick={onOpenCreateProjectModal}
                    className="p-1 rounded-full hover:bg-[var(--bg-card)] hover:text-[var(--text-primary)]"
                    title="新建项目"
                  >
                    <FolderPlus className="w-3.5 h-3.5" />
                  </button>
                </div>

                {projectsOpen && (
                  <div className="space-y-1 mt-1">
                    {projectWorkspaces.map((ws) => {
                      const active = ws.path === selectedWorkspace;
                      const label = ws.display_name || ws.slug;
                      const isExpanded = Boolean(expandedProjectPaths[ws.path]);
                      const childRuns = ws.path === selectedWorkspace ? runs : (projectRunsCache[ws.path] ?? []);
                      const isDropTarget =
                        dragOverWsPath === ws.path && draggedWsPath !== ws.path;
                      return (
                        <div key={ws.path} className="space-y-0.5">
                          {/* Image 1: Rounded project header capsule */}
                          <div
                            draggable
                            onDragStart={(e) => {
                              setDraggedWsPath(ws.path);
                              e.dataTransfer.effectAllowed = "move";
                              e.dataTransfer.setData("text/plain", ws.path);
                            }}
                            onDragOver={(e) => {
                              if (!draggedWsPath || draggedWsPath === ws.path) return;
                              e.preventDefault();
                              setDragOverWsPath(ws.path);
                            }}
                            onDragLeave={() => {
                              if (dragOverWsPath === ws.path) setDragOverWsPath(null);
                            }}
                            onDrop={(e) => {
                              e.preventDefault();
                              const src = draggedWsPath;
                              setDraggedWsPath(null);
                              setDragOverWsPath(null);
                              if (!src || src === ws.path) return;
                              const list = projectWorkspaces.map((w) => w.path);
                              const fromIdx = list.indexOf(src);
                              const toIdx = list.indexOf(ws.path);
                              if (fromIdx < 0 || toIdx < 0) return;
                              list.splice(fromIdx, 1);
                              list.splice(toIdx, 0, src);
                              void onReorderWorkspaces(list);
                            }}
                            onDragEnd={() => {
                              setDraggedWsPath(null);
                              setDragOverWsPath(null);
                            }}
                            className={`group relative flex items-center justify-between px-2.5 py-1.5 rounded-xl text-[13px] transition-colors duration-150 cursor-grab active:cursor-grabbing ${
                              isDropTarget
                                ? "ring-1 ring-[var(--border-strong)] bg-[var(--bg-pill-selected)]"
                                : ""
                            } ${
                              active || isExpanded
                                ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                                : "text-[var(--text-secondary)] hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)]"
                            }`}
                          >
                            <button
                              type="button"
                              onClick={() => {
                                toggleProjectTreeExpand(ws.path);
                                onSelectWorkspaceProject(ws.path);
                              }}
                              className="flex-1 min-w-0 flex items-center gap-2 text-left"
                            >
                              <Box className="w-3.5 h-3.5 shrink-0 text-[var(--text-secondary)] stroke-[1.75]" />
                              <span
                                className={`block min-w-0 flex-1 whitespace-nowrap overflow-hidden font-normal ${
                                  Array.from(label).reduce(
                                    (acc, ch) => acc + (ch.charCodeAt(0) > 127 ? 1 : 0.56),
                                    0,
                                  ) > 14
                                    ? "fade-text-right"
                                    : ""
                                }`}
                              >
                                {label}
                              </span>
                            </button>

                            <div className="flex items-center gap-0.5 shrink-0">
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  menuAnchorRef.current = e.currentTarget;
                                  setMenuWs((prev) =>
                                    prev?.path === ws.path ? null : ws,
                                  );
                                }}
                                title="项目操作"
                                className="opacity-60 group-hover:opacity-100 p-1 rounded-lg hover:bg-[var(--bg-popover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition-opacity"
                              >
                                <MoreHorizontal className="w-3.5 h-3.5" />
                              </button>
                            </div>
                          </div>

                          {/* Image 1: Subtle 1px left vertical guide + nested child sessions */}
                          <AnimatePresence initial={false}>
                            {isExpanded && childRuns.length > 0 && (
                              <motion.div
                                initial={{ height: 0, opacity: 0 }}
                                animate={{ height: "auto", opacity: 1 }}
                                exit={{ height: 0, opacity: 0 }}
                                transition={{ duration: 0.16, ease: [0.22, 1, 0.36, 1] }}
                                className="overflow-hidden"
                              >
                                <div className="ml-4 pl-3 border-l border-[var(--border-subtle)] space-y-0.5 py-1">
                                  {childRuns.slice(0, 8).map((cRun) => {
                                    const runActive =
                                      cRun.id === selectedRunId &&
                                      ws.path === selectedWorkspace &&
                                      surface === "task";
                                    const rTitle =
                                      (cRun.title && cRun.title.trim()) ||
                                      cRun.goal ||
                                      cRun.target ||
                                      cRun.id.slice(0, 14);
                                    return (
                                      <button
                                        key={cRun.id}
                                        type="button"
                                        onClick={() => {
                                          if (ws.path !== selectedWorkspace && onSelectStandaloneRun) {
                                            onSelectStandaloneRun(ws.path, cRun.id, rTitle.slice(0, 18));
                                          } else {
                                            onSelectRun(cRun.id);
                                          }
                                        }}
                                        className={`w-full px-2 py-1.5 rounded-lg text-left text-[12.5px] truncate transition-colors ${
                                          runActive
                                            ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-medium"
                                            : "text-[var(--text-secondary)] hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)]"
                                        }`}
                                      >
                                        {rTitle}
                                      </button>
                                    );
                                  })}
                                </div>
                              </motion.div>
                            )}
                          </AnimatePresence>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>

              {/* Standalone Tasks in default workspace */}
              <div>
                <button
                  type="button"
                  onClick={() => setStandaloneOpen((v) => !v)}
                  className="w-full flex items-center gap-1 px-2 py-1 text-[11px] font-medium text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                >
                  {standaloneOpen ? (
                    <ChevronDown className="w-3 h-3" />
                  ) : (
                    <ChevronRight className="w-3 h-3" />
                  )}
                  <span>独立任务</span>
                </button>

                {standaloneOpen && (
                  <div className="space-y-0.5 mt-0.5">
                    {standaloneRuns.length === 0 ? (
                      <div className="px-3 py-2 text-[11px] text-[var(--text-muted)]">
                        暂无独立任务
                      </div>
                    ) : (
                      <>
                      {(showAllStandaloneRuns
                        ? standaloneRuns
                        : standaloneRuns.slice(0, MAX_VISIBLE_TASKS)
                      ).map((item) => {
                        const sRun = item.run;
                        const active =
                          sRun.id === selectedRunId && surface === "task";
                        const isLive =
                          Boolean(runningRunIds?.has(sRun.id)) ||
                          sRun.status === "running";
                        const statusDot = isLive
                          ? "bg-amber-400 animate-pulse"
                          : sRun.status === "completed"
                            ? "bg-emerald-400"
                            : "bg-zinc-500";
                        const displayTitle =
                          (sRun.title && sRun.title.trim()) ||
                          sRun.goal ||
                          sRun.target ||
                          sRun.id.slice(0, 14);
                        return (
                          <div
                            key={sRun.id}
                            className={`group relative flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl text-xs transition-colors duration-150 ${
                              active
                                ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-medium"
                                : "text-[var(--text-secondary)] hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)]"
                            }`}
                          >
                            <button
                              type="button"
                              onClick={() =>
                                onSelectStandaloneRun?.(
                                  item.workspace_path,
                                  sRun.id,
                                  displayTitle.slice(0, 18),
                                )
                              }
                              className="flex-1 min-w-0 flex items-center gap-2 text-left"
                            >
                              <span
                                className={`w-1.5 h-1.5 rounded-full shrink-0 ${statusDot}`}
                              />
                              {sRun.pinned && (
                                <Pin className="w-3 h-3 text-amber-400 shrink-0" />
                              )}
                              <span
                                className={`block min-w-0 flex-1 whitespace-nowrap overflow-hidden ${
                                  Array.from(displayTitle).reduce(
                                    (acc, ch) => acc + (ch.charCodeAt(0) > 127 ? 1 : 0.56),
                                    0,
                                  ) > 11
                                    ? "fade-text-right"
                                    : ""
                                }`}
                              >
                                {displayTitle}
                              </span>
                            </button>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                runMenuAnchorRef.current = e.currentTarget;
                                setMenuRun((prev) =>
                                  prev?.run.id === sRun.id
                                    ? null
                                    : {
                                        run: sRun,
                                        workspacePath: item.workspace_path,
                                        isStandalone: true,
                                      },
                                );
                              }}
                              title="任务操作"
                              className="opacity-0 group-hover:opacity-100 p-1 rounded-full hover:bg-[var(--bg-popover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition-opacity shrink-0"
                            >
                              <MoreHorizontal className="w-3.5 h-3.5" />
                            </button>
                          </div>
                        );
                      })}
                      {standaloneRuns.length > MAX_VISIBLE_TASKS && (
                        <button
                          type="button"
                          onClick={() => setShowAllStandaloneRuns((v) => !v)}
                          className="w-full mt-1 px-3 py-1.5 rounded-xl bg-[var(--bg-card)]/70 hover:bg-[var(--bg-card)] text-left text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                        >
                          {showAllStandaloneRuns
                            ? "收起独立任务"
                            : `再显示 ${standaloneRuns.length - MAX_VISIBLE_TASKS} 项`}
                        </button>
                      )}
                      </>
                    )}
                  </div>
                )}
              </div>
            </>
          );
        })()}

        {/* Shared Project & Task Popovers / Modals */}
        <PortalPopover
          open={Boolean(menuWs)}
          anchorRef={menuAnchorRef}
          onClose={() => setMenuWs(null)}
          placement="right-start"
          offset={6}
          className="w-44 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-1.5 space-y-0.5 text-xs"
        >
          {menuWs && (
            <>
              <button
                type="button"
                onClick={() => {
                  const targetPath = menuWs.path;
                  setMenuWs(null);
                  onQuickNewTaskInProject(targetPath);
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-primary)]"
              >
                <SquarePen className="w-3.5 h-3.5 text-emerald-400" />
                <span>新任务</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  const targetPath = menuWs.path;
                  setMenuWs(null);
                  onOpenProjectSettings(targetPath);
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-primary)]"
              >
                <SlidersHorizontal className="w-3.5 h-3.5 text-sky-400" />
                <span>项目设置</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  setRenameDraft(menuWs.display_name || menuWs.slug);
                  setRenamingWs(menuWs);
                  setMenuWs(null);
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-primary)]"
              >
                <Pencil className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                <span>重命名</span>
              </button>
              <div className="my-1 border-t border-[var(--border-subtle)]" />
              <button
                type="button"
                onClick={() => {
                  setDeleteFilesToo(false);
                  setDeletingWs(menuWs);
                  setMenuWs(null);
                }}
                className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full hover:bg-rose-500/15 text-rose-300"
              >
                <Trash2 className="w-3.5 h-3.5" />
                <span>删除</span>
              </button>
            </>
          )}
        </PortalPopover>

        {renamingWs && (
          <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 px-4">
            <div className="w-full max-w-sm rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-4 space-y-3 shadow-2xl animate-popover-in">
              <div className="text-xs font-semibold text-[var(--text-primary)]">
                重命名项目
              </div>
              <input
                autoFocus
                value={renameDraft}
                onChange={(e) => setRenameDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && renameDraft.trim()) {
                    void onRenameWorkspace(renamingWs.path, renameDraft.trim());
                    setRenamingWs(null);
                  }
                }}
                className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
              />
              <div className="flex justify-end gap-2">
                <button
                  type="button"
                  onClick={() => setRenamingWs(null)}
                  className="px-3.5 py-1 rounded-full bg-[var(--bg-card)] text-xs text-[var(--text-secondary)]"
                >
                  取消
                </button>
                <button
                  type="button"
                  onClick={() => {
                    if (!renameDraft.trim()) return;
                    void onRenameWorkspace(renamingWs.path, renameDraft.trim());
                    setRenamingWs(null);
                  }}
                  className="px-3.5 py-1 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium"
                >
                  保存
                </button>
              </div>
            </div>
          </div>
        )}

        {deletingWs && (
          <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 px-4">
            <div className="w-full max-w-sm rounded-2xl bg-[var(--bg-popover)] border border-rose-500/35 p-4 space-y-3 shadow-2xl animate-popover-in">
              <div className="text-xs font-semibold text-rose-200">
                确认删除项目「{deletingWs.display_name || deletingWs.slug}」？
              </div>
              <label className="flex items-center gap-2 text-[11px] text-[var(--text-secondary)] cursor-pointer">
                <input
                  type="checkbox"
                  checked={deleteFilesToo}
                  onChange={(e) => setDeleteFilesToo(e.target.checked)}
                  className="rounded"
                />
                <span>同时清理磁盘隔离工作区目录（{deletingWs.slug}）</span>
              </label>
              <div className="flex justify-end gap-2 pt-1">
                <button
                  type="button"
                  onClick={() => setDeletingWs(null)}
                  className="px-3.5 py-1 rounded-full bg-[var(--bg-card)] text-xs text-[var(--text-secondary)]"
                >
                  取消
                </button>
                <button
                  type="button"
                  onClick={() => {
                    const p = deletingWs.path;
                    setDeletingWs(null);
                    void onDeleteWorkspace(p, deleteFilesToo);
                  }}
                  className="px-3.5 py-1 rounded-full bg-rose-500/80 text-white text-xs font-medium"
                >
                  确认删除
                </button>
              </div>
            </div>
          </div>
        )}

        {/* Task Context Menu (Pin, Rename, Delete) */}
        <PortalPopover
          open={Boolean(menuRun)}
          anchorRef={runMenuAnchorRef}
          onClose={() => setMenuRun(null)}
          placement="right-start"
          offset={6}
          className="w-40 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-1.5 space-y-0.5 text-xs"
        >
          {menuRun && (
            <>
              <button
                type="button"
                  onClick={() => {
                    const target = menuRun;
                    setMenuRun(null);
                    if (target.isStandalone && target.workspacePath && onTogglePinStandaloneRun) {
                      void onTogglePinStandaloneRun(
                        target.workspacePath,
                        target.run.id,
                        !target.run.pinned,
                      );
                    } else {
                      void onTogglePinRun(target.run.id, !target.run.pinned);
                    }
                  }}
                  className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-primary)]"
                >
                  {menuRun.run.pinned ? (
                    <>
                      <PinOff className="w-3.5 h-3.5 text-amber-400" />
                      <span>取消置顶</span>
                    </>
                  ) : (
                    <>
                      <Pin className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                      <span>置顶</span>
                    </>
                  )}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setRunRenameDraft(
                      (menuRun.run.title && menuRun.run.title.trim()) ||
                        menuRun.run.goal ||
                        menuRun.run.target,
                    );
                    setRenamingRun(menuRun);
                    setMenuRun(null);
                  }}
                  className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-primary)]"
                >
                  <Pencil className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                  <span>重命名</span>
                </button>
                {!menuRun.isStandalone && onToggleArchiveRun && (
                  <button
                    type="button"
                    onClick={() => {
                      const rid = menuRun.run.id;
                      const isArch = Boolean(archivedRunIds?.has(rid));
                      setMenuRun(null);
                      void onToggleArchiveRun(rid, !isArch);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-primary)]"
                  >
                    <Archive className="w-3.5 h-3.5 text-amber-400" />
                    <span>{archivedRunIds?.has(menuRun.run.id) ? "取消归档" : "归档"}</span>
                  </button>
                )}
                <div className="my-1 border-t border-[var(--border-subtle)]" />
                <button
                  type="button"
                  onClick={() => {
                    setDeletingRun(menuRun);
                    setMenuRun(null);
                  }}
                  className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full hover:bg-rose-500/15 text-rose-400"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>删除</span>
                </button>
              </>
            )}
          </PortalPopover>

          {renamingRun && (
            <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 px-4">
              <div className="w-full max-w-sm rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-4 space-y-3 shadow-2xl animate-popover-in">
                <div className="text-xs font-semibold text-[var(--text-primary)]">
                  重命名任务
                </div>
                <input
                  autoFocus
                  value={runRenameDraft}
                  onChange={(e) => setRunRenameDraft(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && runRenameDraft.trim()) {
                      const target = renamingRun;
                      const nextTitle = runRenameDraft.trim();
                      setRenamingRun(null);
                      if (target.isStandalone && target.workspacePath && onRenameStandaloneRun) {
                        void onRenameStandaloneRun(target.workspacePath, target.run.id, nextTitle);
                      } else {
                        void onRenameRun(target.run.id, nextTitle);
                      }
                    }
                  }}
                  className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
                />
                <div className="flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => setRenamingRun(null)}
                    className="px-3.5 py-1 rounded-full bg-[var(--bg-card)] text-xs text-[var(--text-secondary)]"
                  >
                    取消
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      if (!runRenameDraft.trim()) return;
                      const target = renamingRun;
                      const nextTitle = runRenameDraft.trim();
                      setRenamingRun(null);
                      if (target.isStandalone && target.workspacePath && onRenameStandaloneRun) {
                        void onRenameStandaloneRun(target.workspacePath, target.run.id, nextTitle);
                      } else {
                        void onRenameRun(target.run.id, nextTitle);
                      }
                    }}
                    className="px-3.5 py-1 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium"
                  >
                    保存
                  </button>
                </div>
              </div>
            </div>
          )}

          {deletingRun && (
            <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 px-4">
              <div className="w-full max-w-sm rounded-2xl bg-[var(--bg-popover)] border border-rose-500/35 p-4 space-y-3 shadow-2xl animate-popover-in">
                <div className="text-xs font-semibold text-rose-200">
                  确认删除任务「
                  {(deletingRun.run.title && deletingRun.run.title.trim()) ||
                    deletingRun.run.goal ||
                    deletingRun.run.target}
                  」？
                </div>
                <p className="text-[11px] text-[var(--text-muted)]">
                  {deletingRun.isStandalone
                    ? "将从图谱中移除该独立任务记录，并同步删除其托管的本地独立任务目录："
                    : "将从当前工作区研究图中移除该任务记录与运行产物（保留您的本地项目根目录不受影响）。"}
                </p>
                {deletingRun.isStandalone && deletingRun.workspacePath && (
                  <div className="px-2.5 py-1.5 rounded-lg bg-rose-500/10 border border-rose-500/25 font-mono text-[10.5px] text-rose-200 break-all">
                    {deletingRun.workspacePath}
                  </div>
                )}
                <div className="flex justify-end gap-2 pt-1">
                  <button
                    type="button"
                    onClick={() => setDeletingRun(null)}
                    className="px-3.5 py-1 rounded-full bg-[var(--bg-card)] text-xs text-[var(--text-secondary)]"
                  >
                    取消
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      const target = deletingRun;
                      setDeletingRun(null);
                      if (target.isStandalone && target.workspacePath && onDeleteStandaloneRun) {
                        void onDeleteStandaloneRun(target.workspacePath, target.run.id);
                      } else {
                        void onDeleteRun(target.run.id);
                      }
                    }}
                    className="px-3.5 py-1 rounded-full bg-rose-500/80 text-white text-xs font-medium"
                  >
                    确认删除
                  </button>
                </div>
              </div>
            </div>
          )}
      </div>

      {/* Bottom Fixed Fused User Capsule + Upward Menu (M5 §6.4 — opens Centered Floating SettingsModal) */}
      <div
        ref={spaceMenuRef}
        className="pt-2 border-t border-[var(--border-subtle)] relative"
      >
        <button
          type="button"
          onClick={() => setSpaceMenuOpen((v) => !v)}
          className="w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-xl hover:bg-[var(--bg-card)] transition"
        >
          <span className="flex items-center gap-2 min-w-0">
            <span className="relative w-6 h-6 rounded-full border border-[var(--border-strong)] overflow-hidden flex items-center justify-center shrink-0 text-[var(--text-primary)]">
              {spaceMode === "team" ? (
                <Users className="w-3.5 h-3.5 text-emerald-400" />
              ) : userProfile?.avatar_data_url ? (
                <img
                  src={userProfile.avatar_data_url}
                  alt={userProfile.nickname}
                  className="w-full h-full object-cover"
                />
              ) : (
                <User className="w-3.5 h-3.5" />
              )}
              <span
                className={`absolute bottom-0 right-0 w-1.5 h-1.5 rounded-full ${
                  gatewayStatus.running ? "bg-emerald-400" : "bg-zinc-500"
                }`}
              />
            </span>
            <span className="text-[12.5px] font-medium text-[var(--text-primary)] truncate">
              {spaceMode === "team"
                ? teamStatus.team_name || teamStatus.project_slug || "局域网红队"
                : userProfile?.nickname || spaceTitle}
            </span>
            <span className="px-1.5 py-0.5 rounded-md bg-[var(--bg-card)] text-[10px] font-mono text-[var(--text-muted)] shrink-0">
              {spaceMode === "team" ? "Team" : spaceBadge}
            </span>
          </span>
          <ChevronsUpDown className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
        </button>

        <PortalPopover
          open={spaceMenuOpen}
          anchorRef={spaceMenuRef}
          onClose={() => setSpaceMenuOpen(false)}
          placement="top-start"
          offset={8}
          className="w-64 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-2 space-y-1 text-[12px]"
        >
          <div className="px-2.5 py-1.5 flex items-center justify-between border-b border-[var(--border-subtle)] mb-1">
            <div className="min-w-0">
              <div className="font-medium text-[var(--text-primary)] truncate">
                {userProfile?.nickname || "Operator"}
              </div>
              <div className="text-[10.5px] font-mono text-[var(--text-muted)]">
                网关 {gatewayStatus.listen} · {gatewayStatus.running ? "在线" : "离线"}
              </div>
            </div>
            <button
              type="button"
              onClick={() => {
                onSwitchSpaceMode(spaceMode === "personal" ? "team" : "personal");
                setSpaceMenuOpen(false);
              }}
              className="px-2 py-0.5 rounded-md bg-[var(--bg-card)] text-[10.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            >
              切{spaceMode === "personal" ? "红队" : "个人"}
            </button>
          </div>

          <button
            type="button"
            onClick={() => {
              setSpaceMenuOpen(false);
              if (onOpenSettingsModal) {
                onOpenSettingsModal("general_concurrency");
              } else {
                onSelectSurface("settings");
              }
            }}
            className="w-full flex items-center justify-between px-2.5 py-1.5 rounded-lg text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          >
            <span className="flex items-center gap-2">
              <Settings className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
              <span>设置</span>
            </span>
            <span className="kbd-cap">Ctrl+,</span>
          </button>

          <button
            type="button"
            onClick={() => {
              onToggleEgressLock?.();
              setSpaceMenuOpen(false);
            }}
            className="w-full flex items-center justify-between px-2.5 py-1.5 rounded-lg text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          >
            <span className="flex items-center gap-2">
              {gatewayStatus.egress_locked ? (
                <Lock className="w-3.5 h-3.5 text-amber-400" />
              ) : (
                <Wifi className="w-3.5 h-3.5 text-sky-400" />
              )}
              <span>离线断网锁</span>
            </span>
            <span className="text-[10.5px] text-[var(--text-muted)]">
              {gatewayStatus.egress_locked ? "已锁" : "关闭"}
            </span>
          </button>

          <button
            type="button"
            onClick={() => {
              setSpaceMenuOpen(false);
              if (onOpenSettingsModal) {
                onOpenSettingsModal("appearance");
              } else {
                onSelectSurface("settings");
              }
            }}
            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          >
            <Palette className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
            <span>语言与外观</span>
          </button>

          <button
            type="button"
            onClick={() => {
              setSpaceMenuOpen(false);
              if (onOpenSettingsModal) {
                onOpenSettingsModal("developer_about");
              } else {
                onSelectSurface("settings");
              }
            }}
            className="w-full flex items-center justify-between px-2.5 py-1.5 rounded-lg text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          >
            <span className="flex items-center gap-2">
              <HelpCircle className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
              <span>帮助与诊断</span>
            </span>
            <ChevronRight className="w-3 h-3 opacity-60" />
          </button>
        </PortalPopover>
      </div>
      </div>
    </aside>
  );
});
