import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  Bot,
  Box,
  Brain,
  Check,
  Copy,
  FileText,
  FileUp,
  Folder,
  FolderOpen,
  FolderSync,
  Loader2,
  Plug,
  Plus,
  RefreshCw,
  Save,
  Scale,
  Search,
  Server,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Trash2,
  Wand2,
  X,
} from "lucide-react";
import {
  deleteMcpServer,
  deleteMemoryItem,
  dockerGetOverview,
  getProjectLayoutStatus,
  getProjectMeta,
  getProjectPolicy,
  importProjectPolicyPdf,
  listWorkspaceFiles,
  memoryList,
  memoryRead,
  memorySearch,
  memoryWrite,
  migrateProjectToV068,
  openLocalPath,
  probeMcpServer,
  saveProjectMeta,
  saveProjectPolicy,
  updateMemoryItem,
  updateWorkspaceBasics,
} from "../api/bridge";
import type {
  ArsenalTab,
  DockerContainerDto,
  ExternalAgentStatusDto,
  HostEnvironmentDto,
  McpServerConfig,
  ProjectLayoutStatusDto,
  ProjectMetaDto,
  ProjectMode,
  ScoringPolicy,
  SharedMemoryRecord,
  SkillIndexEntry,
  WorkspaceFileDto,
  WorkspaceSummaryDto,
} from "../types/handler";
import { AddMcpServerModal } from "./AddMcpServerModal";
import { CapsuleSelect } from "./CapsuleSelect";
import { MemoryEditorModal, type MemoryEditorDraft } from "./MemoryEditorModal";
import { MemoryListView } from "./MemoryListView";

export type ProjectSettingsTab =
  | "basics"
  | "policy"
  | "persona"
  | "memory"
  | "skills"
  | "mcp"
  | "docker"
  | "gateway";

interface ProjectSettingsModalProps {
  open: boolean;
  initialTab?: ProjectSettingsTab;
  initialMemorySlug?: string | null;
  workspace: WorkspaceSummaryDto;
  operatorName: string;
  hostEnvironments: HostEnvironmentDto[];
  skills: SkillIndexEntry[];
  mcpServers: McpServerConfig[];
  externalAgents: ExternalAgentStatusDto[];
  gatewayListen: string;
  onClose: () => void;
  onRefreshBootstrap: () => Promise<void>;
  onProjectUpdated?: () => Promise<void> | void;
  onJumpToArsenal: (tab: ArsenalTab) => void;
  onStatusToast: (msg: string) => void;
}

const EMPTY_POLICY_TEMPLATE: ScoringPolicy = {
  program_name: "",
  version: "1.0",
  authorized_scope: [],
  business_tiers: { L0: [], L1: [], L2: [], L3: [] },
  severity_rubric: { critical: [], high: [], medium: [], low: [], ignore: [] },
  dedup_rules: [],
  prohibited_actions: [],
  source_file: null,
  updated_at: null,
};

function linesToArray(text: string): string[] {
  return text
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean);
}

function arrayToLines(items?: string[]): string {
  return (items ?? []).join("\n");
}

function readPolicyFileBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const res = String(reader.result || "");
      const idx = res.indexOf(",");
      resolve(idx >= 0 ? res.slice(idx + 1) : res);
    };
    reader.onerror = () => reject(reader.error ?? new Error("读取文件失败"));
    reader.readAsDataURL(file);
  });
}

const BUILTIN_MCPS = [
  { name: "handler-kb", desc: "离线多库安全知识库 (FTS5 + 相对资产)" },
  { name: "handler-cve", desc: "原生 Rust CVE / NVD / KEV / GHSA / EPSS 情报检索" },
  { name: "handler-docker", desc: "项目隔离 Docker 靶场与工具容器编排" },
  { name: "handler-memory", desc: "跨智能体共享记忆与双链图谱召回" },
];

