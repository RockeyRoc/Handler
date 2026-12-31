import React, { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  Activity,
  AlertCircle,
  Award,
  Bot,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  Eye,
  EyeOff,
  FileCode2,
  FileImage,
  FileJson,
  FilePlus2,
  FileText,
  Folder,
  FolderOpen,
  FolderPlus,
  GitBranch,
  Globe,
  Layers,
  Maximize2,
  MessageSquare,
  Minimize2,
  MoreHorizontal,
  PanelRight,
  Plus,
  RefreshCw,
  Search,
  Terminal,
  X,
} from "lucide-react";
import {
  createWorkspaceEntry,
  hackerBrowserHide,
  listWorkspaceDir,
  listWorkspaceFiles,
  openLocalPath,
  pickLocalFilesDialog,
  stageWorkspaceFilesFromPaths,
} from "../api/bridge";
import { v080Rpc, type RunUsageSummaryDto } from "../api/v080Rpc";
import {
  extractFilesFromDataTransfer,
  isExternalFileDrag,
  uploadBrowserFileSmart,
} from "../utils/fileUpload";
import type {
  ActivityLogEntry,
  CapabilityKind,
  DrawerTab,
  ExecutionStepRecord,
  ExternalAgentStatusDto,
  GroupTelemetry,
  PromptProfile,
  ProviderSummaryDto,
  ResearchGraph,
  RunContextUsage,
  SessionCapabilityRecord,
  StepKind,
  SubagentSummaryDto,
  TaskStreamEvent,
  TeamRoomStatus,
  WorkspaceFileDto,
} from "../types/handler";
import {
  BackgroundTasksDockedPanel,
  type BackgroundTaskItem,
} from "./BackgroundTasksDrawer";
import { AgentBrandIcon } from "./BrandIcons";
import { SideChatPanel } from "./SideChatPanel";
import { SubagentsDockedPanel } from "./SubagentDrawer";

const HackerBrowserPane = React.lazy(() =>
  import("./HackerBrowserPane").then((m) => ({ default: m.HackerBrowserPane })),
);
const InteractivePtyTerminal = React.lazy(() =>
  import("./InteractivePtyTerminal").then((m) => ({ default: m.InteractivePtyTerminal })),
);
const ResearchGraphView = React.lazy(() =>
  import("./ResearchGraphView").then((m) => ({ default: m.ResearchGraphView })),
);

interface RightDrawerProps {
  open: boolean;
  width?: number;
  isResizing?: boolean;
  overlayBlocked?: boolean;
  onOpenBrowserSettings?: () => void;
  drawerRef?: React.RefObject<HTMLElement | null>;
  activeTab: DrawerTab;
  onSelectTab: (tab: DrawerTab) => void;
  workspacePath: string;
  runId?: string | null;
  selectedHostEnv?: string;
  workspaceFiles: WorkspaceFileDto[];
  showHiddenFiles?: boolean;
  onToggleShowHiddenFiles?: () => void;
  activeFilePath?: string | null;
  onOpenWorkspaceFile?: (relPath: string) => void;
  graph: ResearchGraph | null;
  taskStreamEvents?: TaskStreamEvent[];
  logs: ActivityLogEntry[];
  terminalOutput: string;
  contextUsage?: RunContextUsage | null;
  compactingContext?: boolean;
  onCompactContext?: () => Promise<void>;
  externalAgents?: ExternalAgentStatusDto[];
  subagents?: SubagentSummaryDto[];
  onRefreshSubagents?: () => void;
  backgroundTasks?: BackgroundTaskItem[];
  onRefreshBackgroundTasks?: () => void;
  onOpenBackgroundTask?: (item: BackgroundTaskItem) => void;
  onCancelBackgroundTask?: (taskId: string) => void;
  sessionCapabilities?: SessionCapabilityRecord[];
  executionSteps?: ExecutionStepRecord[];
  focusedNodeId?: string | null;
  onFocusGraphNode?: (nodeId: string) => void;
  teamStatus: TeamRoomStatus;
  operatorName: string;
  onRefreshGraph: () => Promise<void>;
  onRefreshFiles: () => Promise<void>;
  onStatusToast: (msg: string) => void;
  pendingSideChatQuestion?: string | null;
  onConsumePendingSideChatQuestion?: () => void;
  providers?: ProviderSummaryDto[];
  routingGroups?: GroupTelemetry[];
  activeModelLabel?: string;
  activePromptProfile?: PromptProfile;
}

type OverviewSection = "usage" | "results" | "steps" | "deliverables" | "subagents";

interface WorkspaceTreeNode {
  name: string;
  relPath: string;
  isDir: boolean;
  sizeBytes: number;
  children: WorkspaceTreeNode[];
}

interface PlanStepEntry {
  id: string;
  globalSeq: number;
  phase: string;
  stepKind: StepKind;
  title: string;
  detail: string;
  status: "done" | "running" | "error" | "pending";
  elapsedMs?: number | null;
  evidencePath?: string | null;
  nodeId?: string;
}

const STEP_KIND_META: Record<StepKind, { label: string; cls: string }> = {
  plan: { label: "plan", cls: "bg-slate-500/20 text-slate-300" },
  recon: { label: "recon", cls: "bg-cyan-500/20 text-cyan-300" },
  action: { label: "action", cls: "bg-sky-500/20 text-sky-300" },
  exploit: { label: "exploit", cls: "bg-orange-500/20 text-orange-300" },
  verify: { label: "verify", cls: "bg-indigo-500/20 text-indigo-300" },
  pivot: { label: "pivot", cls: "bg-amber-500/20 text-amber-300" },
  verdict: { label: "verdict", cls: "bg-emerald-500/20 text-emerald-300" },
};

const CAPABILITY_KIND_META: Record<
  CapabilityKind,
  { icon: string; title: string; cls: string }
> = {
  credential: {
    icon: "🔑",
    title: "凭证/Token",
    cls: "bg-amber-500/15 border-amber-500/35 text-amber-200",
  },
  file_read: {
    icon: "📂",
    title: "文件读取",
    cls: "bg-cyan-500/15 border-cyan-500/35 text-cyan-200",
  },
  file_write: {
    icon: "✏️",
    title: "文件写入",
    cls: "bg-sky-500/15 border-sky-500/35 text-sky-200",
  },
  endpoint: {
    icon: "🌐",
    title: "敏感端点",
    cls: "bg-indigo-500/15 border-indigo-500/35 text-indigo-200",
  },
  secret: {
    icon: "🧩",
    title: "密钥/算法",
    cls: "bg-purple-500/15 border-purple-500/35 text-purple-200",
  },
  rce: {
    icon: "💻",
    title: "代码执行",
    cls: "bg-rose-500/15 border-rose-500/35 text-rose-200",
  },
};

function inferStepKind(rawKind: string, title: string): StepKind {
  const k = (rawKind || "").toLowerCase();
  const t = (title || "").toLowerCase();
  if (k === "plan" || k === "recon" || k === "action" || k === "exploit" || k === "verify" || k === "pivot" || k === "verdict") {
    return k as StepKind;
  }
  if (k === "verdict" || t.includes("flag") || t.includes("战果") || t.includes("confirmed")) return "verdict";
  if (k === "lesson" || t.includes("pivot") || t.includes("思路切换") || t.includes("死胡同")) return "pivot";
  if (t.includes("验证") || t.includes("verify") || t.includes("解锁能力") || k === "observer") return "verify";
  if (t.includes("利用") || t.includes("exploit") || t.includes("sqlmap") || t.includes("payload") || t.includes("脚本")) return "exploit";
  if (k === "explore" || t.includes("探测") || t.includes("扫描") || t.includes("指纹") || t.includes("信息收集") || k === "surface") return "recon";
  if (k === "hypothesis" || t.includes("计划") || t.includes("scope")) return "plan";
  return "action";
}

function isNarrationNoise(title: string): boolean {
  const t = title.trim();
  if (!t) return true;
  if (
    t.startsWith("Worker 又早停") ||
    t.startsWith("我需要") ||
    t.startsWith("让我先") ||
    t.startsWith("接下来我") ||
    t.includes("误判登录")
  ) {
    return true;
  }
  const low = t.toLowerCase();
  // Filter pure internal workspace housekeeping from Execution Plan
  if (
    low === "探索目录: ." ||
    low === "探索目录: artifacts" ||
    low === "探索目录: scratch" ||
    low === "探索目录: reports" ||
    low.startsWith("探索目录: artifacts/run_") ||
    low.endsWith("workspace.toml") ||
    (low.startsWith("读取文件:") && low.includes("worker_") && low.endsWith(".log")) ||
    low.startsWith("查询后台任务:")
  ) {
    return true;
  }
  return false;
}

const CANONICAL_PHASE_ORDER = [
  "侦察与攻击面",
  "分析与执行",
  "漏洞利用与串联",
  "验证与裁决",
  "思路切换",
  "报告汇总",
];

function stepBatchFamily(step: PlanStepEntry): { key: string; label: string } | null {
  const t = step.title.trim();
  const low = t.toLowerCase();
  if (low.includes("kali_http_request") || /^http\s+(get|post|put|delete|head|options|patch)\b/i.test(t)) {
    return { key: "http_probe", label: "HTTP 请求探测" };
  }
  if (low.startsWith("读取文件:") || low.startsWith("read:")) {
    return { key: "file_read", label: "文件读取" };
  }
  if (low.startsWith("探索目录:") || low.startsWith("glob:") || low.startsWith("grep:")) {
    return { key: "dir_search", label: "目录与检索" };
  }
  if (low.startsWith("执行命令:")) {
    return { key: "shell_exec", label: "Shell 命令执行" };
  }
  return null;
}

type PlanDisplayRow =
  | { kind: "single"; step: PlanStepEntry }
  | {
      kind: "batch";
      id: string;
      familyLabel: string;
      steps: PlanStepEntry[];
      doneCount: number;
      errorCount: number;
      runningCount: number;
      avgMs: number | null;
      stepKind: StepKind;
    };

function foldConsecutivePlanSteps(steps: PlanStepEntry[]): PlanDisplayRow[] {
  const rows: PlanDisplayRow[] = [];
  let i = 0;
  while (i < steps.length) {
    const fam = stepBatchFamily(steps[i]);
    if (!fam) {
      rows.push({ kind: "single", step: steps[i] });
      i += 1;
      continue;
    }
    let j = i + 1;
    while (j < steps.length) {
      const nextFam = stepBatchFamily(steps[j]);
      if (!nextFam || nextFam.key !== fam.key) break;
      j += 1;
    }
    const slice = steps.slice(i, j);
    if (slice.length === 1) {
      rows.push({ kind: "single", step: slice[0] });
    } else {
      const doneCount = slice.filter((s) => s.status === "done").length;
      const errorCount = slice.filter((s) => s.status === "error").length;
      const runningCount = slice.filter((s) => s.status === "running").length;
      const durations = slice.map((s) => s.elapsedMs).filter((ms): ms is number => typeof ms === "number");
      const avgMs =
        durations.length > 0
          ? Math.round(durations.reduce((a, b) => a + b, 0) / durations.length)
          : null;
      rows.push({
        kind: "batch",
        id: `batch_${slice[0].id}_${slice.length}`,
        familyLabel: fam.label,
        steps: slice,
        doneCount,
        errorCount,
        runningCount,
        avgMs,
        stepKind: slice[0].stepKind,
      });
    }
    i = j;
  }
  return rows;
}

function phaseLabelZh(phase: string): string {
  const p = (phase || "").toLowerCase();
  if (p.includes("recon") || p.includes("scope") || p.includes("surface")) return "侦察与攻击面";
  if (p.includes("exploit") || p.includes("chain")) return "漏洞利用与串联";
  if (p.includes("jev") || p.includes("verif") || p.includes("confirm")) return "验证与裁决";
  if (p.includes("pivot")) return "思路切换";
  if (p.includes("report")) return "报告汇总";
  return "分析与执行";
}

function isHiddenHandlerPath(relPath: string): boolean {
  const norm = relPath.replace(/\\/g, "/").replace(/^\/+|\/+$/g, "");
  return norm === ".handler" || norm.startsWith(".handler/");
}

function buildWorkspaceTree(
  files: WorkspaceFileDto[],
  showHiddenFiles = false,
): WorkspaceTreeNode[] {
  const root: WorkspaceTreeNode = {
    name: "",
    relPath: "",
    isDir: true,
    sizeBytes: 0,
    children: [],
  };

  for (const f of files) {
    if (!showHiddenFiles && isHiddenHandlerPath(f.relative_path)) continue;
    const clean = f.relative_path.replace(/\\/g, "/").replace(/^\/+|\/+$/g, "");
    if (!clean) continue;
    const parts = clean.split("/");
    let cur = root;
    for (let i = 0; i < parts.length; i += 1) {
      const part = parts[i];
      const isLast = i === parts.length - 1;
      const rel = parts.slice(0, i + 1).join("/");
      let child = cur.children.find((c) => c.name === part);
      if (!child) {
        child = {
          name: part,
          relPath: rel,
          isDir: isLast ? f.is_dir : true,
          sizeBytes: isLast ? f.size_bytes : 0,
          children: [],
        };
        cur.children.push(child);
      } else if (isLast && !f.is_dir) {
        child.isDir = false;
        child.sizeBytes = f.size_bytes;
      }
      cur = child;
    }
  }

  const sortRec = (nodes: WorkspaceTreeNode[]) => {
    nodes.sort((a, b) => {
      if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
      return a.name.toLowerCase().localeCompare(b.name.toLowerCase());
    });
    for (const n of nodes) {
      if (n.children.length > 0) sortRec(n.children);
    }
  };
  sortRec(root.children);
  return root.children;
}

