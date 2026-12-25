import React, { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  ArrowUp,
  Atom,
  Bot,
  Brain,
  Check,
  ChevronRight,
  Compass,
  Copy,
  Cpu,
  FileText,
  Gauge,
  Layers,
  Loader2,
  MessageSquare,
  Network,
  Pin,
  Plus,
  Search,
  Sparkles,
  Upload,
  X,
  Zap,
} from "lucide-react";
import {
  pickLocalFilesDialog,
  sideChatAsk,
  sideChatList,
  sideChatPinBlackboard,
  sideChatSteerMain,
  stageLocalAttachmentPaths,
  subscribeSideChatDelta,
} from "../api/bridge";
import {
  extractFilesFromDataTransfer,
  isExternalFileDrag,
  uploadBrowserFileSmart,
} from "../utils/fileUpload";
import { ProviderBrandIcon } from "./BrandIcons";
import { PortalPopover } from "./PortalPopover";
import type {
  BlackboardFactDto,
  ChatAttachmentItem,
  ContextWindowSize,
  ExecutionMode,
  GroupTelemetry,
  PromptProfile,
  ProviderSummaryDto,
  ReasoningEffort,
  SideChatMessageDto,
  WorkspaceFileDto,
} from "../types/handler";

interface SideChatPanelProps {
  workspacePath: string;
  runId?: string | null;
  workspaceFiles: WorkspaceFileDto[];
  providers?: ProviderSummaryDto[];
  routingGroups?: GroupTelemetry[];
  defaultModel?: string;
  defaultPromptProfile?: PromptProfile;
  pendingQuestion?: string | null;
  onConsumePendingQuestion?: () => void;
  onStatusToast: (msg: string) => void;
}

const MODE_OPTIONS: Array<{
  id: ExecutionMode;
  label: string;
  shortLabel: string;
  icon: React.ReactNode;
}> = [
  { id: "fast", label: "快速", shortLabel: "快速", icon: <Zap className="w-3.5 h-3.5" /> },
  { id: "solo", label: "单体", shortLabel: "单体", icon: <Sparkles className="w-3.5 h-3.5" /> },
  { id: "master_worker", label: "主从", shortLabel: "主从", icon: <Network className="w-3.5 h-3.5" /> },
  { id: "swarm", label: "集群", shortLabel: "集群", icon: <Bot className="w-3.5 h-3.5" /> },
];

const EFFORT_OPTIONS: Array<{
  id: ReasoningEffort;
  label: string;
  budget: string;
}> = [
  { id: "low", label: "低", budget: "2K" },
  { id: "medium", label: "中", budget: "8K" },
  { id: "high", label: "高", budget: "16K" },
  { id: "xhigh", label: "极高", budget: "32K" },
  { id: "max", label: "极限", budget: "64K" },
];

const CONTEXT_OPTIONS: Array<{
  id: ContextWindowSize;
  tokens: number;
  note: string;
}> = [
  { id: "16K", tokens: 16_000, note: "极速轻量" },
  { id: "32K", tokens: 32_000, note: "常规单兵" },
  { id: "128K", tokens: 128_000, note: "中等代码库" },
  { id: "256K", tokens: 256_000, note: "长程审计" },
  { id: "512K", tokens: 512_000, note: "整库 / 大包" },
  { id: "1M", tokens: 1_000_000, note: "超长上下文" },
];

