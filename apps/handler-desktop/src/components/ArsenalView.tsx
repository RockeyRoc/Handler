import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  AlertCircle,
  AlertTriangle,
  BookOpen,
  Bot,
  Box,
  Check,
  ChevronDown,
  ChevronRight,
  ChevronUp,
  Copy,
  FolderGit2,
  KeyRound,
  Loader2,
  Play,
  Plug,
  Plus,
  RefreshCw,
  Search,
  Shield,
  Sparkles,
  Star,
  Terminal,
  Trash2,
  Unplug,
  Upload,
  Wand2,
  Wrench,
  X,
  Zap,
} from "lucide-react";
import {
  approveSkillOpt,
  cancelSkillImport,
  configureAgentGateway,
  createCustomSkill,
  cveGetSettings,
  cveSetSettings,
  deleteMcpServer,
  disconnectAgentGateway,
  dispatchToAgent,
  importSkillSource,
  listMcpTemplates,
  listSkillOptProposals,
  probeMcpServer,
  proposeSkillOpt,
  refreshSecurityTools,
  rejectSkillOpt,
  searchOnlineSkills,
  skillsTriggerOpt,
  subscribeSkillImportProgress,
  toggleExternalAgent,
  updateSkillLibraryConfig,
  uploadSkillArchive,
  upsertCustomExternalAgent,
  upsertCustomTool,
} from "../api/bridge";
import type {
  AgentDispatchResultDto,
  ArsenalTab,
  CveSettingsDto,
  ExternalAgentStatusDto,
  GroupTelemetry,
  McpProbeResultDto,
  McpServerConfig,
  MissingSkillRecord,
  OnlineSkillCandidateDto,
  ProviderSummaryDto,
  SecurityToolSpec,
  SecurityToolStatus,
  SkillEnableMode,
  SkillImportProgressEvent,
  SkillIndexEntry,
  SkillLibraryState,
  SkillOptProposal,
  ToolCategory,
  WeaponScriptDto,
} from "../types/handler";
import { AgentBrandIcon, ToolBrandIcon } from "./BrandIcons";
import { AddMcpServerModal } from "./AddMcpServerModal";
import { CapsuleSelect } from "./CapsuleSelect";
import { CapsuleSwitch } from "./CapsuleSwitch";
import { DockerWorkbenchView } from "./DockerWorkbenchView";
import { SkillsCenterPanel } from "../features/skills/SkillsCenterPanel";

interface ArsenalViewProps {
  workspacePath: string;
  selectedRunId: string | null;
  skills: SkillIndexEntry[];
  totalSkillsCount: number;
  skillLibraryState: SkillLibraryState;
  securityTools: SecurityToolStatus[];
  missingSkills: MissingSkillRecord[];
  weaponsScripts: WeaponScriptDto[];
  mcpServers: McpServerConfig[];
  externalAgents: ExternalAgentStatusDto[];
  providers: ProviderSummaryDto[];
  routingGroups: GroupTelemetry[];
  gatewayListen: string;
  egressLocked: boolean;
  initialTab?: ArsenalTab;
  onUpdateExternalAgents: (agents: ExternalAgentStatusDto[]) => void;
  onRefreshBootstrap: () => Promise<void>;
  onInsertPrompt: (text: string) => void;
  onStatusToast: (msg: string) => void;
}

const TOOL_CATEGORY_META: { id: "all" | ToolCategory; label: string }[] = [
  { id: "all", label: "全部" },
  { id: "recon_asset", label: "信息收集" },
  { id: "web_enum", label: "Web 枚举" },
  { id: "vuln_scan", label: "漏洞扫描" },
  { id: "auth_crypto", label: "密码认证" },
  { id: "pwn_binary", label: "逆向与二进制" },
  { id: "lateral_ad", label: "内网横向" },
  { id: "traffic_aux", label: "流量与代理" },
];

