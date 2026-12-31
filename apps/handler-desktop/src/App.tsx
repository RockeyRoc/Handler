import { lazy, startTransition, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { X } from "lucide-react";
import {
  answerPermission,
  cancelActiveTask,
  cancelBackgroundTask,
  compactRunContext,
  createWorkspace,
  deleteWorkspace,
  detectWindowsShells,
  executeSlashCommand,
  getBootstrapState,
  getCapabilityCheckpoint,
  getGraph,
  getHostPoolConfig,
  getProjectMeta,
  getRunContextUsage,
  getRunObservability,
  getTeamStatus,
  getUserProfile,
  honeypotAction,
  injectRunUserMessage,
  installKaliToolPack,
  installSecurityTool,
  launchTask,
  listChatMessages,
  listHosts,
  listMountedSessionMcps,
  listPendingUserInjections,
  listRunBackgroundTasks,
  listRuns,
  listSubagents,
  listWorkspaceFiles,
  mountSessionMcp,
  unmountSessionMcp,
  truncateChatTurn,
  openLocalPath,
  refreshSecurityTools,
  renameRun,
  renameWorkspace,
  reorderRuns,
  reorderWorkspaces,
  saveProjectMeta,
  setDefaultJevGuardMode,
  setRunPinned,
  deleteRun,
  moveRunWorkspace,
  signalFrontendReady,
  stageLocalAttachmentPaths,
  stageWorkspaceFilesFromPaths,
  subscribeArsenalUpdated,
  subscribeBackgroundTasksUpdated,
  subscribeContextUpdated,
  subscribeGraphEvents,
  subscribeNativeDragDrop,
  subscribePermissionRequested,
  subscribeRunWorkspaceBound,
  subscribeCliFocusSession,
  subscribeRunsUpdated,
  subscribeSecurityAlerts,
  subscribeSecurityToolsUpdated,
  subscribeSubagentsUpdated,
  subscribeSwarmEvents,
  subscribeTaskStreamEvents,
  subscribeTeamEvents,
  subscribeToolInstallProgress,
  subscribeUpdateProgress,
  subscribeUserInjectionUpdated,
  subscribeWorkspacesUpdated,
  toggleEgressLock,
  updateSessionModelState,
} from "./api/bridge";
import { v080Rpc } from "./api/v080Rpc";
import {
  extractFilesFromDataTransfer,
  isExternalFileDrag,
} from "./utils/fileUpload";
import type { BackgroundTaskItem } from "./components/BackgroundTasksDrawer";
import {
  BottomTerminalPanel,
  type ActiveToolInstallState,
  type BottomPanelTab,
} from "./components/BottomTerminalPanel";
import { Composer } from "./components/Composer";
import { CreateProjectModal } from "./components/CreateProjectModal";
import { GlobalSearchModal } from "./components/GlobalSearchModal";
import { HostPoolSidebarSection } from "./components/HostPoolSidebarSection";
import type { HostWorkspaceTab } from "./components/HostsView";
import { ProfileModal } from "./components/ProfileModal";
import { ProjectOverview } from "./components/ProjectOverview";
import { ProjectConsoleDashboard } from "./components/pentest/ProjectConsoleDashboard";
import {
  ProjectSettingsModal,
  type ProjectSettingsTab,
} from "./components/ProjectSettingsModal";
import { Sidebar } from "./components/Sidebar";
import { ProjectsGridView } from "./components/ProjectsGridView";
import { ScheduledJobsView } from "./components/ScheduledJobsView";
import { SettingsModal, type SettingsModalSectionId } from "./components/SettingsModal";
import {
  SecurityGuardView,
  ToolExecutionLogView,
  TrafficAndWorkspaceView,
  WorkspaceManagerView,
} from "./components/pentest/PentestModeViews";
import { TeamCreateJoinModal } from "./components/TeamCreateJoinModal";
import { TeamManageModal } from "./components/TeamManageModal";
import { TeamRoomModal } from "./components/TeamRoomModal";
import { TitleBar, type OpenTabItem } from "./components/TitleBar";
import { WelcomeView } from "./components/WelcomeView";
import {
  UnifiedCanvasPane,
  type CanvasTabItem,
} from "./components/canvas/UnifiedCanvasPane";

import type { PentestSubView } from "./components/pentest/PentestWorkbenchView";

const AgentsCenterView = lazy(() =>
  import("./components/AgentsCenterView").then((m) => ({ default: m.AgentsCenterView })),
);
const TacticalKbView = lazy(() =>
  import("./components/TacticalKbView").then((m) => ({ default: m.TacticalKbView })),
);
const PentestWorkbenchView = lazy(() =>
  import("./components/pentest/PentestWorkbenchView").then((m) => ({
    default: m.PentestWorkbenchView,
  })),
);
const ArsenalView = lazy(() =>
  import("./components/ArsenalView").then((m) => ({ default: m.ArsenalView })),
);
const HostsView = lazy(() =>
  import("./components/HostsView").then((m) => ({ default: m.HostsView })),
);
const SettingsView = lazy(() =>
  import("./components/SettingsView").then((m) => ({ default: m.SettingsView })),
);
const TaskWorkbenchView = lazy(() =>
  import("./components/TaskWorkbenchView").then((m) => ({ default: m.TaskWorkbenchView })),
);
const AssetGraphModal = lazy(() =>
  import("./components/AssetGraphModal").then((m) => ({ default: m.AssetGraphModal })),
);
import type {
  ActivityLogEntry,
  AppSurface,
  ArsenalTab,
  BackgroundTaskDto,
  CapabilityCheckpoint,
  ChatMessageRecord,
  ContextWindowSize,
  DesktopBootstrapState,
  DrawerTab,
  ExecutionMode,
  ExecutionStepRecord,
  HoneypotActionKind,
  HostOverviewDto,
  HostPoolConfigDto,
  InjectedUserMessageDto,
  JevGuardMode,
  KaliToolPackDto,
  PermissionDecisionKind,
  PermissionRequestEvent,
  ProjectMetaDto,
  ReasoningEffort,
  ResearchGraph,
  RunContextUsage,
  RunRecord,
  SecurityAlertEvent,
  SecurityToolStatus,
  SessionCapabilityRecord,
  SettingsTab,
  SpaceMode,
  SubagentSummaryDto,
  TaskStreamEvent,
  ThemeMode,
  UpdateDownloadProgressEvent,
  UserProfileDto,
  WindowsShellAvailability,
  WorkspaceFileDto,
  WorkspaceSummaryDto,
} from "./types/handler";

// A workspace can belong to the team without appearing in the personal list.
// Never borrow another project's mode, graph or settings while metadata loads.
function resolveWorkspaceView(
  bootstrap: DesktopBootstrapState | null,
  path: string,
  runId: string | null,
) {
  const personal = bootstrap?.workspaces.find((w) => path && w.path === path);
  const shared = bootstrap?.team_status.shared_projects?.find((w) => path && w.path === path);
  const mode = shared?.project_mode;
  const workspace: WorkspaceSummaryDto | undefined = personal ?? (shared ? {
    slug: shared.slug,
    display_name: shared.display_name,
    path: shared.path,
    created_at: shared.published_at,
    run_count: shared.run_count,
    project_mode: mode === "ctf" || mode === "pentest" || mode === "src" || mode === "audit"
      ? mode : undefined,
  } : undefined);
  const standalone = bootstrap?.standalone_runs?.some(
    (item) => item.workspace_path === path && item.run.id === runId,
  );
  // Every conversation (SRC / Pentest / CTF / Audit / Standalone) keeps its per-conversation motivation attack graph
  const showTaskGraph = Boolean(workspace || standalone || runId);
  const showAssetGraph = Boolean(
    workspace && !workspace.is_standalone && workspace.project_mode !== "ctf",
  );
  return { workspace, showTaskGraph, showAssetGraph };
}

function localGreeting(nickname?: string): string {
  const name = (nickname || "Operator").trim() || "Operator";
  const hour = new Date().getHours();
  if (hour < 6) return `夜深了, ${name}`;
  if (hour < 12) return `早上好, ${name}`;
  if (hour < 18) return `下午好, ${name}`;
  return `晚上好, ${name}`;
}

interface LiveRunStreamState {
  running: boolean;
  events: TaskStreamEvent[];
  optimisticMessages: ChatMessageRecord[];
  /** Number of persisted `chatMessages` present when this live turn started,
   *  preventing repeated follow-up prompts (e.g. "继续找到flag") from colliding
   *  with identical messages from earlier turns. */
  basePersistedCount: number;
}

export function App() {
  const [bootstrap, setBootstrap] = useState<DesktopBootstrapState | null>(null);
  const [selectedWorkspace, setSelectedWorkspace] = useState<string>("");
  const [runs, setRuns] = useState<RunRecord[]>([]);
  const [selectedRunId, setSelectedRunId] = useState<string | null>(null);
  const [graph, setGraph] = useState<ResearchGraph | null>(null);
  const [workspaceFiles, setWorkspaceFiles] = useState<WorkspaceFileDto[]>([]);
  const [checkpoint, setCheckpoint] = useState<CapabilityCheckpoint | null>(null);

  // Navigation & Borderless Layout State
  const [surface, setSurface] = useState<AppSurface>("welcome");
  const [pentestSubView, setPentestSubView] = useState<PentestSubView>("home");
  const [navHistory, setNavHistory] = useState<Array<{ surface: AppSurface; pentestSubView: PentestSubView }>>([
    { surface: "welcome", pentestSubView: "home" },
  ]);
  const [navIndex, setNavIndex] = useState(0);
  const navigatingHistoryRef = useRef(false);

  useEffect(() => {
    if (navigatingHistoryRef.current) {
      navigatingHistoryRef.current = false;
      return;
    }
    setNavHistory((prev) => {
      const cur = prev[navIndex];
      if (cur && cur.surface === surface && cur.pentestSubView === pentestSubView) {
        return prev;
      }
      const next = prev.slice(0, navIndex + 1);
      next.push({ surface, pentestSubView });
      const trimmed = next.length > 40 ? next.slice(next.length - 40) : next;
      setNavIndex(trimmed.length - 1);
      return trimmed;
    });
  }, [surface, pentestSubView]); // eslint-disable-line react-hooks/exhaustive-deps

  const handleNavBack = useCallback(() => {
    if (navIndex <= 0) return;
    const nextIdx = navIndex - 1;
    const entry = navHistory[nextIdx];
    if (!entry) return;
    navigatingHistoryRef.current = true;
    setNavIndex(nextIdx);
    setSurface(entry.surface);
    setPentestSubView(entry.pentestSubView);
  }, [navHistory, navIndex]);

  const handleNavForward = useCallback(() => {
    if (navIndex >= navHistory.length - 1) return;
    const nextIdx = navIndex + 1;
    const entry = navHistory[nextIdx];
    if (!entry) return;
    navigatingHistoryRef.current = true;
    setNavIndex(nextIdx);
    setSurface(entry.surface);
    setPentestSubView(entry.pentestSubView);
  }, [navHistory, navIndex]);
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [sidebarWidth, setSidebarWidth] = useState<number>(() => {
    try {
      const saved = Number(window.localStorage.getItem("handler.layout.sidebarWidth"));
      if (Number.isFinite(saved) && saved >= 200 && saved <= 420) return saved;
    } catch {
      // ignore storage errors
    }
    return 260;
  });
  const [rightDrawerWidth, setRightDrawerWidth] = useState<number>(() => {
    try {
      const saved = Number(window.localStorage.getItem("handler.layout.rightDrawerWidth"));
      if (Number.isFinite(saved) && saved >= 260 && saved <= 720) return saved;
    } catch {
      // ignore storage errors
    }
    return 440;
  });
  const [resizingLeft, setResizingLeft] = useState(false);
  const sidebarAsideRef = useRef<HTMLElement | null>(null);
  const [spaceMode, setSpaceMode] = useState<SpaceMode>("personal");
  const [rightDrawerOpen, setRightDrawerOpen] = useState(false);
  const [pendingSideChatQuestion, setPendingSideChatQuestion] = useState<string | null>(null);
  const [drawerTab, setDrawerTab] = useState<DrawerTab>("graph");
  const [bottomTerminalOpen, setBottomTerminalOpen] = useState(false);
  const [bottomTerminalHeight, setBottomTerminalHeight] = useState(240);
  const [bottomTerminalTab, setBottomTerminalTab] = useState<BottomPanelTab>("terminal");
  const [activeToolInstall, setActiveToolInstall] = useState<ActiveToolInstallState | null>(null);
  const [hostsList, setHostsList] = useState<HostOverviewDto[]>([]);
  const [loadingHostsList, setLoadingHostsList] = useState(false);
  const [hostPoolCfg, setHostPoolCfg] = useState<HostPoolConfigDto>({
    windows_shell: "power_shell",
    wsl_as_host_enabled: true,
    local_hostname: "此电脑",
  });
  const [windowsShells, setWindowsShells] = useState<WindowsShellAvailability[]>([]);
  const [selectedHostInPool, setSelectedHostInPool] = useState<string>("host_local");
  const [hostWorkspaceTab, setHostWorkspaceTab] = useState<HostWorkspaceTab>("overview");
  const prevSurfaceBeforeHostsRef = useRef<AppSurface>("welcome");
  const prevRunIdForTerminalRef = useRef<string | null>(null);
  const [openTabs, setOpenTabs] = useState<OpenTabItem[]>([]);
  const [activeTabId, setActiveTabId] = useState<string | null>(null);
  const [searchOpen, setSearchOpen] = useState(false);
  const [teamModalOpen, setTeamModalOpen] = useState(false);
  const [teamCreateJoinOpen, setTeamCreateJoinOpen] = useState(false);
  const [teamManageOpen, setTeamManageOpen] = useState(false);
  const [profileModalOpen, setProfileModalOpen] = useState(false);
  const [createProjectOpen, setCreateProjectOpen] = useState(false);
  const [assetGraphPath, setAssetGraphPath] = useState<string | null>(null);
  const [unifiedCanvasOpen, setUnifiedCanvasOpen] = useState(false);
  const [canvasTabs, setCanvasTabs] = useState<CanvasTabItem[]>([]);
  const [activeCanvasTabId, setActiveCanvasTabId] = useState<string | null>(null);
  const lastFilesRefreshAtRef = useRef<number>(0);
  const graphRefreshTimerRef = useRef<number | null>(null);
  const [drilledProjectPath, setDrilledProjectPath] = useState<string | null>(null);
  const [projectSettingsOpen, setProjectSettingsOpen] = useState(false);
  const [projectSettingsTab, setProjectSettingsTab] =
    useState<ProjectSettingsTab>("basics");
  const [projectSettingsMemorySlug, setProjectSettingsMemorySlug] =
    useState<string | null>(null);
  const [projectMetaNonce, setProjectMetaNonce] = useState(0);
  const [arsenalInitialTab, setArsenalInitialTab] = useState<ArsenalTab | undefined>(
    undefined,
  );
  const [settingsInitialTab, setSettingsInitialTab] = useState<SettingsTab | undefined>(
    undefined,
  );
  const [subagents, setSubagents] = useState<SubagentSummaryDto[]>([]);
  const [runBackgroundTasks, setRunBackgroundTasks] = useState<BackgroundTaskDto[]>([]);
  const [pendingInjections, setPendingInjections] = useState<InjectedUserMessageDto[]>([]);
  const [stoppingRunIds, setStoppingRunIds] = useState<Set<string>>(() => new Set());
  const [sessionCapabilities, setSessionCapabilities] = useState<SessionCapabilityRecord[]>([]);
  const [executionSteps, setExecutionSteps] = useState<ExecutionStepRecord[]>([]);
  const [userProfile, setUserProfile] = useState<UserProfileDto>({
    nickname: "Operator",
    avatar_data_url: null,
    updated_at: "",
  });
  const [operatorName, setOperatorName] = useState("Operator");
  const [toast, setToast] = useState<string | null>(null);
  const [archivedRunIds, setArchivedRunIds] = useState<Set<string>>(() => new Set());

  useEffect(() => {
    if (!selectedWorkspace) {
      setArchivedRunIds(new Set());
      return;
    }
    try {
      const raw = window.localStorage.getItem(`handler:archived-runs:${selectedWorkspace}`);
      const arr = raw ? (JSON.parse(raw) as string[]) : [];
      setArchivedRunIds(new Set(Array.isArray(arr) ? arr : []));
    } catch {
      setArchivedRunIds(new Set());
    }
  }, [selectedWorkspace]);

  const handleToggleArchiveRun = useCallback(
    async (runId: string, archived: boolean) => {
      setArchivedRunIds((prev) => {
        const next = new Set(prev);
        if (archived) next.add(runId);
        else next.delete(runId);
        if (selectedWorkspace) {
          try {
            window.localStorage.setItem(
              `handler:archived-runs:${selectedWorkspace}`,
              JSON.stringify(Array.from(next)),
            );
          } catch {
            // ignore storage quota
          }
        }
        return next;
      });
      await v080Rpc("pentest/task/archive", {
        task_id: runId,
        archived,
      }).catch(() => {});
      setToast(
        archived
          ? "已归档任务（可在「测试项目 → 任务 → 已归档」查看或恢复）"
          : "已恢复任务至当前任务列表",
      );
    },
    [selectedWorkspace],
  );

  useEffect(() => {
    void getUserProfile()
      .then((p) => {
        setUserProfile(p);
        if (p.nickname) setOperatorName(p.nickname);
      })
      .catch(() => {});
  }, []);

  const openMotivationGraphInCanvas = useCallback(() => {
    setCanvasTabs((prev) =>
      prev.some((t) => t.id === "motivation_graph")
        ? prev
        : [...prev, { id: "motivation_graph", kind: "motivation_graph", title: "对话动机图" }],
    );
    setActiveCanvasTabId("motivation_graph");
    setUnifiedCanvasOpen(true);
  }, []);

  // Composer State (v0.6.1 6-dimensional persisted state: Session > Project > Global)
  const savedGlobalSixDim = useMemo(() => {
    try {
      const raw = window.localStorage.getItem("handler.sixdim.global.v061");
      if (raw) return JSON.parse(raw) as Partial<{
        model_id: string;
        group: string;
        subagent_model_id: string;
        effort: ReasoningEffort;
        context_tier: ContextWindowSize;
        mode: ExecutionMode;
        jev_guard_mode: JevGuardMode;
      }>;
    } catch {
      // ignore storage errors
    }
    return {};
  }, []);

  const [prompt, setPromptState] = useState("");
  const [promptSyncVersion, setPromptSyncVersion] = useState(0);
  const promptRef = useRef("");
  const setPrompt = useCallback(
    (val: string | ((prev: string) => string)) => {
      const next = typeof val === "function" ? val(promptRef.current) : val;
      promptRef.current = next;
      setPromptState(next);
      setPromptSyncVersion((v) => v + 1);
    },
    [],
  );
  const handlePromptLiveChange = useCallback((val: string) => {
    promptRef.current = val;
    const rid = selectedRunIdRef.current;
    if (rid) {
      const cur = runDraftsRef.current.get(rid);
      runDraftsRef.current.set(rid, {
        target: cur?.target ?? "",
        goal: cur?.goal ?? "",
        prompt: val,
      });
    }
  }, []);
  const handleOpenBrowserSettings = useCallback(() => {
    setSettingsInitialTab("browser");
    setSurface("settings");
  }, []);
  const handleSelectSurface = useCallback((s: AppSurface) => {
    if (s === "settings") {
      setSettingsInitialTab(undefined);
    }
    setSurface((prev) => {
      if (s === "hosts" && prev !== "hosts") {
        prevSurfaceBeforeHostsRef.current = prev;
      }
      return s;
    });
  }, []);
  const [target, setTarget] = useState("");
  const [goal, setGoal] = useState("");
  const [goalModeEnabled, setGoalModeEnabled] = useState(false);
  const [selectedHostEnv, setSelectedHostEnv] = useState(() => {
    try {
      const saved = window.localStorage.getItem("handler.lastHostEnv")?.trim();
      if (saved) return saved === "local" ? "host_local" : saved;
    } catch {
      // ignore
    }
    return "wsl_kali";
  });
  const handleSelectHostEnv = useCallback((rawHostId: string) => {
    const nextId = rawHostId.trim() === "local" ? "host_local" : rawHostId.trim();
    setSelectedHostEnv(nextId);
    try {
      window.localStorage.setItem("handler.lastHostEnv", nextId);
    } catch {
      // ignore
    }
  }, []);
  const [executionMode, setExecutionMode] = useState<ExecutionMode>(
    savedGlobalSixDim.mode ?? "solo",
  );
  const [reasoningEffort, setReasoningEffort] = useState<ReasoningEffort>(
    savedGlobalSixDim.effort ?? "high",
  );
  const [contextBudget, setContextBudget] = useState<ContextWindowSize>(
    savedGlobalSixDim.context_tier ?? "128K",
  );
  const [selectedGroup, setSelectedGroup] = useState(
    savedGlobalSixDim.group ?? "offline_solo",
  );
  const [selectedModelLabel, setSelectedModelLabel] = useState(
    savedGlobalSixDim.model_id ?? "auto/offline_solo",
  );
  const [subagent, setSubagent] = useState(
    savedGlobalSixDim.subagent_model_id ?? "follow",
  );
  const [jevGuardMode, setJevGuardMode] = useState<JevGuardMode>(
    savedGlobalSixDim.jev_guard_mode ?? "request_review",
  );
  const [topAppMode, setTopAppMode] = useState<"contest" | "pentest">("contest");
  const [pentestExtraView, setPentestExtraView] = useState<"workspace" | "tools" | "traffic" | "guard" | null>(null);
  const [pentestAllEnterprises, setPentestAllEnterprises] = useState<boolean>(true);
  const [allPentestRuns, setAllPentestRuns] = useState<RunRecord[]>([]);
  const [pentestRunWsMap, setPentestRunWsMap] = useState<Record<string, string>>({});
  const [selectedEnterpriseLabel, setSelectedEnterpriseLabel] = useState<string | null>(null);
  const [pentestAssetTab, setPentestAssetTab] = useState<string>("company");
  const [pentestAssetTabNonce, setPentestAssetTabNonce] = useState<number>(0);
  const [workspaceAppModeMap, setWorkspaceAppModeMap] = useState<Record<string, "contest" | "pentest">>(() => {
    try {
      const raw = localStorage.getItem("handler.workspaceAppModeMap.v1");
      return raw ? (JSON.parse(raw) as Record<string, "contest" | "pentest">) : {};
    } catch {
      return {};
    }
  });
  const [standaloneRunModeMap, setStandaloneRunModeMap] = useState<Record<string, "contest" | "pentest">>(() => {
    try {
      const raw = localStorage.getItem("handler.standaloneRunModeMap.v1");
      return raw ? (JSON.parse(raw) as Record<string, "contest" | "pentest">) : {};
    } catch {
      return {};
    }
  });
  const [settingsModalOpen, setSettingsModalOpen] = useState(false);
  const [settingsModalSection, setSettingsModalSection] =
    useState<SettingsModalSectionId>("account_team");

  const classifyWorkspaceAppMode = useCallback(
    (ws: WorkspaceSummaryDto): "contest" | "pentest" => {
      const explicit = workspaceAppModeMap[ws.path];
      if (explicit) return explicit;
      return ws.project_mode === "ctf" ? "contest" : "pentest";
    },
    [workspaceAppModeMap],
  );

  // Aggregate runs across ALL pentest workspaces whenever Pentest mode + All Enterprises is active
  useEffect(() => {
    if (topAppMode !== "pentest" || !pentestAllEnterprises || !bootstrap) return;
    let cancelled = false;
    const pentestWorkspaces = bootstrap.workspaces.filter(
      (w) => !w.is_standalone && classifyWorkspaceAppMode(w) === "pentest",
    );
    if (pentestWorkspaces.length === 0) {
      setAllPentestRuns(runs);
      return;
    }
    void Promise.all(
      pentestWorkspaces.map(async (w) => {
        try {
          const list = await listRuns(w.path);
          return { wsPath: w.path, list };
        } catch {
          return { wsPath: w.path, list: [] as RunRecord[] };
        }
      }),
    ).then((groups) => {
      if (cancelled) return;
      const merged: RunRecord[] = [];
      const seen = new Set<string>();
      const wsMap: Record<string, string> = {};
      for (const g of groups) {
        for (const r of g.list) {
          wsMap[r.id] = g.wsPath;
          if (!seen.has(r.id)) {
            seen.add(r.id);
            merged.push(r);
          }
        }
      }
      merged.sort((a, b) => (b.created_at || "").localeCompare(a.created_at || ""));
      setPentestRunWsMap(wsMap);
      setAllPentestRuns(merged);
    });
    return () => {
      cancelled = true;
    };
  }, [topAppMode, pentestAllEnterprises, bootstrap, classifyWorkspaceAppMode, runs.length]);

  const tagWorkspaceAppMode = useCallback((wsPath: string, mode: "contest" | "pentest") => {
    setWorkspaceAppModeMap((prev) => {
      const next = { ...prev, [wsPath]: mode };
      try {
        localStorage.setItem("handler.workspaceAppModeMap.v1", JSON.stringify(next));
      } catch {
        // ignore storage quota errors
      }
      return next;
    });
  }, []);

  const tagStandaloneRunAppMode = useCallback((runId: string, mode: "contest" | "pentest") => {
    setStandaloneRunModeMap((prev) => {
      const next = { ...prev, [runId]: mode };
      try {
        localStorage.setItem("handler.standaloneRunModeMap.v1", JSON.stringify(next));
      } catch {
        // ignore storage quota errors
      }
      return next;
    });
  }, []);
  const [pinnedProjectPaths, setPinnedProjectPaths] = useState<string[]>(() => {
    try {
      const raw = localStorage.getItem("handler.pinnedProjects.v091");
      return raw ? (JSON.parse(raw) as string[]) : [];
    } catch {
      return [];
    }
  });
  const [planFirstActive, setPlanFirstActive] = useState(false);
  const [mountedMcpServers, setMountedMcpServers] = useState<string[]>([]);
  const [securityAlerts, setSecurityAlerts] = useState<SecurityAlertEvent[]>([]);
  const [globalPendingPermissions, setGlobalPendingPermissions] = useState<PermissionRequestEvent[]>([]);
  const [btwBanner, setBtwBanner] = useState<{ question: string; answer: string } | null>(
    null,
  );
  const [showHiddenHandlerDir, setShowHiddenHandlerDir] = useState(false);
  const showHiddenHandlerDirRef = useRef(false);
  const projectMetaCacheRef = useRef<Map<string, ProjectMetaDto>>(new Map());
  const [liveStreamsByRunId, setLiveStreamsByRunId] = useState<
    Record<string, LiveRunStreamState>
  >({});

  const [logs, setLogs] = useState<ActivityLogEntry[]>([]);
  const [terminalOutput, setTerminalOutput] = useState("");
  const [chatMessages, setChatMessages] = useState<ChatMessageRecord[]>([]);
  const [contextUsage, setContextUsage] = useState<RunContextUsage | null>(null);
  const [compactingContext, setCompactingContext] = useState(false);
  const [updateDownloadProgress, setUpdateDownloadProgress] =
    useState<UpdateDownloadProgressEvent | null>(null);

  const selectedRunIdRef = useRef<string | null>(null);
  const selectedWorkspaceRef = useRef<string>("");
  const wsRefreshSeqRef = useRef(0);
  const lastLoadedWsRef = useRef<string>("");
  const runsRef = useRef<RunRecord[]>([]);
  const bootstrapRef = useRef<DesktopBootstrapState | null>(null);
  const streamEventIdsByRunRef = useRef<Map<string, Set<string>>>(new Map());
  const launchingRunIdsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    selectedWorkspaceRef.current = selectedWorkspace;
  }, [selectedWorkspace]);

  useEffect(() => {
    showHiddenHandlerDirRef.current = showHiddenHandlerDir;
  }, [showHiddenHandlerDir]);

  // Load Host Pool metadata & Windows shell availability once on startup (shared by Sidebar, HostsView, BottomTerminalPanel)
  const refreshHostPool = useCallback(async () => {
    setLoadingHostsList(true);
    try {
      const [list, shells, poolCfg] = await Promise.all([
        listHosts(),
        detectWindowsShells(),
        getHostPoolConfig(),
      ]);
      setHostsList(list);
      setWindowsShells(shells);
      setHostPoolCfg(poolCfg);
      setSelectedHostInPool((curr) =>
        list.some((h) => h.id === curr)
          ? curr
          : list.find((h) => h.is_default)?.id ?? list[0]?.id ?? "host_local",
      );
    } catch {
      // ignore in browser preview mode
    } finally {
      setLoadingHostsList(false);
    }
  }, []);

  useEffect(() => {
    void refreshHostPool();
  }, [refreshHostPool]);

  // Auto-sync security tools across the app without needing manual Refresh in 武器库
  useEffect(() => {
    let unlistenTools: (() => void) | null = null;
    void subscribeSecurityToolsUpdated((tools) => {
      setBootstrap((prev) => (prev ? { ...prev, security_tools: tools } : prev));
    }).then((fn) => {
      unlistenTools = fn;
    });

    const probeTimer = window.setTimeout(() => {
      void refreshSecurityTools()
        .then((tools) => {
          setBootstrap((prev) => (prev ? { ...prev, security_tools: tools } : prev));
        })
        .catch(() => {});
    }, 650);

    return () => {
      window.clearTimeout(probeTimer);
      unlistenTools?.();
    };
  }, []);

  // Global tool/pack installation progress stream (persists even after closing Kali pack modal!)
  useEffect(() => {
    let unlistenProg: (() => void) | null = null;
    void subscribeToolInstallProgress((ev) => {
      setActiveToolInstall((prev) => {
        const line = ev.line?.trim();
        const prevLines = prev && prev.targetId === ev.target_id ? prev.lines : [];
        const nextLines = line ? [...prevLines.slice(-150), line] : prevLines;
        return {
          targetId: ev.target_id,
          title: prev && prev.targetId === ev.target_id ? prev.title : ev.target_id,
          running: ev.stage !== "done" && ev.stage !== "error",
          percent: ev.percent,
          stage: ev.stage,
          lines: nextLines,
        };
      });
    }).then((fn) => {
      unlistenProg = fn;
    });
    return () => {
      unlistenProg?.();
    };
  }, []);

  // Global native OS file drag-and-drop controller (zero-copy Tauri Rust WindowEvent::DragDrop bridge)
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;

    const isPointOverFilesZone = (x: number, y: number): boolean => {
      if (x <= 0 && y <= 0) return false;
      const dpr = window.devicePixelRatio || 1;
      const candidates: [number, number][] = [
        [x / dpr, y / dpr],
        [x, y],
      ];
      for (const [cx, cy] of candidates) {
        if (cx < 0 || cy < 0 || cx > window.innerWidth || cy > window.innerHeight) continue;
        const els = document.elementsFromPoint(cx, cy);
        if (els.some((el) => el.closest?.('[data-drop-zone="files"]'))) {
          return true;
        }
      }
      return false;
    };

    const emitDragState = (activeState: boolean, overFilesZone: boolean, count = 0) => {
      window.dispatchEvent(
        new CustomEvent("handler:native-drag-state", {
          detail: { active: activeState, overFilesZone, count },
        }),
      );
    };

    void subscribeNativeDragDrop(
      (hovering, info) => {
        if (!active) return;
        if (!hovering) {
          emitDragState(false, false, 0);
          return;
        }
        const overFiles = info ? isPointOverFilesZone(info.x, info.y) : false;
        emitDragState(true, overFiles, info?.paths?.length ?? 0);
      },
      (paths, pos) => {
        if (!active || paths.length === 0) return;
        emitDragState(false, false, 0);
        const ws = selectedWorkspaceRef.current;
        const droppedOnFiles = Boolean(ws && pos && isPointOverFilesZone(pos.x, pos.y));
        if (droppedOnFiles && ws) {
          void stageWorkspaceFilesFromPaths(ws, paths)
            .then(async (staged) => {
              if (!active || staged.length === 0) return;
              const nextFiles = await listWorkspaceFiles(ws, showHiddenHandlerDirRef.current).catch(
                () => null,
              );
              if (nextFiles) setWorkspaceFiles(nextFiles);
              window.dispatchEvent(new CustomEvent("handler:files-panel-expanded"));
              if (staged.length === 1) {
                setToast(`已拖拽上传文件至 ${staged[0].relative_path}`);
              } else {
                setToast(`已拖拽上传 ${staged.length} 个文件至工作区`);
              }
            })
            .catch((e) => setToast(`拖拽上传失败: ${String(e)}`));
        } else {
          void stageLocalAttachmentPaths(ws || null, paths)
            .then(async (staged) => {
              if (!active || staged.length === 0) return;
              window.dispatchEvent(
                new CustomEvent("handler:composer-attachments-dropped", { detail: staged }),
              );
              if (ws) {
                const nextFiles = await listWorkspaceFiles(ws, showHiddenHandlerDirRef.current).catch(
                  () => null,
                );
                if (nextFiles) setWorkspaceFiles(nextFiles);
                window.dispatchEvent(new CustomEvent("handler:files-panel-expanded"));
              }
              if (staged.length === 1) {
                setToast(`已拖拽上传并附带: ${staged[0].path}`);
              } else {
                setToast(`已拖拽上传 ${staged.length} 个文件至工作区`);
              }
            })
            .catch((e) => setToast(`拖拽上传失败: ${String(e)}`));
        }
      },
    ).then((fn) => {
      if (active) {
        unlisten = fn;
      } else {
        fn();
      }
    });

    // Real HTML5 OS drag-and-drop controller (powered by WebView2 native AllowExternalDrop=true, `dragDropEnabled: false`)
    let windowDragDepth = 0;
    const isTargetInFilesZone = (target: EventTarget | null, clientX: number, clientY: number): boolean => {
      if (target instanceof Element && target.closest('[data-drop-zone="files"]')) {
        return true;
      }
      if (clientX > 0 || clientY > 0) {
        const els = document.elementsFromPoint(clientX, clientY);
        return els.some((el) => el.closest?.('[data-drop-zone="files"]'));
      }
      return false;
    };

    const onWinDragEnter = (e: DragEvent) => {
      if (!isExternalFileDrag(e.dataTransfer)) return;
      e.preventDefault();
      windowDragDepth += 1;
      const overFiles = isTargetInFilesZone(e.target, e.clientX, e.clientY);
      emitDragState(true, overFiles, e.dataTransfer?.items?.length ?? 0);
    };

    const onWinDragOver = (e: DragEvent) => {
      if (!isExternalFileDrag(e.dataTransfer)) return;
      e.preventDefault();
      if (e.dataTransfer) {
        e.dataTransfer.dropEffect = "copy";
      }
      const overFiles = isTargetInFilesZone(e.target, e.clientX, e.clientY);
      emitDragState(true, overFiles, e.dataTransfer?.items?.length ?? 0);
    };

    const onWinDragLeave = (e: DragEvent) => {
      if (!isExternalFileDrag(e.dataTransfer)) return;
      windowDragDepth = Math.max(0, windowDragDepth - 1);
      if (
        windowDragDepth === 0 ||
        e.clientX <= 0 ||
        e.clientY <= 0 ||
        e.clientX >= window.innerWidth ||
        e.clientY >= window.innerHeight
      ) {
        windowDragDepth = 0;
        emitDragState(false, false, 0);
      }
    };

    const onWinDrop = (e: DragEvent) => {
      if (!isExternalFileDrag(e.dataTransfer)) return;
      e.preventDefault();
      windowDragDepth = 0;
      emitDragState(false, false, 0);
      // Composer & Files panels stopPropagation on their own drop handlers; if dropped anywhere else
      // in the window (e.g. chat messages area or empty space), forward straight to Composer!
      void extractFilesFromDataTransfer(e.dataTransfer).then((dropped) => {
        if (dropped.length > 0) {
          window.dispatchEvent(
            new CustomEvent("handler:composer-browser-files-dropped", { detail: dropped }),
          );
        }
      });
    };

    window.addEventListener("dragenter", onWinDragEnter);
    window.addEventListener("dragover", onWinDragOver);
    window.addEventListener("dragleave", onWinDragLeave);
    window.addEventListener("drop", onWinDrop);

    return () => {
      active = false;
      unlisten?.();
      window.removeEventListener("dragenter", onWinDragEnter);
      window.removeEventListener("dragover", onWinDragOver);
      window.removeEventListener("dragleave", onWinDragLeave);
      window.removeEventListener("drop", onWinDrop);
    };
  }, []);

  // Automatically close bottom terminal when switching to a different conversation
  useEffect(() => {
    const prev = prevRunIdForTerminalRef.current;
    prevRunIdForTerminalRef.current = selectedRunId;
    if (prev && selectedRunId && prev !== selectedRunId && !activeToolInstall?.running) {
      setBottomTerminalOpen(false);
    }
  }, [selectedRunId, activeToolInstall?.running]);

  const defaultPoolHostId = useMemo(
    () => hostsList.find((h) => h.is_default)?.id ?? "host_local",
    [hostsList],
  );

  // Reclaim finished non-active run stream caches when switching tasks to keep RAM flat
  useEffect(() => {
    setLiveStreamsByRunId((prev) => {
      let changed = false;
      const next: Record<string, LiveRunStreamState> = {};
      for (const [rid, st] of Object.entries(prev)) {
        if (st.running || rid === selectedRunId) {
          next[rid] = st;
        } else {
          changed = true;
          streamEventIdsByRunRef.current.delete(rid);
        }
      }
      return changed ? next : prev;
    });
  }, [selectedRunId]);
  const runDraftsRef = useRef<
    Map<string, { target: string; goal: string; prompt: string }>
  >(new Map());
  const refreshActiveGraphRef = useRef<() => Promise<void>>(async () => {});
  const appendLogRef = useRef<
    (kind: ActivityLogEntry["kind"], title: string, detail: string) => void
  >(() => {});

  useEffect(() => {
    selectedRunIdRef.current = selectedRunId;
    if (!selectedRunId) {
      setSubagents([]);
      setRunBackgroundTasks([]);
      setPendingInjections([]);
      setMountedMcpServers([]);
      return;
    }
    const targetRid = selectedRunId;
    void listMountedSessionMcps(targetRid)
      .then((rows) => {
        if (selectedRunIdRef.current === targetRid) setMountedMcpServers(rows);
      })
      .catch(() => {});
    void listSubagents(targetRid)
      .then((rows) => {
        if (selectedRunIdRef.current === targetRid) setSubagents(rows);
      })
      .catch(() => {});
    void listRunBackgroundTasks(targetRid)
      .then((rows) => {
        if (selectedRunIdRef.current === targetRid) setRunBackgroundTasks(rows);
      })
      .catch(() => {});
    void listPendingUserInjections(targetRid)
      .then((rows) => {
        if (selectedRunIdRef.current === targetRid) setPendingInjections(rows);
      })
      .catch(() => {});
  }, [selectedRunId]);

  useEffect(() => {
    if (!selectedRunId) return;
    if (drawerTab === "subagents") {
      const targetRid = selectedRunId;
      void listSubagents(targetRid)
        .then((rows) => {
          if (selectedRunIdRef.current === targetRid) setSubagents(rows);
        })
        .catch(() => {});
    } else if (drawerTab === "background_tasks") {
      const targetRid = selectedRunId;
      void listRunBackgroundTasks(targetRid)
        .then((rows) => {
          if (selectedRunIdRef.current === targetRid) setRunBackgroundTasks(rows);
        })
        .catch(() => {});
    }
  }, [drawerTab, selectedRunId]);

  useEffect(() => {
    runsRef.current = runs;
  }, [runs]);

  useEffect(() => {
    bootstrapRef.current = bootstrap;
  }, [bootstrap]);

  useEffect(() => {
    if (surface === "task" && selectedRunId) {
      runDraftsRef.current.set(selectedRunId, {
        target,
        goal,
        prompt: promptRef.current,
      });
    }
  }, [surface, selectedRunId, target, goal]);

  const runningRunIds = useMemo(() => {
    const ids = new Set<string>();
    for (const [rid, entry] of Object.entries(liveStreamsByRunId)) {
      if (entry.running) ids.add(rid);
    }
    return ids;
  }, [liveStreamsByRunId]);

  const activeLiveStream =
    surface === "task" && selectedRunId ? liveStreamsByRunId[selectedRunId] : undefined;
  const running = Boolean(activeLiveStream?.running);
  const taskStreamEvents = activeLiveStream?.events ?? [];

  const displayedChatMessages = useMemo(() => {
    if (surface !== "task" || !selectedRunId) return chatMessages;
    const live = liveStreamsByRunId[selectedRunId];
    if (!live || live.optimisticMessages.length === 0) return chatMessages;
    const baseCount = Math.min(live.basePersistedCount ?? 0, chatMessages.length);
    const persistedSinceTurnStart = chatMessages.slice(baseCount);
    const consumedPersistedIdx = new Set<number>();
    const extras: ChatMessageRecord[] = [];
    for (const om of live.optimisticMessages) {
      const matchIdx = persistedSinceTurnStart.findIndex(
        (m, idx) =>
          !consumedPersistedIdx.has(idx) &&
          m.role === om.role &&
          m.content.trim() === om.content.trim(),
      );
      if (matchIdx >= 0) {
        consumedPersistedIdx.add(matchIdx);
      } else {
        extras.push(om);
      }
    }
    return extras.length > 0 ? [...chatMessages, ...extras] : chatMessages;
  }, [surface, selectedRunId, chatMessages, liveStreamsByRunId]);

  const pushToast = useCallback((msg: string) => {
    setToast(msg);
  }, []);

  useEffect(() => {
    if (!toast) return;
    const id = window.setTimeout(() => setToast(null), 4000);
    return () => window.clearTimeout(id);
  }, [toast]);

  const appendLog = useCallback(
    (kind: ActivityLogEntry["kind"], title: string, detail: string) => {
      const entry: ActivityLogEntry = {
        id: `${Date.now()}_${Math.random().toString(16).slice(2, 6)}`,
        timestamp: new Date().toLocaleTimeString(),
        kind,
        title,
        detail,
      };
      setLogs((prev) => [entry, ...prev].slice(0, 120));
    },
    [],
  );

  // Apply Theme & Density
  const applyTheme = useCallback(
    (theme: ThemeMode, density: "comfortable" | "compact") => {
      document.documentElement.setAttribute("data-theme", theme);
      document.documentElement.setAttribute("data-density", density);
    },
    [],
  );

  const mergeBootstrapPreservingStandalone = useCallback(
    (boot: DesktopBootstrapState) => {
      setBootstrap((prev) => {
        if (!prev) return boot;
        const incoming = boot.standalone_runs ?? [];
        const incomingIds = new Set(incoming.map((it) => it.run.id));
        const merged = [...incoming];
        // Preserve any optimistic/running standalone runs that haven't flushed to disk yet
        for (const oldItem of prev.standalone_runs ?? []) {
          if (
            !incomingIds.has(oldItem.run.id) &&
            oldItem.run.status === "running"
          ) {
            merged.push(oldItem);
          }
        }
        merged.sort((a, b) => {
          const pinDiff = Number(Boolean(b.run.pinned)) - Number(Boolean(a.run.pinned));
          if (pinDiff !== 0) return pinDiff;
          return (b.run.created_at || "").localeCompare(a.run.created_at || "");
        });
        return { ...boot, standalone_runs: merged };
      });
    },
    [],
  );

  const refreshBootstrap = useCallback(async () => {
    const boot = await getBootstrapState();
    mergeBootstrapPreservingStandalone(boot);
    applyTheme(boot.general_settings.theme, boot.general_settings.density);
    if (boot.host_environments.length > 0) {
      setSelectedHostEnv((prev) =>
        boot.host_environments.some((h) => h.id === prev)
          ? prev
          : boot.host_environments[0].id,
      );
    }
    if (boot.routing_groups.length > 0) {
      setSelectedGroup((prev) =>
        boot.routing_groups.some((g) => g.name === prev)
          ? prev
          : boot.routing_groups[0].name,
      );
      setSelectedModelLabel((prev) => prev || `auto/${boot.routing_groups[0].name}`);
    }
    if (boot.jev_config?.default_jev_guard_mode && !savedGlobalSixDim.jev_guard_mode) {
      setJevGuardMode(boot.jev_config.default_jev_guard_mode);
    }
  }, [applyTheme, savedGlobalSixDim.jev_guard_mode]);

  // Helper: apply 6-dim parameters cleanly with priority Session (Run) > Project (ProjectMeta) > Global
  const applySixDimInheritance = useCallback(
    (run?: RunRecord | null, projMeta?: ProjectMetaDto | null) => {
      const globalDefaultJev =
        bootstrapRef.current?.jev_config?.default_jev_guard_mode ?? "request_review";
      const nextModel =
        run?.model_id ||
        projMeta?.default_model_id ||
        savedGlobalSixDim.model_id ||
        null;
      const nextSub =
        run?.subagent_model_id ||
        projMeta?.default_subagent_model_id ||
        savedGlobalSixDim.subagent_model_id ||
        null;
      const nextEffort = (run?.effort ||
        projMeta?.default_effort ||
        savedGlobalSixDim.effort ||
        null) as ReasoningEffort | null;
      const nextCtx = (run?.context_tier ||
        projMeta?.default_context_tier ||
        savedGlobalSixDim.context_tier ||
        null) as ContextWindowSize | null;
      const nextMode = (run?.execution_mode ||
        projMeta?.default_mode ||
        savedGlobalSixDim.mode ||
        null) as ExecutionMode | null;
      const nextJev = (run?.jev_guard_mode ||
        projMeta?.default_jev_mode ||
        savedGlobalSixDim.jev_guard_mode ||
        globalDefaultJev) as JevGuardMode;

      if (nextModel) setSelectedModelLabel(nextModel);
      if (nextSub) setSubagent(nextSub);
      if (nextEffort) setReasoningEffort(nextEffort);
      if (nextCtx) setContextBudget(nextCtx);
      if (nextMode) setExecutionMode(nextMode);
      if (nextJev) setJevGuardMode(nextJev);
    },
    [savedGlobalSixDim],
  );

  // Helper: persist 6-dim parameter changes immediately across Global localStorage, ProjectMeta, and Session SQLite
  const persistSixDimChange = useCallback(
    (patch: {
      model_id?: string;
      group?: string;
      subagent_model_id?: string;
      effort?: ReasoningEffort;
      context_tier?: ContextWindowSize;
      mode?: ExecutionMode;
      jev_guard_mode?: JevGuardMode;
    }) => {
      const merged = {
        model_id: patch.model_id ?? selectedModelLabel,
        group: patch.group ?? selectedGroup,
        subagent_model_id: patch.subagent_model_id ?? subagent,
        effort: patch.effort ?? reasoningEffort,
        context_tier: patch.context_tier ?? contextBudget,
        mode: patch.mode ?? executionMode,
        jev_guard_mode: patch.jev_guard_mode ?? jevGuardMode,
      };
      try {
        window.localStorage.setItem("handler.sixdim.global.v061", JSON.stringify(merged));
      } catch {
        // ignore storage errors
      }
      const wsPath = selectedWorkspaceRef.current;
      const rid = selectedRunIdRef.current;
      if (wsPath && rid) {
        void updateSessionModelState({
          workspace_path: wsPath,
          run_id: rid,
          model_id: merged.model_id,
          subagent_model_id: merged.subagent_model_id,
          effort: merged.effort,
          context_tier: merged.context_tier,
          mode: merged.mode,
          jev_guard_mode: merged.jev_guard_mode,
          save_as_project_default: true,
        })
          .then((updatedRun) => {
            setRuns((prev) => prev.map((r) => (r.id === updatedRun.id ? updatedRun : r)));
          })
          .catch(() => {});
      } else if (wsPath) {
        const cached = projectMetaCacheRef.current.get(wsPath);
        const baseMeta: ProjectMetaDto = cached ?? {
          scope: "",
          custom_prompt: "",
          memory_summary: "",
        };
        const nextMeta: ProjectMetaDto = {
          ...baseMeta,
          default_model_id: merged.model_id,
          default_subagent_model_id: merged.subagent_model_id,
          default_effort: merged.effort,
          default_context_tier: merged.context_tier,
          default_mode: merged.mode,
          default_jev_mode: merged.jev_guard_mode,
        };
        projectMetaCacheRef.current.set(wsPath, nextMeta);
        void saveProjectMeta(wsPath, nextMeta).catch(() => {});
      }
    },
    [
      selectedModelLabel,
      selectedGroup,
      subagent,
      reasoningEffort,
      contextBudget,
      executionMode,
      jevGuardMode,
    ],
  );

  const refreshWorkspaceData = useCallback(async (wsPath: string, preferRunId?: string | null) => {
    if (!wsPath) {
      setRuns([]);
      setWorkspaceFiles([]);
      return;
    }
    const seq = ++wsRefreshSeqRef.current;
    if (lastLoadedWsRef.current !== wsPath) {
      lastLoadedWsRef.current = wsPath;
      setRuns([]);
      setWorkspaceFiles([]);
    }
    const [runList, files, projMeta] = await Promise.all([
      listRuns(wsPath).catch(() => [] as RunRecord[]),
      listWorkspaceFiles(wsPath, showHiddenHandlerDirRef.current).catch(
        () => [] as WorkspaceFileDto[],
      ),
      getProjectMeta(wsPath).catch(() => null),
    ]);
    if (projMeta) {
      projectMetaCacheRef.current.set(wsPath, projMeta);
    }
    if (wsRefreshSeqRef.current !== seq) {
      return;
    }
    setRuns(runList);
    setWorkspaceFiles(files);

    const targetRunId =
      preferRunId === null
        ? null
        : preferRunId && runList.some((r) => r.id === preferRunId)
          ? preferRunId
          : runList[0]?.id ?? null;
    const matchedTargetRun = targetRunId
      ? runList.find((r) => r.id === targetRunId) ?? null
      : null;
    applySixDimInheritance(matchedTargetRun, projMeta);

    const budgetMap: Record<ContextWindowSize, number> = {
      "16K": 16384,
      "32K": 32768,
      "64K": 65536,
      "128K": 131072,
      "256K": 262144,
      "512K": 524288,
      "1M": 1048576,
    };
    const maxCtx = budgetMap[contextBudget] ?? 262144;

    if (targetRunId) {
      setSelectedRunId(targetRunId);
      const [g, cp, usage, obs] = await Promise.all([
        getGraph(wsPath, targetRunId).catch(() => null),
        getCapabilityCheckpoint(wsPath, targetRunId).catch(() => null),
        getRunContextUsage(wsPath, targetRunId, maxCtx).catch(() => null),
        getRunObservability(wsPath, targetRunId).catch(() => null),
      ]);
      if (wsRefreshSeqRef.current !== seq || selectedWorkspaceRef.current !== wsPath) return;
      setGraph(g);
      setCheckpoint(cp);
      setContextUsage(usage);
      setSessionCapabilities(obs?.capabilities ?? []);
      setExecutionSteps(obs?.steps ?? []);
    } else {
      setSelectedRunId(null);
      setGraph(null);
      setCheckpoint(null);
      setContextUsage(null);
      setSessionCapabilities([]);
      setExecutionSteps([]);
    }
  }, [contextBudget, applySixDimInheritance]);

  useEffect(() => {
    void refreshBootstrap().finally(() => {
      void signalFrontendReady();
    });
  }, []);

  useEffect(() => {
    if (selectedWorkspace) {
      // Evict stale graph & checkpoint state when switching workspaces to keep memory minimal.
      setGraph(null);
      setCheckpoint(null);
      void refreshWorkspaceData(selectedWorkspace, selectedRunId);
    }
  }, [selectedWorkspace]);

  useEffect(() => {
    if (!selectedWorkspace || !selectedRunId) return;
    const budgetMap: Record<ContextWindowSize, number> = {
      "16K": 16384,
      "32K": 32768,
      "64K": 65536,
      "128K": 131072,
      "256K": 262144,
      "512K": 524288,
      "1M": 1048576,
    };
    const maxCtx = budgetMap[contextBudget] ?? 262144;
    void getRunContextUsage(selectedWorkspace, selectedRunId, maxCtx)
      .then(setContextUsage)
      .catch(() => {});
  }, [selectedWorkspace, selectedRunId, contextBudget]);

  const refreshActiveGraph = useCallback(async () => {
    if (!selectedWorkspace || !selectedRunId) return;
    const budgetMap: Record<ContextWindowSize, number> = {
      "16K": 16384,
      "32K": 32768,
      "64K": 65536,
      "128K": 131072,
      "256K": 262144,
      "512K": 524288,
      "1M": 1048576,
    };
    const maxCtx = budgetMap[contextBudget] ?? 262144;
    const now = Date.now();
    const shouldRefreshFiles = now - lastFilesRefreshAtRef.current >= 4000;
    if (shouldRefreshFiles) {
      lastFilesRefreshAtRef.current = now;
    }
    const [g, cp, files, usage, obs] = await Promise.all([
      getGraph(selectedWorkspace, selectedRunId).catch(() => null),
      getCapabilityCheckpoint(selectedWorkspace, selectedRunId).catch(() => null),
      shouldRefreshFiles
        ? listWorkspaceFiles(selectedWorkspace, showHiddenHandlerDirRef.current).catch(
            () => null,
          )
        : Promise.resolve(null),
      getRunContextUsage(selectedWorkspace, selectedRunId, maxCtx).catch(() => null),
      getRunObservability(selectedWorkspace, selectedRunId).catch(() => null),
    ]);
    if (selectedWorkspaceRef.current !== selectedWorkspace || selectedRunIdRef.current !== selectedRunId) return;
    setGraph(g);
    setCheckpoint(cp);
    if (files !== null) {
      setWorkspaceFiles(files);
    }
    setContextUsage(usage);
    if (obs) {
      setSessionCapabilities(obs.capabilities);
      setExecutionSteps(obs.steps);
    }
  }, [selectedWorkspace, selectedRunId, contextBudget]);

  useEffect(() => {
    refreshActiveGraphRef.current = refreshActiveGraph;
  }, [refreshActiveGraph]);

  useEffect(() => {
    appendLogRef.current = appendLog;
  }, [appendLog]);

  useEffect(() => {
    try {
      window.localStorage.setItem("handler.layout.sidebarWidth", String(sidebarWidth));
    } catch {
      // ignore storage errors
    }
  }, [sidebarWidth]);

  useEffect(() => {
    try {
      window.localStorage.setItem(
        "handler.layout.rightDrawerWidth",
        String(rightDrawerWidth),
      );
    } catch {
      // ignore storage errors
    }
  }, [rightDrawerWidth]);

  // v0.9.14: Opening the right drawer NEVER forces the left sidebar to collapse;
  // bottom PTY terminal still auto-folds cleanly on management surfaces.
  const prevBottomTerminalBeforeMgmtRef = useRef<boolean | null>(null);

  useEffect(() => {
    const isManagementSurface =
      surface === "agents" || surface === "arsenal" || surface === "kb" || surface === "settings";
    if (isManagementSurface) {
      if (bottomTerminalOpen) {
        prevBottomTerminalBeforeMgmtRef.current = true;
        setBottomTerminalOpen(false);
      }
    } else if (surface === "task" || surface === "hosts") {
      if (prevBottomTerminalBeforeMgmtRef.current) {
        prevBottomTerminalBeforeMgmtRef.current = null;
        setBottomTerminalOpen(true);
      }
    }
  }, [surface]);

  const startLeftSidebarResize = useCallback(
    (e: React.PointerEvent<HTMLDivElement>) => {
      e.preventDefault();
      try {
        e.currentTarget.setPointerCapture(e.pointerId);
      } catch {
        // ignore if unsupported
      }
      const asideEl = sidebarAsideRef.current;
      const startX = e.clientX;
      const startWidth = Math.round(asideEl?.getBoundingClientRect().width || sidebarWidth);
      let latestWidth = startWidth;
      let rafId = 0;
      if (asideEl) {
        asideEl.style.width = `${startWidth}px`;
      }
      setResizingLeft(true);
      document.body.classList.add("is-resizing-panel");

      const onMove = (ev: PointerEvent) => {
        const maxLeft = Math.min(420, Math.max(200, window.innerWidth - 480));
        latestWidth = Math.round(
          Math.max(200, Math.min(maxLeft, startWidth + (ev.clientX - startX))),
        );
        if (sidebarAsideRef.current) {
          sidebarAsideRef.current.style.width = `${latestWidth}px`;
        }
        if (!rafId) {
          rafId = window.requestAnimationFrame(() => {
            rafId = 0;
            setSidebarWidth(latestWidth);
          });
        }
      };

      const cleanup = () => {
        if (rafId) {
          window.cancelAnimationFrame(rafId);
          rafId = 0;
        }
        if (sidebarAsideRef.current) {
          sidebarAsideRef.current.style.width = `${latestWidth}px`;
        }
        document.body.classList.remove("is-resizing-panel");
        setSidebarWidth(latestWidth);
        setResizingLeft(false);
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", cleanup);
        window.removeEventListener("pointercancel", cleanup);
      };

      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", cleanup);
      window.addEventListener("pointercancel", cleanup);
    },
    [sidebarWidth],
  );

  // Global Ctrl+K Search Shortcut
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setSearchOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  // Subscribe once to Tauri Graph / Swarm / TaskStream / Context / Team / Update Events
  useEffect(() => {
    let disposed = false;
    const unlisteners: (() => void)[] = [];

    const register = (promise: Promise<() => void>) => {
      void promise.then((fn) => {
        if (disposed) {
          fn();
        } else {
          unlisteners.push(fn);
        }
      });
    };

    register(
      subscribeGraphEvents((ev) => {
        appendLogRef.current("graph", `Graph: ${ev.event}`, JSON.stringify(ev));
        // Filter by active run_id if present, and debounce 350ms to prevent 5-way IPC storms
        const evRunId = (ev as { run_id?: string }).run_id;
        if (evRunId && selectedRunIdRef.current && evRunId !== selectedRunIdRef.current) {
          return;
        }
        if (graphRefreshTimerRef.current !== null) {
          window.clearTimeout(graphRefreshTimerRef.current);
        }
        graphRefreshTimerRef.current = window.setTimeout(() => {
          graphRefreshTimerRef.current = null;
          void refreshActiveGraphRef.current();
        }, 350);
      }),
    );

    register(
      subscribeSwarmEvents((ev) => {
        if (ev.event === "worker_output") {
          setTerminalOutput((prev) => `${prev}\n${ev.chunk}`.slice(-12000));
        } else {
          appendLogRef.current("swarm", `Swarm: ${ev.event}`, JSON.stringify(ev));
        }
      }),
    );

    register(
      subscribeTaskStreamEvents((ev) => {
        const rid = ev.run_id?.trim();
        if (!rid) return;
        const eid = ev.event_id?.trim();
        if (eid) {
          let seen = streamEventIdsByRunRef.current.get(rid);
          if (!seen) {
            seen = new Set();
            streamEventIdsByRunRef.current.set(rid, seen);
          }
          if (seen.has(eid)) {
            return;
          }
          seen.add(eid);
          // Bounded ring eviction: never leak unbounded event IDs during long Swarm runs
          if (seen.size > 2048) {
            const firstKey = seen.values().next().value;
            if (firstKey !== undefined) seen.delete(firstKey);
          }
        }
        setLiveStreamsByRunId((prev) => {
          const cur: LiveRunStreamState = prev[rid] ?? {
            running: true,
            events: [],
            optimisticMessages: [],
            basePersistedCount: 0,
          };
          let nextEvents: TaskStreamEvent[];
          if (ev.event === "thought_delta") {
            const last = cur.events[cur.events.length - 1];
            if (last && last.event === "thought_delta" && last.run_id === ev.run_id) {
              const merged = {
                ...last,
                text: last.text + ev.text,
                elapsed_ms: Math.max(last.elapsed_ms, ev.elapsed_ms),
              };
              nextEvents = [...cur.events.slice(0, -1), merged];
            } else {
              nextEvents = [...cur.events.slice(-449), ev];
            }
          } else if (ev.event === "content_delta") {
            const last = cur.events[cur.events.length - 1];
            if (last && last.event === "content_delta" && last.run_id === ev.run_id) {
              const merged = {
                ...last,
                text: last.text + ev.text,
              };
              nextEvents = [...cur.events.slice(0, -1), merged];
            } else {
              nextEvents = [...cur.events, ev];
            }
          } else {
            nextEvents = [...cur.events, ev];
          }
          return {
            ...prev,
            [rid]: {
              ...cur,
              events: nextEvents,
            },
          };
        });
      }),
    );

    register(
      subscribeContextUpdated((usage) => {
        if (!selectedRunIdRef.current || usage.run_id === selectedRunIdRef.current) {
          setContextUsage(usage);
        }
      }),
    );

    register(
      subscribeSubagentsUpdated((payload) => {
        const activeRid = selectedRunIdRef.current;
        if (!activeRid || payload.run_id === activeRid) {
          void listSubagents(activeRid ?? payload.run_id)
            .then((rows) => {
              if (!selectedRunIdRef.current || selectedRunIdRef.current === (activeRid ?? payload.run_id)) {
                setSubagents(rows);
              }
            })
            .catch(() => {});
        }
      }),
    );

    register(
      subscribeBackgroundTasksUpdated((payload) => {
        const activeRid = selectedRunIdRef.current;
        if (activeRid && payload.run_id === activeRid) {
          setRunBackgroundTasks(payload.tasks);
        }
      }),
    );

    register(
      subscribeUserInjectionUpdated((payload) => {
        const activeRid = selectedRunIdRef.current;
        if (activeRid && payload.run_id === activeRid) {
          setPendingInjections(payload.pending);
        }
      }),
    );

    register(
      subscribeRunWorkspaceBound((ev) => {
        const wsPath = ev.workspace_path?.trim();
        const rid = ev.run_id?.trim();
        if (!wsPath || !rid) return;
        setOpenTabs((prev) =>
          prev.map((t) =>
            t.runId === rid
              ? {
                  ...t,
                  workspacePath: wsPath,
                  label: ev.title ? ev.title.slice(0, 18) : t.label,
                }
              : t,
          ),
        );
        setBootstrap((prev) => {
          if (!prev) return prev;
          const nextStandalone = (prev.standalone_runs ?? []).map((it) =>
            it.run.id === rid
              ? {
                  ...it,
                  workspace_path: wsPath,
                  run: ev.title ? { ...it.run, title: ev.title } : it.run,
                }
              : it,
          );
          return { ...prev, standalone_runs: nextStandalone };
        });
        if (selectedRunIdRef.current === rid) {
          selectedWorkspaceRef.current = wsPath;
          lastLoadedWsRef.current = wsPath;
          setSelectedWorkspace(wsPath);
          void listWorkspaceFiles(wsPath, showHiddenHandlerDirRef.current)
            .then((files) => {
              if (selectedWorkspaceRef.current === wsPath) {
                setWorkspaceFiles(files);
              }
            })
            .catch(() => {});
        }
      }),
    );

    register(
      subscribeWorkspacesUpdated(() => {
        void refreshBootstrap();
      }),
    );

    register(
      subscribeCliFocusSession((ev) => {
        void refreshBootstrap();
        const wsPath = ev.workspace_path?.trim();
        const rid = ev.run_id?.trim();
        if (wsPath) {
          setSelectedWorkspace(wsPath);
          setSurface(rid ? "task" : "project");
          void listRuns(wsPath).then(setRuns).catch(() => {});
          if (rid) {
            setSelectedRunId(rid);
            void listChatMessages(wsPath, rid).then(setChatMessages).catch(() => {});
          }
        } else if (rid) {
          setSelectedRunId(rid);
          setSurface("task");
        }
      }),
    );

    register(
      subscribeRunsUpdated((ev) => {
        const wsPath = ev.workspace_path?.trim();
        const rid = ev.run_id?.trim();
        if (rid && typeof ev.running === "boolean") {
          if (!ev.running) {
            setStoppingRunIds((prev) => {
              if (!prev.has(rid)) return prev;
              const next = new Set(prev);
              next.delete(rid);
              return next;
            });
          }
          setLiveStreamsByRunId((prev) => {
            const cur = prev[rid];
            if (!ev.running) {
              if (!cur) return prev;
              return {
                ...prev,
                [rid]: { ...cur, running: false },
              };
            }
            return {
              ...prev,
              [rid]: cur
                ? { ...cur, running: true }
                : {
                    running: true,
                    events: [],
                    optimisticMessages: [],
                    basePersistedCount: 0,
                  },
            };
          });
        }
        const curWs = selectedWorkspaceRef.current;
        if (
          wsPath &&
          curWs &&
          wsPath.replace(/\\/g, "/").toLowerCase() ===
            curWs.replace(/\\/g, "/").toLowerCase()
        ) {
          void listRuns(curWs).then(setRuns).catch(() => {});
          void listWorkspaceFiles(curWs, showHiddenHandlerDirRef.current)
            .then(setWorkspaceFiles)
            .catch(() => {});
          if (rid && selectedRunIdRef.current === rid && !ev.running) {
            void listChatMessages(curWs, rid).then(setChatMessages).catch(() => {});
            void refreshActiveGraphRef.current?.();
          }
        }
      }),
    );

    register(
      subscribeTeamEvents((env) => {
        appendLogRef.current(
          "team",
          `Team [seq=${env.seq}] ${env.actor}`,
          JSON.stringify(env.event),
        );
        void getTeamStatus().then((st) => {
          setBootstrap((prev) => (prev ? { ...prev, team_status: st } : prev));
        });
        void refreshActiveGraphRef.current();
      }),
    );

    register(
      subscribeArsenalUpdated(() => {
        void getBootstrapState()
          .then((boot) => mergeBootstrapPreservingStandalone(boot))
          .catch(() => {});
      }),
    );

    register(
      subscribeUpdateProgress((ev) => {
        if (ev.status === "completed") {
          setUpdateDownloadProgress(null);
        } else {
          setUpdateDownloadProgress(ev);
        }
      }),
    );

    register(
      subscribeSecurityAlerts((ev) => {
        setSecurityAlerts((prev) => {
          // Deduplicate by (run_id, target_host, layer); resolution receipts clear pending L3 prompts
          const hostKey = (ev.target_host || "").toLowerCase();
          const withoutDup = prev.filter((x) => {
            if (x.id === ev.id) return false;
            if (
              hostKey &&
              (x.target_host || "").toLowerCase() === hostKey &&
              x.run_id === ev.run_id &&
              (x.layer === ev.layer ||
                (ev.layer === "L3_RESOLVED" && x.layer === "L3_HONEYPOT"))
            ) {
              return false;
            }
            return true;
          });
          if (ev.layer === "L3_RESOLVED") {
            return withoutDup;
          }
          return [...withoutDup, ev].slice(-8);
        });
        appendLogRef.current("info", `[${ev.layer}] ${ev.title}`, ev.detail);
      }),
    );

    register(
      subscribePermissionRequested((ev) => {
        setGlobalPendingPermissions((prev) =>
          prev.some((p) => p.request_id === ev.request_id) ? prev : [...prev, ev],
        );
        window.setTimeout(() => {
          setGlobalPendingPermissions((prev) =>
            prev.filter((p) => p.request_id !== ev.request_id),
          );
        }, 121_000);
      }),
    );

    return () => {
      disposed = true;
      for (const un of unlisteners) {
        un();
      }
    };
  }, []);

  const openTaskSurface = useCallback(
    async (wsPath: string, runId: string, label?: string, runHint?: RunRecord | null) => {
      const cachedDraft = runDraftsRef.current.get(runId);
      const matchedRun =
        runHint ??
        runsRef.current.find((r) => r.id === runId) ??
        bootstrapRef.current?.standalone_runs?.find((s) => s.run.id === runId)?.run;
      const nextTarget = cachedDraft?.target ?? "";
      const nextGoal = cachedDraft?.goal ?? "";
      const nextPrompt = cachedDraft?.prompt ?? "";
      runDraftsRef.current.set(runId, {
        target: nextTarget,
        goal: nextGoal,
        prompt: nextPrompt,
      });

      // Sync Sidebar project drilldown vs standalone view when switching across project/standalone tabs
      const isStandaloneTarget =
        !wsPath ||
        Boolean(
          bootstrapRef.current?.standalone_runs?.some(
            (s) => s.run.id === runId || (wsPath && s.workspace_path === wsPath),
          ),
        ) ||
        Boolean(
          bootstrapRef.current?.workspaces?.find((w) => w.path === wsPath)?.is_standalone,
        );
      if (isStandaloneTarget) {
        setDrilledProjectPath(null);
      } else {
        setDrilledProjectPath(wsPath);
        if (lastLoadedWsRef.current !== wsPath) {
          void listRuns(wsPath)
            .then((nextRuns) => {
              if (selectedWorkspaceRef.current === wsPath) {
                setRuns(nextRuns);
              }
            })
            .catch(() => {});
        }
      }

      // Synchronously update refs & bump sequence so concurrent effects never wipe standalone files
      selectedWorkspaceRef.current = wsPath;
      selectedRunIdRef.current = runId;
      const openSeq = ++wsRefreshSeqRef.current;
      if (lastLoadedWsRef.current !== wsPath) {
        lastLoadedWsRef.current = wsPath;
      }

      setSelectedWorkspace(wsPath);
      setSelectedRunId(runId);
      setTarget(nextTarget);
      setGoal(nextGoal);
      setGoalModeEnabled(false);
      setPrompt(nextPrompt);
      setSurface("task");
      setOpenTabs((prev) => {
        const nextLabel =
          label ||
          matchedRun?.title?.trim() ||
          matchedRun?.goal?.slice(0, 18) ||
          runId.slice(0, 14);
        if (prev.some((t) => t.runId === runId)) {
          return prev.map((t) =>
            t.runId === runId
              ? {
                  ...t,
                  workspacePath: wsPath || t.workspacePath,
                  label: label ? nextLabel : t.label,
                }
              : t,
          );
        }
        return [
          ...prev,
          {
            id: runId,
            runId,
            workspacePath: wsPath,
            label: nextLabel,
          },
        ];
      });
      setActiveTabId(runId);
      if (!wsPath) {
        setGraph(null);
        setCheckpoint(null);
        setContextUsage(null);
        setChatMessages([]);
        return;
      }
      const budgetMap: Record<ContextWindowSize, number> = {
        "16K": 16384,
        "32K": 32768,
        "64K": 65536,
        "128K": 131072,
        "256K": 262144,
        "512K": 524288,
        "1M": 1048576,
      };
      const maxCtx = budgetMap[contextBudget] ?? 262144;
      const [g, cp, usage, msgs, files, obs, projMeta] = await Promise.all([
        getGraph(wsPath, runId).catch(() => null),
        getCapabilityCheckpoint(wsPath, runId).catch(() => null),
        getRunContextUsage(wsPath, runId, maxCtx).catch(() => null),
        listChatMessages(wsPath, runId).catch(() => [] as ChatMessageRecord[]),
        wsPath
          ? listWorkspaceFiles(wsPath, showHiddenHandlerDirRef.current).catch(
              () => [] as WorkspaceFileDto[],
            )
          : Promise.resolve([] as WorkspaceFileDto[]),
        getRunObservability(wsPath, runId).catch(() => null),
        getProjectMeta(wsPath).catch(() => null),
      ]);
      if (selectedWorkspaceRef.current !== wsPath || selectedRunIdRef.current !== runId) {
        return;
      }
      if (projMeta) {
        projectMetaCacheRef.current.set(wsPath, projMeta);
      }
      applySixDimInheritance(g?.run ?? matchedRun ?? null, projMeta);
      setGraph(g);
      setCheckpoint(cp);
      setContextUsage(usage);
      setChatMessages(msgs);
      setSessionCapabilities(obs?.capabilities ?? []);
      setExecutionSteps(obs?.steps ?? []);
      if (wsPath && selectedWorkspaceRef.current === wsPath && wsRefreshSeqRef.current === openSeq) {
        lastLoadedWsRef.current = wsPath;
        setWorkspaceFiles(files);
      }
    },
    [contextBudget, applySixDimInheritance],
  );

  const handleCompactContext = useCallback(async () => {
    if (!selectedWorkspace || !selectedRunId) {
      pushToast("当前无活跃任务图谱可压缩");
      return;
    }
    const budgetMap: Record<ContextWindowSize, number> = {
      "16K": 16384,
      "32K": 32768,
      "64K": 65536,
      "128K": 131072,
      "256K": 262144,
      "512K": 524288,
      "1M": 1048576,
    };
    const maxCtx = budgetMap[contextBudget] ?? 262144;
    setCompactingContext(true);
    try {
      const res = await compactRunContext(selectedWorkspace, selectedRunId, maxCtx);
      setContextUsage(res.usage);
      const beforePct = Math.round(
        (res.anchor.before_tokens / Math.max(1, res.usage.max_ctx)) * 100,
      );
      const afterPct = Math.round(res.usage.usage_ratio * 100);
      pushToast(
        `已完成图谱锚定无损压缩 (${beforePct}% → ${afterPct}%)：保留 ${res.anchor.preserved_confirmed_ids.length} 条 Confirmed 战果与 ${res.anchor.preserved_capability_ids.length} 项能力`,
      );
    } catch (e) {
      pushToast(`压缩上下文失败: ${String(e)}`);
    } finally {
      setCompactingContext(false);
    }
  }, [selectedWorkspace, selectedRunId, contextBudget, pushToast]);

  const handleToggleShowHiddenHandlerDir = useCallback(() => {
    setShowHiddenHandlerDir((prev) => {
      const next = !prev;
      showHiddenHandlerDirRef.current = next;
      const ws = selectedWorkspaceRef.current;
      if (ws) {
        void listWorkspaceFiles(ws, next)
          .then(setWorkspaceFiles)
          .catch(() => {});
      }
      return next;
    });
  }, []);

  const handleHoneypotAlertAction = useCallback(
    async (alert: SecurityAlertEvent, action: HoneypotActionKind) => {
      const ws = alert.workspace_path || selectedWorkspace;
      const assetId = alert.asset_id || alert.target_host || alert.id;
      try {
        await honeypotAction(ws, assetId, action, alert.run_id || selectedRunId);
      } catch (e) {
        pushToast(`蜜罐处置同步失败: ${String(e)}`);
        return;
      }
      const hostKey = (alert.target_host || "").toLowerCase();
      setSecurityAlerts((prev) =>
        prev.filter((x) => {
          if (x.id === alert.id) return false;
          if (
            hostKey &&
            (x.target_host || "").toLowerCase() === hostKey &&
            x.run_id === alert.run_id
          ) {
            return false;
          }
          return true;
        }),
      );
      pushToast(
        action === "confirm_skip"
          ? "已确认跳过疑似蜜罐路径，并在全局态势图标注「疑似蜜罐」"
          : "已解除暂停，强制继续探测该目标",
      );
    },
    [selectedWorkspace, selectedRunId, pushToast],
  );

  useEffect(() => {
    const onShortcut = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === ",") {
        e.preventDefault();
        setSettingsModalSection("general_concurrency");
        setSettingsModalOpen(true);
      }
    };
    window.addEventListener("keydown", onShortcut);
    return () => window.removeEventListener("keydown", onShortcut);
  }, []);

  const handleTogglePinProject = useCallback((wsPath: string) => {
    setPinnedProjectPaths((prev) => {
      const next = prev.includes(wsPath)
        ? prev.filter((p) => p !== wsPath)
        : [wsPath, ...prev];
      try {
        localStorage.setItem("handler.pinnedProjects.v091", JSON.stringify(next));
      } catch {
        // ignore
      }
      return next;
    });
  }, []);

  const handleExecuteSlashCommand = useCallback(
    async (rawCommand: string) => {
      const trimmed = rawCommand.trim();
      const match = trimmed.match(
        /^\/(find-skill|context|goal|compact|plan|btw|teamwork|mcp|report)(?:\s+([\s\S]*))?$/i,
      );
      if (!match) return;
      const cmd = match[1].toLowerCase();
      const arg = (match[2] || "").trim();

      if (cmd === "compact") {
        await handleCompactContext();
        return;
      }

      if (cmd === "find-skill") {
        try {
          const res = await v080Rpc<{ total: number; skills: Array<{ slug: string; summary: string; source: string }> }>(
            "skills/catalog",
            arg ? { query: arg, limit: 20 } : { limit: 20 },
          );
          const count = res?.skills?.length ?? 0;
          if (count === 0) {
            pushToast(`未找到匹配「${arg}」的真实技能`);
          } else {
            const top = res.skills.slice(0, 3).map((s) => `/${s.slug}`).join("、");
            pushToast(`匹配到 ${res.total ?? count} 个真实技能：${top}…（按 Ctrl+K 查看完整列表）`);
            setSearchOpen(true);
          }
        } catch (err) {
          pushToast(`检索技能失败: ${String(err)}`);
        }
        return;
      }

      if (cmd === "context") {
        try {
          const snap = await v080Rpc<{
            static_prefix_sha256: string;
            static_estimated_tokens: number;
            dynamic_estimated_tokens: number;
            cache_break_detected: boolean;
            sections: Array<{ name: string; cache_policy: string; estimated_tokens: number }>;
          }>("context/inspect", { thread_id: selectedRunId || "default" });
          pushToast(
            `Prompt Runtime (6-Layer) | static=${snap.static_estimated_tokens} tok | dynamic=${snap.dynamic_estimated_tokens} tok | sha256=${snap.static_prefix_sha256.slice(0, 10)} | cache_break=${snap.cache_break_detected}`,
          );
        } catch (err) {
          pushToast(`读取 /context 失败: ${String(err)}`);
        }
        return;
      }

      if (cmd === "plan") {
        setPlanFirstActive(true);
        pushToast("已开启 /plan 模式：发送任务时将先输出分步攻防计划，确认后再执行");
        if (arg) {
          setPrompt(arg);
        }
        return;
      }

      if (cmd === "teamwork") {
        setExecutionMode("swarm");
        persistSixDimChange({ mode: "swarm" });
        pushToast("已通过 /teamwork 切换为多智能体协同军团（Cluster / Swarm）模式");
        if (arg) {
          setPrompt(arg);
        }
        return;
      }

      if (cmd === "btw") {
        if (!arg) {
          pushToast("用法：/btw <问题>（快速旁路提问，不中断当前主任务）");
          return;
        }
        try {
          const res = await executeSlashCommand({
            workspacePath: selectedWorkspace,
            runId: selectedRunId,
            rawCommand: trimmed,
            target,
            goal,
            modelLabel: selectedModelLabel,
            groupName: selectedGroup,
          });
          setBtwBanner({
            question: arg,
            answer: res.btw_answer || res.message || "已收到旁路回复",
          });
        } catch (e) {
          pushToast(`/btw 执行失败: ${String(e)}`);
        }
        return;
      }

      if (cmd === "mcp") {
        if (!arg) {
          pushToast("用法：/mcp <名称>（如 /mcp kali_tools，按需渐进挂载 MCP 工具）");
          return;
        }
        try {
          if (selectedRunId) {
            const mounted = await mountSessionMcp(
              selectedRunId,
              arg,
              selectedWorkspace || null,
            );
            setMountedMcpServers(mounted.mounted_servers);
            pushToast(
              `已按需挂载 MCP「${mounted.server_name}」(${mounted.tools.length} 个工具)`,
            );
          } else {
            const res = await executeSlashCommand({
              workspacePath: selectedWorkspace,
              runId: null,
              rawCommand: trimmed,
              target,
              goal,
              modelLabel: selectedModelLabel,
              groupName: selectedGroup,
            });
            const srv = res.mounted_mcp_server || arg;
            setMountedMcpServers((prev) =>
              prev.includes(srv) ? prev : [...prev, srv],
            );
            pushToast(res.message || `已预约挂载 MCP 服务「${srv}」`);
          }
        } catch (e) {
          pushToast(`挂载 MCP 失败: ${String(e)}`);
        }
        return;
      }

      if (cmd === "goal") {
        setGoalModeEnabled(true);
        try {
          const res = await executeSlashCommand({
            workspacePath: selectedWorkspace,
            runId: selectedRunId,
            rawCommand: trimmed,
            target,
            goal: arg || goal,
            modelLabel: selectedModelLabel,
            groupName: selectedGroup,
          });
          if (res.synced_goal_text) {
            setGoal(res.synced_goal_text);
          }
          pushToast(
            res.message || "已激活 /goal 目标模式，发送后将持续自主推进",
          );
        } catch {
          pushToast("已激活 /goal 目标模式");
        }
        return;
      }

      if (cmd === "report") {
        try {
          const res = await executeSlashCommand({
            workspacePath: selectedWorkspace,
            runId: selectedRunId,
            rawCommand: trimmed,
            target,
            goal,
            modelLabel: selectedModelLabel,
            groupName: selectedGroup,
          });
          if (selectedWorkspace) {
            void listWorkspaceFiles(selectedWorkspace, showHiddenHandlerDirRef.current)
              .then(setWorkspaceFiles)
              .catch(() => {});
          }
          const outPath = res.report?.report_path || res.writeup?.writeup_path;
          pushToast(
            outPath
              ? `已生成报告: ${outPath}`
              : res.message || "已触发报告生成器",
          );
        } catch (e) {
          pushToast(`生成报告失败: ${String(e)}`);
        }
      }
    },
    [
      handleCompactContext,
      selectedWorkspace,
      selectedRunId,
      target,
      goal,
      selectedModelLabel,
      selectedGroup,
      persistSixDimChange,
      pushToast,
    ],
  );

  const handleLaunch = async (
    attachments?: import("./types/handler").ChatAttachmentItem[],
    overridePrompt?: string,
  ) => {
    const hasAttachments = Boolean(attachments && attachments.length > 0);
    const livePrompt = overridePrompt !== undefined ? overridePrompt : promptRef.current;
    if (!bootstrap || (!livePrompt.trim() && !hasAttachments)) return;
    const trimmedPrompt =
      livePrompt.trim() ||
      `请分析附带的 ${attachments!.length} 个文件：${attachments!.map((a) => a.name).join(", ")}`;
    // v0.9.0: `/btw <question>` bypasses main-thread queue & opens zero-pollution Side Chat immediately
    if (/^\/btw(\s|$)/i.test(trimmedPrompt)) {
      const sideQ = trimmedPrompt.replace(/^\/btw\s*/i, "").trim();
      setPrompt("");
      setRightDrawerOpen(true);
      setDrawerTab("side_chat");
      if (sideQ) {
        setPendingSideChatQuestion(sideQ);
      }
      pushToast("已切换至 /btw 侧聊伴随（不中断主线 · 0 上下文污染）");
      return;
    }
    const continueExistingRun = Boolean(
      surface === "task" && selectedRunId && selectedWorkspace,
    );
    const activeRunId = continueExistingRun ? selectedRunId : null;
    if (
      activeRunId &&
      (launchingRunIdsRef.current.has(activeRunId) || liveStreamsByRunId[activeRunId]?.running)
    ) {
      await handleInjectMessage();
      return;
    }
    const effectiveRunId =
      activeRunId ??
      `run_${Date.now().toString(36)}_${Math.random().toString(16).slice(2, 8)}`;
    if (launchingRunIdsRef.current.has(effectiveRunId)) return;
    launchingRunIdsRef.current.add(effectiveRunId);
    const effectiveWsPath = continueExistingRun ? selectedWorkspace : selectedWorkspace;
    const draftTarget = target.trim();
    const draftGoal = goal.trim();
    const isExplicitSlashGoal = /^\/goal(\s|$)/i.test(trimmedPrompt);
    const goalAutoActive = goalModeEnabled || isExplicitSlashGoal;
    const effectiveGoal = goalAutoActive ? draftGoal || trimmedPrompt.slice(0, 80) : draftGoal;
    const displayLabel = effectiveGoal || trimmedPrompt.slice(0, 80);
    const usePlanFirst = planFirstActive;
    if (usePlanFirst) setPlanFirstActive(false);

    runDraftsRef.current.set(effectiveRunId, {
      target: draftTarget,
      goal: draftGoal,
      prompt: "",
    });
    streamEventIdsByRunRef.current.set(effectiveRunId, new Set());

    const optimisticUserMsg: ChatMessageRecord = {
      id: `optimistic_user_${Date.now()}_${Math.random().toString(16).slice(2, 6)}`,
      run_id: effectiveRunId,
      role: "user",
      content: trimmedPrompt,
      attachments_json:
        attachments && attachments.length > 0 ? JSON.stringify(attachments) : null,
      created_at: new Date().toISOString(),
    };
    const basePersistedCount = continueExistingRun ? chatMessages.length : 0;

    setLiveStreamsByRunId((prev) => ({
      ...prev,
      [effectiveRunId]: {
        running: true,
        events: [],
        optimisticMessages: [optimisticUserMsg],
        basePersistedCount,
      },
    }));

    setPrompt("");
    setTerminalOutput("");
    if (!continueExistingRun) {
      selectedRunIdRef.current = effectiveRunId;
      setSelectedRunId(effectiveRunId);
      setChatMessages([]);
      setGraph(null);
      setContextUsage(null);
      const tabLabel = displayLabel.slice(0, 18) || effectiveRunId.slice(0, 14);
      setOpenTabs((prev) =>
        prev.some((t) => t.runId === effectiveRunId)
          ? prev
          : [
              ...prev,
              {
                id: effectiveRunId,
                runId: effectiveRunId,
                workspacePath: effectiveWsPath,
                label: tabLabel,
              },
            ],
      );
      setActiveTabId(effectiveRunId);
      // Optimistically insert standalone task into Sidebar immediately so it never disappears while running
      if (!effectiveWsPath) {
        const optimisticStandaloneRun: RunRecord = {
          id: effectiveRunId,
          target: draftTarget || displayLabel,
          goal: effectiveGoal,
          title: displayLabel.slice(0, 48),
          mode: bootstrap.runtime_mode,
          status: "running",
          model_profile: selectedModelLabel,
          created_at: new Date().toISOString(),
          pinned: false,
          sort_order: 0,
        };
        setBootstrap((prev) => {
          if (!prev) return prev;
          const existing = prev.standalone_runs ?? [];
          if (existing.some((it) => it.run.id === effectiveRunId)) return prev;
          return {
            ...prev,
            standalone_runs: [
              { run: optimisticStandaloneRun, workspace_path: "" },
              ...existing,
            ],
          };
        });
      }
    }
    setSurface("task");

    const tier =
      contextBudget === "1M"
        ? "tier5"
        : contextBudget === "512K"
          ? "tier4"
          : contextBudget === "256K"
            ? "tier3"
            : contextBudget === "128K" || contextBudget === "64K"
              ? "tier2"
              : "tier1";
    try {
      const res = await launchTask({
        workspace_path: effectiveWsPath,
        run_id: activeRunId,
        target: draftTarget,
        goal: effectiveGoal,
        prompt: trimmedPrompt,
        group_name: selectedGroup,
        tier,
        simulate: false,
        execution_mode: executionMode,
        reasoning_effort: reasoningEffort,
        subagent:
          executionMode === "master_worker" || executionMode === "swarm"
            ? subagent
            : null,
        context_budget: contextBudget,
        is_standalone: !effectiveWsPath,
        client_run_id: continueExistingRun ? null : effectiveRunId,
        model_label: selectedModelLabel,
        host_env: selectedHostEnv,
        jev_guard_mode: jevGuardMode,
        attachments: attachments ?? [],
        goal_auto_active: goalAutoActive,
        mounted_mcp_servers: mountedMcpServers,
        plan_first: usePlanFirst,
      });
      if (!effectiveWsPath) {
        tagStandaloneRunAppMode(res.run_id, topAppMode);
      }
      await refreshBootstrap();
      const resolvedLabel = (res.title || displayLabel).slice(0, 18);
      setOpenTabs((prev) =>
        prev.map((t) =>
          t.runId === res.run_id
            ? { ...t, workspacePath: res.workspace_path, label: resolvedLabel }
            : t,
        ),
      );
      if (selectedRunIdRef.current === res.run_id) {
        setSelectedWorkspace(res.workspace_path);
        await refreshWorkspaceData(res.workspace_path, res.run_id);
        await openTaskSurface(res.workspace_path, res.run_id, resolvedLabel);
      }
      setLiveStreamsByRunId((prev) => {
        const cur = prev[res.run_id];
        if (!cur) return prev;
        return {
          ...prev,
          [res.run_id]: {
            running: false,
            events: [],
            optimisticMessages: [],
            basePersistedCount: 0,
          },
        };
      });
      if (selectedRunIdRef.current === res.run_id) {
        setPendingInjections([]);
      }
    } catch (e) {
      pushToast(`执行失败: ${String(e)}`);
      appendLog("error", "Launch Error", String(e));
      const errMsg: ChatMessageRecord = {
        id: `err_${Date.now()}`,
        run_id: effectiveRunId,
        role: "assistant",
        content: `⚠️ 执行出错：\`${String(e)}\``,
        created_at: new Date().toISOString(),
      };
      setBootstrap((prev) => {
        if (!prev) return prev;
        return {
          ...prev,
          standalone_runs: (prev.standalone_runs ?? []).filter(
            (it) => !(it.run.id === effectiveRunId && !it.workspace_path),
          ),
        };
      });
      setLiveStreamsByRunId((prev) => {
        const cur = prev[effectiveRunId] ?? {
          running: false,
          events: [],
          optimisticMessages: [],
          basePersistedCount: 0,
        };
        return {
          ...prev,
          [effectiveRunId]: {
            ...cur,
            running: false,
            optimisticMessages: [...cur.optimisticMessages, errMsg],
          },
        };
      });
    } finally {
      launchingRunIdsRef.current.delete(effectiveRunId);
      setStoppingRunIds((prev) => {
        if (!prev.has(effectiveRunId)) return prev;
        const next = new Set(prev);
        next.delete(effectiveRunId);
        return next;
      });
      setLiveStreamsByRunId((prev) => {
        const cur = prev[effectiveRunId];
        if (!cur || !cur.running) return prev;
        return {
          ...prev,
          [effectiveRunId]: { ...cur, running: false },
        };
      });
    }
  };

  const handleInjectMessage = async (explicitText?: string) => {
    const rid = selectedRunIdRef.current || selectedRunId;
    const text = (explicitText ?? promptRef.current).trim();
    if (!rid || !text) return;
    setPrompt("");
    const wsPath = selectedWorkspaceRef.current || selectedWorkspace || "";
    try {
      const dto = await injectRunUserMessage(wsPath, rid, text);
      setPendingInjections((prev) =>
        prev.some((p) => p.id === dto.id) ? prev : [...prev, dto],
      );
      // Immediately render the injected message as a user bubble in the active chat stream so it never vanishes!
      const injectedBubble: ChatMessageRecord = {
        id: dto.id,
        run_id: rid,
        role: "user",
        content: dto.content,
        model_used: "user_injection",
        created_at: dto.created_at,
      };
      setLiveStreamsByRunId((prev) => {
        const cur = prev[rid] ?? {
          running: true,
          events: [],
          optimisticMessages: [],
          basePersistedCount: 0,
        };
        if (cur.optimisticMessages.some((m) => m.id === dto.id)) return prev;
        return {
          ...prev,
          [rid]: {
            ...cur,
            optimisticMessages: [...cur.optimisticMessages, injectedBubble],
          },
        };
      });
      pushToast("已插入补充对话，Agent 将立即实时吸收");
    } catch (e) {
      setPrompt(text);
      pushToast(`插入对话失败: ${String(e)}`);
    }
  };

  const handleCancel = async () => {
    const rid = selectedRunIdRef.current || selectedRunId;
    if (!rid) return;
    setStoppingRunIds((prev) => {
      const next = new Set(prev);
      next.add(rid);
      return next;
    });
    try {
      const cancelled = await cancelActiveTask(rid);
      if (cancelled) {
        pushToast("正在安全中断并保存当前全部执行记录...");
      } else if (!launchingRunIdsRef.current.has(rid)) {
        // Backend already finished or has no active token — clear stale running state immediately.
        setLiveStreamsByRunId((prev) => {
          const cur = prev[rid];
          if (!cur || !cur.running) return prev;
          return {
            ...prev,
            [rid]: { ...cur, running: false },
          };
        });
        setStoppingRunIds((prev) => {
          if (!prev.has(rid)) return prev;
          const next = new Set(prev);
          next.delete(rid);
          return next;
        });
        pushToast("当前会话已停止");
      } else {
        pushToast("已发送中断信号，正在停止会话...");
      }
    } catch (e) {
      setStoppingRunIds((prev) => {
        if (!prev.has(rid)) return prev;
        const next = new Set(prev);
        next.delete(rid);
        return next;
      });
      pushToast(`停止会话失败: ${String(e)}`);
    }
  };

  const { workspace: activeWsObj, showTaskGraph, showAssetGraph } = useMemo(
    () => resolveWorkspaceView(bootstrap, selectedWorkspace, selectedRunId),
    [bootstrap, selectedWorkspace, selectedRunId],
  );
  const globalAssetGraphOpen = showAssetGraph && assetGraphPath === selectedWorkspace;
  const visibleCanvasTabs = useMemo(
    () => canvasTabs.filter((tab) => {
      if (tab.kind === "motivation_graph") return showTaskGraph;
      return tab.workspacePath === selectedWorkspace && (tab.kind === "file" || showAssetGraph);
    }),
    [canvasTabs, selectedWorkspace, showTaskGraph, showAssetGraph],
  );

  useEffect(() => {
    if (!globalAssetGraphOpen) setAssetGraphPath(null);
    if (unifiedCanvasOpen && !visibleCanvasTabs.some((t) => t.id === activeCanvasTabId)) {
      setUnifiedCanvasOpen(false);
    }
  }, [globalAssetGraphOpen, unifiedCanvasOpen, visibleCanvasTabs, activeCanvasTabId]);

  const handleComposerFileUploaded = useCallback((f: WorkspaceFileDto) => {
    setWorkspaceFiles((prev) => {
      const filtered = prev.filter((x) => x.relative_path !== f.relative_path);
      return [f, ...filtered];
    });
    const ws = selectedWorkspaceRef.current;
    if (ws) {
      void listWorkspaceFiles(ws, showHiddenHandlerDirRef.current)
        .then(setWorkspaceFiles)
        .catch(() => {});
    }
  }, []);

  const anyOverlayOpen =
    searchOpen ||
    createProjectOpen ||
    projectSettingsOpen ||
    teamModalOpen ||
    globalAssetGraphOpen ||
    Boolean(toast) ||
    globalPendingPermissions.length > 0;

  const mappedBackgroundTasks = useMemo<BackgroundTaskItem[]>(
    () =>
      runBackgroundTasks.map((t) => ({
        id: t.id,
        runId: t.run_id,
        title: t.title,
        target: t.command,
        workspacePath: t.workspace_path || selectedWorkspace,
        kind: t.kind,
        command: t.command,
        status:
          t.status === "running"
            ? "running"
            : t.status === "stopping"
              ? "stopping"
              : t.status === "unknown"
                ? "unknown"
                : t.status === "stopped"
                  ? "aborted"
                  : t.status === "failed"
                    ? "error"
                    : "completed",
        createdAt: t.started_at ? new Date(t.started_at * 1000).toISOString() : undefined,
        preview: t.output_preview || undefined,
        logPath: t.log_path ?? null,
        exitCode: t.exit_code ?? null,
        lastConfirmedAt: t.last_confirmed_at ?? null,
        terminationReason: t.termination_reason ?? null,
        elapsedMs: t.elapsed_ms,
      })),
    [runBackgroundTasks, selectedWorkspace],
  );

  const handleRefreshSubagents = useCallback(() => {
    void listSubagents(selectedRunIdRef.current).then(setSubagents).catch(() => {});
  }, []);

  const handleRefreshBackgroundTasks = useCallback(() => {
    const rid = selectedRunIdRef.current;
    if (rid) {
      void listRunBackgroundTasks(rid).then(setRunBackgroundTasks).catch(() => {});
    }
  }, []);

  const handleOpenBackgroundTask = useCallback(
    (item: BackgroundTaskItem) => {
      if (item.logPath) {
        void openLocalPath(item.logPath).catch((e) => pushToast(`打开日志失败: ${String(e)}`));
      }
    },
    [pushToast],
  );

  const handleCancelBackgroundTask = useCallback(
    (taskId: string) => {
      void cancelBackgroundTask(taskId)
        .then(() => {
          pushToast(`已请求停止后台任务 ${taskId}（等待进程退出回执）`);
          const rid = selectedRunIdRef.current;
          if (rid) {
            void listRunBackgroundTasks(rid).then(setRunBackgroundTasks).catch(() => {});
          }
        })
        .catch((e) => pushToast(`停止后台任务失败: ${String(e)}`));
    },
    [pushToast],
  );

  const handleResetDrawerWidth = useCallback(() => setRightDrawerWidth(440), []);

  const handleOpenDrawerTabStable = useCallback((t: DrawerTab) => {
    if (t === "graph" && !showTaskGraph) return;
    if (t === "terminal") {
      setBottomTerminalOpen(true);
      setBottomTerminalTab("terminal");
      return;
    }
    setRightDrawerOpen(true);
    setDrawerTab(t);
  }, [showTaskGraph]);

  const handleStartToolInstall = useCallback(
    async (tool: SecurityToolStatus, channel: "auto" | "docker_slot" = "auto") => {
      setActiveToolInstall({
        targetId: tool.id,
        title: tool.name,
        running: true,
        percent: 8,
        stage: "prepare",
        lines: [`[Handler] 开始安装 ${tool.name} (${tool.binary})...`],
      });
      setBottomTerminalOpen(true);
      setBottomTerminalTab("terminal");
      try {
        const res = await installSecurityTool(tool.id, channel);
        setBootstrap((prev) =>
          prev ? { ...prev, security_tools: res.refreshed_tools } : prev,
        );
        setActiveToolInstall((prev) =>
          prev && prev.targetId === tool.id
            ? {
                ...prev,
                running: false,
                percent: 100,
                stage: res.success ? "done" : "error",
                lines: [
                  ...prev.lines,
                  ...(res.log_tail ? res.log_tail.split("\n").slice(-20) : []),
                  `[Handler] ${res.message}`,
                ],
              }
            : prev,
        );
        pushToast(res.message);
      } catch (err) {
        setActiveToolInstall((prev) =>
          prev && prev.targetId === tool.id
            ? {
                ...prev,
                running: false,
                percent: 100,
                stage: "error",
                lines: [...prev.lines, `[ERR] 安装失败: ${String(err)}`],
              }
            : prev,
        );
        pushToast(`安装 ${tool.name} 失败: ${String(err)}`);
      }
    },
    [pushToast],
  );

  const handleStartPackInstall = useCallback(
    async (pack: KaliToolPackDto, selectedIds: string[]) => {
      setActiveToolInstall({
        targetId: pack.id,
        title: pack.name,
        running: true,
        percent: 8,
        stage: "prepare",
        lines: [`[Handler] 开始批量安装「${pack.name}」（共 ${selectedIds.length} 项）...`],
      });
      setBottomTerminalOpen(true);
      setBottomTerminalTab("terminal");
      try {
        const res = await installKaliToolPack(pack.id, selectedIds);
        setBootstrap((prev) =>
          prev ? { ...prev, security_tools: res.refreshed_tools } : prev,
        );
        setActiveToolInstall((prev) =>
          prev && prev.targetId === pack.id
            ? {
                ...prev,
                running: false,
                percent: 100,
                stage: res.success ? "done" : "error",
                lines: [
                  ...prev.lines,
                  ...(res.log_tail ? res.log_tail.split("\n").slice(-25) : []),
                  `[Handler] ${res.message}`,
                ],
              }
            : prev,
        );
        pushToast(res.message);
      } catch (err) {
        setActiveToolInstall((prev) =>
          prev && prev.targetId === pack.id
            ? {
                ...prev,
                running: false,
                percent: 100,
                stage: "error",
                lines: [...prev.lines, `[ERR] 套装安装失败: ${String(err)}`],
              }
            : prev,
        );
        pushToast(`套装安装失败: ${String(err)}`);
      }
    },
    [pushToast],
  );

  const handleRefreshWorkspaceFilesStable = useCallback(() => {
    return selectedWorkspace
      ? listWorkspaceFiles(selectedWorkspace, showHiddenHandlerDirRef.current).then(
          setWorkspaceFiles,
        )
      : Promise.resolve();
  }, [selectedWorkspace]);

  if (!bootstrap) {
    return (
      <div className="h-screen w-screen flex items-center justify-center bg-[#212121] text-zinc-300 text-xs font-mono">
        正在初始化 Handler v0.9.1 工作台与 6522 单核引擎 / 6520 路由网关...
      </div>
    );
  }

  const visibleSecurityAlerts = selectedRunId
    ? securityAlerts.filter(
        (a) =>
          Boolean(a.run_id) &&
          a.run_id === selectedRunId &&
          (!a.workspace_path || !selectedWorkspace || a.workspace_path === selectedWorkspace),
      )
    : [];

  const composerElement = (
    <Composer
      prompt={prompt}
      promptSyncVersion={promptSyncVersion}
      onPromptChange={handlePromptLiveChange}
      target={target}
      onTargetChange={setTarget}
      goal={goal}
      onGoalChange={setGoal}
      goalModeEnabled={goalModeEnabled}
      onToggleGoalMode={setGoalModeEnabled}
      workspaces={bootstrap.workspaces.filter((w) => !w.is_standalone)}
      selectedWorkspace={selectedWorkspace}
      onSelectWorkspace={(wsPath) => {
        setSelectedWorkspace(wsPath);
        setSelectedRunId(null);
        setGraph(null);
        setChatMessages([]);
        setContextUsage(null);
        setTarget("");
        setGoal("");
        setGoalModeEnabled(false);
        if (wsPath) {
          void refreshWorkspaceData(wsPath, null);
        } else {
          setRuns([]);
        }
      }}
      defaultWorkDir={bootstrap.general_settings.default_work_dir ?? "~/handler-work"}
      hostEnvironments={bootstrap.host_environments}
      selectedHostEnv={selectedHostEnv}
      onSelectHostEnv={(envId) => {
        handleSelectHostEnv(envId);
        const label =
          bootstrap.host_environments.find((h) => h.id === envId)?.label || envId;
        pushToast(`已切换执行主机：${label}`);
      }}
      egressLocked={bootstrap.gateway_status.egress_locked}
      onToggleEgressLock={async () => {
        await toggleEgressLock(!bootstrap.gateway_status.egress_locked);
        await refreshBootstrap();
      }}
      executionMode={executionMode}
      onChangeExecutionMode={(m) => {
        setExecutionMode(m);
        persistSixDimChange({ mode: m });
      }}
      reasoningEffort={reasoningEffort}
      onChangeReasoningEffort={(e) => {
        setReasoningEffort(e);
        persistSixDimChange({ effort: e });
      }}
      contextBudget={contextBudget}
      onChangeContextBudget={(c) => {
        setContextBudget(c);
        persistSixDimChange({ context_tier: c });
      }}
      routingGroups={bootstrap.routing_groups}
      providers={bootstrap.providers ?? []}
      selectedGroup={selectedGroup}
      onChangeGroup={(g) => {
        setSelectedGroup(g);
        persistSixDimChange({ group: g });
      }}
      selectedModelLabel={selectedModelLabel}
      onChangeModelLabel={(lbl) => {
        setSelectedModelLabel(lbl);
        persistSixDimChange({ model_id: lbl });
      }}
      subagent={subagent}
      onChangeSubagent={(s) => {
        setSubagent(s);
        persistSixDimChange({ subagent_model_id: s });
      }}
      jevGuardMode={jevGuardMode}
      defaultJevGuardMode={bootstrap.jev_config?.default_jev_guard_mode ?? "request_review"}
      onChangeJevGuardMode={(m) => {
        setJevGuardMode(m);
        persistSixDimChange({ jev_guard_mode: m });
      }}
      onSetDefaultJevGuardMode={(m) => {
        void setDefaultJevGuardMode(m)
          .then(async () => {
            await refreshBootstrap();
            pushToast(`已将「${m}」设为全局默认执行权限模式`);
          })
          .catch((e) => pushToast(`保存全局默认权限失败: ${String(e)}`));
      }}
      externalAgents={bootstrap.external_agents}
      skills={bootstrap.skills}
      graphNodes={showTaskGraph ? graph?.nodes ?? [] : []}
      running={running}
      stopping={Boolean(selectedRunId && stoppingRunIds.has(selectedRunId))}
      onSend={(atts) => void handleLaunch(atts)}
      onInjectMessage={(text) => void handleInjectMessage(text)}
      pendingInjections={pendingInjections}
      onCancel={() => void handleCancel()}
      onFileUploaded={handleComposerFileUploaded}
      onPreviewAttachment={(relPath) => {
        if (selectedWorkspace) {
          void openLocalPath(`${selectedWorkspace}/${relPath}`).catch(() =>
            pushToast(`附件路径: ${relPath}`),
          );
        }
      }}
      onStatusToast={pushToast}
      compact={surface === "task"}
      contextUsage={surface === "task" ? contextUsage : null}
      showContextRing={surface === "task"}
      compactingContext={compactingContext}
      onCompactContext={selectedRunId ? handleCompactContext : undefined}
      projectMode={activeWsObj?.project_mode}
      onExecuteSlashCommand={handleExecuteSlashCommand}
      planFirstActive={planFirstActive}
      onClearPlanFirst={() => setPlanFirstActive(false)}
      mcpServers={bootstrap.mcp_servers}
      mountedMcpServers={mountedMcpServers}
      onUnmountMcpServer={async (srvName) => {
        setMountedMcpServers((prev) =>
          prev.filter(
            (s) =>
              s.trim().toLowerCase().replace(/_/g, "-") !==
              srvName.trim().toLowerCase().replace(/_/g, "-"),
          ),
        );
        try {
          await unmountSessionMcp(
            selectedRunId || "",
            srvName,
            selectedWorkspace || null,
          );
          pushToast(`已移除 MCP：${srvName}`);
        } catch {
          pushToast(`已从当前会话移除 MCP：${srvName}`);
        }
      }}
      securityAlerts={visibleSecurityAlerts}
      onDismissSecurityAlert={(alertId) =>
        setSecurityAlerts((prev) => prev.filter((x) => x.id !== alertId))
      }
      onHoneypotAlertAction={handleHoneypotAlertAction}
      btwBanner={btwBanner}
      onDismissBtwBanner={() => setBtwBanner(null)}
    />
  );

  return (
    <div className="h-screen w-screen flex flex-col overflow-hidden bg-[var(--bg-rail)] text-[var(--text-primary)]">
      {/* Borderless Window TitleBar */}
      <TitleBar
        openTabs={openTabs}
        activeTabId={activeTabId}
        topAppMode={topAppMode}
        onChangeTopAppMode={(nextMode) => {
          if (nextMode === topAppMode) return;
          // Instant top pill swap; defer heavy center-pane state transitions so TitleBar animation stays 60fps
          setTopAppMode(nextMode);
          startTransition(() => {
            setPentestExtraView(null);
            setSelectedEnterpriseLabel(null);
            setDrilledProjectPath(null);
            if (nextMode === "pentest") {
              setSelectedRunId(null);
              setActiveTabId(null);
              setGraph(null);
              setChatMessages([]);
              setContextUsage(null);
              setPentestAllEnterprises(true);
              setPentestSubView("home");
              setSurface("project");
              const nextModeWorkspaces = bootstrap.workspaces.filter(
                (w) => !w.is_standalone && classifyWorkspaceAppMode(w) === "pentest",
              );
              const firstPentestWs = nextModeWorkspaces[0] || null;
              if (firstPentestWs) {
                if (selectedWorkspace !== firstPentestWs.path) {
                  setSelectedWorkspace(firstPentestWs.path);
                }
              } else {
                setSelectedWorkspace("");
              }
            } else {
              const nextModeWorkspaces = bootstrap.workspaces.filter(
                (w) => !w.is_standalone && classifyWorkspaceAppMode(w) === "contest",
              );
              const firstContestWs =
                (activeWsObj && classifyWorkspaceAppMode(activeWsObj) === "contest" ? activeWsObj : null) ||
                nextModeWorkspaces[0] ||
                null;
              if (surface === "project" || surface === "task") {
                setSelectedRunId(null);
                setActiveTabId(null);
                if (firstContestWs) {
                  if (selectedWorkspace !== firstContestWs.path) {
                    setSelectedWorkspace(firstContestWs.path);
                  }
                  setSurface("project");
                } else {
                  setSelectedWorkspace("");
                  setSurface("welcome");
                }
              }
            }
          });
        }}
        sidebarWidth={sidebarWidth}
        breadcrumbText={(() => {
          if (surface === "welcome") return null;
          if (surface === "projects") return "项目";
          if (surface === "scheduled") return "定时任务";
          if (topAppMode === "pentest" && surface === "project") {
            const viewLabel =
              pentestExtraView === "workspace"
                ? "工作空间"
                : pentestExtraView === "tools"
                  ? "工具执行"
                  : pentestExtraView === "traffic"
                    ? "流量"
                    : pentestExtraView === "guard"
                      ? "防护与审批"
                      : pentestSubView === "graph"
                        ? "态势图"
                        : pentestSubView === "findings"
                          ? "发现"
                          : pentestSubView === "assets"
                            ? "资产"
                            : "控制台";
            const entName = pentestAllEnterprises
              ? "全部企业"
              : selectedEnterpriseLabel ||
                activeWsObj?.display_name ||
                activeWsObj?.slug ||
                "全部企业";
            return `${entName} / ${viewLabel}`;
          }
          if (activeWsObj) {
            return `${activeWsObj.display_name || activeWsObj.slug}${
              selectedRunId && openTabs.find((t) => t.id === activeTabId)?.label
                ? ` / ${openTabs.find((t) => t.id === activeTabId)?.label}`
                : ""
            }`;
          }
          return null;
        })()}
        runningRunIds={runningRunIds}
        currentSubagentCount={selectedRunId ? subagents.length : 0}
        currentBackgroundTaskCount={
          selectedRunId
            ? runBackgroundTasks.filter((t) => t.status === "running").length
            : 0
        }
        sidebarCollapsed={sidebarCollapsed}
        onToggleSidebar={() => setSidebarCollapsed((v) => !v)}
        canGoBack={navIndex > 0}
        canGoForward={navIndex < navHistory.length - 1}
        onGoBack={handleNavBack}
        onGoForward={handleNavForward}
        onOpenGlobalSearch={() => setSearchOpen(true)}
        onSelectTab={(tab) => {
          void openTaskSurface(tab.workspacePath, tab.runId, tab.label);
        }}
        onCloseTab={(tabId) => {
          setOpenTabs((prev) => prev.filter((t) => t.id !== tabId));
          if (activeTabId === tabId) {
            setActiveTabId(null);
            setSelectedRunId(null);
            setTarget("");
            setGoal("");
            setPrompt("");
            setContextUsage(null);
            setSurface("welcome");
          }
        }}
        showChatPanelControls={surface === "task"}
        activeDrawerTab={drawerTab}
        rightDrawerOpen={rightDrawerOpen}
        onToggleRightDrawer={() => {
          if (!rightDrawerOpen && surface !== "task") {
            if (!selectedRunId && !selectedWorkspace) {
              setSurface("task");
              setDrawerTab("browser");
            } else {
              setSurface("task");
            }
          }
          setRightDrawerOpen((v) => !v);
        }}
        bottomTerminalOpen={bottomTerminalOpen}
        onToggleBottomTerminal={() => setBottomTerminalOpen((v) => !v)}
        hasActiveInstall={Boolean(activeToolInstall?.running)}
        onOpenDrawerTab={(t) => {
          if (t === "graph" && !showTaskGraph) return;
          if (t === "terminal") {
            setBottomTerminalOpen(true);
            setBottomTerminalTab("terminal");
            return;
          }
          if (t !== "browser" && !selectedRunId && !selectedWorkspace) {
            pushToast("请先选择或启动一个项目任务，再查看工作区抽屉");
            return;
          }
          if (surface !== "task") {
            setSurface("task");
          }
          setRightDrawerOpen(true);
          setDrawerTab(t);
        }}
        onOpenPlugins={() => setSurface("arsenal")}
        onOpenSubagents={() => {
          if (!selectedRunId && !selectedWorkspace) {
            pushToast("当前暂无活动任务，请先进入项目或新建任务");
            return;
          }
          if (surface !== "task") setSurface("task");
          setRightDrawerOpen(true);
          setDrawerTab("subagents");
          void listSubagents(selectedRunId).then(setSubagents).catch(() => {});
        }}
        onOpenBackgroundTasks={() => {
          if (!selectedRunId && !selectedWorkspace) {
            pushToast("当前暂无活动任务，请先进入项目或新建任务");
            return;
          }
          if (surface !== "task") setSurface("task");
          setRightDrawerOpen(true);
          setDrawerTab("background_tasks");
        }}
        onStatusToast={pushToast}
        teamStatus={bootstrap.team_status}
        gatewayListen={bootstrap.gateway_status.listen}
        onOpenTeamModal={() =>
          bootstrap.team_status.active ? setTeamManageOpen(true) : setTeamCreateJoinOpen(true)
        }
        updateDownloadProgress={
          updateDownloadProgress
            ? {
                version: updateDownloadProgress.version,
                percent: updateDownloadProgress.percent,
              }
            : null
        }
      />

      {/* Body: Left Rail + Full-Bleed Seamless Main Canvas (1:1 reference video layout) */}
      <div className="flex-1 flex min-h-0 overflow-hidden bg-[var(--bg-rail)]">
        <Sidebar
          collapsed={sidebarCollapsed}
          width={sidebarWidth}
          isResizing={resizingLeft}
          sidebarRef={sidebarAsideRef}
          onToggleCollapse={() => setSidebarCollapsed((v) => !v)}
          spaceMode={spaceMode}
          onSwitchSpaceMode={(nextMode) => {
            setSpaceMode(nextMode);
            if (nextMode === "team" && bootstrap.team_status.active) {
              const firstProj = (bootstrap.team_status.shared_projects ?? []).find((p) => !p.hidden);
              if (firstProj?.path) {
                setSelectedWorkspace(firstProj.path);
                setDrilledProjectPath(firstProj.path);
                setSurface("project");
                void refreshWorkspaceData(firstProj.path, null);
              }
            }
          }}
          onOpenTeamModal={() =>
            bootstrap.team_status.active ? setTeamManageOpen(true) : setTeamCreateJoinOpen(true)
          }
          onOpenTeamCreateJoin={() => setTeamCreateJoinOpen(true)}
          onOpenTeamManage={() => setTeamManageOpen(true)}
          onOpenProfileModal={() => setProfileModalOpen(true)}
          onSelectTeamProject={(proj) => {
            if (!proj.path) return;
            setSelectedWorkspace(proj.path);
            setDrilledProjectPath(proj.path);
            setSurface("project");
            void refreshWorkspaceData(proj.path, null);
          }}
          userProfile={userProfile}
          teamStatus={bootstrap.team_status}
          surface={surface}
          onSelectSurface={handleSelectSurface}
          topAppMode={topAppMode}
          pentestSubView={pentestSubView}
          onSelectPentestSubView={setPentestSubView}
          pentestExtraView={pentestExtraView}
          onSelectPentestExtraView={setPentestExtraView}
          pentestAllEnterprises={pentestAllEnterprises}
          selectedEnterpriseLabel={selectedEnterpriseLabel}
          onSelectEnterpriseCompany={(cmp) => {
            setPentestAllEnterprises(false);
            setSelectedEnterpriseLabel(cmp.name);
            setPentestExtraView(null);
            const matchedWs = bootstrap.workspaces.find(
              (w) => !w.is_standalone && (w.slug === cmp.project_id || w.path === cmp.project_id),
            );
            if (matchedWs) {
              setSelectedWorkspace(matchedWs.path);
              void refreshWorkspaceData(matchedWs.path, null);
            }
            setPentestSubView("home");
            setSurface("project");
          }}
          onSelectPentestAllEnterprises={() => {
            setPentestAllEnterprises(true);
            setSelectedEnterpriseLabel(null);
            setPentestExtraView(null);
            setPentestSubView("home");
            setSurface("project");
          }}
          onManageEnterprises={() => {
            const fallbackWs =
              activeWsObj ||
              bootstrap.workspaces.find(
                (w) => !w.is_standalone && classifyWorkspaceAppMode(w) === "pentest",
              ) ||
              bootstrap.workspaces.find((w) => !w.is_standalone) ||
              bootstrap.workspaces[0] ||
              null;
            if (fallbackWs && !selectedWorkspace) {
              setSelectedWorkspace(fallbackWs.path);
              void refreshWorkspaceData(fallbackWs.path, null);
            }
            setPentestExtraView(null);
            setPentestAssetTab("company");
            setPentestAssetTabNonce((n) => n + 1);
            setPentestSubView("assets");
            setSurface("project");
          }}
          onOpenSettingsModal={(sec) => {
            setSettingsModalSection(sec ?? "account_team");
            setSettingsModalOpen(true);
          }}
          onToggleEgressLock={() => {
            const nextLocked = !bootstrap.gateway_status.egress_locked;
            void v080Rpc("config/set", { proxy_enabled: !nextLocked }).catch(() => {});
            setBootstrap((prev) =>
              prev
                ? {
                    ...prev,
                    gateway_status: {
                      ...prev.gateway_status,
                      egress_locked: nextLocked,
                    },
                  }
                : prev,
            );
            pushToast(nextLocked ? "已开启离线单兵断网锁" : "已关闭离线断网锁");
          }}
          onExitHostsMode={() =>
            setSurface(
              prevSurfaceBeforeHostsRef.current === "hosts"
                ? "welcome"
                : prevSurfaceBeforeHostsRef.current,
            )
          }
          hostPoolSidebarNode={
            <HostPoolSidebarSection
              hosts={hostsList}
              loadingHosts={loadingHostsList}
              hostPoolCfg={hostPoolCfg}
              windowsShells={windowsShells}
              selectedHostId={selectedHostInPool}
              onSelectHost={(hid) => setSelectedHostInPool(hid)}
              onOpenHostTerminal={(hid) => {
                setSelectedHostInPool(hid);
                setHostWorkspaceTab("terminal");
              }}
              onRefreshHosts={refreshHostPool}
              onHostsUpdated={(next) => {
                setHostsList(next);
                void refreshBootstrap();
              }}
              onHostPoolCfgUpdated={setHostPoolCfg}
              onStatusToast={pushToast}
            />
          }
          onNewStandaloneTask={() => {
            setDrilledProjectPath(null);
            setSelectedWorkspace("");
            setSelectedRunId(null);
            setRuns([]);
            setGraph(null);
            setChatMessages([]);
            setContextUsage(null);
            setTarget("");
            setGoal("");
            setPrompt("");
            setSurface("welcome");
            setActiveTabId(null);
          }}
          onOpenGlobalSearch={() => setSearchOpen(true)}
          workspaces={bootstrap.workspaces.filter(
            (w) => w.is_standalone || classifyWorkspaceAppMode(w) === topAppMode,
          )}
          selectedWorkspace={selectedWorkspace}
          drilledProjectPath={drilledProjectPath}
          onExitProjectDrilldown={() => {
            setDrilledProjectPath(null);
          }}
          onSelectWorkspaceProject={(wsPath) => {
            setPentestAllEnterprises(false);
            setSelectedEnterpriseLabel(null);
            setPentestExtraView(null);
            setSelectedWorkspace(wsPath);
            setDrilledProjectPath(null);
            setSelectedRunId(null);
            setGraph(null);
            setChatMessages([]);
            setContextUsage(null);
            setTarget("");
            setGoal("");
            setPrompt("");
            setActiveTabId(null);
            setPentestSubView("home");
            setSurface("project");
            void refreshWorkspaceData(wsPath, null);
          }}
          onOpenCreateProjectModal={() => setCreateProjectOpen(true)}
          onQuickNewTaskInProject={(wsPath) => {
            setSelectedWorkspace(wsPath);
            setDrilledProjectPath(wsPath);
            setSelectedRunId(null);
            setGraph(null);
            setChatMessages([]);
            setContextUsage(null);
            setTarget("");
            setGoal("");
            setPrompt("");
            setActiveTabId(null);
            setPentestSubView("home");
            setSurface("project");
            void refreshWorkspaceData(wsPath, null);
            pushToast("已切换项目上下文，请输入新任务");
          }}
          onOpenProjectSettings={(wsPath) => {
            setSelectedWorkspace(wsPath);
            setDrilledProjectPath(wsPath);
            setProjectSettingsTab("basics");
            setProjectSettingsMemorySlug(null);
            setProjectSettingsOpen(true);
            void refreshWorkspaceData(wsPath, null);
          }}
          onRenameWorkspace={async (wsPath, displayName) => {
            await renameWorkspace(wsPath, displayName);
            await refreshBootstrap();
            pushToast(`项目已重命名为「${displayName}」`);
          }}
          onReorderWorkspaces={async (orderedPaths) => {
            const updated = await reorderWorkspaces(orderedPaths);
            setBootstrap((prev) =>
              prev ? { ...prev, workspaces: updated } : prev,
            );
          }}
          onDeleteWorkspace={async (wsPath, removeFiles) => {
            try {
              const updated = await deleteWorkspace(wsPath, removeFiles);
              const normTarget = wsPath.replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
              const filtered = updated.filter(
                (w) => w.path.replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase() !== normTarget,
              );
              setBootstrap((prev) =>
                prev ? { ...prev, workspaces: filtered } : prev,
              );
              setOpenTabs((prev) =>
                prev.filter(
                  (t) =>
                    (t.workspacePath ?? "")
                      .replace(/\\/g, "/")
                      .replace(/\/+$/, "")
                      .toLowerCase() !== normTarget,
                ),
              );
              if (drilledProjectPath === wsPath) {
                setDrilledProjectPath(null);
              }
              if (selectedWorkspace === wsPath) {
                const nextWs = filtered.find((w) => !w.is_standalone)?.path ?? filtered[0]?.path ?? "";
                setSelectedWorkspace(nextWs);
                setSelectedRunId("");
                setRuns([]);
                setSurface("welcome");
              }
              pushToast(removeFiles ? "项目及隔离工作区已删除" : "项目已从列表移除");
              void refreshBootstrap();
            } catch (err) {
              pushToast(`删除项目失败：${String(err)}`);
            }
          }}
          runs={runs}
          archivedRunIds={archivedRunIds}
          standaloneRuns={(bootstrap.standalone_runs ?? []).filter((item) => {
            const assigned = standaloneRunModeMap[item.run.id] ?? "contest";
            return assigned === topAppMode;
          })}
          runningRunIds={runningRunIds}
          selectedRunId={selectedRunId}
          onSelectRun={(runId) => {
            const matched = runs.find((r) => r.id === runId);
            void openTaskSurface(
              selectedWorkspace,
              runId,
              (matched?.title || matched?.goal || "").slice(0, 18),
              matched,
            );
          }}
          onSelectStandaloneRun={(wsPath, runId, label) => {
            const matched = bootstrap.standalone_runs?.find((s) => s.run.id === runId)?.run;
            void openTaskSurface(wsPath, runId, label, matched);
          }}
          onRenameRun={async (runId, title) => {
            if (!selectedWorkspace) return;
            const updated = await renameRun(selectedWorkspace, runId, title);
            setRuns(updated);
            pushToast(`任务已重命名为「${title}」`);
          }}
          onTogglePinRun={async (runId, pinned) => {
            if (!selectedWorkspace) return;
            const updated = await setRunPinned(selectedWorkspace, runId, pinned);
            setRuns(updated);
            pushToast(pinned ? "已置顶任务" : "已取消置顶");
          }}
          onToggleArchiveRun={handleToggleArchiveRun}
          onDeleteRun={async (runId) => {
            if (!selectedWorkspace) return;
            try {
              const updated = await deleteRun(selectedWorkspace, runId);
              setRuns(updated);
              setOpenTabs((prev) => prev.filter((t) => t.runId !== runId));
              // Globally purge per-run localStorage metadata (archived, CTF category override, task category/star)
              setArchivedRunIds((prev) => {
                if (!prev.has(runId)) return prev;
                const next = new Set(prev);
                next.delete(runId);
                try {
                  window.localStorage.setItem(
                    `handler:archived-runs:${selectedWorkspace}`,
                    JSON.stringify(Array.from(next)),
                  );
                } catch {
                  // ignore storage errors
                }
                return next;
              });
              try {
                const projKey = activeWsObj?.slug || selectedWorkspace;
                for (const key of [
                  `handler:ctf-cat-overrides:${selectedWorkspace}`,
                  `handler:task-cats:${projKey}`,
                  `handler:task-stars:${projKey}`,
                  `handler:task-cats:${selectedWorkspace}`,
                  `handler:task-stars:${selectedWorkspace}`,
                ]) {
                  const raw = window.localStorage.getItem(key);
                  if (!raw) continue;
                  const parsed = JSON.parse(raw) as Record<string, unknown>;
                  if (parsed && typeof parsed === "object" && runId in parsed) {
                    delete parsed[runId];
                    window.localStorage.setItem(key, JSON.stringify(parsed));
                  }
                }
              } catch {
                // ignore storage errors
              }
              if (selectedRunId === runId) {
                setSelectedRunId(updated[0]?.id ?? null);
                setGraph(null);
                setChatMessages([]);
                setSubagents([]);
                setRunBackgroundTasks([]);
                setPendingInjections([]);
                setSessionCapabilities([]);
                setExecutionSteps([]);
                if (updated.length === 0) setSurface("project");
              } else {
                setSubagents((prev) => prev.filter((s) => s.run_id !== runId));
              }
              void listWorkspaceFiles(
                selectedWorkspace,
                showHiddenHandlerDirRef.current,
              )
                .then(setWorkspaceFiles)
                .catch(() => {});
              setProjectMetaNonce((n) => n + 1);
              pushToast("任务及其全部关联记录已全局同步删除（项目根目录已保留）");
            } catch (err) {
              pushToast(`删除任务失败: ${String(err)}`);
            }
          }}
          onRenameStandaloneRun={async (wsPath, runId, title) => {
            if (!wsPath) return;
            const updated = await renameRun(wsPath, runId, title);
            const renamed = updated.find((r) => r.id === runId);
            setBootstrap((prev) => {
              if (!prev) return prev;
              const next = (prev.standalone_runs ?? []).map((it) =>
                it.run.id === runId
                  ? { ...it, run: renamed ?? { ...it.run, title } }
                  : it,
              );
              return { ...prev, standalone_runs: next };
            });
            setOpenTabs((prev) =>
              prev.map((t) =>
                t.runId === runId ? { ...t, label: title.slice(0, 18) } : t,
              ),
            );
            pushToast(`独立任务已重命名为「${title}」`);
          }}
          onTogglePinStandaloneRun={async (wsPath, runId, pinned) => {
            if (!wsPath) return;
            const updated = await setRunPinned(wsPath, runId, pinned);
            const updatedRun = updated.find((r) => r.id === runId);
            setBootstrap((prev) => {
              if (!prev) return prev;
              const next = (prev.standalone_runs ?? [])
                .map((it) =>
                  it.run.id === runId
                    ? { ...it, run: updatedRun ?? { ...it.run, pinned } }
                    : it,
                )
                .sort((a, b) => {
                  const pinDiff =
                    Number(Boolean(b.run.pinned)) - Number(Boolean(a.run.pinned));
                  if (pinDiff !== 0) return pinDiff;
                  return (b.run.created_at || "").localeCompare(
                    a.run.created_at || "",
                  );
                });
              return { ...prev, standalone_runs: next };
            });
            pushToast(pinned ? "已置顶独立任务" : "已取消置顶");
          }}
          onDeleteStandaloneRun={async (wsPath, runId) => {
            if (!wsPath) return;
            try {
              await deleteRun(wsPath, runId);
              setBootstrap((prev) => {
                if (!prev) return prev;
                return {
                  ...prev,
                  standalone_runs: (prev.standalone_runs ?? []).filter(
                    (it) => it.run.id !== runId,
                  ),
                };
              });
              setOpenTabs((prev) => prev.filter((t) => t.runId !== runId));
              try {
                for (const key of [
                  `handler:archived-runs:${wsPath}`,
                  `handler:ctf-cat-overrides:${wsPath}`,
                ]) {
                  const raw = window.localStorage.getItem(key);
                  if (!raw) continue;
                  const parsed = JSON.parse(raw);
                  if (Array.isArray(parsed)) {
                    window.localStorage.setItem(
                      key,
                      JSON.stringify(parsed.filter((id) => id !== runId)),
                    );
                  } else if (parsed && typeof parsed === "object" && runId in parsed) {
                    delete (parsed as Record<string, unknown>)[runId];
                    window.localStorage.setItem(key, JSON.stringify(parsed));
                  }
                }
              } catch {
                // ignore storage errors
              }
              if (selectedRunId === runId) {
                setSelectedRunId(null);
                setGraph(null);
                setChatMessages([]);
                setSubagents([]);
                setRunBackgroundTasks([]);
                setPendingInjections([]);
                setSessionCapabilities([]);
                setExecutionSteps([]);
                setSurface("welcome");
              } else {
                setSubagents((prev) => prev.filter((s) => s.run_id !== runId));
              }
              pushToast("独立任务及其全部关联记录与托管目录已全局同步删除");
            } catch (err) {
              pushToast(`删除独立任务失败: ${String(err)}`);
            }
          }}
          onMoveRunToProject={async (fromWsPath, toWsPath, runId) => {
            if (!fromWsPath || !toWsPath || fromWsPath.toLowerCase() === toWsPath.toLowerCase()) {
              return;
            }
            try {
              const moved = await moveRunWorkspace(fromWsPath, toWsPath, runId);
              const dstWs = bootstrap.workspaces.find(
                (w) => w.path.toLowerCase() === toWsPath.toLowerCase(),
              );
              const dstLabel = dstWs?.display_name || dstWs?.slug || "目标项目";
              await refreshBootstrap();
              setOpenTabs((prev) =>
                prev.map((t) =>
                  t.runId === runId ? { ...t, workspacePath: toWsPath } : t,
                ),
              );
              if (selectedRunId === runId) {
                setSelectedWorkspace(toWsPath);
                await refreshWorkspaceData(toWsPath, runId);
              } else if (
                selectedWorkspace.toLowerCase() === fromWsPath.toLowerCase() ||
                selectedWorkspace.toLowerCase() === toWsPath.toLowerCase()
              ) {
                await refreshWorkspaceData(selectedWorkspace, selectedRunId);
              }
              pushToast(
                `已将对话「${moved.title || moved.goal || runId.slice(0, 12)}」移入项目「${dstLabel}」`,
              );
            } catch (e) {
              pushToast(`移动对话至项目失败: ${String(e)}`);
            }
          }}
          onReorderRuns={async (orderedIds) => {
            if (!selectedWorkspace) return;
            const updated = await reorderRuns(selectedWorkspace, orderedIds);
            setRuns(updated);
          }}
          gatewayStatus={bootstrap.gateway_status}
          runtimeMode={bootstrap.runtime_mode}
        />

        {/* Resizable Splitter Handle for Left Sidebar */}
        {!sidebarCollapsed && (
          <div
            role="separator"
            aria-orientation="vertical"
            title="拖拽调整左侧边栏宽度（双击恢复默认）"
            onPointerDown={startLeftSidebarResize}
            onDoubleClick={() => setSidebarWidth(260)}
            className="w-2 -mx-0.5 shrink-0 cursor-col-resize relative z-30 group flex items-center justify-center select-none touch-none"
          >
            <div
              className={`w-[2px] h-[calc(100%-24px)] rounded-full transition-colors ${
                resizingLeft
                  ? "bg-[var(--border-strong)]"
                  : "bg-transparent group-hover:bg-[var(--border-strong)]"
              }`}
            />
          </div>
        )}

        {/* Center Column: Stable Full-Bleed Surface (no key-based subtree teardown on mode switch!) */}
        <div className="flex-1 flex flex-col min-w-0 min-h-0 overflow-hidden border-l border-[var(--border-subtle)]">
        <main
          className={`flex-1 w-full min-w-0 min-h-0 overflow-hidden relative flex flex-col transition-colors duration-200 bg-[var(--bg-canvas)] ${
            resizingLeft ? "pointer-events-none select-none" : ""
          }`}
        >
          {/* Ghost openTabs strip removed from `project` / pentest console (fixes Fig 12 header overlap) */}
          {surface === "welcome" && openTabs.length > 0 && (
            <div className="h-11 shrink-0 px-4 flex items-center gap-1.5 overflow-x-auto no-scrollbar fade-scroll-right bg-[var(--bg-canvas)]">
              {openTabs.map((tab) => {
                const isLive = runningRunIds.has(tab.runId);
                const visualLen = Array.from(tab.label).reduce(
                  (acc, ch) => acc + (ch.charCodeAt(0) > 127 ? 1 : 0.56),
                  0,
                );
                return (
                  <div
                    key={tab.id}
                    onClick={() => {
                      void openTaskSurface(tab.workspacePath, tab.runId, tab.label);
                    }}
                    className="group relative flex items-center gap-1.5 px-3 py-1.5 rounded-full text-xs cursor-pointer transition-colors duration-150 max-w-[168px] shrink-0 text-[var(--text-muted)] hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)]"
                    title={tab.label}
                  >
                    <span
                      className={`w-3 h-3 rounded-full border shrink-0 ${
                        isLive
                          ? "border-amber-400/80 border-dashed animate-spin"
                          : "border-[var(--tab-ring-idle)] border-dashed"
                      }`}
                    />
                    <span
                      className={`block min-w-0 flex-1 whitespace-nowrap overflow-hidden ${
                        visualLen > 8.5 ? "fade-text-right" : ""
                      }`}
                    >
                      {tab.label}
                    </span>
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        setOpenTabs((prev) => prev.filter((t) => t.id !== tab.id));
                        if (activeTabId === tab.id) {
                          setActiveTabId(null);
                          setSelectedRunId(null);
                          setTarget("");
                          setGoal("");
                          setPrompt("");
                          setContextUsage(null);
                        }
                      }}
                      className="p-0.5 rounded-full hover:bg-[var(--bg-pill-selected)] text-[var(--text-muted)] hover:text-[var(--text-primary)] opacity-0 group-hover:opacity-100 transition-opacity shrink-0"
                      title="关闭标签页"
                    >
                      <X className="w-2.5 h-2.5" />
                    </button>
                  </div>
                );
              })}
            </div>
          )}
          {surface === "welcome" && (
            <WelcomeView
              greeting={localGreeting(userProfile.nickname || operatorName)}
              hasHistoryRun={Boolean(runs[0])}
              onInjectScenarioPrompt={(scenarioPrompt, mode) => {
                setExecutionMode(mode);
                setPrompt(scenarioPrompt);
                window.setTimeout(() => {
                  const ta = document.querySelector<HTMLTextAreaElement>("textarea");
                  if (ta) {
                    ta.focus();
                    const openIdx = scenarioPrompt.indexOf("[");
                    const closeIdx = scenarioPrompt.indexOf("]", openIdx + 1);
                    if (openIdx >= 0 && closeIdx > openIdx) {
                      ta.setSelectionRange(openIdx, closeIdx + 1);
                    } else {
                      ta.setSelectionRange(scenarioPrompt.length, scenarioPrompt.length);
                    }
                  }
                }, 40);
              }}
              onBindLocalFolderProject={async (dirPath) => {
                const segs = dirPath.replace(/\\/g, "/").split("/").filter(Boolean);
                const folderName = segs[segs.length - 1] || "local-project";
                const slug =
                  folderName
                    .toLowerCase()
                    .replace(/[^a-z0-9_-]+/g, "-")
                    .replace(/^-+|-+$/g, "") || `proj-${Date.now().toString(16)}`;
                const created = await createWorkspace(slug, {
                  displayName: folderName,
                  sourceDir: dirPath,
                  defaultHost: "host_local",
                });
                await refreshBootstrap();
                setSelectedWorkspace(created.path);
                setDrilledProjectPath(created.path);
                setSelectedRunId(null);
                setGraph(null);
                setChatMessages([]);
                setContextUsage(null);
                setTarget("");
                setGoal("");
                setPrompt("");
                setActiveTabId(null);
                setSurface("project");
                void refreshWorkspaceData(created.path, null);
                pushToast(`已接力本地项目文件夹「${created.display_name || folderName}」`);
              }}
              onSshHostSaved={async (hostId, alias) => {
                setSelectedHostEnv(hostId);
                await refreshBootstrap();
                pushToast(`已添加并切换至 SSH 远程主机「${alias}」`);
              }}
              onInjectGitHandoffPrompt={(handoffPrompt) => {
                setPrompt(handoffPrompt);
                window.setTimeout(() => {
                  const ta = document.querySelector<HTMLTextAreaElement>("textarea");
                  if (ta) {
                    ta.focus();
                    ta.setSelectionRange(handoffPrompt.length, handoffPrompt.length);
                  }
                }, 40);
              }}
              onStatusToast={pushToast}
              composerElement={composerElement}
            />
          )}

          {surface === "project" && !activeWsObj && (
            <div className="flex-1 flex items-center justify-center gap-3 text-sm text-[var(--text-secondary)]">
              未加载当前项目，请刷新或重新选择项目。
              <button type="button" onClick={() => void refreshBootstrap()}>刷新</button>
            </div>
          )}
          {surface === "projects" && (
            <ProjectsGridView
              workspaces={bootstrap.workspaces
                .filter((w) => !w.is_standalone && classifyWorkspaceAppMode(w) === topAppMode)
                .map((w) => ({
                  ...w,
                  name: w.display_name || w.slug,
                  project_slug: w.slug,
                }))}
              activeWorkspacePath={selectedWorkspace}
              pinnedPaths={pinnedProjectPaths}
              onTogglePin={handleTogglePinProject}
              onSelectWorkspace={(ws) => {
                setSelectedWorkspace(ws.path);
                setDrilledProjectPath(ws.path);
                setPentestAllEnterprises(false);
                setPentestSubView("home");
                setPentestExtraView(null);
                setSurface("project");
                void refreshWorkspaceData(ws.path, null);
              }}
              onOpenCreateProject={() => setCreateProjectOpen(true)}
            />
          )}

          {surface === "scheduled" && (
            <ScheduledJobsView
              workspaces={bootstrap.workspaces
                .filter((w) => !w.is_standalone)
                .map((w) => ({
                  ...w,
                  name: w.display_name || w.slug,
                  project_slug: w.slug,
                }))}
              activeWorkspacePath={selectedWorkspace}
              onStatusToast={pushToast}
            />
          )}

          {surface === "project" && pentestExtraView === "workspace" && (
            <WorkspaceManagerView
              workspaces={bootstrap.workspaces.filter(
                (w) => !w.is_standalone && classifyWorkspaceAppMode(w) === "pentest",
              )}
              activeWorkspace={activeWsObj ?? null}
              allEnterprises={pentestAllEnterprises || !activeWsObj}
              onStatusToast={pushToast}
            />
          )}

          {surface === "project" && pentestExtraView === "tools" && (
            <ToolExecutionLogView
              projectId={activeWsObj?.slug || activeWsObj?.path || "*"}
              allEnterprises={pentestAllEnterprises || !activeWsObj}
            />
          )}

          {surface === "project" && pentestExtraView === "traffic" && (
            <TrafficAndWorkspaceView
              projectId={activeWsObj?.slug || activeWsObj?.path || "*"}
              workspacePath={activeWsObj?.path || ""}
              onStatusToast={pushToast}
            />
          )}

          {surface === "project" && pentestExtraView === "guard" && (
            <SecurityGuardView
              workspacePath={!pentestAllEnterprises ? selectedWorkspace || undefined : undefined}
              onStatusToast={pushToast}
            />
          )}

          {(() => {
            const effectiveProjectWs =
              activeWsObj ||
              (topAppMode === "pentest"
                ? bootstrap.workspaces.find(
                    (w) => !w.is_standalone && classifyWorkspaceAppMode(w) === "pentest",
                  ) ||
                  bootstrap.workspaces.find((w) => !w.is_standalone) ||
                  bootstrap.workspaces[0] ||
                  ({
                    path: "",
                    slug: "default",
                    display_name: selectedEnterpriseLabel || "全部企业",
                    project_mode: "pentest",
                    default_host: "host_local",
                    is_standalone: false,
                    runs_count: 0,
                  } as unknown as typeof bootstrap.workspaces[number])
                : null);
            if (surface !== "project" || pentestExtraView || !effectiveProjectWs) {
              return null;
            }
            const showPentestSub =
              (topAppMode === "pentest" ||
                effectiveProjectWs.project_mode === "src" ||
                effectiveProjectWs.project_mode === "pentest" ||
                effectiveProjectWs.project_mode === "ctf") &&
              pentestSubView !== "home";
            if (showPentestSub) {
              return (
                <Suspense
                  fallback={
                    <div className="flex-1 flex items-center justify-center text-xs text-[var(--text-muted)]">
                      加载测试项目工作台...
                    </div>
                  }
                >
                  <PentestWorkbenchView
                    projectId={
                      pentestAllEnterprises
                        ? "*"
                        : effectiveProjectWs.slug || effectiveProjectWs.path || "default"
                    }
                    projectName={
                      pentestAllEnterprises
                        ? "全部企业"
                        : selectedEnterpriseLabel ||
                          effectiveProjectWs.display_name ||
                          effectiveProjectWs.slug
                    }
                    workspace={effectiveProjectWs}
                    runs={pentestAllEnterprises && allPentestRuns.length > 0 ? allPentestRuns : runs}
                    archivedRunIds={archivedRunIds}
                    activeView={pentestSubView}
                    initialAssetTab={pentestAssetTab}
                    initialAssetTabNonce={pentestAssetTabNonce}
                    onChangeView={setPentestSubView}
                    onSelectRun={(runId) => {
                      const pool = pentestAllEnterprises && allPentestRuns.length > 0 ? allPentestRuns : runs;
                      const matched = pool.find((r) => r.id === runId);
                      const targetWs =
                        (pentestAllEnterprises ? pentestRunWsMap[runId] : undefined) ||
                        selectedWorkspace ||
                        effectiveProjectWs.path;
                      void openTaskSurface(
                        targetWs,
                        runId,
                        (matched?.title || matched?.goal || "").slice(0, 18),
                        matched,
                      );
                    }}
                    onToggleArchiveRun={handleToggleArchiveRun}
                    onTogglePinRun={async (runId, pinned) => {
                      const wsP = selectedWorkspace || effectiveProjectWs.path;
                      if (!wsP) return;
                      const updated = await setRunPinned(wsP, runId, pinned);
                      setRuns(updated);
                    }}
                    onLaunchWithTarget={(assetTarget) => {
                      setTarget(assetTarget);
                      setPrompt(`针对资产 ${assetTarget} 开展合规安全验证与证据采集`);
                      setPentestSubView("home");
                      setSurface("project");
                      pushToast(`已将 ${assetTarget} 设为当前靶标`);
                    }}
                    onStatusToast={pushToast}
                  />
                </Suspense>
              );
            }
            // Fig 12 Fix: When Pentest Mode + `全部企业` is active, render a clean Global All-Enterprises Console
            // (NO single-project WSL path, NO leaked single-project right-column files or memories!)
            if (topAppMode === "pentest" && pentestAllEnterprises) {
              const pentestProjCount = bootstrap.workspaces.filter(
                (w) => !w.is_standalone && classifyWorkspaceAppMode(w) === "pentest",
              ).length;
              return (
                <div
                  key="pentest-all-enterprises-console"
                  className="h-full overflow-y-auto bg-[var(--bg-canvas)] px-7 py-6 animate-view-enter"
                >
                  <div className="max-w-[1160px] mx-auto space-y-5">
                    <div className="flex flex-wrap items-end justify-between gap-3">
                      <div>
                        <h1 className="font-editorial-serif text-[28px] sm:text-[32px] font-normal text-[var(--text-primary)] tracking-[-0.015em] leading-tight">
                          全部企业
                        </h1>
                        <p className="text-[12px] text-[var(--text-muted)] mt-1">
                          渗透评估全局控制台 · 聚合 {pentestProjCount} 个渗透项目与全部资产目标
                        </p>
                      </div>
                    </div>

                    {composerElement}

                    <ProjectConsoleDashboard
                      projectId="*"
                      projectMode="pentest"
                      runs={allPentestRuns.length > 0 ? allPentestRuns : runs}
                      llmConfigured={Boolean(
                        (bootstrap.providers ?? []).some(
                          (p) => (p.models?.length ?? 0) > 0,
                        ) || (bootstrap.routing_groups?.length ?? 0) > 0,
                      )}
                      pendingApprovalsCount={globalPendingPermissions.length}
                      onSelectRun={(runId) => {
                        const pool = allPentestRuns.length > 0 ? allPentestRuns : runs;
                        const matched = pool.find((r) => r.id === runId);
                        const targetWs =
                          pentestRunWsMap[runId] ||
                          selectedWorkspace ||
                          effectiveProjectWs.path;
                        void openTaskSurface(
                          targetWs,
                          runId,
                          (matched?.title || matched?.goal || "").slice(0, 18),
                          matched,
                        );
                      }}
                      onNavigateWorkbench={(view) => {
                        setPentestSubView(view);
                        setSurface("project");
                      }}
                    />
                  </div>
                </div>
              );
            }

            return (
              <ProjectOverview
                key={JSON.stringify([effectiveProjectWs.path, effectiveProjectWs.project_mode, topAppMode, pentestAllEnterprises])}
                workspace={
                  selectedEnterpriseLabel && topAppMode === "pentest"
                    ? { ...effectiveProjectWs, display_name: selectedEnterpriseLabel }
                    : effectiveProjectWs
                }
                topAppMode={topAppMode}
                showAssetGraph={showAssetGraph}
                runs={runs}
                workspaceFiles={workspaceFiles}
                showHiddenFiles={showHiddenHandlerDir}
                onToggleShowHiddenFiles={handleToggleShowHiddenHandlerDir}
                checkpoint={checkpoint}
                skillsCount={bootstrap.total_skills_count}
                mcpCount={bootstrap.mcp_servers.length}
                metaRefreshNonce={projectMetaNonce}
                onSelectRun={(runId) => {
                  void openTaskSurface(
                    selectedWorkspace || effectiveProjectWs.path,
                    runId,
                    runs.find((r) => r.id === runId)?.goal.slice(0, 18),
                  );
                }}
                onNavigateWorkbench={(view) => {
                  setPentestSubView(view);
                  setSurface("project");
                }}
                onLaunchWithTarget={(assetTarget) => {
                  setTarget(assetTarget);
                  setPrompt(`针对资产 ${assetTarget} 开展合规安全验证与证据采集`);
                  pushToast(`已将 ${assetTarget} 设为当前靶标`);
                }}
                onOpenProjectGraph={showTaskGraph ? openMotivationGraphInCanvas : undefined}
                onOpenSituationCanvas={() => {
                  if (showAssetGraph && effectiveProjectWs.path) {
                    setAssetGraphPath(effectiveProjectWs.path);
                  }
                }}
                onOpenProjectSettings={(tab = "basics", memorySlug = null) => {
                  setProjectSettingsTab(tab);
                  setProjectSettingsMemorySlug(memorySlug);
                  setProjectSettingsOpen(true);
                }}
                onRefreshWorkspaceFiles={() => {
                  const wsP = selectedWorkspace || effectiveProjectWs.path;
                  return wsP
                    ? listWorkspaceFiles(
                        wsP,
                        showHiddenHandlerDirRef.current,
                      ).then(setWorkspaceFiles)
                    : Promise.resolve();
                }}
                onStatusToast={pushToast}
                composerElement={composerElement}
              />
            );
          })()}

          {surface === "task" && (
            <Suspense fallback={<div className="flex-1 flex items-center justify-center text-xs text-[var(--text-muted)]">加载任务工作台...</div>}>
            <TaskWorkbenchView
              workspacePath={selectedWorkspace}
              showTaskGraph={showTaskGraph}
              runId={selectedRunId}
              selectedHostEnv={selectedHostEnv}
              openTabs={openTabs}
              activeTabId={activeTabId}
              runningRunIds={runningRunIds}
              onSelectTab={(tab) => {
                void openTaskSurface(tab.workspacePath, tab.runId, tab.label);
              }}
              onCloseTab={(tabId) => {
                const remaining = openTabs.filter((t) => t.id !== tabId);
                setOpenTabs(remaining);
                if (activeTabId === tabId) {
                  if (remaining.length > 0) {
                    const next = remaining[remaining.length - 1];
                    void openTaskSurface(next.workspacePath, next.runId, next.label);
                  } else {
                    setActiveTabId(null);
                    setSelectedRunId(null);
                    setTarget("");
                    setGoal("");
                    setPrompt("");
                    setContextUsage(null);
                    setSurface("welcome");
                  }
                }
              }}
              workspaceFiles={workspaceFiles}
              graph={graph}
              chatMessages={displayedChatMessages}
              running={running}
              logs={logs}
              terminalOutput={terminalOutput}
              taskStreamEvents={taskStreamEvents}
              contextUsage={contextUsage}
              compactingContext={compactingContext}
              onCompactContext={handleCompactContext}
              externalAgents={bootstrap.external_agents}
              subagents={subagents}
              onRefreshSubagents={handleRefreshSubagents}
              backgroundTasks={mappedBackgroundTasks}
              onRefreshBackgroundTasks={handleRefreshBackgroundTasks}
              onOpenBackgroundTask={handleOpenBackgroundTask}
              onCancelBackgroundTask={handleCancelBackgroundTask}
              overlayBlocked={anyOverlayOpen}
              onOpenBrowserSettings={handleOpenBrowserSettings}
              sessionCapabilities={sessionCapabilities}
              executionSteps={executionSteps}
              drawerOpen={rightDrawerOpen}
              drawerWidth={rightDrawerWidth}
              onDrawerWidthChange={setRightDrawerWidth}
              onResetDrawerWidth={handleResetDrawerWidth}
              drawerTab={!showTaskGraph && drawerTab === "graph" ? "overview" : drawerTab}
              onSelectDrawerTab={setDrawerTab}
              onOpenDrawerTab={handleOpenDrawerTabStable}
              teamStatus={bootstrap.team_status}
              operatorName={operatorName}
              onRefreshGraph={refreshActiveGraph}
              onRefreshFiles={handleRefreshWorkspaceFilesStable}
              onRetryUserMessage={async (content, atts, messageId) => {
                if (running) return;
                if (messageId && selectedWorkspace && selectedRunId) {
                  try {
                    await truncateChatTurn(selectedWorkspace, selectedRunId, messageId);
                  } catch {
                    // ignore in browser preview
                  }
                  setChatMessages((prev) => {
                    const idx = prev.findIndex((m) => m.id === messageId);
                    return idx >= 0 ? prev.slice(0, idx) : prev;
                  });
                }
                pushToast("正在原地重新生成回复...");
                await handleLaunch(atts, content);
              }}
              onEditUserMessage={async (content, atts, messageId) => {
                if (running) return;
                if (messageId && selectedWorkspace && selectedRunId) {
                  try {
                    await truncateChatTurn(selectedWorkspace, selectedRunId, messageId);
                  } catch {
                    // ignore in browser preview
                  }
                  setChatMessages((prev) => {
                    const idx = prev.findIndex((m) => m.id === messageId);
                    return idx >= 0 ? prev.slice(0, idx) : prev;
                  });
                }
                pushToast("已更新指令并原地重新生成...");
                await handleLaunch(atts, content);
              }}
              onOpenFolder={(p) =>
                void openLocalPath(p).catch((e) =>
                  pushToast(`打开目录失败: ${String(e)}`),
                )
              }
              onStatusToast={pushToast}
              pendingSideChatQuestion={pendingSideChatQuestion}
              onConsumePendingSideChatQuestion={() => setPendingSideChatQuestion(null)}
              providers={bootstrap.providers}
              routingGroups={bootstrap.routing_groups}
              activeModelLabel={selectedModelLabel}
              composerElement={composerElement}
              bottomTerminalElement={
                <BottomTerminalPanel
                  open={bottomTerminalOpen}
                  height={bottomTerminalHeight}
                  onHeightChange={setBottomTerminalHeight}
                  onClose={() => setBottomTerminalOpen(false)}
                  activeTab={bottomTerminalTab}
                  onChangeTab={setBottomTerminalTab}
                  defaultHostId={defaultPoolHostId}
                  wslAsHostEnabled={hostPoolCfg.wsl_as_host_enabled}
                  defaultWindowsShell={hostPoolCfg.windows_shell}
                  hosts={hostsList}
                  externalAgents={bootstrap.external_agents}
                  windowsShells={windowsShells}
                  workspacePath={selectedWorkspace}
                  terminalOutput={terminalOutput}
                  taskStreamEvents={taskStreamEvents}
                  graph={graph}
                  activeInstall={activeToolInstall}
                  onClearInstallLog={() => setActiveToolInstall(null)}
                  onStatusToast={pushToast}
                />
              }
            />
            </Suspense>
          )}

          {surface === "hosts" && (
            <Suspense fallback={<div className="flex-1 flex items-center justify-center text-xs text-[var(--text-muted)]">加载主机池...</div>}>
            <HostsView
              hosts={hostsList}
              hostPoolCfg={hostPoolCfg}
              windowsShells={windowsShells}
              selectedHostId={selectedHostInPool}
              activeTab={hostWorkspaceTab}
              onChangeTab={setHostWorkspaceTab}
              recentRuns={[...runs, ...(bootstrap.standalone_runs ?? []).map((s) => s.run)]}
              workspacePath={selectedWorkspace}
              operatorName={userProfile.nickname || operatorName}
              operatorAvatarUrl={userProfile.avatar_data_url}
              onSelectHost={setSelectedHostInPool}
              onHostsUpdated={setHostsList}
              onHostPoolCfgUpdated={setHostPoolCfg}
              onStatusToast={pushToast}
              onHostsChanged={() => {
                void refreshHostPool();
                void refreshBootstrap();
              }}
            />
            </Suspense>
          )}

          {surface === "agents" && (
            <Suspense fallback={<div className="flex-1 flex items-center justify-center text-xs text-[var(--text-muted)]">加载智能体中心...</div>}>
              <AgentsCenterView
                availableSkills={bootstrap.skills}
                availableMcps={bootstrap.mcp_servers}
                availableSecurityTools={bootstrap.security_tools}
                availableModels={bootstrap.providers.flatMap((p) => p.models ?? [])}
              />
            </Suspense>
          )}

          {surface === "kb" && (
            <Suspense fallback={<div className="flex-1 flex items-center justify-center text-xs text-[var(--text-muted)]">加载三档实战知识库...</div>}>
            <TacticalKbView
              gatewayListen={bootstrap.gateway_status.listen}
              onStatusToast={pushToast}
            />
            </Suspense>
          )}

          {surface === "arsenal" && (
            <Suspense fallback={<div className="flex-1 flex items-center justify-center text-xs text-[var(--text-muted)]">加载军火库...</div>}>
            <ArsenalView
              workspacePath={selectedWorkspace}
              selectedRunId={selectedRunId}
              skills={bootstrap.skills}
              totalSkillsCount={bootstrap.total_skills_count}
              skillLibraryState={bootstrap.skill_library_state}
              securityTools={bootstrap.security_tools}
              missingSkills={bootstrap.missing_skills}
              weaponsScripts={bootstrap.weapons_scripts}
              mcpServers={bootstrap.mcp_servers}
              externalAgents={bootstrap.external_agents}
              providers={bootstrap.providers}
              routingGroups={bootstrap.routing_groups}
              gatewayListen={bootstrap.gateway_status.listen}
              egressLocked={bootstrap.gateway_status.egress_locked}
              initialTab={arsenalInitialTab}
              activeInstall={activeToolInstall}
              onStartToolInstall={handleStartToolInstall}
              onStartPackInstall={handleStartPackInstall}
              onOpenBottomTerminal={() => {
                setBottomTerminalOpen(true);
                setBottomTerminalTab("terminal");
              }}
              onUpdateSecurityTools={(tools) =>
                setBootstrap((prev) =>
                  prev ? { ...prev, security_tools: tools } : prev,
                )
              }
              onUpdateExternalAgents={(agents) =>
                setBootstrap((prev) =>
                  prev ? { ...prev, external_agents: agents } : prev,
                )
              }
              onRefreshBootstrap={refreshBootstrap}
              onInsertPrompt={(text) => {
                setPrompt((prev) => `${text}${prev}`);
                setSurface("welcome");
              }}
              onStatusToast={pushToast}
            />
            </Suspense>
          )}

          {surface === "settings" && (
            <Suspense fallback={<div className="flex-1 flex items-center justify-center text-xs text-[var(--text-muted)]">加载设置中心...</div>}>
            <SettingsView
              bootstrap={bootstrap}
              initialTab={settingsInitialTab}
              onRefreshBootstrap={refreshBootstrap}
              onThemeChange={applyTheme}
              onSelectComposerModel={(label, group) => {
                setSelectedModelLabel(label);
                if (group) setSelectedGroup(group);
              }}
              updateDownloadProgress={updateDownloadProgress}
              onStatusToast={pushToast}
            />
            </Suspense>
          )}

          {/* Global Fallback Permission Card when requesting run is NOT currently displayed in TaskWorkbenchView */}
          {(() => {
            const bgPerms = globalPendingPermissions.filter(
              (p) => surface !== "task" || !selectedRunId || p.run_id !== selectedRunId,
            );
            if (bgPerms.length === 0) return null;
            return (
              <div className="fixed bottom-16 right-6 z-50 w-[380px] max-w-[92vw] space-y-2">
                {bgPerms.slice(0, 2).map((perm) => (
                  <div
                    key={perm.request_id}
                    className="p-3.5 rounded-2xl bg-[var(--bg-popover)] border border-amber-500/45 shadow-2xl text-xs space-y-2"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-semibold text-amber-300 truncate">
                        待审批操作：{perm.tool_name}
                      </span>
                      <span className="text-[10px] font-mono text-[var(--text-muted)] shrink-0">
                        {perm.run_id.slice(0, 12)}
                      </span>
                    </div>
                    <div className="text-[11px] font-mono text-[var(--text-primary)] bg-[var(--bg-canvas)] px-2.5 py-1.5 rounded-xl border border-[var(--border-subtle)] break-all max-h-20 overflow-y-auto">
                      {perm.preview}
                    </div>
                    <div className="text-[11px] text-[var(--text-secondary)] leading-snug">
                      {perm.reason}
                    </div>
                    <div className="flex items-center justify-end gap-1.5 pt-1">
                      {(
                        [
                          ["deny", "拒绝", "border-rose-500/40 text-rose-300 bg-rose-500/12 hover:bg-rose-500/20"],
                          ["allow_once", "允许一次", "border-[var(--border-strong)] text-[var(--text-primary)] bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)]"],
                          ["allow_session", "本会话放行", "border-emerald-500/45 text-emerald-300 bg-emerald-500/15 hover:bg-emerald-500/25"],
                        ] as Array<[PermissionDecisionKind, string, string]>
                      ).map(([dec, lbl, cls]) => (
                        <button
                          key={dec}
                          type="button"
                          onClick={async () => {
                            try {
                              await answerPermission(perm.request_id, dec);
                              setGlobalPendingPermissions((prev) =>
                                prev.filter((x) => x.request_id !== perm.request_id),
                              );
                            } catch (e) {
                              pushToast(`响应审批失败: ${String(e)}`);
                            }
                          }}
                          className={`px-2.5 py-1 rounded-full border text-[11px] font-medium transition ${cls}`}
                        >
                          {lbl}
                        </button>
                      ))}
                    </div>
                  </div>
                ))}
              </div>
            );
          })()}

          {/* Subtle Bottom Toast */}
          {toast && (
            <div className="fixed bottom-5 right-6 z-50 px-4 py-2 rounded-xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl text-xs text-[var(--text-primary)]">
              {toast}
            </div>
          )}
        </main>

        {/* Bottom Docked Terminal on non-task surfaces (AnimatePresence smoothly glides open & close) */}
        {surface !== "task" && !(surface === "hosts" && hostWorkspaceTab === "terminal") && (
          <BottomTerminalPanel
            open={bottomTerminalOpen}
            height={bottomTerminalHeight}
            onHeightChange={setBottomTerminalHeight}
            onClose={() => setBottomTerminalOpen(false)}
            activeTab={bottomTerminalTab}
            onChangeTab={setBottomTerminalTab}
            defaultHostId={defaultPoolHostId}
            wslAsHostEnabled={hostPoolCfg.wsl_as_host_enabled}
            defaultWindowsShell={hostPoolCfg.windows_shell}
            hosts={hostsList}
            externalAgents={bootstrap.external_agents}
            windowsShells={windowsShells}
            workspacePath={selectedWorkspace}
            terminalOutput={terminalOutput}
            taskStreamEvents={taskStreamEvents}
            graph={graph}
            activeInstall={activeToolInstall}
            onClearInstallLog={() => setActiveToolInstall(null)}
            onStatusToast={pushToast}
          />
        )}
        </div>

        {/* Unified Lightweight Built-in Canvas Workbench (CodeMirror 6 + HTML5 Canvas 2D Graphs) */}
        <UnifiedCanvasPane
          open={unifiedCanvasOpen && visibleCanvasTabs.length > 0}
          tabs={visibleCanvasTabs}
          activeTabId={activeCanvasTabId}
          researchGraph={showTaskGraph && unifiedCanvasOpen ? graph : null}
          teamStatus={bootstrap.team_status}
          onSelectTab={setActiveCanvasTabId}
          onCloseTab={(tabId) => {
            setCanvasTabs((prev) => {
              const remaining = prev.filter((t) => t.id !== tabId);
              if (activeCanvasTabId === tabId) {
                setActiveCanvasTabId(remaining[remaining.length - 1]?.id ?? null);
              }
              if (remaining.length === 0) setUnifiedCanvasOpen(false);
              return remaining;
            });
          }}
          onCollapse={() => setUnifiedCanvasOpen(false)}
          onFileSaved={() => {
            if (selectedWorkspace) {
              void listWorkspaceFiles(selectedWorkspace, showHiddenHandlerDirRef.current)
                .then(setWorkspaceFiles)
                .catch(() => {});
            }
          }}
          onStatusToast={pushToast}
        />
      </div>

      {/* Ctrl+K Search Palette (conditionally mounted: 0 idle hooks/useMemo when closed) */}
      {searchOpen && (
        <GlobalSearchModal
          open={searchOpen}
          onClose={() => setSearchOpen(false)}
          workspaces={bootstrap.workspaces.filter(
            (w) => w.is_standalone || classifyWorkspaceAppMode(w) === topAppMode,
          )}
          runs={runs}
          standaloneRuns={(bootstrap.standalone_runs ?? []).filter((item) => {
            const assigned = standaloneRunModeMap[item.run.id] ?? "contest";
            return assigned === topAppMode;
          })}
          selectedWorkspace={selectedWorkspace}
          nodes={showTaskGraph ? graph?.nodes ?? [] : []}
          skills={bootstrap.skills}
          onSelectWorkspace={(wsPath) => {
            setSelectedWorkspace(wsPath);
            setDrilledProjectPath(wsPath);
            setSurface("project");
            void refreshWorkspaceData(wsPath, null);
          }}
          onSelectRun={(runId, wsPath) => {
            void openTaskSurface(wsPath || selectedWorkspace, runId);
          }}
          onSelectNode={(node) => {
            if (!showTaskGraph) return;
            void openTaskSurface(selectedWorkspace, node.run_id);
            setRightDrawerOpen(true);
            setDrawerTab("graph");
          }}
          onInsertSkill={(skillName) => {
            setPrompt((prev) => {
              const trimmed = prev.trim();
              return trimmed ? `/${skillName} ${trimmed}` : `/${skillName} `;
            });
            if (surface !== "task" && surface !== "project") {
              setSurface("welcome");
            }
          }}
        />
      )}

      {/* Create Project Modal (conditionally mounted) */}
      {createProjectOpen && (
        <CreateProjectModal
          open={createProjectOpen}
          hostEnvironments={bootstrap.host_environments}
          defaultHostId={selectedHostEnv}
          onClose={() => setCreateProjectOpen(false)}
          onCreate={async ({ displayName, sourceDir, defaultHost }) => {
            const effectiveMode = topAppMode === "contest" ? "ctf" : "pentest";
            const created = await createWorkspace(displayName, {
              displayName,
              sourceDir,
              defaultHost,
              projectMode: effectiveMode,
            });
            tagWorkspaceAppMode(created.path, topAppMode);
            await refreshBootstrap();
            setSelectedWorkspace(created.path);
            setDrilledProjectPath(created.path);
            setPentestAllEnterprises(false);
            setSurface("project");
            void refreshWorkspaceData(created.path, null);
            pushToast(
              `已创建${topAppMode === "contest" ? "比赛" : "渗透"}项目: ${created.display_name || created.slug}`,
            );
          }}
        />
      )}

      {/* ClawsGO Project Settings Modal (conditionally mounted) */}
      {projectSettingsOpen && activeWsObj?.path && (
        <ProjectSettingsModal
          open={projectSettingsOpen}
          initialTab={projectSettingsTab}
          initialMemorySlug={projectSettingsMemorySlug}
          workspace={activeWsObj}
          operatorName={operatorName}
          hostEnvironments={bootstrap.host_environments}
          skills={bootstrap.skills}
          mcpServers={bootstrap.mcp_servers}
          externalAgents={bootstrap.external_agents}
          gatewayListen={bootstrap.gateway_status.listen}
          onClose={() => setProjectSettingsOpen(false)}
          onRefreshBootstrap={refreshBootstrap}
          onProjectUpdated={async () => {
            setProjectMetaNonce((n) => n + 1);
            if (selectedWorkspace) {
              await listWorkspaceFiles(
                selectedWorkspace,
                showHiddenHandlerDirRef.current,
              )
                .then(setWorkspaceFiles)
                .catch(() => {});
            }
          }}
          onJumpToArsenal={(aTab) => {
            setArsenalInitialTab(aTab);
            setSurface("arsenal");
          }}
          onStatusToast={pushToast}
        />
      )}

      {/* User Profile Modal (Avatar 256x256 PNG + Nickname sync across app) */}
      {profileModalOpen && (
        <ProfileModal
          open={profileModalOpen}
          profile={userProfile}
          onClose={() => setProfileModalOpen(false)}
          onProfileSaved={(saved) => {
            setUserProfile(saved);
            setOperatorName(saved.nickname);
          }}
          onStatusToast={pushToast}
        />
      )}

      {/* Unified Create / Join LAN Red Team Modal */}
      {teamCreateJoinOpen && (
        <TeamCreateJoinModal
          open={teamCreateJoinOpen}
          profile={userProfile}
          activeWorkspacePath={selectedWorkspace}
          onClose={() => setTeamCreateJoinOpen(false)}
          onTeamConnected={(st) => {
            setBootstrap((prev) => (prev ? { ...prev, team_status: st } : prev));
            setSpaceMode("team");
          }}
          onStatusToast={pushToast}
        />
      )}

      {/* Cobalt Strike-style LAN Red Team Manage Modal */}
      {teamManageOpen && (
        <TeamManageModal
          open={teamManageOpen}
          teamStatus={bootstrap.team_status}
          personalWorkspaces={bootstrap.workspaces}
          onClose={() => setTeamManageOpen(false)}
          onTeamUpdated={(st) => {
            setBootstrap((prev) => (prev ? { ...prev, team_status: st } : prev));
            if (!st.active) setSpaceMode("personal");
          }}
          onOpenTeamProject={(proj) => {
            if (!proj.path) return;
            setSpaceMode("team");
            setSelectedWorkspace(proj.path);
            setDrilledProjectPath(proj.path);
            setSurface("project");
            void refreshWorkspaceData(proj.path, null);
          }}
          onStatusToast={pushToast}
        />
      )}

      {/* Legacy LAN Team Collaboration Modal (retained for fallback compatibility) */}
      {teamModalOpen && (
        <TeamRoomModal
          open={teamModalOpen}
          onClose={() => setTeamModalOpen(false)}
          workspacePath={selectedWorkspace}
          gatewayListen={bootstrap.gateway_status.listen}
          teamStatus={bootstrap.team_status}
          operatorName={operatorName}
          onChangeOperatorName={setOperatorName}
          onTeamStatusChanged={(st) =>
            setBootstrap((prev) => (prev ? { ...prev, team_status: st } : prev))
          }
          onStatusToast={pushToast}
        />
      )}

      {/* Centered Floating Settings Modal (M5 §6.4 — Ctrl+, without leaving active chat/terminal) */}
      <SettingsModal
        open={settingsModalOpen}
        initialSection={settingsModalSection}
        onClose={() => setSettingsModalOpen(false)}
        userProfile={userProfile}
        onOpenProfileModal={() => setProfileModalOpen(true)}
        onOpenTeamModal={() =>
          bootstrap.team_status.active ? setTeamManageOpen(true) : setTeamCreateJoinOpen(true)
        }
        egressLocked={bootstrap.gateway_status.egress_locked}
        onToggleEgressLock={() => {
          const nextLocked = !bootstrap.gateway_status.egress_locked;
          setBootstrap((prev) =>
            prev
              ? {
                  ...prev,
                  gateway_status: {
                    ...prev.gateway_status,
                    egress_locked: nextLocked,
                  },
                }
              : prev,
          );
          pushToast(nextLocked ? "已开启离线单兵断网锁" : "已关闭离线断网锁");
        }}
        onStatusToast={pushToast}
        renderLegacySettingsTab={(tab) => (
          <Suspense
            fallback={
              <div className="py-10 text-center text-xs text-[var(--text-muted)]">
                加载设置模块...
              </div>
            }
          >
            <SettingsView
              bootstrap={bootstrap}
              initialTab={tab}
              embedded
              onRefreshBootstrap={refreshBootstrap}
              onThemeChange={applyTheme}
              onSelectComposerModel={(label, group) => {
                setSelectedModelLabel(label);
                if (group) setSelectedGroup(group);
              }}
              updateDownloadProgress={updateDownloadProgress}
              onStatusToast={pushToast}
            />
          </Suspense>
        )}
      />

      {/* Global Situation Map Workbench Modal (accessible from TitleBar on any screen) */}
      {globalAssetGraphOpen && activeWsObj?.path && (
        <Suspense
          fallback={
            <div className="fixed inset-0 z-[80] flex items-center justify-center bg-black/65 backdrop-blur-xs">
              <div className="px-4 py-2.5 rounded-full bg-[var(--bg-popover)] border border-[var(--border-strong)] text-xs text-[var(--text-primary)] shadow-2xl">
                正在加载全局态势图工作台...
              </div>
            </div>
          }
        >
          <AssetGraphModal
            open={globalAssetGraphOpen}
            workspace={activeWsObj}
            onClose={() => setAssetGraphPath(null)}
            onJumpToRun={(runId) => {
              setAssetGraphPath(null);
              void openTaskSurface(activeWsObj.path, runId);
            }}
            onLaunchWithTarget={(t) => {
              setAssetGraphPath(null);
              setSelectedWorkspace(activeWsObj.path);
              setTarget(t);
              setSurface("welcome");
            }}
            onStatusToast={pushToast}
          />
        </Suspense>
      )}
    </div>
  );
}

export default App;