function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(1)} MB`;
}

function fileIconForName(name: string): React.ReactNode {
  const low = name.toLowerCase();
  if (low.endsWith(".json") || low.endsWith(".yaml") || low.endsWith(".yml") || low.endsWith(".toml")) {
    return <FileJson className="w-3.5 h-3.5 text-amber-300 shrink-0" />;
  }
  if (low.endsWith(".png") || low.endsWith(".jpg") || low.endsWith(".jpeg") || low.endsWith(".svg") || low.endsWith(".webp")) {
    return <FileImage className="w-3.5 h-3.5 text-emerald-300 shrink-0" />;
  }
  if (low.endsWith(".md") || low.endsWith(".txt") || low.endsWith(".log")) {
    return <FileText className="w-3.5 h-3.5 text-sky-300 shrink-0" />;
  }
  return <FileCode2 className="w-3.5 h-3.5 text-indigo-300 shrink-0" />;
}

export const RightDrawer: React.FC<RightDrawerProps> = React.memo(({
  open,
  width = 360,
  isResizing = false,
  overlayBlocked = false,
  onOpenBrowserSettings,
  drawerRef,
  activeTab,
  onSelectTab,
  workspacePath,
  runId,
  selectedHostEnv = "host_local",
  workspaceFiles,
  showHiddenFiles,
  onToggleShowHiddenFiles,
  activeFilePath = null,
  onOpenWorkspaceFile,
  graph,
  taskStreamEvents = [],
  logs,
  terminalOutput,
  contextUsage = null,
  compactingContext = false,
  onCompactContext,
  externalAgents = [],
  subagents = [],
  onRefreshSubagents,
  backgroundTasks = [],
  onRefreshBackgroundTasks,
  onOpenBackgroundTask,
  onCancelBackgroundTask,
  sessionCapabilities = [],
  executionSteps = [],
  focusedNodeId = null,
  onFocusGraphNode,
  teamStatus,
  operatorName,
  onRefreshGraph,
  onRefreshFiles,
  onStatusToast,
  pendingSideChatQuestion,
  onConsumePendingSideChatQuestion,
  providers = [],
  routingGroups = [],
  activeModelLabel,
  activePromptProfile,
}) => {
  const [openSections, setOpenSections] = useState<Record<OverviewSection, boolean>>({
    usage: true,
    results: true,
    steps: true,
    deliverables: true,
    subagents: false,
  });
  const [expandedDirs, setExpandedDirs] = useState<Record<string, boolean>>({
    artifacts: true,
    uploads: true,
    reports: true,
    scratch: true,
  });
  const [terminalSubMode, setTerminalSubMode] = useState<"pty" | "stream">("pty");
  const [creatingKind, setCreatingKind] = useState<"file" | "dir" | null>(null);
  const [createDraft, setCreateDraft] = useState("");
  const [uploadingFiles, setUploadingFiles] = useState(false);
  const [localShowHidden, setLocalShowHidden] = useState(false);
  const [hiddenFetchFiles, setHiddenFetchFiles] = useState<WorkspaceFileDto[] | null>(null);
  const [lazyDirFiles, setLazyDirFiles] = useState<Record<string, WorkspaceFileDto[]>>({});
  const [loadingDirs, setLoadingDirs] = useState<Record<string, boolean>>({});
  const [runUsageLedger, setRunUsageLedger] = useState<RunUsageSummaryDto | null>(null);
  const drawerUploadRef = useRef<HTMLInputElement>(null);

  // Image 4: Multi-tab on-demand launcher state (never dumps all modules at once)
  type LauncherTabEntry = {
    uid: string;
    kind: "new_tab" | DrawerTab;
    label: string;
  };
  const [drawerTabs, setDrawerTabs] = useState<LauncherTabEntry[]>([
    { uid: "tab_new_0", kind: "new_tab", label: "新标签页" },
  ]);
  const [activeLauncherUid, setActiveLauncherUid] = useState<string>("tab_new_0");
  const [draggedTabUid, setDraggedTabUid] = useState<string | null>(null);
  const [dragOverTabUid, setDragOverTabUid] = useState<string | null>(null);
  const [launcherSearch, setLauncherSearch] = useState("");
  const [filesFilterQuery, setFilesFilterQuery] = useState("");
  const [pendingBrowserUrl, setPendingBrowserUrl] = useState<{ url: string; nonce: number } | null>(null);
  const [launcherMoreOpen, setLauncherMoreOpen] = useState(false);
  const [drawerFullscreen, setDrawerFullscreen] = useState(false);
  const [overviewBgOpen, setOverviewBgOpen] = useState(false);
  const [overviewSubagentsOpen, setOverviewSubagentsOpen] = useState(false);
  const prevExternalTabRef = useRef<DrawerTab>(activeTab);

  useEffect(() => {
    if (!drawerFullscreen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setDrawerFullscreen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [drawerFullscreen]);

  const normalizeLauncherUrl = (raw: string): string | null => {
    const q = raw.trim();
    if (!q || /\s/.test(q)) return null;
    if (/^https?:\/\//i.test(q)) return q;
    if (/^(localhost|\d{1,3}(?:\.\d{1,3}){3})(:\d+)?(\/.*)?$/i.test(q)) {
      return `http://${q}`;
    }
    if (/^[a-z0-9-]+(\.[a-z0-9-]+)+(:\d+)?(\/.*)?$/i.test(q)) {
      return `https://${q}`;
    }
    return null;
  };

  const labelForDrawerKind = (kind: "new_tab" | DrawerTab): string => {
    switch (kind) {
      case "new_tab":
        return "新标签页";
      case "side_chat":
        return "侧边聊天";
      case "terminal":
        return "终端";
      case "browser":
        return "浏览器";
      case "files":
        return "文件";
      case "subagents":
        return "子智能体";
      case "graph":
        return "攻击图";
      case "background_tasks":
        return "后台任务";
      default:
        return "概述";
    }
  };

  const openOrFocusLauncherKind = (kind: DrawerTab, replaceCurrentIfBlank = true) => {
    onSelectTab(kind);
    setDrawerTabs((prev) => {
      const existing = prev.find((t) => t.kind === kind);
      if (existing) {
        setActiveLauncherUid(existing.uid);
        return prev;
      }
      const cur = prev.find((t) => t.uid === activeLauncherUid);
      if (replaceCurrentIfBlank && cur && cur.kind === "new_tab") {
        const updated = prev.map((t) =>
          t.uid === cur.uid ? { ...t, kind, label: labelForDrawerKind(kind) } : t,
        );
        return updated;
      }
      const uid = `tab_${kind}_${Date.now()}`;
      setActiveLauncherUid(uid);
      return [...prev, { uid, kind, label: labelForDrawerKind(kind) }];
    });
  };

  const addNewLauncherTab = () => {
    const uid = `tab_new_${Date.now()}`;
    setDrawerTabs((prev) => [...prev, { uid, kind: "new_tab", label: "新标签页" }]);
    setActiveLauncherUid(uid);
    setLauncherSearch("");
  };

  const closeLauncherTab = (uid: string) => {
    setDrawerTabs((prev) => {
      const next = prev.filter((t) => t.uid !== uid);
      if (next.length === 0) {
        const fresh = { uid: `tab_new_${Date.now()}`, kind: "new_tab" as const, label: "新标签页" };
        setActiveLauncherUid(fresh.uid);
        return [fresh];
      }
      if (activeLauncherUid === uid) {
        const fallback = next[next.length - 1];
        setActiveLauncherUid(fallback.uid);
        if (fallback.kind !== "new_tab") {
          onSelectTab(fallback.kind);
        }
      }
      return next;
    });
  };

  const reorderLauncherTabs = (fromUid: string, toUid: string) => {
    if (!fromUid || !toUid || fromUid === toUid) return;
    setDrawerTabs((prev) => {
      const fromIdx = prev.findIndex((t) => t.uid === fromUid);
      const toIdx = prev.findIndex((t) => t.uid === toUid);
      if (fromIdx < 0 || toIdx < 0) return prev;
      const next = [...prev];
      const [moved] = next.splice(fromIdx, 1);
      next.splice(toIdx, 0, moved);
      return next;
    });
  };

  const launchUrlInBrowser = (url: string) => {
    setPendingBrowserUrl({ url, nonce: Date.now() });
    openOrFocusLauncherKind("browser", true);
    setLauncherSearch("");
    onStatusToast(`正在内置浏览器中打开 ${url}`);
  };

  // Sync external tab requests (e.g. clicking "侧聊" / "子智能体" / "终端" / "概述" from outside)
  React.useEffect(() => {
    if (prevExternalTabRef.current !== activeTab) {
      prevExternalTabRef.current = activeTab;
      openOrFocusLauncherKind(activeTab, true);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeTab]);

  const activeLauncherTab =
    drawerTabs.find((t) => t.uid === activeLauncherUid) ?? drawerTabs[0];
  const effectiveRenderKind: "new_tab" | DrawerTab = activeLauncherTab?.kind ?? "new_tab";

  React.useEffect(() => {
    if (!runId) {
      setRunUsageLedger(null);
      return;
    }
    let cancelled = false;
    void v080Rpc<RunUsageSummaryDto>("usage/run_summary", { run_id: runId })
      .then((res) => {
        if (!cancelled) setRunUsageLedger(res);
      })
      .catch(() => {
        if (!cancelled) setRunUsageLedger(null);
      });
    return () => {
      cancelled = true;
    };
  }, [runId, taskStreamEvents?.length]);

  React.useEffect(() => {
    setLazyDirFiles({});
    setLoadingDirs({});
  }, [workspacePath, showHiddenFiles]);

  // Hide embedded child WebView immediately when drawer closes, switches away from browser, or modal opens
  React.useEffect(() => {
    if (!open || effectiveRenderKind !== "browser" || overlayBlocked) {
      void hackerBrowserHide().catch(() => {});
    }
  }, [open, effectiveRenderKind, overlayBlocked]);

  const effectiveShowHidden =
    showHiddenFiles !== undefined ? showHiddenFiles : localShowHidden;
  const handleToggleHiddenFiles = () => {
    if (onToggleShowHiddenFiles) {
      onToggleShowHiddenFiles();
      return;
    }
    const next = !localShowHidden;
    setLocalShowHidden(next);
    if (next && workspacePath) {
      void listWorkspaceFiles(workspacePath, true)
        .then(setHiddenFetchFiles)
        .catch(() => {});
    } else {
      setHiddenFetchFiles(null);
    }
  };

  const handleDrawerUploadFiles = async (files: FileList | File[] | null) => {
    if (!files || !workspacePath) return;
    const list = Array.isArray(files) ? files : Array.from(files);
    if (list.length === 0) return;
    setUploadingFiles(true);
    let count = 0;
    let lastRel = "";
    try {
      for (const file of list) {
        const uploaded = await uploadBrowserFileSmart(workspacePath, file);
        count += 1;
        lastRel = uploaded.path;
      }
      await onRefreshFiles();
      setExpandedDirs((prev) => ({ ...prev, uploads: true, attachments: true }));
      if (count === 1) {
        onStatusToast(`已上传文件至 ${lastRel}`);
      } else if (count > 1) {
        onStatusToast(`已上传 ${count} 个文件至工作区`);
      }
    } catch (e) {
      onStatusToast(`上传文件失败: ${String(e)}`);
    } finally {
      setUploadingFiles(false);
      if (drawerUploadRef.current) {
        drawerUploadRef.current.value = "";
      }
    }
  };

  const handleTriggerDrawerUpload = async () => {
    if (!workspacePath) return;
    const picked = await pickLocalFilesDialog("选择要上传到工作区的文件");
    if (picked === null) {
      drawerUploadRef.current?.click();
      return;
    }
    if (picked.length === 0) return;
    setUploadingFiles(true);
    try {
      const staged = await stageWorkspaceFilesFromPaths(workspacePath, picked);
      await onRefreshFiles();
      setExpandedDirs((prev) => ({ ...prev, uploads: true, attachments: true }));
      if (staged.length === 1) {
        onStatusToast(`已上传文件至 ${staged[0].relative_path}`);
      } else if (staged.length > 1) {
        onStatusToast(`已上传 ${staged.length} 个文件至工作区`);
      }
    } catch (e) {
      onStatusToast(`上传文件失败: ${String(e)}`);
    } finally {
      setUploadingFiles(false);
    }
  };
  const [filesDragOver, setFilesDragOver] = useState(false);

  useEffect(() => {
    const onExpand = () =>
      setExpandedDirs((prev) => ({ ...prev, uploads: true, attachments: true }));
    const onDragState = (ev: Event) => {
      const detail = (ev as CustomEvent<{ active: boolean; overFilesZone: boolean }>).detail;
      setFilesDragOver(Boolean(detail?.active && detail?.overFilesZone));
    };
    window.addEventListener("handler:files-panel-expanded", onExpand);
    window.addEventListener("handler:native-drag-state", onDragState);
    return () => {
      window.removeEventListener("handler:files-panel-expanded", onExpand);
      window.removeEventListener("handler:native-drag-state", onDragState);
    };
  }, []);

  const [expandedStepId, setExpandedStepId] = useState<string | null>(null);
  const [expandedBatchIds, setExpandedBatchIds] = useState<Record<string, boolean>>({});
  const [expandedPhases, setExpandedPhases] = useState<Record<string, boolean>>({});
  const [showAllDeliverables, setShowAllDeliverables] = useState(false);

  const effectiveFilesSource = useMemo(() => {
    const base =
      effectiveShowHidden && hiddenFetchFiles && showHiddenFiles === undefined
        ? hiddenFetchFiles
        : workspaceFiles;
    const lazyLists = Object.values(lazyDirFiles);
    if (lazyLists.length === 0) return base;
    const byRel = new Map<string, WorkspaceFileDto>();
    for (const f of base) byRel.set(f.relative_path.replace(/\\/g, "/"), f);
    for (const arr of lazyLists) {
      for (const f of arr) byRel.set(f.relative_path.replace(/\\/g, "/"), f);
    }
    return Array.from(byRel.values());
  }, [effectiveShowHidden, hiddenFetchFiles, showHiddenFiles, workspaceFiles, lazyDirFiles]);
  const visibleWorkspaceFiles = useMemo(
    () =>
      effectiveShowHidden
        ? effectiveFilesSource
        : effectiveFilesSource.filter((f) => !isHiddenHandlerPath(f.relative_path)),
    [effectiveFilesSource, effectiveShowHidden],
  );
  const fileTree = useMemo(
    () => buildWorkspaceTree(visibleWorkspaceFiles, effectiveShowHidden),
    [visibleWorkspaceFiles, effectiveShowHidden],
  );

  const terminalLines = useMemo(() => {
    const lines: string[] = [];
    const live = terminalOutput.trim();
    if (live) {
      lines.push(...live.split("\n"));
    }

    // Hydrate from live taskStreamEvents (shell, MCP, subagent, container outputs) when live stream is sparse
    const seenStepIds = new Set<string>();
    for (const ev of taskStreamEvents) {
      if (ev.event === "step_group_updated") {
        for (const item of ev.items) {
          if (seenStepIds.has(item.id) && item.status === "running") continue;
          seenStepIds.add(item.id);
          const statusTag =
            item.status === "error" ||
            item.status === "failed" ||
            item.status === "timed_out" ||
            item.status === "cancelled" ||
            item.status === "unknown" ||
            (item.exit_code != null && item.exit_code !== 0)
              ? item.status === "timed_out"
                ? "TIMEOUT"
                : item.status === "cancelled"
                  ? "CANCEL"
                  : item.status === "unknown"
                    ? "UNKNOWN"
                    : "ERR"
              : item.status === "running"
                ? "RUN"
                : "OK";
          const ms = item.elapsed_ms ? ` (${item.elapsed_ms}ms)` : "";
          const header = `[${statusTag}] ${item.title}${ms}`;
          if (!live || !live.includes(item.title)) {
            lines.push(header);
            if (item.output_preview) {
              const previewLines = item.output_preview.split("\n").slice(0, 14);
              for (const pl of previewLines) {
                lines.push(`  ${pl}`);
              }
            }
          }
        }
      }
    }

    // Hydrate from persisted graph node execution traces for reloaded/completed runs
    if (lines.length === 0 && graph?.nodes?.length) {
      for (const node of graph.nodes) {
        let trace: Array<{
          kind?: string;
          title?: string;
          command?: string;
          status?: string;
          exit_code?: number | null;
          elapsed_ms?: number | null;
          output_preview?: string | null;
        }> = [];
        if (node.metadata_json) {
          try {
            const parsed = JSON.parse(node.metadata_json) as {
              execution_trace?: typeof trace;
            };
            if (Array.isArray(parsed?.execution_trace)) {
              trace = parsed.execution_trace;
            }
          } catch {
            // ignore malformed metadata_json
          }
        }
        if (trace.length > 0) {
          lines.push(`=== ${node.title} ===`);
          for (const tr of trace) {
            const cmd = tr.command
              ? `$ ${tr.command}`
              : `[${tr.kind || "step"}] ${tr.title || ""}`;
            const statusTag =
              tr.status === "error" || (tr.exit_code != null && tr.exit_code !== 0)
                ? "ERR"
                : "OK";
            lines.push(`[${statusTag}] ${cmd}${tr.elapsed_ms ? ` (${tr.elapsed_ms}ms)` : ""}`);
            if (tr.output_preview) {
              for (const pl of tr.output_preview.split("\n").slice(0, 12)) {
                lines.push(`  ${pl}`);
              }
            }
          }
        }
      }
    }

    if (lines.length === 0) {
      return ["$ 暂无 Agent 执行输出，运行任务或委派子智能体后将实时流式输出于此..."];
    }
    return lines.slice(-2000);
  }, [terminalOutput, taskStreamEvents, graph]);

  const deliverables = useMemo(
    () =>
      workspaceFiles.filter(
        (f) =>
          !f.is_dir &&
          (f.relative_path.startsWith("artifacts/") ||
            f.relative_path.startsWith("reports/") ||
            f.relative_path.startsWith("scratch/") ||
            f.relative_path.endsWith(".md") ||
            f.relative_path.endsWith(".mmd") ||
            f.relative_path.endsWith(".py") ||
            f.relative_path.endsWith(".sh")),
      ),
    [workspaceFiles],
  );

  // v0.6.1 Structured Plan Steps: monotonic global_seq, accurate StepKind, narration-filtered, phase-grouped
  const planSteps = useMemo<PlanStepEntry[]>(() => {
    const out: PlanStepEntry[] = [];
    const byId = new Map<string, number>();

    // 1. Seed from persisted `execution_steps` (globally monotonic global_seq, zero duplicate #2 across turns)
    for (const st of executionSteps) {
      if (isNarrationNoise(st.title)) continue;
      const status: PlanStepEntry["status"] =
        st.status === "error" ||
        st.status === "failed" ||
        st.status === "timed_out" ||
        st.status === "cancelled" ||
        st.status === "unknown" ||
        st.status === "blocked" ||
        (st.exit_code != null && st.exit_code !== 0)
          ? "error"
          : st.status === "running"
            ? "running"
            : st.status === "pending"
              ? "pending"
              : "done";
      const entry: PlanStepEntry = {
        id: st.id,
        globalSeq: st.global_seq,
        phase: phaseLabelZh(st.phase),
        stepKind: st.step_kind,
        title: st.title.replace(/^#\d+\s*/, ""),
        detail: st.detail,
        status,
        elapsedMs: st.elapsed_ms ?? null,
        evidencePath: st.evidence_path ?? null,
        nodeId: st.node_id ?? undefined,
      };
      byId.set(entry.id, out.length);
      out.push(entry);
    }

    // 2. Merge live streaming step events
    let seqCursor = out.reduce((m, s) => Math.max(m, s.globalSeq), 0);
    for (const ev of taskStreamEvents) {
      if (ev.event === "step_group_updated") {
        for (const item of ev.items) {
          if (isNarrationNoise(item.title)) continue;
          const st: PlanStepEntry["status"] =
            item.status === "error" ||
            item.status === "blocked" ||
            (item.exit_code != null && item.exit_code !== 0)
              ? "error"
              : item.status === "running"
                ? "running"
                : item.status === "done"
                  ? "done"
                  : "pending";
          const sk = inferStepKind(item.kind || ev.label || "", item.title);
          const existingIdx = byId.get(item.id);
          const nextEntry: PlanStepEntry = {
            id: item.id,
            globalSeq: existingIdx !== undefined ? out[existingIdx].globalSeq : ++seqCursor,
            phase:
              sk === "recon"
                ? "侦察与攻击面"
                : sk === "exploit"
                  ? "漏洞利用与串联"
                  : sk === "verify" || sk === "verdict"
                    ? "验证与裁决"
                    : sk === "pivot"
                      ? "思路切换"
                      : "分析与执行",
            stepKind: sk,
            title: item.title.replace(/^#\d+\s*/, ""),
            detail: item.detail || item.output_preview || "",
            status: st,
            elapsedMs: item.elapsed_ms ?? null,
            evidencePath: item.evidence_path ?? null,
            nodeId: existingIdx !== undefined ? out[existingIdx].nodeId : undefined,
          };
          if (existingIdx !== undefined) {
            out[existingIdx] = nextEntry;
          } else {
            byId.set(item.id, out.length);
            out.push(nextEntry);
          }
        }
      }
    }

    // Reconcile orphaned running rows on completed runs
    const runIsFinished = Boolean(graph && graph.run.status !== "running");
    for (let i = 0; i < out.length; i += 1) {
      if (out[i].status !== "running") continue;
      const nextStep = out[i + 1];
      const supersededByWorker =
        out[i].title.startsWith("委派子智能体") &&
        Boolean(nextStep && nextStep.status !== "running");
      const hasLaterFinishedStep = out.slice(i + 1).some((s) => s.status === "done" || s.status === "error");
      if (supersededByWorker || runIsFinished || hasLaterFinishedStep) {
        out[i] = {
          ...out[i],
          status: supersededByWorker && nextStep ? nextStep.status : "done",
          elapsedMs: out[i].elapsedMs ?? (supersededByWorker && nextStep ? nextStep.elapsedMs : null),
        };
      }
    }

    // Fallback for legacy pre-v0.6.1 runs without `execution_steps`
    if (out.length === 0 && graph?.nodes) {
      const relevant = graph.nodes.filter(
        (n) =>
          !isNarrationNoise(n.title) &&
          (n.node_type === "surface" ||
            n.node_type === "capability" ||
            n.node_type === "finding" ||
            n.node_type === "micro_task" ||
            n.node_type === "verdict" ||
            n.node_type === "lesson" ||
            n.node_type === "hypothesis"),
      );
      relevant.forEach((n, idx) => {
        const isDone =
          graph.run.status === "completed" ||
          Boolean(n.evidence_path) ||
          n.verdict_status === "confirmed";
        const isErr = n.verdict_status === "rejected" || n.is_stale;
        const sk = inferStepKind(n.node_type, n.title);
        out.push({
          id: n.id,
          globalSeq: idx + 1,
          phase:
            sk === "recon"
              ? "侦察与攻击面"
              : sk === "exploit"
                ? "漏洞利用与串联"
                : sk === "verify" || sk === "verdict"
                  ? "验证与裁决"
                  : sk === "pivot"
                    ? "思路切换"
                    : "分析与执行",
          stepKind: sk,
          title: n.title.replace(/^#\d+\s*/, ""),
          detail: n.summary,
          status: isErr ? "error" : isDone ? "done" : graph.run.status === "running" ? "running" : "pending",
          evidencePath: n.evidence_path ?? null,
          nodeId: n.id,
        });
      });
    }

    out.sort((a, b) => a.globalSeq - b.globalSeq);
    return out;
  }, [executionSteps, taskStreamEvents, graph]);

  // Aggregate steps into canonical ordered phases (each phase appears AT MOST ONCE — zero fragmented duplicate accordions!)
  // and fold consecutive repetitive tool probes into expandable compact batch rows.
  const groupedPlanPhases = useMemo(() => {
    const bucketMap = new Map<string, PlanStepEntry[]>();
    for (const s of planSteps) {
      const list = bucketMap.get(s.phase) ?? [];
      list.push(s);
      bucketMap.set(s.phase, list);
    }
    const orderedPhases = Array.from(bucketMap.keys()).sort((a, b) => {
      const ia = CANONICAL_PHASE_ORDER.indexOf(a);
      const ib = CANONICAL_PHASE_ORDER.indexOf(b);
      return (ia === -1 ? 99 : ia) - (ib === -1 ? 99 : ib);
    });
    return orderedPhases.map((phase) => {
      const steps = bucketMap.get(phase) ?? [];
      return {
        key: `phase_${phase}`,
        phase,
        steps,
        rows: foldConsecutivePlanSteps(steps),
        allDone: steps.every((s) => s.status === "done"),
      };
    });
  }, [planSteps]);

  const completedStepsCount = useMemo(
    () => planSteps.filter((s) => s.status === "done").length,
    [planSteps],
  );
  const stepProgressPct =
    planSteps.length > 0
      ? Math.round((completedStepsCount / planSteps.length) * 100)
      : 0;

  const activeSubagentCount = useMemo(
    () =>
      subagents.filter((s) =>
        ["running", "queued", "active"].includes((s.status || "").toLowerCase()),
      ).length,
    [subagents],
  );
  const runningBgCount = useMemo(
    () => backgroundTasks.filter((t) => t.status === "running").length,
    [backgroundTasks],
  );

  const [trustFilter, setTrustFilter] = useState<"all" | "confirmed" | "verify" | "stale" | "raw">("all");
  const [rawDraftsExpanded, setRawDraftsExpanded] = useState(false);

  const nodes = graph?.nodes ?? [];

  // v0.6.6 §5.2: Single-source-of-truth 4-state mutually exclusive trust items
  // Strictly satisfies: Total === Confirmed + Verify + Stale + Raw
  type UnifiedTrustState = "confirmed" | "verify" | "stale" | "raw";
  type GraphNodeItem = ResearchGraph["nodes"][number];
  interface UnifiedTrustItem {
    id: string;
    source: "capability" | "node";
    state: UnifiedTrustState;
    title: string;
    kind: string;
    evidencePath?: string | null;
    evidenceSha256?: string | null;
    jevVerdictId?: string | null;
    linkedNodeId?: string;
    rawCap?: SessionCapabilityRecord;
    rawNode?: GraphNodeItem;
  }

  const unifiedTrustItems = useMemo<UnifiedTrustItem[]>(() => {
    const items: UnifiedTrustItem[] = [];
    const linkedNodeIds = new Set<string>();

    const classifyCap = (cap: SessionCapabilityRecord): UnifiedTrustState => {
      const vs = cap.verification_state;
      if (vs === "needs_reverify") return "stale";
      if (vs === "jev_verified" || (cap.verified_by_jev && Boolean(cap.jev_verdict_id))) return "confirmed";
      if (vs === "artifact_readable" || Boolean(cap.evidence_sha256)) return "verify";
      return "raw";
    };

    const classifyNode = (n: GraphNodeItem): UnifiedTrustState => {
      if (n.is_stale || n.verification_state === "needs_reverify") return "stale";
      if (n.verification_state === "jev_verified" || n.verdict_status === "confirmed") return "confirmed";
      if (
        n.verification_state === "artifact_readable" ||
        n.verdict_status === "needs_verify" ||
        Boolean(n.evidence_sha256)
      ) {
        return "verify";
      }
      return "raw";
    };

    for (const cap of sessionCapabilities) {
      const linkedNode = nodes.find((n) => n.capability_id === cap.id);
      if (linkedNode) linkedNodeIds.add(linkedNode.id);
      items.push({
        id: `cap:${cap.id}`,
        source: "capability",
        state: classifyCap(cap),
        title: cap.label,
        kind: cap.kind,
        evidencePath: cap.evidence_path,
        evidenceSha256: cap.evidence_sha256,
        jevVerdictId: cap.jev_verdict_id,
        linkedNodeId: linkedNode?.id,
        rawCap: cap,
      });
    }

    for (const n of nodes) {
      if (linkedNodeIds.has(n.id)) continue;
      if (
        n.node_type !== "capability" &&
        n.node_type !== "verdict" &&
        n.verdict_status !== "confirmed" &&
        n.verdict_status !== "needs_verify" &&
        !n.is_stale
      ) {
        continue;
      }
      // Deduplicate against sessionCapabilities by label
      if (
        n.node_type === "capability" &&
        sessionCapabilities.some((sc) => n.capability_id === sc.id || n.title.includes(sc.label))
      ) {
        continue;
      }
      items.push({
        id: `node:${n.id}`,
        source: "node",
        state: classifyNode(n),
        title: n.title,
        kind: n.node_type,
        evidencePath: n.evidence_path,
        evidenceSha256: n.evidence_sha256,
        jevVerdictId: n.jev_verdict_id,
        linkedNodeId: n.id,
        rawNode: n,
      });
    }

    return items;
  }, [sessionCapabilities, nodes]);

  const trustCounts = useMemo(() => {
    let confirmed = 0;
    let verify = 0;
    let stale = 0;
    let raw = 0;
    for (const it of unifiedTrustItems) {
      if (it.state === "confirmed") confirmed += 1;
      else if (it.state === "verify") verify += 1;
      else if (it.state === "stale") stale += 1;
      else raw += 1;
    }
    return {
      total: confirmed + verify + stale + raw,
      confirmed,
      verify,
      stale,
      raw,
    };
  }, [unifiedTrustItems]);

  const confirmedNodes = nodes.filter(
    (n) => n.verdict_status === "confirmed" && !n.is_stale,
  );
  const filteredTrustItems = useMemo(
    () =>
      trustFilter === "all"
        ? unifiedTrustItems
        : unifiedTrustItems.filter((it) => it.state === trustFilter),
    [unifiedTrustItems, trustFilter],
  );
  const rawDraftItems = useMemo(
    () => unifiedTrustItems.filter((it) => it.state === "raw"),
    [unifiedTrustItems],
  );

  const usagePercent = contextUsage
    ? Math.min(100, Math.round(contextUsage.usage_ratio * 100))
    : 0;
  const usageLabel =
    contextUsage && contextUsage.used_tokens > 0 && usagePercent === 0
      ? "<1%"
      : `${usagePercent}%`;
  const usageBarPct =
    contextUsage && contextUsage.used_tokens > 0 ? Math.max(3, usagePercent) : 0;
  const formatTok = (n: number) =>
    n >= 1000 ? `${Math.round(n / 1000)}k` : `${n}`;

  const toggleSection = (key: OverviewSection) => {
    setOpenSections((prev) => ({ ...prev, [key]: !prev[key] }));
  };

  const toggleDir = (relPath: string) => {
    const willExpand = !expandedDirs[relPath];
    setExpandedDirs((prev) => ({ ...prev, [relPath]: willExpand }));
    if (willExpand && workspacePath) {
      setLoadingDirs((prev) => ({ ...prev, [relPath]: true }));
      void listWorkspaceDir(workspacePath, relPath, effectiveShowHidden)
        .then((children) => {
          setLazyDirFiles((prev) => ({ ...prev, [relPath]: children }));
        })
        .catch(() => {})
        .finally(() => {
          setLoadingDirs((prev) => ({ ...prev, [relPath]: false }));
        });
    }
  };

  const handleCreateEntry = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!creatingKind || !createDraft.trim() || !workspacePath) return;
    const rel = createDraft.trim().replace(/^\/+/, "");
    try {
      await createWorkspaceEntry(workspacePath, rel, creatingKind === "dir");
      setCreateDraft("");
      const kind = creatingKind;
      setCreatingKind(null);
      await onRefreshFiles();
      if (kind === "file") {
        onOpenWorkspaceFile?.(rel);
      }
      onStatusToast(`已新建${kind === "dir" ? "文件夹" : "文件"}: ${rel}`);
    } catch (err) {
      onStatusToast(`创建失败: ${String(err)}`);
    }
  };

  const renderTreeNodes = (items: WorkspaceTreeNode[], depth = 0): React.ReactNode =>
    items.map((node) => {
      const isExpanded = Boolean(expandedDirs[node.relPath]);
      const isSelected = activeFilePath === node.relPath;
      if (node.isDir) {
        return (
          <div key={node.relPath}>
            <button
              type="button"
              onClick={() => toggleDir(node.relPath)}
              style={{ paddingLeft: `${8 + depth * 14}px` }}
              className="w-full flex items-center justify-between gap-2 pr-2.5 py-1.5 rounded-full text-xs text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition text-left"
            >
              <span className="flex items-center gap-1.5 min-w-0 truncate">
                {isExpanded ? (
                  <ChevronDown className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                ) : (
                  <ChevronRight className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                )}
                {isExpanded ? (
                  <FolderOpen className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                ) : (
                  <Folder className="w-3.5 h-3.5 text-amber-400/80 shrink-0" />
                )}
                <span className="truncate font-medium">{node.name}</span>
              </span>
              <span className="text-[10px] font-mono text-[var(--text-muted)] shrink-0">
                {node.children.length}
              </span>
            </button>
            <AnimatePresence initial={false}>
              {isExpanded && (
                <motion.div
                  initial={{ opacity: 0, height: 0 }}
                  animate={{ opacity: 1, height: "auto" }}
                  exit={{ opacity: 0, height: 0 }}
                  transition={{ duration: 0.14, ease: "easeOut" }}
                  className="overflow-hidden border-l border-white/[0.06] ml-3"
                >
                  {loadingDirs[node.relPath] && node.children.length === 0 ? (
                    <div
                      style={{ paddingLeft: `${24 + depth * 14}px` }}
                      className="py-1 text-[11px] text-[var(--text-muted)]"
                    >
                      加载中...
                    </div>
                  ) : node.children.length > 0 ? (
                    renderTreeNodes(node.children, depth + 1)
                  ) : (
                    <div
                      style={{ paddingLeft: `${24 + depth * 14}px` }}
                      className="py-1 text-[11px] text-[var(--text-muted)]/70 italic"
                    >
                      (空文件夹)
                    </div>
                  )}
                </motion.div>
              )}
            </AnimatePresence>
          </div>
        );
      }

      return (
        <button
          key={node.relPath}
          type="button"
          onClick={() => onOpenWorkspaceFile?.(node.relPath)}
          style={{ paddingLeft: `${24 + depth * 14}px` }}
          className={`w-full flex items-center justify-between gap-2 pr-2.5 py-1.5 rounded-full text-xs transition text-left ${
            isSelected
              ? "bg-[var(--bg-card)] text-[var(--text-primary)] border border-[var(--border-strong)] font-medium"
              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]/70"
          }`}
        >
          <span className="flex items-center gap-1.5 min-w-0 font-mono truncate">
            {fileIconForName(node.name)}
            <span className="truncate">{node.name}</span>
          </span>
          <span className="text-[10px] font-mono text-[var(--text-muted)] shrink-0">
            {formatBytes(node.sizeBytes)}
          </span>
        </button>
      );
    });

  const ptySessionKey = `conv:${graph?.run.id || workspacePath || "default"}`;

  return (
    <AnimatePresence initial={false}>
      {open && (
        <motion.aside
          key="right-drawer-animated"
          ref={drawerRef as React.Ref<HTMLElement>}
          initial={drawerFullscreen ? { opacity: 0 } : { width: 0, opacity: 0 }}
          animate={drawerFullscreen ? { width: "100vw", opacity: 1 } : { width, opacity: 1 }}
          exit={drawerFullscreen ? { opacity: 0 } : { width: 0, opacity: 0 }}
          transition={
            isResizing
              ? { duration: 0 }
              : { duration: 0.22, ease: [0.22, 1, 0.36, 1] }
          }
          className={
            drawerFullscreen
              ? "fixed inset-0 z-[180] bg-[var(--bg-canvas)] overflow-hidden min-w-0 flex flex-col"
              : `shrink-0 h-full bg-[var(--bg-canvas)] border-l border-[var(--border-subtle)] overflow-hidden min-w-0 will-change-[width,opacity] ${
                  isResizing ? "pointer-events-none select-none transition-none" : ""
                }`
          }
        >
          {/* Fixed inner width prevents text wrapping jitter during smooth horizontal glide; full width in fullscreen */}
          <div style={drawerFullscreen ? { width: "100%" } : { width: `${width}px` }} className="h-full flex flex-col overflow-hidden min-w-0">
          {/* v0.9.12 Fig 1: Draggable Multi-Tab Header (NO fixed Subagents button) + Fullscreen Toggle */}
          <div className="h-10 px-2.5 flex items-center justify-between gap-2 shrink-0 border-b border-[var(--border-subtle)] bg-[var(--bg-rail)]/50">
            {/* Draggable closable tab pills + '+' new tab button */}
            <div className="flex-1 min-w-0 flex items-center gap-1 overflow-x-auto no-scrollbar">
              {drawerTabs.map((t) => {
                const isAct = t.uid === activeLauncherTab?.uid;
                const isDropTarget = dragOverTabUid === t.uid && draggedTabUid !== t.uid;
                return (
                  <div
                    key={t.uid}
                    draggable
                    onDragStart={(e) => {
                      setDraggedTabUid(t.uid);
                      e.dataTransfer.effectAllowed = "move";
                      e.dataTransfer.setData("text/plain", t.uid);
                    }}
                    onDragOver={(e) => {
                      if (!draggedTabUid || draggedTabUid === t.uid) return;
                      e.preventDefault();
                      setDragOverTabUid(t.uid);
                    }}
                    onDragLeave={() => {
                      if (dragOverTabUid === t.uid) setDragOverTabUid(null);
                    }}
                    onDrop={(e) => {
                      e.preventDefault();
                      if (draggedTabUid) {
                        reorderLauncherTabs(draggedTabUid, t.uid);
                      }
                      setDraggedTabUid(null);
                      setDragOverTabUid(null);
                    }}
                    onDragEnd={() => {
                      setDraggedTabUid(null);
                      setDragOverTabUid(null);
                    }}
                    onClick={() => {
                      setActiveLauncherUid(t.uid);
                      if (t.kind !== "new_tab") onSelectTab(t.kind);
                    }}
                    className={`group inline-flex items-center gap-1.5 pl-2.5 pr-1.5 py-1 rounded-lg text-[12px] cursor-grab active:cursor-grabbing whitespace-nowrap shrink-0 transition ${
                      isDropTarget
                        ? "ring-1 ring-[#3b82f6] bg-[var(--bg-pill-selected)]"
                        : isAct
                          ? "bg-[var(--bg-card)] text-[var(--text-primary)] border border-[var(--border-subtle)]"
                          : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
                    }`}
                    title="拖动可调整标签顺序"
                  >
                    {t.kind === "new_tab" && <Plus className="w-3 h-3 text-[var(--text-muted)]" />}
                    <span className="max-w-[104px] truncate">{t.label}</span>
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        closeLauncherTab(t.uid);
                      }}
                      className="p-0.5 rounded hover:bg-white/[0.08] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                      title="关闭标签页"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  </div>
                );
              })}
              <button
                type="button"
                onClick={addNewLauncherTab}
                className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)] shrink-0 transition"
                title="新建标签页"
              >
                <Plus className="w-3.5 h-3.5" />
              </button>
            </div>

            {/* Right: True Fullscreen Toggle + Reset to launcher */}
            <div className="flex items-center gap-1 shrink-0">
              <button
                type="button"
                onClick={() => setDrawerFullscreen((v) => !v)}
                className={`p-1.5 rounded-lg transition ${
                  drawerFullscreen
                    ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] ring-1 ring-[var(--border-strong)]"
                    : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
                }`}
                title={drawerFullscreen ? "退出全屏 (Esc)" : "全屏展开工作区"}
              >
                {drawerFullscreen ? (
                  <Minimize2 className="w-3.5 h-3.5" />
                ) : (
                  <Maximize2 className="w-3.5 h-3.5" />
                )}
              </button>
              <button
                type="button"
                onClick={() => {
                  const existingBlank = drawerTabs.find((t) => t.kind === "new_tab");
                  if (existingBlank) {
                    setActiveLauncherUid(existingBlank.uid);
                  } else {
                    addNewLauncherTab();
                  }
                }}
                className="p-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-primary)] hover:border-[var(--border-strong)] transition"
                title="回到启动页"
              >
                <PanelRight className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          {/* Tab Content (smooth subtle view entrance on drawer tab switch) */}
          <div key={effectiveRenderKind} className="animate-view-enter flex-1 min-h-0 min-w-0 overflow-hidden">
            <React.Suspense
              fallback={
                <div className="h-full flex items-center justify-center text-xs text-[var(--text-muted)]">
                  正在加载面板...
                </div>
              }
            >
            {effectiveRenderKind === "new_tab" && (
              <div className="h-full overflow-y-auto px-6 py-12 flex flex-col justify-center">
                <div className="w-full max-w-[460px] mx-auto space-y-6">
                  {/* Centered Pill Search Input (`搜索文件或输入 URL`) — Live URL navigation & File Search */}
                  {(() => {
                    const q = launcherSearch.trim();
                    const resolvedUrl = normalizeLauncherUrl(q);
                    const fileHits = q
                      ? visibleWorkspaceFiles
                          .filter(
                            (f) =>
                              !f.is_dir &&
                              f.relative_path.toLowerCase().includes(q.toLowerCase()),
                          )
                          .slice(0, 8)
                      : [];
                    return (
                      <div className="space-y-2.5">
                        <div className="relative">
                          <Search className="w-4 h-4 text-[var(--text-muted)] absolute left-4 top-1/2 -translate-y-1/2" />
                          <input
                            value={launcherSearch}
                            onChange={(e) => setLauncherSearch(e.target.value)}
                            onKeyDown={(e) => {
                              if (e.key === "Enter") {
                                if (!q) return;
                                if (resolvedUrl) {
                                  launchUrlInBrowser(resolvedUrl);
                                } else if (fileHits.length > 0) {
                                  onOpenWorkspaceFile?.(fileHits[0].relative_path);
                                  setLauncherSearch("");
                                } else {
                                  setFilesFilterQuery(q);
                                  openOrFocusLauncherKind("files", true);
                                  setLauncherSearch("");
                                }
                              }
                            }}
                            placeholder="搜索文件或输入 URL（回车打开）"
                            className="w-full pl-11 pr-9 py-3 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] transition outline-none"
                          />
                          {q && (
                            <button
                              type="button"
                              onClick={() => setLauncherSearch("")}
                              className="absolute right-3.5 top-1/2 -translate-y-1/2 p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                              title="清空"
                            >
                              <X className="w-3.5 h-3.5" />
                            </button>
                          )}
                        </div>

                        {q.length > 0 && (
                          <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] divide-y divide-[var(--border-subtle)] overflow-hidden">
                            {resolvedUrl && (
                              <button
                                type="button"
                                onClick={() => launchUrlInBrowser(resolvedUrl)}
                                className="w-full px-3.5 py-2.5 flex items-center justify-between gap-2 text-left text-[12px] text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
                              >
                                <span className="inline-flex items-center gap-2 min-w-0">
                                  <FileText className="w-3.5 h-3.5 text-[var(--accent-coral)] shrink-0" />
                                  <span className="truncate font-mono">{resolvedUrl}</span>
                                </span>
                                <span className="text-[10.5px] text-[var(--text-muted)] shrink-0">
                                  在内置页面打开 ↵
                                </span>
                              </button>
                            )}
                            {fileHits.map((f) => (
                              <button
                                key={f.relative_path}
                                type="button"
                                onClick={() => {
                                  onOpenWorkspaceFile?.(f.relative_path);
                                  setLauncherSearch("");
                                }}
                                className="w-full px-3.5 py-2 flex items-center justify-between gap-2 text-left text-[12px] font-mono text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
                              >
                                <span className="inline-flex items-center gap-2 min-w-0 truncate">
                                  {fileIconForName(f.relative_path)}
                                  <span className="truncate">{f.relative_path}</span>
                                </span>
                                <span className="text-[10px] text-[var(--text-muted)] shrink-0">
                                  {formatBytes(f.size_bytes)}
                                </span>
                              </button>
                            ))}
                            {!resolvedUrl && fileHits.length === 0 && (
                              <button
                                type="button"
                                onClick={() => {
                                  setFilesFilterQuery(q);
                                  openOrFocusLauncherKind("files", true);
                                  setLauncherSearch("");
                                }}
                                className="w-full px-3.5 py-2.5 text-left text-[12px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
                              >
                                未匹配到「{q}」，点击或按 Enter 在文件面板筛选
                              </button>
                            )}
                          </div>
                        )}
                      </div>
                    );
                  })()}

                  {/* `打开` section + `...` overflow for optional overview/graph/background */}
                  <div className="space-y-3">
                    <div className="flex items-center justify-between px-1 relative">
                      <span className="text-[12.5px] font-medium text-[var(--text-secondary)]">打开</span>
                      <button
                        type="button"
                        onClick={() => setLauncherMoreOpen((v) => !v)}
                        className="p-1 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                        title="更多工具面板"
                      >
                        <MoreHorizontal className="w-4 h-4" />
                      </button>
                      {launcherMoreOpen && (
                        <div className="absolute right-0 top-7 z-30 w-44 rounded-xl bg-[var(--bg-popover)] border border-[var(--border-subtle)] shadow-2xl p-1 space-y-0.5 text-[12px]">
                          <button
                            type="button"
                            onClick={() => {
                              setLauncherMoreOpen(false);
                              openOrFocusLauncherKind("overview", true);
                            }}
                            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
                          >
                            <Activity className="w-3.5 h-3.5" />
                            <span>会话概览</span>
                          </button>
                          {onFocusGraphNode && (
                            <button
                              type="button"
                              onClick={() => {
                                setLauncherMoreOpen(false);
                                openOrFocusLauncherKind("graph", true);
                              }}
                              className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
                            >
                              <GitBranch className="w-3.5 h-3.5" />
                              <span>攻击图</span>
                            </button>
                          )}
                          <button
                            type="button"
                            onClick={() => {
                              setLauncherMoreOpen(false);
                              openOrFocusLauncherKind("background_tasks", true);
                            }}
                            className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
                          >
                            <Clock className="w-3.5 h-3.5" />
                            <span>后台任务{runningBgCount > 0 ? ` (${runningBgCount})` : ""}</span>
                          </button>
                        </div>
                      )}
                    </div>

                    {/* v0.9.15 Figs 1-3: Responsive 2x2 (narrow drawer) / 4x1 (wide drawer) launcher grid */}
                    <div
                      className={`grid gap-2.5 ${
                        drawerFullscreen || width >= 460 ? "grid-cols-4" : "grid-cols-2"
                      }`}
                    >
                      {[
                        {
                          kind: "side_chat" as DrawerTab,
                          label: "侧边聊天",
                          Icon: MessageSquare,
                        },
                        {
                          kind: "terminal" as DrawerTab,
                          label: "终端",
                          Icon: Terminal,
                        },
                        {
                          kind: "browser" as DrawerTab,
                          label: "浏览器",
                          Icon: Globe,
                        },
                        {
                          kind: "files" as DrawerTab,
                          label: "文件",
                          Icon: Folder,
                        },
                      ].map(({ kind, label, Icon }) => (
                        <button
                          key={kind}
                          type="button"
                          onClick={() => openOrFocusLauncherKind(kind, true)}
                          className="flex flex-col items-start justify-between h-[84px] p-3.5 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-left transition min-w-0"
                        >
                          <Icon className="w-4 h-4 text-[var(--text-secondary)] stroke-[1.75] shrink-0" />
                          <span className="text-[12.5px] font-medium text-[var(--text-primary)] whitespace-nowrap truncate max-w-full">
                            {label}
                          </span>
                        </button>
                      ))}
                    </div>
                  </div>
                </div>
              </div>
            )}
            {effectiveRenderKind === "side_chat" && (
              <SideChatPanel
                workspacePath={workspacePath}
                runId={runId}
                workspaceFiles={workspaceFiles}
                providers={providers}
                routingGroups={routingGroups}
                defaultModel={activeModelLabel}
                defaultPromptProfile={activePromptProfile}
                pendingQuestion={pendingSideChatQuestion}
                onConsumePendingQuestion={onConsumePendingSideChatQuestion}
                onStatusToast={onStatusToast}
              />
            )}
            {effectiveRenderKind === "overview" && (
              <div className="h-full overflow-y-auto overflow-x-hidden p-3.5 space-y-2.5 text-xs min-w-0 max-w-full break-words">
                {/* 1. 步骤 (Antigravity Step-by-Step Plan Mode) */}
                <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] overflow-hidden">
                  <button
                    type="button"
                    onClick={() => toggleSection("steps")}
                    className="w-full px-3.5 py-2.5 flex items-center justify-between text-left hover:bg-[var(--bg-card-hover)] transition"
                  >
                    <span className="inline-flex items-center gap-2 font-semibold text-[var(--text-primary)]">
                      <Clock className="w-3.5 h-3.5 text-sky-400" />
                      <span>执行计划与步骤</span>
                    </span>
                    <span className="inline-flex items-center gap-2 text-[11px] font-mono text-[var(--text-muted)]">
                      <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] text-[10px] text-[var(--text-secondary)]">
                        {completedStepsCount}/{planSteps.length}
                      </span>
                      {openSections.steps ? (
                        <ChevronDown className="w-3.5 h-3.5" />
                      ) : (
                        <ChevronRight className="w-3.5 h-3.5" />
                      )}
                    </span>
                  </button>
                  {openSections.steps && (
                    <div className="px-3.5 pb-3 pt-2 border-t border-[var(--border-subtle)] space-y-2.5">
                      {planSteps.length > 0 && (
                        <div className="space-y-1">
                          <div className="flex items-center justify-between text-[10px] font-mono text-[var(--text-muted)]">
                            <span>计划进度</span>
                            <span>{stepProgressPct}%</span>
                          </div>
                          <div className="h-1.5 rounded-full bg-[var(--bg-canvas)] overflow-hidden">
                            <div
                              className="h-full rounded-full bg-gradient-to-r from-sky-400 to-emerald-400 transition-all duration-300"
                              style={{ width: `${Math.max(stepProgressPct, 4)}%` }}
                            />
                          </div>
                        </div>
                      )}

                      {planSteps.length === 0 ? (
                        <div className="text-[11px] text-[var(--text-muted)] py-1">
                          发送任务后，这里将按攻防阶段分组实时展示每一步的执行进度与类型标签。
                        </div>
                      ) : (
                        <div className="space-y-2">
                          {groupedPlanPhases.map((grp, gIdx) => {
                            const isLatestGroup = gIdx === groupedPlanPhases.length - 1;
                            const isGroupOpen =
                              expandedPhases[grp.key] !== undefined
                                ? expandedPhases[grp.key]
                                : isLatestGroup || !grp.allDone;
                            return (
                              <div
                                key={grp.key}
                                className="rounded-xl bg-[var(--bg-canvas)]/70 border border-[var(--border-subtle)] overflow-hidden"
                              >
                                <button
                                  type="button"
                                  onClick={() =>
                                    setExpandedPhases((prev) => ({
                                      ...prev,
                                      [grp.key]: !isGroupOpen,
                                    }))
                                  }
                                  className="w-full px-2.5 py-1.5 flex items-center justify-between text-left hover:bg-white/[0.03] transition"
                                >
                                  <span className="inline-flex items-center gap-1.5 text-[10.5px] font-semibold text-[var(--text-secondary)]">
                                    {isGroupOpen ? (
                                      <ChevronDown className="w-3 h-3" />
                                    ) : (
                                      <ChevronRight className="w-3 h-3" />
                                    )}
                                    <span>{grp.phase}</span>
                                  </span>
                                  <span className="text-[10px] font-mono text-[var(--text-muted)]">
                                    {grp.steps.filter((s) => s.status === "done").length}/{grp.steps.length}
                                  </span>
                                </button>
                                {isGroupOpen && (
                                  <div className="px-2 pb-2 pt-1 space-y-1 border-t border-white/[0.05]">
                                    {grp.rows.map((row) => {
                                      if (row.kind === "batch") {
                                        const isBatchOpen = Boolean(expandedBatchIds[row.id]);
                                        const kindBadge = STEP_KIND_META[row.stepKind] ?? STEP_KIND_META.action;
                                        const hasRunning = row.runningCount > 0;
                                        const hasErrOnly = row.errorCount === row.steps.length;
                                        const previewSlice = isBatchOpen ? row.steps.slice(-30) : [];
                                        const hiddenCount = Math.max(0, row.steps.length - previewSlice.length);
                                        return (
                                          <div
                                            key={row.id}
                                            className="rounded-lg bg-white/[0.03] border border-white/[0.05] overflow-hidden"
                                          >
                                            <button
                                              type="button"
                                              onClick={() =>
                                                setExpandedBatchIds((prev) => ({
                                                  ...prev,
                                                  [row.id]: !isBatchOpen,
                                                }))
                                              }
                                              className="w-full px-2 py-1.5 flex items-center justify-between gap-2 text-left hover:bg-[var(--bg-card)]/80 transition"
                                            >
                                              <span className="inline-flex items-center gap-1.5 min-w-0">
                                                {hasRunning ? (
                                                  <span className="w-4 h-4 rounded-full bg-sky-500/20 border border-sky-400 flex items-center justify-center shrink-0">
                                                    <span className="w-1.5 h-1.5 rounded-full bg-sky-400 animate-pulse" />
                                                  </span>
                                                ) : hasErrOnly ? (
                                                  <span className="w-4 h-4 rounded-full bg-rose-500/15 border border-rose-500/40 flex items-center justify-center shrink-0">
                                                    <AlertCircle className="w-3 h-3 text-rose-400" />
                                                  </span>
                                                ) : (
                                                  <span className="w-4 h-4 rounded-full bg-emerald-500/15 border border-emerald-500/40 flex items-center justify-center shrink-0">
                                                    <CheckCircle2 className="w-3 h-3 text-emerald-400" />
                                                  </span>
                                                )}
                                                <span className="text-[11px] font-medium text-[var(--text-primary)] truncate">
                                                  {row.familyLabel}
                                                </span>
                                                <span className="px-1.5 py-0.2 rounded-full bg-sky-500/15 text-sky-300 text-[9.5px] font-mono shrink-0">
                                                  ×{row.steps.length}
                                                </span>
                                                {row.errorCount > 0 && (
                                                  <span className="px-1.5 py-0.2 rounded-full bg-rose-500/15 text-rose-300 text-[9.5px] font-mono shrink-0">
                                                    {row.errorCount} 失败
                                                  </span>
                                                )}
                                              </span>
                                              <span className="inline-flex items-center gap-1 shrink-0">
                                                <span
                                                  className={`px-1.5 py-0.2 rounded-full text-[9.5px] font-mono ${kindBadge.cls}`}
                                                >
                                                  {kindBadge.label}
                                                </span>
                                                {row.avgMs != null && (
                                                  <span className="text-[9.5px] font-mono text-[var(--text-muted)]">
                                                    ~{row.avgMs}ms
                                                  </span>
                                                )}
                                                {isBatchOpen ? (
                                                  <ChevronDown className="w-3 h-3 text-[var(--text-muted)]" />
                                                ) : (
                                                  <ChevronRight className="w-3 h-3 text-[var(--text-muted)]" />
                                                )}
                                              </span>
                                            </button>
                                            {isBatchOpen && (
                                              <div className="px-2 pb-1.5 pt-1 space-y-0.5 border-t border-white/[0.045] max-h-56 overflow-y-auto">
                                                {hiddenCount > 0 && (
                                                  <div className="text-[9.5px] font-mono text-[var(--text-muted)] px-1 py-0.5">
                                                    已省略较早的 {hiddenCount} 条同类型记录，仅展示最近 {previewSlice.length} 条
                                                  </div>
                                                )}
                                                {previewSlice.map((s) => (
                                                  <button
                                                    key={s.id}
                                                    type="button"
                                                    onClick={() => {
                                                      setExpandedStepId(expandedStepId === s.id ? null : s.id);
                                                      if (s.nodeId) onFocusGraphNode?.(s.nodeId);
                                                    }}
                                                    className="w-full text-left px-1.5 py-0.5 rounded hover:bg-[var(--bg-card)]/70 flex items-center justify-between gap-1.5 text-[10px]"
                                                  >
                                                    <span className="truncate text-[var(--text-secondary)]">
                                                      <span className="font-mono text-[9.5px] text-[var(--text-muted)] mr-1">
                                                        #{s.globalSeq}
                                                      </span>
                                                      {s.title}
                                                    </span>
                                                    <span className="font-mono text-[9px] text-[var(--text-muted)] shrink-0">
                                                      {s.status === "error" ? "ERR" : s.elapsedMs != null ? `${s.elapsedMs}ms` : "OK"}
                                                    </span>
                                                  </button>
                                                ))}
                                              </div>
                                            )}
                                          </div>
                                        );
                                      }
                                      const s = row.step;
                                      const isExpanded = expandedStepId === s.id;
                                      const kindBadge = STEP_KIND_META[s.stepKind] ?? STEP_KIND_META.action;
                                      return (
                                        <div key={s.id} className="relative flex gap-2">
                                          <div className="relative z-10 mt-1 shrink-0">
                                            {s.status === "done" ? (
                                              <span className="w-4 h-4 rounded-full bg-emerald-500/15 border border-emerald-500/40 flex items-center justify-center">
                                                <CheckCircle2 className="w-3 h-3 text-emerald-400" />
                                              </span>
                                            ) : s.status === "running" ? (
                                              <span className="w-4 h-4 rounded-full bg-sky-500/20 border border-sky-400 flex items-center justify-center">
                                                <span className="w-1.5 h-1.5 rounded-full bg-sky-400 animate-pulse" />
                                              </span>
                                            ) : s.status === "error" ? (
                                              <span className="w-4 h-4 rounded-full bg-rose-500/15 border border-rose-500/40 flex items-center justify-center">
                                                <AlertCircle className="w-3 h-3 text-rose-400" />
                                              </span>
                                            ) : (
                                              <span className="w-4 h-4 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-center text-[9px] font-mono text-[var(--text-muted)]">
                                                {s.globalSeq}
                                              </span>
                                            )}
                                          </div>
                                          <button
                                            type="button"
                                            onClick={() => {
                                              setExpandedStepId(isExpanded ? null : s.id);
                                              if (s.nodeId) onFocusGraphNode?.(s.nodeId);
                                            }}
                                            className={`flex-1 min-w-0 text-left px-2 py-1 rounded-lg transition ${
                                              s.status === "running"
                                                ? "bg-sky-500/10 border border-sky-500/30"
                                                : "hover:bg-[var(--bg-card)]/80"
                                            }`}
                                          >
                                            <div className="flex items-center justify-between gap-1.5">
                                              <span
                                                className={`text-[11px] font-medium truncate ${
                                                  s.status === "running"
                                                    ? "shimmer-text"
                                                    : s.status === "done"
                                                      ? "text-[var(--text-primary)]"
                                                      : "text-[var(--text-secondary)]"
                                                }`}
                                              >
                                                <span className="font-mono text-[10px] text-[var(--text-muted)] mr-1">
                                                  #{s.globalSeq}
                                                </span>
                                                {s.title}
                                              </span>
                                              <span className="inline-flex items-center gap-1 shrink-0">
                                                <span
                                                  className={`px-1.5 py-0.2 rounded-full text-[9.5px] font-mono ${kindBadge.cls}`}
                                                >
                                                  {kindBadge.label}
                                                </span>
                                                {s.elapsedMs != null && (
                                                  <span className="text-[9.5px] font-mono text-[var(--text-muted)]">
                                                    {s.elapsedMs}ms
                                                  </span>
                                                )}
                                              </span>
                                            </div>
                                            {isExpanded && (s.detail || s.evidencePath) && (
                                              <div className="mt-1 space-y-1 text-[10px] text-[var(--text-secondary)] leading-relaxed break-words">
                                                {s.detail && <div>{s.detail}</div>}
                                                {s.evidencePath && (
                                                  <div
                                                    onClick={(e) => {
                                                      e.stopPropagation();
                                                      onOpenWorkspaceFile?.(s.evidencePath!);
                                                    }}
                                                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-indigo-500/15 text-indigo-300 font-mono hover:bg-indigo-500/25 cursor-pointer"
                                                  >
                                                    📎 {s.evidencePath}
                                                  </div>
                                                )}
                                              </div>
                                            )}
                                          </button>
                                        </div>
                                      );
                                    })}
                                  </div>
                                )}
                              </div>
                            );
                          })}
                        </div>
                      )}
                    </div>
                  )}
                </div>

                {/* 2. 用量 */}
                <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] overflow-hidden">
                  <button
                    type="button"
                    onClick={() => toggleSection("usage")}
                    className="w-full px-3.5 py-2.5 flex items-center justify-between text-left hover:bg-[var(--bg-card-hover)] transition"
                  >
                    <span className="inline-flex items-center gap-2 font-semibold text-[var(--text-primary)]">
                      <Layers className="w-3.5 h-3.5 text-sky-400" />
                      <span>用量</span>
                    </span>
                    <span className="inline-flex items-center gap-2 text-[11px] font-mono text-[var(--text-muted)]">
                      <span>{usageLabel}</span>
                      {openSections.usage ? (
                        <ChevronDown className="w-3.5 h-3.5" />
                      ) : (
                        <ChevronRight className="w-3.5 h-3.5" />
                      )}
                    </span>
                  </button>
                  {openSections.usage && (
                    <div className="px-3.5 pb-3 pt-1 border-t border-[var(--border-subtle)] space-y-2.5">
                      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] min-w-0">
                        <span className="text-[var(--text-secondary)] font-mono truncate min-w-0">
                          {contextUsage
                            ? `活跃 ${formatTok(contextUsage.used_tokens)} / ${formatTok(contextUsage.max_ctx)}`
                            : "未关联运行上下文"}
                        </span>
                        {onCompactContext && (
                          <button
                            type="button"
                            disabled={!contextUsage || compactingContext}
                            onClick={() => void onCompactContext()}
                            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)] hover:border-[var(--border-strong)] disabled:opacity-45 transition shrink-0"
                          >
                            <Minimize2 className="w-3 h-3" />
                            <span>{compactingContext ? "压缩中..." : "压缩上下文"}</span>
                          </button>
                        )}
                      </div>
                      <div className="h-1.5 rounded-full bg-[var(--bg-canvas)] overflow-hidden">
                        <div
                          className={`h-full rounded-full transition-all ${
                            usagePercent >= 85
                              ? "bg-rose-400"
                              : usagePercent >= 65
                                ? "bg-amber-400"
                                : "bg-sky-400"
                          }`}
                          style={{ width: `${usageBarPct}%` }}
                        />
                      </div>
                      {contextUsage && (
                        <>
                          <div className="grid grid-cols-3 gap-1.5 text-[10px] font-mono text-[var(--text-muted)]">
                            <div className="min-w-0 px-2.5 py-1.5 rounded-xl bg-[var(--bg-canvas)]">
                              <div className="truncate">主模型</div>
                              <div className="text-[var(--text-primary)] truncate">
                                {formatTok(contextUsage.main_model_tokens)}
                              </div>
                            </div>
                            <div className="min-w-0 px-2.5 py-1.5 rounded-xl bg-[var(--bg-canvas)]">
                              <div className="truncate">JEV 裁决</div>
                              <div className="text-[var(--text-primary)] truncate">
                                {formatTok(contextUsage.jev_tokens)}
                              </div>
                            </div>
                            <div className="min-w-0 px-2.5 py-1.5 rounded-xl bg-[var(--bg-canvas)]">
                              <div className="truncate">MCP 摘要</div>
                              <div className="text-[var(--text-primary)] truncate">
                                {formatTok(contextUsage.mcp_tokens)}
                              </div>
                            </div>
                          </div>
                          <div className="flex flex-wrap items-center justify-between gap-2 text-[10px] font-mono text-[var(--text-muted)] min-w-0">
                            <span className="truncate">
                              累计算力: {formatTok(contextUsage.cumulative_tokens ?? contextUsage.used_tokens)}
                            </span>
                            <span className="truncate">
                              已折叠: {contextUsage.folded_message_count ?? 0} 条 · 压缩 {contextUsage.compaction_count} 次
                            </span>
                          </div>
                        </>
                      )}
                    </div>
                  )}
                </div>

                {/* 2B. v0.9.14 Fig 1: 子智能体 collapsible card matching 后台任务 (NO 详情 button) */}
                <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] overflow-hidden">
                  <button
                    type="button"
                    onClick={() => setOverviewSubagentsOpen((v) => !v)}
                    className="w-full px-3.5 py-2.5 flex items-center justify-between gap-2 text-left hover:bg-[var(--bg-card-hover)] transition"
                  >
                    <span className="inline-flex items-center gap-2 text-[12.5px] font-medium text-[var(--text-primary)]">
                      <span>子智能体</span>
                      <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10.5px] font-mono text-[var(--text-secondary)]">
                        {subagents.length}
                      </span>
                      {activeSubagentCount > 0 && (
                        <span className="text-[10px] font-mono text-[var(--text-muted)]">
                          {activeSubagentCount} 运行中
                        </span>
                      )}
                    </span>
                    <ChevronRight
                      className={`w-3.5 h-3.5 text-[var(--text-muted)] transition-transform ${
                        overviewSubagentsOpen ? "rotate-90" : ""
                      }`}
                    />
                  </button>
                  {overviewSubagentsOpen && (
                    <div className="border-t border-[var(--border-subtle)]">
                      {subagents.length === 0 ? (
                        <div className="px-3.5 py-3 text-[11.5px] text-[var(--text-muted)]">
                          当前会话暂无委派子智能体
                        </div>
                      ) : (
                        <div className="divide-y divide-[var(--border-subtle)]">
                          {subagents.slice(0, 8).map((sa) => {
                            const stLow = (sa.status || "").toLowerCase();
                            const isRun = stLow === "running" || stLow === "queued" || stLow === "active";
                            const isErr = stLow === "failed" || stLow === "error";
                            return (
                              <button
                                key={sa.dispatch_id}
                                type="button"
                                onClick={() => openOrFocusLauncherKind("subagents", false)}
                                className="w-full px-3.5 py-2 flex items-center gap-2.5 text-left hover:bg-[var(--bg-card-hover)] transition"
                              >
                                {isRun ? (
                                  <span className="w-3.5 h-3.5 rounded-full border-2 border-[var(--text-secondary)] border-t-transparent animate-spin shrink-0" />
                                ) : isErr ? (
                                  <AlertCircle className="w-3.5 h-3.5 text-rose-400 shrink-0 stroke-[1.75]" />
                                ) : (
                                  <CheckCircle2 className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0 stroke-[1.6]" />
                                )}
                                <span className="flex-1 min-w-0 truncate text-[12.5px] text-[var(--text-primary)]">
                                  {sa.objective || sa.worker_kind || sa.task_id}
                                </span>
                                {isRun && (
                                  <span className="text-[10px] font-mono text-[var(--text-muted)] shrink-0">
                                    运行中
                                  </span>
                                )}
                              </button>
                            );
                          })}
                        </div>
                      )}
                    </div>
                  )}
                </div>

                <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] overflow-hidden">
                  <button
                    type="button"
                    onClick={() => setOverviewBgOpen((v) => !v)}
                    className="w-full px-3.5 py-2.5 flex items-center justify-between gap-2 text-left hover:bg-[var(--bg-card-hover)] transition"
                  >
                    <span className="inline-flex items-center gap-2 text-[12.5px] font-medium text-[var(--text-primary)]">
                      <span>后台任务</span>
                      <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10.5px] font-mono text-[var(--text-secondary)]">
                        {backgroundTasks.length}
                      </span>
                    </span>
                    <ChevronRight
                      className={`w-3.5 h-3.5 text-[var(--text-muted)] transition-transform ${
                        overviewBgOpen ? "rotate-90" : ""
                      }`}
                    />
                  </button>
                  {overviewBgOpen && (
                    <div className="border-t border-[var(--border-subtle)]">
                      {backgroundTasks.length === 0 ? (
                        <div className="px-3.5 py-3 text-[11.5px] text-[var(--text-muted)]">
                          当前暂无后台运行任务
                        </div>
                      ) : (
                        <div className="divide-y divide-[var(--border-subtle)]">
                          {backgroundTasks.slice(0, 8).map((bg) => {
                            const isRun = bg.status === "running";
                            return (
                              <button
                                key={bg.id}
                                type="button"
                                onClick={() => {
                                  if (onOpenBackgroundTask) onOpenBackgroundTask(bg);
                                  else openOrFocusLauncherKind("background_tasks", false);
                                }}
                                className="w-full px-3.5 py-2 flex items-center justify-between gap-2 text-left hover:bg-[var(--bg-card-hover)] transition"
                              >
                                <span className="inline-flex items-center gap-2 min-w-0">
                                  {isRun ? (
                                    <span className="w-3 h-3 rounded-full border-2 border-[var(--accent-coral)] border-t-transparent animate-spin shrink-0" />
                                  ) : (
                                    <CheckCircle2 className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0 stroke-[1.6]" />
                                  )}
                                  <span className="truncate text-[12px] text-[var(--text-primary)]">
                                    {bg.title || bg.command || bg.id}
                                  </span>
                                </span>
                                <span className="text-[10px] font-mono text-[var(--text-muted)] shrink-0">
                                  {bg.status}
                                </span>
                              </button>
                            );
                          })}
                          {backgroundTasks.length > 8 && (
                            <button
                              type="button"
                              onClick={() => openOrFocusLauncherKind("background_tasks", false)}
                              className="w-full px-3.5 py-2 text-left text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
                            >
                              查看全部 {backgroundTasks.length} 个后台任务 →
                            </button>
                          )}
                        </div>
                      )}
                    </div>
                  )}
                </div>

                {/* 3. 战果与能力 (v0.6.6 单一数据源 4 态互斥计数: Total == 已核验 + 待复核 + 已过期 + 原始线索) */}
                <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] overflow-hidden">
                  <div className="w-full px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-1.5 text-left hover:bg-[var(--bg-card-hover)] transition">
                    <button
                      type="button"
                      onClick={() => toggleSection("results")}
                      className="inline-flex items-center gap-2 font-semibold text-[var(--text-primary)]"
                    >
                      <Award className="w-3.5 h-3.5 text-emerald-400" />
                      <span>战果与能力</span>
                      <span className="px-1.5 py-0.5 rounded-full bg-indigo-500/15 text-indigo-300 font-mono text-[10px]">
                        总数 {trustCounts.total}
                      </span>
                    </button>
                    <span className="inline-flex flex-wrap items-center gap-1">
                      <button
                        type="button"
                        onClick={() => setTrustFilter((prev) => (prev === "confirmed" ? "all" : "confirmed"))}
                        className={`px-2 py-0.5 rounded-full font-mono text-[10px] transition ${
                          trustFilter === "confirmed"
                            ? "bg-emerald-500/35 text-emerald-100 ring-1 ring-emerald-400"
                            : "bg-emerald-500/15 text-emerald-300 hover:bg-emerald-500/25"
                        }`}
                        title="点击筛选：已核验 (Confirmed)"
                      >
                        已核验 {trustCounts.confirmed}
                      </button>
                      <button
                        type="button"
                        onClick={() => setTrustFilter((prev) => (prev === "verify" ? "all" : "verify"))}
                        className={`px-2 py-0.5 rounded-full font-mono text-[10px] transition ${
                          trustFilter === "verify"
                            ? "bg-amber-500/35 text-amber-100 ring-1 ring-amber-400"
                            : "bg-amber-500/15 text-amber-300 hover:bg-amber-500/25"
                        }`}
                        title="点击筛选：待复核 (Verify · 唯一合法 JEV 入队态)"
                      >
                        待复核 {trustCounts.verify}
                      </button>
                      <button
                        type="button"
                        onClick={() => setTrustFilter((prev) => (prev === "stale" ? "all" : "stale"))}
                        className={`px-2 py-0.5 rounded-full font-mono text-[10px] transition ${
                          trustFilter === "stale"
                            ? "bg-rose-500/35 text-rose-100 ring-1 ring-rose-400"
                            : "bg-rose-500/15 text-rose-300 hover:bg-rose-500/25"
                        }`}
                        title="点击筛选：已过期 (Stale · 证据哈希变动需重验)"
                      >
                        已过期 {trustCounts.stale}
                      </button>
                      <button
                        type="button"
                        onClick={() => setTrustFilter((prev) => (prev === "raw" ? "all" : "raw"))}
                        className={`px-2 py-0.5 rounded-full font-mono text-[10px] transition ${
                          trustFilter === "raw"
                            ? "bg-zinc-500/40 text-zinc-100 ring-1 ring-zinc-400"
                            : "bg-zinc-500/15 text-zinc-300 hover:bg-zinc-500/25"
                        }`}
                        title={onFocusGraphNode ? "点击筛选：原始线索 (Raw · 不进入动机图与 JEV)" : "点击筛选：原始线索"}
                      >
                        原始线索 {trustCounts.raw}
                      </button>
                      <button
                        type="button"
                        onClick={() => toggleSection("results")}
                        className="p-0.5 text-[var(--text-muted)]"
                        aria-label="展开或折叠战果与能力"
                      >
                        {openSections.results ? (
                          <ChevronDown className="w-3.5 h-3.5" />
                        ) : (
                          <ChevronRight className="w-3.5 h-3.5" />
                        )}
                      </button>
                    </span>
                  </div>
                  {openSections.results && (
                    <div className="px-3.5 pb-3 pt-2 border-t border-[var(--border-subtle)] space-y-3">
                      {trustFilter !== "all" && (
                        <div className="flex items-center justify-between text-[10.5px] text-[var(--text-muted)]">
                          <span>
                            当前筛选：
                            <strong className="text-[var(--text-primary)]">
                              {trustFilter === "confirmed"
                                ? "已核验 (Confirmed)"
                                : trustFilter === "verify"
                                  ? "待复核 (Verify)"
                                  : trustFilter === "stale"
                                    ? "已过期 (Stale)"
                                    : "原始线索 (Raw)"}
                            </strong>
                            （{filteredTrustItems.length} 项）
                          </span>
                          <button
                            type="button"
                            onClick={() => setTrustFilter("all")}
                            className="text-indigo-300 hover:underline"
                          >
                            显示全部
                          </button>
                        </div>
                      )}
                      {/* 上半区：已清洗能力与可信条目（排除 Raw 草稿，Raw 单独折叠收纳） */}
                      <div className="space-y-1.5">
                        <div className="flex items-center justify-between text-[10.5px] font-medium text-[var(--text-muted)]">
                          <span>已清洗能力与核验队列</span>
                          <span className="font-mono text-[10px]">
                            总计 {trustCounts.total} = {trustCounts.confirmed}+{trustCounts.verify}+{trustCounts.stale}+{trustCounts.raw}
                          </span>
                        </div>
                        {filteredTrustItems.filter((it) => trustFilter === "raw" || it.state !== "raw").length === 0 ? (
                          <div className="text-[11px] text-[var(--text-muted)]">
                            {trustFilter === "all"
                              ? "运行探测后，经 CapabilitySanitizer 清洗并绑定 SHA-256 证据的能力将点亮于此。"
                              : "当前筛选状态下暂无条目。"}
                          </div>
                        ) : (
                          <div className="flex flex-wrap gap-1.5">
                            {filteredTrustItems
                              .filter((it) => trustFilter === "raw" || it.state !== "raw")
                              .map((it) => {
                                const meta =
                                  CAPABILITY_KIND_META[it.kind as CapabilityKind] ??
                                  CAPABILITY_KIND_META.endpoint;
                                const vBadge =
                                  it.state === "confirmed"
                                    ? { text: "已核验", cls: "bg-emerald-500/20 text-emerald-200 border-emerald-500/40" }
                                    : it.state === "stale"
                                      ? { text: "已过期", cls: "bg-rose-500/20 text-rose-200 border-rose-500/40" }
                                      : it.state === "verify"
                                        ? { text: "待复核", cls: "bg-amber-500/20 text-amber-200 border-amber-500/40" }
                                        : { text: "原始线索", cls: "bg-zinc-500/20 text-zinc-300 border-zinc-500/35" };
                                const hashShort = it.evidenceSha256
                                  ? ` · sha256:${it.evidenceSha256.slice(0, 10)}`
                                  : "";
                                const verdictShort = it.jevVerdictId
                                  ? ` · verdict:${it.jevVerdictId}`
                                  : "";
                                return (
                                  <button
                                    key={it.id}
                                    type="button"
                                    onClick={() => {
                                      if (onFocusGraphNode && it.linkedNodeId && it.state !== "raw") {
                                        onFocusGraphNode(it.linkedNodeId);
                                      } else if (it.evidencePath) {
                                        onOpenWorkspaceFile?.(it.evidencePath);
                                      }
                                    }}
                                    className={`inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full border text-[11px] transition hover:brightness-110 max-w-full ${meta.cls}`}
                                    title={`${meta.title} · 状态: ${vBadge.text} · 证据: ${it.evidencePath || "无"}${hashShort}${verdictShort}`}
                                  >
                                    <span>{meta.icon}</span>
                                    <span className="truncate">{it.title}</span>
                                    <span
                                      className={`px-1.5 py-0 rounded-full border text-[9px] font-medium shrink-0 ${vBadge.cls}`}
                                    >
                                      {vBadge.text}
                                    </span>
                                  </button>
                                );
                              })}
                          </div>
                        )}
                      </div>

                      {/* 折叠收纳：原始线索草稿 (Raw，禁止进入动机图与 JEV) */}
                      {trustFilter === "all" && rawDraftItems.length > 0 && (
                        <div className="pt-1.5 border-t border-white/[0.05]">
                          <button
                            type="button"
                            onClick={() => setRawDraftsExpanded((v) => !v)}
                            className="w-full flex items-center justify-between text-[10.5px] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                          >
                            <span>线索草稿（原始线索 · 未入图/未入 JEV：{rawDraftItems.length}）</span>
                            {rawDraftsExpanded ? (
                              <ChevronDown className="w-3 h-3" />
                            ) : (
                              <ChevronRight className="w-3 h-3" />
                            )}
                          </button>
                          {rawDraftsExpanded && (
                            <div className="mt-1.5 flex flex-wrap gap-1.5">
                              {rawDraftItems.map((it) => (
                                <span
                                  key={it.id}
                                  className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-zinc-500/10 border border-zinc-500/25 text-zinc-300 text-[10.5px] max-w-full truncate"
                                >
                                  <span className="truncate">{it.title}</span>
                                  <span className="text-[9px] text-zinc-400 shrink-0">原始线索</span>
                                </span>
                              ))}
                            </div>
                          )}
                        </div>
                      )}

                      {/* 下半区：已确认战果 (Confirmed Findings) */}
                      <div className="pt-2 border-t border-white/[0.05] space-y-1.5">
                        <div className="text-[10.5px] font-medium text-[var(--text-muted)]">
                          已确认战果 (Findings)
                        </div>
                        {confirmedNodes.length === 0 ? (
                          <div className="text-[11px] text-[var(--text-muted)]">
                            暂无经 JEV 核验通过的 Confirmed 战果。
                          </div>
                        ) : (
                          <div className="space-y-1.5">
                            {confirmedNodes.map((c) => (
                              <div
                                key={c.id}
                                className="p-2 rounded-xl bg-emerald-500/8 border border-emerald-500/30 flex items-start justify-between gap-2"
                              >
                                <button
                                  type="button"
                                    disabled={!onFocusGraphNode}
                                  onClick={() => onFocusGraphNode?.(c.id)}
                                  className="min-w-0 flex-1 text-left"
                                    title={onFocusGraphNode ? "点击同步高亮攻击图节点" : undefined}
                                >
                                  <div className="flex items-center gap-1.5 min-w-0">
                                    <span className="text-[11.5px] font-semibold text-emerald-200 truncate">
                                      {c.title}
                                    </span>
                                    <span
                                      className={`px-1.5 py-0 rounded-full border text-[9px] shrink-0 ${
                                        c.verification_state === "needs_reverify"
                                          ? "bg-rose-500/20 border-rose-500/40 text-rose-200"
                                          : c.verification_state === "jev_verified" || c.jev_verdict_id
                                            ? "bg-emerald-500/20 border-emerald-500/40 text-emerald-200"
                                            : c.verification_state === "artifact_readable" || c.evidence_sha256
                                              ? "bg-sky-500/20 border-sky-500/40 text-sky-200"
                                              : "bg-zinc-500/20 border-zinc-500/35 text-zinc-300"
                                      }`}
                                      title={
                                        c.evidence_sha256
                                          ? `sha256:${c.evidence_sha256.slice(0, 12)}${c.jev_verdict_id ? ` · ${c.jev_verdict_id}` : ""}`
                                          : undefined
                                      }
                                    >
                                      {c.verification_state === "needs_reverify"
                                        ? "需重验"
                                        : c.verification_state === "jev_verified" || c.jev_verdict_id
                                          ? "JEV 已裁决"
                                          : c.verification_state === "artifact_readable" || c.evidence_sha256
                                            ? "证据可读"
                                            : "已上报"}
                                    </span>
                                  </div>
                                  <div className="text-[10px] text-[var(--text-secondary)] line-clamp-2 mt-0.5">
                                    {c.summary}
                                  </div>
                                </button>
                                {c.evidence_path && (
                                  <button
                                    type="button"
                                    onClick={() => onOpenWorkspaceFile?.(c.evidence_path!)}
                                    className="px-2 py-0.5 rounded-full bg-emerald-500/20 text-emerald-200 text-[10px] font-mono shrink-0 hover:bg-emerald-500/30 transition"
                                    title={c.evidence_path}
                                  >
                                    证据
                                  </button>
                                )}
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    </div>
                  )}
                </div>

                {/* 4. 交付物 (frame_012.png compact uppercase extension row list) */}
                <div className="rounded-xl bg-[var(--bg-rail)] border border-[var(--border-subtle)] overflow-hidden">
                  <button
                    type="button"
                    onClick={() => toggleSection("deliverables")}
                    className="w-full px-3.5 py-2.5 flex items-center justify-between text-left hover:bg-white/[0.03] transition"
                  >
                    <span className="inline-flex items-center gap-2 font-medium text-[var(--text-primary)]">
                      <FileCode2 className="w-3.5 h-3.5 text-[var(--text-muted)]" />
                      <span>Outputs · 交付物</span>
                    </span>
                    <span className="inline-flex items-center gap-2 text-[11px] font-mono text-[var(--text-muted)]">
                      <span>{deliverables.length}</span>
                      {openSections.deliverables ? (
                        <ChevronDown className="w-3.5 h-3.5" />
                      ) : (
                        <ChevronRight className="w-3.5 h-3.5" />
                      )}
                    </span>
                  </button>
                  {openSections.deliverables && (
                    <div className="px-2 pb-2.5 pt-1 border-t border-[var(--border-subtle)] space-y-0.5">
                      {deliverables.length === 0 ? (
                        <div className="px-2 py-1 text-[11px] text-[var(--text-muted)]">
                          暂无 PoC 脚本或报告交付物。
                        </div>
                      ) : (
                        <>
                          {(showAllDeliverables ? deliverables : deliverables.slice(0, 8)).map((f) => {
                            const baseName = f.relative_path.split(/[\\/]/).pop() || f.relative_path;
                            const ext = baseName.includes(".")
                              ? baseName.split(".").pop()?.toUpperCase() || "FILE"
                              : "FILE";
                            return (
                              <button
                                key={f.relative_path}
                                type="button"
                                onClick={() => onOpenWorkspaceFile?.(f.relative_path)}
                                title={`${f.relative_path} (${formatBytes(f.size_bytes)})`}
                                className="w-full min-w-0 overflow-hidden flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg hover:bg-white/[0.04] text-[12px] transition text-left"
                              >
                                <span className="min-w-0 flex-1 truncate text-[var(--text-secondary)] hover:text-[var(--text-primary)]">
                                  {baseName}
                                </span>
                                <span className="text-[10px] font-mono text-[var(--text-muted)] tracking-wider shrink-0">
                                  {ext}
                                </span>
                              </button>
                            );
                          })}
                          {deliverables.length > 8 && (
                            <button
                              type="button"
                              onClick={() => setShowAllDeliverables((v) => !v)}
                              className="w-full py-1 rounded-lg text-[10.5px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-white/[0.04] transition"
                            >
                              {showAllDeliverables
                                ? "收起交付物列表"
                                : `展开其余 ${deliverables.length - 8} 项交付物`}
                            </button>
                          )}
                        </>
                      )}
                    </div>
                  )}
                </div>

                {/* Used in this session (frame_012.png bottom context summary) */}
                <div className="pt-2 border-t border-[var(--border-subtle)] space-y-1.5 px-1">
                  <div className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                    Used in this session
                  </div>
                  <div className="space-y-1 text-[11.5px]">
                    <div className="flex items-center justify-between gap-2 text-[var(--text-muted)]">
                      <span>Files</span>
                      <span className="font-mono text-[11px] text-[var(--text-secondary)] truncate">
                        {visibleWorkspaceFiles.length} workspace files
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2 text-[var(--text-muted)]">
                      <span>Verified</span>
                      <span className="font-mono text-[11px] text-[var(--text-secondary)] truncate">
                        {trustCounts.confirmed} confirmed · {trustCounts.verify} verify
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2 text-[var(--text-muted)]">
                      <span>Context</span>
                      <span className="font-mono text-[11px] text-[var(--text-secondary)] truncate">
                        {contextUsage ? `${usageLabel} (${formatTok(contextUsage.used_tokens)})` : "Ready"}
                      </span>
                    </div>
                    {runUsageLedger && runUsageLedger.total_tokens > 0 && (
                      <div className="flex items-center justify-between gap-2 text-[var(--text-muted)]">
                        <span>Tokens</span>
                        <span
                          className="font-mono text-[11px] text-[var(--text-secondary)] truncate"
                          title={`In ${runUsageLedger.input_tokens} · Out ${runUsageLedger.output_tokens} · Cache ${runUsageLedger.cache_read_tokens}`}
                        >
                          {formatTok(runUsageLedger.total_tokens)}
                          {runUsageLedger.cache_read_tokens > 0
                            ? ` (cache ${formatTok(runUsageLedger.cache_read_tokens)})`
                            : ""}
                        </span>
                      </div>
                    )}
                    <div className="flex items-center justify-between gap-2 text-[var(--text-muted)]">
                      <span>Subagents</span>
                      <span className="font-mono text-[11px] text-[var(--text-secondary)] truncate">
                        {subagents?.length ?? 0} active/recorded
                      </span>
                    </div>
                  </div>
                </div>

                {/* 5. 子智能体 */}
                <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] overflow-hidden">
                  <button
                    type="button"
                    onClick={() => toggleSection("subagents")}
                    className="w-full px-3.5 py-2.5 flex items-center justify-between text-left hover:bg-[var(--bg-card-hover)] transition"
                  >
                    <span className="inline-flex items-center gap-2 font-semibold text-[var(--text-primary)]">
                      <Bot className="w-3.5 h-3.5 text-emerald-300" />
                      <span>子智能体</span>
                    </span>
                    <span className="inline-flex items-center gap-2 text-[11px] font-mono text-[var(--text-muted)]">
                      <span>
                        {externalAgents.filter((a) => a.installed && a.enabled).length} 在线
                      </span>
                      {openSections.subagents ? (
                        <ChevronDown className="w-3.5 h-3.5" />
                      ) : (
                        <ChevronRight className="w-3.5 h-3.5" />
                      )}
                    </span>
                  </button>
                  {openSections.subagents && (
                    <div className="px-3.5 pb-3 pt-1.5 border-t border-[var(--border-subtle)] space-y-1.5">
                      {externalAgents
                        .filter((a) => a.enabled)
                        .slice(0, 8)
                        .map((a) => (
                          <div
                            key={a.id}
                            className="flex items-center justify-between px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px]"
                          >
                            <span className="flex items-center gap-2 min-w-0">
                              <AgentBrandIcon id={a.id} size={16} />
                              <span className="text-[var(--text-primary)] truncate">
                                {a.label}
                              </span>
                            </span>
                            <span className="flex items-center gap-1.5 shrink-0 font-mono text-[10px]">
                              <span
                                className={`w-1.5 h-1.5 rounded-full ${
                                  a.installed ? "bg-emerald-400" : "bg-zinc-500"
                                }`}
                              />
                              <span className="text-[var(--text-muted)]">
                                {a.gateway_bound ? a.bound_model || ":6520" : a.exec_env}
                              </span>
                            </span>
                          </div>
                        ))}
                      {logs.length > 0 && (
                        <div className="pt-1 text-[10px] font-mono text-[var(--text-muted)] truncate">
                          最近心跳：{logs[0].title} ({logs[0].timestamp})
                        </div>
                      )}
                    </div>
                  )}
                </div>
              </div>
            )}

            {/* ClawsGO-style File Explorer (clicking a file opens the dedicated split Editor Pane!) */}
            {effectiveRenderKind === "files" && (
              <div
                data-drop-zone="files"
                onDragOver={(e) => {
                  if (isExternalFileDrag(e.dataTransfer)) {
                    e.preventDefault();
                    if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
                    setFilesDragOver(true);
                  }
                }}
                onDragLeave={(e) => {
                  if (!e.currentTarget.contains(e.relatedTarget as Node)) {
                    setFilesDragOver(false);
                  }
                }}
                onDrop={(e) => {
                  if (isExternalFileDrag(e.dataTransfer)) {
                    e.preventDefault();
                    e.stopPropagation();
                    setFilesDragOver(false);
                    window.dispatchEvent(
                      new CustomEvent("handler:native-drag-state", {
                        detail: { active: false, overFilesZone: false, count: 0 },
                      }),
                    );
                    void extractFilesFromDataTransfer(e.dataTransfer).then((dropped) => {
                      if (dropped.length > 0) {
                        void handleDrawerUploadFiles(dropped);
                      }
                    });
                  }
                }}
                className="relative h-full flex flex-col min-h-0"
              >
                {filesDragOver && (
                  <div className="absolute inset-2 z-30 rounded-2xl bg-[var(--bg-card)]/90 border-2 border-dashed border-zinc-400/75 flex items-center justify-center pointer-events-none">
                    <span className="text-xs font-medium text-[var(--text-primary)]">
                      松开以直接上传至工作区
                    </span>
                  </div>
                )}
                <div className="px-3.5 py-2.5 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 shrink-0">
                  <div className="min-w-0">
                    <div className="text-xs font-semibold text-[var(--text-primary)] truncate">
                      文件 ({visibleWorkspaceFiles.length})
                    </div>
                    {workspacePath && (
                      <div
                        className="text-[10px] font-mono text-[var(--text-muted)] truncate"
                        title={workspacePath}
                      >
                        {workspacePath}
                      </div>
                    )}
                  </div>
                  <div className="flex items-center gap-1 shrink-0">
                    <input
                      ref={drawerUploadRef}
                      type="file"
                      multiple
                      className="hidden"
                      onChange={(e) => void handleDrawerUploadFiles(e.target.files)}
                    />
                    <button
                      type="button"
                      disabled={uploadingFiles || !workspacePath}
                      onClick={() => void handleTriggerDrawerUpload()}
                      className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] disabled:opacity-50 transition"
                      title="上传本地文件（支持 PDF / DOCX / XLSX / PPTX / 文本 / 压缩包 / 大文件）"
                    >
                      <FilePlus2 className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setCreatingKind("dir");
                        setCreateDraft("");
                      }}
                      className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                      title="新建文件夹"
                    >
                      <FolderPlus className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={handleToggleHiddenFiles}
                      className={`p-1.5 rounded-full transition ${
                        effectiveShowHidden
                          ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                          : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
                      }`}
                      title={
                        effectiveShowHidden
                          ? "隐藏系统内部目录 (.handler/)"
                          : "显示隐藏内部文件 (.handler/)"
                      }
                    >
                      {effectiveShowHidden ? (
                        <Eye className="w-3.5 h-3.5" />
                      ) : (
                        <EyeOff className="w-3.5 h-3.5" />
                      )}
                    </button>
                    <button
                      type="button"
                      onClick={() => void onRefreshFiles()}
                      className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                      title="刷新目录"
                    >
                      <RefreshCw className="w-3.5 h-3.5" />
                    </button>
                    {workspacePath && (
                      <button
                        type="button"
                        onClick={() =>
                          void openLocalPath(workspacePath).catch((e) =>
                            onStatusToast(`打开目录失败: ${String(e)}`),
                          )
                        }
                        className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                        title="在文件管理器中打开"
                      >
                        <FolderOpen className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                </div>

                {creatingKind && (
                  <form
                    onSubmit={(e) => void handleCreateEntry(e)}
                    className="px-3 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-rail-deep)]/40 flex items-center gap-1.5 shrink-0"
                  >
                    <input
                      autoFocus
                      value={createDraft}
                      onChange={(e) => setCreateDraft(e.target.value)}
                      placeholder={
                        creatingKind === "dir"
                          ? "输入文件夹名 (如 notes)"
                          : "输入文件路径 (如 exp.py)"
                      }
                      className="flex-1 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] font-mono text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
                    />
                    <button
                      type="submit"
                      className="px-2.5 py-1 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[10px] font-medium"
                    >
                      创建
                    </button>
                    <button
                      type="button"
                      onClick={() => setCreatingKind(null)}
                      className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  </form>
                )}

                <div className="px-2.5 py-1.5 border-b border-[var(--border-subtle)] shrink-0">
                  <div className="relative">
                    <Search className="w-3 h-3 text-[var(--text-muted)] absolute left-2.5 top-1/2 -translate-y-1/2" />
                    <input
                      value={filesFilterQuery}
                      onChange={(e) => setFilesFilterQuery(e.target.value)}
                      placeholder="筛选工作区文件..."
                      className="w-full pl-7 pr-6 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none"
                    />
                    {filesFilterQuery && (
                      <button
                        type="button"
                        onClick={() => setFilesFilterQuery("")}
                        className="absolute right-2 top-1/2 -translate-y-1/2 text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                      >
                        <X className="w-3 h-3" />
                      </button>
                    )}
                  </div>
                </div>

                <div className="flex-1 min-h-0 overflow-y-auto p-2 space-y-0.5">
                  {filesFilterQuery.trim() ? (
                    (() => {
                      const q = filesFilterQuery.trim().toLowerCase();
                      const hits = visibleWorkspaceFiles.filter(
                        (f) => !f.is_dir && f.relative_path.toLowerCase().includes(q),
                      );
                      if (hits.length === 0) {
                        return (
                          <div className="p-4 text-center text-xs text-[var(--text-muted)]">
                            未匹配到包含「{filesFilterQuery}」的文件
                          </div>
                        );
                      }
                      return hits.slice(0, 60).map((f) => (
                        <button
                          key={f.relative_path}
                          type="button"
                          onClick={() => onOpenWorkspaceFile?.(f.relative_path)}
                          className={`w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-full text-xs transition text-left ${
                            activeFilePath === f.relative_path
                              ? "bg-[var(--bg-card)] text-[var(--text-primary)] border border-[var(--border-strong)] font-medium"
                              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]/70"
                          }`}
                        >
                          <span className="flex items-center gap-1.5 min-w-0 font-mono truncate">
                            {fileIconForName(f.relative_path)}
                            <span className="truncate">{f.relative_path}</span>
                          </span>
                          <span className="text-[10px] font-mono text-[var(--text-muted)] shrink-0">
                            {formatBytes(f.size_bytes)}
                          </span>
                        </button>
                      ));
                    })()
                  ) : fileTree.length === 0 ? (
                    <div className="p-4 text-center text-xs text-[var(--text-muted)]">
                      当前工作区暂无文件，点击上方图标新建文件或运行任务。
                    </div>
                  ) : (
                    renderTreeNodes(fileTree, 0)
                  )}
                </div>
              </div>
            )}

            {onFocusGraphNode && effectiveRenderKind === "graph" && (
              <ResearchGraphView
                workspacePath={workspacePath}
                graph={graph}
                focusedNodeId={focusedNodeId}
                teamStatus={teamStatus}
                operatorName={operatorName}
                onRefreshGraph={onRefreshGraph}
                onStatusToast={onStatusToast}
              />
            )}

            {/* Real Interactive PTY Terminal + Agent Stream Toggle */}
            {effectiveRenderKind === "terminal" && (
              <div className="keep-dark h-full flex flex-col bg-[#111113] min-h-0">
                <div className="px-3 py-2 border-b border-white/10 flex items-center justify-between gap-2 shrink-0">
                  <div className="inline-flex items-center gap-1 p-0.5 rounded-full bg-white/5 border border-white/10">
                    <button
                      type="button"
                      onClick={() => setTerminalSubMode("pty")}
                      className={`px-3 py-1 rounded-full text-[11px] font-medium transition ${
                        terminalSubMode === "pty"
                          ? "bg-white/15 text-zinc-100"
                          : "text-zinc-400 hover:text-zinc-200"
                      }`}
                    >
                      交互终端 (PTY)
                    </button>
                    <button
                      type="button"
                      onClick={() => setTerminalSubMode("stream")}
                      className={`px-3 py-1 rounded-full text-[11px] font-medium transition ${
                        terminalSubMode === "stream"
                          ? "bg-white/15 text-zinc-100"
                          : "text-zinc-400 hover:text-zinc-200"
                      }`}
                    >
                      Agent 输出流
                    </button>
                  </div>
                  <span className="text-[10px] font-mono text-zinc-500 truncate">
                    {selectedHostEnv}
                  </span>
                </div>

                {terminalSubMode === "pty" ? (
                  <div className="flex-1 min-h-0">
                    <InteractivePtyTerminal
                      sessionKey={ptySessionKey}
                      mode="workspace"
                      hostId={selectedHostEnv}
                      cwd={workspacePath}
                      onStatusToast={onStatusToast}
                    />
                  </div>
                ) : (
                  <div className="flex-1 min-h-0 overflow-y-auto p-3 space-y-0.5 font-mono text-[11.5px] leading-5 select-text">
                    {terminalLines.map((line, i) => {
                      const tone = line.startsWith("[ERR]")
                        ? "text-rose-300"
                        : line.startsWith("[OK]")
                          ? "text-emerald-300"
                          : line.startsWith("[RUN]")
                            ? "text-sky-300"
                            : line.startsWith("===")
                              ? "text-amber-300 font-semibold pt-2"
                              : line.startsWith("$ ") || line.startsWith("[MCP")
                                ? "text-cyan-300"
                                : "text-zinc-300";
                      return (
                        <div
                          key={`${i}-${line.slice(0, 16)}`}
                          className={`${tone} whitespace-pre-wrap break-all`}
                        >
                          {line || " "}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            )}
            {effectiveRenderKind === "browser" && (
              <HackerBrowserPane
                visible={open && effectiveRenderKind === "browser"}
                isResizing={isResizing}
                overlayBlocked={overlayBlocked}
                workspacePath={workspacePath}
                pendingNavigateUrl={pendingBrowserUrl}
                onOpenBrowserSettings={onOpenBrowserSettings}
                onStatusToast={onStatusToast}
              />
            )}
            {effectiveRenderKind === "subagents" && (
              <SubagentsDockedPanel
                subagents={subagents}
                onRefresh={onRefreshSubagents}
                onStatusToast={onStatusToast}
              />
            )}

            {effectiveRenderKind === "background_tasks" && (
              <BackgroundTasksDockedPanel
                runId={runId}
                workspacePath={workspacePath}
                hostEnv={selectedHostEnv}
                tasks={backgroundTasks}
                onOpenTask={(item) => onOpenBackgroundTask?.(item)}
                onCancelTask={(tid) => onCancelBackgroundTask?.(tid)}
                onRefresh={onRefreshBackgroundTasks}
                onStatusToast={onStatusToast}
              />
            )}
            </React.Suspense>
          </div>
          </div>
        </motion.aside>
      )}
    </AnimatePresence>
  );
});
