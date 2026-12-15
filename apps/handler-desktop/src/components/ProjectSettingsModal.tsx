import React, { useCallback, useEffect, useMemo, useState } from "react";
import {
  Activity,
  Bot,
  Box,
  Brain,
  Check,
  CheckCircle2,
  Copy,
  Folder,
  FolderOpen,
  Link2,
  Loader2,
  Pencil,
  Pin,
  Plug,
  Plus,
  RefreshCw,
  Save,
  Search,
  Server,
  ShieldCheck,
  Sparkles,
  Trash2,
  Wand2,
  X,
} from "lucide-react";
import {
  deleteMcpServer,
  dockerGetOverview,
  getProjectMeta,
  memoryDelete,
  memoryList,
  memoryRead,
  memorySearch,
  memoryWrite,
  openLocalPath,
  probeMcpServer,
  saveProjectMeta,
  updateWorkspaceBasics,
} from "../api/bridge";
import type {
  ArsenalTab,
  DockerContainerDto,
  ExternalAgentStatusDto,
  HostEnvironmentDto,
  McpServerConfig,
  MemoryKind,
  MemoryScope,
  ProjectMetaDto,
  ProjectMode,
  SharedMemoryRecord,
  SkillIndexEntry,
  WorkspaceSummaryDto,
} from "../types/handler";
import { AddMcpServerModal } from "./AddMcpServerModal";
import { CapsuleSelect } from "./CapsuleSelect";

export type ProjectSettingsTab =
  | "basics"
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

