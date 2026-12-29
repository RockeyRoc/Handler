import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  FileDown,
  FileText,
  FolderOpen,
  GitBranch,
  Loader2,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Terminal,
  X,
} from "lucide-react";
import {
  answerPermission,
  exportRunWriteup,
  readAttachmentDataUrl,
  readEvidenceFile,
  skilloptDistillFromRun,
  subscribePermissionRequested,
} from "../api/bridge";
import { useStickToBottomSpring } from "../hooks/useStickToBottomSpring";
import { relativizeWorkspacePath } from "../hooks/useProtocolSwr";
import { SubagentGlyphIcon } from "./BrandIcons";
import { ScopedApprovalModal } from "./ScopedApprovalModal";
import { ShimmerText } from "./ShimmerText";
import type {
  ActivityLogEntry,
  ChatMessageRecord,
  DrawerTab,
  EvidencePreviewDto,
  ExecutionStepRecord,
  ExternalAgentStatusDto,
  PermissionDecisionKind,
  PermissionRequestEvent,
  PersistedTimelineV2,
  ResearchGraph,
  RunContextUsage,
  SessionCapabilityRecord,
  StepStreamItem,
  SubagentSummaryDto,
  TaskStreamEvent,
  TeamRoomStatus,
  TimelineEntry,
  WorkspaceFileDto,
} from "../types/handler";
import type { BackgroundTaskItem } from "./BackgroundTasksDrawer";
import { RightDrawer } from "./RightDrawer";
import type { OpenTabItem } from "./TitleBar";
import { WorkspaceFileEditorPane } from "./WorkspaceFileEditorPane";

interface TaskWorkbenchViewProps {
  workspacePath: string;
  showTaskGraph: boolean;
  runId?: string | null;
  selectedHostEnv?: string;
  openTabs?: OpenTabItem[];
  activeTabId?: string | null;
  runningRunIds?: Set<string>;
  onSelectTab?: (tab: OpenTabItem) => void;
  onCloseTab?: (tabId: string) => void;
  workspaceFiles: WorkspaceFileDto[];
  graph: ResearchGraph | null;
  chatMessages: ChatMessageRecord[];
  running: boolean;
  logs: ActivityLogEntry[];
  terminalOutput: string;
  taskStreamEvents: TaskStreamEvent[];
  contextUsage: RunContextUsage | null;
  compactingContext: boolean;
  onCompactContext: () => Promise<void>;
  externalAgents: ExternalAgentStatusDto[];
  subagents?: SubagentSummaryDto[];
  onRefreshSubagents?: () => void;
  backgroundTasks?: BackgroundTaskItem[];
  onRefreshBackgroundTasks?: () => void;
  onOpenBackgroundTask?: (item: BackgroundTaskItem) => void;
  onCancelBackgroundTask?: (taskId: string) => void;
  sessionCapabilities?: SessionCapabilityRecord[];
  executionSteps?: ExecutionStepRecord[];
  drawerOpen: boolean;
  drawerWidth: number;
  onDrawerWidthChange: (width: number) => void;
  onResetDrawerWidth: () => void;
  drawerTab: DrawerTab;
  onSelectDrawerTab: (t: DrawerTab) => void;
  onOpenDrawerTab: (t: DrawerTab) => void;
  teamStatus: TeamRoomStatus;
  operatorName: string;
  onRefreshGraph: () => Promise<void>;
  onRefreshFiles: () => Promise<void>;
  onOpenFolder?: (path: string) => void;
  onStatusToast: (msg: string) => void;
  overlayBlocked?: boolean;
  onOpenBrowserSettings?: () => void;
  composerElement: React.ReactNode;
  bottomTerminalElement?: React.ReactNode;
  pendingSideChatQuestion?: string | null;
  onConsumePendingSideChatQuestion?: () => void;
  providers?: import("../types/handler").ProviderSummaryDto[];
  routingGroups?: import("../types/handler").GroupTelemetry[];
  activeModelLabel?: string;
  activePromptProfile?: import("../types/handler").PromptProfile;
}

function isShellStep(kind: string): boolean {
  return kind === "bash" || kind === "shell" || kind.startsWith("shell:");
}

// New rows use shell:[fallback:]<runner backend>[:<WSL distro>]. Old "bash"
// rows also covered Windows/SSH commands, so don't infer their environment.
function shellStepBadge(item: StepStreamItem) {
  const parts = item.kind.trim().split(":");
  const fallback = parts[1] === "fallback";
  const index = fallback ? 2 : 1;
  const backend = parts[index];
  let environment: string;
  switch (backend) {
    case "wsl_kali":
    case "wsl_kali_persistent": {
      const distro = parts.slice(index + 1).join(":").trim();
      environment = distro ? `WSL · ${distro} · Bash` : "WSL · Bash";
      break;
    }
    case "linux_bash":
    case "linux_bash_persistent":
      environment = "Linux · Bash";
      break;
    case "ssh_bash":
      environment = "SSH · Bash";
      break;
    case "windows_powershell":
      environment = "Windows · PowerShell";
      break;
    case "windows_cmd":
      environment = "Windows · CMD";
      break;
    case "windows_git_bash":
      environment = "Windows · Git Bash";
      break;
    case "execd_bash":
      environment = "Execd · Bash";
      break;
    case "execd_powershell":
      environment = "Windows · PowerShell (Execd)";
      break;
    case "code_mode_wsl": {
      const distro = parts[index + 1]?.trim() || "kali-linux";
      environment = `WSL · ${distro} · Bash`;
      break;
    }
    case "code_mode":
      environment = "Host · Bash / Python";
      break;
    default:
      if (/L1 Code Mode/i.test(item.title || "")) {
        environment = "Host · Bash / Python";
      } else {
        environment = item.status === "running" ? "执行环境待确认" : "执行环境未知";
      }
  }
  return {
    label: fallback ? `WSL 不可用，已尝试回退 · ${environment}` : environment,
    tone: fallback
      ? "bg-amber-500/15 text-amber-300 border-amber-500/35"
      : "bg-zinc-500/15 text-zinc-300 border-zinc-500/30",
  };
}

function inferStepCategory(item?: StepStreamItem): {
  category: string;
  label: string;
} {
  const kind = item?.kind ?? "";
  if (kind === "read_file" || kind === "list_dir") {
    return { category: "explore", label: "探索文件" };
  }
  if (isShellStep(kind) || kind === "guard") {
    return { category: "command", label: "执行命令" };
  }
  if (kind === "write_file") {
    return { category: "edit", label: "编辑文件" };
  }
  return { category: "tool", label: "调用工具" };
}

function parseMessageTimeline(msg: ChatMessageRecord): {
  entries: TimelineEntry[];
  elapsedMs: number;
  hasToolSteps: boolean;
} {
  let entries: TimelineEntry[] = [];
  let elapsedMs = msg.elapsed_ms ?? 0;

  if (msg.steps_json) {
    try {
      const parsed = JSON.parse(msg.steps_json) as PersistedTimelineV2 | StepStreamItem[];
      if (
        parsed &&
        !Array.isArray(parsed) &&
        parsed.version === 2 &&
        Array.isArray(parsed.entries)
      ) {
        entries = parsed.entries;
        if (typeof parsed.elapsed_ms === "number") {
          elapsedMs = parsed.elapsed_ms;
        }
      } else if (Array.isArray(parsed) && parsed.length > 0) {
        if (msg.thinking) {
          entries.push({
            kind: "thought",
            text: msg.thinking,
            elapsed_ms: elapsedMs,
          });
        }
        const firstCat = inferStepCategory(parsed[0]);
        entries.push({
          kind: "step_group",
          group_id: `legacy_${msg.id}`,
          category: firstCat.category,
          label: firstCat.label,
          items: parsed,
        });
      }
    } catch {
      // ignore malformed steps_json
    }
  }

  const hasToolSteps = entries.some((e) => e.kind === "step_group");
  return { entries, elapsedMs, hasToolSteps };
}

function summarizeTimelineCategories(entries: TimelineEntry[]): string {
  const seen: string[] = [];
  for (const e of entries) {
    if (e.kind === "step_group" && !seen.includes(e.label)) {
      seen.push(e.label);
    }
  }
  return seen.join("、");
}

function formatDurationMs(ms: number): string {
  if (ms < 1000) return `${Math.max(100, ms)}ms`;
  const secs = Math.floor(ms / 1000);
  if (secs < 60) return `${(ms / 1000).toFixed(1)}s`;
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return `${mins}m ${rem}s`;
}