export const ProjectSettingsModal: React.FC<ProjectSettingsModalProps> = ({
  open,
  initialTab = "basics",
  initialMemorySlug = null,
  workspace,
  operatorName,
  hostEnvironments,
  skills,
  mcpServers,
  externalAgents,
  gatewayListen,
  onClose,
  onRefreshBootstrap,
  onProjectUpdated,
  onJumpToArsenal,
  onStatusToast,
}) => {
  const [tab, setTab] = useState<ProjectSettingsTab>(initialTab);

  // ---- Basics & v0.6.8 Layout ----
  const [titleDraft, setTitleDraft] = useState("");
  const [projectModeDraft, setProjectModeDraft] = useState<ProjectMode>("pentest");
  const [hostDraft, setHostDraft] = useState("");
  const [savingBasics, setSavingBasics] = useState(false);
  const [layoutStatus, setLayoutStatus] = useState<ProjectLayoutStatusDto | null>(null);
  const [migratingLayout, setMigratingLayout] = useState(false);

  // ---- Scoring Policy & Redlines (policy.json) ----
  const [policyDraft, setPolicyDraft] = useState<ScoringPolicy | null>(null);
  const [loadingPolicy, setLoadingPolicy] = useState(false);
  const [extractingPolicy, setExtractingPolicy] = useState(false);
  const [savingPolicy, setSavingPolicy] = useState(false);
  const [policyRedlineSummary, setPolicyRedlineSummary] = useState<string>("");
  const [uploadPolicyCandidates, setUploadPolicyCandidates] = useState<WorkspaceFileDto[]>([]);
  const policyFileInputRef = useRef<HTMLInputElement>(null);

  // ---- Persona & Instructions (.agent / Goal URL / Goal Prompt) ----
  const [meta, setMeta] = useState<ProjectMetaDto>({
    scope: "",
    custom_prompt: "",
    memory_summary: "",
    goal_url: "",
    goal_prompt: "",
  });
  const [loadingPersona, setLoadingPersona] = useState(false);
  const [savingPersona, setSavingPersona] = useState(false);

  // ---- Memory (Minimalist Single-Column + Centered Editor Modal) ----
  const [memories, setMemories] = useState<SharedMemoryRecord[]>([]);
  const [memoryQuery, setMemoryQuery] = useState("");
  const [editingMemory, setEditingMemory] = useState<MemoryEditorDraft | null>(null);
  const [savingMemory, setSavingMemory] = useState(false);

  // ---- Capabilities: MCP & Docker ----
  const [mcpSearch, setMcpSearch] = useState("");
  const [addMcpOpen, setAddMcpOpen] = useState(false);
  const [editingMcp, setEditingMcp] = useState<McpServerConfig | null>(null);
  const [probingMcpName, setProbingMcpName] = useState<string | null>(null);
  const [containers, setContainers] = useState<DockerContainerDto[]>([]);
  const [loadingDocker, setLoadingDocker] = useState(false);

  const loadPersona = useCallback(async () => {
    setLoadingPersona(true);
    try {
      const m = await getProjectMeta(workspace.path);
      setMeta({
        scope: m.scope || "",
        custom_prompt: m.custom_prompt || "",
        memory_summary: m.memory_summary || "",
        goal_url: m.goal_url || "",
        goal_prompt: m.goal_prompt || "",
      });
    } catch {
      // ignore
    } finally {
      setLoadingPersona(false);
    }
  }, [workspace.path]);

  const loadMemories = useCallback(
    async (q = "") => {
      try {
        if (q.trim()) {
          const hits = await memorySearch(q.trim(), "project", null, workspace.slug, 60);
          setMemories(hits.map((h) => h.record));
        } else {
          const list = await memoryList("project", workspace.slug, 80);
          setMemories(list);
        }
      } catch {
        setMemories([]);
      }
    },
    [workspace.slug],
  );

  const loadPolicyAndLayout = useCallback(async () => {
    setLoadingPolicy(true);
    try {
      const [pol, layout, files] = await Promise.all([
        getProjectPolicy(workspace.path).catch(() => null),
        getProjectLayoutStatus(workspace.path).catch(() => null),
        listWorkspaceFiles(workspace.path, false).catch(() => [] as WorkspaceFileDto[]),
      ]);
      setPolicyDraft(pol);
      setLayoutStatus(layout);
      const candidates = files.filter(
        (f) =>
          !f.is_dir &&
          f.relative_path.replace(/\\/g, "/").startsWith("uploads/") &&
          /\.(pdf|md|markdown|txt)$/i.test(f.name),
      );
      setUploadPolicyCandidates(candidates);
    } finally {
      setLoadingPolicy(false);
    }
  }, [workspace.path]);

  const openMemoryForEdit = useCallback(
    async (slug: string, fallbackRecord?: SharedMemoryRecord) => {
      try {
        const res = await memoryRead(slug);
        if ("Ok" in res) {
          const rec = res.Ok.record;
          setEditingMemory({
            slug: rec.slug,
            title: rec.title,
            scope: rec.scope,
            kind: rec.kind,
            description: rec.description || "",
            pinned: rec.pinned,
            content: res.Ok.body ?? rec.content ?? "",
          });
        } else if (fallbackRecord) {
          setEditingMemory({
            slug: fallbackRecord.slug,
            title: fallbackRecord.title,
            scope: fallbackRecord.scope,
            kind: fallbackRecord.kind,
            description: fallbackRecord.description || "",
            pinned: fallbackRecord.pinned,
            content: fallbackRecord.content || "",
          });
        } else {
          onStatusToast(`记忆 \`${slug}\` 不可用 (${res.Unknown.reason})`);
        }
      } catch (e) {
        onStatusToast(`读取记忆失败: ${String(e)}`);
      }
    },
    [onStatusToast],
  );

  const loadDocker = useCallback(async () => {
    setLoadingDocker(true);
    try {
      const overview = await dockerGetOverview();
      setContainers(overview.managed_containers ?? []);
    } catch {
      setContainers([]);
    } finally {
      setLoadingDocker(false);
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    setTab(initialTab);
    setTitleDraft(workspace.display_name || workspace.slug);
    setProjectModeDraft(workspace.project_mode || "pentest");
    setHostDraft(workspace.default_host || hostEnvironments[0]?.id || "local");
    setEditingMemory(null);
    setPolicyRedlineSummary("");
    void loadPersona();
    void loadMemories("");
    void loadPolicyAndLayout();
    if (initialMemorySlug) {
      void openMemoryForEdit(initialMemorySlug);
    }
  }, [
    open,
    initialTab,
    initialMemorySlug,
    workspace.path,
    workspace.display_name,
    workspace.slug,
    workspace.default_host,
    hostEnvironments,
    loadPersona,
    loadMemories,
    loadPolicyAndLayout,
    openMemoryForEdit,
  ]);

  useEffect(() => {
    if (!open || tab !== "memory") return;
    const timer = window.setTimeout(() => {
      void loadMemories(memoryQuery);
    }, 180);
    return () => window.clearTimeout(timer);
  }, [open, tab, memoryQuery, loadMemories]);

  useEffect(() => {
    if (open && tab === "docker") {
      void loadDocker();
    }
  }, [open, tab, loadDocker]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !addMcpOpen && !editingMemory) onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, addMcpOpen, editingMemory, onClose]);

  const customSkills = useMemo(
    () =>
      skills.filter(
        (s) =>
          Boolean(s.source_group) &&
          s.source_group !== "builtin" &&
          s.source_group !== "official",
      ),
    [skills],
  );

  const builtinSkillCount = Math.max(0, skills.length - customSkills.length);

  const filteredMcpServers = useMemo(() => {
    const q = mcpSearch.trim().toLowerCase();
    if (!q) return mcpServers;
    return mcpServers.filter((m) =>
      `${m.name} ${m.transport} ${m.command || ""} ${m.url || ""}`
        .toLowerCase()
        .includes(q),
    );
  }, [mcpServers, mcpSearch]);

  if (!open) return null;

  const handleSaveBasics = async () => {
    const cleanTitle = titleDraft.trim();
    if (!cleanTitle) return;
    setSavingBasics(true);
    try {
      await updateWorkspaceBasics(
        workspace.path,
        cleanTitle,
        hostDraft || null,
        projectModeDraft,
      );
      await onRefreshBootstrap();
      await onProjectUpdated?.();
      onStatusToast("项目基本信息已保存");
    } catch (e) {
      onStatusToast(`保存基本信息失败: ${String(e)}`);
    } finally {
      setSavingBasics(false);
    }
  };

  const handleSavePersona = async () => {
    setSavingPersona(true);
    try {
      const saved = await saveProjectMeta(workspace.path, meta);
      setMeta(saved);
      await onProjectUpdated?.();
      onStatusToast("已写入 .agent/goal.md 与项目人格指令");
    } catch (e) {
      onStatusToast(`保存指令失败: ${String(e)}`);
    } finally {
      setSavingPersona(false);
    }
  };

  const handleMigrateLayout = async () => {
    setMigratingLayout(true);
    try {
      const res = await migrateProjectToV068(workspace.path);
      await loadPolicyAndLayout();
      await onProjectUpdated?.();
      const isCtf = projectModeDraft === "ctf" || workspace.project_mode === "ctf";
      if (res.already_v068) {
        onStatusToast(isCtf ? "当前项目已是 v0.9.0 CTF 赛题目录结构" : "当前项目已是 v0.9.0 精简目录结构");
      } else {
        onStatusToast(
          isCtf
            ? `已归整为 v0.9.0 CTF 赛题目录（处理 ${res.moved_entries.length} 项目录/元数据）`
            : `已归整为 v0.9.0 精简目录（收口 ${res.moved_entries.length} 项内部元数据至 .handler/）`,
        );
      }
    } catch (e) {
      onStatusToast(`目录归整失败: ${String(e)}`);
    } finally {
      setMigratingLayout(false);
    }
  };

  const handleUploadPolicyFile = async (files: FileList | null) => {
    const file = files?.[0];
    if (!file) return;
    setExtractingPolicy(true);
    try {
      const b64 = await readPolicyFileBase64(file);
      const res = await importProjectPolicyPdf(workspace.path, {
        fileName: file.name,
        contentBase64: b64,
      });
      setPolicyDraft(res.policy);
      setPolicyRedlineSummary(res.redline_summary || "");
      await loadPolicyAndLayout();
      await onProjectUpdated?.();
      onStatusToast(
        `已解析评分标准 ${file.name}（提取 ${res.extracted_chars} 字符），请审阅并保存 policy.json`,
      );
    } catch (e) {
      onStatusToast(`解析评分标准失败: ${String(e)}`);
    } finally {
      setExtractingPolicy(false);
      if (policyFileInputRef.current) policyFileInputRef.current.value = "";
    }
  };

  const handleExtractUploadCandidate = async (relPath: string) => {
    setExtractingPolicy(true);
    try {
      const res = await importProjectPolicyPdf(workspace.path, {
        filePath: relPath,
      });
      setPolicyDraft(res.policy);
      setPolicyRedlineSummary(res.redline_summary || "");
      await loadPolicyAndLayout();
      await onProjectUpdated?.();
      onStatusToast(
        `已从 ${relPath} 提炼评分标准（${res.extracted_chars} 字符）`,
      );
    } catch (e) {
      onStatusToast(`提取评分标准失败: ${String(e)}`);
    } finally {
      setExtractingPolicy(false);
    }
  };

  const handleSavePolicy = async () => {
    if (!policyDraft) return;
    setSavingPolicy(true);
    try {
      const saved = await saveProjectPolicy(workspace.path, {
        ...policyDraft,
        updated_at: new Date().toISOString(),
      });
      setPolicyDraft(saved);
      await onProjectUpdated?.();
      onStatusToast("已保存 policy.json，JEV 定级与 ScopeGuard 红线规则已生效");
    } catch (e) {
      onStatusToast(`保存 policy.json 失败: ${String(e)}`);
    } finally {
      setSavingPolicy(false);
    }
  };

  const handleSaveMemory = async (draft: MemoryEditorDraft) => {
    if (!draft.title.trim()) return;
    setSavingMemory(true);
    try {
      if (draft.slug) {
        await updateMemoryItem({
          slug: draft.slug,
          scope: draft.scope,
          project_id: workspace.slug,
          kind: draft.kind,
          title: draft.title.trim(),
          description: draft.description.trim(),
          content: draft.content,
          pinned: draft.pinned,
        });
      } else {
        await memoryWrite({
          scope: draft.scope,
          project_id: workspace.slug,
          kind: draft.kind,
          title: draft.title.trim(),
          description: draft.description.trim() || null,
          body: draft.content,
          pinned: draft.pinned,
          human_confirmed: true,
        });
      }
      setEditingMemory(null);
      await loadMemories(memoryQuery);
      await onProjectUpdated?.();
      onStatusToast("项目记忆已保存，自下个任务起生效");
    } catch (e) {
      onStatusToast(`保存记忆失败: ${String(e)}`);
    } finally {
      setSavingMemory(false);
    }
  };

  const hostOptions =
    hostEnvironments.length > 0
      ? hostEnvironments.map((h) => ({
          value: h.id,
          label: `${h.label} (${h.kind})`,
        }))
      : [{ value: "local", label: "本机主机 (local)" }];

  const navBtnClass = (active: boolean) =>
    `w-full flex items-center gap-2.5 px-3.5 py-2 rounded-full text-xs transition text-left ${
      active
        ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium border border-[var(--border-strong)]"
        : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]/60 border border-transparent"
    }`;

  return (
    <div
      className="fixed inset-0 z-50 bg-black/65 backdrop-blur-sm flex items-center justify-center p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget && !addMcpOpen && !editingMemory) onClose();
      }}
    >
      <div className="w-full max-w-4xl h-[min(640px,86vh)] rounded-3xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden flex animate-popover-in">
        {/* Left Navigation Column (ClawsGO Project Settings style) */}
        <aside className="w-56 shrink-0 bg-[var(--bg-rail)] border-r border-[var(--border-subtle)] p-4 flex flex-col gap-5 overflow-y-auto">
          <div className="px-2 text-sm font-semibold text-[var(--text-primary)] tracking-tight">
            项目设置
          </div>

          <div className="space-y-1">
            <div className="px-3 pb-1 text-[10px] font-medium text-[var(--text-muted)]">
              项目
            </div>
            <button
              type="button"
              onClick={() => setTab("basics")}
              className={navBtnClass(tab === "basics")}
            >
              <Folder className="w-3.5 h-3.5 shrink-0" />
              <span>基本信息</span>
            </button>
            <button
              type="button"
              onClick={() => setTab("policy")}
              className={navBtnClass(tab === "policy")}
            >
              <Scale className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">评分标准与红线</span>
            </button>
          </div>

          <div className="space-y-1">
            <div className="px-3 pb-1 text-[10px] font-medium text-[var(--text-muted)]">
              身份
            </div>
            <button
              type="button"
              onClick={() => setTab("persona")}
              className={navBtnClass(tab === "persona")}
            >
              <Sparkles className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">人格与指令 Prompt</span>
            </button>
            <button
              type="button"
              onClick={() => setTab("memory")}
              className={navBtnClass(tab === "memory")}
            >
              <Brain className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">记忆 Memory</span>
            </button>
          </div>

          <div className="space-y-1">
            <div className="px-3 pb-1 text-[10px] font-medium text-[var(--text-muted)]">
              能力
            </div>
            <button
              type="button"
              onClick={() => setTab("skills")}
              className={navBtnClass(tab === "skills")}
            >
              <Wand2 className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">技能 Skills</span>
            </button>
            <button
              type="button"
              onClick={() => setTab("mcp")}
              className={navBtnClass(tab === "mcp")}
            >
              <Plug className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">连接器 MCP</span>
            </button>
            <button
              type="button"
              onClick={() => setTab("docker")}
              className={navBtnClass(tab === "docker")}
            >
              <Box className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">容器环境</span>
            </button>
            <button
              type="button"
              onClick={() => setTab("gateway")}
              className={navBtnClass(tab === "gateway")}
            >
              <Bot className="w-3.5 h-3.5 shrink-0" />
              <span className="truncate">Agent 网关</span>
            </button>
          </div>
        </aside>

        {/* Right Detail Panel */}
        <section className="flex-1 min-w-0 flex flex-col bg-[var(--bg-popover)]">
          {/* Top Bar */}
          <div className="px-6 py-4 flex items-center justify-between gap-2 shrink-0">
            <h2 className="text-sm font-semibold text-[var(--text-primary)]">
              {tab === "basics" && "基本信息"}
              {tab === "policy" && "评分标准与红线 (policy.json)"}
              {tab === "persona" && "人格与指令 Prompt"}
              {tab === "memory" && "记忆 Memory"}
              {tab === "skills" && "技能 Skills"}
              {tab === "mcp" && "连接器 MCP"}
              {tab === "docker" && "容器环境 Docker"}
              {tab === "gateway" && "Agent 网关"}
            </h2>
            <button
              type="button"
              onClick={onClose}
              className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          <div className="flex-1 overflow-y-auto px-6 pb-6 space-y-5 text-xs">
            {/* 1. 基本信息 (Image 4) */}
            {tab === "basics" && (
              <div className="space-y-4">
                <div className="space-y-1.5">
                  <label className="block text-[12px] font-medium text-[var(--text-secondary)]">
                    标题
                  </label>
                  <input
                    value={titleDraft}
                    onChange={(e) => setTitleDraft(e.target.value)}
                    className="w-full px-4 py-2.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-xs text-[var(--text-primary)] outline-none"
                  />
                </div>

                <div className="space-y-1.5">
                  <label className="block text-[12px] font-medium text-[var(--text-secondary)]">
                    项目模式
                  </label>
                  <CapsuleSelect
                    value={projectModeDraft}
                    onChange={(v) => setProjectModeDraft(v as ProjectMode)}
                    options={[
                      { value: "src", label: "SRC 漏洞挖掘 (src) — 强 scope 护栏 + 资产母图" },
                      { value: "pentest", label: "安全评估 (pentest) — 全均衡安全测试策略" },
                      { value: "ctf", label: "CTF 竞赛 (ctf) — 快速取证与高并发" },
                      { value: "audit", label: "代码审计 (audit) — 本地静态审计优先" },
                    ]}
                    className="w-full"
                  />
                </div>

                <div className="space-y-1.5">
                  <label className="block text-[12px] font-medium text-[var(--text-secondary)]">
                    所在主机
                  </label>
                  <CapsuleSelect
                    value={hostDraft}
                    onChange={setHostDraft}
                    options={hostOptions}
                    className="w-full"
                  />
                </div>

                <div className="space-y-1.5">
                  <label className="block text-[12px] font-medium text-[var(--text-secondary)]">
                    工作目录
                  </label>
                  <div className="px-4 py-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-between gap-2">
                    <span className="font-mono text-xs text-[var(--text-primary)] break-all">
                      {workspace.path}
                    </span>
                    <div className="flex items-center gap-1 shrink-0">
                      <button
                        type="button"
                        onClick={() => {
                          void navigator.clipboard.writeText(workspace.path);
                          onStatusToast("已复制工作目录路径");
                        }}
                        className="p-1.5 rounded-full hover:bg-[var(--bg-popover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                        title="复制路径"
                      >
                        <Copy className="w-3.5 h-3.5" />
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          void openLocalPath(workspace.path).catch((e) =>
                            onStatusToast(`打开目录失败: ${String(e)}`),
                          )
                        }
                        className="p-1.5 rounded-full hover:bg-[var(--bg-popover)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                        title="在资源管理器中打开"
                      >
                        <FolderOpen className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
                  <div className="space-y-1.5">
                    <label className="block text-[12px] font-medium text-[var(--text-secondary)]">
                      创建者
                    </label>
                    <div className="px-4 py-2.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)]">
                      {operatorName || "Operator"}
                    </div>
                  </div>
                  <div className="space-y-1.5">
                    <label className="block text-[12px] font-medium text-[var(--text-secondary)]">
                      创建时间
                    </label>
                    <div className="px-4 py-2.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-xs text-[var(--text-primary)]">
                      {workspace.created_at
                        ? workspace.created_at.replace("T", " ").slice(0, 19)
                        : "-"}
                    </div>
                  </div>
                </div>

                {/* v0.7.1 Mode-Aware Directory Migration Card */}
                <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-3">
                  <div className="space-y-1 min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <FolderSync className="w-3.5 h-3.5 text-[var(--text-secondary)] shrink-0" />
                      <span className="font-medium text-[var(--text-primary)]">
                        项目目录结构
                      </span>
                      <span
                        className={`px-2 py-0.5 rounded-full text-[10px] font-mono border ${
                          layoutStatus?.is_legacy
                            ? "bg-amber-500/12 border-amber-500/35 text-amber-300"
                            : "bg-emerald-500/12 border-emerald-500/35 text-emerald-300"
                        }`}
                      >
                        {layoutStatus?.is_legacy
                          ? "旧版/待归整目录"
                          : projectModeDraft === "ctf"
                            ? "v0.9.0 CTF 赛题目录"
                            : "v0.9.0 精简目录"}
                      </span>
                    </div>
                    <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
                      {projectModeDraft === "ctf" ? (
                        <>
                          CTF 模式采用轻量化赛题目录（<code className="font-mono">challenges / attachments / work / writeups</code>），按题隔离附件与 Exp，系统元数据自动收口至隐藏 <code className="font-mono">.handler/</code>，不生成 SRC 资产目录。
                        </>
                      ) : (
                        <>
                          根目录收敛为 4 个清晰业务文件夹（<code className="font-mono">assets / reports / uploads / runs</code>）+ <code className="font-mono">scope.md</code>，系统元数据自动收口至隐藏 <code className="font-mono">.handler/</code>。
                        </>
                      )}
                    </p>
                  </div>
                  <button
                    type="button"
                    disabled={migratingLayout}
                    onClick={() => void handleMigrateLayout()}
                    className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-strong)] hover:bg-[var(--bg-card-hover)] text-[11.5px] font-medium text-[var(--text-primary)] disabled:opacity-50 transition shrink-0"
                  >
                    {migratingLayout ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <FolderSync className="w-3.5 h-3.5" />
                    )}
                    <span>
                      {migratingLayout
                        ? "归整中..."
                        : projectModeDraft === "ctf"
                          ? "归整为 v0.9.0 CTF 目录"
                          : "归整为 v0.9.0 精简目录"}
                    </span>
                  </button>
                </div>

                <div className="flex justify-end pt-2">
                  <button
                    type="button"
                    disabled={savingBasics || !titleDraft.trim()}
                    onClick={() => void handleSaveBasics()}
                    className="inline-flex items-center gap-1.5 px-5 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold hover:opacity-90 disabled:opacity-45 transition"
                  >
                    <Save className="w-3.5 h-3.5" />
                    <span>{savingBasics ? "保存中..." : "保存基本信息"}</span>
                  </button>
                </div>
              </div>
            )}

            {/* 1.5. 评分标准与红线 (SRC Policy PDF -> policy.json) */}
            {tab === "policy" && (
              <div className="space-y-4">
                <input
                  ref={policyFileInputRef}
                  type="file"
                  accept=".pdf,.md,.markdown,.txt"
                  className="hidden"
                  onChange={(e) => void handleUploadPolicyFile(e.target.files)}
                />

                {/* Top Upload / Auto-Detect Banner */}
                <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-3">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="space-y-0.5 min-w-0">
                      <div className="font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
                        <Scale className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                        <span>SRC 评分标准 PDF / Markdown 自动提炼</span>
                      </div>
                      <p className="text-[11px] text-[var(--text-muted)]">
                        上传一次即由 PolicyExtractor 提炼为 <code className="font-mono">policy.json</code>，同时驱动 JEV 裁决器定级、ScopeGuard 禁测红线拦截与主 Agent 极简红线区。
                      </p>
                    </div>
                    <div className="flex items-center gap-2 shrink-0">
                      <button
                        type="button"
                        disabled={extractingPolicy}
                        onClick={() => policyFileInputRef.current?.click()}
                        className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold hover:opacity-90 disabled:opacity-50 transition"
                      >
                        {extractingPolicy ? (
                          <Loader2 className="w-3.5 h-3.5 animate-spin" />
                        ) : (
                          <FileUp className="w-3.5 h-3.5" />
                        )}
                        <span>{extractingPolicy ? "解析中..." : "上传评分标准 PDF / MD"}</span>
                      </button>
                      {!policyDraft && (
                        <button
                          type="button"
                          onClick={() =>
                            setPolicyDraft({
                              ...EMPTY_POLICY_TEMPLATE,
                              program_name: workspace.display_name || workspace.slug,
                            })
                          }
                          className="px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)] transition"
                        >
                          手动新建
                        </button>
                      )}
                    </div>
                  </div>

                  {/* Auto-detected files in uploads/ */}
                  {uploadPolicyCandidates.length > 0 && (
                    <div className="pt-2 border-t border-[var(--border-subtle)] space-y-1.5">
                      <div className="text-[10.5px] text-[var(--text-muted)]">
                        在 <code className="font-mono">uploads/</code> 中检测到候选评分文档（点击一键解析）：
                      </div>
                      <div className="flex flex-wrap gap-1.5">
                        {uploadPolicyCandidates.map((cand) => (
                          <button
                            key={cand.relative_path}
                            type="button"
                            disabled={extractingPolicy}
                            onClick={() =>
                              void handleExtractUploadCandidate(cand.relative_path)
                            }
                            className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)] disabled:opacity-50 transition"
                          >
                            <FileText className="w-3 h-3 text-[var(--text-secondary)]" />
                            <span className="font-mono">{cand.name}</span>
                            <span className="text-[10px] text-sky-400">解析</span>
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {policyRedlineSummary && (
                    <div className="px-3 py-2 rounded-xl bg-amber-500/8 border border-amber-500/25 text-[11px] text-amber-200 leading-relaxed">
                      <span className="font-semibold">提炼红线摘要（≤150 tokens）：</span>
                      {policyRedlineSummary}
                    </div>
                  )}
                </div>

                {loadingPolicy ? (
                  <div className="py-10 text-center text-[var(--text-muted)]">
                    正在加载项目评分标准 policy.json...
                  </div>
                ) : !policyDraft ? (
                  <div className="p-8 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-center space-y-2">
                    <div className="text-xs font-medium text-[var(--text-primary)]">
                      当前项目尚未配置评分标准（policy.json）
                    </div>
                    <p className="text-[11px] text-[var(--text-muted)]">
                      请点击上方按钮上传厂商 SRC 评分标准 PDF / Markdown（如 BILISRC v1.8.pdf），或从 uploads/ 选择已上传文档自动解析。
                    </p>
                  </div>
                ) : (
                  <div className="space-y-4">
                    {/* Basic Policy Header */}
                    <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                      <div className="sm:col-span-2 space-y-1.5">
                        <label className="block text-[11.5px] font-medium text-[var(--text-secondary)]">
                          项目 / SRC 名称 (program_name)
                        </label>
                        <input
                          value={policyDraft.program_name}
                          onChange={(e) =>
                            setPolicyDraft({
                              ...policyDraft,
                              program_name: e.target.value,
                            })
                          }
                          placeholder="如：哔哩哔哩安全应急响应中心 (BILISRC)"
                          className="w-full px-3.5 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-xs text-[var(--text-primary)] outline-none"
                        />
                      </div>
                      <div className="space-y-1.5">
                        <label className="block text-[11.5px] font-medium text-[var(--text-secondary)]">
                          版本 (version)
                        </label>
                        <input
                          value={policyDraft.version}
                          onChange={(e) =>
                            setPolicyDraft({ ...policyDraft, version: e.target.value })
                          }
                          placeholder="如：1.8"
                          className="w-full px-3.5 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-xs text-[var(--text-primary)] outline-none"
                        />
                      </div>
                    </div>

                    {/* Authorized Scope */}
                    <div className="space-y-1.5">
                      <label className="block text-[11.5px] font-medium text-[var(--text-secondary)]">
                        授权资产范围 (authorized_scope，每行一条)
                      </label>
                      <textarea
                        rows={2}
                        value={arrayToLines(policyDraft.authorized_scope)}
                        onChange={(e) =>
                          setPolicyDraft({
                            ...policyDraft,
                            authorized_scope: linesToArray(e.target.value),
                          })
                        }
                        placeholder={"*.bilibili.com\n*.biligame.com"}
                        className="w-full p-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-[11.5px] text-[var(--text-primary)] outline-none resize-y"
                      />
                    </div>

                    {/* Business Tiers L0-L3 */}
                    <div className="space-y-2">
                      <div className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                        业务重要等级划分 (business_tiers L0–L3，每行一项)
                      </div>
                      <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                        {(
                          [
                            { key: "L0", title: "L0 核心业务", hint: "主站核心、登录授权、支付平台等" },
                            { key: "L1", title: "L1 重要业务", hint: "用户信息、核心业务后台等" },
                            { key: "L2", title: "L2 一般业务", hint: "OA、运维平台、小程序等" },
                            { key: "L3", title: "L3 其他业务", hint: "测试环境、客服系统、待下线系统等" },
                          ] as const
                        ).map((tier) => (
                          <div
                            key={tier.key}
                            className="p-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-1.5"
                          >
                            <div className="flex items-center justify-between">
                              <span className="font-mono font-semibold text-[11.5px] text-[var(--text-primary)]">
                                {tier.title}
                              </span>
                              <span className="text-[10px] text-[var(--text-muted)]">
                                {policyDraft.business_tiers[tier.key]?.length ?? 0} 项
                              </span>
                            </div>
                            <textarea
                              rows={3}
                              value={arrayToLines(policyDraft.business_tiers[tier.key])}
                              onChange={(e) =>
                                setPolicyDraft({
                                  ...policyDraft,
                                  business_tiers: {
                                    ...policyDraft.business_tiers,
                                    [tier.key]: linesToArray(e.target.value),
                                  },
                                })
                              }
                              placeholder={tier.hint}
                              className="w-full p-2.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)] leading-relaxed outline-none resize-y"
                            />
                          </div>
                        ))}
                      </div>
                    </div>

                    {/* Severity Rubric (Critical / High / Medium / Low / Ignore) */}
                    <div className="space-y-2">
                      <div className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                        定级判据与忽略条款 (severity_rubric，每行一条判据)
                      </div>
                      <div className="space-y-2">
                        {(
                          [
                            {
                              key: "critical",
                              label: "严重 (Critical)",
                              badgeCls:
                                "bg-[var(--sev-critical-bg)] border-[var(--sev-critical-border)] text-[var(--sev-critical-text)]",
                            },
                            {
                              key: "high",
                              label: "高危 (High)",
                              badgeCls:
                                "bg-[var(--sev-high-bg)] border-[var(--sev-high-border)] text-[var(--sev-high-text)]",
                            },
                            {
                              key: "medium",
                              label: "中危 (Medium)",
                              badgeCls:
                                "bg-[var(--sev-medium-bg)] border-[var(--sev-medium-border)] text-[var(--sev-medium-text)]",
                            },
                            {
                              key: "low",
                              label: "低危 (Low)",
                              badgeCls:
                                "bg-[var(--sev-low-bg)] border-[var(--sev-low-border)] text-[var(--sev-low-text)]",
                            },
                            {
                              key: "ignore",
                              label: "忽略 / 不收 (Ignore)",
                              badgeCls:
                                "bg-[var(--bg-canvas)] border-[var(--border-strong)] text-[var(--text-secondary)]",
                            },
                          ] as const
                        ).map((sev) => (
                          <div
                            key={sev.key}
                            className="p-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-1.5"
                          >
                            <span
                              className={`inline-flex px-2.5 py-0.5 rounded-full border text-[10.5px] font-medium ${sev.badgeCls}`}
                            >
                              {sev.label}
                            </span>
                            <textarea
                              rows={2}
                              value={arrayToLines(policyDraft.severity_rubric[sev.key])}
                              onChange={(e) =>
                                setPolicyDraft({
                                  ...policyDraft,
                                  severity_rubric: {
                                    ...policyDraft.severity_rubric,
                                    [sev.key]: linesToArray(e.target.value),
                                  },
                                })
                              }
                              className="w-full p-2.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)] leading-relaxed outline-none resize-y"
                            />
                          </div>
                        ))}
                      </div>
                    </div>

                    {/* Prohibited Actions (ScopeGuard Redlines) */}
                    <div className="p-3.5 rounded-2xl bg-rose-500/6 border border-rose-500/25 space-y-2">
                      <div className="flex items-center gap-1.5 font-semibold text-rose-300 text-[12px]">
                        <ShieldAlert className="w-3.5 h-3.5 shrink-0" />
                        <span>禁测红线 (prohibited_actions · ScopeGuard 硬拦截规则，每行一条)</span>
                      </div>
                      <textarea
                        rows={4}
                        value={arrayToLines(policyDraft.prohibited_actions)}
                        onChange={(e) =>
                          setPolicyDraft({
                            ...policyDraft,
                            prohibited_actions: linesToArray(e.target.value),
                          })
                        }
                        placeholder={
                          "SQL 注入禁止读取表数据，严禁对 UPDATE/DELETE/INSERT 使用自动化工具\n越权验证读取真实数据不得超过 5 组\nRCE 仅允许上传纯文本证明文件，严禁上传 webshell 或反弹 shell"
                        }
                        className="w-full p-3 rounded-xl bg-[var(--bg-canvas)] border border-rose-500/25 focus:border-rose-400/50 text-[11.5px] text-[var(--text-primary)] leading-relaxed outline-none resize-y"
                      />
                    </div>

                    {/* Dedup Rules */}
                    <div className="space-y-1.5">
                      <label className="block text-[11.5px] font-medium text-[var(--text-secondary)]">
                        去重规则 (dedup_rules，每行一条)
                      </label>
                      <textarea
                        rows={2}
                        value={arrayToLines(policyDraft.dedup_rules)}
                        onChange={(e) =>
                          setPolicyDraft({
                            ...policyDraft,
                            dedup_rules: linesToArray(e.target.value),
                          })
                        }
                        placeholder="同一漏洞源计 1 个"
                        className="w-full p-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[11.5px] text-[var(--text-primary)] outline-none resize-y"
                      />
                    </div>

                    <div className="flex items-center justify-between pt-2">
                      <span className="text-[10.5px] font-mono text-[var(--text-muted)] truncate">
                        {policyDraft.source_file
                          ? `来源文档: ${policyDraft.source_file}`
                          : "将保存至 <project_root>/policy.json"}
                      </span>
                      <button
                        type="button"
                        disabled={savingPolicy}
                        onClick={() => void handleSavePolicy()}
                        className="inline-flex items-center gap-1.5 px-5 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold hover:opacity-90 disabled:opacity-45 transition shrink-0"
                      >
                        <Save className="w-3.5 h-3.5" />
                        <span>{savingPolicy ? "保存中..." : "保存 policy.json"}</span>
                      </button>
                    </div>
                  </div>
                )}
              </div>
            )}

            {/* 2. 人格与指令 Prompt (.agent / Goal URL / Goal Prompt) (Image 5) */}
            {tab === "persona" && (
              <div className="space-y-4">
                <div className="flex items-center justify-between gap-2">
                  <p className="text-[12px] text-[var(--text-secondary)]">
                    智能体在这个项目里的性格、习惯与课题须知，自动写入 <code className="font-mono text-[var(--text-primary)]">.agent/goal.md</code> 并叠在全局指令之上。
                  </p>
                  <div className="flex items-center gap-2 shrink-0">
                    <button
                      type="button"
                      disabled={loadingPersona}
                      onClick={() => void loadPersona()}
                      className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)] transition"
                    >
                      <RefreshCw
                        className={`w-3.5 h-3.5 ${loadingPersona ? "animate-spin" : ""}`}
                      />
                      <span>刷新</span>
                    </button>
                    <button
                      type="button"
                      disabled={savingPersona}
                      onClick={() => void handleSavePersona()}
                      className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold hover:opacity-90 disabled:opacity-45 transition"
                    >
                      <Save className="w-3.5 h-3.5" />
                      <span>{savingPersona ? "保存中..." : "保存"}</span>
                    </button>
                  </div>
                </div>

                <div className="space-y-1.5">
                  <label className="block text-[12px] font-medium text-[var(--text-secondary)]">
                    Goal URL（目标靶点 / 仓库 / 参考地址）
                  </label>
                  <input
                    value={meta.goal_url || ""}
                    onChange={(e) => setMeta({ ...meta, goal_url: e.target.value })}
                    placeholder="https://target.example.com 或项目目标仓库 URL"
                    className="w-full px-4 py-2.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-xs text-[var(--text-primary)] outline-none"
                  />
                </div>

                <div className="space-y-1.5">
                  <label className="block text-[12px] font-medium text-[var(--text-secondary)]">
                    Goal 提示（任务目标、验收标准与范围边界）
                  </label>
                  <textarea
                    rows={3}
                    value={meta.goal_prompt || ""}
                    onChange={(e) => setMeta({ ...meta, goal_prompt: e.target.value })}
                    placeholder="明确本项目的核心目标、授权范围与期望交付物（写入 .agent/goal.md）..."
                    className="w-full p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-xs text-[var(--text-primary)] leading-relaxed outline-none resize-none"
                  />
                </div>

                <div className="space-y-1.5">
                  <label className="block text-[12px] font-medium text-[var(--text-secondary)]">
                    人格与项目指令（.agent Persona & Instructions）
                  </label>
                  <textarea
                    rows={9}
                    value={meta.custom_prompt}
                    onChange={(e) => setMeta({ ...meta, custom_prompt: e.target.value })}
                    placeholder="写下智能体在这个项目里的行事风格与课题须知，比如数据在哪、用什么工具、交付什么格式..."
                    className="w-full p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-xs text-[var(--text-primary)] leading-relaxed outline-none resize-none"
                  />
                </div>
              </div>
            )}

            {/* 3. 记忆 Memory (v0.6.8 Minimalist Single-Column Cards + Centered Edit Modal) */}
            {tab === "memory" && (
              <div className="space-y-4">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex-1 min-w-[200px] flex items-center gap-2 px-3.5 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]">
                    <Search className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                    <input
                      value={memoryQuery}
                      onChange={(e) => setMemoryQuery(e.target.value)}
                      onKeyDown={(e) =>
                        e.key === "Enter" && void loadMemories(memoryQuery)
                      }
                      placeholder="搜索项目记忆标题或内容..."
                      className="flex-1 bg-transparent text-xs text-[var(--text-primary)] outline-none"
                    />
                  </div>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => void loadMemories(memoryQuery)}
                      className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)]"
                    >
                      <RefreshCw className="w-3.5 h-3.5" />
                      <span>刷新</span>
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        setEditingMemory({
                          title: "",
                          scope: "project",
                          kind: "project",
                          description: "",
                          pinned: false,
                          content: "",
                        })
                      }
                      className="inline-flex items-center gap-1.5 px-4 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold"
                    >
                      <Plus className="w-3.5 h-3.5" />
                      <span>新建记忆</span>
                    </button>
                  </div>
                </div>

                <MemoryListView
                  memories={memories}
                  onSelect={(rec) => void openMemoryForEdit(rec.slug, rec)}
                  onDelete={async (slug) => {
                    await deleteMemoryItem(slug);
                    if (editingMemory?.slug === slug) {
                      setEditingMemory(null);
                    }
                    await loadMemories(memoryQuery);
                    await onProjectUpdated?.();
                    onStatusToast("已删除记忆");
                  }}
                />
              </div>
            )}

            {/* 4. 能力: 技能 Skills */}
            {tab === "skills" && (
              <div className="space-y-4">
                <div className="p-4 rounded-2xl bg-emerald-500/8 border border-emerald-500/25 flex items-center justify-between gap-3">
                  <div className="space-y-1">
                    <div className="flex items-center gap-2 font-semibold text-emerald-200">
                      <ShieldCheck className="w-4 h-4 text-emerald-400" />
                      <span>内置安全技能与工具默认全量启用</span>
                    </div>
                    <p className="text-[11px] text-[var(--text-secondary)]">
                      本项目与所有对话默认自动挂载全部 {builtinSkillCount} 个内置安全技能及本机工具；如需新增自定义或外部技能，请在武器库导入后即可全项目使用。
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      onClose();
                      onJumpToArsenal("skill");
                    }}
                    className="px-4 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold shrink-0"
                  >
                    武器库导入技能
                  </button>
                </div>

                <div className="space-y-2">
                  <div className="text-[11px] font-medium text-[var(--text-muted)]">
                    武器库已导入扩展技能 ({customSkills.length})
                  </div>
                  {customSkills.length === 0 ? (
                    <div className="p-6 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-center text-[var(--text-muted)]">
                      暂无额外导入的外部技能，可点击上方按钮前往「武器库 → 技能」导入。
                    </div>
                  ) : (
                    <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                      {customSkills.map((sk) => (
                        <div
                          key={sk.meta.name}
                          className="px-3.5 py-2.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-between gap-2"
                        >
                          <div className="min-w-0">
                            <div className="font-medium text-[var(--text-primary)] truncate">
                              {sk.meta.name}
                            </div>
                            <div className="text-[10px] text-[var(--text-muted)] truncate">
                              {sk.meta.summary || sk.meta.category}
                            </div>
                          </div>
                          <span className="px-2.5 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 text-[10px] shrink-0">
                            已启用
                          </span>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            )}

            {/* 5. 能力: 连接器 MCP (Image 6) */}
            {tab === "mcp" && (
              <div className="space-y-4">
                <p className="text-[12px] text-[var(--text-secondary)]">
                  内置 MCP 服务对每个项目和对话默认全部开启；在武器库或此处新增导入的外部 MCP 服务器将自动叠加生效。
                </p>

                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex-1 min-w-[180px] flex items-center gap-2 px-3.5 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]">
                    <Search className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                    <input
                      value={mcpSearch}
                      onChange={(e) => setMcpSearch(e.target.value)}
                      placeholder="搜索服务器"
                      className="flex-1 bg-transparent text-xs text-[var(--text-primary)] outline-none"
                    />
                  </div>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => void onRefreshBootstrap()}
                      className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)]"
                    >
                      <RefreshCw className="w-3.5 h-3.5" />
                      <span>刷新</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setEditingMcp(null);
                        setAddMcpOpen(true);
                      }}
                      className="inline-flex items-center gap-1.5 px-4 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold"
                    >
                      <Plus className="w-3.5 h-3.5" />
                      <span>添加服务器</span>
                    </button>
                  </div>
                </div>

                {/* Built-in MCPs (Default all enabled) */}
                <div className="space-y-1.5">
                  <div className="text-[11px] font-medium text-[var(--text-muted)]">
                    内置 MCP 服务（默认全部使用）
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                    {BUILTIN_MCPS.map((b) => (
                      <div
                        key={b.name}
                        className="px-3.5 py-2.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-between gap-2"
                      >
                        <div className="min-w-0">
                          <div className="font-mono font-medium text-[var(--text-primary)] truncate">
                            {b.name}
                          </div>
                          <div className="text-[10px] text-[var(--text-muted)] truncate">
                            {b.desc}
                          </div>
                        </div>
                        <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 text-[10px] shrink-0">
                          <Check className="w-3 h-3" /> 默认开启
                        </span>
                      </div>
                    ))}
                  </div>
                </div>

                {/* External / Imported MCP servers */}
                <div className="space-y-1.5">
                  <div className="flex items-center justify-between">
                    <span className="text-[11px] font-medium text-[var(--text-muted)]">
                      已导入外部 MCP 服务器 ({filteredMcpServers.length})
                    </span>
                    <button
                      type="button"
                      onClick={() => {
                        onClose();
                        onJumpToArsenal("mcp");
                      }}
                      className="text-[11px] text-sky-400 hover:underline"
                    >
                      在武器库管理 →
                    </button>
                  </div>
                  {filteredMcpServers.length === 0 ? (
                    <div className="py-8 text-center text-[var(--text-muted)]">
                      还没有配置外部 MCP 服务器，点击右上角「+ 添加服务器」导入。
                    </div>
                  ) : (
                    <div className="space-y-2">
                      {filteredMcpServers.map((srv) => (
                        <div
                          key={srv.name}
                          className="px-4 py-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-between gap-3"
                        >
                          <div className="min-w-0">
                            <div className="flex items-center gap-2">
                              <span className="font-mono font-semibold text-[var(--text-primary)]">
                                {srv.name}
                              </span>
                              <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[10px] text-sky-300">
                                {srv.transport}
                              </span>
                            </div>
                            <div className="text-[10px] font-mono text-[var(--text-muted)] truncate mt-0.5">
                              {srv.transport === "stdio"
                                ? `${srv.command || ""} ${(srv.args || []).join(" ")}`.trim()
                                : srv.url || ""}
                            </div>
                          </div>
                          <div className="flex items-center gap-1.5 shrink-0">
                            <button
                              type="button"
                              disabled={probingMcpName === srv.name}
                              onClick={async () => {
                                setProbingMcpName(srv.name);
                                try {
                                  const res = await probeMcpServer(srv);
                                  onStatusToast(
                                    res.reachable
                                      ? `MCP ${srv.name} 已连通 (${res.tools.length} 工具, ${res.latency_ms}ms)`
                                      : `MCP ${srv.name} 未连通: ${res.error || "failed"}`,
                                  );
                                } finally {
                                  setProbingMcpName(null);
                                }
                              }}
                              className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] text-emerald-300 hover:border-emerald-500/40"
                            >
                              {probingMcpName === srv.name ? (
                                <Loader2 className="w-3 h-3 animate-spin" />
                              ) : (
                                <Activity className="w-3 h-3" />
                              )}
                              <span>测试</span>
                            </button>
                            <button
                              type="button"
                              onClick={() => {
                                setEditingMcp(srv);
                                setAddMcpOpen(true);
                              }}
                              className="px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)] hover:border-[var(--border-strong)]"
                            >
                              编辑
                            </button>
                            <button
                              type="button"
                              onClick={async () => {
                                await deleteMcpServer(srv.name);
                                await onRefreshBootstrap();
                                onStatusToast(`已移除 MCP 服务器 ${srv.name}`);
                              }}
                              className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-rose-400"
                              title="移除"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            )}

            {/* 6. 能力: 容器环境 Docker */}
            {tab === "docker" && (
              <div className="space-y-4">
                <div className="flex items-center justify-between gap-2">
                  <p className="text-[12px] text-[var(--text-secondary)]">
                    项目隔离容器环境（靶场 / 工具容器），与武器库「容器环境」实时联动。
                  </p>
                  <button
                    type="button"
                    onClick={() => {
                      onClose();
                      onJumpToArsenal("docker");
                    }}
                    className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold shrink-0"
                  >
                    打开容器工作台
                  </button>
                </div>

                {loadingDocker ? (
                  <div className="py-10 text-center text-[var(--text-muted)]">
                    正在探测 Docker 容器...
                  </div>
                ) : containers.length === 0 ? (
                  <div className="p-6 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-center text-[var(--text-muted)]">
                    当前未检测到运行中的 Handler 容器，点击右上角「打开容器工作台」创建或绑定靶场容器。
                  </div>
                ) : (
                  <div className="space-y-2">
                    {containers.map((c) => (
                      <div
                        key={c.id}
                        className="px-4 py-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-between gap-3"
                      >
                        <div className="min-w-0">
                          <div className="flex items-center gap-2">
                            <span className="font-mono font-semibold text-[var(--text-primary)] truncate">
                              {c.name}
                            </span>
                            <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] text-[10px] font-mono text-[var(--text-secondary)]">
                              {c.image}
                            </span>
                          </div>
                          <div className="text-[10px] font-mono text-[var(--text-muted)] mt-0.5">
                            {c.status}
                          </div>
                        </div>
                        <span
                          className={`px-2.5 py-0.5 rounded-full text-[10px] font-mono ${
                            c.status.toLowerCase().includes("up")
                              ? "bg-emerald-500/15 text-emerald-300"
                              : "bg-zinc-500/15 text-zinc-400"
                          }`}
                        >
                          {c.status.toLowerCase().includes("up") ? "running" : "stopped"}
                        </span>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            )}

            {/* 7. 能力: Agent 网关 */}
            {tab === "gateway" && (
              <div className="space-y-4">
                <div className="p-4 rounded-2xl bg-emerald-500/8 border border-emerald-500/25 flex items-center justify-between gap-3">
                  <div className="space-y-1">
                    <div className="flex items-center gap-2 font-semibold text-emerald-200">
                      <Server className="w-4 h-4 text-emerald-400" />
                      <span>本地 Agent 网关默认全部启用</span>
                    </div>
                    <p className="text-[11px] font-mono text-[var(--text-secondary)]">
                      Endpoint: http://{gatewayListen}/v1 · 自动托管子智能体与外部 CLI 协同路由
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      onClose();
                      onJumpToArsenal("agent");
                    }}
                    className="px-4 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold shrink-0"
                  >
                    配置外部 Agent
                  </button>
                </div>

                <div className="space-y-2">
                  <div className="text-[11px] font-medium text-[var(--text-muted)]">
                    已发现外部 Agent ({externalAgents.length})
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                    {externalAgents.map((a) => (
                      <div
                        key={a.id}
                        className="px-3.5 py-2.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-between gap-2"
                      >
                        <div className="min-w-0">
                          <div className="font-medium text-[var(--text-primary)] truncate">
                            {a.label}
                          </div>
                          <div className="text-[10px] font-mono text-[var(--text-muted)] truncate">
                            {a.bound_model || "跟随主路由"}
                          </div>
                        </div>
                        <span
                          className={`px-2.5 py-0.5 rounded-full text-[10px] shrink-0 ${
                            a.gateway_bound
                              ? "bg-emerald-500/15 text-emerald-300"
                              : "bg-[var(--bg-canvas)] text-[var(--text-muted)]"
                          }`}
                        >
                          {a.gateway_bound ? "已接入" : "未接管"}
                        </span>
                      </div>
                    ))}
                  </div>
                </div>
              </div>
            )}
          </div>
        </section>
      </div>

      {/* Centered Memory Editor Modal */}
      <MemoryEditorModal
        open={Boolean(editingMemory)}
        initialDraft={editingMemory}
        saving={savingMemory}
        onClose={() => setEditingMemory(null)}
        onSave={handleSaveMemory}
      />

      {/* Nested 3-mode Add MCP Server Modal */}
      <AddMcpServerModal
        open={addMcpOpen}
        initialServer={editingMcp}
        onClose={() => {
          setAddMcpOpen(false);
          setEditingMcp(null);
        }}
        onSaved={async () => {
          await onRefreshBootstrap();
        }}
        onStatusToast={onStatusToast}
      />
    </div>
  );
};