export const ArsenalView: React.FC<ArsenalViewProps> = ({
  workspacePath,
  selectedRunId,
  skills,
  totalSkillsCount,
  skillLibraryState,
  securityTools,
  missingSkills,
  weaponsScripts,
  mcpServers,
  externalAgents,
  providers,
  routingGroups,
  gatewayListen,
  egressLocked,
  initialTab,
  onUpdateExternalAgents,
  onRefreshBootstrap,
  onInsertPrompt,
  onStatusToast,
}) => {
  const [tab, setTab] = useState<ArsenalTab>(initialTab ?? "skill");

  useEffect(() => {
    if (initialTab) setTab(initialTab);
  }, [initialTab]);

  // ---- Skill Library State ----
  const [libState, setLibState] = useState<SkillLibraryState>(skillLibraryState);
  const [skillsReloadNonce, setSkillsReloadNonce] = useState(0);

  // ---- Built-in Rust CVE MCP Settings State ----
  const [cveSettings, setCveSettings] = useState<CveSettingsDto | null>(null);
  const [nvdKeyDraft, setNvdKeyDraft] = useState("");
  const [ghTokenDraft, setGhTokenDraft] = useState("");
  const [savingCve, setSavingCve] = useState(false);

  // Add Skill Modal (Image 5)
  const [showAddSkillModal, setShowAddSkillModal] = useState(false);
  const [installHost, setInstallHost] = useState("local");
  const [onlineQuery, setOnlineQuery] = useState("");
  const [onlineCandidates, setOnlineCandidates] = useState<OnlineSkillCandidateDto[]>([]);
  const [searchingOnline, setSearchingOnline] = useState(false);
  const [importSpec, setImportSpec] = useState("");
  const [importing, setImporting] = useState(false);
  const skillFileInputRef = useRef<HTMLInputElement>(null);

  // Custom Skill Creator Sub-Modal
  const [showCreateSkillModal, setShowCreateSkillModal] = useState(false);
  const [newSkillForm, setNewSkillForm] = useState({
    name: "",
    category: "web",
    summary: "",
    triggers: "recon, probe",
    body: "## SOP\n\n1. 先测 Baseline。\n2. 构造 Attack 对比响应差分。",
    offline_ready: true,
  });

  // SkillOpt-Sleep Proposals
  const [optProposals, setOptProposals] = useState<SkillOptProposal[]>([]);
  const [showOptModal, setShowOptModal] = useState(false);
  const [reviewingProposal, setReviewingProposal] =
    useState<SkillOptProposal | null>(null);
  const [rejectReason, setRejectReason] = useState("");

  // ---- Security Tools State (Image 3) ----
  const [toolsList, setToolsList] = useState<SecurityToolStatus[]>(securityTools);
  const [toolCatFilter, setToolCatFilter] = useState<"all" | ToolCategory>("all");
  const [toolQuery, setToolQuery] = useState("");
  const [toolKindFilter, setToolKindFilter] = useState<"all" | "ready" | "missing">("all");
  const [probingTools, setProbingTools] = useState(false);
  const [showAddToolModal, setShowAddToolModal] = useState(false);
  const [customToolForm, setCustomToolForm] = useState<SecurityToolSpec>({
    id: "",
    name: "",
    binary: "",
    category: "recon_asset",
    safe_args_template: "{binary} {target}",
    description: "",
  });

  // ---- MCP Bus State ----
  const [mcpTemplates, setMcpTemplates] = useState<McpServerConfig[]>([]);
  const [showAddMcpModal, setShowAddMcpModal] = useState(false);
  const [editingMcpServer, setEditingMcpServer] = useState<McpServerConfig | null>(null);
  const [mcpProbeResult, setMcpProbeResult] =
    useState<McpProbeResultDto | null>(null);

  // ---- Agent Gateway State (Image 4 + Sapper-v2 + Magpie Dual-Mode) ----
  const [unconfiguredExpanded, setUnconfiguredExpanded] = useState(true);
  const [detailAgent, setDetailAgent] =
    useState<ExternalAgentStatusDto | null>(null);
  const [dispatchPrompt, setDispatchPrompt] = useState("");
  const [dispatching, setDispatching] = useState(false);
  const [dispatchResult, setDispatchResult] =
    useState<AgentDispatchResultDto | null>(null);
  const [showAddAgentModal, setShowAddAgentModal] = useState(false);
  const [switchingAgentId, setSwitchingAgentId] = useState<string | null>(null);
  const [justSwitchedAgentId, setJustSwitchedAgentId] = useState<string | null>(null);
  const [showInstallPanel, setShowInstallPanel] = useState(false);
  const [customAgentForm, setCustomAgentForm] = useState({
    id: "",
    label: "",
    binary: "",
    exec_env: "host",
    specialties: "web, audit",
  });

  useEffect(() => {
    setLibState(skillLibraryState);
  }, [skillLibraryState]);

  useEffect(() => {
    setToolsList(securityTools);
  }, [securityTools]);

  const reloadProposals = useCallback(async () => {
    try {
      const list = await listSkillOptProposals("all", 30);
      setOptProposals(list);
    } catch {
      setOptProposals([]);
    }
  }, []);

  useEffect(() => {
    if (tab === "skill") {
      void reloadProposals();
    } else if (tab === "mcp") {
      if (mcpTemplates.length === 0) {
        void listMcpTemplates()
          .then(setMcpTemplates)
          .catch(() => {});
      }
      void cveGetSettings()
        .then(setCveSettings)
        .catch(() => {});
    }
  }, [tab, reloadProposals, mcpTemplates.length]);

  // Debounced live online marketplace search (Image 5)
  useEffect(() => {
    if (!showAddSkillModal) return;
    let cancelled = false;
    const t = window.setTimeout(async () => {
      setSearchingOnline(true);
      try {
        const res = await searchOnlineSkills(onlineQuery);
        if (!cancelled) setOnlineCandidates(res);
      } catch {
        if (!cancelled) setOnlineCandidates([]);
      } finally {
        if (!cancelled) setSearchingOnline(false);
      }
    }, 220);
    return () => {
      cancelled = true;
      window.clearTimeout(t);
    };
  }, [showAddSkillModal, onlineQuery]);

  const handleSyncLibConfig = async (
    nextMode: SkillEnableMode,
    nextRouter: boolean,
    nextMap?: Record<string, string[]>,
  ) => {
    try {
      const report = await updateSkillLibraryConfig({
        enable_mode: nextMode,
        router_enabled: nextRouter,
        per_skill_agents: nextMap ?? libState.per_skill_agents,
      });
      setLibState(report.state);
      onStatusToast(
        `技能同步完成: ${report.linked_agents.length} 个 Agent 已应用`,
      );
    } catch (e) {
      onStatusToast(`技能同步失败: ${String(e)}`);
    }
  };

  const [importProgress, setImportProgress] = useState<SkillImportProgressEvent | null>(null);
  const [mirrorPrefixInput, setMirrorPrefixInput] = useState("");

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    void subscribeSkillImportProgress((ev) => {
      setImportProgress(ev);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, []);

  const handleCancelImport = async () => {
    try {
      await cancelSkillImport();
      setImportProgress(null);
      setImporting(false);
      onStatusToast("已取消 GitHub Skill 拉取");
    } catch {
      // ignore
    }
  };

  const handleImportSource = async (specOverride?: string) => {
    const spec = (specOverride ?? importSpec).trim();
    if (!spec) return;
    setImporting(true);
    setImportProgress({
      source: spec,
      stage: "init",
      message: "正在初始化异步拉取任务...",
      percent: 8,
    });
    try {
      const res = await importSkillSource(spec, mirrorPrefixInput.trim() || null);
      if (!specOverride) setImportSpec("");
      await onRefreshBootstrap();
      setSkillsReloadNonce((n) => n + 1);
      setShowAddSkillModal(false);
      onStatusToast(`已导入 ${res.indexed_count} 项技能 · 共 ${res.total_in_db} 项`);
    } catch (e) {
      onStatusToast(`导入失败: ${String(e)}`);
    } finally {
      setImporting(false);
      setImportProgress(null);
    }
  };

  const handleUploadSkillFile = async (file: File) => {
    setImporting(true);
    try {
      const buffer = await file.arrayBuffer();
      let binary = "";
      const bytes = new Uint8Array(buffer);
      for (let i = 0; i < bytes.length; i += 1) {
        binary += String.fromCharCode(bytes[i]);
      }
      const b64 = btoa(binary);
      const res = await uploadSkillArchive(file.name, b64);
      await onRefreshBootstrap();
      setSkillsReloadNonce((n) => n + 1);
      setShowAddSkillModal(false);
      onStatusToast(`已解包导入 ${res.indexed_count} 项技能 (${file.name})`);
    } catch (e) {
      onStatusToast(`上传技能包失败: ${String(e)}`);
    } finally {
      setImporting(false);
    }
  };

  const handleCreateCustomSkill = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!newSkillForm.name.trim()) return;
    try {
      await createCustomSkill({
        name: newSkillForm.name.trim(),
        category: newSkillForm.category.trim() || "web-api",
        summary: newSkillForm.summary.trim() || "Custom security SOP",
        triggers: newSkillForm.triggers
          .split(",")
          .map((t) => t.trim())
          .filter(Boolean),
        body: newSkillForm.body,
        offline_ready: newSkillForm.offline_ready,
      });
      setShowCreateSkillModal(false);
      await onRefreshBootstrap();
      setSkillsReloadNonce((n) => n + 1);
      onStatusToast(`已创建技能: ${newSkillForm.name.trim()}`);
    } catch (e) {
      onStatusToast(`创建失败: ${String(e)}`);
    }
  };

  const handleRunSkillOptReflect = async (skillName: string, skillMd?: string) => {
    try {
      const prop = skillMd
        ? await proposeSkillOpt(workspacePath, selectedRunId, skillName, skillMd)
        : await skillsTriggerOpt(workspacePath, selectedRunId, skillName);
      await reloadProposals();
      setReviewingProposal(prop);
      onStatusToast(`SkillOpt 已生成提案 (${prop.token_estimate} tokens)`);
    } catch (e) {
      onStatusToast(`生成提案失败: ${String(e)}`);
    }
  };

  const handleApproveProposal = async (id: string) => {
    try {
      const prop = await approveSkillOpt(id);
      setReviewingProposal(null);
      await reloadProposals();
      setSkillsReloadNonce((n) => n + 1);
      onStatusToast(`已批准写回 /${prop.skill_name}`);
    } catch (e) {
      onStatusToast(`批准失败: ${String(e)}`);
    }
  };

  const handleSaveCveSettings = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingCve(true);
    try {
      const updated = await cveSetSettings({
        enabled: cveSettings?.enabled ?? true,
        nvd_api_key: nvdKeyDraft.trim() ? nvdKeyDraft.trim() : undefined,
        github_token: ghTokenDraft.trim() ? ghTokenDraft.trim() : undefined,
      });
      setCveSettings(updated);
      setNvdKeyDraft("");
      setGhTokenDraft("");
      onStatusToast("CVE MCP 密钥已加密保存至系统保险库 (DPAPI/Keyring)");
    } catch (err) {
      onStatusToast(`保存 CVE MCP 配置失败: ${String(err)}`);
    } finally {
      setSavingCve(false);
    }
  };

  const handleRejectProposal = async (id: string) => {
    try {
      await rejectSkillOpt(id, rejectReason.trim() || "操作员驳回");
      setRejectReason("");
      setReviewingProposal(null);
      await reloadProposals();
      onStatusToast("已驳回补丁提案");
    } catch (e) {
      onStatusToast(`驳回失败: ${String(e)}`);
    }
  };

  // Security Tools counts & grouping (Image 3)
  const toolCategoryCounts = useMemo(() => {
    const map = new Map<string, number>();
    for (const t of toolsList) {
      map.set(t.category, (map.get(t.category) ?? 0) + 1);
    }
    return map;
  }, [toolsList]);

  const filteredTools = useMemo(() => {
    const q = toolQuery.trim().toLowerCase();
    return toolsList.filter((t) => {
      if (toolCatFilter !== "all" && t.category !== toolCatFilter) return false;
      if (toolKindFilter === "ready" && !t.installed) return false;
      if (toolKindFilter === "missing" && t.installed) return false;
      if (q) {
        const hay = `${t.name} ${t.binary} ${t.description} ${t.category_label}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [toolsList, toolCatFilter, toolKindFilter, toolQuery]);

  const groupedTools = useMemo(() => {
    const order = TOOL_CATEGORY_META.filter((c) => c.id !== "all");
    const out: { id: ToolCategory; label: string; items: SecurityToolStatus[] }[] = [];
    for (const meta of order) {
      const items = filteredTools.filter((t) => t.category === meta.id);
      if (items.length > 0) {
        out.push({ id: meta.id as ToolCategory, label: meta.label, items });
      }
    }
    return out;
  }, [filteredTools]);

  const handleRefreshTools = async () => {
    setProbingTools(true);
    try {
      const list = await refreshSecurityTools();
      setToolsList(list);
      const ready = list.filter((t) => t.installed).length;
      onStatusToast(`安全工具探测完成: ${ready}/${list.length} 已就绪`);
    } catch (e) {
      onStatusToast(`探测失败: ${String(e)}`);
    } finally {
      setProbingTools(false);
    }
  };

  const handleAddCustomTool = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!customToolForm.binary.trim()) return;
    const id =
      customToolForm.id.trim() ||
      customToolForm.binary.trim().toLowerCase().replace(/[^a-z0-9_-]+/g, "-");
    try {
      const list = await upsertCustomTool({
        ...customToolForm,
        id,
        name: customToolForm.name.trim() || customToolForm.binary.trim(),
        binary: customToolForm.binary.trim(),
        is_custom: true,
      });
      setToolsList(list);
      setShowAddToolModal(false);
      onStatusToast(`已注册自定义工具: ${customToolForm.binary.trim()}`);
    } catch (e) {
      onStatusToast(`注册失败: ${String(e)}`);
    }
  };

  const handleProbeMcp = async (srv: McpServerConfig) => {
    try {
      const res = await probeMcpServer(srv);
      setMcpProbeResult(res);
      onStatusToast(
        res.reachable
          ? `✅ MCP ${res.server_name} 探测成功 (${res.tools.length} 工具)`
          : `⚠ MCP ${res.server_name} 未连通: ${res.error || "failed"}`,
      );
    } catch (e) {
      onStatusToast(`MCP 探测失败: ${String(e)}`);
    }
  };

  // External Agents split into Magpie "已接入" & "未设置" (Image 4)
  const connectedAgents = useMemo(
    () =>
      externalAgents.filter(
        (a) => a.gateway_bound && a.gateway_capability === "full_gateway",
      ),
    [externalAgents],
  );
  const unconfiguredAgents = useMemo(
    () =>
      externalAgents.filter(
        (a) => !(a.gateway_bound && a.gateway_capability === "full_gateway"),
      ),
    [externalAgents],
  );

  const gatewayModelSelectOptions = useMemo(() => {
    const opts = [{ value: "", label: "跟随主路由" }];
    for (const g of routingGroups) {
      opts.push({ value: `group/${g.name}`, label: `auto/${g.name}` });
    }
    for (const p of providers) {
      for (const m of p.models) {
        opts.push({ value: `${p.id}/${m}`, label: m });
      }
    }
    return opts;
  }, [routingGroups, providers]);

  const runAgentGatewayAction = useCallback(
    async (
      agentId: string,
      action: () => Promise<ExternalAgentStatusDto[]>,
      toastText?: string,
    ) => {
      setSwitchingAgentId(agentId);
      try {
        const updated = await action();
        onUpdateExternalAgents(updated);
        setDetailAgent((prev) =>
          prev && prev.id === agentId
            ? updated.find((a) => a.id === agentId) ?? prev
            : prev,
        );
        setJustSwitchedAgentId(agentId);
        setTimeout(() => {
          setJustSwitchedAgentId((curr) => (curr === agentId ? null : curr));
        }, 1500);
        if (toastText) onStatusToast(toastText);
      } catch (err) {
        onStatusToast(`更新 Agent 接线失败: ${String(err)}`);
      } finally {
        setSwitchingAgentId((curr) => (curr === agentId ? null : curr));
      }
    },
    [onStatusToast, onUpdateExternalAgents],
  );

  const renderDriftBadge = (agent: ExternalAgentStatusDto) => {
    const drift =
      agent.drift_status ||
      (agent.gateway_bound
        ? agent.wiring_mode === "global_takeover"
          ? "wired"
          : "env_isolated"
        : "unwired");
    const isPulsing = justSwitchedAgentId === agent.id;
    const basePulse = isPulsing ? "ring-2 ring-emerald-400/50 animate-pulse" : "";
    switch (drift) {
      case "wired":
        return (
          <span
            className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 text-[10px] ${basePulse}`}
          >
            <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
            已接管全局 (wired)
          </span>
        );
      case "env_isolated":
        return (
          <span
            className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-sky-500/15 text-sky-300 border border-sky-500/30 text-[10px] ${basePulse}`}
          >
            <span className="w-1.5 h-1.5 rounded-full bg-sky-400" />
            隔离环境变量 (env_isolated)
          </span>
        );
      case "replaced_by_magpie":
        return (
          <span
            className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 border border-amber-500/35 text-[10px] ${basePulse}`}
          >
            <AlertTriangle className="w-3 h-3" />
            已被外部网关覆盖
          </span>
        );
      case "unreachable":
        return (
          <span
            className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-rose-500/15 text-rose-300 border border-rose-500/30 text-[10px] ${basePulse}`}
          >
            <AlertCircle className="w-3 h-3" />
            不可达 (unreachable)
          </span>
        );
      default:
        return (
          <span
            className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-white/5 text-[var(--text-muted)] border border-[var(--border-subtle)] text-[10px] ${basePulse}`}
          >
            未接线 (unwired)
          </span>
        );
    }
  };

  const builtinInstallCommands: Array<{
    id: string;
    label: string;
    env: string;
    cmd: string;
  }> = useMemo(() => {
    const known: Array<{ id: string; label: string; env: string; fallback: string }> = [
      {
        id: "claude",
        label: "Claude Code",
        env: "Host / WSL",
        fallback: "npm install -g @anthropic-ai/claude-code",
      },
      {
        id: "codex",
        label: "Codex CLI",
        env: "Host / WSL",
        fallback: "npm install -g @openai/codex",
      },
      {
        id: "opencode",
        label: "OpenCode",
        env: "Host / WSL",
        fallback: "npm install -g opencode-ai",
      },
      {
        id: "gemini",
        label: "Gemini CLI",
        env: "Host / WSL",
        fallback: "npm install -g @google/gemini-cli",
      },
      {
        id: "cyberstrike",
        label: "CyberStrike",
        env: "WSL2 / Docker",
        fallback: "pip install cyberstrike-cli && cyberstrike init",
      },
      {
        id: "openclaw",
        label: "OpenClaw",
        env: "Host / WSL",
        fallback: "npm install -g openclaw",
      },
      {
        id: "grok",
        label: "Grok Build",
        env: "Host / WSL",
        fallback: "npm install -g @xai-official/grok-cli",
      },
    ];
    return known.map((k) => {
      const matched = externalAgents.find((a) => a.id === k.id);
      return {
        id: k.id,
        label: matched?.label || k.label,
        env: matched?.exec_env || k.env,
        cmd: matched?.install_command || k.fallback,
      };
    });
  }, [externalAgents]);

  const stagedProposals = optProposals.filter((p) => p.status === "staged");
  const activeWorkspaceSlug =
    workspacePath
      .replace(/\\/g, "/")
      .replace(/\/+$/, "")
      .split("/")
      .pop() || "default";

  const tabs: { id: ArsenalTab; label: string; icon: React.ReactNode }[] = [
    {
      id: "skill",
      label: `技能`,
      icon: <BookOpen className="w-3.5 h-3.5" />,
    },
    {
      id: "tools",
      label: `软件与工具`,
      icon: <Wrench className="w-3.5 h-3.5" />,
    },
    {
      id: "mcp",
      label: `MCP 总线 (${mcpServers.length + 3})`,
      icon: <Plug className="w-3.5 h-3.5" />,
    },
    {
      id: "docker",
      label: "容器环境",
      icon: <Box className="w-3.5 h-3.5" />,
    },
    {
      id: "agent",
      label: `Agent 网关`,
      icon: <Bot className="w-3.5 h-3.5" />,
    },
  ];

  const renderTogglePill = (checked: boolean, onClick: () => void, disabled = false) => (
    <CapsuleSwitch checked={checked} onChange={onClick} disabled={disabled} />
  );

  return (
    <div className="h-full overflow-y-auto px-6 py-6">
      <div className="max-w-6xl mx-auto space-y-5">
        {/* Clean Header + Top Segmented Capsule Bar (Images 2 & 3) */}
        <div className="space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h1 className="text-xl font-semibold text-[var(--text-primary)] tracking-tight">
                武器库
              </h1>
              <p className="text-xs text-[var(--text-muted)] mt-0.5">
                {tab === "skill"
                  ? `已去重精编 ${skills.length || totalSkillsCount} 项安全技能，支持 14 语义领域导航、7 环节正交筛选与内置文件树详情。`
                  : tab === "tools"
                    ? "预装与实时探测的渗透工具与执行脚本，点开即可带入研究任务。"
                    : tab === "docker"
                      ? "安全断网沙箱与多工具链容器工作台（pwn/forensics/iot/sage/java/deno），支持流式 .tar.zst 离线导入与容器内交互 PTY。"
                      : tab === "agent"
                        ? `打开「接入」后，Handler 网关（http://${gatewayListen}/v1）配置的模型与多 Agent 协同协议（Sapper-v2）将同步就绪。`
                        : "内置 Rust 零依赖 MCP（CVE 漏洞情报 / 知识库 / 容器沙箱）与外部 stdio/SSE 服务管理。"}
              </p>
            </div>
          </div>

          <div className="inline-flex flex-wrap items-center gap-1 p-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]">
            {tabs.map((t) => (
              <button
                key={t.id}
                type="button"
                onClick={() => setTab(t.id)}
                className={`inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full text-xs font-medium transition ${
                  tab === t.id
                    ? "bg-[var(--bg-popover)] text-[var(--text-primary)] shadow-sm border border-[var(--border-strong)]"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                }`}
              >
                {t.icon}
                <span>{t.label}</span>
              </button>
            ))}
          </div>
        </div>

        {/* ================= Tab 1: Redesigned Skills Center ================= */}
        {tab === "skill" && (
          <div className="space-y-4">
            {missingSkills.length > 0 && (
              <div className="px-4 py-2.5 rounded-2xl bg-amber-500/10 border border-amber-500/30 flex flex-wrap items-center gap-2 text-xs">
                <AlertCircle className="w-3.5 h-3.5 text-amber-300 shrink-0" />
                <span className="text-amber-200 font-medium">缺口雷达:</span>
                {missingSkills.map((m) => (
                  <span
                    key={m.name}
                    className="px-2.5 py-0.5 rounded-full bg-amber-500/15 text-[11px] font-mono text-amber-200"
                  >
                    {m.name} ×{m.hit_count}
                  </span>
                ))}
              </div>
            )}
            <SkillsCenterPanel
              key={skillsReloadNonce}
              workspacePath={workspacePath}
              selectedRunId={selectedRunId}
              libState={libState}
              stagedOptCount={stagedProposals.length}
              onToggleRouter={() =>
                void handleSyncLibConfig(libState.enable_mode, !libState.router_enabled)
              }
              onOpenOptModal={() => setShowOptModal(true)}
              onOpenAddSkillModal={() => setShowAddSkillModal(true)}
              onTriggerOpt={(slug) => void handleRunSkillOptReflect(slug)}
              onInsertPrompt={onInsertPrompt}
              onStatusToast={onStatusToast}
            />
          </div>
        )}

        {/* ================= Tab 2: Tools & Software (Image 3 Layout) ================= */}
        {tab === "tools" && (
          <div className="flex flex-col md:flex-row gap-5 items-start">
            {/* Left 7-Domain Sidebar Rail */}
            <aside className="w-full md:w-56 shrink-0 space-y-1 text-xs">
              <button
                type="button"
                onClick={() => setToolCatFilter("all")}
                className={`w-full flex items-center justify-between px-3.5 py-2 rounded-full transition ${
                  toolCatFilter === "all"
                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium border border-[var(--border-subtle)]"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/50 hover:text-[var(--text-primary)]"
                }`}
              >
                <span className="flex items-center gap-2">
                  <Wrench className="w-3.5 h-3.5" />
                  <span>全部</span>
                </span>
                <span className="font-mono text-[11px] text-[var(--text-muted)]">
                  {toolsList.length}
                </span>
              </button>

              <div className="px-3.5 pt-3 pb-1 text-[10px] font-semibold text-[var(--text-muted)] uppercase tracking-wider">
                安全域
              </div>
              {TOOL_CATEGORY_META.filter((c) => c.id !== "all").map((c) => (
                <button
                  key={c.id}
                  type="button"
                  onClick={() => setToolCatFilter(c.id)}
                  className={`w-full flex items-center justify-between px-3.5 py-1.5 rounded-full transition ${
                    toolCatFilter === c.id
                      ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium border border-[var(--border-subtle)]"
                      : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/50 hover:text-[var(--text-primary)]"
                  }`}
                >
                  <span className="truncate">{c.label}</span>
                  <span className="font-mono text-[11px] text-[var(--text-muted)]">
                    {toolCategoryCounts.get(c.id) ?? 0}
                  </span>
                </button>
              ))}
            </aside>

            {/* Right Main Tool Grid */}
            <div className="flex-1 min-w-0 space-y-5">
              <div className="flex flex-wrap items-center justify-between gap-2.5">
                <div className="flex items-center gap-2 px-4 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] flex-1 min-w-[220px] max-w-md">
                  <Search className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                  <input
                    value={toolQuery}
                    onChange={(e) => setToolQuery(e.target.value)}
                    placeholder="搜索软件与工具..."
                    className="flex-1 bg-transparent text-xs text-[var(--text-primary)] outline-none"
                  />
                </div>

                <div className="flex flex-wrap items-center gap-2 text-xs">
                  <CapsuleSelect
                    size="xs"
                    value={toolKindFilter}
                    onChange={(v) => setToolKindFilter(v as "all" | "ready" | "missing")}
                    options={[
                      { value: "all", label: "全部状态" },
                      { value: "ready", label: "仅显示已就绪" },
                      { value: "missing", label: "仅显示未探测到" },
                    ]}
                  />
                  <button
                    type="button"
                    disabled={probingTools}
                    onClick={() => void handleRefreshTools()}
                    className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                  >
                    <RefreshCw className={`w-3.5 h-3.5 ${probingTools ? "animate-spin" : ""}`} />
                    <span>{probingTools ? "探测中..." : "刷新探测"}</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => setShowAddToolModal(true)}
                    className="inline-flex items-center gap-1 px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium"
                  >
                    <Plus className="w-3.5 h-3.5" />
                    <span>自定义工具</span>
                  </button>
                </div>
              </div>

              {groupedTools.length === 0 ? (
                <div className="p-8 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-center text-xs text-[var(--text-muted)]">
                  未匹配到工具，请切换分类或清除筛选条件。
                </div>
              ) : (
                groupedTools.map((grp) => (
                  <section key={grp.id} className="space-y-2.5">
                    <div className="flex items-center justify-between px-1">
                      <div className="flex items-center gap-2">
                        <h3 className="text-sm font-semibold text-[var(--text-primary)]">
                          {grp.label}
                        </h3>
                        <span className="font-mono text-xs text-[var(--text-muted)]">
                          {grp.items.length}
                        </span>
                      </div>
                      {toolCatFilter === "all" && (
                        <button
                          type="button"
                          onClick={() => setToolCatFilter(grp.id)}
                          className="text-xs text-[var(--text-muted)] hover:text-[var(--text-primary)] inline-flex items-center gap-0.5"
                        >
                          查看全部 <ChevronRight className="w-3.5 h-3.5" />
                        </button>
                      )}
                    </div>

                    <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-3">
                      {grp.items.map((tool) => (
                        <div
                          key={tool.id}
                          className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] flex flex-col justify-between gap-3 transition"
                        >
                          <div className="space-y-2 min-w-0">
                            <div className="flex items-center gap-3">
                              <ToolBrandIcon id={tool.binary || tool.id} size={32} />
                              <div className="min-w-0">
                                <div className="text-sm font-semibold text-[var(--text-primary)] truncate">
                                  {tool.name}
                                </div>
                                <div className="text-[11px] font-mono text-[var(--text-muted)] truncate">
                                  {tool.version || `${tool.binary} · ${tool.exec_env}`}
                                </div>
                              </div>
                            </div>
                            <p className="text-[11px] text-[var(--text-secondary)] line-clamp-2 leading-relaxed">
                              {tool.description}
                            </p>
                          </div>

                          <div className="flex items-center justify-between gap-2 pt-1">
                            <span
                              className={`inline-flex items-center gap-1.5 text-[11px] ${
                                tool.installed ? "text-emerald-300" : "text-[var(--text-muted)]"
                              }`}
                            >
                              <span
                                className={`w-1.5 h-1.5 rounded-full ${
                                  tool.installed ? "bg-emerald-400" : "bg-zinc-500"
                                }`}
                              />
                              <span>{tool.installed ? "已就绪" : "命令行工具"}</span>
                            </span>

                            <button
                              type="button"
                              onClick={() =>
                                onInsertPrompt(`使用 ${tool.binary}: \`${tool.safe_args_template}\` `)
                              }
                              className="px-3.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)] transition"
                            >
                              使用
                            </button>
                          </div>
                        </div>
                      ))}
                    </div>
                  </section>
                ))
              )}

              {weaponsScripts.length > 0 && (
                <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2.5">
                  <div className="text-xs font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
                    <Terminal className="w-3.5 h-3.5 text-emerald-400" />
                    <span>Skill 附属武器脚本 ({weaponsScripts.length})</span>
                  </div>
                  <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-2">
                    {weaponsScripts.map((w) => (
                      <button
                        key={w.path}
                        type="button"
                        onClick={() => onInsertPrompt(`执行武器脚本 \`${w.path}\` `)}
                        className="px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] font-mono flex items-center justify-between gap-2 text-left"
                      >
                        <span className="truncate text-[var(--text-primary)]">{w.name}</span>
                        <span className="text-[10px] text-[var(--text-muted)] shrink-0">
                          {w.category}
                        </span>
                      </button>
                    ))}
                  </div>
                </div>
              )}
            </div>
          </div>
        )}

        {/* ================= Tab 3: Visual MCP Bus Add + Probe ================= */}
        {tab === "mcp" && (
          <div className="space-y-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="text-xs text-[var(--text-secondary)]">
                支持 `stdio` 与 `HTTP/SSE` 工具实时探测与 `handler.toml` 热重载；`offline_solo` 自动屏蔽外部网络 MCP。
              </div>
              <button
                type="button"
                onClick={() => {
                  setEditingMcpServer(null);
                  setShowAddMcpModal(true);
                }}
                className="inline-flex items-center gap-1 px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium"
              >
                <Plus className="w-3.5 h-3.5" /> 添加服务器
              </button>
            </div>

            {mcpTemplates.length > 0 && (
              <div className="p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex flex-wrap items-center gap-1.5 text-xs">
                <span className="text-[11px] text-[var(--text-muted)]">
                  推荐安全 MCP 模板:
                </span>
                {mcpTemplates.map((tpl) => (
                  <button
                    key={tpl.name}
                    type="button"
                    onClick={() => {
                      setEditingMcpServer({ ...tpl });
                      setShowAddMcpModal(true);
                    }}
                    className="px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] font-mono text-[11px]"
                  >
                    + {tpl.name}
                  </button>
                ))}
              </div>
            )}

            {/* Built-in Rust Native MCP Servers (CVE / KB / Docker) */}
            <form
              onSubmit={(e) => void handleSaveCveSettings(e)}
              className="p-4 rounded-2xl bg-[var(--bg-card)] border border-emerald-500/30 space-y-3"
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="space-y-0.5">
                  <div className="flex items-center gap-2">
                    <Shield className="w-4 h-4 text-emerald-400" />
                    <span className="text-sm font-semibold text-[var(--text-primary)]">
                      Built-in Rust CVE MCP (`cve:*`)
                    </span>
                    <span className="px-2.5 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/30 text-[10px] font-mono text-emerald-300">
                      9 Tools · 零 Python 依赖 · 默认开启
                    </span>
                  </div>
                  <div className="text-[11px] text-[var(--text-secondary)]">
                    支持 `cve_lookup` / `cve_search` / `cve_enrich` (NVD+EPSS+KEV+PoC) / `cve_prioritize` / `osv_batch` / `cve_trending` / 离线 `cvss_parse` / `cve_to_attack` / `cve_save_to_kb`。
                  </div>
                </div>
                {renderTogglePill(cveSettings?.enabled ?? true, () => {
                  const nextEnabled = !(cveSettings?.enabled ?? true);
                  void cveSetSettings({ enabled: nextEnabled })
                    .then((u) => {
                      setCveSettings(u);
                      onStatusToast(nextEnabled ? "已启用内置 CVE MCP" : "已停用内置 CVE MCP");
                    })
                    .catch((err) => onStatusToast(`切换失败: ${String(err)}`));
                })}
              </div>

              <div className="grid grid-cols-1 md:grid-cols-3 gap-2 pt-1">
                <div className="relative">
                  <KeyRound className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-3.5 top-1/2 -translate-y-1/2" />
                  <input
                    type="password"
                    value={nvdKeyDraft}
                    onChange={(e) => setNvdKeyDraft(e.target.value)}
                    placeholder={
                      cveSettings?.has_nvd_api_key
                        ? "NVD_API_KEY 已配置（留空保持不变）"
                        : "可选 NVD_API_KEY（提升速率上限）"
                    }
                    className="w-full pl-9 pr-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
                  />
                </div>
                <div className="relative">
                  <KeyRound className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-3.5 top-1/2 -translate-y-1/2" />
                  <input
                    type="password"
                    value={ghTokenDraft}
                    onChange={(e) => setGhTokenDraft(e.target.value)}
                    placeholder={
                      cveSettings?.has_github_token
                        ? "GITHUB_TOKEN 已配置（留空保持不变）"
                        : "可选 GITHUB_TOKEN（PoC 检索防限流）"
                    }
                    className="w-full pl-9 pr-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
                  />
                </div>
                <div className="flex items-center justify-end">
                  <button
                    type="submit"
                    disabled={savingCve || (!nvdKeyDraft.trim() && !ghTokenDraft.trim())}
                    className="px-4 py-1.5 rounded-full bg-[var(--bg-popover)] hover:bg-[var(--accent-primary)] hover:text-[var(--accent-fg)] border border-[var(--border-strong)] text-xs font-medium text-[var(--text-primary)] disabled:opacity-45 transition"
                  >
                    {savingCve ? "加密保存中..." : "保存密钥至系统保险库"}
                  </button>
                </div>
              </div>
            </form>

            <div className="space-y-2.5">
              {mcpServers.map((m) => {
                const blocked = egressLocked && !m.offline_safe;
                return (
                  <div
                    key={m.name}
                    className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-3"
                  >
                    <div className="space-y-1 min-w-0">
                      <div className="flex items-center gap-2">
                        <Plug className="w-4 h-4 text-sky-400" />
                        <span className="text-sm font-semibold font-mono text-[var(--text-primary)]">
                          {m.name}
                        </span>
                        <span className="px-2.5 py-0.5 rounded-full bg-[var(--bg-canvas)] text-[10px] font-mono text-[var(--text-muted)]">
                          {m.transport}
                        </span>
                      </div>
                      <div className="text-xs font-mono text-[var(--text-secondary)] truncate">
                        {m.command
                          ? `${m.command} ${m.args.join(" ")}`
                          : m.url || "configured"}
                      </div>
                    </div>

                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() => void handleProbeMcp(m)}
                        className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px]"
                      >
                        <Activity className="w-3 h-3 text-emerald-400" /> 探测工具
                      </button>
                      <span
                        className={`px-3 py-1 rounded-full text-[11px] font-medium border ${
                          blocked
                            ? "bg-amber-500/15 border-amber-500/35 text-amber-300"
                            : m.offline_safe
                              ? "bg-emerald-500/15 border-emerald-500/35 text-emerald-300"
                              : "bg-sky-500/15 border-sky-500/35 text-sky-300"
                        }`}
                      >
                        {blocked
                          ? "断网锁定已隔离"
                          : m.offline_safe
                            ? "Offline Safe"
                            : "Online Only"}
                      </span>
                      <button
                        type="button"
                        onClick={async () => {
                          await deleteMcpServer(m.name);
                          await onRefreshBootstrap();
                          onStatusToast(`已删除 MCP: ${m.name}`);
                        }}
                        className="p-1.5 rounded-full bg-rose-500/10 border border-rose-500/30 text-rose-300"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>

            {mcpProbeResult && !showAddMcpModal && (
              <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-strong)] space-y-2 text-xs">
                <div className="flex items-center justify-between font-mono">
                  <span>
                    {mcpProbeResult.reachable ? "✅" : "❌"} {mcpProbeResult.server_name} (
                    {mcpProbeResult.latency_ms}ms · tools={mcpProbeResult.tools.length})
                  </span>
                  <button
                    type="button"
                    onClick={() => setMcpProbeResult(null)}
                    className="text-[var(--text-muted)]"
                  >
                    关闭
                  </button>
                </div>
                {mcpProbeResult.error ? (
                  <div className="text-rose-300 font-mono text-[11px]">
                    {mcpProbeResult.error}
                  </div>
                ) : (
                  <div className="flex flex-wrap gap-1.5">
                    {mcpProbeResult.tools.map((t) => (
                      <span
                        key={t.qualified_name}
                        className="px-2.5 py-0.5 rounded-full bg-[var(--bg-canvas)] font-mono text-[11px] text-emerald-300"
                      >
                        {t.qualified_name}
                      </span>
                    ))}
                  </div>
                )}
              </div>
            )}
          </div>
        )}

        {/* ================= Tab 4: Docker Workbench (容器环境) ================= */}
        {tab === "docker" && (
          <DockerWorkbenchView
            workspaceSlug={activeWorkspaceSlug}
            onStatusToast={onStatusToast}
          />
        )}

        {/* ================= Tab 5: Magpie + Sapper-v2 Unified Agent Gateway (Image 4) ================= */}
        {tab === "agent" && (
          <div className="space-y-4 max-w-4xl">
            <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-[var(--text-secondary)]">
              <span>
                打开「接入」后，Handler 中配置的模型将作为 <code className="font-mono text-[var(--text-primary)]">handler</code> 供应商注入环境变量，并支持 Sapper-v2 协议直接拉起非交互多 Agent 协同。
              </span>
              <button
                type="button"
                onClick={() => setShowAddAgentModal(true)}
                className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)] shrink-0"
              >
                <Plus className="w-3.5 h-3.5" /> 添加 Agent
              </button>
            </div>

            {/* Connected Section */}
            <div className="rounded-2xl bg-[var(--bg-card)]/60 border border-[var(--border-subtle)] divide-y divide-[var(--border-subtle)]">
              {connectedAgents.map((agent) => {
                const wiringMode =
                  agent.wiring_mode === "global_takeover"
                    ? "global_takeover"
                    : "env_isolated";
                const isSwitching = switchingAgentId === agent.id;
                const justSwitched = justSwitchedAgentId === agent.id;
                const showDisconnectRestore =
                  Boolean(agent.has_stash) || wiringMode === "global_takeover";
                return (
                  <div
                    key={agent.id}
                    className={`px-4 py-3.5 flex flex-wrap items-center justify-between gap-3 transition-all duration-300 ${
                      justSwitched ? "bg-emerald-500/5" : ""
                    }`}
                  >
                    <div className="flex items-center gap-3 min-w-0 flex-1">
                      <AgentBrandIcon id={agent.id} size={28} />
                      <div className="min-w-0 space-y-1">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="text-sm font-semibold text-[var(--text-primary)]">
                            {agent.label}
                          </span>
                          {agent.version && (
                            <span className="text-[11px] text-[var(--text-muted)] font-mono">
                              {agent.version}
                            </span>
                          )}
                          {renderDriftBadge(agent)}
                          {isSwitching && (
                            <Loader2 className="w-3.5 h-3.5 text-emerald-400 animate-spin" />
                          )}
                        </div>
                        <div className="flex flex-wrap items-center gap-2 text-[11px] text-[var(--text-muted)]">
                          <span>{agent.exec_env}</span>
                          {!agent.installed && (
                            <span className="text-amber-300/90">· 未检测到本地二进制</span>
                          )}
                          {agent.magpie_detected && (
                            <span className="inline-flex items-center gap-1 text-amber-300">
                              · 检测到外部本地网关配置
                              {wiringMode === "env_isolated"
                                ? "，当前隔离模式安全共存"
                                : "，已备份原配置至 agent_stash.json"}
                            </span>
                          )}
                        </div>
                      </div>
                    </div>

                    <div className="flex flex-wrap items-center gap-2">
                      <CapsuleSelect
                        size="xs"
                        value={wiringMode}
                        onChange={(val) => {
                          const mode =
                            val === "global_takeover" ? "global_takeover" : "env_isolated";
                          void runAgentGatewayAction(
                            agent.id,
                            () =>
                              configureAgentGateway({
                                agent_id: agent.id,
                                gateway_bound: true,
                                bound_model: agent.bound_model ?? null,
                                enabled: true,
                                wiring_mode: mode,
                              }),
                            mode === "global_takeover"
                              ? `${agent.label} 已切换为接管全局配置（已备份原配置）`
                              : `${agent.label} 已切换为隔离环境变量模式（不改动全局配置）`,
                          );
                        }}
                        options={[
                          {
                            value: "env_isolated",
                            label: "隔离环境变量 (默认·不改动全局配置)",
                          },
                          {
                            value: "global_takeover",
                            label: "接管全局配置",
                          },
                        ]}
                        className="min-w-[205px]"
                      />

                      <button
                        type="button"
                        onClick={() => {
                          setDetailAgent(agent);
                          setDispatchResult(null);
                        }}
                        className="inline-flex items-center gap-0.5 text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] px-1.5"
                      >
                        详情 <ChevronRight className="w-3.5 h-3.5" />
                      </button>

                      <CapsuleSelect
                        size="xs"
                        value={agent.bound_model ?? ""}
                        onChange={(val) => {
                          void runAgentGatewayAction(
                            agent.id,
                            () =>
                              configureAgentGateway({
                                agent_id: agent.id,
                                gateway_bound: true,
                                bound_model: val || null,
                                enabled: agent.enabled,
                                wiring_mode: wiringMode,
                              }),
                            `已绑定 ${agent.label} 模型: ${val || "跟随主路由"}`,
                          );
                        }}
                        options={gatewayModelSelectOptions}
                        className="min-w-[130px]"
                      />

                      {showDisconnectRestore && (
                        <button
                          type="button"
                          disabled={isSwitching}
                          onClick={() => {
                            void runAgentGatewayAction(
                              agent.id,
                              () => disconnectAgentGateway(agent.id),
                              `已断开 ${agent.label} 并无损还原备份配置`,
                            );
                          }}
                          className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-amber-500/15 border border-amber-500/35 text-amber-200 hover:bg-amber-500/25 text-[11px] transition disabled:opacity-50"
                          title="撤销全局配置接管并从 agent_stash.json 无损还原原配置"
                        >
                          <Unplug className="w-3 h-3" />
                          <span>断开并还原</span>
                        </button>
                      )}

                      {renderTogglePill(agent.enabled, () => {
                        void runAgentGatewayAction(agent.id, () =>
                          configureAgentGateway({
                            agent_id: agent.id,
                            gateway_bound: !agent.enabled,
                            bound_model: agent.bound_model ?? null,
                            enabled: !agent.enabled,
                            wiring_mode: wiringMode,
                          }),
                        );
                      })}
                    </div>
                  </div>
                );
              })}
            </div>

            {/* Collapsible Divider ("收起 ^" | "管理") */}
            <div className="flex items-center justify-center relative py-1 text-xs">
              <button
                type="button"
                onClick={() => setUnconfiguredExpanded((v) => !v)}
                className="inline-flex items-center gap-1 text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
              >
                <span>{unconfiguredExpanded ? "收起" : `展开 (${unconfiguredAgents.length})`}</span>
                {unconfiguredExpanded ? (
                  <ChevronUp className="w-3.5 h-3.5" />
                ) : (
                  <ChevronDown className="w-3.5 h-3.5" />
                )}
              </button>
              <button
                type="button"
                onClick={() => setShowAddAgentModal(true)}
                className="absolute right-0 text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              >
                管理
              </button>
            </div>

            {/* Unconfigured Section */}
            {unconfiguredExpanded && (
              <div className="space-y-1.5">
                <div className="text-xs text-[var(--text-muted)] px-1">未设置</div>
                <div className="rounded-2xl bg-[var(--bg-card)]/40 border border-[var(--border-subtle)] divide-y divide-[var(--border-subtle)]/70">
                  {unconfiguredAgents.map((agent) => {
                    const canBind = agent.gateway_capability === "full_gateway";
                    const accountOnly = agent.gateway_capability === "account_only";
                    const wiringMode =
                      agent.wiring_mode === "global_takeover"
                        ? "global_takeover"
                        : "env_isolated";
                    const isSwitching = switchingAgentId === agent.id;
                    const justSwitched = justSwitchedAgentId === agent.id;
                    const showDisconnectRestore =
                      Boolean(agent.has_stash) || wiringMode === "global_takeover";
                    return (
                      <div
                        key={agent.id}
                        className={`px-4 py-3 flex flex-wrap items-center justify-between gap-3 transition-all duration-300 ${
                          justSwitched ? "bg-emerald-500/5" : ""
                        }`}
                      >
                        <div className="flex items-center gap-3 min-w-0 flex-1">
                          <AgentBrandIcon id={agent.id} size={26} />
                          <div className="min-w-0 space-y-1">
                            <div className="flex flex-wrap items-center gap-2">
                              <span className="text-sm font-medium text-[var(--text-primary)] truncate">
                                {agent.label}
                              </span>
                              {agent.version && (
                                <span className="text-[11px] font-mono text-[var(--text-muted)]">
                                  {agent.version}
                                </span>
                              )}
                              {renderDriftBadge(agent)}
                              {isSwitching && (
                                <Loader2 className="w-3.5 h-3.5 text-emerald-400 animate-spin" />
                              )}
                            </div>
                            <div className="flex flex-wrap items-center gap-2 text-[11px] text-[var(--text-muted)]">
                              <span>
                                {accountOnly
                                  ? `未接入 · 仅支持账户模式`
                                  : agent.gateway_capability === "unsupported"
                                    ? `仅支持自身模型，网关暂不可接管`
                                    : agent.installed
                                      ? `已检测到二进制 · ${agent.exec_env}`
                                      : `未安装本地二进制 · 可预置隔离环境`}
                              </span>
                              {agent.magpie_detected && (
                                <span className="text-amber-300">· 检测到外部本地网关</span>
                              )}
                              {canBind && (
                                <button
                                  type="button"
                                  onClick={() => {
                                    setDetailAgent(agent);
                                    setDispatchResult(null);
                                  }}
                                  className="inline-flex items-center gap-0.5 text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                                >
                                  详情 <ChevronRight className="w-3 h-3" />
                                </button>
                              )}
                            </div>
                          </div>
                        </div>

                        <div className="flex flex-wrap items-center gap-2.5 shrink-0">
                          {canBind && (
                            <CapsuleSelect
                              size="xs"
                              value={wiringMode}
                              onChange={(val) => {
                                const mode =
                                  val === "global_takeover"
                                    ? "global_takeover"
                                    : "env_isolated";
                                void runAgentGatewayAction(
                                  agent.id,
                                  () =>
                                    configureAgentGateway({
                                      agent_id: agent.id,
                                      gateway_bound: true,
                                      bound_model: agent.bound_model ?? null,
                                      enabled: true,
                                      wiring_mode: mode,
                                    }),
                                  `已按「${mode === "global_takeover" ? "接管全局配置" : "隔离环境变量"}」接入 ${agent.label}`,
                                );
                              }}
                              options={[
                                {
                                  value: "env_isolated",
                                  label: "隔离环境变量 (默认·不改动全局配置)",
                                },
                                {
                                  value: "global_takeover",
                                  label: "接管全局配置",
                                },
                              ]}
                              className="min-w-[205px]"
                            />
                          )}

                          {accountOnly ? (
                            <span className="px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)]">
                              仅切换账号
                            </span>
                          ) : canBind ? (
                            <CapsuleSelect
                              size="xs"
                              value={agent.bound_model ?? ""}
                              onChange={(val) => {
                                void runAgentGatewayAction(
                                  agent.id,
                                  () =>
                                    configureAgentGateway({
                                      agent_id: agent.id,
                                      gateway_bound: true,
                                      bound_model: val || null,
                                      enabled: true,
                                      wiring_mode: wiringMode,
                                    }),
                                  `已将 ${agent.label} 接入本地网关`,
                                );
                              }}
                              options={gatewayModelSelectOptions.map((o) =>
                                o.value === "" ? { ...o, label: "默认" } : o,
                              )}
                              className="min-w-[120px]"
                            />
                          ) : (
                            <span className="text-xs text-[var(--text-muted)]">不能接入</span>
                          )}

                          {showDisconnectRestore && (
                            <button
                              type="button"
                              disabled={isSwitching}
                              onClick={() => {
                                void runAgentGatewayAction(
                                  agent.id,
                                  () => disconnectAgentGateway(agent.id),
                                  `已断开 ${agent.label} 并还原原始配置`,
                                );
                              }}
                              className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-amber-500/15 border border-amber-500/35 text-amber-200 hover:bg-amber-500/25 text-[11px] transition disabled:opacity-50"
                            >
                              <Unplug className="w-3 h-3" />
                              <span>断开并还原</span>
                            </button>
                          )}

                          {agent.gateway_capability !== "unsupported" &&
                            renderTogglePill(false, () => {
                              if (canBind) {
                                void runAgentGatewayAction(
                                  agent.id,
                                  () =>
                                    configureAgentGateway({
                                      agent_id: agent.id,
                                      gateway_bound: true,
                                      bound_model: agent.bound_model ?? null,
                                      enabled: true,
                                      wiring_mode: wiringMode,
                                    }),
                                  `已将 ${agent.label} 接入 :6520 网关 (${wiringMode})`,
                                );
                              } else {
                                void runAgentGatewayAction(agent.id, () =>
                                  toggleExternalAgent(agent.id, !agent.enabled),
                                );
                              }
                            })}
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
            )}

            {/* Collapsible "安装其他 Agent" Drawer */}
            <div className="rounded-2xl bg-[var(--bg-card)]/40 border border-[var(--border-subtle)] overflow-hidden">
              <button
                type="button"
                onClick={() => setShowInstallPanel((v) => !v)}
                className="w-full px-4 py-3 flex items-center justify-between text-xs text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)]/40 transition"
              >
                <span className="inline-flex items-center gap-2 font-medium">
                  <Terminal className="w-3.5 h-3.5 text-emerald-400" />
                  安装其他 Agent（一键复制 npm / pip 安装命令）
                </span>
                {showInstallPanel ? (
                  <ChevronUp className="w-4 h-4 text-[var(--text-muted)]" />
                ) : (
                  <ChevronDown className="w-4 h-4 text-[var(--text-muted)]" />
                )}
              </button>
              {showInstallPanel && (
                <div className="px-4 pb-4 pt-1 grid grid-cols-1 md:grid-cols-2 gap-2.5 border-t border-[var(--border-subtle)]/70">
                  {builtinInstallCommands.map((item) => (
                    <div
                      key={item.id}
                      className="p-3 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between gap-2 min-w-0"
                    >
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="flex items-center gap-2 text-xs font-medium text-[var(--text-primary)]">
                          <span className="truncate">{item.label}</span>
                          <span className="text-[10px] px-1.5 py-0.5 rounded bg-white/5 text-[var(--text-muted)]">
                            {item.env}
                          </span>
                        </div>
                        <div className="font-mono text-[11px] text-emerald-300 truncate">
                          {item.cmd}
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() => {
                          void navigator.clipboard?.writeText(item.cmd);
                          onStatusToast(`已复制 ${item.label} 安装命令`);
                        }}
                        className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-secondary)] shrink-0"
                      >
                        <Copy className="w-3 h-3" />
                        <span>复制</span>
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        )}
      </div>

      {/* ================= Modals ================= */}

      {/* Image 5: "+ 添加技能" 2-Column Marketplace + Upload Modal */}
      {showAddSkillModal && (
        <div className="fixed inset-0 z-50 bg-black/65 backdrop-blur-sm flex items-center justify-center p-4">
          <div className="w-full max-w-2xl rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-6 space-y-5 shadow-2xl animate-popover-in text-xs">
            <div className="flex items-start justify-between">
              <div className="space-y-1">
                <h2 className="text-base font-semibold text-[var(--text-primary)]">
                  添加技能
                </h2>
                <p className="text-xs text-[var(--text-muted)]">
                  从在线市场、GitHub 或本地技能包添加，也可以让智能体在任务里为你制作。
                </p>
              </div>
              <button
                type="button"
                onClick={() => setShowAddSkillModal(false)}
                className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="flex items-center gap-2 text-xs">
              <span className="text-[var(--text-secondary)]">安装到</span>
              <CapsuleSelect
                size="xs"
                value={installHost}
                onChange={setInstallHost}
                options={[
                  { value: "local", label: "本机 (~/.handler/skills)" },
                  { value: "wsl_kali", label: "WSL2 Kali 工作区" },
                ]}
              />
            </div>

            <div className="grid grid-cols-1 md:grid-cols-2 gap-5">
              {/* Left Column: Live Online Skill Marketplace Search */}
              <div className="space-y-3">
                <div className="flex items-center gap-1.5 font-medium text-[var(--text-primary)]">
                  <Search className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                  <span>搜索技能市场</span>
                </div>
                <input
                  value={onlineQuery}
                  onChange={(e) => setOnlineQuery(e.target.value)}
                  placeholder="搜索 GitHub / 技能市场（输入关键词）"
                  className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
                />
                <div className="rounded-2xl bg-[var(--bg-canvas)]/50 border border-[var(--border-subtle)] p-2 space-y-1.5 max-h-60 overflow-y-auto">
                  {searchingOnline ? (
                    <div className="py-10 text-center text-[var(--text-muted)]">
                      正在检索在线技能仓库...
                    </div>
                  ) : onlineCandidates.length === 0 ? (
                    <div className="py-10 text-center text-[var(--text-muted)]">
                      输入至少 2 个字符开始联网检索
                    </div>
                  ) : (
                    onlineCandidates.map((cand) => (
                      <div
                        key={cand.full_name}
                        className="p-2.5 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-start justify-between gap-2"
                      >
                        <div className="min-w-0 space-y-0.5">
                          <div className="flex items-center gap-1.5">
                            <span className="font-semibold text-[var(--text-primary)] truncate">
                              {cand.full_name}
                            </span>
                            {cand.source && (
                              <span
                                className={`px-1.5 py-0.2 rounded-full text-[9.5px] font-mono shrink-0 ${
                                  cand.source.includes("离线")
                                    ? "bg-amber-500/15 text-amber-300"
                                    : "bg-sky-500/15 text-sky-300"
                                }`}
                              >
                                {cand.source}
                              </span>
                            )}
                            {cand.stars > 0 && (
                              <span className="inline-flex items-center gap-0.5 text-[10px] text-amber-300 font-mono shrink-0">
                                <Star className="w-2.5 h-2.5" />
                                {cand.stars}
                              </span>
                            )}
                          </div>
                          <p className="text-[11px] text-[var(--text-muted)] line-clamp-2">
                            {cand.description}
                          </p>
                        </div>
                        <button
                          type="button"
                          disabled={importing}
                          onClick={() => void handleImportSource(cand.url)}
                          className="px-3 py-1 rounded-full bg-[var(--bg-popover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)] shrink-0"
                        >
                          拉取
                        </button>
                      </div>
                    ))
                  )}
                </div>
              </div>

              {/* Right Column: GitHub Pull / Upload Archive / Agent Create */}
              <div className="space-y-4">
                <div className="space-y-2">
                  <div className="flex items-center gap-1.5 font-medium text-[var(--text-primary)]">
                    <FolderGit2 className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                    <span>从 GitHub 引入</span>
                  </div>
                  <div className="flex items-center gap-2">
                    <input
                      value={importSpec}
                      onChange={(e) => setImportSpec(e.target.value)}
                      placeholder="https://github.com/user/skill 或 owner/repo"
                      className="flex-1 px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11px] text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
                    />
                    {importing ? (
                      <button
                        type="button"
                        onClick={() => void handleCancelImport()}
                        className="px-4 py-2 rounded-full bg-rose-500/20 border border-rose-500/40 text-rose-200 font-medium hover:bg-rose-500/30 shrink-0"
                      >
                        取消
                      </button>
                    ) : (
                      <button
                        type="button"
                        disabled={!importSpec.trim()}
                        onClick={() => void handleImportSource()}
                        className="px-4 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)] font-medium disabled:opacity-40 shrink-0"
                      >
                        拉取
                      </button>
                    )}
                  </div>
                  <input
                    value={mirrorPrefixInput}
                    onChange={(e) => setMirrorPrefixInput(e.target.value)}
                    placeholder="可选 GitHub 加速镜像前缀（留空自动回退内置镜像，如 https://ghfast.top）"
                    className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[10.5px] text-[var(--text-secondary)] outline-none focus:border-[var(--border-strong)]"
                  />
                  {importing && importProgress && (
                    <div className="p-2.5 rounded-xl bg-[var(--bg-canvas)] border border-sky-500/30 space-y-1.5">
                      <div className="flex items-center justify-between text-[10.5px]">
                        <span className="text-sky-300 truncate">{importProgress.message}</span>
                        <span className="font-mono text-[var(--text-muted)] shrink-0">
                          {importProgress.percent}%
                        </span>
                      </div>
                      <div className="h-1.5 rounded-full bg-white/10 overflow-hidden">
                        <div
                          className="h-full rounded-full bg-sky-400 transition-all duration-200"
                          style={{ width: `${Math.max(6, importProgress.percent)}%` }}
                        />
                      </div>
                    </div>
                  )}
                  <p className="text-[11px] text-[var(--text-muted)]">
                    优先拉取单文件 registry.json / raw 索引（8s 连接 / 25s 超时 + 镜像兜底），支持随时取消不卡死 UI
                  </p>
                </div>

                <div className="pt-2 border-t border-[var(--border-subtle)] flex items-center justify-between gap-3">
                  <div className="space-y-0.5">
                    <div className="flex items-center gap-1.5 font-medium text-[var(--text-primary)]">
                      <Upload className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                      <span>上传技能包</span>
                    </div>
                    <p className="text-[11px] text-[var(--text-muted)]">
                      选择 `.zip` 技能包或 `.md` 文件，解析后直接安装
                    </p>
                  </div>
                  <input
                    ref={skillFileInputRef}
                    type="file"
                    accept=".zip,.md"
                    className="hidden"
                    onChange={(e) => {
                      const f = e.target.files?.[0];
                      if (f) void handleUploadSkillFile(f);
                      e.target.value = "";
                    }}
                  />
                  <button
                    type="button"
                    disabled={importing}
                    onClick={() => skillFileInputRef.current?.click()}
                    className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)] shrink-0"
                  >
                    选择文件
                  </button>
                </div>

                <div className="pt-2 border-t border-[var(--border-subtle)] flex items-center justify-between gap-3">
                  <div className="space-y-0.5">
                    <div className="flex items-center gap-1.5 font-medium text-[var(--text-primary)]">
                      <Wand2 className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                      <span>让智能体制作</span>
                    </div>
                    <p className="text-[11px] text-[var(--text-muted)]">
                      编写自定义 SKILL.md 模板或直接交由 Agent 编写并验证
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      setShowAddSkillModal(false);
                      setShowCreateSkillModal(true);
                    }}
                    className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)] shrink-0"
                  >
                    去创建
                  </button>
                </div>
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Create Custom Skill Modal */}
      {showCreateSkillModal && (
        <div className="fixed inset-0 z-50 bg-black/60 backdrop-blur-sm flex items-center justify-center p-4">
          <form
            onSubmit={handleCreateCustomSkill}
            className="w-full max-w-lg rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-5 space-y-3 text-xs"
          >
            <div className="flex items-center justify-between">
              <span className="text-sm font-semibold text-[var(--text-primary)]">
                创建自定义技能 (~/.handler/skills/)
              </span>
              <button type="button" onClick={() => setShowCreateSkillModal(false)}>
                <X className="w-4 h-4 text-[var(--text-muted)]" />
              </button>
            </div>
            <div className="grid grid-cols-2 gap-2.5">
              <input
                required
                value={newSkillForm.name}
                onChange={(e) => setNewSkillForm({ ...newSkillForm, name: e.target.value })}
                placeholder="技能名 (e.g. ssrf-cloud-meta)"
                className="px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
              />
              <input
                value={newSkillForm.category}
                onChange={(e) => setNewSkillForm({ ...newSkillForm, category: e.target.value })}
                placeholder="分类 (web / recon / pwn)"
                className="px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
              />
            </div>
            <input
              value={newSkillForm.summary}
              onChange={(e) => setNewSkillForm({ ...newSkillForm, summary: e.target.value })}
              placeholder="L0 一句话摘要"
              className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
            />
            <input
              value={newSkillForm.triggers}
              onChange={(e) => setNewSkillForm({ ...newSkillForm, triggers: e.target.value })}
              placeholder="触发关键词 (逗号分隔)"
              className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none"
            />
            <textarea
              rows={5}
              value={newSkillForm.body}
              onChange={(e) => setNewSkillForm({ ...newSkillForm, body: e.target.value })}
              className="w-full p-3 rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none"
            />
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setShowCreateSkillModal(false)}
                className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]"
              >
                取消
              </button>
              <button
                type="submit"
                className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium"
              >
                保存技能
              </button>
            </div>
          </form>
        </div>
      )}

      {/* SkillOpt Proposals Drawer Modal */}
      {showOptModal && (
        <div className="fixed inset-0 z-50 bg-black/60 backdrop-blur-sm flex items-center justify-center p-4">
          <div className="w-full max-w-xl rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-5 space-y-3 text-xs">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2">
                <Sparkles className="w-4 h-4 text-amber-400" />
                <span className="text-sm font-semibold text-[var(--text-primary)]">
                  SkillOpt 静默蒸馏待审提案 ({stagedProposals.length})
                </span>
              </div>
              <button type="button" onClick={() => setShowOptModal(false)}>
                <X className="w-4 h-4 text-[var(--text-muted)]" />
              </button>
            </div>
            <div className="flex justify-end">
              <button
                type="button"
                onClick={() =>
                  void handleRunSkillOptReflect(
                    skills[0]?.meta.name || "sqli-three-gate",
                    skills[0]?.skill_md_path,
                  )
                }
                className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-full bg-amber-500/15 border border-amber-500/35 text-amber-300"
              >
                <Sparkles className="w-3 h-3" /> 从最近任务轨迹生成 Staged Diff
              </button>
            </div>
            <div className="space-y-2 max-h-72 overflow-y-auto">
              {optProposals.length === 0 ? (
                <div className="py-8 text-center text-[var(--text-muted)]">
                  暂无待审进化提案
                </div>
              ) : (
                optProposals.map((p) => (
                  <div
                    key={p.id}
                    className="p-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-between gap-2"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] text-[10px] font-mono text-amber-300">
                          {p.status}
                        </span>
                        <span className="font-mono font-semibold text-[var(--text-primary)]">
                          /{p.skill_name}
                        </span>
                      </div>
                      <div className="text-[11px] text-[var(--text-secondary)] truncate mt-0.5">
                        {p.rationale}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => {
                        setShowOptModal(false);
                        setReviewingProposal(p);
                      }}
                      className="px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] shrink-0"
                    >
                      审阅
                    </button>
                  </div>
                ))
              )}
            </div>
          </div>
        </div>
      )}

      {/* SkillOpt Diff Review Modal */}
      {reviewingProposal && (
        <div className="fixed inset-0 z-50 bg-black/65 backdrop-blur-sm flex items-center justify-center p-4">
          <div className="w-full max-w-2xl rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-5 space-y-3 text-xs">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2">
                <Sparkles className="w-4 h-4 text-amber-400" />
                <span className="text-sm font-semibold text-[var(--text-primary)]">
                  SkillOpt Diff 审核 · /{reviewingProposal.skill_name}
                </span>
              </div>
              <button type="button" onClick={() => setReviewingProposal(null)}>
                <X className="w-4 h-4 text-[var(--text-muted)]" />
              </button>
            </div>
            <p className="text-[11px] text-[var(--text-secondary)]">
              反思理由: {reviewingProposal.rationale}
            </p>
            <pre className="p-3 rounded-2xl bg-[#111113] border border-[var(--border-subtle)] font-mono text-[11px] text-emerald-200 max-h-64 overflow-y-auto whitespace-pre-wrap">
              {reviewingProposal.staged_diff}
            </pre>
            {reviewingProposal.status === "staged" && (
              <div className="space-y-2 pt-1">
                <input
                  value={rejectReason}
                  onChange={(e) => setRejectReason(e.target.value)}
                  placeholder="可选：填写驳回原因..."
                  className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
                />
                <div className="flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => void handleRejectProposal(reviewingProposal.id)}
                    className="px-4 py-1.5 rounded-full bg-rose-500/15 border border-rose-500/35 text-rose-300"
                  >
                    驳回
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleApproveProposal(reviewingProposal.id)}
                    className="inline-flex items-center gap-1 px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium"
                  >
                    <Check className="w-3.5 h-3.5" /> 批准采纳
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>
      )}

      {/* Add Custom Security Tool Modal */}
      {showAddToolModal && (
        <div className="fixed inset-0 z-50 bg-black/60 backdrop-blur-sm flex items-center justify-center p-4">
          <form
            onSubmit={handleAddCustomTool}
            className="w-full max-w-md rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-5 space-y-3 text-xs"
          >
            <div className="flex items-center justify-between">
              <span className="text-sm font-semibold text-[var(--text-primary)]">
                添加自定义渗透工具
              </span>
              <button type="button" onClick={() => setShowAddToolModal(false)}>
                <X className="w-4 h-4 text-[var(--text-muted)]" />
              </button>
            </div>
            <input
              required
              value={customToolForm.name}
              onChange={(e) => setCustomToolForm({ ...customToolForm, name: e.target.value })}
              placeholder="展示名称 (e.g. Naabu)"
              className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
            />
            <input
              required
              value={customToolForm.binary}
              onChange={(e) => setCustomToolForm({ ...customToolForm, binary: e.target.value })}
              placeholder="可执行二进制名 (e.g. naabu)"
              className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none"
            />
            <CapsuleSelect
              value={customToolForm.category}
              onChange={(val) =>
                setCustomToolForm({
                  ...customToolForm,
                  category: val as ToolCategory,
                })
              }
              options={TOOL_CATEGORY_META.filter((c) => c.id !== "all").map((c) => ({
                value: c.id,
                label: c.label,
              }))}
              className="w-full"
            />
            <input
              value={customToolForm.safe_args_template}
              onChange={(e) =>
                setCustomToolForm({ ...customToolForm, safe_args_template: e.target.value })
              }
              placeholder="安全参数模板"
              className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none"
            />
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setShowAddToolModal(false)}
                className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]"
              >
                取消
              </button>
              <button
                type="submit"
                className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium"
              >
                保存并探测
              </button>
            </div>
          </form>
        </div>
      )}

      {/* Add MCP Modal (3-mode ClawsGO capsule UI) */}
      <AddMcpServerModal
        open={showAddMcpModal}
        initialServer={editingMcpServer}
        onClose={() => {
          setShowAddMcpModal(false);
          setEditingMcpServer(null);
        }}
        onSaved={async () => {
          await onRefreshBootstrap();
        }}
        onStatusToast={onStatusToast}
      />

      {/* External Agent Gateway Detail + Live Sapper-v2 + Magpie Dispatch Modal */}
      {detailAgent && (
        <div className="fixed inset-0 z-50 bg-black/60 backdrop-blur-sm flex items-center justify-center p-4">
          <div className="w-full max-w-xl rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-5 space-y-3.5 text-xs">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2.5">
                <AgentBrandIcon id={detailAgent.id} size={26} />
                <span className="text-sm font-semibold text-[var(--text-primary)]">
                  {detailAgent.label} · 统一网关与协同调用 (Sapper-v2)
                </span>
              </div>
              <button type="button" onClick={() => setDetailAgent(null)}>
                <X className="w-4 h-4 text-[var(--text-muted)]" />
              </button>
            </div>
            <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] font-mono text-[var(--text-secondary)]">
              <span>
                Endpoint: {detailAgent.gateway_endpoint || `http://${gatewayListen}/v1`} · Model:{" "}
                {detailAgent.bound_model || "跟随主路由"}
              </span>
              {renderDriftBadge(detailAgent)}
            </div>
            {detailAgent.config_path && (
              <div className="text-[11px] font-mono text-[var(--text-muted)] truncate">
                配置文件路径: {detailAgent.config_path}
              </div>
            )}
            <div className="flex flex-wrap items-center justify-between gap-2 p-2.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)]">
              <div className="text-[11px] text-[var(--text-secondary)]">
                接线模式：
                {detailAgent.magpie_detected ? (
                  <span className="text-amber-300 ml-1">
                    检测到已有外部本地网关配置
                  </span>
                ) : (
                  <span className="text-[var(--text-muted)] ml-1">可选隔离或接管全局配置</span>
                )}
              </div>
              <div className="flex items-center gap-2">
                <CapsuleSelect
                  size="xs"
                  value={
                    detailAgent.wiring_mode === "global_takeover"
                      ? "global_takeover"
                      : "env_isolated"
                  }
                  onChange={(val) => {
                    const mode =
                      val === "global_takeover" ? "global_takeover" : "env_isolated";
                    void runAgentGatewayAction(
                      detailAgent.id,
                      () =>
                        configureAgentGateway({
                          agent_id: detailAgent.id,
                          gateway_bound: true,
                          bound_model: detailAgent.bound_model ?? null,
                          enabled: true,
                          wiring_mode: mode,
                        }),
                      `已将 ${detailAgent.label} 切换至 ${mode === "global_takeover" ? "接管全局配置" : "隔离环境变量"}`,
                    );
                  }}
                  options={[
                    { value: "env_isolated", label: "隔离环境变量 (默认·不改动全局配置)" },
                    { value: "global_takeover", label: "接管全局配置" },
                  ]}
                  className="min-w-[205px]"
                />
                {(detailAgent.has_stash ||
                  detailAgent.wiring_mode === "global_takeover") && (
                  <button
                    type="button"
                    disabled={switchingAgentId === detailAgent.id}
                    onClick={() => {
                      void runAgentGatewayAction(
                        detailAgent.id,
                        () => disconnectAgentGateway(detailAgent.id),
                        `已断开 ${detailAgent.label} 并无损还原原始配置`,
                      );
                    }}
                    className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-amber-500/15 border border-amber-500/35 text-amber-200 hover:bg-amber-500/25 text-[11px]"
                  >
                    <Unplug className="w-3 h-3" /> 断开并还原
                  </button>
                )}
              </div>
            </div>
            <pre className="p-3 rounded-2xl bg-[#111113] border border-[var(--border-subtle)] font-mono text-[11px] text-emerald-300 whitespace-pre-wrap">
              {detailAgent.config_snippet || `export OPENAI_BASE_URL="http://${gatewayListen}/v1"`}
            </pre>

            {/* Live Sapper-v2 + Magpie Test Runner */}
            <div className="pt-2 border-t border-[var(--border-subtle)] space-y-2">
              <div className="font-medium text-[var(--text-primary)] flex items-center gap-1.5">
                <Zap className="w-3.5 h-3.5 text-emerald-400" />
                <span>实时下发测试指令（自动注入网关环境变量 + JSON Envelope 解析）</span>
              </div>
              <div className="flex items-center gap-2">
                <input
                  value={dispatchPrompt}
                  onChange={(e) => setDispatchPrompt(e.target.value)}
                  placeholder={`向 ${detailAgent.label} 发送协同任务指令...`}
                  className="flex-1 px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
                />
                <button
                  type="button"
                  disabled={dispatching || !dispatchPrompt.trim()}
                  onClick={async () => {
                    setDispatching(true);
                    try {
                      const res = await dispatchToAgent(
                        detailAgent.id,
                        dispatchPrompt.trim(),
                        workspacePath,
                        detailAgent.bound_model ?? null,
                      );
                      setDispatchResult(res);
                    } catch (err) {
                      onStatusToast(`协同分发失败: ${String(err)}`);
                    } finally {
                      setDispatching(false);
                    }
                  }}
                  className="inline-flex items-center gap-1 px-4 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium disabled:opacity-40 shrink-0"
                >
                  <Play className="w-3 h-3" /> {dispatching ? "执行中..." : "协同调度"}
                </button>
              </div>
              {dispatchResult && (
                <div className="p-3 rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] space-y-1.5">
                  <div className="text-[10px] font-mono text-[var(--text-muted)]">
                    CMD: {dispatchResult.command_preview}
                  </div>
                  <pre className="text-[11px] font-mono text-[var(--text-primary)] whitespace-pre-wrap max-h-40 overflow-y-auto">
                    {dispatchResult.output}
                  </pre>
                </div>
              )}
            </div>

            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => {
                  const txt =
                    detailAgent.config_snippet ||
                    `export OPENAI_BASE_URL="http://${gatewayListen}/v1"`;
                  void navigator.clipboard?.writeText(txt);
                  onStatusToast("已复制网关接入环境变量片段");
                }}
                className="inline-flex items-center gap-1 px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]"
              >
                <Copy className="w-3.5 h-3.5" /> 复制配置
              </button>
              <button
                type="button"
                onClick={() => setDetailAgent(null)}
                className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium"
              >
                完成
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Custom External Agent Modal */}
      {showAddAgentModal && (
        <div className="fixed inset-0 z-50 bg-black/60 backdrop-blur-sm flex items-center justify-center p-4">
          <form
            onSubmit={async (e) => {
              e.preventDefault();
              try {
                const updated = await upsertCustomExternalAgent({
                  id:
                    customAgentForm.id.trim() ||
                    customAgentForm.binary.trim().toLowerCase(),
                  label: customAgentForm.label.trim() || customAgentForm.binary.trim(),
                  binary: customAgentForm.binary.trim(),
                  exec_env: customAgentForm.exec_env,
                  specialties: customAgentForm.specialties
                    .split(",")
                    .map((s) => s.trim())
                    .filter(Boolean),
                });
                onUpdateExternalAgents(updated);
                setShowAddAgentModal(false);
                onStatusToast(`已登记自定义 Agent 并接入网关`);
              } catch (err) {
                onStatusToast(`登记失败: ${String(err)}`);
              }
            }}
            className="w-full max-w-md rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-5 space-y-3 text-xs"
          >
            <div className="flex items-center justify-between">
              <span className="text-sm font-semibold text-[var(--text-primary)]">
                添加自定义外部 CLI Agent
              </span>
              <button type="button" onClick={() => setShowAddAgentModal(false)}>
                <X className="w-4 h-4 text-[var(--text-muted)]" />
              </button>
            </div>
            <input
              required
              value={customAgentForm.label}
              onChange={(e) => setCustomAgentForm({ ...customAgentForm, label: e.target.value })}
              placeholder="Agent 名称 (自动匹配官方徽标或 >_ 兜底图标)"
              className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
            />
            <input
              required
              value={customAgentForm.binary}
              onChange={(e) => setCustomAgentForm({ ...customAgentForm, binary: e.target.value })}
              placeholder="CLI 二进制名 (e.g. my-agent)"
              className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none"
            />
            <CapsuleSelect
              value={customAgentForm.exec_env}
              onChange={(val) => setCustomAgentForm({ ...customAgentForm, exec_env: val })}
              options={[
                { value: "host", label: "Windows / Host" },
                { value: "wsl_kali", label: "WSL2 Kali" },
              ]}
              className="w-full"
            />
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setShowAddAgentModal(false)}
                className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]"
              >
                取消
              </button>
              <button
                type="submit"
                className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium"
              >
                接入 :6520 网关
              </button>
            </div>
          </form>
        </div>
      )}
    </div>
  );
};