function renderInlineFormatted(text: string): React.ReactNode {
  const parts = text.split(/(`[^`]+`|\*\*[^*]+\*\*)/g);
  return parts.map((part, i) => {
    if (part.startsWith("`") && part.endsWith("`") && part.length >= 2) {
      return (
        <code
          key={i}
          className="px-1.5 py-0.5 rounded-md bg-[var(--bg-code-inline)] border border-[var(--border-subtle)] font-mono text-[11.5px] text-[var(--text-code-inline)] break-all"
        >
          {part.slice(1, -1)}
        </code>
      );
    }
    if (part.startsWith("**") && part.endsWith("**") && part.length >= 4) {
      return (
        <strong key={i} className="font-semibold text-[var(--text-primary)]">
          {part.slice(2, -2)}
        </strong>
      );
    }
    return <React.Fragment key={i}>{part}</React.Fragment>;
  });
}

function renderMarkdownBlocks(markdown: string): React.ReactNode {
  const segments = markdown.split(/(```[\s\S]*?```)/g);
  return (
    <div className="space-y-2.5 text-[14px] leading-[1.72] tracking-[0.004em] text-[var(--text-markdown)] min-w-0 max-w-full overflow-x-hidden break-words">
      {segments.map((seg, sIdx) => {
        if (seg.startsWith("```") && seg.endsWith("```")) {
          const inner = seg.slice(3, -3);
          const firstNl = inner.indexOf("\n");
          const lang = firstNl >= 0 ? inner.slice(0, firstNl).trim() : "";
          const code = firstNl >= 0 ? inner.slice(firstNl + 1) : inner;
          return (
            <div
              key={sIdx}
              className="rounded-xl overflow-hidden border border-[var(--border-subtle)] bg-[var(--bg-code-block)]"
            >
              {lang && (
                <div className="px-3 py-1 border-b border-[var(--divider-hairline)] text-[10px] font-mono text-[var(--text-muted)] uppercase">
                  {lang}
                </div>
              )}
              <pre className="p-3 overflow-x-auto text-xs font-mono text-[var(--text-primary)] leading-relaxed">
                <code>{code}</code>
              </pre>
            </div>
          );
        }

        const lines = seg.split("\n");
        return (
          <div key={sIdx} className="space-y-1.5">
            {lines.map((line, idx) => {
              if (line.startsWith("# ")) {
                return (
                  <h3
                    key={idx}
                    className="text-base font-semibold text-[var(--text-primary)] pt-1.5"
                  >
                    {renderInlineFormatted(line.slice(2))}
                  </h3>
                );
              }
              if (line.startsWith("## ")) {
                return (
                  <h4
                    key={idx}
                    className="text-sm font-semibold text-[var(--text-primary)] pt-1.5"
                  >
                    {renderInlineFormatted(line.slice(3))}
                  </h4>
                );
              }
              if (line.startsWith("### ")) {
                return (
                  <h5
                    key={idx}
                    className="text-xs font-semibold text-emerald-300 pt-1 uppercase tracking-wide"
                  >
                    {renderInlineFormatted(line.slice(4))}
                  </h5>
                );
              }
              if (line.startsWith("> ")) {
                return (
                  <blockquote
                    key={idx}
                    className="pl-3 border-l-2 border-[var(--border-strong)] text-xs text-[var(--text-muted)] italic"
                  >
                    {renderInlineFormatted(line.slice(2))}
                  </blockquote>
                );
              }
              if (/^\s*[-*]\s+/.test(line)) {
                return (
                  <div key={idx} className="pl-3 flex items-start gap-2">
                    <span className="text-[var(--text-muted)] mt-0.5">•</span>
                    <span className="break-words min-w-0 flex-1">
                      {renderInlineFormatted(line.replace(/^\s*[-*]\s+/, ""))}
                    </span>
                  </div>
                );
              }
              if (/^\s*\d+\.\s+/.test(line)) {
                const m = line.match(/^\s*(\d+\.)\s+(.*)$/);
                return (
                  <div key={idx} className="pl-2 flex items-start gap-2">
                    <span className="font-mono text-xs text-[var(--text-muted)] mt-0.5 shrink-0">
                      {m?.[1]}
                    </span>
                    <span className="break-words min-w-0 flex-1">
                      {renderInlineFormatted(m?.[2] ?? line)}
                    </span>
                  </div>
                );
              }
              if (line.trim() === "") {
                return <div key={idx} className="h-1" />;
              }
              return (
                <p key={idx} className="break-words">
                  {renderInlineFormatted(line)}
                </p>
              );
            })}
          </div>
        );
      })}
    </div>
  );
}

export const TaskWorkbenchView: React.FC<TaskWorkbenchViewProps> = ({
  workspacePath,
  showTaskGraph,
  runId: propRunId,
  selectedHostEnv = "host_local",
  openTabs = [],
  activeTabId = null,
  runningRunIds,
  onSelectTab,
  onCloseTab,
  workspaceFiles,
  graph,
  chatMessages,
  running,
  logs,
  terminalOutput,
  taskStreamEvents,
  contextUsage,
  compactingContext,
  onCompactContext,
  externalAgents,
  subagents = [],
  onRefreshSubagents,
  backgroundTasks = [],
  onRefreshBackgroundTasks,
  onOpenBackgroundTask,
  onCancelBackgroundTask,
  sessionCapabilities = [],
  executionSteps = [],
  drawerOpen,
  drawerWidth,
  onDrawerWidthChange,
  onResetDrawerWidth,
  drawerTab,
  onSelectDrawerTab,
  onOpenDrawerTab,
  teamStatus,
  operatorName,
  onRefreshGraph,
  onRefreshFiles,
  onOpenFolder,
  onStatusToast,
  overlayBlocked = false,
  onOpenBrowserSettings,
  composerElement,
  bottomTerminalElement,
  pendingSideChatQuestion,
  onConsumePendingSideChatQuestion,
  providers,
  routingGroups,
  activeModelLabel,
  activePromptProfile,
}) => {
  const nodes = graph?.nodes ?? [];
  const runId = propRunId ?? graph?.run.id ?? null;

  const containerRef = useRef<HTMLDivElement>(null);
  const {
    scrollRef: streamScrollRef,
    isSticky,
    scrollToBottom,
  } = useStickToBottomSpring<HTMLDivElement>({
    bottomThresholdPx: 70,
    damping: 0.7,
    stiffness: 0.05,
    mass: 1.25,
    dependencyKey: `${chatMessages.length}:${taskStreamEvents.length}:${running}`,
  });
  const [containerWidth, setContainerWidth] = useState(0);
  const [resizingDrawer, setResizingDrawer] = useState(false);
  const [dragDrawerWidth, setDragDrawerWidth] = useState<number | null>(null);
  const resizingDrawerRef = useRef(false);
  const rightDrawerRef = useRef<HTMLElement | null>(null);
  const [pendingPermissions, setPendingPermissions] = useState<PermissionRequestEvent[]>([]);

  useEffect(() => {
    setPendingPermissions([]);
    let active = true;
    let unlisten: (() => void) | null = null;
    void subscribePermissionRequested((ev) => {
      if (!active) return;
      if (runId && ev.run_id && ev.run_id !== runId) return;
      setPendingPermissions((prev) =>
        prev.some((p) => p.request_id === ev.request_id) ? prev : [...prev, ev],
      );
    }).then((fn) => {
      if (!active) fn();
      else unlisten = fn;
    });
    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [runId]);

  const handlePermissionDecision = async (
    requestId: string,
    decision: PermissionDecisionKind,
  ) => {
    try {
      await answerPermission(requestId, decision);
      setPendingPermissions((prev) => prev.filter((p) => p.request_id !== requestId));
    } catch (e) {
      onStatusToast(`响应权限请求失败: ${String(e)}`);
    }
  };

  useEffect(() => {
    const el = containerRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    setContainerWidth(el.clientWidth);
    const observer = new ResizeObserver((entries) => {
      if (resizingDrawerRef.current) return;
      for (const entry of entries) {
        setContainerWidth(entry.contentRect.width);
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const [openEditorFiles, setOpenEditorFiles] = useState<string[]>([]);
  const [activeEditorFile, setActiveEditorFile] = useState<string | null>(null);
  const closeFileTab = useCallback((relPath: string) => {
    setOpenEditorFiles((prev) => {
      const next = prev.filter((p) => p !== relPath);
      setActiveEditorFile((cur) => (cur === relPath ? (next[next.length - 1] ?? null) : cur));
      return next;
    });
  }, []);
  const closeAllFileTabs = useCallback(() => {
    setOpenEditorFiles([]);
    setActiveEditorFile(null);
  }, []);
  const [taskMetaOpen, setTaskMetaOpen] = useState(false);
  const taskMetaWrapRef = useRef<HTMLDivElement>(null);
  const [imagePreviewMap, setImagePreviewMap] = useState<Record<string, string>>({});
  const [lightboxImage, setLightboxImage] = useState<{ src: string; name: string } | null>(null);

  useEffect(() => {
    if (!taskMetaOpen) return;
    const onDocDown = (e: MouseEvent) => {
      if (taskMetaWrapRef.current && !taskMetaWrapRef.current.contains(e.target as Node)) {
        setTaskMetaOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocDown);
    return () => document.removeEventListener("mousedown", onDocDown);
  }, [taskMetaOpen]);

  const isImageAttachment = (att: { name: string; file_type?: string }): boolean => {
    const ft = (att.file_type || "").toLowerCase();
    if (ft.includes("image") || ["png", "jpg", "jpeg", "webp", "gif", "bmp"].includes(ft)) {
      return true;
    }
    const low = att.name.toLowerCase();
    return (
      low.endsWith(".png") ||
      low.endsWith(".jpg") ||
      low.endsWith(".jpeg") ||
      low.endsWith(".webp") ||
      low.endsWith(".gif") ||
      low.endsWith(".bmp")
    );
  };

  const loadedImagePathsRef = useRef<Set<string>>(new Set());

  useEffect(() => {
    loadedImagePathsRef.current.clear();
    setImagePreviewMap({});
  }, [workspacePath]);

  useEffect(() => {
    let disposed = false;
    const toLoad: string[] = [];
    for (const msg of chatMessages) {
      if (msg.role !== "user" || !msg.attachments_json) continue;
      try {
        const arr = JSON.parse(msg.attachments_json);
        if (Array.isArray(arr)) {
          for (const att of arr) {
            if (
              att?.path &&
              att?.name &&
              isImageAttachment(att) &&
              !loadedImagePathsRef.current.has(att.path)
            ) {
              loadedImagePathsRef.current.add(att.path);
              toLoad.push(att.path);
            }
          }
        }
      } catch {
        // ignore
      }
    }
    if (toLoad.length === 0) return;
    for (const p of toLoad) {
      void readAttachmentDataUrl(workspacePath, p)
        .then((dataUrl) => {
          if (!disposed && dataUrl) {
            setImagePreviewMap((prev) => {
              if (prev[p]) return prev;
              const keys = Object.keys(prev);
              // Cap cached base64 previews to 24 entries (LRU eviction) to keep WebView2 RAM lean
              const next: Record<string, string> = {};
              const start = Math.max(0, keys.length - 23);
              for (let i = start; i < keys.length; i++) {
                next[keys[i]] = prev[keys[i]];
              }
              next[p] = dataUrl;
              return next;
            });
          }
        })
        .catch(() => {
          loadedImagePathsRef.current.delete(p);
        });
    }
    return () => {
      disposed = true;
    };
  }, [chatMessages, workspacePath]);

  const handleOpenWorkspaceFile = useCallback((rel: string) => {
    setOpenEditorFiles((prev) => (prev.includes(rel) ? prev : [...prev, rel]));
    setActiveEditorFile(rel);
  }, []);

  const handleFocusGraphNode = useCallback(
    (nodeId: string) => {
      setFocusedNodeId(nodeId);
      onOpenDrawerTab("graph");
    },
    [onOpenDrawerTab],
  );

  // Memoize parsed timelines & markdown AST per persisted message so typing in Composer
  // or streaming token #N never re-runs JSON.parse / regex markdown over earlier messages.
  const messageRenderCache = useMemo(() => {
    const map = new Map<
      string,
      { parsed: ReturnType<typeof parseMessageTimeline>; renderedMd: React.ReactNode }
    >();
    for (const msg of chatMessages) {
      if (msg.role !== "user") {
        map.set(msg.id, {
          parsed: parseMessageTimeline(msg),
          renderedMd: renderMarkdownBlocks(msg.content),
        });
      }
    }
    return map;
  }, [chatMessages]);

  const computeMaxRightWidth = (cw: number, hasEditor: boolean) => {
    const safeCw = cw > 0 ? cw : 1280;
    if (hasEditor) {
      return Math.max(260, Math.min(480, Math.floor(safeCw * 0.36)));
    }
    // Always preserve at least 380px for center chat pane so RightDrawer never swallows/fullscreens the window
    const cap = drawerTab === "browser" ? 880 : 680;
    return Math.max(280, Math.min(cap, safeCw - 380));
  };

  const maxRightWidth = computeMaxRightWidth(containerWidth, Boolean(activeEditorFile));
  const clampedDrawerWidth = Math.max(260, Math.min(drawerWidth, maxRightWidth));
  const effectiveDrawerWidth = dragDrawerWidth ?? clampedDrawerWidth;

  const startDrawerResize = (e: React.PointerEvent<HTMLDivElement>) => {
    e.preventDefault();
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // ignore if capture unsupported
    }
    const drawerEl = rightDrawerRef.current;
    const startX = e.clientX;
    const startWidth = Math.round(drawerEl?.getBoundingClientRect().width || clampedDrawerWidth);
    const hasEditor = Boolean(activeEditorFile);
    let latestWidth = startWidth;
    let rafId = 0;

    resizingDrawerRef.current = true;
    setResizingDrawer(true);
    setDragDrawerWidth(startWidth);
    document.body.classList.add("is-resizing-panel");

    const onMove = (ev: PointerEvent) => {
      const liveContainerWidth = containerRef.current?.clientWidth || containerWidth || 1280;
      const cap = computeMaxRightWidth(liveContainerWidth, hasEditor);
      latestWidth = Math.round(
        Math.max(260, Math.min(cap, startWidth - (ev.clientX - startX))),
      );
      if (rightDrawerRef.current) {
        rightDrawerRef.current.style.width = `${latestWidth}px`;
      }
      if (!rafId) {
        rafId = window.requestAnimationFrame(() => {
          rafId = 0;
          setDragDrawerWidth(latestWidth);
        });
      }
    };

    const cleanup = () => {
      if (rafId) {
        window.cancelAnimationFrame(rafId);
        rafId = 0;
      }
      if (rightDrawerRef.current) {
        rightDrawerRef.current.style.width = `${latestWidth}px`;
      }
      resizingDrawerRef.current = false;
      document.body.classList.remove("is-resizing-panel");
      onDrawerWidthChange(latestWidth);
      setDragDrawerWidth(null);
      setResizingDrawer(false);
      if (containerRef.current) {
        setContainerWidth(containerRef.current.clientWidth);
      }
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", cleanup);
      window.removeEventListener("pointercancel", cleanup);
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", cleanup);
    window.addEventListener("pointercancel", cleanup);
  };

  const [openThinkMap, setOpenThinkMap] = useState<Record<string, boolean>>({});
  const [openTimelineMap, setOpenTimelineMap] = useState<Record<string, boolean>>({});
  const [collapsedGroupMap, setCollapsedGroupMap] = useState<Record<string, boolean>>({});
  const [expandedStepMap, setExpandedStepMap] = useState<Record<string, boolean>>({});
  const [liveThinkingOpen, setLiveThinkingOpen] = useState(true);
  const [liveTimelineOpen, setLiveTimelineOpen] = useState(true);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [focusedNodeId, setFocusedNodeId] = useState<string | null>(null);
  const [previewEvidence, setPreviewEvidence] = useState<{
    path: string;
    dto: EvidencePreviewDto;
  } | null>(null);

  const liveStream = useMemo(() => {
    let thoughtText = "";
    let thoughtElapsedMs = 0;
    let contentText = "";
    const entries: TimelineEntry[] = [];
    let finalReport: { markdown: string; writeupPath?: string | null } | null = null;
    const seenEventIds = new Set<string>();

    for (const ev of taskStreamEvents) {
      const eid = ev.event_id?.trim();
      if (eid) {
        if (seenEventIds.has(eid)) continue;
        seenEventIds.add(eid);
      }
      if (ev.event === "thought_delta") {
        thoughtText += ev.text;
        thoughtElapsedMs = Math.max(thoughtElapsedMs, ev.elapsed_ms);
        const last = entries[entries.length - 1];
        if (last && last.kind === "thought") {
          last.text += ev.text;
          last.elapsed_ms = Math.max(last.elapsed_ms ?? 0, ev.elapsed_ms);
        } else {
          entries.push({
            kind: "thought",
            text: ev.text,
            elapsed_ms: ev.elapsed_ms,
          });
        }
      } else if (ev.event === "content_delta") {
        contentText += ev.text;
      } else if (ev.event === "narration") {
        entries.push({ kind: "narration", text: ev.text });
        contentText = "";
      } else if (ev.event === "step_group_updated") {
        const cat = inferStepCategory(ev.items[0]);
        const nextGroup: TimelineEntry = {
          kind: "step_group",
          group_id: ev.group_id,
          category: cat.category,
          label: ev.label || cat.label,
          items: ev.items,
        };
        const existingIdx = entries.findIndex(
          (e) => e.kind === "step_group" && e.group_id === ev.group_id,
        );
        if (existingIdx >= 0) {
          entries[existingIdx] = nextGroup;
        } else {
          entries.push(nextGroup);
        }
        contentText = "";
      } else if (ev.event === "final_report") {
        finalReport = {
          markdown: ev.markdown,
          writeupPath: ev.writeup_path,
        };
      }
    }
    return {
      thoughtText,
      thoughtElapsedMs,
      contentText,
      entries,
      finalReport,
    };
  }, [taskStreamEvents]);

  const legacyGraphReport = useMemo(() => {
    if (!graph || chatMessages.length > 0 || running) return null;
    const confirmed = nodes.filter(
      (n) => n.verdict_status === "confirmed" && !n.is_stale,
    );
    const lines: string[] = [
      "# Handler Grounded Assessment Report",
      "",
      "## Executive Summary",
      `- Target: ${graph.run.target}`,
      `- Goal: ${graph.run.goal}`,
      `- Confirmed Findings: ${confirmed.length}`,
      "",
      "## Confirmed Findings",
    ];
    if (confirmed.length === 0) {
      lines.push("- No confirmed findings recorded in graph yet.");
    } else {
      for (const c of confirmed) {
        lines.push(`- **${c.title}**: ${c.summary} (${c.evidence_path ?? "N/A"})`);
      }
    }
    return lines.join("\n");
  }, [graph, nodes, chatMessages.length, running]);

  const handleOpenEvidence = async (evPath: string) => {
    try {
      const dto = await readEvidenceFile(evPath, 32768);
      setPreviewEvidence({ path: evPath, dto });
    } catch (e) {
      onStatusToast(`读取证据失败: ${String(e)}`);
    }
  };

  const handleCopyText = async (id: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(id);
      onStatusToast("内容已复制到剪贴板");
      window.setTimeout(() => setCopiedId(null), 1800);
    } catch (e) {
      onStatusToast(`复制失败: ${String(e)}`);
    }
  };

  const handleExportWriteup = async () => {
    if (!workspacePath || !runId) return;
    try {
      const res = await exportRunWriteup(workspacePath, runId);
      await onRefreshFiles();
      onStatusToast(`已导出报告至 ${res.writeup_path}`);
    } catch (e) {
      onStatusToast(`导出 writeup.md 失败: ${String(e)}`);
    }
  };

  const describeCapabilityBadge = (
    item: StepStreamItem,
  ): {
    label: string;
    tone: string;
    subagentKind?: string;
  } | null => {
    const k = (item.kind || "").trim();
    const kl = k.toLowerCase();
    if (kl.startsWith("mcp:")) {
      const rawSrv = k.slice(4) || "mcp";
      const srvLow = rawSrv.toLowerCase();
      // v0.6.6 §4.1: Normalize kali_mcp / kali-mcp display badge into single `kali-mcp`
      const srv =
        srvLow === "kali_mcp" || srvLow === "kali-mcp"
          ? "kali-mcp"
          : srvLow === "cyberchef" || srvLow === "cyberchef_mcp"
            ? "cyberchef-mcp"
            : srvLow === "memory" || srvLow === "memory_mcp"
              ? "memory-mcp"
              : rawSrv;
      const tone =
        srvLow.includes("cyberchef")
          ? "bg-amber-500/15 text-amber-300 border-amber-500/35"
          : srvLow.includes("kali")
            ? "bg-emerald-500/15 text-emerald-300 border-emerald-500/35"
            : srvLow.includes("yakit")
              ? "bg-rose-500/15 text-rose-300 border-rose-500/35"
              : srvLow.includes("osint") || srvLow.includes("playwright")
                ? "bg-sky-500/15 text-sky-300 border-sky-500/35"
                : srvLow.includes("cve") || srvLow.includes("trivy") || srvLow.includes("semgrep")
                  ? "bg-orange-500/15 text-orange-300 border-orange-500/35"
                  : srvLow.includes("memory")
                    ? "bg-cyan-500/15 text-cyan-300 border-cyan-500/35"
                    : srvLow.includes("aig") || srvLow.includes("jadx") || srvLow.includes("ida") || srvLow.includes("rea")
                      ? "bg-fuchsia-500/15 text-fuchsia-300 border-fuchsia-500/35"
                      : "bg-violet-500/15 text-violet-300 border-violet-500/35";
      return { label: `MCP · ${srv}`, tone };
    }
    if (kl.startsWith("skill:")) {
      const rawSkill = k.slice(6);
      const isAuto = rawSkill.includes("(自动激活)") || rawSkill.startsWith("auto:");
      const cleanName = rawSkill.replace(/^auto:/, "");
      return {
        label: isAuto && !cleanName.includes("自动激活") ? `Skill · ${cleanName} (自动激活)` : `Skill · ${cleanName}`,
        tone: "bg-fuchsia-500/15 text-fuchsia-300 border-fuchsia-500/35",
      };
    }
    if (kl.startsWith("docker:")) {
      return {
        label: `容器 · ${k.slice(7)}`,
        tone: "bg-sky-500/15 text-sky-300 border-sky-500/35",
      };
    }
    if (kl.startsWith("subagent:")) {
      const role = k.slice(9) || "specialist";
      return {
        label: `子智能体 · ${role}`,
        tone: "bg-indigo-500/15 text-indigo-300 border-indigo-500/35",
        subagentKind: role,
      };
    }
    if (kl === "subagent" || kl === "swarm_worker" || kl === "swarm") {
      return {
        label: "子智能体",
        tone: "bg-indigo-500/15 text-indigo-300 border-indigo-500/35",
        subagentKind: "specialist",
      };
    }
    if (isShellStep(kl)) return shellStepBadge(item);
    if (kl === "knowledge") {
      return {
        label: "知识库",
        tone: "bg-cyan-500/15 text-cyan-300 border-cyan-500/30",
      };
    }
    if (kl === "memory") {
      return {
        label: "记忆",
        tone: "bg-teal-500/15 text-teal-300 border-teal-500/30",
      };
    }
    if (kl) {
      return {
        label: `工具 · ${k}`,
        tone: "bg-[var(--bg-pill-hover)] text-[var(--text-secondary)] border-[var(--border-subtle)]",
      };
    }
    return null;
  };

  const collectTurnCapabilities = (entries: TimelineEntry[]) => {
    const seen = new Map<string, { label: string; tone: string; subagentKind?: string }>();
    for (const e of entries) {
      if (e.kind !== "step_group") continue;
      for (const it of e.items) {
        const badge = describeCapabilityBadge(it);
        if (badge && !seen.has(badge.label)) {
          seen.set(badge.label, badge);
        }
      }
    }
    return Array.from(seen.values());
  };

  const renderStepRow = (scopeKey: string, item: StepStreamItem) => {
    const rowKey = `${scopeKey}:${item.id}`;
    const isExpanded = Boolean(expandedStepMap[rowKey]);
    const isRunning = item.status === "running";
    const isBlocked = item.status === "blocked" || item.verdict_status === "rejected";
    const isError = item.status === "error" || (item.exit_code !== null && item.exit_code !== undefined && item.exit_code !== 0);
    const isCommand = isShellStep(item.kind) || item.kind === "guard";
    const capBadge = describeCapabilityBadge(item);

    return (
      <div key={item.id} className="space-y-1">
        <button
          type="button"
          onClick={() =>
            setExpandedStepMap((prev) => ({
              ...prev,
              [rowKey]: !prev[rowKey],
            }))
          }
          className={`w-full text-left px-2.5 py-1.5 rounded-lg flex items-center justify-between gap-2 transition ${
            isExpanded
              ? "bg-[var(--bg-card)] border border-sky-400/50"
              : "hover:bg-[var(--bg-card)]/70 border border-transparent"
          }`}
        >
          <span className="flex items-center gap-2 min-w-0 text-[13px]">
            {isRunning && (
              <Loader2 className="w-3.5 h-3.5 text-sky-400 animate-spin shrink-0" />
            )}
            {capBadge?.subagentKind && (
              <SubagentGlyphIcon kind={capBadge.subagentKind} size={16} />
            )}
            {capBadge && (
              <span
                title={capBadge.label}
                className={`px-2 py-0.5 rounded-full border text-[10px] font-mono shrink-0 truncate max-w-[70%] ${capBadge.tone}`}
              >
                {capBadge.label}
              </span>
            )}
            <span
              className={`truncate ${
                isRunning
                  ? "text-[var(--text-primary)]"
                  : isBlocked || isError
                    ? "text-rose-300"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
            >
              {item.title}
            </span>
          </span>
          <span className="flex items-center gap-1.5 shrink-0 text-[11px] font-mono text-[var(--text-muted)]">
            {isBlocked || isError ? (
              <ShieldAlert className="w-3.5 h-3.5 text-rose-400" />
            ) : item.verdict_status === "confirmed" ? (
              <ShieldCheck className="w-3.5 h-3.5 text-emerald-400" />
            ) : isCommand ? (
              <Shield className="w-3.5 h-3.5 text-[var(--text-muted)]" />
            ) : null}
            {isExpanded ? (
              <ChevronDown className="w-3.5 h-3.5 text-[var(--text-muted)]" />
            ) : (
              <ChevronRight className="w-3.5 h-3.5 text-[var(--text-muted)]" />
            )}
          </span>
        </button>

        {isExpanded && (
          <div className="ml-2.5 px-3 py-2.5 rounded-xl bg-[var(--bg-code-block)] border border-[var(--border-subtle)] space-y-2 text-[11px]">
            <div className="flex flex-wrap items-center justify-between gap-2 text-[10px] font-mono text-[var(--text-muted)]">
              <span>{item.detail}</span>
              <span className="flex items-center gap-2">
                {item.elapsed_ms !== null && item.elapsed_ms !== undefined && (
                  <span>{formatDurationMs(item.elapsed_ms)}</span>
                )}
                {item.exit_code !== null && item.exit_code !== undefined && (
                  <span
                    className={`px-1.5 py-0.5 rounded ${
                      item.exit_code === 0
                        ? "bg-emerald-500/15 text-emerald-300"
                        : "bg-rose-500/15 text-rose-300"
                    }`}
                  >
                    exit={item.exit_code}
                  </span>
                )}
              </span>
            </div>
            {item.output_preview && (
              <pre className="p-2.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11px] text-[var(--text-secondary)] whitespace-pre-wrap break-words max-h-48 overflow-y-auto leading-relaxed">
                {item.output_preview}
              </pre>
            )}
            {item.evidence_path && (
              <button
                type="button"
                onClick={() => void handleOpenEvidence(item.evidence_path!)}
                className="inline-flex items-center gap-1 text-[11px] font-mono text-sky-400 hover:underline max-w-full truncate"
                title={item.evidence_path}
              >
                <Terminal className="w-3 h-3 shrink-0" />
                <span className="truncate">
                  {relativizeWorkspacePath(item.evidence_path, workspacePath)}
                </span>
              </button>
            )}
          </div>
        )}
      </div>
    );
  };

  const renderWorkTimeline = (
    scopeKey: string,
    entries: TimelineEntry[],
    elapsedMs: number,
    isRunning: boolean,
    fallbackThinking?: string | null,
  ) => {
    const timelineOpen = isRunning
      ? liveTimelineOpen
      : openTimelineMap[scopeKey] ?? true;
    const categorySummary = summarizeTimelineCategories(entries);
    const mergedThinking =
      fallbackThinking?.trim() ||
      entries
        .filter((e): e is Extract<TimelineEntry, { kind: "thought" }> => e.kind === "thought")
        .map((e) => e.text)
        .join("\n\n")
        .trim();
    const thinkOpen = isRunning
      ? liveThinkingOpen
      : Boolean(openThinkMap[scopeKey]);

    return (
      <div className="space-y-2">
        <button
          type="button"
          onClick={() => {
            if (isRunning) {
              setLiveTimelineOpen((v) => !v);
            } else {
              setOpenTimelineMap((prev) => ({
                ...prev,
                [scopeKey]: !(prev[scopeKey] ?? true),
              }));
            }
          }}
          className="inline-flex items-center gap-1.5 text-xs text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
        >
          {isRunning && <Loader2 className="w-3.5 h-3.5 text-sky-400 animate-spin" />}
          <span className="font-medium">
            {isRunning
              ? `正在执行 (${formatDurationMs(elapsedMs || 200)})`
              : `已执行 ${formatDurationMs(elapsedMs)}`}
          </span>
          {timelineOpen ? (
            <ChevronDown className="w-3.5 h-3.5" />
          ) : (
            <ChevronRight className="w-3.5 h-3.5" />
          )}
        </button>

        {timelineOpen && (
          <div className="pl-3.5 border-l border-[var(--divider-hairline)] space-y-2.5">
            {categorySummary && (
              <div className="text-xs text-[var(--text-muted)]">
                <span>{categorySummary}</span>
              </div>
            )}

            {mergedThinking && (
              <div className="space-y-1.5">
                <button
                  type="button"
                  onClick={() => {
                    if (isRunning) {
                      setLiveThinkingOpen((v) => !v);
                    } else {
                      setOpenThinkMap((prev) => ({
                        ...prev,
                        [scopeKey]: !prev[scopeKey],
                      }));
                    }
                  }}
                  className="inline-flex items-center gap-1.5 text-[13px] text-[var(--text-muted)] hover:text-[var(--text-secondary)] transition"
                >
                  {isRunning ? <ShimmerText text="思考过程" /> : <span>思考过程</span>}
                  {elapsedMs > 0 && (
                    <span className="font-mono text-[11.5px] opacity-80">
                      ({formatDurationMs(elapsedMs)})
                    </span>
                  )}
                  {thinkOpen ? (
                    <ChevronDown className="w-3.5 h-3.5" />
                  ) : (
                    <ChevronRight className="w-3.5 h-3.5" />
                  )}
                </button>
                {thinkOpen && (
                  <div className="pl-4 border-l border-white/[0.12] text-[13px] text-[var(--text-muted)] whitespace-pre-wrap leading-[1.68] max-h-72 overflow-y-auto">
                    {mergedThinking}
                  </div>
                )}
              </div>
            )}

            {(() => {
              const turnCaps = collectTurnCapabilities(entries);
              if (turnCaps.length === 0) return null;
              return (
                <div className="flex flex-wrap items-center gap-1.5 pb-1">
                  {turnCaps.map((c) => (
                    <span
                      key={c.label}
                      className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full border text-[10px] font-mono ${c.tone}`}
                    >
                      {c.subagentKind && (
                        <SubagentGlyphIcon kind={c.subagentKind} size={13} />
                      )}
                      <span>{c.label}</span>
                    </span>
                  ))}
                </div>
              );
            })()}

            {entries.map((entry, idx) => {
              if (entry.kind === "thought") {
                return null;
              }
              if (entry.kind === "narration") {
                return (
                  <p
                    key={`nar_${idx}`}
                    className="text-[13px] text-[var(--text-primary)]/90 leading-relaxed break-words"
                  >
                    {renderInlineFormatted(entry.text)}
                  </p>
                );
              }
              const grpKey = `${scopeKey}:${entry.group_id}`;
              const grpCollapsed = Boolean(collapsedGroupMap[grpKey]);
              return (
                <div key={entry.group_id} className="space-y-1">
                  <button
                    type="button"
                    onClick={() =>
                      setCollapsedGroupMap((prev) => ({
                        ...prev,
                        [grpKey]: !prev[grpKey],
                      }))
                    }
                    className="inline-flex items-center gap-1 text-xs text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                  >
                    <span>{entry.label}</span>
                    {grpCollapsed ? (
                      <ChevronRight className="w-3.5 h-3.5" />
                    ) : (
                      <ChevronDown className="w-3.5 h-3.5" />
                    )}
                  </button>
                  {!grpCollapsed && (
                    <div className="pl-2.5 space-y-1">
                      {entry.items.map((item) => renderStepRow(scopeKey, item))}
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

  return (
    <div ref={containerRef} className="h-full flex min-h-0 overflow-hidden bg-[var(--bg-canvas)]">
      {/* Left/Center Column: Seamless Editorial Chat Canvas + Optional Bottom Terminal */}
      <div className="flex-1 flex flex-col min-w-[330px] max-w-full min-h-0 overflow-hidden border-l border-[var(--border-subtle)]">
      {/* Independent Center Panel */}
      <div
        className={`flex-1 flex flex-col min-w-0 max-w-full min-h-0 bg-[var(--bg-canvas)] overflow-hidden transition-[margin,border-radius] duration-200 ${
          resizingDrawer ? "pointer-events-none select-none" : ""
        }`}
      >
        {/* Seamless Center-Only Header + Task Tabs (Theme-adaptive fade-out titles & spring active pill) */}
        <div
          className={`${
            activeEditorFile ? "px-3.5" : "px-4"
          } h-11 shrink-0 bg-[var(--bg-canvas)] flex items-center gap-2 min-w-0`}
        >
          {/* Active Task Title Trigger + Metadata Popover */}
          <div ref={taskMetaWrapRef} className="relative shrink-0">
            {(() => {
              const titleText = graph?.run.title || graph?.run.goal || "新交互式对话";
              const titleVisualLen = Array.from(titleText).reduce(
                (acc, ch) => acc + (ch.charCodeAt(0) > 127 ? 1 : 0.56),
                0,
              );
              return (
                <button
                  type="button"
                  onClick={() => setTaskMetaOpen((v) => !v)}
                  className="inline-flex items-center gap-1.5 px-2 py-1 rounded-full hover:bg-[var(--bg-pill-hover)] transition-colors max-w-[196px]"
                  title={titleText}
                >
                  <span
                    className={`block text-[13px] font-semibold text-[var(--text-primary)] whitespace-nowrap overflow-hidden ${
                      titleVisualLen > 10 ? "fade-text-right" : ""
                    }`}
                  >
                    {titleText}
                  </span>
                  <ChevronDown
                    className={`w-3.5 h-3.5 text-[var(--text-muted)] shrink-0 transition-transform duration-200 ${
                      taskMetaOpen ? "rotate-180" : ""
                    }`}
                  />
                </button>
              );
            })()}

            {taskMetaOpen && (
              <div className="animate-popover-in absolute left-0 top-full mt-1.5 z-40 w-80 rounded-2xl bg-[var(--bg-popover)] ring-1 ring-[var(--ring-card)] shadow-2xl p-3 space-y-2.5">
                <div className="space-y-1">
                  <div className="text-[11px] font-medium text-[var(--text-muted)]">
                    当前任务
                  </div>
                  <div className="text-xs font-semibold text-[var(--text-primary)] break-words leading-snug">
                    {graph?.run.title || graph?.run.goal || "新交互式对话"}
                  </div>
                </div>
                {workspacePath && (
                  <button
                    type="button"
                    onClick={() => {
                      setTaskMetaOpen(false);
                      onOpenFolder?.(workspacePath);
                    }}
                    className="w-full flex items-center gap-1.5 px-2.5 py-1.5 rounded-xl bg-[var(--bg-pill-hover)] hover:bg-[var(--bg-pill-selected)] text-[11px] font-mono text-[var(--text-secondary)] hover:text-sky-500 transition-colors text-left"
                    title="点击在系统资源管理器中打开本对话目录"
                  >
                    <FolderOpen className="w-3.5 h-3.5 text-amber-500 shrink-0" />
                    <span className="truncate">{workspacePath}</span>
                  </button>
                )}
                {graph?.run.model_profile && (
                  <div className="flex items-center justify-between text-[11px] text-[var(--text-muted)] font-mono px-1">
                    <span>执行模型</span>
                    <span className="text-[var(--text-secondary)] truncate max-w-[190px]">
                      {graph.run.model_profile}
                    </span>
                  </div>
                )}
              </div>
            )}
          </div>

          {/* Center-Only Open Task Tabs (ClawsGO Figure 4 fade-out text + right scroll fade + spring active pill) */}
          {openTabs.length > 0 && (
            <>
              <span className="h-3.5 w-px bg-[var(--divider-hairline)] shrink-0" />
              <div className="flex-1 min-w-0 flex items-center gap-1 overflow-x-auto no-scrollbar fade-scroll-right pr-4">
                {openTabs.map((tab) => {
                  const active = tab.id === activeTabId;
                  const isLive = Boolean(runningRunIds?.has(tab.runId));
                  const visualLen = Array.from(tab.label).reduce(
                    (acc, ch) => acc + (ch.charCodeAt(0) > 127 ? 1 : 0.56),
                    0,
                  );
                  return (
                    <div
                      key={tab.id}
                      onClick={() => onSelectTab?.(tab)}
                      className={`group relative flex items-center gap-1.5 px-3 py-1.5 rounded-full text-xs cursor-pointer transition-colors duration-150 max-w-[168px] shrink-0 ${
                        active
                          ? "text-[var(--text-primary)] font-medium"
                          : "text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
                      }`}
                      title={tab.label}
                    >
                      {active && (
                        <motion.span
                          layoutId="center-task-tab-pill"
                          transition={{
                            type: "spring",
                            stiffness: 440,
                            damping: 34,
                          }}
                          className="absolute inset-0 rounded-full bg-[var(--bg-pill-active)] ring-1 ring-[var(--border-subtle)] shadow-sm -z-0"
                        />
                      )}
                      <span
                        className={`relative z-10 w-3 h-3 rounded-full border shrink-0 flex items-center justify-center ${
                          isLive
                            ? "border-amber-400/80 border-dashed animate-spin"
                            : active
                              ? "border-[var(--tab-ring-active)] border-dashed"
                              : "border-[var(--tab-ring-idle)] border-dashed"
                        }`}
                      />
                      <span
                        className={`relative z-10 block min-w-0 flex-1 whitespace-nowrap overflow-hidden ${
                          visualLen > 8.5 ? "fade-text-right" : ""
                        }`}
                      >
                        {tab.label}
                      </span>
                      <button
                        type="button"
                        onClick={(e) => {
                          e.stopPropagation();
                          onCloseTab?.(tab.id);
                        }}
                        className="relative z-10 p-0.5 rounded-full hover:bg-[var(--bg-pill-selected)] text-[var(--text-muted)] hover:text-[var(--text-primary)] opacity-0 group-hover:opacity-100 transition-opacity shrink-0"
                        title="关闭标签页"
                      >
                        <X className="w-2.5 h-2.5" />
                      </button>
                    </div>
                  );
                })}
              </div>
            </>
          )}
          {openTabs.length === 0 && <div className="flex-1" />}

          {runId && workspacePath && (
            <button
              type="button"
              onClick={async () => {
                try {
                  const prop = await skilloptDistillFromRun({
                    workspacePath,
                    runId,
                  });
                  onStatusToast(
                    `已将当前对话关键步骤提炼为 SkillOpt 草案 /${prop.skill_name}，请前往武器库 → SkillOpt 审阅保存`,
                  );
                } catch (e) {
                  onStatusToast(`提炼 Skill 失败: ${String(e)}`);
                }
              }}
              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-pill-hover)] border border-[var(--border-subtle)] text-[11px] text-amber-300 transition shrink-0"
              title="将当前对话过程中的关键步骤与已验证检查点提炼为可复用 Skill"
            >
              <Sparkles className="w-3 h-3" />
              <span>提炼 Skill</span>
            </button>
          )}
          {showTaskGraph && (
            <button
              type="button"
              onClick={() => onOpenDrawerTab("graph")}
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-[var(--bg-pill-hover)] hover:bg-[var(--bg-pill-selected)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition-colors shrink-0"
            >
              <GitBranch className="w-3 h-3 text-emerald-500" />
              <span>动机流程图 ({nodes.length})</span>
            </button>
          )}
        </div>

        {/* Conversational Thread + Live Streaming */}
        <div
          key={runId || "new-conv"}
          ref={streamScrollRef}
          className={`animate-view-enter flex-1 overflow-y-auto overflow-x-hidden ${
            activeEditorFile ? "px-4" : "px-7"
          } py-6 space-y-6 min-w-0`}
        >
          <div className="max-w-[740px] mx-auto space-y-6 min-w-0 max-w-full break-words">
            {chatMessages.map((msg) => {
              if (msg.role === "user") {
                const isMidRunInjection = msg.model_used === "user_injection";
                let msgAttachments: { path: string; name: string; file_type?: string; pages?: number | null }[] = [];
                if (msg.attachments_json) {
                  try {
                    const parsed = JSON.parse(msg.attachments_json);
                    if (Array.isArray(parsed)) msgAttachments = parsed;
                  } catch {
                    // ignore
                  }
                }
                const imgAttachments = msgAttachments.filter((att) => isImageAttachment(att));
                const fileAttachments = msgAttachments.filter((att) => !isImageAttachment(att));
                return (
                  <div key={msg.id} className="ml-auto max-w-[82%] flex flex-col items-end gap-2">
                    {/* Image attachment thumbnails displayed ABOVE user bubble (reference Figure 8) */}
                    {imgAttachments.length > 0 && (
                      <div className="flex flex-wrap justify-end gap-2">
                        {imgAttachments.map((att) => {
                          const src = imagePreviewMap[att.path];
                          return (
                            <button
                              key={att.path}
                              type="button"
                              onClick={() => {
                                if (src) {
                                  setLightboxImage({ src, name: att.name });
                                } else {
                                  handleOpenWorkspaceFile(att.path);
                                }
                              }}
                              className="group relative w-24 h-24 rounded-2xl overflow-hidden bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-sky-400/70 transition shrink-0"
                              title={`点击查看大图: ${att.name}`}
                            >
                              {src ? (
                                <img
                                  src={src}
                                  alt={att.name}
                                  className="w-full h-full object-cover group-hover:scale-105 transition-transform"
                                />
                              ) : (
                                <div className="w-full h-full flex flex-col items-center justify-center p-2 text-[10px] font-mono text-[var(--text-muted)]">
                                  <span className="truncate max-w-full">{att.name}</span>
                                </div>
                              )}
                            </button>
                          );
                        })}
                      </div>
                    )}

                    <div
                      className={`w-fit max-w-full rounded-[18px] px-4 py-2.5 text-[14.5px] leading-[1.6] whitespace-pre-wrap break-words ${
                        isMidRunInjection
                          ? "bg-sky-500/12 border border-sky-400/25 text-[var(--text-primary)]"
                          : "bg-[var(--bg-bubble)] text-[var(--text-primary)]"
                      }`}
                    >
                      {isMidRunInjection && (
                        <div className="text-[10px] font-mono text-sky-300/90 mb-1">
                          ↳ 任务中实时补充指令
                        </div>
                      )}
                      {/* Non-image attachments rendered as crisp blue clickable file links (reference Figure 9) */}
                      {fileAttachments.length > 0 && (
                        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 mb-1.5">
                          {fileAttachments.map((att) => {
                            const isMd = att.name.toLowerCase().endsWith(".md");
                            return (
                              <button
                                key={att.path}
                                type="button"
                                onClick={() => handleOpenWorkspaceFile(att.path)}
                                className="inline-flex items-center gap-1 text-[13px] font-medium text-sky-400 hover:text-sky-300 hover:underline bg-transparent border-0 p-0 cursor-pointer transition"
                                title={`点击查看文件: ${att.path}`}
                              >
                                {isMd ? (
                                  <span className="text-[10px] font-mono font-bold text-sky-400/90">M↓</span>
                                ) : (
                                  <FileText className="w-3.5 h-3.5 text-sky-400/90 shrink-0" />
                                )}
                                <span>{att.name}</span>
                                {att.pages ? (
                                  <span className="text-[10px] text-sky-300/70">({att.pages}p)</span>
                                ) : null}
                              </button>
                            );
                          })}
                        </div>
                      )}
                      {msg.content}
                    </div>
                  </div>
                );
              }

              const cachedMsg = messageRenderCache.get(msg.id);
              const parsed = cachedMsg?.parsed ?? parseMessageTimeline(msg);
              const thinkOpen = Boolean(openThinkMap[msg.id]);

              return (
                <div key={msg.id} className="space-y-3">
                  {parsed.entries.length > 0 && parsed.hasToolSteps ? (
                    renderWorkTimeline(
                      msg.id,
                      parsed.entries,
                      parsed.elapsedMs,
                      false,
                      msg.thinking,
                    )
                  ) : (
                    msg.thinking && (
                      <div className="space-y-1.5">
                        <button
                          type="button"
                          onClick={() =>
                            setOpenThinkMap((prev) => ({
                              ...prev,
                              [msg.id]: !prev[msg.id],
                            }))
                          }
                          className="inline-flex items-center gap-1.5 text-[13px] text-[var(--text-muted)] hover:text-[var(--text-secondary)] transition"
                        >
                          <span>思考过程</span>
                          {msg.elapsed_ms ? (
                            <span className="font-mono text-[11.5px] opacity-80">
                              ({formatDurationMs(msg.elapsed_ms)})
                            </span>
                          ) : null}
                          {thinkOpen ? (
                            <ChevronDown className="w-3.5 h-3.5" />
                          ) : (
                            <ChevronRight className="w-3.5 h-3.5" />
                          )}
                        </button>
                        {thinkOpen && (
                          <div className="pl-4 border-l border-white/[0.12] text-[13px] text-[var(--text-muted)] whitespace-pre-wrap leading-[1.68]">
                            {msg.thinking}
                          </div>
                        )}
                      </div>
                    )
                  )}

                  <div className="px-1 space-y-2.5 min-w-0 max-w-full break-words">
                    {cachedMsg?.renderedMd ?? renderMarkdownBlocks(msg.content)}
                    <div className="flex flex-wrap items-center justify-between gap-2 pt-1.5 text-[11.5px] text-[var(--text-muted)]">
                      <div className="flex items-center gap-1">
                        <button
                          type="button"
                          onClick={() => void handleCopyText(msg.id, msg.content)}
                          className="inline-flex items-center gap-1 px-2 py-1 rounded-lg hover:bg-white/[0.06] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                          title="复制回复"
                        >
                          {copiedId === msg.id ? (
                            <Check className="w-3.5 h-3.5 text-emerald-400" />
                          ) : (
                            <Copy className="w-3.5 h-3.5" />
                          )}
                          <span>{copiedId === msg.id ? "已复制" : "复制"}</span>
                        </button>
                        {runId && workspacePath && (
                          <button
                            type="button"
                            onClick={() => void handleExportWriteup()}
                            className="inline-flex items-center gap-1 px-2 py-1 rounded-lg hover:bg-white/[0.06] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                            title="导出 Markdown 报告"
                          >
                            <FileDown className="w-3.5 h-3.5" />
                            <span>导出报告</span>
                          </button>
                        )}
                      </div>
                      <span className="font-mono text-[11px] text-[var(--text-muted)]">
                        {msg.model_used || "Handler"}
                        {msg.elapsed_ms ? ` · ${formatDurationMs(msg.elapsed_ms)}` : ""}
                      </span>
                    </div>
                  </div>
                </div>
              );
            })}

            {/* Live Streaming Assistant Turn */}
            {(running || liveStream.entries.length > 0 || Boolean(liveStream.contentText)) && (
              <div className="space-y-3 border-t border-[var(--border-subtle)] pt-4">
                {liveStream.entries.length > 0 ? (
                  renderWorkTimeline(
                    "live",
                    liveStream.entries,
                    liveStream.thoughtElapsedMs || 200,
                    true,
                    liveStream.thoughtText,
                  )
                ) : (
                  <div className="flex items-center gap-2 text-xs text-sky-300 font-medium px-1">
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    <ShimmerText text="Handler 正在实时思考与推理..." />
                  </div>
                )}

                {liveStream.contentText && (
                  <div className="px-1">
                    {renderMarkdownBlocks(liveStream.contentText)}
                    <span className="inline-block w-2 h-4 bg-sky-400 animate-pulse ml-1 align-middle rounded-xs" />
                  </div>
                )}
              </div>
            )}

            {/* Legacy Graph-only Run Fallback */}
            {legacyGraphReport && (
              <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] p-4 space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-2 pb-2 border-b border-[var(--border-subtle)]">
                  <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-[var(--text-primary)]">
                    <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400" />
                    <span>{showTaskGraph ? "历史图谱取证记录" : "历史会话记录"}</span>
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleExportWriteup()}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                  >
                    <FileDown className="w-3 h-3" />
                    <span>导出 writeup.md</span>
                  </button>
                </div>
                {renderMarkdownBlocks(legacyGraphReport)}
              </div>
            )}

            {chatMessages.length === 0 && !running && !graph && (
              <div className="py-16 text-center text-sm text-[var(--text-muted)]">
                在下方输入问题、指令或工具目标即可开始对话，默认将在 Kali 工作目录中为本次对话创建独立子文件夹。
              </div>
            )}
          </div>
          {!isSticky && (
            <div className="sticky bottom-3 flex justify-end pr-1 pointer-events-none">
              <button
                type="button"
                onClick={scrollToBottom}
                className="pointer-events-auto px-3 py-1 rounded-full bg-[var(--bg-popover)]/95 backdrop-blur-sm border border-[var(--border-strong)] shadow-xl text-[11px] text-sky-300 hover:text-[var(--text-primary)] transition"
              >
                ↓ 回到底部
              </button>
            </div>
          )}
        </div>

        {/* v0.9.0 Restrained Scoped Approval Modal for PreToolUse permissions */}
        {pendingPermissions.length > 0 && (() => {
          const activePerm = pendingPermissions[0];
          const wsSlug = workspacePath.replace(/\\/g, "/").replace(/\/+$/, "").split("/").pop() || "workspace";
          const lowerTool = activePerm.tool_name.toLowerCase();
          const actionKind =
            lowerTool.includes("delete") || lowerTool.includes("rm")
              ? "destructive"
              : lowerTool.includes("http") || lowerTool.includes("curl") || lowerTool.includes("web")
                ? "network_egress"
                : lowerTool.includes("write") || lowerTool.includes("edit")
                  ? "write"
                  : lowerTool.includes("read") || lowerTool.includes("list")
                    ? "read"
                    : "exec_local";
          return (
            <ScopedApprovalModal
              approval={{
                approval_id: activePerm.request_id,
                kind: actionKind === "write" ? "file_change" : "command_execution",
                tool_call_id: activePerm.request_id,
                tool_name: activePerm.tool_name,
                action: actionKind,
                resource: activePerm.preview || activePerm.reason,
                args_digest: activePerm.request_id,
                workspace_id: wsSlug,
                topic_id: runId ?? null,
                agent_id: "handler-main",
                policy_revision: 1,
                isolation_level: selectedHostEnv.includes("docker") ? "container_managed" : "unisolated",
                non_escalatable: /redline|oob|destructive|外联/i.test(activePerm.reason || ""),
                expires_at: new Date(Date.now() + 300_000).toISOString(),
              }}
              onDecide={(decision) => {
                const mapped: PermissionDecisionKind =
                  decision === "allow_in_scope" ? "allow_session" : decision;
                void handlePermissionDecision(activePerm.request_id, mapped);
              }}
            />
          );
        })()}

        {/* Anchored Bottom Composer (Quiet long-conversation hint matching frame_012.png) */}
        <div
          className={`${
            activeEditorFile ? "px-3.5 pb-3" : "px-7 pb-4"
          } pt-2 bg-gradient-to-t from-[var(--bg-canvas)] via-[var(--bg-canvas)] to-transparent`}
        >
          <div className="max-w-[740px] mx-auto space-y-2">
            {contextUsage && contextUsage.usage_ratio >= 0.65 && (
              <div className="flex items-center justify-between gap-3 px-1 text-[12px] text-[var(--text-muted)]">
                <span>
                  当前会话较长（{Math.round(contextUsage.used_tokens / 1000)}K tokens），后续步骤将重读上下文。
                </span>
                <button
                  type="button"
                  disabled={compactingContext}
                  onClick={() => void onCompactContext()}
                  className="text-[var(--text-secondary)] hover:text-[var(--text-primary)] underline underline-offset-4 shrink-0 disabled:opacity-50 transition"
                >
                  {compactingContext ? "压缩中..." : "压缩上下文"}
                </button>
              </div>
            )}
            {composerElement}
          </div>
        </div>
      </div>
      {bottomTerminalElement}
      </div>

      {/* ClawsGO-style Middle Floating File Editor Card (between Chat and Right Drawer, matching ProjectOverview) */}
      <AnimatePresence initial={false}>
        {activeEditorFile && workspacePath && (
          <WorkspaceFileEditorPane
            workspacePath={workspacePath}
            relPath={activeEditorFile}
            tabs={openEditorFiles}
            onSelectTab={setActiveEditorFile}
            onCloseTab={closeFileTab}
            variant="card"
            className="my-2.5 mx-2 h-[calc(100%-20px)]"
            onClose={closeAllFileTabs}
            onSaved={() => void onRefreshFiles()}
            onStatusToast={onStatusToast}
          />
        )}
      </AnimatePresence>

      {/* Resizable Splitter Handle for Right Drawer */}
      {drawerOpen && (
        <div
          role="separator"
          aria-orientation="vertical"
          title="拖拽调整右侧栏宽度（双击恢复默认）"
          onPointerDown={startDrawerResize}
          onDoubleClick={onResetDrawerWidth}
          className="w-2 -mx-1 shrink-0 cursor-col-resize relative z-30 group flex items-center justify-center select-none touch-none"
        >
          <div
            className={`w-[2px] h-[calc(100%-24px)] rounded-full transition-colors ${
              resizingDrawer
                ? "bg-[var(--border-strong)]"
                : "bg-transparent group-hover:bg-[var(--border-strong)]"
            }`}
          />
        </div>
      )}

      {/* Collapsible 4-Tab Right Drawer */}
      <RightDrawer
        open={drawerOpen}
        width={effectiveDrawerWidth}
        isResizing={resizingDrawer}
        overlayBlocked={overlayBlocked || Boolean(lightboxImage)}
        onOpenBrowserSettings={onOpenBrowserSettings}
        drawerRef={rightDrawerRef}
        activeTab={drawerTab}
        onSelectTab={onSelectDrawerTab}
        workspacePath={workspacePath}
        runId={runId}
        selectedHostEnv={selectedHostEnv}
        workspaceFiles={workspaceFiles}
        activeFilePath={activeEditorFile}
        onOpenWorkspaceFile={handleOpenWorkspaceFile}
        graph={graph}
        taskStreamEvents={taskStreamEvents}
        logs={logs}
        terminalOutput={terminalOutput}
        contextUsage={contextUsage}
        compactingContext={compactingContext}
        onCompactContext={onCompactContext}
        externalAgents={externalAgents}
        subagents={subagents}
        onRefreshSubagents={onRefreshSubagents}
        backgroundTasks={backgroundTasks}
        onRefreshBackgroundTasks={onRefreshBackgroundTasks}
        onOpenBackgroundTask={onOpenBackgroundTask}
        onCancelBackgroundTask={onCancelBackgroundTask}
        sessionCapabilities={sessionCapabilities}
        executionSteps={executionSteps}
        focusedNodeId={focusedNodeId}
        onFocusGraphNode={showTaskGraph ? handleFocusGraphNode : undefined}
        teamStatus={teamStatus}
        operatorName={operatorName}
        onRefreshGraph={onRefreshGraph}
        onRefreshFiles={onRefreshFiles}
        pendingSideChatQuestion={pendingSideChatQuestion}
        onConsumePendingSideChatQuestion={onConsumePendingSideChatQuestion}
        providers={providers}
        routingGroups={routingGroups}
        activeModelLabel={activeModelLabel}
        activePromptProfile={activePromptProfile}
        onStatusToast={onStatusToast}
      />

      {/* Inline Evidence Artifact Preview Modal */}
      {previewEvidence && (
        <div className="fixed inset-0 z-50 bg-black/65 flex items-center justify-center p-4">
          <div className="w-full max-w-2xl rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden flex flex-col max-h-[82vh]">
            <div className="px-4 py-3 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2">
              <span className="inline-flex items-center gap-2 text-xs font-mono text-[var(--text-primary)] truncate">
                <FileText className="w-3.5 h-3.5 text-sky-400 shrink-0" />
                <span className="truncate">{previewEvidence.path}</span>
              </span>
              <button
                type="button"
                onClick={() => setPreviewEvidence(null)}
                className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <pre className="p-4 overflow-y-auto text-[11px] font-mono text-[var(--text-secondary)] whitespace-pre-wrap">
              {previewEvidence.dto.exists
                ? previewEvidence.dto.content
                : "(Artifact file not found on disk)"}
            </pre>
          </div>
        </div>
      )}

      {/* Fullscreen Image Attachment Lightbox */}
      {lightboxImage && (
        <div
          className="fixed inset-0 z-50 bg-black/80 backdrop-blur-sm flex items-center justify-center p-6"
          onClick={() => setLightboxImage(null)}
        >
          <div
            className="relative max-w-[88vw] max-h-[88vh] flex flex-col items-center gap-2"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="w-full flex items-center justify-between gap-4 px-1">
              <span className="text-xs font-mono text-zinc-200 truncate">
                {lightboxImage.name}
              </span>
              <button
                type="button"
                onClick={() => setLightboxImage(null)}
                className="p-1.5 rounded-full bg-zinc-800/90 hover:bg-zinc-700 text-zinc-200 transition"
                title="关闭预览"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <img
              src={lightboxImage.src}
              alt={lightboxImage.name}
              className="max-w-[86vw] max-h-[80vh] rounded-2xl border border-white/15 shadow-2xl object-contain"
            />
          </div>
        </div>
      )}
    </div>
  );
};
