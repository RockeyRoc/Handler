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
  Loader2,
  Pencil,
  RotateCcw,
  X,
} from "lucide-react";
import {
  answerPermission,
  exportRunWriteup,
  readAttachmentDataUrl,
  readEvidenceFile,
  subscribePermissionRequested,
} from "../api/bridge";
import { useStickToBottomSpring } from "../hooks/useStickToBottomSpring";
import { ProgressiveToolTimeline, stripInternalDebugTags } from "./ProgressiveToolTimeline";
import { ScopedApprovalModal } from "./ScopedApprovalModal";
import { ShimmerText } from "./ShimmerText";
import type { TimelineToolStepV090 } from "../types/protocolV090";
import type {
  ActivityLogEntry,
  ChatAttachmentItem,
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
  onRetryUserMessage?: (
    content: string,
    attachments?: ChatAttachmentItem[],
    messageId?: string,
  ) => Promise<void> | void;
  onEditUserMessage?: (
    content: string,
    attachments?: ChatAttachmentItem[],
    messageId?: string,
  ) => Promise<void> | void;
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
  onRetryUserMessage,
  onEditUserMessage,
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
  const [liveThinkingOpen, setLiveThinkingOpen] = useState(true);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [editingUserMsgId, setEditingUserMsgId] = useState<string | null>(null);
  const [editingUserDraft, setEditingUserDraft] = useState<string>("");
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
        if (contentText.trim()) {
          entries.push({ kind: "text", content: contentText.trim() });
          contentText = "";
        }
        entries.push({ kind: "narration", text: ev.text });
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
          // Claude Desktop Fig 8: preserve streamed methodology prose BEFORE tool group arrives!
          if (contentText.trim()) {
            entries.push({ kind: "text", content: contentText.trim() });
            contentText = "";
          }
          entries.push(nextGroup);
        }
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

  const renderWorkTimeline = (
    scopeKey: string,
    entries: TimelineEntry[],
    elapsedMs: number,
    isRunning: boolean,
    fallbackThinking?: string | null,
    finalAnswerText?: string | null,
  ) => {
    const mergedThinking = stripInternalDebugTags(
      fallbackThinking?.trim() ||
        entries
          .filter((e): e is Extract<TimelineEntry, { kind: "thought" }> => e.kind === "thought")
          .map((e) => e.text)
          .join("\n\n")
          .trim(),
    );
    const thinkOpen = isRunning
      ? liveThinkingOpen
      : Boolean(openThinkMap[scopeKey]);

    const firstThinkTitle = mergedThinking
      ? mergedThinking.split(/\r?\n/)[0].replace(/^[#*\-\s]+/, "").trim().slice(0, 72)
      : "";

    // Fig 8 (Claude Desktop): preserve TRUE temporal interleaving of
    // [thinking] -> [methodology prose] -> [collapsed tool group] -> [next methodology prose] -> [next tool group]
    const normFinal = (finalAnswerText || "").trim();
    type InterleavedSegment =
      | { kind: "prose"; text: string }
      | { kind: "steps"; key: string; steps: TimelineToolStepV090[] };
    const segments: InterleavedSegment[] = [];

    for (let idx = 0; idx < entries.length; idx += 1) {
      const entry = entries[idx];
      if (entry.kind === "thought") continue;
      if (entry.kind === "narration" || entry.kind === "text") {
        const raw = entry.kind === "narration" ? entry.text : entry.content;
        const clean = stripInternalDebugTags(raw).trim();
        if (!clean) continue;
        if (normFinal && clean === normFinal && idx === entries.length - 1) continue;
        segments.push({ kind: "prose", text: clean });
      } else if (entry.kind === "step_group") {
        if (entry.label.includes("SkillRouter")) continue;
        const mapped: TimelineToolStepV090[] = entry.items.map((item) => ({
          tool_call_id: item.id,
          attempt_id: "1",
          tool_name: item.kind || "run_shell",
          read_only: /^(read|glob|grep|list|find_skill|load_skill|kb_|memory_|subagent:list)/i.test(
            item.kind || "",
          ),
          label: stripInternalDebugTags(item.title || item.detail || item.kind),
          status:
            item.status === "failed" || item.status === "error"
              ? "failed"
              : item.status === "denied"
                ? "denied"
                : item.status === "running"
                  ? "async_started"
                  : "succeeded",
          request_preview: item.detail || item.title || "",
          response_preview: item.output_preview || "",
          exit_code: item.exit_code ?? undefined,
          elapsed_ms: item.elapsed_ms ?? undefined,
          artifact_name: item.evidence_path ?? undefined,
        }));
        if (mapped.length === 0) continue;
        const prevSeg = segments[segments.length - 1];
        if (prevSeg && prevSeg.kind === "steps") {
          prevSeg.steps.push(...mapped);
        } else {
          segments.push({ kind: "steps", key: `${scopeKey}_grp_${idx}`, steps: mapped });
        }
      }
    }

    return (
      <div className="space-y-2.5">
        {/* Quiet single-line collapsible thinking header (Claude Fig 8) */}
        {mergedThinking && (
          <div className="space-y-1">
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
              className="inline-flex items-center gap-1.5 text-[12.5px] text-[var(--text-muted)] hover:text-[var(--text-secondary)] transition max-w-full"
            >
              {isRunning ? (
                <ShimmerText text={firstThinkTitle || "正在思考..."} />
              ) : (
                <span className="truncate max-w-[460px]">
                  {firstThinkTitle || "思考过程"}
                </span>
              )}
              {elapsedMs > 0 && (
                <span className="font-mono text-[11px] opacity-70 shrink-0">
                  {formatDurationMs(elapsedMs)}
                </span>
              )}
              {thinkOpen ? (
                <ChevronDown className="w-3 h-3 shrink-0" />
              ) : (
                <ChevronRight className="w-3 h-3 shrink-0" />
              )}
            </button>
            {thinkOpen && (
              <div className="pl-3.5 border-l border-white/[0.08] text-[12.5px] text-[var(--text-muted)] whitespace-pre-wrap leading-[1.65] max-h-64 overflow-y-auto">
                {mergedThinking}
              </div>
            )}
          </div>
        )}

        {/* Claude-style interleaved methodology prose & compact collapsible tool groups */}
        {segments.map((seg, sIdx) =>
          seg.kind === "prose" ? (
            <div
              key={`${scopeKey}_prose_${sIdx}`}
              className="text-[13.5px] text-[var(--text-primary)]/95 leading-[1.7] break-words space-y-1.5"
            >
              {renderMarkdownBlocks(seg.text)}
            </div>
          ) : (
            <ProgressiveToolTimeline
              key={seg.key}
              steps={seg.steps}
              workspaceRoot={workspacePath}
              onOpenArtifact={(p) => {
                void handleOpenEvidence(p);
              }}
              onSelectSubagent={() => {
                onOpenDrawerTab?.("overview");
              }}
            />
          ),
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
            {chatMessages.map((msg, msgIdx) => {
              if (msg.role === "user") {
                const isMidRunInjection = msg.model_used === "user_injection";
                let msgAttachments: ChatAttachmentItem[] = [];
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
                const isEditingThis = editingUserMsgId === msg.id;
                const formattedShortTime = (() => {
                  if (!msg.created_at) return "";
                  const d = new Date(msg.created_at);
                  if (Number.isNaN(d.getTime())) return "";
                  return d.toLocaleDateString("zh-CN", { month: "short", day: "numeric" });
                })();
                return (
                  <div
                    key={msg.id}
                    className={`group/user ml-auto ${isEditingThis ? "w-full max-w-[92%]" : "max-w-[82%]"} flex flex-col items-end gap-1.5`}
                  >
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

                    {isEditingThis ? (
                      <div className="w-full rounded-2xl bg-[var(--bg-card)] border border-[var(--border-strong)] p-3 space-y-2.5 shadow-lg">
                        <textarea
                          autoFocus
                          rows={Math.min(8, Math.max(2, editingUserDraft.split("\n").length))}
                          value={editingUserDraft}
                          onChange={(e) => setEditingUserDraft(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Escape") {
                              setEditingUserMsgId(null);
                            } else if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                              e.preventDefault();
                              const nextText = editingUserDraft.trim();
                              if (nextText) {
                                setEditingUserMsgId(null);
                                void onEditUserMessage?.(nextText, msgAttachments, msg.id);
                              }
                            }
                          }}
                          className="w-full resize-y bg-transparent text-[14px] leading-[1.6] text-[var(--text-primary)] outline-none"
                        />
                        <div className="flex items-center justify-end gap-2">
                          <button
                            type="button"
                            onClick={() => setEditingUserMsgId(null)}
                            className="px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                          >
                            取消
                          </button>
                          <button
                            type="button"
                            disabled={!editingUserDraft.trim() || running}
                            onClick={() => {
                              const nextText = editingUserDraft.trim();
                              if (!nextText) return;
                              setEditingUserMsgId(null);
                              void onEditUserMessage?.(nextText, msgAttachments, msg.id);
                            }}
                            className="px-3.5 py-1 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[12px] font-medium disabled:opacity-40 transition"
                          >
                            保存并重发
                          </button>
                        </div>
                      </div>
                    ) : (
                      <>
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

                        {/* Claude Desktop Video 1 / Fig 9: User message footer action strip — hidden until hover near message */}
                        <div className="flex items-center gap-1 px-1 text-[11px] text-[var(--text-muted)] opacity-0 group-hover/user:opacity-100 focus-within:opacity-100 transition-opacity duration-150">
                          {formattedShortTime && (
                            <span className="mr-1 font-mono text-[10.5px] opacity-80">
                              {formattedShortTime}
                            </span>
                          )}
                          {onRetryUserMessage && (
                            <button
                              type="button"
                              disabled={running}
                              onClick={() => void onRetryUserMessage(msg.content, msgAttachments, msg.id)}
                              className="p-1.5 rounded-lg hover:bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text-primary)] disabled:opacity-35 transition"
                              title="重做（原地重新生成）"
                              aria-label="重做"
                            >
                              <RotateCcw className="w-3.5 h-3.5 stroke-[1.75]" />
                            </button>
                          )}
                          {onEditUserMessage && (
                            <button
                              type="button"
                              disabled={running}
                              onClick={() => {
                                setEditingUserMsgId(msg.id);
                                setEditingUserDraft(msg.content);
                              }}
                              className="p-1.5 rounded-lg hover:bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text-primary)] disabled:opacity-35 transition"
                              title="更改（编辑并重发）"
                              aria-label="更改"
                            >
                              <Pencil className="w-3.5 h-3.5 stroke-[1.75]" />
                            </button>
                          )}
                          <button
                            type="button"
                            onClick={() => void handleCopyText(msg.id, msg.content)}
                            className="p-1.5 rounded-lg hover:bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                            title={copiedId === msg.id ? "已复制" : "复制"}
                            aria-label="复制"
                          >
                            {copiedId === msg.id ? (
                              <Check className="w-3.5 h-3.5 text-emerald-400" />
                            ) : (
                              <Copy className="w-3.5 h-3.5 stroke-[1.75]" />
                            )}
                          </button>
                        </div>
                      </>
                    )}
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
                      msg.content,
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
                        {onRetryUserMessage && (() => {
                          let prevUser: ChatMessageRecord | null = null;
                          for (let k = msgIdx - 1; k >= 0; k -= 1) {
                            if (chatMessages[k]?.role === "user") {
                              prevUser = chatMessages[k];
                              break;
                            }
                          }
                          if (!prevUser) return null;
                          const targetUser = prevUser;
                          return (
                            <button
                              type="button"
                              disabled={running}
                              onClick={() => {
                                let atts: ChatAttachmentItem[] | undefined;
                                if (targetUser.attachments_json) {
                                  try {
                                    const p = JSON.parse(targetUser.attachments_json);
                                    if (Array.isArray(p)) atts = p;
                                  } catch {
                                    // ignore
                                  }
                                }
                                void onRetryUserMessage(targetUser.content, atts, targetUser.id);
                              }}
                              className="inline-flex items-center gap-1 px-2 py-1 rounded-lg hover:bg-white/[0.06] text-[var(--text-muted)] hover:text-[var(--text-primary)] disabled:opacity-35 transition"
                              title="原地重新生成该轮回复"
                            >
                              <RotateCcw className="w-3.5 h-3.5" />
                              <span>重做</span>
                            </button>
                          );
                        })()}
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
