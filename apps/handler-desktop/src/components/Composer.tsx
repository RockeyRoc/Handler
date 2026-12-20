import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  AlertTriangle,
  ArrowUp,
  AtSign,
  Atom,
  Bot,
  Brain,
  Check,
  ChevronDown,
  ChevronRight,
  Cpu,
  FileArchive,
  FileCode2,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileUp,
  Folder,
  Gauge,
  Globe,
  Laptop,
  Layers,
  ListChecks,
  Lock,
  Minimize2,
  Network,
  Paperclip,
  Plug,
  Plus,
  Search,
  Shield,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Square,
  Target,
  Wand2,
  X,
  Zap,
} from "lucide-react";
import {
  pickLocalFilesDialog,
  stageLocalAttachmentPaths,
  uploadComposerAttachment,
} from "../api/bridge";
import {
  AgentBrandIcon,
  PRESET_SUBAGENTS,
  ProviderBrandIcon,
  SubagentGlyphIcon,
} from "./BrandIcons";
import { PortalPopover } from "./PortalPopover";
import {
  SlashCommandPalette,
  filterSlashPaletteItems,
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
  onSend: (attachments?: ChatAttachmentItem[]) => void;
  onInjectMessage?: () => void;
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
  mountedMcpServers?: string[];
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
    tone: "text-zinc-200",
    icon: <Lock className="w-3.5 h-3.5" />,
  },
  {
    id: "jev_auto_judge",
    label: "JEV 裁决",
    desc: "JEV 结合 scope 自动判定，高危/越界自动降级审批",
    tone: "text-sky-300",
    icon: <ShieldCheck className="w-3.5 h-3.5" />,
  },
  {
    id: "turbo",
    label: "Turbo 全权限",
    desc: "跳过执行前人工阻塞，轨 A 防幻觉核查始终开启",
    tone: "text-amber-300",
    icon: <AlertTriangle className="w-3.5 h-3.5" />,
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

function readFileAsBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = typeof reader.result === "string" ? reader.result : "";
      const idx = result.indexOf(",");
      resolve(idx >= 0 ? result.slice(idx + 1) : result);
    };
    reader.onerror = () => reject(reader.error || new Error("读取文件失败"));
    reader.readAsDataURL(file);
  });
}