export const SideChatPanel: React.FC<SideChatPanelProps> = ({
  workspacePath,
  runId,
  providers = [],
  routingGroups = [],
  defaultModel,
  defaultPromptProfile = "minimal",
  pendingQuestion,
  onConsumePendingQuestion,
  onStatusToast,
}) => {
  // Strictly single companion side-chat bound to current conversation (NO multi-tab / + tabs)
  const effectiveRunId = runId || "default";

  const [modelSearch, setModelSearch] = useState("");
  const groupedModels = useMemo(() => {
    const q = modelSearch.trim().toLowerCase();
    const sections: Array<{
      id: string;
      title: string;
      iconId: string;
      badge: string;
      items: Array<{
        key: string;
        label: string;
        tag: string;
      }>;
    }> = [];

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
        label: `auto/${g.name}`,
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
      .filter(
        (m) =>
          !q ||
          `${magpieProvider?.id ?? "magpie"} magpie ${m}`
            .toLowerCase()
            .includes(q),
      )
      .map((m) => ({
        key: `magpie:${m}`,
        label: `${magpieProvider?.id || "magpie"}/${m}`,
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
      const filtered = (p.models ?? []).filter(
        (m) =>
          !q ||
          `${p.id} ${p.display_name} ${m}`.toLowerCase().includes(q),
      );
      if (filtered.length === 0) continue;
      sections.push({
        id: `prov_${p.id}`,
        title: p.display_name || p.id,
        iconId: p.id,
        badge: p.is_local ? "本地显存" : "云端",
        items: filtered.map((m) => ({
          key: `prov:${p.id}:${m}`,
          label: `${p.id}/${m}`,
          tag: p.is_local ? "Local" : "Cloud",
        })),
      });
    }

    if (sections.length === 0 && !q) {
      sections.push({
        id: "fallback_routes",
        title: "默认路由组",
        iconId: "handler",
        badge: "3",
        items: [
          { key: "fb:legion", label: "auto/legion", tag: "路由" },
          { key: "fb:judge", label: "auto/judge", tag: "路由" },
          { key: "fb:local", label: "auto/local", tag: "本地" },
        ],
      });
    }

    return sections;
  }, [providers, routingGroups, modelSearch]);

  const firstAvailableModel =
    groupedModels[0]?.items[0]?.label || "auto/legion";

  const [messages, setMessages] = useState<SideChatMessageDto[]>([]);
  const [blackboard, setBlackboard] = useState<BlackboardFactDto[]>([]);
  const [executionMode, setExecutionMode] = useState<ExecutionMode>("solo");
  const [selectedModel, setSelectedModel] = useState<string>(
    defaultModel || firstAvailableModel,
  );
  const [effort, setEffort] = useState<ReasoningEffort>("xhigh");
  const [contextBudget, setContextBudget] = useState<ContextWindowSize>("1M");
  const [promptProfile, setPromptProfile] = useState<PromptProfile>(defaultPromptProfile);
  const [configMenuOpen, setConfigMenuOpen] = useState(false);
  const [activeCat, setActiveCat] = useState<"mode" | "model" | "effort" | "context" | null>(null);
  const [popoverDir, setPopoverDir] = useState<"up" | "down">("up");
  const [submenuSide, setSubmenuSide] = useState<"left" | "right">("left");
  const [attachments, setAttachments] = useState<ChatAttachmentItem[]>([]);
  const [uploading, setUploading] = useState(false);
  const [dragActive, setDragActive] = useState(false);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [input, setInput] = useState("");
  const [sending, setSending] = useState(false);
  const [pendingUserText, setPendingUserText] = useState<string | null>(null);
  const [streamingContent, setStreamingContent] = useState("");
  const [streamingThought, setStreamingThought] = useState("");
  const [lastError, setLastError] = useState<string | null>(null);

  const endRef = useRef<HTMLDivElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const configCapsuleRef = useRef<HTMLButtonElement>(null);
  const hoverTimerRef = useRef<number | null>(null);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    void subscribeSideChatDelta((ev) => {
      if (!active || ev.run_id !== effectiveRunId) return;
      if (ev.kind === "content") {
        setStreamingContent((prev) => prev + ev.text);
      } else if (ev.kind === "thought") {
        setStreamingThought((prev) => prev + ev.text);
      }
    }).then((fn) => {
      if (!active) fn();
      else unlisten = fn;
    });
    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [effectiveRunId]);

  useEffect(() => {
    if (defaultModel && defaultModel.trim()) {
      setSelectedModel(defaultModel.trim());
    }
  }, [defaultModel]);

  useEffect(() => {
    return () => {
      if (hoverTimerRef.current) {
        window.clearTimeout(hoverTimerRef.current);
      }
    };
  }, []);

  const scheduleCategory = (
    cat: "mode" | "model" | "effort" | "context" | null,
  ) => {
    if (hoverTimerRef.current) {
      window.clearTimeout(hoverTimerRef.current);
      hoverTimerRef.current = null;
    }
    if (activeCat === cat) return;
    if (activeCat !== null) {
      setActiveCat(cat);
      return;
    }
    hoverTimerRef.current = window.setTimeout(() => {
      setActiveCat(cat);
      hoverTimerRef.current = null;
    }, 35);
  };

  const toggleConfigMenu = () => {
    setConfigMenuOpen((prev) => {
      const next = !prev;
      if (next) {
        // Choose submenu side dynamically so cascading submenu never overflows viewport right edge
        const rect = configCapsuleRef.current?.getBoundingClientRect();
        if (rect) {
          const primaryLeft = Math.min(rect.left, window.innerWidth - 252);
          const spaceRight = window.innerWidth - (primaryLeft + 240 + 12);
          setSubmenuSide(spaceRight >= 324 ? "right" : "left");
        } else {
          setSubmenuSide("left");
        }
        setActiveCat(null);
        setModelSearch("");
      } else {
        setActiveCat(null);
      }
      return next;
    });
  };

  const refresh = async () => {
    try {
      const res = await sideChatList(effectiveRunId);
      setMessages(res.messages ?? []);
      setBlackboard(res.blackboard ?? []);
    } catch {
      // ignore initial load error
    }
  };

  useEffect(() => {
    void refresh();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [effectiveRunId]);

  const contextOption =
    CONTEXT_OPTIONS.find((c) => c.id === contextBudget) ?? CONTEXT_OPTIONS[CONTEXT_OPTIONS.length - 1];
  const contextLimit = contextOption.tokens;

  const estimatedUsedTokens = useMemo(() => {
    let chars = 0;
    for (const m of messages) chars += m.content.length;
    for (const a of attachments) chars += Math.min(a.char_count ?? a.size_bytes, 16_000);
    return Math.ceil(chars / 3.2);
  }, [messages, attachments]);

  const contextRatio = Math.min(1, estimatedUsedTokens / Math.max(1, contextLimit));
  const contextPct = Math.round(contextRatio * 100);
  const modeOption =
    MODE_OPTIONS.find((m) => m.id === executionMode) ?? MODE_OPTIONS[1];
  const effortOption =
    EFFORT_OPTIONS.find((e) => e.id === effort) ?? EFFORT_OPTIONS[3];
  const shortModelLabel =
    selectedModel.length > 22 ? `${selectedModel.slice(0, 21)}…` : selectedModel;

  const handlePickFilesClick = async () => {
    if (!workspacePath) {
      fileInputRef.current?.click();
      return;
    }
    try {
      const paths = await pickLocalFilesDialog();
      if (paths && paths.length > 0) {
        setUploading(true);
        const staged = await stageLocalAttachmentPaths(workspacePath, paths);
        setAttachments((prev) => [...prev, ...staged]);
        onStatusToast(`已附加 ${staged.length} 个文件至侧聊上下文`);
        return;
      }
    } catch {
      // Fallback to browser file input when not in Tauri native dialog
      fileInputRef.current?.click();
    } finally {
      setUploading(false);
    }
  };

  const handleBrowserFiles = async (files: File[]) => {
    if (!files.length) return;
    setUploading(true);
    try {
      const uploaded: ChatAttachmentItem[] = [];
      for (const f of files) {
        const item = await uploadBrowserFileSmart(workspacePath || ".", f);
        uploaded.push(item);
      }
      setAttachments((prev) => [...prev, ...uploaded]);
      onStatusToast(`已上传 ${uploaded.length} 个文件至侧聊`);
    } catch (e) {
      onStatusToast(`上传文件失败: ${String(e)}`);
    } finally {
      setUploading(false);
    }
  };

  const handleDragOver = (e: React.DragEvent) => {
    if (isExternalFileDrag(e.dataTransfer)) {
      e.preventDefault();
      e.stopPropagation();
      setDragActive(true);
    }
  };

  const handleDragLeave = (e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    setDragActive(false);
  };

  const handleDrop = (e: React.DragEvent) => {
    e.preventDefault();
    e.stopPropagation();
    setDragActive(false);
    const dt = e.dataTransfer;
    void extractFilesFromDataTransfer(dt).then((files) => {
      if (files.length > 0) {
        void handleBrowserFiles(files);
      }
    });
  };

  const submitQuestion = async (raw: string) => {
    const q = raw.trim();
    if ((!q && attachments.length === 0) || sending) return;
    setSending(true);
    setConfigMenuOpen(false);
    setActiveCat(null);
    setLastError(null);
    const attSuffix =
      attachments.length > 0
        ? `\n[附带文件: ${attachments.map((a) => `@${a.path || a.name}`).join(", ")}]`
        : "";
    const composedQuestion = `${q || "请分析附带文件"}${attSuffix}`;
    setPendingUserText(composedQuestion);
    setStreamingContent("");
    setStreamingThought("");
    setInput("");
    const sentAttachments = attachments;
    setAttachments([]);
    try {
      await sideChatAsk({
        workspacePath,
        runId: effectiveRunId,
        question: composedQuestion,
        model: selectedModel,
        executionMode,
        reasoningEffort: effort,
        contextBudget,
        promptProfile,
      });
      await refresh();
    } catch (e) {
      const msg = String(e);
      setLastError(msg);
      setInput(q);
      setAttachments(sentAttachments);
      onStatusToast(`侧聊请求失败: ${msg}`);
    } finally {
      setPendingUserText(null);
      setStreamingContent("");
      setStreamingThought("");
      setSending(false);
    }
  };

  useEffect(() => {
    if (pendingQuestion && pendingQuestion.trim()) {
      const q = pendingQuestion.trim();
      onConsumePendingQuestion?.();
      void submitQuestion(q);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pendingQuestion]);

  useEffect(() => {
    endRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [messages.length, pendingUserText, streamingContent.length]);

  const handleSteer = async (msg: SideChatMessageDto) => {
    try {
      await sideChatSteerMain(effectiveRunId, msg.content, msg.id);
      await refresh();
      onStatusToast("已注入主线 Steering 指令（下一轮生效）");
    } catch (e) {
      onStatusToast(`注入主线指令失败: ${String(e)}`);
    }
  };

  const handlePin = async (msg: SideChatMessageDto) => {
    try {
      await sideChatPinBlackboard(effectiveRunId, msg.content, undefined, msg.id);
      await refresh();
      onStatusToast("已沉淀到共享黑板");
    } catch (e) {
      onStatusToast(`沉淀到黑板失败: ${String(e)}`);
    }
  };

  const handleCopy = async (msg: SideChatMessageDto) => {
    try {
      await navigator.clipboard.writeText(msg.content);
      setCopiedId(msg.id);
      window.setTimeout(() => setCopiedId(null), 1400);
    } catch {
      // ignore
    }
  };

  // Context SVG ring metrics (exact match to main Composer)
  const ringR = 10;
  const ringC = 2 * Math.PI * ringR;
  const effectiveRingPct = estimatedUsedTokens > 0 ? Math.max(4, contextPct) : 0;
  const ringOffset = ringC * (1 - effectiveRingPct / 100);
  const ringColor =
    contextPct >= 85
      ? "#f43f5e"
      : contextPct >= 65
        ? "#f59e0b"
        : "#38bdf8";

  return (
    <div
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={handleDrop}
      className="h-full flex flex-col min-h-0 bg-[var(--bg-canvas)] text-[13px] select-none relative"
    >
      {/* Drag-and-drop overlay (neutral zinc style matching main Composer) */}
      {dragActive && (
        <div className="absolute inset-2 z-30 rounded-[20px] border-2 border-dashed border-zinc-400/75 bg-[var(--bg-composer)]/90 backdrop-blur-sm flex flex-col items-center justify-center gap-2 text-[var(--text-primary)] pointer-events-none">
          <Upload className="w-6 h-6 text-[var(--text-secondary)]" />
          <div className="text-[13px] font-medium tracking-wide">松开以添加到侧聊</div>
        </div>
      )}

      {/* Hidden fallback browser file input */}
      <input
        ref={fileInputRef}
        type="file"
        multiple
        className="hidden"
        onChange={(e) => {
          const files = Array.from(e.target.files ?? []);
          if (files.length > 0) void handleBrowserFiles(files);
          e.target.value = "";
        }}
      />

      {/* Minimal Single-Session Header (monochrome matching main chat, NO green accents) */}
      <div className="h-9 px-3.5 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 shrink-0">
        <div className="flex items-center gap-1.5 text-[12.5px] font-medium text-[var(--text-primary)]">
          <MessageSquare className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
          <span>侧聊伴随</span>
        </div>
        <div className="flex items-center gap-2 text-[10.5px] font-mono text-[var(--text-muted)]">
          {blackboard.length > 0 && (
            <span className="text-[var(--text-secondary)]">黑板 {blackboard.length}</span>
          )}
          <span className="px-1.5 py-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-muted)]">
            0 污染
          </span>
        </div>
      </div>

      {/* Main Message Feed */}
      <div className="flex-1 min-h-0 overflow-y-auto px-4 py-3">
        {messages.length === 0 && !pendingUserText && !lastError ? (
          <div className="h-full flex flex-col items-center justify-center text-center px-6 gap-2 text-[var(--text-muted)]">
            <MessageSquare className="w-5 h-5 opacity-50" />
            <div className="text-[12.5px]">在不打断主对话的情况下发起支线提问</div>
          </div>
        ) : (
          <div className="space-y-4 pb-2">
            {messages.map((m) =>
              m.role === "user" ? (
                <div key={m.id} className="flex justify-end">
                  <div className="max-w-[88%] px-3.5 py-2 rounded-2xl bg-[var(--bg-bubble)] border border-[var(--border-subtle)] text-[13px] leading-relaxed text-[var(--text-primary)] whitespace-pre-wrap break-words select-text">
                    {m.content}
                  </div>
                </div>
              ) : (
                <div key={m.id} className="space-y-1.5 select-text">
                  <div className="prose prose-invert prose-sm max-w-none text-[13px] leading-relaxed text-[var(--text-markdown)] break-words">
                    <ReactMarkdown remarkPlugins={[remarkGfm]}>{m.content}</ReactMarkdown>
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5 pt-0.5 text-[11px] text-[var(--text-muted)]">
                    <button
                      type="button"
                      onClick={() => void handleCopy(m)}
                      className="p-1 rounded-md hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)] transition"
                      title="复制"
                    >
                      {copiedId === m.id ? (
                        <Check className="w-3.5 h-3.5 text-[var(--text-primary)]" />
                      ) : (
                        <Copy className="w-3.5 h-3.5" />
                      )}
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleSteer(m)}
                      className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-md transition ${
                        m.steered_to_main
                          ? "bg-[var(--bg-card)] text-[var(--text-primary)] border border-[var(--border-subtle)]"
                          : "hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <Compass className="w-3 h-3" />
                      <span>{m.steered_to_main ? "已注入主线" : "注入主线"}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => void handlePin(m)}
                      className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-md transition ${
                        m.pinned_to_blackboard
                          ? "bg-[var(--bg-card)] text-[var(--text-primary)] border border-[var(--border-subtle)]"
                          : "hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <Pin className="w-3 h-3" />
                      <span>{m.pinned_to_blackboard ? "已沉淀黑板" : "沉淀黑板"}</span>
                    </button>
                  </div>
                </div>
              ),
            )}

            {/* Optimistic user bubble + real-time streaming response */}
            {pendingUserText && (
              <>
                <div className="flex justify-end">
                  <div className="max-w-[88%] px-3.5 py-2 rounded-2xl bg-[var(--bg-bubble)] border border-[var(--border-subtle)] text-[13px] leading-relaxed text-[var(--text-primary)] whitespace-pre-wrap break-words select-text">
                    {pendingUserText}
                  </div>
                </div>
                <div className="space-y-1.5 select-text">
                  {streamingThought && !streamingContent && (
                    <div className="px-3 py-2 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11.5px] text-[var(--text-muted)] whitespace-pre-wrap break-words max-h-32 overflow-y-auto">
                      <div className="flex items-center gap-1.5 mb-1 text-[11px] font-medium text-[var(--text-secondary)]">
                        <Loader2 className="w-3 h-3 animate-spin" />
                        <span>思考中...</span>
                      </div>
                      {streamingThought}
                    </div>
                  )}
                  {streamingContent ? (
                    <div className="prose prose-invert prose-sm max-w-none text-[13px] leading-relaxed text-[var(--text-markdown)] break-words">
                      <ReactMarkdown remarkPlugins={[remarkGfm]}>{streamingContent}</ReactMarkdown>
                    </div>
                  ) : (
                    !streamingThought && (
                      <div className="flex items-center gap-2 text-[12px] text-[var(--text-muted)] py-1">
                        <Loader2 className="w-3.5 h-3.5 animate-spin" />
                        <span>正在调用 {shortModelLabel}...</span>
                      </div>
                    )
                  )}
                </div>
              </>
            )}

            {lastError && !sending && (
              <div className="px-3 py-2 rounded-xl bg-rose-500/10 border border-rose-500/30 text-[12px] text-rose-300 break-words">
                侧聊调用失败：{lastError}
              </div>
            )}

            <div ref={endRef} />
          </div>
        )}
      </div>

      {/* Bottom Composer Card — Exact height (153px), padding, border ring & color palette matching Main Composer */}
      <div className="px-3.5 pb-4 pt-3 bg-gradient-to-t from-[var(--bg-canvas)] via-[var(--bg-canvas)] to-transparent shrink-0 relative">
        <div className="min-h-[153px] flex flex-col justify-between rounded-[22px] bg-[var(--bg-composer)] ring-1 ring-[var(--ring-card)] focus-within:ring-[var(--ring-card-focus)] transition-all duration-200 shadow-[0_8px_28px_rgba(0,0,0,0.14)]">
          {/* Upper area: Attachment chips + Input Textarea */}
          <div className="flex-1 flex flex-col px-4 pt-3 pb-1 min-h-0">
            {attachments.length > 0 && (
              <div className="flex flex-wrap gap-1.5 mb-2">
                {attachments.map((att, idx) => (
                  <span
                    key={`${att.path}-${idx}`}
                    className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] max-w-[180px]"
                  >
                    <FileText className="w-3 h-3 text-[var(--text-secondary)] shrink-0" />
                    <span className="truncate font-mono">{att.name}</span>
                    <button
                      type="button"
                      onClick={() =>
                        setAttachments((prev) => prev.filter((_, i) => i !== idx))
                      }
                      className="hover:text-[var(--text-primary)] transition"
                      title="移除附件"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  </span>
                ))}
              </div>
            )}

            <textarea
              ref={textareaRef}
              rows={3}
              value={input}
              onChange={(e) => setInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  void submitQuestion(input);
                }
              }}
              placeholder="输入侧聊问题，支持拖拽上传文件..."
              className="w-full flex-1 resize-none bg-transparent text-sm leading-relaxed text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none max-h-40"
            />
          </div>

          {/* Bottom Toolbar — Strictly the 5 Controls, color-matched 1:1 to main Composer */}
          <div className="relative flex items-center justify-between gap-2 px-3.5 pb-3 pt-1">
            <div className="flex items-center gap-1.5 min-w-0 flex-1">
              {/* 1. `+` Upload File */}
              <button
                type="button"
                disabled={uploading}
                onClick={() => void handlePickFilesClick()}
                className="w-8 h-8 rounded-full flex items-center justify-center border bg-[var(--bg-canvas)] text-[var(--text-secondary)] border-[var(--border-subtle)] hover:text-[var(--text-primary)] hover:border-[var(--border-strong)] shrink-0 transition"
                title="上传文件（也可直接拖入面板）"
              >
                {uploading ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin text-[var(--text-primary)]" />
                ) : (
                  <Plus className="w-4 h-4" />
                )}
              </button>

              {/* 2. Unified Model + Mode + Effort + Context Pill */}
              <button
                ref={configCapsuleRef}
                type="button"
                onClick={toggleConfigMenu}
                className={`inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-full border text-xs transition min-w-0 max-w-full overflow-hidden whitespace-nowrap ${
                  configMenuOpen
                    ? "bg-[var(--bg-popover)] border-[var(--border-strong)] text-[var(--text-primary)]"
                    : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:border-[var(--border-strong)]"
                }`}
                title={`${selectedModel} · ${modeOption.shortLabel} · ${effortOption.label} · ${contextBudget}`}
              >
                <Atom className="w-3.5 h-3.5 text-[var(--text-primary)] shrink-0" />
                <span className="font-mono text-[var(--text-primary)] min-w-0 truncate">
                  {shortModelLabel}
                </span>
                <span className="text-[var(--text-muted)] shrink-0">·</span>
                <span className="shrink-0 whitespace-nowrap">{modeOption.shortLabel}</span>
                <span className="text-[var(--text-muted)] shrink-0">·</span>
                <span className="shrink-0 whitespace-nowrap">{effortOption.label}</span>
                <span className="text-[var(--text-muted)] shrink-0">·</span>
                <span className="font-mono shrink-0 whitespace-nowrap">{contextBudget}</span>
              </button>

              {/* Cascading Two-Level Config Popover (Exact Match to Main Composer) */}
              <PortalPopover
                open={configMenuOpen}
                anchorRef={configCapsuleRef}
                onClose={() => {
                  setConfigMenuOpen(false);
                  setActiveCat(null);
                }}
                placement="auto"
                offset={10}
                onResolvedDirection={setPopoverDir}
              >
                <div className="relative">
                  {/* Primary Parameter Menu Card */}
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
                        <span className="truncate font-mono">{selectedModel}</span>
                        <ChevronRight className="w-3.5 h-3.5 shrink-0" />
                      </span>
                    </button>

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

                  {/* Floating Sub-Options Card (opens left when docked at right edge so it never clips) */}
                  <AnimatePresence>
                    {activeCat && (
                      <motion.div
                        key="sidechat-submenu-card"
                        initial={{ opacity: 0, x: submenuSide === "right" ? -10 : 10 }}
                        animate={{ opacity: 1, x: 0 }}
                        exit={{ opacity: 0, x: submenuSide === "right" ? -8 : 8 }}
                        transition={{
                          duration: 0.14,
                          ease: [0.22, 1, 0.36, 1],
                        }}
                        style={{ willChange: "transform, opacity" }}
                        className={`absolute ${
                          submenuSide === "right"
                            ? "left-[calc(100%+8px)]"
                            : "right-[calc(100%+8px)]"
                        } ${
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
                                  setExecutionMode(m.id);
                                  setConfigMenuOpen(false);
                                  setActiveCat(null);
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
                                  const active = selectedModel === choice.label;
                                  return (
                                    <button
                                      key={choice.key}
                                      type="button"
                                      onClick={() => {
                                        setSelectedModel(choice.label);
                                        setConfigMenuOpen(false);
                                        setActiveCat(null);
                                      }}
                                      className={`w-full flex items-center justify-between px-3 py-1.5 rounded-full text-xs transition ${
                                        active
                                          ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                                          : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/70 hover:text-[var(--text-primary)]"
                                      }`}
                                    >
                                      <span className="truncate font-mono text-[11px] min-w-0">
                                        {choice.label}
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

                        {activeCat === "effort" &&
                          EFFORT_OPTIONS.map((ef) => {
                            const active = effort === ef.id;
                            return (
                              <button
                                key={ef.id}
                                type="button"
                                onClick={() => {
                                  setEffort(ef.id);
                                  setConfigMenuOpen(false);
                                  setActiveCat(null);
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
                                  setContextBudget(ctx.id);
                                  setConfigMenuOpen(false);
                                  setActiveCat(null);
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

              {/* 3. Prompt Profile Toggle (`精简` / `引导`, 1:1 match to main Composer) */}
              <button
                type="button"
                onClick={() => {
                  const next: PromptProfile =
                    promptProfile === "minimal" ? "guided" : "minimal";
                  setPromptProfile(next);
                  onStatusToast(
                    next === "minimal"
                      ? "侧聊提示词已切换为「精简 (minimal.md)」"
                      : "侧聊提示词已切换为「引导 (guided.md)」",
                  );
                }}
                className={`inline-flex items-center gap-1 px-2.5 py-1.5 rounded-full border text-[11px] font-medium shrink-0 transition whitespace-nowrap ${
                  promptProfile === "guided"
                    ? "bg-amber-500/12 border-amber-500/35 text-amber-300 hover:bg-amber-500/18"
                    : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:border-[var(--border-strong)]"
                }`}
                title="切换侧聊提示词档位（精简 / 引导）"
              >
                <Cpu className="w-3 h-3 shrink-0 stroke-[1.75]" />
                <span>{promptProfile === "minimal" ? "精简" : "引导"}</span>
              </button>
            </div>

            {/* Right: 4. Context Ring Gauge + 5. Circular ↑ Send Button (1:1 match to main Composer) */}
            <div className="flex items-center gap-2 shrink-0">
              <div
                className="w-8 h-8 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-center transition"
                title={`侧聊上下文统计：约 ${estimatedUsedTokens.toLocaleString()} / ${contextLimit.toLocaleString()} tokens (${contextPct}%)`}
              >
                <svg className="w-6 h-6 -rotate-90" viewBox="0 0 24 24">
                  <circle
                    cx="12"
                    cy="12"
                    r={ringR}
                    fill="none"
                    stroke="rgba(161,161,161,0.22)"
                    strokeWidth="2.5"
                  />
                  <circle
                    cx="12"
                    cy="12"
                    r={ringR}
                    fill="none"
                    stroke={ringColor}
                    strokeWidth="2.5"
                    strokeLinecap="round"
                    strokeDasharray={ringC}
                    strokeDashoffset={ringOffset}
                  />
                </svg>
              </div>

              <button
                type="button"
                disabled={sending || (!input.trim() && attachments.length === 0)}
                onClick={() => void submitQuestion(input)}
                className="w-8 h-8 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] flex items-center justify-center disabled:opacity-35 disabled:cursor-not-allowed hover:opacity-90 shrink-0 transition"
                title="发送执行 (Enter)"
              >
                {sending ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <ArrowUp className="w-4 h-4" />
                )}
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
