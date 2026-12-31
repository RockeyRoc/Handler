import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  AlertTriangle,
  ArrowRight,
  ArrowUp,
  Atom,
  Bot,
  Brain,
  Check,
  ChevronDown,
  ChevronRight,
  Cloud,
  FileArchive,
  FileCode2,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileUp,
  Gauge,
  Globe,
  Laptop,
  Layers,
  ListChecks,
  Loader2,
  Lock,
  Minimize2,
  Network,
  Paperclip,
  PauseCircle,
  Pencil,
  PlayCircle,
  Plug,
  Plus,
  RotateCcw,
  Search,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Target,
  Trash2,
  X,
  Zap,
} from "lucide-react";
import {
  pickLocalFilesDialog,
  stageLocalAttachmentPaths,
} from "../api/bridge";
import { v080Rpc, type AgentProfileDto } from "../api/v080Rpc";
import { AgentRoleLogo } from "./agents/AgentRoleLogo";
import {
  extractFilesFromDataTransfer,
  isExternalFileDrag,
  uploadBrowserFileSmart,
} from "../utils/fileUpload";
import {
  AgentBrandIcon,
  ProviderBrandIcon,
  SubagentGlyphIcon,
} from "./BrandIcons";
import { PortalPopover } from "./PortalPopover";
import {
  SlashCommandPalette,
  filterSlashPaletteItems,
  type LiveMcpCatalogEntry,
  type SlashPaletteItem,
} from "./SlashCommandPalette";
import type {
  ChatAttachmentItem,
  ContextWindowSize,
  ExecutionMode,
  ExternalAgentStatusDto,
  GraphNode,
  GroupTelemetry,
  HoneypotActionKind,
  HostEnvironmentDto,
  InjectedUserMessageDto,
  JevGuardMode,
  McpServerConfig,
  ProjectMode,
  PromptProfile,
  ProviderSummaryDto,
  ReasoningEffort,
  RunContextUsage,
  SecurityAlertEvent,
  SkillIndexEntry,
  WorkspaceFileDto,
  WorkspaceSummaryDto,
} from "../types/handler";

interface ComposerProps {
  prompt: string;
  promptSyncVersion?: number;
  onPromptChange: (val: string) => void;
  target: string;
  onTargetChange: (val: string) => void;
  goal: string;
  onGoalChange: (val: string) => void;
  goalModeEnabled?: boolean;
  onToggleGoalMode?: (enabled: boolean) => void;
  workspaces: WorkspaceSummaryDto[];
  selectedWorkspace: string;
  onSelectWorkspace: (wsPath: string) => void;
  defaultWorkDir?: string;
  hostEnvironments: HostEnvironmentDto[];
  selectedHostEnv: string;
  onSelectHostEnv: (envId: string) => void;
  egressLocked: boolean;
  onToggleEgressLock: () => void;
  executionMode: ExecutionMode;
  onChangeExecutionMode: (m: ExecutionMode) => void;
  reasoningEffort: ReasoningEffort;
  onChangeReasoningEffort: (e: ReasoningEffort) => void;
  contextBudget: ContextWindowSize;
  onChangeContextBudget: (c: ContextWindowSize) => void;
  routingGroups: GroupTelemetry[];
  providers: ProviderSummaryDto[];
  selectedGroup: string;
  onChangeGroup: (g: string) => void;
  selectedModelLabel: string;
  onChangeModelLabel: (label: string) => void;
  subagent: string;
  onChangeSubagent: (s: string) => void;
  externalAgents: ExternalAgentStatusDto[];
  skills: SkillIndexEntry[];
  graphNodes?: GraphNode[];
  running: boolean;
  stopping?: boolean;
  onSend: (attachments?: ChatAttachmentItem[]) => void;
  onInjectMessage?: (text?: string) => void;
  pendingInjections?: InjectedUserMessageDto[];
  onCancel: () => void;
  onFileUploaded?: (file: WorkspaceFileDto) => void;
  onPreviewAttachment?: (relPath: string) => void;
  onStatusToast?: (msg: string) => void;
  compact?: boolean;
  contextUsage?: RunContextUsage | null;
  showContextRing?: boolean;
  compactingContext?: boolean;
  onCompactContext?: () => Promise<void>;
  jevGuardMode?: JevGuardMode;
  defaultJevGuardMode?: JevGuardMode;
  onChangeJevGuardMode?: (mode: JevGuardMode) => void;
  onSetDefaultJevGuardMode?: (mode: JevGuardMode) => void;
  projectMode?: ProjectMode;
  promptProfile?: PromptProfile;
  onTogglePromptProfile?: () => void;
  onExecuteSlashCommand?: (rawCommand: string) => Promise<void> | void;
  planFirstActive?: boolean;
  onClearPlanFirst?: () => void;
  mcpServers?: McpServerConfig[];
  mountedMcpServers?: string[];
  onUnmountMcpServer?: (serverName: string) => Promise<void> | void;
  securityAlerts?: SecurityAlertEvent[];
  onDismissSecurityAlert?: (alertId: string) => void;
  onHoneypotAlertAction?: (
    alert: SecurityAlertEvent,
    action: HoneypotActionKind,
  ) => Promise<void> | void;
  btwBanner?: { question: string; answer: string } | null;
  onDismissBtwBanner?: () => void;
}

const JEV_GUARD_OPTIONS: {
  id: JevGuardMode;
  label: string;
  desc: string;
  tone: string;
  icon: React.ReactNode;
}[] = [
  {
    id: "request_review",
    label: "请求批准",
    desc: "高危操作阻塞并弹出人工审批卡片",
    tone: "text-[var(--text-secondary)]",
    icon: <Lock className="w-3.5 h-3.5 stroke-[1.75]" />,
  },
  {
    id: "jev_auto_judge",
    label: "JEV 裁决",
    desc: "JEV 结合 scope 自动判定，高危/越界自动降级审批",
    tone: "text-[var(--text-secondary)]",
    icon: <ShieldCheck className="w-3.5 h-3.5 stroke-[1.75]" />,
  },
  {
    id: "turbo",
    label: "Turbo 全权限",
    desc: "跳过执行前人工阻塞，轨 A 防幻觉核查始终开启",
    tone: "text-[var(--text-secondary)]",
    icon: <AlertTriangle className="w-3.5 h-3.5 stroke-[1.75]" />,
  },
];

const MODE_OPTIONS: {
  id: ExecutionMode;
  label: string;
  shortLabel: string;
  icon: React.ReactNode;
}[] = [
  { id: "fast", label: "快速", shortLabel: "快速", icon: <Zap className="w-3.5 h-3.5" /> },
  { id: "solo", label: "单体", shortLabel: "单体", icon: <Sparkles className="w-3.5 h-3.5" /> },
  {
    id: "master_worker",
    label: "主从",
    shortLabel: "主从",
    icon: <Network className="w-3.5 h-3.5" />,
  },
  { id: "swarm", label: "集群", shortLabel: "集群", icon: <Bot className="w-3.5 h-3.5" /> },
];

const EFFORT_OPTIONS: {
  id: ReasoningEffort;
  label: string;
  budget: string;
}[] = [
  { id: "low", label: "低", budget: "2K" },
  { id: "medium", label: "中", budget: "8K" },
  { id: "high", label: "高", budget: "16K" },
  { id: "xhigh", label: "极高", budget: "32K" },
  { id: "max", label: "极限", budget: "64K" },
];

const CONTEXT_OPTIONS: { id: ContextWindowSize; note: string }[] = [
  { id: "16K", note: "极速轻量" },
  { id: "32K", note: "常规单兵" },
  { id: "128K", note: "中等代码库" },
  { id: "256K", note: "长程审计" },
  { id: "512K", note: "整库 / 大包" },
  { id: "1M", note: "超长上下文" },
];