export const Composer: React.FC<ComposerProps> = React.memo(({
  prompt: externalPrompt,
  promptSyncVersion = 0,
  onPromptChange: onExternalPromptChange,
  target,
  onTargetChange,
  goal,
  onGoalChange,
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
  promptProfile = "minimal",
  onTogglePromptProfile,
  onExecuteSlashCommand,
  planFirstActive = false,
  onClearPlanFirst,
  mountedMcpServers = [],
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
  const [plusSubmenu, setPlusSubmenu] = useState<"ref" | "skills" | null>(null);
  const plusBtnRef = useRef<HTMLButtonElement>(null);
  const [configMenuOpen, setConfigMenuOpen] = useState(false);
  const [contextPopoverOpen, setContextPopoverOpen] = useState(false);
  const [jevMenuOpen, setJevMenuOpen] = useState(false);
  const [popoverDir, setPopoverDir] = useState<"up" | "down">("down");
  const [activeCat, setActiveCat] = useState<
    "mode" | "model" | "subagent" | "effort" | "context" | null
  >(null);
  const [hostMenuOpen, setHostMenuOpen] = useState(false);
  const [wsMenuOpen, setWsMenuOpen] = useState(false);
  const [showTargetMeta, setShowTargetMeta] = useState(false);
  const [modelSearch, setModelSearch] = useState("");
  const [subagentSearch, setSubagentSearch] = useState("");
  const [attachedFiles, setAttachedFiles] = useState<ChatAttachmentItem[]>([]);
  const [isDragOver, setIsDragOver] = useState(false);
  const [modeSwitchNotice, setModeSwitchNotice] = useState<string | null>(null);
  const [slashActiveIndex, setSlashActiveIndex] = useState(0);
  const [slashDismissed, setSlashDismissed] = useState(false);
  const [honeypotBusyId, setHoneypotBusyId] = useState<string | null>(null);

  const textareaRef = useRef<HTMLTextAreaElement>(null);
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

  useEffect(() => {
    const onDocClick = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setHostMenuOpen(false);
        setWsMenuOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocClick);
    return () => document.removeEventListener("mousedown", onDocClick);
  }, []);

  const showSubagentMenu =
    executionMode === "master_worker" || executionMode === "swarm";

  const activeWs = selectedWorkspace
    ? workspaces.find((w) => w.path === selectedWorkspace)
    : undefined;
  const effectiveProjectMode: ProjectMode | undefined =
    projectMode ?? activeWs?.project_mode;
  const goalAutoActive = Boolean(target.trim() || goal.trim());

  // Unified `/` Slash Command Palette (Core Commands + Mode-filtered Skills)
  const slashQuery = useMemo(() => {
    const trimmed = prompt.trimStart();
    if (!trimmed.startsWith("/")) return null;
    // Only show palette while typing the slash command token (before first space)
    if (/\s/.test(trimmed)) return null;
    return trimmed.slice(1);
  }, [prompt]);

  const slashResults = useMemo(() => {
    if (slashQuery === null || slashDismissed) return null;
    return filterSlashPaletteItems(slashQuery, skills, effectiveProjectMode);
  }, [slashQuery, slashDismissed, skills, effectiveProjectMode]);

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
      onPromptChange(`${chip} ${rest}`);
      textareaRef.current?.focus();
      return;
    }

    if (item.id === "goal") {
      setShowTargetMeta(true);
    }

    if (fillOnly || item.needsArg) {
      onPromptChange(`${item.command} `);
      setSlashDismissed(true);
      textareaRef.current?.focus();
      return;
    }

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
      setShowTargetMeta(true);
      if (arg) {
        const urlWithGoal = arg.match(/^(https?:\/\/\S+)\s+([\s\S]+)$/i);
        if (urlWithGoal && !target.trim()) {
          onTargetChange(urlWithGoal[1]);
          onGoalChange(urlWithGoal[2].trim());
        } else {
          onGoalChange(arg);
        }
        onPromptChange("");
        void onExecuteSlashCommand?.(trimmed);
      } else {
        onPromptChange("");
        onStatusToast?.("已展开靶标栏：填入目标后发送即可自动开启 Goal 自主推进模式");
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
        const b64 = await readFileAsBase64(file);
        const uploaded = await uploadComposerAttachment(
          selectedWorkspace || null,
          file.name,
          b64,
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

  // Receive zero-copy dropped attachments & native hover state from global App drag-drop controller
  useEffect(() => {
    const onDroppedAttachments = (ev: Event) => {
      const staged = (ev as CustomEvent<ChatAttachmentItem[]>).detail;
      if (!Array.isArray(staged) || staged.length === 0) return;
      setIsDragOver(false);
      setAttachedFiles((prev) => {
        const map = new Map(prev.map((x) => [x.path, x]));
        for (const item of staged) {
          map.set(item.path, item);
        }
        return Array.from(map.values());
      });
    };
    const onNativeDragState = (ev: Event) => {
      const detail = (
        ev as CustomEvent<{ active: boolean; overFilesZone: boolean; count: number }>
      ).detail;
      if (!detail) return;
      // Show Composer drop box whenever dragging OS files over the window (unless hovering the Files panel)
      setIsDragOver(Boolean(detail.active && !detail.overFilesZone));
    };
    window.addEventListener("handler:composer-attachments-dropped", onDroppedAttachments);
    window.addEventListener("handler:native-drag-state", onNativeDragState);
    return () => {
      window.removeEventListener("handler:composer-attachments-dropped", onDroppedAttachments);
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
  const ringCircumference = 2 * Math.PI * 10;
  const ringOffset = ringCircumference * (1 - effectiveRingPct / 100);
  const ringColor =
    contextPercent >= 85
      ? "#f43f5e"
      : contextPercent >= 65
        ? "#f59e0b"
        : "#38bdf8";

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

      {/* Unified Minimalist-Icon `/` Slash Command Palette */}
      {slashResults && slashResults.flat.length > 0 && (
        <SlashCommandPalette
          query={slashQuery ?? ""}
          coreItems={slashResults.core}
          skillItems={slashResults.skills}
          activeIndex={Math.min(slashActiveIndex, slashResults.flat.length - 1)}
          projectMode={effectiveProjectMode}
          promptProfile={promptProfile}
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

      {/* Main Composer Card (with HTML5 Drag & Drop fallback; native OS drag-drop synced via handler:native-drag-state) */}
      <div
        onDragOver={(e) => {
          if (e.dataTransfer?.types && Array.from(e.dataTransfer.types).includes("Files")) {
            e.preventDefault();
            if (!isDragOver) setIsDragOver(true);
          }
        }}
        onDragLeave={(e) => {
          if (!e.currentTarget.contains(e.relatedTarget as Node)) {
            setIsDragOver(false);
          }
        }}
        onDrop={(e) => {
          if (e.dataTransfer?.types && Array.from(e.dataTransfer.types).includes("Files")) {
            e.preventDefault();
            setIsDragOver(false);
            const dropped = Array.from(e.dataTransfer?.files ?? []);
            if (dropped.length > 0) {
              void ingestBrowserFiles(dropped);
            }
          }
        }}
        className="relative rounded-[22px] bg-[var(--bg-composer)] ring-1 ring-[var(--ring-card)] focus-within:ring-[var(--ring-card-focus)] transition-all duration-200 shadow-[0_8px_28px_rgba(0,0,0,0.14)]"
      >

        {/* Top 3-Capsule Binding Bar (Theme-adaptive recessed matte strip matching ClawsGO composer header) */}
        <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 pt-2.5 pb-2 rounded-t-[22px] bg-[var(--bg-composer-bar)] border-b border-[var(--divider-hairline)]">
          <div className="flex flex-wrap items-center gap-1.5">
            {/* Capsule 1: Host Environment */}
            <div className="relative">
              <button
                type="button"
                onClick={() => {
                  setHostMenuOpen((v) => !v);
                  setWsMenuOpen(false);
                }}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-[var(--bg-pill-hover)] hover:bg-[var(--bg-pill-selected)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition-colors"
              >
                <Laptop className="w-3 h-3 text-emerald-500" />
                <span>{activeHost?.label ?? "本地环境"}</span>
                <ChevronDown className="w-3 h-3 text-[var(--text-muted)]" />
              </button>

              {hostMenuOpen && (
                <div className="animate-popover-in absolute left-0 top-9 z-40 w-60 rounded-2xl bg-[var(--bg-popover)] ring-1 ring-[var(--ring-card)] shadow-2xl p-1.5 space-y-0.5">
                  {hostEnvironments.map((env) => {
                    const active = env.id === activeHost?.id;
                    return (
                      <button
                        key={env.id}
                        type="button"
                        onClick={() => {
                          onSelectHostEnv(env.id);
                          setHostMenuOpen(false);
                        }}
                        className={`w-full flex items-center justify-between px-3 py-1.5 rounded-full text-xs transition ${
                          active
                            ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                            : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70 hover:text-[var(--text-primary)]"
                        }`}
                      >
                        <span className="truncate">{env.label}</span>
                        {active && <Check className="w-3.5 h-3.5 shrink-0" />}
                      </button>
                    );
                  })}
                </div>
              )}
            </div>

            {/* Capsule 2: Project Workspace */}
            <div className="relative">
              <button
                type="button"
                onClick={() => {
                  setWsMenuOpen((v) => !v);
                  setHostMenuOpen(false);
                }}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-[var(--bg-pill-hover)] hover:bg-[var(--bg-pill-selected)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition-colors"
              >
                <Folder className="w-3 h-3 text-amber-500" />
                <span className="max-w-[180px] truncate">
                  {activeWs
                    ? activeWs.display_name || activeWs.slug
                    : `默认 (${defaultWorkDir})`}
                </span>
                <ChevronDown className="w-3 h-3 text-[var(--text-muted)]" />
              </button>

              {wsMenuOpen && (
                <div className="animate-popover-in absolute left-0 top-9 z-40 w-68 max-h-64 overflow-y-auto rounded-2xl bg-[var(--bg-popover)] ring-1 ring-[var(--ring-card)] shadow-2xl p-1.5 space-y-0.5">
                  <button
                    type="button"
                    onClick={() => {
                      onSelectWorkspace("");
                      setWsMenuOpen(false);
                    }}
                    className={`w-full flex items-center justify-between px-3 py-1.5 rounded-full text-xs transition ${
                      !selectedWorkspace
                        ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                        : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70 hover:text-[var(--text-primary)]"
                    }`}
                  >
                    <span className="truncate">默认工作目录（自动分会话）</span>
                    {!selectedWorkspace && <Check className="w-3.5 h-3.5 shrink-0" />}
                  </button>
                  <div className="my-1 border-t border-[var(--border-subtle)]" />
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
                        className={`w-full flex items-center justify-between px-3 py-1.5 rounded-full text-xs transition ${
                          active
                            ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                            : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70 hover:text-[var(--text-primary)]"
                        }`}
                      >
                        <span className="truncate">{ws.display_name || ws.slug}</span>
                        {active && <Check className="w-3.5 h-3.5 shrink-0" />}
                      </button>
                    );
                  })}
                </div>
              )}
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

          <div className="flex items-center gap-1.5">
            {goalAutoActive && (
              <button
                type="button"
                onClick={() => setShowTargetMeta(true)}
                className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-emerald-300 text-[10px] font-mono font-semibold tracking-wide transition hover:bg-emerald-500/20"
                title="已填入靶标/目标：发送时将自动进入 Goal 自主推进模式（点击编辑）"
              >
                <Target className="w-2.5 h-2.5" />
                <span>GOAL</span>
              </button>
            )}
            <button
              type="button"
              onClick={() => setShowTargetMeta((v) => !v)}
              className="px-2.5 py-0.5 rounded-full hover:bg-[var(--bg-canvas)] text-[11px] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition max-w-[220px] truncate"
            >
              {showTargetMeta
                ? "收起靶标栏"
                : `靶标: ${target || goal || "未设置"}`}
            </button>
          </div>
        </div>

        {/* Optional Target & Goal row (filling either auto-activates Goal Autonomous Mode) */}
        {showTargetMeta && (
          <div className="px-3.5 pt-2.5 space-y-1.5">
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
              <input
                value={target}
                onChange={(e) => onTargetChange(e.target.value)}
                placeholder="授权靶标 / 域名 (e.g. https://target.example.com)"
                className="px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-xs text-[var(--text-primary)] outline-none"
              />
              <input
                value={goal}
                onChange={(e) => onGoalChange(e.target.value)}
                placeholder="终极研究目标（填入后发送自动激活 Goal 自主模式）"
                className="px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-xs text-[var(--text-primary)] outline-none"
              />
            </div>
            {goalAutoActive && (
              <div className="flex items-center justify-between px-1 text-[10.5px] text-[var(--text-muted)]">
                <span className="inline-flex items-center gap-1 text-emerald-300">
                  <Target className="w-3 h-3" />
                  <span>
                    Goal 自主推进已就绪：发送任务将持续探索直至 JEV 确认达成、命中红线或手动停止
                  </span>
                </span>
                <button
                  type="button"
                  onClick={() => {
                    onTargetChange("");
                    onGoalChange("");
                  }}
                  className="text-[10px] hover:text-[var(--text-primary)] underline shrink-0 ml-2"
                >
                  清空
                </button>
              </div>
            )}
          </div>
        )}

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
                className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] font-mono text-[var(--text-secondary)]"
                title={`已通过 /mcp 按需挂载 ${srv}`}
              >
                <Plug className="w-3 h-3" />
                <span>MCP: {srv}</span>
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
          {running && pendingInjections.length > 0 && (
            <div className="mb-2 flex items-center gap-2 px-2.5 py-1.5 rounded-xl bg-sky-500/10 border border-sky-500/30 text-[11px] text-sky-200">
              <span className="px-1.5 py-0.5 rounded-full bg-sky-500/20 text-sky-300 font-mono text-[10px] shrink-0">
                已排队插入 ({pendingInjections.length})
              </span>
              <span className="truncate flex-1 text-sky-100/90">
                {pendingInjections[pendingInjections.length - 1]?.content}
              </span>
              <span className="text-[10px] text-sky-300/75 shrink-0">
                将在下一步自动吸收
              </span>
            </div>
          )}
          <textarea
            ref={textareaRef}
            rows={compact ? 2 : 3}
            value={prompt}
            onChange={(e) => onPromptChange(e.target.value)}
            onPaste={(e) => void handlePasteClipboard(e)}
            onKeyDown={(e) => {
              if (slashResults && slashResults.flat.length > 0) {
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

              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                if (running) {
                  const trimmed = prompt.trim();
                  if (/^\/(btw|compact|small-model|prompt|mcp|report)\b/i.test(trimmed)) {
                    tryHandleDirectSlashSubmission(prompt);
                  } else if (trimmed && onInjectMessage) {
                    onInjectMessage();
                  }
                } else if (prompt.trim() || attachedFiles.length > 0) {
                  handleSendWithAttachments();
                }
              }
            }}
            placeholder={
              running
                ? "任务进行中，输入补充纠偏指令，或 /btw 旁路提问、/compact 压缩上下文..."
                : "输入研究目标、/ 打开统一命令与技能面板、@ 引用图谱节点或 bash: 执行命令..."
            }
            className="w-full resize-none bg-transparent text-sm text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none leading-relaxed"
          />
        </div>

        {/* Bottom Controls: `+` (Figure 1 Portal Menu) + Unified Model Capsule + Prompt Profile + Right Actions */}
        <div className="relative flex flex-wrap items-center justify-between gap-x-2 gap-y-2 px-3.5 pb-3 pt-1">
          <div className="flex items-center gap-1.5 relative min-w-0 flex-1">
            {/* + Button -> Figure 1 Floating Menu (PortalPopover, never clipped!) */}
            <div className="relative shrink-0">
              <button
                ref={plusBtnRef}
                type="button"
                onClick={() => {
                  setPlusMenuOpen((v) => !v);
                  setPlusSubmenu(null);
                  setConfigMenuOpen(false);
                }}
                className={`w-8 h-8 rounded-full flex items-center justify-center border transition ${
                  plusMenuOpen
                    ? "bg-[var(--bg-popover)] text-[var(--text-primary)] border-[var(--border-strong)]"
                    : "bg-[var(--bg-canvas)] text-[var(--text-secondary)] border-[var(--border-subtle)] hover:text-[var(--text-primary)] hover:border-[var(--border-strong)]"
                }`}
                title="上传文件、引用或指令与技能"
              >
                <Plus className="w-4 h-4" />
              </button>

              <PortalPopover
                open={plusMenuOpen}
                anchorRef={plusBtnRef}
                onClose={() => {
                  setPlusMenuOpen(false);
                  setPlusSubmenu(null);
                }}
                placement="top-start"
                offset={10}
              >
                <div className="flex items-end gap-1.5">
                  <div className="w-44 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-1.5 space-y-0.5">
                    <button
                      type="button"
                      onMouseEnter={() => setPlusSubmenu(null)}
                      onClick={() => {
                        setPlusMenuOpen(false);
                        setPlusSubmenu(null);
                        void handleTriggerFileUpload();
                      }}
                      className="w-full flex items-center gap-2.5 px-3 py-2 rounded-xl text-[13px] font-medium text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                    >
                      <FileUp className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
                      <span>上传文件</span>
                    </button>

                    <button
                      type="button"
                      onMouseEnter={() => setPlusSubmenu("ref")}
                      onClick={() => setPlusSubmenu((v) => (v === "ref" ? null : "ref"))}
                      className={`w-full flex items-center justify-between gap-2 px-3 py-2 rounded-xl text-[13px] font-medium transition ${
                        plusSubmenu === "ref"
                          ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                          : "text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
                      }`}
                    >
                      <span className="flex items-center gap-2.5">
                        <AtSign className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
                        <span>引用</span>
                      </span>
                      <ChevronRight className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                    </button>

                    <button
                      type="button"
                      onMouseEnter={() => setPlusSubmenu("skills")}
                      onClick={() => setPlusSubmenu((v) => (v === "skills" ? null : "skills"))}
                      className={`w-full flex items-center justify-between gap-2 px-3 py-2 rounded-xl text-[13px] font-medium transition ${
                        plusSubmenu === "skills"
                          ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                          : "text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
                      }`}
                    >
                      <span className="flex items-center gap-2.5">
                        <Wand2 className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
                        <span>指令与技能</span>
                      </span>
                      <ChevronRight className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                    </button>
                  </div>

                  {/* Right Cascading Submenu for `@ 引用` */}
                  {plusSubmenu === "ref" && (
                    <div className="w-60 max-h-64 overflow-y-auto rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-1.5 space-y-0.5">
                      <div className="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--text-muted)]">
                        引用工作区节点 / 上下文
                      </div>
                      <button
                        type="button"
                        onClick={() => {
                          setPlusMenuOpen(false);
                          setPlusSubmenu(null);
                          onPromptChange(prompt ? `${prompt} @` : "@");
                          textareaRef.current?.focus();
                        }}
                        className="w-full text-left px-2.5 py-1.5 rounded-xl text-xs text-sky-300 hover:bg-[var(--bg-card)] transition"
                      >
                        输入 @ 搜索全部节点与文件...
                      </button>
                      {graphNodes.slice(0, 12).map((n) => (
                        <button
                          key={n.id}
                          type="button"
                          onClick={() => {
                            setPlusMenuOpen(false);
                            setPlusSubmenu(null);
                            const token = `@${n.id} `;
                            onPromptChange(prompt ? `${prompt}${prompt.endsWith(" ") ? "" : " "}${token}` : token);
                            textareaRef.current?.focus();
                          }}
                          className="w-full text-left px-2.5 py-1.5 rounded-xl text-xs text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition truncate"
                          title={n.title}
                        >
                          <span className="font-mono text-[10px] text-[var(--text-muted)] mr-1.5">
                            @{n.node_type}
                          </span>
                          <span>{n.title}</span>
                        </button>
                      ))}
                      {graphNodes.length === 0 && (
                        <div className="px-2.5 py-2 text-[11px] text-[var(--text-muted)]">
                          当前暂无图谱节点，可直接拖入或上传文件。
                        </div>
                      )}
                    </div>
                  )}

                  {/* Right Cascading Submenu for `指令与技能` */}
                  {plusSubmenu === "skills" && (
                    <div className="w-64 max-h-72 overflow-y-auto rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-1.5 space-y-0.5">
                      <div className="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--text-muted)]">
                        核心指令
                      </div>
                      {[
                        { cmd: "/goal ", desc: "开启自主目标收敛" },
                        { cmd: "/plan ", desc: "先制定分步作战计划" },
                        { cmd: "/compact", desc: "压缩当前上下文" },
                        { cmd: "/small-model", desc: "切换精简/引导提示词" },
                        { cmd: "/mcp ", desc: "按需挂载外部 MCP" },
                        { cmd: "/report", desc: "生成结构化战报" },
                      ].map((item) => (
                        <button
                          key={item.cmd}
                          type="button"
                          onClick={() => {
                            setPlusMenuOpen(false);
                            setPlusSubmenu(null);
                            onPromptChange(item.cmd);
                            textareaRef.current?.focus();
                          }}
                          className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-xl text-xs hover:bg-[var(--bg-card)] transition"
                        >
                          <span className="font-mono text-[var(--text-primary)]">{item.cmd.trim()}</span>
                          <span className="text-[10px] text-[var(--text-muted)] truncate">{item.desc}</span>
                        </button>
                      ))}
                      {skills.length > 0 && (
                        <>
                          <div className="px-2.5 pt-2 pb-1 text-[10px] font-semibold uppercase tracking-wider text-[var(--text-muted)]">
                            常用技能 ({skills.length})
                          </div>
                          {skills.slice(0, 12).map((sk) => {
                            const slug = sk.meta.name;
                            return (
                              <button
                                key={slug}
                                type="button"
                                onClick={() => {
                                  setPlusMenuOpen(false);
                                  setPlusSubmenu(null);
                                  const token = `/${slug} `;
                                  onPromptChange(prompt ? `${prompt}${prompt.endsWith(" ") ? "" : " "}${token}` : token);
                                  textareaRef.current?.focus();
                                }}
                                className="w-full text-left px-2.5 py-1.5 rounded-xl text-xs text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition truncate"
                                title={sk.meta.summary}
                              >
                                <span className="font-mono text-sky-300">/{slug}</span>
                              </button>
                            );
                          })}
                        </>
                      )}
                    </div>
                  )}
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
                className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-full border text-xs transition min-w-0 max-w-full overflow-hidden whitespace-nowrap ${
                  configMenuOpen
                    ? "bg-[var(--bg-popover)] border-[var(--border-strong)] text-[var(--text-primary)]"
                    : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:border-[var(--border-strong)]"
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

              {/* Prompt Profile Pill (精简 / 引导) synced with /small-model */}
              <button
                type="button"
                onClick={() => onTogglePromptProfile?.()}
                className={`inline-flex items-center gap-1 ${
                  isUltraNarrowBar ? "px-2" : "px-2.5"
                } py-1.5 rounded-full border text-[11px] font-medium shrink-0 transition whitespace-nowrap ${
                  promptProfile === "guided"
                    ? "bg-amber-500/12 border-amber-500/35 text-amber-300 hover:bg-amber-500/18"
                    : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:border-[var(--border-strong)]"
                }`}
                title={
                  promptProfile === "guided"
                    ? "当前提示词档位：引导（小模型结构化步骤引导，点击或输入 /small-model 切回精简）"
                    : "当前提示词档位：精简（Minimal Goldilocks 默认，点击或输入 /small-model 切小模型引导）"
                }
              >
                <Cpu className="w-3 h-3 shrink-0 stroke-[1.75]" />
                {!isUltraNarrowBar && (
                  <span>{promptProfile === "guided" ? "引导" : "精简"}</span>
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
                          预设专业子智能体（内置专家路由）
                        </div>
                        {PRESET_SUBAGENTS.filter(
                          (p) =>
                            !subagentSearch.trim() ||
                            `${p.label} ${p.id} ${p.description}`
                              .toLowerCase()
                              .includes(subagentSearch.trim().toLowerCase()),
                        ).map((p) => {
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
                              className={`w-full flex items-center justify-between px-3 py-1.5 rounded-full text-xs transition ${
                                active
                                  ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                                  : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70"
                              }`}
                            >
                              <span className="flex items-center gap-2 min-w-0">
                                <SubagentGlyphIcon kind={p.id} size={18} />
                                <span className="truncate">{p.label}</span>
                              </span>
                              {active && <Check className="w-3.5 h-3.5 shrink-0" />}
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

          {/* Right Side: Context Progress Ring (Task Conversation Only) + Send / Cancel Button */}
          <div className="flex items-center gap-2 shrink-0">
            {showContextRing && (
            <div className="relative">
              <button
                ref={contextRingRef}
                type="button"
                onClick={() => setContextPopoverOpen((v) => !v)}
                className={`w-8 h-8 rounded-full bg-[var(--bg-canvas)] border flex items-center justify-center transition ${
                  contextPopoverOpen
                    ? "border-[var(--border-strong)] ring-2 ring-[var(--border-subtle)]"
                    : "border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                }`}
                title={`点击展开/收起上下文窗口详情 · ${contextPercentLabel} (${formatTok(effectiveUsedTokens)} / ${formatTok(effectiveMaxCtx)})`}
              >
                <svg className="w-6 h-6 -rotate-90" viewBox="0 0 24 24">
                  <circle
                    cx="12"
                    cy="12"
                    r="10"
                    fill="none"
                    stroke="rgba(161,161,161,0.22)"
                    strokeWidth="2.5"
                  />
                  <circle
                    cx="12"
                    cy="12"
                    r="10"
                    fill="none"
                    stroke={ringColor}
                    strokeWidth="2.5"
                    strokeLinecap="round"
                    strokeDasharray={ringCircumference}
                    strokeDashoffset={ringOffset}
                  />
                </svg>
              </button>

              <PortalPopover
                open={contextPopoverOpen}
                anchorRef={contextRingRef}
                onClose={() => setContextPopoverOpen(false)}
                placement="top-start"
                offset={8}
                className="w-72 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-3 space-y-2.5 text-xs"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="font-semibold text-[var(--text-primary)]">
                    活跃窗口 {contextPercentLabel}
                  </span>
                  <span className="font-mono text-[11px] text-[var(--text-secondary)]">
                    {formatTok(effectiveUsedTokens)} / {formatTok(effectiveMaxCtx)}
                  </span>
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

            {/* v0.6.1 JEV Track-B Permission Mode Icon Button (🔒 Request Review / 🛡️ JEV Auto-Judge / ⚠️ Turbo) */}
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
                      className={`w-8 h-8 rounded-full bg-[var(--bg-canvas)] border flex items-center justify-center transition ${
                        jevMenuOpen
                          ? "border-[var(--border-strong)] ring-2 ring-[var(--border-subtle)]"
                          : jevGuardMode === "turbo"
                            ? "border-amber-500/45 hover:border-amber-400/70"
                            : jevGuardMode === "jev_auto_judge"
                              ? "border-sky-500/45 hover:border-sky-400/70"
                              : "border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                      } ${curJev.tone}`}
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
                        <span
                          className={`px-2 py-0.5 rounded-full text-[10px] font-mono ${
                            isSessionOverride
                              ? "bg-sky-500/15 text-sky-300"
                              : "bg-[var(--bg-card)] text-[var(--text-muted)]"
                          }`}
                        >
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
                              <span className={`mt-0.5 shrink-0 ${opt.tone}`}>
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
                                <Check className="w-3.5 h-3.5 text-emerald-400 shrink-0 mt-0.5" />
                              )}
                            </button>
                          );
                        })}
                      </div>
                      <div className="pt-1.5 border-t border-[var(--border-subtle)] flex items-center justify-between gap-2 px-2">
                        <span className="text-[10px] text-emerald-300/90 font-mono">
                          🛡️ 轨 A 防幻觉核查常驻开启
                        </span>
                        {isSessionOverride && onSetDefaultJevGuardMode && (
                          <button
                            type="button"
                            onClick={() => {
                              onSetDefaultJevGuardMode(jevGuardMode);
                              setJevMenuOpen(false);
                            }}
                            className="text-[10px] text-sky-300 hover:underline shrink-0"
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
                {onInjectMessage && (
                  <button
                    type="button"
                    disabled={!prompt.trim()}
                    onClick={onInjectMessage}
                    className="h-8 px-3 rounded-full bg-sky-500/20 border border-sky-500/45 text-sky-200 text-xs font-medium inline-flex items-center gap-1 disabled:opacity-35 disabled:cursor-not-allowed hover:bg-sky-500/30 transition"
                    title="在任务进行中实时插入补充信息（Enter）"
                  >
                    <ArrowUp className="w-3.5 h-3.5" />
                    <span>插入</span>
                  </button>
                )}
                <button
                  type="button"
                  onClick={onCancel}
                  className="h-8 px-3.5 rounded-full bg-rose-500/20 border border-rose-500/40 text-rose-200 text-xs font-medium flex items-center gap-1.5 hover:bg-rose-500/30 transition"
                >
                  <Square className="w-3 h-3 fill-current" /> 停止
                </button>
              </div>
            ) : (
              <button
                type="button"
                disabled={!prompt.trim() && attachedFiles.length === 0}
                onClick={handleSendWithAttachments}
                className="w-8 h-8 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] flex items-center justify-center disabled:opacity-35 disabled:cursor-not-allowed hover:opacity-90 transition"
                title="发送执行"
              >
                <ArrowUp className="w-4 h-4" />
              </button>
            )}
          </div>
        </div>
        </div>
      </div>
    </div>
  );
});