const MEMORY_KIND_LABELS: Record<string, string> = {
  project: "项目事实",
  reference: "参考资料",
  feedback: "经验反馈",
  user: "用户偏好",
  finding: "验证发现",
  session_report: "会话战报",
  global_asset: "全局资产",
  lesson_learned: "攻防教训",
};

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

  // ---- Basics ----
  const [titleDraft, setTitleDraft] = useState("");
  const [projectModeDraft, setProjectModeDraft] = useState<ProjectMode>("pentest");
  const [hostDraft, setHostDraft] = useState("");
  const [savingBasics, setSavingBasics] = useState(false);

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

  // ---- Memory ----
  const [memories, setMemories] = useState<SharedMemoryRecord[]>([]);
  const [memoryQuery, setMemoryQuery] = useState("");
  const [editingMemory, setEditingMemory] = useState<{
    slug?: string;
    title: string;
    scope: MemoryScope;
    kind: MemoryKind;
    pinned: boolean;
    body: string;
  } | null>(null);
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
    async (q = memoryQuery) => {
      try {
        if (q.trim()) {
          const hits = await memorySearch(q.trim(), null, null, workspace.slug, 60);
          setMemories(hits.map((h) => h.record));
        } else {
          const list = await memoryList(null, workspace.slug, 80);
          setMemories(list);
        }
      } catch {
        setMemories([]);
      }
    },
    [memoryQuery, workspace.slug],
  );

  const openMemoryForEdit = useCallback(
    async (slug: string) => {
      try {
        const res = await memoryRead(slug);
        if ("Ok" in res) {
          const rec = res.Ok.record;
          setEditingMemory({
            slug: rec.slug,
            title: rec.title,
            scope: rec.scope,
            kind: rec.kind,
            pinned: rec.pinned,
            body: res.Ok.body,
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
    void loadPersona();
    void loadMemories("");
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
    openMemoryForEdit,
  ]);

  useEffect(() => {
    if (open && tab === "docker") {
      void loadDocker();
    }
  }, [open, tab, loadDocker]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !addMcpOpen) onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, addMcpOpen, onClose]);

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

  const handleSaveMemory = async () => {
    if (!editingMemory || !editingMemory.title.trim()) return;
    setSavingMemory(true);
    try {
      await memoryWrite({
        slug: editingMemory.slug,
        scope: editingMemory.scope,
        project_id: workspace.slug,
        kind: editingMemory.kind,
        title: editingMemory.title.trim(),
        body: editingMemory.body,
        pinned: editingMemory.pinned,
        human_confirmed: true,
      });
      setEditingMemory(null);
      await loadMemories(memoryQuery);
      await onProjectUpdated?.();
      onStatusToast("项目记忆已保存");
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
        if (e.target === e.currentTarget && !addMcpOpen) onClose();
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
                      { value: "pentest", label: "常规渗透 (pentest) — 全均衡渗透策略" },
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

            {/* 3. 记忆 Memory (View & Edit in-place) */}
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
                      placeholder="搜索项目记忆（支持 [[slug]] 双链）..."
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
                          pinned: false,
                          body: "",
                        })
                      }
                      className="inline-flex items-center gap-1.5 px-4 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold"
                    >
                      <Plus className="w-3.5 h-3.5" />
                      <span>新建记忆</span>
                    </button>
                  </div>
                </div>

                {editingMemory && (
                  <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-emerald-500/35 space-y-3">
                    <div className="flex items-center justify-between">
                      <span className="font-semibold text-[var(--text-primary)]">
                        {editingMemory.slug
                          ? `编辑记忆 · ${editingMemory.slug}`
                          : "新建项目记忆"}
                      </span>
                      <button
                        type="button"
                        onClick={() => setEditingMemory(null)}
                        className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                      >
                        <X className="w-3.5 h-3.5" />
                      </button>
                    </div>
                    <input
                      value={editingMemory.title}
                      onChange={(e) =>
                        setEditingMemory({ ...editingMemory, title: e.target.value })
                      }
                      placeholder="记忆标题（如：靶场内网拓扑与核心凭据约定）"
                      className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
                    />
                    <div className="flex flex-wrap items-center gap-2">
                      <CapsuleSelect
                        size="xs"
                        value={editingMemory.scope}
                        onChange={(v) =>
                          setEditingMemory({
                            ...editingMemory,
                            scope: v as MemoryScope,
                          })
                        }
                        options={[
                          { value: "project", label: "范围: 当前项目 (project)" },
                          { value: "everywhere", label: "范围: 全局共享 (everywhere)" },
                          { value: "agent", label: "范围: 智能体私有 (agent)" },
                        ]}
                      />
                      <CapsuleSelect
                        size="xs"
                        value={editingMemory.kind}
                        onChange={(v) =>
                          setEditingMemory({
                            ...editingMemory,
                            kind: v as MemoryKind,
                          })
                        }
                        options={[
                          { value: "project", label: "类型: 项目事实" },
                          { value: "reference", label: "类型: 参考资料" },
                          { value: "feedback", label: "类型: 反馈约定" },
                          { value: "user", label: "类型: 用户偏好" },
                          { value: "session_report", label: "类型: 会话战报 (session_report)" },
                          { value: "global_asset", label: "类型: 全局资产 (global_asset)" },
                          { value: "lesson_learned", label: "类型: 攻防教训 (lesson_learned)" },
                          { value: "finding", label: "类型: 验证发现 (finding)" },
                        ]}
                      />
                      <button
                        type="button"
                        onClick={() =>
                          setEditingMemory({
                            ...editingMemory,
                            pinned: !editingMemory.pinned,
                          })
                        }
                        className={`inline-flex items-center gap-1 px-3 py-1 rounded-full border text-[11px] transition ${
                          editingMemory.pinned
                            ? "bg-amber-500/15 border-amber-500/35 text-amber-300"
                            : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)]"
                        }`}
                      >
                        <Pin className="w-3 h-3" />
                        <span>{editingMemory.pinned ? "已置顶（免衰减）" : "置顶记忆"}</span>
                      </button>
                    </div>
                    <textarea
                      rows={6}
                      value={editingMemory.body}
                      onChange={(e) =>
                        setEditingMemory({ ...editingMemory, body: e.target.value })
                      }
                      placeholder="记忆正文（支持 Markdown 与 [[other-slug]] 双链引用）..."
                      className="w-full p-3.5 rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-xs text-[var(--text-primary)] leading-relaxed outline-none resize-none"
                    />
                    <div className="flex justify-end gap-2">
                      <button
                        type="button"
                        onClick={() => setEditingMemory(null)}
                        className="px-4 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-secondary)]"
                      >
                        取消
                      </button>
                      <button
                        type="button"
                        disabled={savingMemory || !editingMemory.title.trim()}
                        onClick={() => void handleSaveMemory()}
                        className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold disabled:opacity-45"
                      >
                        <Save className="w-3.5 h-3.5" />
                        <span>{savingMemory ? "保存中..." : "保存记忆"}</span>
                      </button>
                    </div>
                  </div>
                )}

                {memories.length === 0 ? (
                  <div className="py-12 text-center text-[var(--text-muted)]">
                    当前项目尚无记忆条目，点击右上角「新建记忆」添加。
                  </div>
                ) : (
                  <div className="space-y-2">
                    {memories
                      .filter((m) => !editingMemory?.slug || m.slug !== editingMemory.slug)
                      .map((m) => (
                      <div
                        key={m.slug}
                        className="px-4 py-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] flex items-center justify-between gap-3 transition"
                      >
                        <button
                          type="button"
                          onClick={() => void openMemoryForEdit(m.slug)}
                          className="flex-1 min-w-0 text-left space-y-1 bg-transparent border-0 outline-none focus:outline-none rounded-xl"
                        >
                          <div className="flex items-center gap-2 min-w-0">
                            <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] text-[var(--text-secondary)] shrink-0">
                              {MEMORY_KIND_LABELS[m.kind] || m.kind}
                            </span>
                            <span className="font-medium text-[var(--text-primary)] truncate">
                              {m.title}
                            </span>
                            {m.pinned && (
                              <Pin className="w-3 h-3 text-amber-400 shrink-0" />
                            )}
                            {m.verdict === "Confirmed" && (
                              <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                            )}
                          </div>
                          <div className="flex flex-wrap items-center gap-1.5 text-[10px] font-mono text-[var(--text-muted)]">
                            <span>{m.slug}</span>
                            <span>·</span>
                            <span>{m.scope}</span>
                            {m.links.slice(0, 3).map((lnk) => (
                              <span
                                key={lnk}
                                className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded-full bg-sky-500/10 text-sky-300"
                              >
                                <Link2 className="w-2.5 h-2.5" /> [[{lnk}]]
                              </span>
                            ))}
                          </div>
                        </button>
                        <div className="flex items-center gap-1 shrink-0">
                          <button
                            type="button"
                            onClick={() => void openMemoryForEdit(m.slug)}
                            className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)]"
                          >
                            <Pencil className="w-3 h-3" />
                            <span>查看/编辑</span>
                          </button>
                          <button
                            type="button"
                            onClick={async () => {
                              await memoryDelete(m.slug);
                              if (editingMemory?.slug === m.slug) {
                                setEditingMemory(null);
                              }
                              await loadMemories(memoryQuery);
                              await onProjectUpdated?.();
                              onStatusToast("已删除记忆");
                            }}
                            className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-rose-400 hover:bg-rose-500/10"
                            title="删除记忆"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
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