export const Composer: React.FC<ComposerProps> = React.memo(({
  prompt: externalPrompt,
  promptSyncVersion = 0,
  onPromptChange: onExternalPromptChange,
  target,
  onTargetChange,
  goal,
  onGoalChange,
  goalModeEnabled = false,
  onToggleGoalMode,
  workspaces,
  selectedWorkspace,
  onSelectWorkspace,
  defaultWorkDir = "~/.handler/workspaces",
  hostEnvironments,
  selectedHostEnv,
  onSelectHostEnv,
  egressLocked,
  onToggleEgressLock,
  executionMode,
  onChangeExecutionMode,
  reasoningEffort,
  onChangeReasoningEffort,
  contextBudget,
  onChangeContextBudget,
  routingGroups,
  providers,
  selectedGroup,
  onChangeGroup,
  selectedModelLabel,
  onChangeModelLabel,
  subagent,
  onChangeSubagent,
  externalAgents,
  skills,
  graphNodes = [],
  running,
  stopping = false,
  onSend,
  onInjectMessage,
  pendingInjections = [],
  onCancel,
  onFileUploaded,
  onPreviewAttachment,
  onStatusToast,
  compact = false,
  contextUsage = null,
  showContextRing = true,
  compactingContext = false,
  onCompactContext,
  jevGuardMode = "request_review",
  defaultJevGuardMode = "request_review",
  onChangeJevGuardMode,
  onSetDefaultJevGuardMode,
  projectMode,
  promptProfile: _promptProfile = "minimal",
  onTogglePromptProfile: _onTogglePromptProfile,
  onExecuteSlashCommand,
  planFirstActive = false,
  onClearPlanFirst,
  mcpServers = [],
  mountedMcpServers = [],
  onUnmountMcpServer,
  securityAlerts = [],
  onDismissSecurityAlert,
  onHoneypotAlertAction,
  btwBanner = null,
  onDismissBtwBanner,
}) => {
  // Keep typing state local so keystrokes NEVER re-render root App.tsx / chat timeline!
  const [prompt, setLocalPrompt] = useState(externalPrompt);
  useEffect(() => {
    setLocalPrompt(externalPrompt);
  }, [externalPrompt, promptSyncVersion]);
  const onPromptChange = useCallback(
    (val: string) => {
      setLocalPrompt(val);
      onExternalPromptChange(val);
    },
    [onExternalPromptChange],
  );

  const [plusMenuOpen, setPlusMenuOpen] = useState(false);
  const plusBtnRef = useRef<HTMLButtonElement>(null);
  const hostBtnRef = useRef<HTMLButtonElement>(null);
  const wsBtnRef = useRef<HTMLButtonElement>(null);
  const dragDepthRef = useRef(0);
  const [configMenuOpen, setConfigMenuOpen] = useState(false);
  const [registeredAgents, setRegisteredAgents] = useState<AgentProfileDto[]>([]);

  useEffect(() => {
    void v080Rpc<AgentProfileDto[]>("agent/list", {})
      .then((list) => {
        if (Array.isArray(list) && list.length > 0) setRegisteredAgents(list);
      })
      .catch(() => {});
  }, [configMenuOpen]);

  const syncedSubagentItems = useMemo(() => {
    // M7 Single Source of Truth: strictly from authoritative `agent/list` / `agent/catalog` (no hardcoded PRESET_SUBAGENTS split)
    return registeredAgents
      .filter((a) => a.group === "specialist_preset" || a.group === "custom" || !a.is_builtin)
      .map((a) => ({
        id: a.slug,
        label: a.name,
        description: a.summary,
        icon: a.icon,
        isCustom: !a.is_builtin,
        mcpCount: a.mcp_servers.length,
        skillCount: a.preloaded_skills.length,
      }));
  }, [registeredAgents]);
  const [contextPopoverOpen, setContextPopoverOpen] = useState(false);
  const [jevMenuOpen, setJevMenuOpen] = useState(false);

  // Fig 8 (Antigravity): Queued messages panel above Composer (auto-send after completion, or click → to inject immediately)
  const [queuedMessages, setQueuedMessages] = useState<{ id: string; text: string }[]>([]);
  const [queuePanelOpen, setQueuePanelOpen] = useState(true);
  const [editingQueueId, setEditingQueueId] = useState<string | null>(null);
  const [editingQueueDraft, setEditingQueueDraft] = useState("");
  const prevRunningForQueueRef = useRef(running);

  useEffect(() => {
    const wasRunning = prevRunningForQueueRef.current;
    prevRunningForQueueRef.current = running;
    if (wasRunning && !running && queuedMessages.length > 0) {
      const [first, ...rest] = queuedMessages;
      setQueuedMessages(rest);
      if (first?.text.trim()) {
        onPromptChange(first.text);
        setTimeout(() => {
          onSend();
        }, 60);
      }
    }
  }, [running, queuedMessages, onPromptChange, onSend]);

  // Video 2 (Codex): Goal Mode docked bar (Paused / Running + live seconds + Clear / Pause-Resume / Edit panel)
  const [goalPaused, setGoalPaused] = useState(false);
  const [goalElapsedSecs, setGoalElapsedSecs] = useState(0);
  const [goalEditorOpen, setGoalEditorOpen] = useState(false);
  const [goalEditorDraft, setGoalEditorDraft] = useState(goal);
  const [goalPrevSaved, setGoalPrevSaved] = useState(goal);
  const [goalJustUpdated, setGoalJustUpdated] = useState(false);

  useEffect(() => {
    setGoalEditorDraft(goal);
  }, [goal]);

  useEffect(() => {
    if (!goalModeEnabled || goalPaused) return;
    const timer = window.setInterval(() => {
      setGoalElapsedSecs((s) => s + 1);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [goalModeEnabled, goalPaused]);

  useEffect(() => {
    if (!goalModeEnabled) {
      setGoalElapsedSecs(0);
      setGoalPaused(false);
    }
  }, [goalModeEnabled]);
  const [popoverDir, setPopoverDir] = useState<"up" | "down">("down");
  const [activeCat, setActiveCat] = useState<
    "mode" | "model" | "subagent" | "effort" | "context" | null
  >(null);
  const [hostMenuOpen, setHostMenuOpen] = useState(false);
  const [wsMenuOpen, setWsMenuOpen] = useState(false);
  const [modelSearch, setModelSearch] = useState("");
  const [subagentSearch, setSubagentSearch] = useState("");
  const [attachedFiles, setAttachedFiles] = useState<ChatAttachmentItem[]>([]);
  const [isDragOver, setIsDragOver] = useState(false);
  const [modeSwitchNotice, setModeSwitchNotice] = useState<string | null>(null);
  const [slashActiveIndex, setSlashActiveIndex] = useState(0);
  const [slashDismissed, setSlashDismissed] = useState(false);
  const [mcpStatusExpanded, setMcpStatusExpanded] = useState(false);
  const [committedSlashToken, setCommittedSlashToken] = useState<string | null>(null);
  const [liveMcpCatalog, setLiveMcpCatalog] = useState<LiveMcpCatalogEntry[]>([]);
  const [honeypotBusyId, setHoneypotBusyId] = useState<string | null>(null);

  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const highlightOverlayRef = useRef<HTMLDivElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const configCapsuleRef = useRef<HTMLButtonElement>(null);
  const contextRingRef = useRef<HTMLButtonElement>(null);
  const jevBtnRef = useRef<HTMLButtonElement>(null);
  const hoverTimerRef = useRef<number | null>(null);
  const [composerWidth, setComposerWidth] = useState<number>(640);

  useEffect(() => {
    const el = rootRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    setComposerWidth(el.clientWidth || 640);
    const ro = new ResizeObserver((entries) => {
      const w = entries[0]?.contentRect?.width;
      if (w && w > 0) setComposerWidth(w);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const isCompactBar = composerWidth < (running ? 560 : 480);
  const isUltraNarrowBar = composerWidth < (running ? 440 : 370);

  const scheduleCategory = (
    cat: "mode" | "model" | "subagent" | "effort" | "context" | null,
  ) => {
    if (hoverTimerRef.current) {
      window.clearTimeout(hoverTimerRef.current);
      hoverTimerRef.current = null;
    }
    if (activeCat === cat) return;
    // Instant swap if submenu is already open; gentle 35ms intent when opening fresh
    if (activeCat !== null) {
      setActiveCat(cat);
      return;
    }
    hoverTimerRef.current = window.setTimeout(() => {
      hoverTimerRef.current = null;
      setActiveCat(cat);
    }, 35);
  };

  useEffect(() => {
    if (!configMenuOpen) {
      setActiveCat(null);
    }
  }, [configMenuOpen]);

  useEffect(() => {
    return () => {
      if (hoverTimerRef.current) window.clearTimeout(hoverTimerRef.current);
    };
  }, []);

  const showSubagentMenu =
    executionMode === "master_worker" || executionMode === "swarm";

  const activeWs = selectedWorkspace
    ? workspaces.find((w) => w.path === selectedWorkspace)
    : undefined;
  const effectiveProjectMode: ProjectMode | undefined =
    projectMode ?? activeWs?.project_mode;
  // Goal autonomous mode is strictly opt-in (via explicit GOAL toggle or `/goal` command).
  const goalAutoActive = Boolean(goalModeEnabled);

  // Unified `/` Slash Command Palette (Core Commands + `/mcp` interactive server picker + All Skills).
  // Strictly aligned with T93/T108/UI-2: URLs and local filesystem paths (`/etc/passwd`, `/foo.py`) never open the palette.
  const slashQuery = useMemo(() => {
    const trimmed = prompt.trimStart();
    if (!trimmed.startsWith("/")) return null;
    if (
      committedSlashToken &&
      trimmed.toLowerCase().startsWith(committedSlashToken.toLowerCase())
    ) {
      return null;
    }
    const mcpMatch = trimmed.match(/^\/mcp(?:\s+([A-Za-z0-9_.-]*)|\s+)?$/i);
    if (mcpMatch) {
      return trimmed.slice(1);
    }
    if (/\s/.test(trimmed)) return null;
    const rest = trimmed.slice(1);
    if (/[\\/.:?#]/.test(rest)) return null;
    if (rest.length > 0 && !/^[A-Za-z0-9_-]+$/.test(rest)) return null;
    return rest;
  }, [prompt, committedSlashToken]);

  useEffect(() => {
    const trimmed = prompt.trimStart().toLowerCase();
    if (!trimmed.startsWith("/mcp")) {
      setMcpStatusExpanded(false);
    }
    if (
      committedSlashToken &&
      !trimmed.startsWith(committedSlashToken.toLowerCase().trimEnd())
    ) {
      setCommittedSlashToken(null);
    }
  }, [prompt, committedSlashToken]);

  const slashResults = useMemo(() => {
    if (slashQuery === null || slashDismissed) return null;
    return filterSlashPaletteItems(
      slashQuery,
      skills,
      effectiveProjectMode,
      mcpServers,
      mountedMcpServers,
      liveMcpCatalog,
      mcpStatusExpanded,
    );
  }, [
    slashQuery,
    slashDismissed,
    skills,
    effectiveProjectMode,
    mcpServers,
    mountedMcpServers,
    liveMcpCatalog,
    mcpStatusExpanded,
  ]);

  // Fetch real live MCP server statuses (`mcp/catalog`) whenever `/mcp` palette is active
  useEffect(() => {
    if (!slashResults || slashResults.mcpStage === "none") return;
    let cancelled = false;
    void v080Rpc<{ servers?: LiveMcpCatalogEntry[]; items?: LiveMcpCatalogEntry[] }>(
      "mcp/catalog",
      {},
    )
      .then((res) => {
        if (cancelled) return;
        const rows = Array.isArray(res?.servers)
          ? res.servers
          : Array.isArray(res?.items)
            ? res.items
            : Array.isArray(res)
              ? (res as unknown as LiveMcpCatalogEntry[])
              : [];
        if (rows.length > 0) setLiveMcpCatalog(rows);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [slashResults?.mcpStage]);

  useEffect(() => {
    setSlashActiveIndex(0);
    setSlashDismissed(false);
  }, [slashQuery]);

  // `@` graph node autocomplete
  const nodeAutocomplete = useMemo(() => {
    if (slashResults && slashResults.flat.length > 0) return null;
    const atMatch = prompt.match(/@([^\s@]*)$/);
    if (atMatch) {
      const q = atMatch[1].toLowerCase();
      return {
        kind: "node" as const,
        items: graphNodes
          .filter((n) => !q || n.title.toLowerCase().includes(q))
          .slice(0, 5)
          .map((n) => ({
            id: n.id,
            label: `@${n.title}`,
            sub: `${n.node_type} · ${n.id}`,
          })),
      };
    }
    return null;
  }, [prompt, graphNodes, slashResults]);

  const mentionedSkills = useMemo(() => {
    const out: { raw: string; slug: string; label: string }[] = [];
    const re = /@\[skill:([^\]|]+)\|([^\]]+)\]/g;
    let m: RegExpExecArray | null;
    while ((m = re.exec(prompt)) !== null) {
      out.push({ raw: m[0], slug: m[1], label: m[2] });
    }
    return out;
  }, [prompt]);

  const handleSelectSlashItem = (item: SlashPaletteItem, fillOnly = false) => {
    if (item.group === "skill") {
      const slug = item.command.replace(/^\//, "").trim();
      const rest = prompt.trimStart().replace(/^\/\S*\s*/, "");
      const chip = `@[skill:${slug}|${slug}]`;
      setCommittedSlashToken(null);
      onPromptChange(`${chip} ${rest}`);
      textareaRef.current?.focus();
      return;
    }

    // Claude Fig 2 -> Fig 3: selecting Stage 1 `/mcp` expands Stage 2 live MCP server status list (still white!)
    if (item.id === "mcp-status-entry" || item.id === "mcp") {
      setMcpStatusExpanded(true);
      setSlashDismissed(false);
      setCommittedSlashToken(null);
      if (!prompt.trimStart().toLowerCase().startsWith("/mcp")) {
        onPromptChange("/mcp");
      }
      textareaRef.current?.focus();
      return;
    }

    // Stage 2 MCP server selected -> selection complete! Mount server & commit blue `/mcp <srv> ` token
    if (item.group === "mcp") {
      const committed = `${item.command} `;
      setMcpStatusExpanded(false);
      setSlashDismissed(true);
      setCommittedSlashToken(item.command);
      onPromptChange(committed);
      void onExecuteSlashCommand?.(item.command);
      textareaRef.current?.focus();
      return;
    }

    if (fillOnly || item.needsArg) {
      setCommittedSlashToken(item.command);
      onPromptChange(`${item.command} `);
      setSlashDismissed(true);
      textareaRef.current?.focus();
      return;
    }

    setCommittedSlashToken(null);
    onPromptChange("");
    setSlashDismissed(true);
    void onExecuteSlashCommand?.(item.command);
    textareaRef.current?.focus();
  };

  const tryHandleDirectSlashSubmission = (rawPrompt: string): boolean => {
    const trimmed = rawPrompt.trim();
    const match = trimmed.match(
      /^\/(goal|compact|small-model|prompt|plan|btw|teamwork|mcp|report)(?:\s+([\s\S]*))?$/i,
    );
    if (!match) return false;
    const cmd = match[1].toLowerCase();
    const arg = (match[2] || "").trim();

    if (cmd === "goal") {
      onToggleGoalMode?.(true);
      setGoalPaused(false);
      if (arg) {
        const urlWithGoal = arg.match(/^(https?:\/\/\S+)\s+([\s\S]+)$/i);
        if (urlWithGoal && !target.trim()) {
          onTargetChange(urlWithGoal[1]);
          onGoalChange(urlWithGoal[2].trim());
        } else {
          onGoalChange(arg);
        }
        setGoalEditorOpen(false);
        onPromptChange("");
        void onExecuteSlashCommand?.(trimmed);
      } else {
        setGoalPrevSaved(goal);
        setGoalEditorDraft(goal);
        setGoalEditorOpen(true);
        onPromptChange("");
        onStatusToast?.("已开启 /goal 目标模式：请直接填写目标并保存");
      }
      return true;
    }

    onPromptChange("");
    void onExecuteSlashCommand?.(trimmed);
    return true;
  };

  const applyNodeAutocomplete = (label: string) => {
    onPromptChange(prompt.replace(/@[^\s@]*$/, `${label} `));
    textareaRef.current?.focus();
  };

  const formatFileSize = (bytes: number) => {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  };

  const truncateMiddle = (name: string, maxLen = 24) => {
    if (name.length <= maxLen) return name;
    const head = Math.ceil((maxLen - 3) / 2);
    const tail = Math.floor((maxLen - 3) / 2);
    return `${name.slice(0, head)}...${name.slice(name.length - tail)}`;
  };

  const renderAttachmentBadgeIcon = (fileName: string, fileType: string) => {
    const ext = fileName.split(".").pop()?.toLowerCase() || "";
    if (ext === "md" || ext === "markdown") {
      return (
        <span className="text-[11px] font-bold tracking-tight text-sky-400 leading-none select-none">
          M↓
        </span>
      );
    }
    if (ext === "pdf" || fileType === "pdf") {
      return <FileText className="w-4 h-4 text-rose-400 shrink-0" />;
    }
    if (ext === "doc" || ext === "docx" || fileType === "docx") {
      return <FileText className="w-4 h-4 text-sky-400 shrink-0" />;
    }
    switch (fileType) {
      case "text":
        return <FileText className="w-4 h-4 text-zinc-300 shrink-0" />;
      case "image":
        return <FileImage className="w-4 h-4 text-emerald-400 shrink-0" />;
      case "code":
        return <FileCode2 className="w-4 h-4 text-sky-400 shrink-0" />;
      case "archive":
        return <FileArchive className="w-4 h-4 text-amber-400 shrink-0" />;
      case "capture":
        return <FileSpreadsheet className="w-4 h-4 text-violet-400 shrink-0" />;
      default:
        return <Paperclip className="w-4 h-4 text-zinc-400 shrink-0" />;
    }
  };

  const ingestBrowserFiles = async (fileList: File[]) => {
    if (fileList.length === 0) return;
    for (const file of fileList) {
      const tempPath = `uploading://${file.name}_${Date.now()}`;
      setAttachedFiles((prev) => [
        ...prev,
        {
          path: tempPath,
          name: file.name,
          sha256: "",
          file_type: file.name.split(".").pop()?.toLowerCase() || "file",
          size_bytes: file.size,
          status: "uploading",
        },
      ]);
      try {
        const uploaded = await uploadBrowserFileSmart(
          selectedWorkspace || null,
          file,
        );
        setAttachedFiles((prev) => {
          const withoutTemp = prev.filter(
            (x) => x.path !== tempPath && x.path !== uploaded.path,
          );
          return [...withoutTemp, uploaded];
        });
        if (selectedWorkspace) {
          onFileUploaded?.({
            name: uploaded.name,
            relative_path: uploaded.path,
            is_dir: false,
            size_bytes: uploaded.size_bytes,
          });
        }
        onStatusToast?.(`已附带文件: ${uploaded.path}`);
      } catch (e) {
        setAttachedFiles((prev) =>
          prev.map((x) =>
            x.path === tempPath ? { ...x, status: "parse_failed" } : x,
          ),
        );
        onStatusToast?.(`文件上传失败: ${String(e)}`);
      }
    }
  };

  const handleFilesSelected = async (files: FileList | null) => {
    if (!files || files.length === 0) return;
    await ingestBrowserFiles(Array.from(files));
    if (fileInputRef.current) {
      fileInputRef.current.value = "";
    }
  };

  const handleTriggerFileUpload = async () => {
    setConfigMenuOpen(false);
    const picked = await pickLocalFilesDialog("选择要上传的文件");
    if (picked === null) {
      // Browser preview fallback
      fileInputRef.current?.click();
      return;
    }
    if (picked.length === 0) return;
    const tempItems: ChatAttachmentItem[] = picked.map((p, idx) => {
      const name = p.split(/[\\/]/).pop() || `file_${idx}`;
      return {
        path: `uploading://${name}_${Date.now()}_${idx}`,
        name,
        sha256: "",
        file_type: name.split(".").pop()?.toLowerCase() || "file",
        size_bytes: 0,
        status: "uploading",
      };
    });
    const tempPaths = new Set(tempItems.map((x) => x.path));
    setAttachedFiles((prev) => [...prev, ...tempItems]);
    try {
      const staged = await stageLocalAttachmentPaths(selectedWorkspace || null, picked);
      setAttachedFiles((prev) => {
        const cleaned = prev.filter((x) => !tempPaths.has(x.path));
        const map = new Map(cleaned.map((x) => [x.path, x]));
        for (const item of staged) {
          map.set(item.path, item);
        }
        return Array.from(map.values());
      });
      for (const item of staged) {
        if (selectedWorkspace) {
          onFileUploaded?.({
            name: item.name,
            relative_path: item.path,
            is_dir: false,
            size_bytes: item.size_bytes,
          });
        }
      }
      if (staged.length === 1) {
        onStatusToast?.(`已附带文件: ${staged[0].path}`);
      } else if (staged.length > 1) {
        onStatusToast?.(`已上传 ${staged.length} 个文件至工作区`);
      }
    } catch (e) {
      setAttachedFiles((prev) => prev.filter((x) => !tempPaths.has(x.path)));
      onStatusToast?.(`文件上传失败: ${String(e)}`);
    }
  };

  const handlePasteClipboard = async (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    const items = e.clipboardData?.items;
    if (!items) return;
    const files: File[] = [];
    for (const item of Array.from(items)) {
      if (item.kind === "file") {
        const f = item.getAsFile();
        if (f) {
          if (!f.name || f.name === "image.png") {
            const now = new Date();
            const pad = (n: number) => String(n).padStart(2, "0");
            const stamp = `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}_${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
            files.push(new File([f], `paste_${stamp}.png`, { type: f.type || "image/png" }));
          } else {
            files.push(f);
          }
        }
      }
    }
    if (files.length > 0) {
      e.preventDefault();
      await ingestBrowserFiles(files);
    }
  };

  const ingestBrowserFilesRef = useRef(ingestBrowserFiles);
  ingestBrowserFilesRef.current = ingestBrowserFiles;

  // Receive dropped attachments, browser File[] drops, and drag hover state from global App controller
  useEffect(() => {
    const onDroppedAttachments = (ev: Event) => {
      const staged = (ev as CustomEvent<ChatAttachmentItem[]>).detail;
      if (!Array.isArray(staged) || staged.length === 0) return;
      dragDepthRef.current = 0;
      setIsDragOver(false);
      setAttachedFiles((prev) => {
        const map = new Map(prev.map((x) => [x.path, x]));
        for (const item of staged) {
          map.set(item.path, item);
        }
        return Array.from(map.values());
      });
    };
    const onBrowserFilesDropped = (ev: Event) => {
      const files = (ev as CustomEvent<File[]>).detail;
      dragDepthRef.current = 0;
      setIsDragOver(false);
      if (Array.isArray(files) && files.length > 0) {
        void ingestBrowserFilesRef.current(files);
      }
    };
    const onNativeDragState = (ev: Event) => {
      const detail = (
        ev as CustomEvent<{ active: boolean; overFilesZone: boolean; count: number }>
      ).detail;
      if (!detail) return;
      if (!detail.active) {
        dragDepthRef.current = 0;
      }
      // Show Composer drop box whenever dragging OS files over the window (unless hovering the Files panel)
      setIsDragOver(Boolean(detail.active && !detail.overFilesZone));
    };
    window.addEventListener("handler:composer-attachments-dropped", onDroppedAttachments);
    window.addEventListener("handler:composer-browser-files-dropped", onBrowserFilesDropped);
    window.addEventListener("handler:native-drag-state", onNativeDragState);
    return () => {
      window.removeEventListener("handler:composer-attachments-dropped", onDroppedAttachments);
      window.removeEventListener("handler:composer-browser-files-dropped", onBrowserFilesDropped);
      window.removeEventListener("handler:native-drag-state", onNativeDragState);
    };
  }, []);

  const handleSendWithAttachments = () => {
    const stillUploading = attachedFiles.some((f) => f.status === "uploading");
    if (stillUploading) {
      onStatusToast?.("附件正在上传处理中，请稍候 1 秒后再发送…");
      return;
    }
    const ready = attachedFiles.filter((f) => f.status !== "uploading");
    if (ready.length === 0 && tryHandleDirectSlashSubmission(prompt)) {
      return;
    }
    if (!prompt.trim() && ready.length === 0) return;
    setAttachedFiles([]);
    onSend(ready.length > 0 ? ready : undefined);
  };

  const activeHost =
    hostEnvironments.find((h) => h.id === selectedHostEnv) ?? hostEnvironments[0];

  const modeOption =
    MODE_OPTIONS.find((m) => m.id === executionMode) ?? MODE_OPTIONS[1];
  const effortOption =
    EFFORT_OPTIONS.find((e) => e.id === reasoningEffort) ?? EFFORT_OPTIONS[2];

  const displayedModel = selectedModelLabel || `auto/${selectedGroup}`;

  // Grouped model sections: Handler routing groups, Magpie Gateway, and providers
  const groupedModels = useMemo(() => {
    const q = modelSearch.trim().toLowerCase();
    const sections: {
      id: string;
      title: string;
      iconId: string;
      badge: string;
      items: {
        key: string;
        group: string;
        label: string;
        sub: string;
        tag: string;
      }[];
    }[] = [];

    const routeItems = routingGroups
      .filter(
        (g) =>
          !q ||
          `auto/${g.name} ${g.strategy} ${g.members[0]?.model ?? ""}`
            .toLowerCase()
            .includes(q),
      )
      .map((g) => ({
        key: `group:${g.name}`,
        group: g.name,
        label: `auto/${g.name}`,
        sub: g.members[0]?.model
          ? `${g.strategy} · ${g.members[0].model}`
          : g.strategy,
        tag: "路由",
      }));
    if (routeItems.length > 0) {
      sections.push({
        id: "handler_routes",
        title: "Handler 路由组",
        iconId: "handler",
        badge: `${routeItems.length}`,
        items: routeItems,
      });
    }

    const magpieProvider = providers.find((p) =>
      p.id.toLowerCase().includes("magpie"),
    );
    const magpieModels =
      magpieProvider && magpieProvider.models.length > 0
        ? magpieProvider.models
        : [];
    const magpieItems = magpieModels
      .filter((m) => !q || `${magpieProvider?.id ?? "magpie"} magpie ${m}`.toLowerCase().includes(q))
      .map((m) => ({
        key: `magpie:${m}`,
        group: routingGroups[0]?.name || "offline_solo",
        label: `${magpieProvider?.id || "magpie"}/${m}`,
        sub: magpieProvider?.base_url || "local gateway",
        tag: "网关",
      }));
    if (magpieItems.length > 0 && magpieProvider) {
      sections.push({
        id: "magpie_gw",
        title: magpieProvider.display_name || "外部网关",
        iconId: "magpie",
        badge: `${magpieItems.length}`,
        items: magpieItems,
      });
    }

    for (const p of providers) {
      if (p.id.toLowerCase().includes("magpie")) continue;
      const filtered = p.models.filter(
        (m) => !q || `${p.id} ${p.display_name} ${m}`.toLowerCase().includes(q),
      );
      if (filtered.length === 0) continue;
      sections.push({
        id: `prov_${p.id}`,
        title: p.display_name || p.id,
        iconId: p.id,
        badge: p.is_local ? "本地显存" : "云端",
        items: filtered.map((m) => ({
          key: `prov:${p.id}:${m}`,
          group: routingGroups[0]?.name || "offline_solo",
          label: `${p.id}/${m}`,
          sub: p.base_url,
          tag: p.is_local ? "Local" : "Cloud",
        })),
      });
    }
    return sections;
  }, [routingGroups, providers, modelSearch]);

  const isLocalTargetModel = useMemo(() => {
    const low = displayedModel.toLowerCase();
    if (
      low.includes("strata") ||
      low.includes("offline_solo") ||
      low.includes("profile_5060") ||
      low.includes("profile_5080")
    ) {
      return true;
    }
    const provPrefix = displayedModel.split("/")[0];
    const prov = providers.find((p) => p.id === provPrefix);
    return Boolean(prov?.is_local);
  }, [displayedModel, providers]);

  const showLocalVramGuard =
    isLocalTargetModel && (contextBudget === "512K" || contextBudget === "1M");

  const budgetTokens = useMemo(() => {
    const map: Record<ContextWindowSize, number> = {
      "16K": 16384,
      "32K": 32768,
      "64K": 65536,
      "128K": 131072,
      "256K": 262144,
      "512K": 524288,
      "1M": 1048576,
    };
    return map[contextBudget] ?? 262144;
  }, [contextBudget]);

  const effectiveMaxCtx = contextUsage?.max_ctx ?? budgetTokens;
  const effectiveUsedTokens = contextUsage?.used_tokens ?? 0;
  const contextPercent = Math.min(
    100,
    Math.round((effectiveUsedTokens / Math.max(1, effectiveMaxCtx)) * 100),
  );
  const contextPercentLabel =
    effectiveUsedTokens > 0 && contextPercent === 0 ? "<1%" : `${contextPercent}%`;
  const effectiveRingPct =
    effectiveUsedTokens > 0 ? Math.max(4, contextPercent) : 0;
  const ringCircumference = 2 * Math.PI * 9.5;
  const ringOffset = ringCircumference * (1 - effectiveRingPct / 100);
  // Fig 3: Monochrome grey/white context ring matching Claude / Codex
  const ringColor =
    effectiveUsedTokens === 0
      ? "rgba(161,161,161,0.38)"
      : contextPercent >= 85
        ? "rgba(244,244,245,0.95)"
        : "rgba(212,212,216,0.82)";

  // Fig 2 & Fig 3: Keep typed `/...` text crisp WHITE while typing or selecting in the palette
  // (including `/mcp` Stage 1 & Stage 2!). ONLY turn Claude blue AFTER selection completes.
  const slashHighlightParts = useMemo(() => {
    const paletteOpen = Boolean(slashResults && slashResults.flat.length > 0);
    if (paletteOpen) return null;

    if (committedSlashToken) {
      const leadMatch = prompt.match(/^(\s*)/);
      const lead = leadMatch ? leadMatch[1] : "";
      const body = prompt.slice(lead.length);
      if (body.toLowerCase().startsWith(committedSlashToken.toLowerCase())) {
        const token = body.slice(0, committedSlashToken.length);
        const rest = body.slice(committedSlashToken.length);
        return {
          lead,
          slash: token.slice(0, 1),
          cmd: token.slice(1),
          rest,
        };
      }
    }

    // Completed `/mcp <server> <args>` once selection finished
    const completedMcp = prompt.match(/^(\s*)(\/)(mcp\s+[A-Za-z0-9_.-]+)(\s[\s\S]*)$/);
    if (completedMcp) {
      return {
        lead: completedMcp[1],
        slash: completedMcp[2],
        cmd: completedMcp[3],
        rest: completedMcp[4],
      };
    }

    // Completed non-mcp `/cmd <args>` (only when not still picking an MCP server)
    const completedWithSpace = prompt.match(/^(\s*)(\/)([A-Za-z0-9_:-]+)(\s[\s\S]*)$/);
    if (completedWithSpace && completedWithSpace[3].toLowerCase() !== "mcp") {
      return {
        lead: completedWithSpace[1],
        slash: completedWithSpace[2],
        cmd: completedWithSpace[3],
        rest: completedWithSpace[4],
      };
    }
    return null;
  }, [prompt, slashResults, committedSlashToken]);

  const formatTok = (n: number) =>
    n >= 1000 ? `${Math.round(n / 1000)}k` : `${n}`;

  return (
    <div ref={rootRef} className="relative w-full">
      <input
        ref={fileInputRef}
        type="file"
        multiple
        onChange={(e) => void handleFilesSelected(e.target.files)}
        className="hidden"
      />

      {/* Unified Minimalist-Icon `/` Slash Command Palette (Core + `/mcp` Two-Stage Picker + All Skills) */}
      {slashResults && slashResults.flat.length > 0 && (
        <SlashCommandPalette
          query={slashQuery ?? ""}
          coreItems={slashResults.core}
          mcpItems={slashResults.mcp}
          skillItems={slashResults.skills}
          activeIndex={Math.min(slashActiveIndex, slashResults.flat.length - 1)}
          projectMode={effectiveProjectMode}
          mcpStage={slashResults.mcpStage}
          onHoverIndex={setSlashActiveIndex}
          onSelect={(item) => handleSelectSlashItem(item, false)}
        />
      )}

      {/* `@` Graph Node Autocomplete */}
      {nodeAutocomplete && nodeAutocomplete.items.length > 0 && (
        <div className="mb-2 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-1.5 space-y-0.5 z-30">
          {nodeAutocomplete.items.map((item) => (
            <button
              key={item.id}
              type="button"
              onClick={() => applyNodeAutocomplete(item.label)}
              className="w-full px-3 py-1.5 rounded-full text-left hover:bg-[var(--bg-card)] flex items-center justify-between gap-3 transition"
            >
              <span className="text-xs font-mono text-emerald-300 shrink-0">
                {item.label}
              </span>
              <span className="text-[11px] text-[var(--text-secondary)] truncate">
                {item.sub}
              </span>
            </button>
          ))}
        </div>
      )}

      {/* Compact L1 Sanitization / L3 Suspected Honeypot Security Alert Banners */}
      {securityAlerts.length > 0 && (
        <div className="mb-2 space-y-1.5">
          {securityAlerts.slice(-2).map((alert) => {
            const needsAction = Boolean(alert.action_required);
            const isHoneypot = alert.layer === "L3_HONEYPOT" && needsAction;
            const busy = honeypotBusyId === alert.id;
            return (
              <div
                key={alert.id}
                className={`px-3 py-2 rounded-2xl border text-[11.5px] flex flex-wrap items-center justify-between gap-2 transition ${
                  isHoneypot
                    ? "bg-amber-500/10 border-amber-500/35 text-amber-200"
                    : "bg-[var(--bg-popover)] border-[var(--border-strong)] text-[var(--text-secondary)]"
                }`}
              >
                <div className="flex items-center gap-2 min-w-0 flex-1">
                  {isHoneypot ? (
                    <ShieldAlert className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                  ) : (
                    <Shield className="w-3.5 h-3.5 text-sky-400 shrink-0" />
                  )}
                  <span className="font-medium text-[var(--text-primary)] truncate">
                    {alert.title}
                  </span>
                  {alert.target_host && (
                    <span className="px-1.5 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[10px] text-[var(--text-secondary)] shrink-0">
                      {alert.target_host}
                    </span>
                  )}
                  <span className="truncate text-[11px] text-[var(--text-secondary)]">
                    {alert.detail}
                  </span>
                </div>

                <div className="flex items-center gap-1.5 shrink-0">
                  {needsAction && onHoneypotAlertAction ? (
                    <>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={async () => {
                          setHoneypotBusyId(alert.id);
                          try {
                            await onHoneypotAlertAction(alert, "confirm_skip");
                          } finally {
                            setHoneypotBusyId(null);
                          }
                        }}
                        className="px-2.5 py-1 rounded-full bg-amber-500/20 border border-amber-500/40 text-amber-200 hover:bg-amber-500/30 text-[11px] font-medium disabled:opacity-50 transition"
                      >
                        {busy ? "处理中..." : "确认跳过"}
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={async () => {
                          setHoneypotBusyId(alert.id);
                          try {
                            await onHoneypotAlertAction(alert, "force_continue");
                          } finally {
                            setHoneypotBusyId(null);
                          }
                        }}
                        className="px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-strong)] text-[var(--text-primary)] hover:bg-[var(--bg-card)] text-[11px] font-medium disabled:opacity-50 transition"
                      >
                        {busy ? "处理中..." : "强制继续"}
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      onClick={() => onDismissSecurityAlert?.(alert.id)}
                      className="px-2.5 py-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[10.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                    >
                      知道了
                    </button>
                  )}
                  {onDismissSecurityAlert && needsAction && (
                    <button
                      type="button"
                      onClick={() => onDismissSecurityAlert(alert.id)}
                      className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                      title="暂时隐藏此提示"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}

      {/* Compact /btw Side-Channel Answer Card */}
      {btwBanner && (
        <div className="mb-2 px-3.5 py-2.5 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] text-xs space-y-1 shadow-lg">
          <div className="flex items-center justify-between gap-2">
            <span className="font-mono text-[11px] text-[var(--text-muted)] truncate">
              /btw · {btwBanner.question}
            </span>
            <button
              type="button"
              onClick={onDismissBtwBanner}
              className="p-0.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              title="关闭旁路回答"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
          <div className="text-[12px] text-[var(--text-primary)] leading-relaxed whitespace-pre-wrap max-h-36 overflow-y-auto">
            {btwBanner.answer}
          </div>
        </div>
      )}

      {/* Uploaded Attachment Cards — strictly ABOVE the Composer card (Figure 2 style) */}
      {attachedFiles.length > 0 && (
        <div className="mb-2 flex flex-wrap items-center gap-2 max-h-[124px] overflow-y-auto pt-1">
          {attachedFiles.map((f) => {
            const hoverTip = [
              f.name,
              formatFileSize(f.size_bytes),
              f.pages ? `${f.pages} 页` : null,
              f.char_count ? `${f.char_count} 字符` : null,
              f.preview ? `预览: ${f.preview}` : null,
            ]
              .filter(Boolean)
              .join(" · ");
            return (
              <div
                key={f.path}
                title={hoverTip}
                onClick={() => {
                  if (f.status !== "uploading") {
                    onPreviewAttachment?.(f.path);
                  }
                }}
                className="group relative inline-flex items-center gap-2.5 pl-2 pr-3.5 py-2 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] transition cursor-pointer max-w-[260px]"
              >
                <div className="w-9 h-9 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-center shrink-0">
                  {renderAttachmentBadgeIcon(f.name, f.file_type)}
                </div>
                <div className="min-w-0 flex flex-col leading-tight">
                  <span className="text-[12.5px] font-semibold text-[var(--text-primary)] truncate">
                    {truncateMiddle(f.name, 26)}
                  </span>
                  <span className="text-[11px] text-[var(--text-muted)] mt-0.5 truncate">
                    {f.status === "uploading"
                      ? "上传中..."
                      : formatFileSize(f.size_bytes)}
                  </span>
                </div>
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    setAttachedFiles((prev) => prev.filter((x) => x.path !== f.path));
                  }}
                  className="absolute -top-1.5 -right-1.5 w-4 h-4 rounded-full bg-[var(--bg-popover)] border border-[var(--border-strong)] text-[var(--text-muted)] hover:text-[var(--text-primary)] opacity-0 group-hover:opacity-100 flex items-center justify-center transition shadow"
                  title="移出本轮附件队列（保留工作区原文件）"
                >
                  <X className="w-2.5 h-2.5" />
                </button>
              </div>
            );
          })}
        </div>
      )}

      {/* Fig 8 (Antigravity): Queued Messages Panel docked right above Composer */}
      {(queuedMessages.length > 0 || (running && pendingInjections.length > 0)) && (
        <div className="mb-2 rounded-2xl bg-[var(--bg-composer)] border border-[var(--border-subtle)] overflow-hidden shadow-sm animate-popover-in">
          <button
            type="button"
            onClick={() => setQueuePanelOpen((v) => !v)}
            className="w-full px-3.5 py-2 flex items-center justify-between gap-2 text-left hover:bg-white/[0.02] transition"
          >
            <span className="inline-flex items-center gap-2 text-[12px] text-[var(--text-secondary)]">
              <span className="font-medium text-[var(--text-primary)]">排队消息</span>
              <span className="w-4 h-4 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[10px] font-mono text-[var(--text-primary)] inline-flex items-center justify-center">
                {queuedMessages.length + (running ? pendingInjections.length : 0)}
              </span>
              <span className="text-[11.5px] text-[var(--text-muted)]">
                智能体完成工作后发送
              </span>
            </span>
            <ChevronDown
              className={`w-3.5 h-3.5 text-[var(--text-muted)] transition-transform ${
                queuePanelOpen ? "" : "-rotate-90"
              }`}
            />
          </button>
          {queuePanelOpen && (
            <div className="px-3.5 pb-2.5 space-y-1.5 border-t border-[var(--border-subtle)] pt-2">
              {pendingInjections.map((inj, idx) => (
                <div
                  key={`inj_${idx}`}
                  className="flex items-center justify-between gap-2 text-[12.5px] text-[var(--text-secondary)]"
                >
                  <span className="truncate flex-1">{inj.content}</span>
                  <span className="text-[10.5px] font-mono text-[var(--text-muted)] shrink-0">
                    已插入 · 待吸收
                  </span>
                </div>
              ))}
              {queuedMessages.map((qItem) => {
                const isEditing = editingQueueId === qItem.id;
                return (
                  <div
                    key={qItem.id}
                    className="group flex items-center justify-between gap-2 text-[12.5px] text-[var(--text-primary)]"
                  >
                    {isEditing ? (
                      <div className="flex-1 flex items-center gap-1.5">
                        <input
                          autoFocus
                          value={editingQueueDraft}
                          onChange={(e) => setEditingQueueDraft(e.target.value)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter" && editingQueueDraft.trim()) {
                              setQueuedMessages((prev) =>
                                prev.map((it) =>
                                  it.id === qItem.id
                                    ? { ...it, text: editingQueueDraft.trim() }
                                    : it,
                                ),
                              );
                              setEditingQueueId(null);
                            } else if (e.key === "Escape") {
                              setEditingQueueId(null);
                            }
                          }}
                          className="flex-1 px-2.5 py-1 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-strong)] text-[12px] text-[var(--text-primary)] outline-none"
                        />
                        <button
                          type="button"
                          onClick={() => {
                            if (editingQueueDraft.trim()) {
                              setQueuedMessages((prev) =>
                                prev.map((it) =>
                                  it.id === qItem.id
                                    ? { ...it, text: editingQueueDraft.trim() }
                                    : it,
                                ),
                              );
                            }
                            setEditingQueueId(null);
                          }}
                          className="px-2 py-0.5 rounded-md bg-[var(--bg-card)] text-[11px] text-[var(--text-primary)]"
                        >
                          保存
                        </button>
                      </div>
                    ) : (
                      <>
                        <span className="truncate flex-1">{qItem.text}</span>
                        <div className="flex items-center gap-1 shrink-0 text-[var(--text-muted)]">
                          {onInjectMessage && (
                            <button
                              type="button"
                              onClick={() => {
                                setQueuedMessages((prev) =>
                                  prev.filter((it) => it.id !== qItem.id),
                                );
                                onInjectMessage(qItem.text);
                              }}
                              className="p-1 rounded-md hover:bg-[var(--bg-card)] hover:text-[var(--text-primary)] transition"
                              title="立即插入到当前运行任务"
                            >
                              <ArrowRight className="w-3.5 h-3.5" />
                            </button>
                          )}
                          <button
                            type="button"
                            onClick={() => {
                              setEditingQueueId(qItem.id);
                              setEditingQueueDraft(qItem.text);
                            }}
                            className="p-1 rounded-md hover:bg-[var(--bg-card)] hover:text-[var(--text-primary)] transition"
                            title="编辑排队消息"
                          >
                            <Pencil className="w-3.5 h-3.5" />
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              setQueuedMessages((prev) =>
                                prev.filter((it) => it.id !== qItem.id),
                              )
                            }
                            className="p-1 rounded-md hover:bg-[var(--bg-card)] hover:text-rose-400 transition"
                            title="删除排队消息"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}

      {/* Video 2 (Codex): Goal Mode Docked Status Strip & Inline Editor */}
      {goalAutoActive && (
        <div className="mx-1 rounded-t-2xl bg-[var(--bg-card)]/90 border border-b-0 border-[var(--border-subtle)] px-3.5 py-2 space-y-2 animate-popover-in">
          <div className="flex items-center justify-between gap-2 text-[12px]">
            <div className="flex items-center gap-2 min-w-0">
              {goalPaused ? (
                <PauseCircle className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0 stroke-[1.75]" />
              ) : (
                <span className="w-3.5 h-3.5 rounded-full border-[1.75px] border-[var(--text-secondary)] border-t-transparent animate-spin shrink-0" />
              )}
              <span className="font-medium text-[var(--text-secondary)] shrink-0">
                {goalPaused ? "已暂停的目标" : "进行中的目标"}
              </span>
              <span className="truncate text-[var(--text-primary)]">
                {goal.trim() || "未设置具体目标"}
              </span>
              <span className="font-mono text-[11px] text-[var(--text-muted)] shrink-0">
                · {goalElapsedSecs}s
              </span>
            </div>
            <div className="flex items-center gap-1 shrink-0 text-[var(--text-muted)]">
              <button
                type="button"
                onClick={() => {
                  onGoalChange("");
                  onToggleGoalMode?.(false);
                  setGoalEditorOpen(false);
                }}
                className="p-1 rounded-md hover:bg-[var(--bg-canvas)] hover:text-[var(--text-primary)] transition"
                title="清除目标"
              >
                <Trash2 className="w-3.5 h-3.5 stroke-[1.75]" />
              </button>
              <button
                type="button"
                onClick={() => setGoalPaused((v) => !v)}
                className="p-1 rounded-md hover:bg-[var(--bg-canvas)] hover:text-[var(--text-primary)] transition"
                title={goalPaused ? "继续目标" : "暂停目标"}
              >
                {goalPaused ? (
                  <PlayCircle className="w-3.5 h-3.5 stroke-[1.75]" />
                ) : (
                  <PauseCircle className="w-3.5 h-3.5 stroke-[1.75]" />
                )}
              </button>
              <button
                type="button"
                onClick={() => {
                  setGoalPrevSaved(goal);
                  setGoalEditorDraft(goal);
                  setGoalEditorOpen((v) => !v);
                }}
                className={`p-1 rounded-md transition ${
                  goalEditorOpen
                    ? "bg-[var(--bg-canvas)] text-[var(--text-primary)]"
                    : "hover:bg-[var(--bg-canvas)] hover:text-[var(--text-primary)]"
                }`}
                title="编辑目标"
              >
                <Pencil className="w-3.5 h-3.5 stroke-[1.75]" />
              </button>
            </div>
          </div>

          {goalEditorOpen && (
            <div className="rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-2.5 space-y-2">
              <div className="flex items-center justify-between gap-2 text-[11px] text-[var(--text-muted)]">
                <span className="inline-flex items-center gap-1.5 font-medium text-[var(--text-primary)]">
                  <Target className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                  <span>编辑目标</span>
                  {goalJustUpdated && (
                    <span className="text-[10.5px] font-normal text-[var(--text-muted)]">
                      · 刚刚更新
                    </span>
                  )}
                </span>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => setGoalEditorDraft(goalPrevSaved)}
                    className="p-1 rounded-md hover:bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                    title="撤销更改"
                  >
                    <RotateCcw className="w-3 h-3" />
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      const next = goalEditorDraft.trim();
                      onGoalChange(next);
                      setGoalPrevSaved(next);
                      setGoalJustUpdated(true);
                      window.setTimeout(() => setGoalJustUpdated(false), 2500);
                      setGoalEditorOpen(false);
                    }}
                    className="px-2.5 py-0.5 rounded-md bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[11px] font-medium"
                  >
                    保存
                  </button>
                  <button
                    type="button"
                    onClick={() => setGoalEditorOpen(false)}
                    className="p-1 rounded-md hover:bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    title="关闭编辑"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
              </div>
              <textarea
                autoFocus
                rows={3}
                value={goalEditorDraft}
                onChange={(e) => setGoalEditorDraft(e.target.value)}
                placeholder="描述自主推进的验收目标（例如：验证靶标权限绕过并输出 PoC 证据）..."
                className="w-full resize-none bg-transparent text-[12.5px] leading-relaxed text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none"
              />
            </div>
          )}
        </div>
      )}

      {/* Main Composer Card (native Chromium WebView2 HTML5 drag-drop with `+ 复制` cursor + folder support) */}
      <div
        data-drop-zone="composer"
        onDragEnter={(e) => {
          if (isExternalFileDrag(e.dataTransfer)) {
            e.preventDefault();
            dragDepthRef.current += 1;
            setIsDragOver(true);
          }
        }}
        onDragOver={(e) => {
          if (isExternalFileDrag(e.dataTransfer)) {
            e.preventDefault();
            if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
            if (!isDragOver) setIsDragOver(true);
          }
        }}
        onDragLeave={(e) => {
          if (isExternalFileDrag(e.dataTransfer)) {
            dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
            if (dragDepthRef.current === 0) {
              setIsDragOver(false);
            }
          }
        }}
        onDrop={(e) => {
          if (isExternalFileDrag(e.dataTransfer)) {
            e.preventDefault();
            e.stopPropagation();
            dragDepthRef.current = 0;
            setIsDragOver(false);
            window.dispatchEvent(
              new CustomEvent("handler:native-drag-state", {
                detail: { active: false, overFilesZone: false, count: 0 },
              }),
            );
            void extractFilesFromDataTransfer(e.dataTransfer).then((dropped) => {
              if (dropped.length > 0) {
                void ingestBrowserFiles(dropped);
              }
            });
          }
        }}
        className="relative rounded-[20px] bg-[var(--bg-composer)] border border-[var(--border-strong)] focus-within:border-white/[0.18] transition-colors duration-200 shadow-[0_6px_24px_rgba(0,0,0,0.22)]"
      >

        {/* Top 3-Capsule Binding Bar (Quiet warm-charcoal header strip matching reference composer) */}
        <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 pt-2 pb-1.5 rounded-t-[20px] bg-transparent border-b border-[var(--divider-hairline)]">
          <div className="flex flex-wrap items-center gap-1.5">
            {/* Capsule 1: Fig 11 Claude-style Monochrome Host Switcher (`云主机` / `本地设备`) */}
            <div className="relative">
              {(() => {
                const isCloudHost =
                  Boolean(activeHost?.id?.startsWith("ssh_")) ||
                  activeHost?.kind === "ssh";
                const cloudHosts = hostEnvironments.filter(
                  (h) => h.id.startsWith("ssh_") || h.kind === "ssh",
                );
                const localHosts = hostEnvironments.filter(
                  (h) => !h.id.startsWith("ssh_") && h.kind !== "ssh",
                );
                return (
                  <>
                    <button
                      ref={hostBtnRef}
                      type="button"
                      onClick={() => {
                        setHostMenuOpen((v) => !v);
                        setWsMenuOpen(false);
                      }}
                      className={`inline-flex items-center gap-1.5 px-3 py-1 rounded-full border text-[11.5px] font-medium transition-colors ${
                        hostMenuOpen
                          ? "bg-[var(--bg-card)] border-[var(--border-strong)] text-[var(--text-primary)]"
                          : "bg-[var(--bg-pill-hover)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:bg-[var(--bg-pill-selected)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      {isCloudHost ? (
                        <Cloud className="w-3.5 h-3.5 text-[var(--text-secondary)] stroke-[1.75]" />
                      ) : (
                        <span className="relative inline-flex items-center">
                          <Laptop className="w-3.5 h-3.5 text-[var(--text-secondary)] stroke-[1.75]" />
                          <span className="w-1.5 h-1.5 rounded-full bg-emerald-400 absolute -bottom-0.5 -right-0.5 ring-1 ring-[var(--bg-composer)]" />
                        </span>
                      )}
                      <span className="max-w-[140px] truncate">
                        {activeHost?.label ?? "本地设备"}
                      </span>
                    </button>

                    <PortalPopover
                      open={hostMenuOpen}
                      anchorRef={hostBtnRef}
                      onClose={() => setHostMenuOpen(false)}
                      placement="top-start"
                      offset={8}
                      className="w-60 max-h-72 overflow-y-auto rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-2 space-y-2"
                    >
                      {cloudHosts.length > 0 && (
                        <div className="space-y-0.5">
                          <div className="px-2.5 pt-0.5 pb-1 text-[11px] font-medium text-[var(--text-muted)]">
                            云主机
                          </div>
                          {cloudHosts.map((env) => {
                            const active = env.id === activeHost?.id;
                            return (
                              <button
                                key={env.id}
                                type="button"
                                onClick={() => {
                                  onSelectHostEnv(env.id);
                                  setHostMenuOpen(false);
                                }}
                                className={`w-full flex items-center justify-between gap-2 px-2.5 py-2 rounded-xl text-[13px] transition ${
                                  active
                                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-semibold"
                                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70 hover:text-[var(--text-primary)]"
                                }`}
                              >
                                <span className="inline-flex items-center gap-2.5 min-w-0">
                                  <Cloud className="w-4 h-4 text-[var(--text-secondary)] shrink-0 stroke-[1.75]" />
                                  <span className="truncate">{env.label}</span>
                                </span>
                                {active && <Check className="w-4 h-4 text-[var(--text-primary)] shrink-0" />}
                              </button>
                            );
                          })}
                        </div>
                      )}
                      {localHosts.length > 0 && (
                        <div className="space-y-0.5">
                          <div className="px-2.5 pt-0.5 pb-1 text-[11px] font-medium text-[var(--text-muted)]">
                            本地设备
                          </div>
                          {localHosts.map((env) => {
                            const active = env.id === activeHost?.id;
                            return (
                              <button
                                key={env.id}
                                type="button"
                                onClick={() => {
                                  onSelectHostEnv(env.id);
                                  setHostMenuOpen(false);
                                }}
                                className={`w-full flex items-center justify-between gap-2 px-2.5 py-2 rounded-xl text-[13px] transition ${
                                  active
                                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-semibold"
                                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70 hover:text-[var(--text-primary)]"
                                }`}
                              >
                                <span className="inline-flex items-center gap-2.5 min-w-0">
                                  <span className="relative inline-flex items-center shrink-0">
                                    <Laptop className="w-4 h-4 text-[var(--text-secondary)] stroke-[1.75]" />
                                    <span className="w-1.5 h-1.5 rounded-full bg-emerald-400 absolute -bottom-0.5 -right-0.5 ring-1 ring-[var(--bg-popover)]" />
                                  </span>
                                  <span className="truncate">{env.label}</span>
                                </span>
                                {active && <Check className="w-4 h-4 text-[var(--text-primary)] shrink-0" />}
                              </button>
                            );
                          })}
                        </div>
                      )}
                    </PortalPopover>
                  </>
                );
              })()}
            </div>

            {/* Capsule 2: Fig 12 Claude-style Monochrome Project Switcher (`项目`) */}
            <div className="relative">
              <button
                ref={wsBtnRef}
                type="button"
                onClick={() => {
                  setWsMenuOpen((v) => !v);
                  setHostMenuOpen(false);
                }}
                className={`inline-flex items-center gap-1.5 px-3 py-1 rounded-full border text-[11.5px] font-medium transition-colors ${
                  wsMenuOpen
                    ? "bg-[var(--bg-card)] border-[var(--border-strong)] text-[var(--text-primary)]"
                    : "bg-[var(--bg-pill-hover)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:bg-[var(--bg-pill-selected)] hover:text-[var(--text-primary)]"
                }`}
              >
                <Layers className="w-3.5 h-3.5 text-[var(--text-muted)] stroke-[1.75]" />
                <span className="max-w-[180px] truncate">
                  {activeWs ? activeWs.display_name || activeWs.slug : "选择项目"}
                </span>
              </button>

              <PortalPopover
                open={wsMenuOpen}
                anchorRef={wsBtnRef}
                onClose={() => setWsMenuOpen(false)}
                placement="top-start"
                offset={8}
                className="w-64 max-h-72 overflow-y-auto rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-2 space-y-0.5"
              >
                <div className="px-2.5 pt-0.5 pb-1 text-[11px] font-medium text-[var(--text-muted)]">
                  项目
                </div>
                <button
                  type="button"
                  onClick={() => {
                    onSelectWorkspace("");
                    setWsMenuOpen(false);
                  }}
                  className={`w-full flex items-center justify-between gap-2 px-2.5 py-2 rounded-xl text-[13px] transition ${
                    !selectedWorkspace
                      ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-semibold"
                      : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70 hover:text-[var(--text-primary)]"
                  }`}
                >
                  <span className="inline-flex items-center gap-2 min-w-0">
                    <Layers className="w-4 h-4 text-[var(--text-muted)] shrink-0 stroke-[1.75]" />
                    <span className="truncate">默认独立会话 ({defaultWorkDir})</span>
                  </span>
                  {!selectedWorkspace && <Check className="w-4 h-4 text-[var(--text-primary)] shrink-0" />}
                </button>
                {workspaces.map((ws) => {
                  const active = ws.path === selectedWorkspace;
                  return (
                    <button
                      key={ws.path}
                      type="button"
                      onClick={() => {
                        onSelectWorkspace(ws.path);
                        setWsMenuOpen(false);
                      }}
                      className={`w-full flex items-center justify-between gap-2 px-2.5 py-2 rounded-xl text-[13px] transition ${
                        active
                          ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-semibold"
                          : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70 hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <span className="inline-flex items-center gap-2 min-w-0">
                        <Layers className="w-4 h-4 text-[var(--text-secondary)] shrink-0 stroke-[1.75]" />
                        <span className="truncate">{ws.display_name || ws.slug}</span>
                      </span>
                      {active && <Check className="w-4 h-4 text-[var(--text-primary)] shrink-0" />}
                    </button>
                  );
                })}
              </PortalPopover>
            </div>

            {/* Capsule 3: Air-Gap Egress Lock */}
            <button
              type="button"
              onClick={onToggleEgressLock}
              className={`inline-flex items-center gap-1 px-3 py-1 rounded-full border text-[11px] font-medium transition ${
                egressLocked
                  ? "bg-emerald-500/12 border-emerald-500/35 text-emerald-300"
                  : "bg-sky-500/12 border-sky-500/35 text-sky-300"
              }`}
              title="切换物理断网/联网外发策略"
            >
              {egressLocked ? (
                <>
                  <Lock className="w-3 h-3" /> 断网锁
                </>
              ) : (
                <>
                  <Globe className="w-3 h-3" /> 允许外连
                </>
              )}
            </button>
          </div>
        </div>

        {/* Active Status Chips: Mentioned Skills / Plan-First / Mounted MCPs */}
        {(mentionedSkills.length > 0 || planFirstActive || mountedMcpServers.length > 0) && (
          <div className="flex flex-wrap gap-1.5 px-3.5 pt-2">
            {planFirstActive && (
              <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-sky-500/15 border border-sky-500/35 text-[11px] font-mono text-sky-300">
                <ListChecks className="w-3 h-3" />
                <span>/plan 分步计划优先</span>
                {onClearPlanFirst && (
                  <button
                    type="button"
                    onClick={onClearPlanFirst}
                    className="hover:text-white"
                    title="取消 Plan-First 模式"
                  >
                    <X className="w-3 h-3" />
                  </button>
                )}
              </span>
            )}
            {mountedMcpServers.map((srv) => (
              <span
                key={`mcp_${srv}`}
                className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-emerald-500/12 border border-emerald-500/30 text-[11px] font-mono text-emerald-300"
                title={`已通过 /mcp 挂载 ${srv}（点击 × 移除）`}
              >
                <Plug className="w-3 h-3" />
                <span>@{srv}</span>
                {onUnmountMcpServer && (
                  <button
                    type="button"
                    onClick={() => void onUnmountMcpServer(srv)}
                    className="hover:text-white transition"
                    title={`卸载 MCP: ${srv}`}
                  >
                    <X className="w-3 h-3" />
                  </button>
                )}
              </span>
            ))}
            {mentionedSkills.map((sk) => (
              <span
                key={sk.raw}
                className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-[11px] font-mono text-emerald-300"
              >
                <Sparkles className="w-3 h-3" />
                <span>@{sk.label}</span>
                <button
                  type="button"
                  onClick={() => onPromptChange(prompt.replace(sk.raw, "").replace(/\s{2,}/g, " ").trimStart())}
                  className="hover:text-white"
                  title="移除技能引用"
                >
                  <X className="w-3 h-3" />
                </button>
              </span>
            ))}
          </div>
        )}

        {modeSwitchNotice && (
          <div className="mx-3.5 mt-2 px-3 py-1 rounded-xl bg-amber-500/12 border border-amber-500/35 text-[11px] text-amber-200 flex items-center justify-between gap-2">
            <span>{modeSwitchNotice}</span>
            <button type="button" onClick={() => setModeSwitchNotice(null)} className="text-[10px] underline">
              知道了
            </button>
          </div>
        )}

        {/* Composer Input Body (wraps textarea + bottom bar; Figure 2 dashed drop zone covers exactly this area!) */}
        <div className="relative rounded-b-[22px]">
          {isDragOver && (
            <div className="absolute inset-0 z-40 rounded-[20px] bg-[var(--bg-composer)]/90 border-2 border-dashed border-zinc-400/75 flex items-center justify-center pointer-events-none">
              <span className="text-[13px] font-medium text-[var(--text-primary)] tracking-wide">
                松开以添加到对话
              </span>
            </div>
          )}

        {/* Textarea */}
        <div className="px-4 pt-2.5 pb-1">
          {showLocalVramGuard && (
            <div className="mb-2 flex items-center gap-2 px-3 py-1.5 rounded-xl bg-amber-500/12 border border-amber-500/35 text-[11px] text-amber-200">
              <AlertTriangle className="w-3.5 h-3.5 text-amber-400 shrink-0" />
              <span>
                已选择 {contextBudget} 上下文且当前为本地 Strata 模型，执行时将自动按模型 max_ctx 软钳位以防显存溢出（云端长上下文模型全额放行）。
              </span>
            </div>
          )}
          {/* Textarea with Fig 7 Claude-style Blue `/command` Highlight Backdrop */}
          <div className="relative">
            {slashHighlightParts && (
              <div
                ref={highlightOverlayRef}
                aria-hidden="true"
                className="pointer-events-none absolute inset-0 whitespace-pre-wrap break-words text-sm leading-relaxed select-none overflow-hidden"
              >
                <span>{slashHighlightParts.lead}</span>
                <span className="text-[#6c8bb8]">{slashHighlightParts.slash}</span>
                <span className="text-[#4f8ff7] font-medium">{slashHighlightParts.cmd}</span>
                <span className="text-[var(--text-primary)]">{slashHighlightParts.rest}</span>
              </div>
            )}
            <textarea
              ref={textareaRef}
              rows={compact ? 2 : 3}
              value={prompt}
              onChange={(e) => onPromptChange(e.target.value)}
              onScroll={(e) => {
                if (highlightOverlayRef.current) {
                  highlightOverlayRef.current.scrollTop = e.currentTarget.scrollTop;
                }
              }}
              onPaste={(e) => void handlePasteClipboard(e)}
              onKeyDown={(e) => {
                if (slashResults && slashResults.flat.length > 0) {
                  if (e.key === "ArrowRight" && slashResults.mcpStage === "entry") {
                    e.preventDefault();
                    setMcpStatusExpanded(true);
                    return;
                  }
                  if (e.key === "ArrowDown") {
                    e.preventDefault();
                    setSlashActiveIndex((prev) => (prev + 1) % slashResults.flat.length);
                    return;
                  }
                  if (e.key === "ArrowUp") {
                    e.preventDefault();
                    setSlashActiveIndex(
                      (prev) =>
                        (prev - 1 + slashResults.flat.length) % slashResults.flat.length,
                    );
                    return;
                  }
                  if (e.key === "Tab") {
                    e.preventDefault();
                    const item =
                      slashResults.flat[
                        Math.min(slashActiveIndex, slashResults.flat.length - 1)
                      ];
                    if (item) handleSelectSlashItem(item, true);
                    return;
                  }
                  if (e.key === "Enter" && !e.shiftKey) {
                    e.preventDefault();
                    const item =
                      slashResults.flat[
                        Math.min(slashActiveIndex, slashResults.flat.length - 1)
                      ];
                    if (item) handleSelectSlashItem(item, false);
                    return;
                  }
                  if (e.key === "Escape") {
                    e.preventDefault();
                    setSlashDismissed(true);
                    return;
                  }
                }

                if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault();
                  if (running) {
                    const trimmed = prompt.trim();
                    if (/^\/(find-skill|context|btw|compact|mcp|report)\b/i.test(trimmed)) {
                      tryHandleDirectSlashSubmission(prompt);
                    } else if (trimmed) {
                      setQueuedMessages((prev) => [
                        ...prev,
                        { id: `q_${Date.now()}_${Math.random().toString(16).slice(2, 6)}`, text: trimmed },
                      ]);
                      setLocalPrompt("");
                      onExternalPromptChange("");
                    }
                  } else if (prompt.trim() || attachedFiles.length > 0) {
                    handleSendWithAttachments();
                  }
                }
              }}
              placeholder={
                running
                  ? "随时提问、回车排队发送（可一键 → 插入），或 /btw 旁路提问..."
                  : "输入研究目标、/ 打开统一命令与技能面板、@ 引用图谱节点或 bash: 执行命令..."
              }
              className={`relative z-10 w-full resize-none bg-transparent text-sm placeholder:text-[var(--text-muted)] outline-none leading-relaxed ${
                slashHighlightParts
                  ? "text-transparent caret-[var(--text-primary)]"
                  : "text-[var(--text-primary)]"
              }`}
            />
          </div>
        </div>

        {/* Bottom Controls: `+` (Upload File Popover) + Unified Model Capsule + Prompt Profile + Right Actions */}
        <div className="relative flex flex-wrap items-center justify-between gap-x-2 gap-y-2 px-3.5 pb-3 pt-1">
          <div className="flex items-center gap-1.5 relative min-w-0 flex-1">
            {/* + Button -> Clean Upload File Popover (PortalPopover, never clipped) */}
            <div className="relative shrink-0">
              <button
                ref={plusBtnRef}
                type="button"
                onClick={() => {
                  setPlusMenuOpen((v) => !v);
                  setConfigMenuOpen(false);
                }}
                className={`w-8 h-8 rounded-lg flex items-center justify-center transition ${
                  plusMenuOpen
                    ? "bg-[var(--bg-popover)] text-[var(--text-primary)]"
                    : "text-[var(--text-secondary)] hover:bg-white/[0.06] hover:text-[var(--text-primary)]"
                }`}
                title="上传文件"
              >
                <Plus className="w-4 h-4" />
              </button>

              <PortalPopover
                open={plusMenuOpen}
                anchorRef={plusBtnRef}
                onClose={() => setPlusMenuOpen(false)}
                placement="top-start"
                offset={10}
              >
                <div className="w-40 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-1.5">
                  <button
                    type="button"
                    onClick={() => {
                      setPlusMenuOpen(false);
                      void handleTriggerFileUpload();
                    }}
                    className="w-full flex items-center gap-2.5 px-3 py-2 rounded-xl text-[13px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                  >
                    <FileUp className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
                    <span>上传文件</span>
                  </button>
                </div>
              </PortalPopover>
            </div>

            {/* Unified Summary Capsule -> Portal Side-by-Side Flyout */}
            <div className="relative min-w-0 flex-1 flex items-center gap-1.5 overflow-hidden">
              <button
                ref={configCapsuleRef}
                type="button"
                onClick={() => {
                  setConfigMenuOpen((v) => !v);
                }}
                title={`${displayedModel} · ${modeOption.shortLabel} · ${effortOption.label} · ${contextBudget}`}
                className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs transition min-w-0 max-w-full overflow-hidden whitespace-nowrap ${
                  configMenuOpen
                    ? "bg-white/[0.08] text-[var(--text-primary)]"
                    : "text-[var(--text-secondary)] hover:bg-white/[0.05] hover:text-[var(--text-primary)]"
                }`}
              >
                <Atom className="w-3.5 h-3.5 text-[var(--text-primary)] shrink-0" />
                {!isUltraNarrowBar && (
                  <span className="font-mono text-[var(--text-primary)] min-w-0 flex-1 max-w-[160px] truncate">
                    {displayedModel}
                  </span>
                )}
                {!isCompactBar && (
                  <>
                    <span className="text-[var(--text-muted)] shrink-0">·</span>
                    <span className="shrink-0 whitespace-nowrap">{modeOption.shortLabel}</span>
                    <span className="text-[var(--text-muted)] shrink-0">·</span>
                    <span className="shrink-0 whitespace-nowrap">{effortOption.label}</span>
                    <span className="text-[var(--text-muted)] shrink-0">·</span>
                    <span className="font-mono shrink-0 whitespace-nowrap">{contextBudget}</span>
                  </>
                )}
              </button>

              <PortalPopover
                open={configMenuOpen}
                anchorRef={configCapsuleRef}
                onClose={() => setConfigMenuOpen(false)}
                placement="auto"
                offset={10}
                onResolvedDirection={setPopoverDir}
              >
                <div className="relative">
                  {/* Left Parameter Menu Card (fixed footprint so PortalPopover never jumps) */}
                  <div className="w-60 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-1.5 space-y-0.5">
                    <button
                      type="button"
                      onMouseEnter={() => scheduleCategory("mode")}
                      onClick={() => setActiveCat("mode")}
                      className={`w-full flex items-center justify-between px-3 py-2 rounded-full text-xs transition ${
                        activeCat === "mode"
                          ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium"
                          : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/60 hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <span>模式</span>
                      <span className="flex items-center gap-1 text-[var(--text-muted)]">
                        <span>{modeOption.label}</span>
                        <ChevronRight className="w-3.5 h-3.5" />
                      </span>
                    </button>

                    <button
                      type="button"
                      onMouseEnter={() => scheduleCategory("model")}
                      onClick={() => setActiveCat("model")}
                      className={`w-full flex items-center justify-between px-3 py-2 rounded-full text-xs transition ${
                        activeCat === "model"
                          ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium"
                          : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/60 hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <span>模型</span>
                      <span className="flex items-center gap-1 text-[var(--text-muted)] max-w-[140px]">
                        <span className="truncate font-mono">{displayedModel}</span>
                        <ChevronRight className="w-3.5 h-3.5 shrink-0" />
                      </span>
                    </button>

                    {showSubagentMenu && (
                      <button
                        type="button"
                        onMouseEnter={() => scheduleCategory("subagent")}
                        onClick={() => setActiveCat("subagent")}
                        className={`w-full flex items-center justify-between px-3 py-2 rounded-full text-xs transition ${
                          activeCat === "subagent"
                            ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium"
                            : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/60 hover:text-[var(--text-primary)]"
                        }`}
                      >
                        <span>子智能体</span>
                        <span className="flex items-center gap-1 text-[var(--text-muted)] max-w-[125px]">
                          <span className="truncate">
                            {subagent === "follow" ? "跟随主路由" : subagent}
                          </span>
                          <ChevronRight className="w-3.5 h-3.5 shrink-0" />
                        </span>
                      </button>
                    )}

                    <button
                      type="button"
                      onMouseEnter={() => scheduleCategory("effort")}
                      onClick={() => setActiveCat("effort")}
                      className={`w-full flex items-center justify-between px-3 py-2 rounded-full text-xs transition ${
                        activeCat === "effort"
                          ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium"
                          : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/60 hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <span>推理强度</span>
                      <span className="flex items-center gap-1 text-[var(--text-muted)]">
                        <span>{effortOption.label}</span>
                        <ChevronRight className="w-3.5 h-3.5" />
                      </span>
                    </button>

                    <button
                      type="button"
                      onMouseEnter={() => scheduleCategory("context")}
                      onClick={() => setActiveCat("context")}
                      className={`w-full flex items-center justify-between px-3 py-2 rounded-full text-xs transition ${
                        activeCat === "context"
                          ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium"
                          : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/60 hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <span>上下文</span>
                      <span className="flex items-center gap-1 text-[var(--text-muted)] font-mono">
                        <span>{contextBudget}</span>
                        <ChevronRight className="w-3.5 h-3.5" />
                      </span>
                    </button>
                  </div>

                  {/* Right Sub-Options Floating Capsule Card: Zero-Reflow Side-Sliding Submenu */}
                  <AnimatePresence>
                    {activeCat && (
                      <motion.div
                        key="composer-submenu-card"
                        initial={{ opacity: 0, x: -10 }}
                        animate={{ opacity: 1, x: 0 }}
                        exit={{ opacity: 0, x: -8 }}
                        transition={{
                          duration: 0.14,
                          ease: [0.22, 1, 0.36, 1],
                        }}
                        style={{
                          willChange: "transform, opacity",
                        }}
                        className={`absolute left-[calc(100%+8px)] ${
                          popoverDir === "up" ? "bottom-0" : "top-0"
                        } w-80 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-2 space-y-1.5 max-h-[min(360px,52vh)] overflow-y-auto`}
                      >
                        {activeCat === "mode" &&
                          MODE_OPTIONS.map((m) => {
                            const active = executionMode === m.id;
                            return (
                              <button
                                key={m.id}
                                type="button"
                                onClick={() => {
                                  if (executionMode !== m.id) {
                                    onChangeExecutionMode(m.id);
                                    if (running || compact) {
                                      setModeSwitchNotice(`已切换为「${m.label}」模式，将在下一轮对话生效（正在进行的工具步骤不受影响）。`);
                                    }
                                  }
                                  setConfigMenuOpen(false);
                                }}
                                className={`w-full flex items-center justify-between px-3 py-2 rounded-full text-xs transition ${
                                  active
                                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium"
                                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70 hover:text-[var(--text-primary)]"
                                }`}
                              >
                                <span className="flex items-center gap-2">
                                  {m.icon}
                                  <span>{m.label}</span>
                                </span>
                                {active && <Check className="w-3.5 h-3.5 shrink-0" />}
                              </button>
                            );
                          })}

                    {activeCat === "model" && (
                      <div className="space-y-2">
                        <div className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] sticky top-0 z-10">
                          <Search className="w-3 h-3 text-[var(--text-muted)] shrink-0" />
                          <input
                            value={modelSearch}
                            onChange={(e) => setModelSearch(e.target.value)}
                            placeholder="搜索供应商、路由组或模型..."
                            className="w-full bg-transparent text-[11px] text-[var(--text-primary)] outline-none"
                          />
                        </div>

                        {groupedModels.map((sec) => (
                          <div key={sec.id} className="space-y-0.5">
                            <div className="flex items-center justify-between px-2 pt-1 pb-0.5 text-[10px] font-semibold text-[var(--text-muted)] uppercase tracking-wider">
                              <span className="flex items-center gap-1.5">
                                <ProviderBrandIcon id={sec.iconId} size={14} />
                                <span>{sec.title}</span>
                              </span>
                              <span className="font-mono">{sec.badge}</span>
                            </div>
                            {sec.items.map((choice) => {
                              const active = displayedModel === choice.label;
                              return (
                                <button
                                  key={choice.key}
                                  type="button"
                                  onClick={() => {
                                    onChangeGroup(choice.group);
                                    onChangeModelLabel(choice.label);
                                    setConfigMenuOpen(false);
                                  }}
                                  className={`w-full flex items-center justify-between px-3 py-1.5 rounded-full text-xs transition ${
                                    active
                                      ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                                      : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70 hover:text-[var(--text-primary)]"
                                  }`}
                                >
                                  <span className="flex items-center gap-2 min-w-0">
                                    <span className="truncate font-mono text-[11px]">
                                      {choice.label}
                                    </span>
                                  </span>
                                  <span className="flex items-center gap-1.5 shrink-0">
                                    <span className="text-[10px] text-[var(--text-muted)]">
                                      {choice.tag}
                                    </span>
                                    {active && <Check className="w-3.5 h-3.5" />}
                                  </span>
                                </button>
                              );
                            })}
                          </div>
                        ))}
                      </div>
                    )}

                    {activeCat === "subagent" && (
                      <div className="space-y-2">
                        <div className="flex items-center gap-1.5 px-2.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] sticky top-0 z-10">
                          <Search className="w-3 h-3 text-[var(--text-muted)] shrink-0" />
                          <input
                            value={subagentSearch}
                            onChange={(e) => setSubagentSearch(e.target.value)}
                            placeholder="搜索外部 Agent 或路由模型..."
                            className="w-full bg-transparent text-[11px] text-[var(--text-primary)] outline-none"
                          />
                        </div>

                        <button
                          type="button"
                          onClick={() => {
                            onChangeSubagent("follow");
                            setConfigMenuOpen(false);
                          }}
                          className={`w-full flex items-center justify-between px-3 py-2 rounded-full text-xs transition ${
                            subagent === "follow"
                              ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium"
                              : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70"
                          }`}
                        >
                          <span>跟随主路由</span>
                          {subagent === "follow" && (
                            <Check className="w-3.5 h-3.5" />
                          )}
                        </button>

                        <div className="px-2 pt-1 text-[10px] font-semibold text-[var(--text-muted)]">
                          专业与自定义子智能体（与「智能体」中心同步）
                        </div>
                        {syncedSubagentItems
                          .filter(
                            (p) =>
                              !subagentSearch.trim() ||
                              `${p.label} ${p.id} ${p.description}`
                                .toLowerCase()
                                .includes(subagentSearch.trim().toLowerCase()),
                          )
                          .map((p) => {
                            const active = subagent === p.id;
                            return (
                              <button
                                key={p.id}
                                type="button"
                                onClick={() => {
                                  onChangeSubagent(p.id);
                                  setConfigMenuOpen(false);
                                }}
                                title={p.description}
                                className={`w-full flex items-center justify-between gap-2 px-3 py-1.5 rounded-full text-xs transition ${
                                  active
                                    ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70"
                                }`}
                              >
                                <span className="flex items-center gap-2 min-w-0">
                                  {p.icon ? (
                                    <AgentRoleLogo slug={p.id} icon={p.icon} size="sm" />
                                  ) : (
                                    <SubagentGlyphIcon kind={p.id} size={18} />
                                  )}
                                  <span className="truncate">{p.label}</span>
                                </span>
                                <span className="flex items-center gap-1.5 shrink-0">
                                  {p.isCustom && (
                                    <span className="text-[9.5px] px-1.5 py-0.2 rounded-full bg-emerald-500/15 text-emerald-300">
                                      自定义
                                    </span>
                                  )}
                                  {p.mcpCount > 0 && (
                                    <span className="text-[9.5px] font-mono text-[var(--text-muted)]">
                                      MCP {p.mcpCount}
                                    </span>
                                  )}
                                  {active && <Check className="w-3.5 h-3.5 shrink-0" />}
                                </span>
                              </button>
                            );
                          })}

                        {executionMode === "swarm" ? (
                          <>
                            <div className="px-2 pt-1 text-[10px] font-semibold text-[var(--text-muted)]">
                              已接入外部 CLI Agent（仅集群 Cluster 模式可用）
                            </div>
                            {externalAgents
                              .filter(
                                (a) =>
                                  a.enabled &&
                                  (!subagentSearch.trim() ||
                                    `${a.label} ${a.id}`
                                      .toLowerCase()
                                      .includes(subagentSearch.trim().toLowerCase())),
                              )
                              .map((a) => {
                                const active = subagent === a.id;
                                return (
                                  <button
                                    key={a.id}
                                    type="button"
                                    onClick={() => {
                                      onChangeSubagent(a.id);
                                      setConfigMenuOpen(false);
                                    }}
                                    className={`w-full flex items-center justify-between px-3 py-1.5 rounded-full text-xs transition ${
                                      active
                                        ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                                        : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70"
                                    }`}
                                  >
                                    <span className="flex items-center gap-2 min-w-0">
                                      <AgentBrandIcon id={a.id} size={18} />
                                      <span className="truncate">{a.label}</span>
                                      {a.installed && (
                                        <span className="px-1.5 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 text-[9px] font-mono shrink-0">
                                          CLI
                                        </span>
                                      )}
                                    </span>
                                    {active && <Check className="w-3.5 h-3.5 shrink-0" />}
                                  </button>
                                );
                              })}
                          </>
                        ) : (
                          <div className="px-2.5 py-1.5 rounded-xl bg-[var(--bg-card)]/50 border border-[var(--border-subtle)] text-[10px] text-[var(--text-muted)]">
                            外部 CLI Agent 仅在「集群 (Cluster)」模式开放；子智能体默认跟随主模型，仅当主模型选择 Handler 路由组时启用士兵槽位。
                          </div>
                        )}

                        {groupedModels.map((sec) => (
                          <div key={`sub_${sec.id}`} className="space-y-0.5">
                            <div className="flex items-center justify-between px-2 pt-1 pb-0.5 text-[10px] font-semibold text-[var(--text-muted)]">
                              <span className="flex items-center gap-1.5">
                                <ProviderBrandIcon id={sec.iconId} size={14} />
                                <span>{sec.title}</span>
                              </span>
                            </div>
                            {sec.items
                              .filter(
                                (item) =>
                                  !subagentSearch.trim() ||
                                  item.label
                                    .toLowerCase()
                                    .includes(subagentSearch.trim().toLowerCase()),
                              )
                              .map((choice) => {
                                const active = subagent === choice.label;
                                return (
                                  <button
                                    key={`sub_${choice.key}`}
                                    type="button"
                                    onClick={() => {
                                      onChangeSubagent(choice.label);
                                      setConfigMenuOpen(false);
                                    }}
                                    className={`w-full flex items-center justify-between px-3 py-1.5 rounded-full text-xs transition ${
                                      active
                                        ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                                        : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70"
                                    }`}
                                  >
                                    <span className="truncate font-mono text-[11px]">
                                      {choice.label}
                                    </span>
                                    {active && <Check className="w-3.5 h-3.5 shrink-0" />}
                                  </button>
                                );
                              })}
                          </div>
                        ))}
                      </div>
                    )}

                    {activeCat === "effort" &&
                      EFFORT_OPTIONS.map((ef) => {
                        const active = reasoningEffort === ef.id;
                        return (
                          <button
                            key={ef.id}
                            type="button"
                            onClick={() => {
                              onChangeReasoningEffort(ef.id);
                              setConfigMenuOpen(false);
                            }}
                            className={`w-full flex items-center justify-between px-3 py-2 rounded-full text-xs transition ${
                              active
                                ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                                : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70"
                            }`}
                          >
                            <span className="flex items-center gap-2">
                              <Brain className="w-3.5 h-3.5" />
                              <span>
                                {ef.label} ({ef.budget})
                              </span>
                            </span>
                            {active && <Check className="w-3.5 h-3.5 shrink-0" />}
                          </button>
                        );
                      })}

                    {activeCat === "context" &&
                      CONTEXT_OPTIONS.map((ctx) => {
                        const active = contextBudget === ctx.id;
                        const isLong = ctx.id === "512K" || ctx.id === "1M";
                        return (
                          <button
                            key={ctx.id}
                            type="button"
                            onClick={() => {
                              onChangeContextBudget(ctx.id);
                              setConfigMenuOpen(false);
                            }}
                            className={`w-full flex items-center justify-between px-3 py-2 rounded-full text-xs font-mono transition ${
                              active
                                ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                                : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70"
                            }`}
                          >
                            <span className="flex items-center gap-2">
                              {isLong || ctx.id === "256K" ? (
                                <Layers className="w-3.5 h-3.5 text-sky-400" />
                              ) : (
                                <Gauge className="w-3.5 h-3.5" />
                              )}
                              <span>{ctx.id}</span>
                              <span className="font-sans text-[10px] text-[var(--text-muted)]">
                                {ctx.note}
                              </span>
                            </span>
                            {active && <Check className="w-3.5 h-3.5 shrink-0" />}
                          </button>
                        );
                      })}
                      </motion.div>
                    )}
                  </AnimatePresence>
                </div>
              </PortalPopover>
            </div>
          </div>

          {/* Right Side: Unified Single Context Progress Ring Popover + Monochrome Permission Mode + Queue/Stop/Send */}
          <div className="flex items-center gap-2 shrink-0">
            {showContextRing && (
            <div className="relative">
              <button
                ref={contextRingRef}
                type="button"
                onClick={() => setContextPopoverOpen((v) => !v)}
                className={`w-7 h-7 rounded-full flex items-center justify-center transition ${
                  contextPopoverOpen
                    ? "bg-[var(--bg-card)] ring-1 ring-[var(--border-strong)]"
                    : "hover:bg-white/[0.06]"
                }`}
                aria-label={`背景信息窗口 ${contextPercentLabel}`}
              >
                <svg className="w-[18px] h-[18px] -rotate-90" viewBox="0 0 24 24">
                  <circle
                    cx="12"
                    cy="12"
                    r="9.5"
                    fill="none"
                    stroke="rgba(161,161,161,0.24)"
                    strokeWidth="2.4"
                  />
                  <circle
                    cx="12"
                    cy="12"
                    r="9.5"
                    fill="none"
                    stroke={ringColor}
                    strokeWidth="2.4"
                    strokeLinecap="round"
                    strokeDasharray={ringCircumference}
                    strokeDashoffset={ringOffset}
                  />
                </svg>
              </button>

              {/* Single Unified Context Window Popover (eliminates Fig 2 & Fig 3 dual-popup clash) */}
              <PortalPopover
                open={contextPopoverOpen}
                anchorRef={contextRingRef}
                onClose={() => setContextPopoverOpen(false)}
                placement="top-end"
                offset={10}
                className="w-72 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-3.5 space-y-2.5 text-xs"
              >
                <div className="space-y-0.5">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[11px] text-[var(--text-muted)]">背景信息窗口</span>
                    <span className="font-mono text-[11px] text-[var(--text-secondary)]">
                      {contextPercentLabel} 已用（剩余 {Math.max(0, 100 - contextPercent)}%）
                    </span>
                  </div>
                  <div className="text-[12px] font-mono text-[var(--text-primary)]">
                    已用 {formatTok(effectiveUsedTokens)} 标记，共 {formatTok(effectiveMaxCtx)}
                  </div>
                </div>
                <div className="h-1.5 rounded-full bg-[var(--bg-canvas)] overflow-hidden">
                  <div
                    className="h-full rounded-full transition-all"
                    style={{
                      width: `${effectiveUsedTokens > 0 ? Math.max(3, contextPercent) : 0}%`,
                      backgroundColor: ringColor,
                    }}
                  />
                </div>
                {contextUsage && (
                  <>
                    <div className="grid grid-cols-3 gap-1.5 text-[10px] font-mono text-[var(--text-muted)]">
                      <div className="px-2 py-1 rounded-lg bg-[var(--bg-canvas)] min-w-0">
                        <div className="truncate">主模型</div>
                        <div className="text-[var(--text-primary)] truncate">
                          {formatTok(contextUsage.main_model_tokens)}
                        </div>
                      </div>
                      <div className="px-2 py-1 rounded-lg bg-[var(--bg-canvas)] min-w-0">
                        <div className="truncate">JEV</div>
                        <div className="text-[var(--text-primary)] truncate">
                          {formatTok(contextUsage.jev_tokens)}
                        </div>
                      </div>
                      <div className="px-2 py-1 rounded-lg bg-[var(--bg-canvas)] min-w-0">
                        <div className="truncate">MCP 摘要</div>
                        <div className="text-[var(--text-primary)] truncate">
                          {formatTok(contextUsage.mcp_tokens)}
                        </div>
                      </div>
                    </div>
                    <div className="flex items-center justify-between text-[10px] font-mono text-[var(--text-muted)] px-0.5">
                      <span>
                        累计消耗: {formatTok(contextUsage.cumulative_tokens ?? contextUsage.used_tokens)}
                      </span>
                      <span>
                        已折叠: {contextUsage.folded_message_count ?? 0} 条
                      </span>
                    </div>
                  </>
                )}
                <button
                  type="button"
                  disabled={!onCompactContext || compactingContext}
                  onClick={() => {
                    if (onCompactContext) {
                      void onCompactContext();
                    }
                  }}
                  className="w-full inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[11px] font-medium text-[var(--text-primary)] disabled:opacity-45 transition"
                >
                  <Minimize2 className="w-3 h-3" />
                  <span>{compactingContext ? "压缩中..." : "压缩上下文"}</span>
                </button>
              </PortalPopover>
            </div>
            )}

            {/* Fig 2 -> Fig 3: Monochrome Grey Claude-style Execution Permission Mode */}
            <div className="relative">
              {(() => {
                const curJev =
                  JEV_GUARD_OPTIONS.find((o) => o.id === jevGuardMode) ??
                  JEV_GUARD_OPTIONS[0];
                const isSessionOverride = jevGuardMode !== defaultJevGuardMode;
                return (
                  <>
                    <button
                      ref={jevBtnRef}
                      type="button"
                      onClick={() => setJevMenuOpen((v) => !v)}
                      className={`w-7 h-7 rounded-full border flex items-center justify-center transition text-[var(--text-secondary)] hover:text-[var(--text-primary)] ${
                        jevMenuOpen
                          ? "bg-[var(--bg-card)] border-[var(--border-strong)] text-[var(--text-primary)]"
                          : "bg-transparent border-[var(--border-subtle)] hover:border-[var(--border-strong)] hover:bg-white/[0.05]"
                      }`}
                      title={`执行权限模式：${curJev.label}（${isSessionOverride ? "当前会话覆盖" : "来自全局默认"}）· 轨 A 防幻觉核查强制开启`}
                    >
                      {curJev.icon}
                    </button>

                    <PortalPopover
                      open={jevMenuOpen}
                      anchorRef={jevBtnRef}
                      onClose={() => setJevMenuOpen(false)}
                      placement="top-end"
                      offset={8}
                      className="w-76 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-2 space-y-1 text-xs animate-none!"
                    >
                      <div className="flex items-center justify-between px-2.5 pt-1 pb-1.5 border-b border-[var(--border-subtle)]">
                        <span className="font-semibold text-[var(--text-primary)]">
                          执行权限模式
                        </span>
                        <span className="px-2 py-0.5 rounded-full text-[10px] font-mono bg-[var(--bg-card)] text-[var(--text-secondary)] border border-[var(--border-subtle)]">
                          {isSessionOverride ? "当前会话覆盖" : "来自全局默认"}
                        </span>
                      </div>
                      <div className="space-y-1 py-0.5">
                        {JEV_GUARD_OPTIONS.map((opt) => {
                          const active = jevGuardMode === opt.id;
                          return (
                            <button
                              key={opt.id}
                              type="button"
                              onClick={() => {
                                onChangeJevGuardMode?.(opt.id);
                                setJevMenuOpen(false);
                              }}
                              className={`w-full flex items-start justify-between gap-2.5 px-2.5 py-2 rounded-xl text-left transition ${
                                active
                                  ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                                  : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70"
                              }`}
                            >
                              <span
                                className={`mt-0.5 shrink-0 ${
                                  active
                                    ? "text-[var(--text-primary)]"
                                    : "text-[var(--text-muted)]"
                                }`}
                              >
                                {opt.icon}
                              </span>
                              <span className="flex-1 min-w-0">
                                <span className="block font-medium text-[var(--text-primary)]">
                                  {opt.label}
                                </span>
                                <span className="block text-[10.5px] text-[var(--text-muted)] leading-snug mt-0.5">
                                  {opt.desc}
                                </span>
                              </span>
                              {active && (
                                <Check className="w-3.5 h-3.5 text-[var(--text-primary)] shrink-0 mt-0.5" />
                              )}
                            </button>
                          );
                        })}
                      </div>
                      <div className="pt-1.5 border-t border-[var(--border-subtle)] flex items-center justify-between gap-2 px-2">
                        <span className="inline-flex items-center gap-1.5 text-[10px] text-[var(--text-muted)] font-mono">
                          <Shield className="w-3 h-3 text-[var(--text-secondary)]" />
                          <span>轨 A 防幻觉核查常驻开启</span>
                        </span>
                        {isSessionOverride && onSetDefaultJevGuardMode && (
                          <button
                            type="button"
                            onClick={() => {
                              onSetDefaultJevGuardMode(jevGuardMode);
                              setJevMenuOpen(false);
                            }}
                            className="text-[10px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:underline shrink-0"
                          >
                            设为全局默认
                          </button>
                        )}
                      </div>
                    </PortalPopover>
                  </>
                );
              })()}
            </div>

            {running ? (
              <div className="flex items-center gap-1.5">
                {prompt.trim() && (
                  <button
                    type="button"
                    disabled={stopping}
                    onClick={() => {
                      const trimmed = prompt.trim();
                      if (!trimmed) return;
                      setQueuedMessages((prev) => [
                        ...prev,
                        { id: `q_${Date.now()}_${Math.random().toString(16).slice(2, 6)}`, text: trimmed },
                      ]);
                      setLocalPrompt("");
                      onExternalPromptChange("");
                    }}
                    className="h-8 px-3 rounded-full bg-[var(--bg-card)] border border-[var(--border-strong)] text-[var(--text-primary)] text-xs font-medium inline-flex items-center gap-1 disabled:opacity-35 hover:bg-[var(--bg-card-hover)] transition"
                    title="加入排队消息（完成后自动发送，或点击 → 立即插入）"
                  >
                    <ArrowUp className="w-3.5 h-3.5" />
                    <span>排队</span>
                  </button>
                )}
                <button
                  type="button"
                  onClick={onCancel}
                  className="w-8 h-8 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:bg-[var(--bg-card-hover)] hover:border-[var(--border-strong)] text-white flex items-center justify-center transition"
                  title={stopping ? "再次点击强制重试中断当前会话" : "立即停止当前生成"}
                >
                  {stopping ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--text-secondary)]" />
                  ) : (
                    <span className="w-3 h-3 rounded-[2.5px] bg-white block" />
                  )}
                </button>
              </div>
            ) : (
              <button
                type="button"
                disabled={!prompt.trim() && attachedFiles.length === 0}
                onClick={handleSendWithAttachments}
                className={`w-8 h-8 rounded-lg flex items-center justify-center transition ${
                  prompt.trim() || attachedFiles.length > 0
                    ? "bg-[#d97757] hover:bg-[#c86747] text-white shadow-sm"
                    : "bg-white/[0.06] text-[var(--text-muted)] cursor-not-allowed"
                }`}
                title="发送执行"
              >
                <ArrowUp className="w-4 h-4 stroke-[2.2]" />
              </button>
            )}
          </div>
        </div>
        </div>
      </div>
    </div>
  );
});
