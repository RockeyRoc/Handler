import React, { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { AnimatePresence } from "motion/react";
import {
  Bot,
  Box,
  Brain,
  ChevronDown,
  ChevronRight,
  Copy,
  Eye,
  EyeOff,
  FileCode2,
  FilePlus,
  FileText,
  Flag,
  Folder,
  FolderOpen,
  FolderPlus,
  Network,
  Play,
  Plug,
  Plus,
  RefreshCw,
  Scale,
  Search,
  Settings,
  Sparkles,
  Wand2,
  X,
} from "lucide-react";
import {
  assetGraphSummary,
  createWorkspaceEntry,
  deleteMemoryItem,
  getProjectMeta,
  listWorkspaceDir,
  memoryList,
  memoryRead,
  memoryWrite,
  openLocalPath,
  pickLocalFilesDialog,
  stageWorkspaceFilesFromPaths,
  updateMemoryItem,
} from "../api/bridge";
import {
  extractFilesFromDataTransfer,
  isExternalFileDrag,
  uploadBrowserFileSmart,
} from "../utils/fileUpload";
import type {
  AssetGraphSummary,
  CapabilityCheckpoint,
  ProjectMetaDto,
  RunRecord,
  SharedMemoryRecord,
  WorkspaceFileDto,
  WorkspaceSummaryDto,
} from "../types/handler";
const AssetGraphModal = lazy(() =>
  import("./AssetGraphModal").then((m) => ({ default: m.AssetGraphModal })),
);
import type { ProjectSettingsTab } from "./ProjectSettingsModal";
import { MemoryEditorModal, type MemoryEditorDraft } from "./MemoryEditorModal";
import { MemoryListView } from "./MemoryListView";
import { WorkspaceFileEditorPane } from "./WorkspaceFileEditorPane";

interface ProjectOverviewProps {
  workspace: WorkspaceSummaryDto;
  runs: RunRecord[];
  workspaceFiles: WorkspaceFileDto[];
  showHiddenFiles?: boolean;
  onToggleShowHiddenFiles?: () => void;
  checkpoint: CapabilityCheckpoint | null;
  skillsCount?: number;
  mcpCount?: number;
  metaRefreshNonce?: number;
  onSelectRun: (runId: string) => void;
  onOpenProjectGraph?: () => void;
  onOpenSituationCanvas?: () => void;
  onLaunchWithTarget?: (target: string) => void;
  onOpenProjectSettings: (tab?: ProjectSettingsTab, memorySlug?: string | null) => void;
  onRefreshWorkspaceFiles?: () => Promise<void> | void;
  onStatusToast: (msg: string) => void;
  composerElement: React.ReactNode;
}

interface FileTreeNode {
  name: string;
  path: string;
  isDir: boolean;
  children: FileTreeNode[];
}

const FOLDER_COLORS = [
  "text-amber-400",
  "text-sky-400",
  "text-emerald-400",
  "text-rose-400",
  "text-indigo-400",
  "text-teal-400",
];

function isHiddenHandlerPath(relPath: string): boolean {
  const norm = relPath.replace(/\\/g, "/").replace(/^\/+|\/+$/g, "");
  return norm === ".handler" || norm.startsWith(".handler/");
}

function buildFileTree(
  files: WorkspaceFileDto[],
  showHiddenFiles = false,
): FileTreeNode[] {
  const root: FileTreeNode[] = [];
  const map = new Map<string, FileTreeNode>();

  const visible = showHiddenFiles
    ? files
    : files.filter((f) => !isHiddenHandlerPath(f.relative_path));

  const sorted = [...visible].sort((a, b) => {
    if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
    return a.relative_path.localeCompare(b.relative_path);
  });

  for (const f of sorted) {
    const clean = f.relative_path.replace(/\\/g, "/").replace(/^\/+|\/+$/g, "");
    if (!clean) continue;
    const parts = clean.split("/");
    let curPath = "";
    let curList = root;
    for (let i = 0; i < parts.length; i++) {
      const part = parts[i];
      curPath = curPath ? `${curPath}/${part}` : part;
      const isLast = i === parts.length - 1;
      let existing = map.get(curPath);
      if (!existing) {
        existing = {
          name: part,
          path: curPath,
          isDir: isLast ? f.is_dir : true,
          children: [],
        };
        map.set(curPath, existing);
        curList.push(existing);
      }
      curList = existing.children;
    }
  }

  const sortNodes = (nodes: FileTreeNode[]) => {
    nodes.sort((a, b) => {
      if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
      return a.name.localeCompare(b.name);
    });
    for (const n of nodes) {
      if (n.children.length > 0) sortNodes(n.children);
    }
  };
  sortNodes(root);
  return root;
}

export const ProjectOverview: React.FC<ProjectOverviewProps> = ({
  workspace,
  runs,
  workspaceFiles,
  showHiddenFiles,
  onToggleShowHiddenFiles,
  skillsCount = 0,
  mcpCount = 0,
  metaRefreshNonce = 0,
  onSelectRun,
  onOpenSituationCanvas,
  onLaunchWithTarget,
  onOpenProjectSettings,
  onRefreshWorkspaceFiles,
  onStatusToast,
  composerElement,
}) => {
  const [meta, setMeta] = useState<ProjectMetaDto>({
    scope: "",
    custom_prompt: "",
    memory_summary: "",
    goal_url: "",
    goal_prompt: "",
  });
  const [taskFilter, setTaskFilter] = useState("");
  const [taskStatusTab, setTaskStatusTab] = useState<"all" | "running" | "done">("all");
  const [memories, setMemories] = useState<SharedMemoryRecord[]>([]);
  const [editingMemory, setEditingMemory] = useState<MemoryEditorDraft | null>(null);
  const [savingMemory, setSavingMemory] = useState(false);
  const [localShowHidden, setLocalShowHidden] = useState(false);
  const [assetSummary, setAssetSummary] = useState<AssetGraphSummary | null>(null);
  const [assetGraphModalOpen, setAssetGraphModalOpen] = useState(false);
  const [expandedDirs, setExpandedDirs] = useState<Record<string, boolean>>({});
  const [lazyDirFiles, setLazyDirFiles] = useState<Record<string, WorkspaceFileDto[]>>({});
  const [loadingDirs, setLoadingDirs] = useState<Record<string, boolean>>({});
  const [openEditorFiles, setOpenEditorFiles] = useState<string[]>([]);
  const [activeEditorFile, setActiveEditorFile] = useState<string | null>(null);
  const openFileTab = useCallback((relPath: string) => {
    setOpenEditorFiles((prev) => (prev.includes(relPath) ? prev : [...prev, relPath]));
    setActiveEditorFile(relPath);
  }, []);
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
  const [creatingEntry, setCreatingEntry] = useState<"file" | "dir" | null>(null);
  const [newEntryPath, setNewEntryPath] = useState("");
  const [uploadingFiles, setUploadingFiles] = useState(false);
  const uploadInputRef = useRef<HTMLInputElement>(null);

  const effectiveShowHidden =
    showHiddenFiles !== undefined ? showHiddenFiles : localShowHidden;
  const handleToggleHiddenFiles = () => {
    if (onToggleShowHiddenFiles) {
      onToggleShowHiddenFiles();
    } else {
      setLocalShowHidden((v) => !v);
    }
  };

  const handleUploadLocalFiles = async (files: FileList | File[] | null) => {
    if (!files) return;
    const list = Array.isArray(files) ? files : Array.from(files);
    if (list.length === 0) return;
    setUploadingFiles(true);
    let uploadedCount = 0;
    let lastRelPath = "";
    try {
      for (const file of list) {
        const uploaded = await uploadBrowserFileSmart(workspace.path, file);
        uploadedCount += 1;
        lastRelPath = uploaded.path;
      }
      await onRefreshWorkspaceFiles?.();
      setExpandedDirs((prev) => ({ ...prev, uploads: true, attachments: true }));
      if (uploadedCount === 1) {
        onStatusToast(`已上传文件至 ${lastRelPath}`);
      } else if (uploadedCount > 1) {
        onStatusToast(`已上传 ${uploadedCount} 个文件至工作区`);
      }
    } catch (e) {
      onStatusToast(`上传文件失败: ${String(e)}`);
    } finally {
      setUploadingFiles(false);
      if (uploadInputRef.current) {
        uploadInputRef.current.value = "";
      }
    }
  };

  const handleTriggerUploadClick = async () => {
    const picked = await pickLocalFilesDialog("选择要上传到项目的文件");
    if (picked === null) {
      uploadInputRef.current?.click();
      return;
    }
    if (picked.length === 0) return;
    setUploadingFiles(true);
    try {
      const staged = await stageWorkspaceFilesFromPaths(workspace.path, picked);
      await onRefreshWorkspaceFiles?.();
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

  const loadOverviewMeta = useCallback(async () => {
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
    }
    try {
      const list = await memoryList("project", workspace.slug, 40);
      setMemories(list);
    } catch {
      setMemories([]);
    }
    if (workspace.project_mode !== "ctf") {
      try {
        const sum = await assetGraphSummary(workspace.path);
        setAssetSummary(sum);
      } catch {
        setAssetSummary(null);
      }
    } else {
      setAssetSummary(null);
    }
  }, [workspace.path, workspace.slug, workspace.project_mode]);

  useEffect(() => {
    setOpenEditorFiles([]);
    setActiveEditorFile(null);
    setCreatingEntry(null);
    setLazyDirFiles({});
    setLoadingDirs({});
    void loadOverviewMeta();
  }, [loadOverviewMeta, metaRefreshNonce]);

  useEffect(() => {
    let disposed = false;
    let unlistenAssets: (() => void) | undefined;
    let unlistenMemory: (() => void) | undefined;
    void (async () => {
      try {
        const ua = await listen<{ project_id?: string }>(
          "handler://asset-graph-updated",
          (ev) => {
            if (disposed) return;
            if (!ev.payload?.project_id || ev.payload.project_id === workspace.slug) {
              void loadOverviewMeta();
            }
          },
        );
        if (disposed) ua();
        else unlistenAssets = ua;
        const um = await listen<{ project_id?: string }>(
          "handler://memory-updated",
          (ev) => {
            if (disposed) return;
            if (!ev.payload?.project_id || ev.payload.project_id === workspace.slug) {
              void loadOverviewMeta();
            }
          },
        );
        if (disposed) um();
        else unlistenMemory = um;
      } catch {
        // non-Tauri preview
      }
    })();
    return () => {
      disposed = true;
      unlistenAssets?.();
      unlistenMemory?.();
    };
  }, [workspace.slug, loadOverviewMeta]);

  const safeRuns = Array.isArray(runs) ? runs : [];
  const safeFiles = useMemo(() => {
    const base = Array.isArray(workspaceFiles) ? workspaceFiles : [];
    const lazyLists = Object.values(lazyDirFiles);
    if (lazyLists.length === 0) return base;
    const byRel = new Map<string, WorkspaceFileDto>();
    for (const f of base) byRel.set(f.relative_path.replace(/\\/g, "/"), f);
    for (const arr of lazyLists) {
      for (const f of arr) byRel.set(f.relative_path.replace(/\\/g, "/"), f);
    }
    return Array.from(byRel.values());
  }, [workspaceFiles, lazyDirFiles]);
  const fileTree = useMemo(
    () => buildFileTree(safeFiles, effectiveShowHidden),
    [safeFiles, effectiveShowHidden],
  );

  const toggleProjectDir = useCallback(
    (dirPath: string) => {
      const willExpand = !expandedDirs[dirPath];
      setExpandedDirs((prev) => ({
        ...prev,
        [dirPath]: willExpand,
      }));
      if (willExpand) {
        setLoadingDirs((prev) => ({ ...prev, [dirPath]: true }));
        void listWorkspaceDir(workspace.path, dirPath, effectiveShowHidden)
          .then((children) => {
            setLazyDirFiles((prev) => ({ ...prev, [dirPath]: children }));
          })
          .catch(() => {})
          .finally(() => {
            setLoadingDirs((prev) => ({ ...prev, [dirPath]: false }));
          });
      }
    },
    [expandedDirs, workspace.path, effectiveShowHidden],
  );

  const handleOpenMemoryModal = async (rec: SharedMemoryRecord) => {
    try {
      const res = await memoryRead(rec.slug);
      if ("Ok" in res) {
        setEditingMemory({
          slug: res.Ok.record.slug,
          scope: res.Ok.record.scope,
          title: res.Ok.record.title,
          kind: res.Ok.record.kind,
          description: res.Ok.record.description || "",
          content: res.Ok.body ?? res.Ok.record.content ?? "",
          pinned: res.Ok.record.pinned,
        });
        return;
      }
    } catch {
      // fall through to cached record
    }
    setEditingMemory({
      slug: rec.slug,
      scope: rec.scope,
      title: rec.title,
      kind: rec.kind,
      description: rec.description || "",
      content: rec.content || "",
      pinned: rec.pinned,
    });
  };

  const handleSaveMemoryModal = async (draft: MemoryEditorDraft) => {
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
      await loadOverviewMeta();
      onStatusToast("项目记忆已保存，自下个任务起生效");
    } catch (e) {
      onStatusToast(`保存记忆失败: ${String(e)}`);
    } finally {
      setSavingMemory(false);
    }
  };

  const filteredRuns = useMemo(() => {
    const q = taskFilter.trim().toLowerCase();
    return safeRuns.filter((r) => {
      if (taskStatusTab === "running" && r.status !== "running") return false;
      if (taskStatusTab === "done" && r.status === "running") return false;
      if (!q) return true;
      return `${r.title || ""} ${r.goal} ${r.target} ${r.id}`
        .toLowerCase()
        .includes(q);
    });
  }, [safeRuns, taskFilter, taskStatusTab]);

  const handleCreateEntry = async () => {
    if (!creatingEntry || !newEntryPath.trim()) return;
    const rel = newEntryPath.trim().replace(/^\/+/, "");
    try {
      await createWorkspaceEntry(workspace.path, rel, creatingEntry === "dir");
      setCreatingEntry(null);
      setNewEntryPath("");
      await onRefreshWorkspaceFiles?.();
      if (creatingEntry === "file") {
        setActiveEditorFile(rel);
      }
      onStatusToast(`已创建${creatingEntry === "dir" ? "文件夹" : "文件"} ${rel}`);
    } catch (e) {
      onStatusToast(`创建失败: ${String(e)}`);
    }
  };

  const renderTreeNodes = (nodes: FileTreeNode[], depth = 0): React.ReactNode =>
    nodes.map((node, idx) => {
      if (node.isDir) {
        const expanded = Boolean(expandedDirs[node.path]);
        const colorCls = FOLDER_COLORS[(idx + depth) % FOLDER_COLORS.length];
        return (
          <div key={node.path}>
            <button
              type="button"
              onClick={() => toggleProjectDir(node.path)}
              className="w-full flex items-center gap-1.5 pl-2 pr-2 py-1 rounded-full text-[12px] text-[var(--text-primary)] hover:bg-[var(--bg-canvas)] transition text-left"
            >
              {expanded ? (
                <ChevronDown className="w-3 h-3 text-[var(--text-muted)] shrink-0" />
              ) : (
                <ChevronRight className="w-3 h-3 text-[var(--text-muted)] shrink-0" />
              )}
              {expanded ? (
                <FolderOpen className={`w-3.5 h-3.5 shrink-0 ${colorCls}`} />
              ) : (
                <Folder className={`w-3.5 h-3.5 shrink-0 ${colorCls}`} />
              )}
              <span className="truncate font-medium">{node.name}</span>
              {node.children.length > 0 && (
                <span className="ml-auto text-[10px] font-mono text-[var(--text-muted)] shrink-0">
                  {node.children.length}
                </span>
              )}
            </button>
            {expanded && (
              <div className="space-y-0.5 ml-3 pl-1 border-l border-white/[0.055]">
                {loadingDirs[node.path] && node.children.length === 0 ? (
                  <div className="pl-3 py-1 text-[11px] text-[var(--text-muted)]">
                    加载中...
                  </div>
                ) : node.children.length > 0 ? (
                  renderTreeNodes(node.children, depth + 1)
                ) : (
                  <div className="pl-3 py-1 text-[11px] text-[var(--text-muted)]/70 italic">
                    (空文件夹)
                  </div>
                )}
              </div>
            )}
          </div>
        );
      }

      const isCode = /\.(json|py|rs|ts|tsx|js|jsx|sh|c|h|cpp|go|yaml|yml|toml)$/i.test(
        node.name,
      );
      const active = activeEditorFile === node.path;
      return (
        <button
          key={node.path}
          type="button"
          onClick={() => openFileTab(node.path)}
          style={{ paddingLeft: `${depth === 0 ? 18 : 10}px` }}
          className={`w-full flex items-center gap-2 pr-2.5 py-1.5 rounded-full text-[12px] transition text-left focus:outline-none ${
            active
              ? "bg-[var(--bg-popover)] text-[var(--text-primary)] font-medium border border-[var(--border-strong)]"
              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-canvas)]/75 border border-transparent"
          }`}
        >
          {isCode ? (
            <FileCode2 className="w-3.5 h-3.5 text-amber-300/85 shrink-0" />
          ) : (
            <FileText className="w-3.5 h-3.5 text-[var(--text-secondary)] shrink-0" />
          )}
          <span className="truncate font-mono text-[11px]">{node.name}</span>
        </button>
      );
    });

  const hasInstructions = Boolean(
    meta.custom_prompt.trim() || meta.goal_prompt?.trim() || meta.goal_url?.trim(),
  );

  return (
    <div className="h-full flex gap-4 px-5 py-5 min-h-0 overflow-hidden">
      {/* Col 1 (Left): Project Main Area (Title, Composer, Tasks) */}
      <div className="flex-1 min-w-[290px] h-full overflow-y-auto pr-1">
        <div
          className={`${
            activeEditorFile ? "max-w-none" : "max-w-3xl mx-auto"
          } space-y-5`}
        >
            <div className="flex items-start justify-between gap-3">
              <div className="min-w-0">
                <div className="flex items-center gap-2.5">
                  <h1 className="text-xl font-semibold text-[var(--text-primary)] tracking-tight truncate">
                    {workspace.display_name || workspace.slug}
                  </h1>
                </div>
                <div className="text-xs font-mono text-[var(--text-muted)] mt-1 flex flex-wrap items-center gap-2">
                  <span className="inline-flex items-center gap-1 text-emerald-300">
                    <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
                    {workspace.default_host || "local"}
                  </span>
                  <span>·</span>
                  <button
                    type="button"
                    onClick={() =>
                      void openLocalPath(workspace.path).catch((e) =>
                        onStatusToast(`打开项目目录失败: ${String(e)}`),
                      )
                    }
                    className="hover:text-sky-400 underline-offset-2 hover:underline text-left truncate max-w-md"
                    title="点击在资源管理器中打开项目工作目录"
                  >
                    {workspace.path}
                  </button>
                </div>
              </div>

              <div className="flex items-center gap-2 shrink-0">
                <button
                  type="button"
                  onClick={() => onOpenProjectSettings("basics")}
                  className="p-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                  title="项目设置"
                >
                  <Settings className="w-4 h-4" />
                </button>
              </div>
            </div>

            {/* Embedded Composer */}
            {composerElement}

            {/* Project Tasks Section (ClawsGO filter pills + search) */}
            <div className="space-y-3 pt-1">
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex items-center gap-2.5">
                  <h2 className="text-sm font-semibold text-[var(--text-primary)]">
                    任务
                  </h2>
                  <div className="inline-flex items-center p-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px]">
                    {(
                      [
                        { id: "all", label: "全部" },
                        { id: "running", label: "进行中" },
                        { id: "done", label: "已完成" },
                      ] as const
                    ).map((t) => (
                      <button
                        key={t.id}
                        type="button"
                        onClick={() => setTaskStatusTab(t.id)}
                        className={`px-3 py-1 rounded-full transition ${
                          taskStatusTab === t.id
                            ? "bg-[var(--bg-popover)] text-[var(--text-primary)] font-medium"
                            : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                        }`}
                      >
                        {t.label}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]">
                  <Search className="w-3.5 h-3.5 text-[var(--text-muted)]" />
                  <input
                    value={taskFilter}
                    onChange={(e) => setTaskFilter(e.target.value)}
                    placeholder="搜索任务"
                    className="bg-transparent text-xs text-[var(--text-primary)] outline-none w-36"
                  />
                </div>
              </div>

              {filteredRuns.length === 0 ? (
                <div className="py-10 text-center text-xs text-[var(--text-muted)]">
                  没有符合条件的任务
                </div>
              ) : (
                <div className="space-y-1.5">
                  {filteredRuns.map((run) => (
                    <button
                      key={run.id}
                      type="button"
                      onClick={() => onSelectRun(run.id)}
                      className="w-full px-4 py-3 rounded-2xl bg-[var(--bg-card)]/70 hover:bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-left flex items-center justify-between gap-3 transition"
                    >
                      <div className="min-w-0 flex items-center gap-2.5">
                        <span
                          className={`w-2 h-2 rounded-full shrink-0 ${
                            run.status === "running"
                              ? "bg-amber-400 animate-pulse"
                              : run.status === "completed"
                                ? "bg-emerald-400"
                                : "bg-zinc-500"
                          }`}
                        />
                        <div className="min-w-0">
                          <div className="text-xs font-medium text-[var(--text-primary)] truncate">
                            {(run.title && run.title.trim()) || run.goal || run.target}
                          </div>
                          <div className="text-[10px] font-mono text-[var(--text-muted)] mt-0.5 truncate">
                            {run.target} · {run.model_profile}
                          </div>
                        </div>
                      </div>
                      <span className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-[var(--bg-canvas)] text-[10px] font-mono text-[var(--text-secondary)] shrink-0">
                        <Play className="w-2.5 h-2.5 text-emerald-400" />
                        {run.status}
                      </span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          </div>
      </div>

      {/* Col 2 (Middle): ClawsGO Floating File Editor Card between Main Area & Right Cards */}
      <AnimatePresence initial={false}>
        {activeEditorFile && (
          <WorkspaceFileEditorPane
            workspacePath={workspace.path}
            relPath={activeEditorFile}
            tabs={openEditorFiles}
            onSelectTab={setActiveEditorFile}
            onCloseTab={closeFileTab}
            variant="card"
            onClose={closeAllFileTabs}
            onSaved={() => {
              void onRefreshWorkspaceFiles?.();
              onStatusToast(`已保存 ${activeEditorFile}`);
            }}
            onStatusToast={onStatusToast}
          />
        )}
      </AnimatePresence>

      {/* Col 3 (Right): Fixed-edge Scrollable Cards (人格与指令 / 文件 / 记忆 / 能力) */}
      <div className="w-[300px] xl:w-[330px] shrink-0 h-full overflow-y-auto space-y-3.5 pr-0.5">
            {/* Card 1: 人格与指令 Prompt */}
            <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2.5">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
                  <Sparkles className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                  <span>人格与指令</span>
                  <span className="text-[11px] font-normal text-[var(--text-muted)]">
                    Prompt
                  </span>
                </span>
              </div>

              {hasInstructions ? (
                <div className="space-y-1.5 text-xs">
                  {meta.goal_url?.trim() && (
                    <div className="px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[10px] text-sky-300 truncate">
                      Goal: {meta.goal_url.trim()}
                    </div>
                  )}
                  <p className="text-[11px] text-[var(--text-secondary)] line-clamp-3 leading-relaxed whitespace-pre-wrap">
                    {meta.custom_prompt.trim() || meta.goal_prompt?.trim()}
                  </p>
                </div>
              ) : (
                <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
                  写下课题背景、术语和工作约定。这个项目里的每个任务开始前，智能体都会先读一遍。
                </p>
              )}

              <button
                type="button"
                onClick={() => onOpenProjectSettings("persona")}
                className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-popover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] font-medium text-[var(--text-primary)] transition"
              >
                <Plus className="w-3 h-3" />
                <span>{hasInstructions ? "编辑指令" : "写指令"}</span>
              </button>
            </div>

            {/* Card 2: 文件 (ClawsGO live tree + click to view & edit + native WebView2 HTML5 drag-drop upload!) */}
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
                      void handleUploadLocalFiles(dropped);
                    }
                  });
                }
              }}
              className="relative p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2.5"
            >
              {filesDragOver && (
                <div className="absolute inset-0 z-30 rounded-2xl bg-[var(--bg-card)]/90 border-2 border-dashed border-zinc-400/75 flex items-center justify-center pointer-events-none">
                  <span className="text-xs font-medium text-[var(--text-primary)]">
                    松开以直接上传至工作区
                  </span>
                </div>
              )}
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
                  <Folder className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                  <span>文件</span>
                </span>
                <div className="flex items-center gap-0.5">
                  <input
                    ref={uploadInputRef}
                    type="file"
                    multiple
                    className="hidden"
                    onChange={(e) => void handleUploadLocalFiles(e.target.files)}
                  />
                  <button
                    type="button"
                    disabled={uploadingFiles}
                    onClick={() => void handleTriggerUploadClick()}
                    className="p-1 rounded-full hover:bg-[var(--bg-canvas)] text-[var(--text-muted)] hover:text-[var(--text-primary)] disabled:opacity-50 transition"
                    title="上传本地文件（支持 PDF / DOCX / XLSX / PPTX / 文本 / 压缩包 / 大文件）"
                  >
                    <FilePlus className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setCreatingEntry((v) => (v === "dir" ? null : "dir"));
                      setNewEntryPath("");
                    }}
                    className="p-1 rounded-full hover:bg-[var(--bg-canvas)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                    title="新建文件夹"
                  >
                    <FolderPlus className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    onClick={handleToggleHiddenFiles}
                    className={`p-1 rounded-full transition ${
                      effectiveShowHidden
                        ? "bg-[var(--bg-canvas)] text-[var(--text-primary)]"
                        : "hover:bg-[var(--bg-canvas)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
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
                    onClick={() => void onRefreshWorkspaceFiles?.()}
                    className="p-1 rounded-full hover:bg-[var(--bg-canvas)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                    title="刷新文件树"
                  >
                    <RefreshCw className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>

              <div className="text-[10px] font-mono text-[var(--text-muted)] truncate flex items-center gap-1.5">
                <span className="text-emerald-400">●</span>
                <span className="truncate">
                  {workspace.default_host || "local"} · {workspace.source_dir || workspace.path}
                </span>
              </div>

              {creatingEntry && (
                <div className="flex items-center gap-1.5">
                  <input
                    autoFocus
                    value={newEntryPath}
                    onChange={(e) => setNewEntryPath(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") void handleCreateEntry();
                      if (e.key === "Escape") setCreatingEntry(null);
                    }}
                    placeholder={
                      creatingEntry === "dir" ? "目录名，如 notes" : "文件名，如 poc.py"
                    }
                    className="flex-1 min-w-0 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-strong)] font-mono text-[11px] text-[var(--text-primary)] outline-none"
                  />
                  <button
                    type="button"
                    onClick={() => void handleCreateEntry()}
                    className="px-2.5 py-1 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[10px] font-medium shrink-0"
                  >
                    创建
                  </button>
                  <button
                    type="button"
                    onClick={() => setCreatingEntry(null)}
                    className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
              )}

              <div className="space-y-0.5 max-h-[340px] overflow-y-auto pr-0.5">
                {fileTree.length === 0 ? (
                  <div className="py-4 text-center text-[11px] text-[var(--text-muted)]">
                    暂无文件，点击右上角图标可新建文件或上传产物。
                  </div>
                ) : (
                  renderTreeNodes(fileTree, 0)
                )}
              </div>
            </div>

            {/* Card 2.5 (v0.7.0): CTF 极简「赛题进度看板」 vs 非 CTF「全局态势图」 */}
            {workspace.project_mode === "ctf" ? (
              <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-3">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-xs font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
                    <Flag className="w-3.5 h-3.5 text-emerald-400" />
                    <span>赛题进度看板</span>
                    <span className="px-1.5 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-[9px] font-mono text-emerald-300 uppercase">
                      CTF
                    </span>
                  </span>
                  <span className="text-[10.5px] font-mono text-[var(--text-muted)]">
                    {safeRuns.length} 题
                  </span>
                </div>

                {safeRuns.length === 0 ? (
                  <div className="py-4 px-3 rounded-xl bg-[var(--bg-canvas)] border border-dashed border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)] text-center">
                    新建赛题任务后，系统将自动创建独立赛题目录并追踪 JEV Flag 核验状态
                  </div>
                ) : (
                  <div className="space-y-1.5 max-h-[260px] overflow-y-auto pr-0.5">
                    {safeRuns.slice(0, 12).map((run) => {
                      const rawBlob = `${run.title || ""} ${run.goal || ""} ${run.target || ""}`;
                      const flagMatch = rawBlob.match(
                        /\b(?:flag|ctf|tsec|tsecbench)\{[A-Za-z0-9_\-!@#$%^&*+=.?]{4,128}\}/i,
                      );
                      const verifiedFlag = flagMatch ? flagMatch[0] : null;
                      const statusLower = String(run.status || "").toLowerCase();
                      const isConfirmed = Boolean(verifiedFlag) || statusLower === "completed";
                      const isStalled =
                        statusLower === "failed" ||
                        statusLower === "cancelled" ||
                        statusLower === "stalled";
                      const badgeText = isConfirmed
                        ? "已确认 Flag"
                        : isStalled
                          ? "停滞"
                          : "解题中";
                      const badgeCls = isConfirmed
                        ? "bg-emerald-500/15 text-emerald-400 border-emerald-500/35"
                        : isStalled
                          ? "bg-rose-500/15 text-rose-400 border-rose-500/35"
                          : "bg-sky-500/15 text-sky-400 border-sky-500/35";
                      const folderSlug = run.id.replace(/[^A-Za-z0-9._-]/g, "_").slice(0, 32);

                      return (
                        <div
                          key={run.id}
                          className="p-2.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] transition space-y-1.5"
                        >
                          <div className="flex items-center justify-between gap-2">
                            <button
                              type="button"
                              onClick={() => onSelectRun(run.id)}
                              className="text-left text-[11.5px] font-medium text-[var(--text-primary)] truncate hover:underline"
                              title={run.title || run.goal || run.id}
                            >
                              {run.title || run.goal || run.id}
                            </button>
                            <span
                              className={`shrink-0 px-1.5 py-0.5 rounded-full border text-[9.5px] font-medium ${badgeCls}`}
                            >
                              {badgeText}
                            </span>
                          </div>
                          <div className="flex items-center justify-between gap-2 text-[10px] text-[var(--text-muted)]">
                            <span className="font-mono truncate">{folderSlug}/</span>
                            {verifiedFlag && (
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  void navigator.clipboard
                                    ?.writeText(verifiedFlag)
                                    .then(() => onStatusToast(`已复制 Flag: ${verifiedFlag}`));
                                }}
                                className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded-md bg-emerald-500/10 hover:bg-emerald-500/20 text-emerald-400 font-mono transition"
                                title="一键复制已通过 JEV 核验的 Flag"
                              >
                                <Copy className="w-2.5 h-2.5" />
                                <span>复制 Flag</span>
                              </button>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            ) : (
            <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-3">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
                  <Network className="w-3.5 h-3.5 text-emerald-400" />
                  <span>全局态势图</span>
                  {workspace.project_mode && (
                    <span className="px-1.5 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-[9px] font-mono text-emerald-300 uppercase">
                      {workspace.project_mode}
                    </span>
                  )}
                </span>
                <button
                  type="button"
                  onClick={() => {
                    if (onOpenSituationCanvas) {
                      onOpenSituationCanvas();
                    } else {
                      setAssetGraphModalOpen(true);
                    }
                  }}
                  className="inline-flex items-center gap-0.5 text-[11px] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                >
                  <span>打开工作台</span>
                  <ChevronRight className="w-3 h-3" />
                </button>
              </div>

              {/* 4 High-Contrast Severity Badges (Dark & Light semantic tokens) */}
              <div className="grid grid-cols-4 gap-1.5 text-center font-mono">
                <div className="px-1.5 py-2 rounded-2xl bg-[var(--sev-critical-bg)] border border-[var(--sev-critical-border)]">
                  <div className="text-[14px] font-bold text-[var(--sev-critical-text)] leading-tight">
                    {assetSummary?.critical_count ?? 0}
                  </div>
                  <div className="text-[10px] font-sans font-medium text-[var(--sev-critical-sub)] mt-0.5">
                    严重
                  </div>
                </div>
                <div className="px-1.5 py-2 rounded-2xl bg-[var(--sev-high-bg)] border border-[var(--sev-high-border)]">
                  <div className="text-[14px] font-bold text-[var(--sev-high-text)] leading-tight">
                    {assetSummary?.high_count ?? 0}
                  </div>
                  <div className="text-[10px] font-sans font-medium text-[var(--sev-high-sub)] mt-0.5">
                    高危
                  </div>
                </div>
                <div className="px-1.5 py-2 rounded-2xl bg-[var(--sev-medium-bg)] border border-[var(--sev-medium-border)]">
                  <div className="text-[14px] font-bold text-[var(--sev-medium-text)] leading-tight">
                    {assetSummary?.medium_count ?? 0}
                  </div>
                  <div className="text-[10px] font-sans font-medium text-[var(--sev-medium-sub)] mt-0.5">
                    中危
                  </div>
                </div>
                <div className="px-1.5 py-2 rounded-2xl bg-[var(--sev-low-bg)] border border-[var(--sev-low-border)]">
                  <div className="text-[14px] font-bold text-[var(--sev-low-text)] leading-tight">
                    {assetSummary?.low_count ?? 0}
                  </div>
                  <div className="text-[10px] font-sans font-medium text-[var(--sev-low-sub)] mt-0.5">
                    低危
                  </div>
                </div>
              </div>

              {/* Structured Asset Counters Row */}
              <div className="grid grid-cols-3 gap-1.5 text-[10.5px] text-[var(--text-secondary)]">
                <div className="px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between">
                  <span>域名</span>
                  <span className="font-mono font-medium text-[var(--text-primary)]">{assetSummary?.domain_count ?? 0}</span>
                </div>
                <div className="px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between">
                  <span>站点</span>
                  <span className="font-mono font-medium text-[var(--text-primary)]">{assetSummary?.site_count ?? 0}</span>
                </div>
                <div className="px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between">
                  <span>接口</span>
                  <span className="font-mono font-medium text-[var(--text-primary)]">{assetSummary?.endpoint_count ?? 0}</span>
                </div>
                <div className="px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between">
                  <span>参数</span>
                  <span className="font-mono font-medium text-[var(--text-primary)]">{assetSummary?.parameter_count ?? 0}</span>
                </div>
                <div className="px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between">
                  <span>指纹</span>
                  <span className="font-mono font-medium text-[var(--text-primary)]">{assetSummary?.fingerprint_count ?? 0}</span>
                </div>
                <div className="px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between">
                  <span>服务</span>
                  <span className="font-mono font-medium text-[var(--text-primary)]">{assetSummary?.service_count ?? 0}</span>
                </div>
              </div>

              {/* Coverage Progress Bar */}
              <div className="space-y-1">
                <div className="flex items-center justify-between text-[10.5px] text-[var(--text-muted)]">
                  <span>
                    测试覆盖率 ({assetSummary?.tested_in_scope ?? 0}/{assetSummary?.total_in_scope ?? 0})
                  </span>
                  <span className="font-mono">
                    {(assetSummary?.verify_count ?? 0) > 0
                      ? `待复核 ${assetSummary?.verify_count} · `
                      : ""}
                    {(assetSummary?.coverage_pct ?? 0).toFixed(0)}%
                  </span>
                </div>
                <div className="h-1.5 rounded-full bg-[var(--bg-rail-deep)] overflow-hidden">
                  <div
                    className="h-full rounded-full bg-emerald-500 transition-all"
                    style={{ width: `${Math.min(100, Math.max(0, assetSummary?.coverage_pct ?? 0))}%` }}
                  />
                </div>
              </div>
            </div>
            )}

            {/* Card 3: 记忆 (v0.6.8 Minimalist Single-Column Cards + Direct Click-to-Edit Modal) */}
            <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2.5">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
                  <Brain className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                  <span>记忆</span>
                  <span className="font-mono text-[11px] font-normal text-[var(--text-muted)]">
                    {memories.length}
                  </span>
                </span>
                <button
                  type="button"
                  onClick={() => onOpenProjectSettings("memory")}
                  className="inline-flex items-center gap-0.5 text-[11px] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                >
                  <span>管理</span>
                  <ChevronRight className="w-3 h-3" />
                </button>
              </div>

              {memories.length === 0 ? (
                <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
                  暂无项目记忆，点击「管理」可新增或编辑跨智能体共享记忆。
                </p>
              ) : (
                <MemoryListView
                  memories={memories.slice(0, 5)}
                  compact
                  onSelect={(rec) => void handleOpenMemoryModal(rec)}
                  onDelete={async (slug) => {
                    await deleteMemoryItem(slug);
                    await loadOverviewMeta();
                    onStatusToast("已删除记忆");
                  }}
                />
              )}
            </div>

            {/* Card 4: 能力 (Skills / MCP / Docker / Agent Gateway) */}
            <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2.5">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
                  <Sparkles className="w-3.5 h-3.5 text-[var(--text-secondary)]" />
                  <span>能力</span>
                </span>
                <button
                  type="button"
                  onClick={() => onOpenProjectSettings("mcp")}
                  className="p-1 rounded-full hover:bg-[var(--bg-canvas)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                  title="配置项目能力"
                >
                  <Plus className="w-3.5 h-3.5" />
                </button>
              </div>

              <div className="text-[11px] text-[var(--text-muted)]">
                工具、内置技能、内置 MCP 与 Agent 网关默认全部开启。
              </div>

              <div className="flex flex-wrap gap-1.5">
                <button
                  type="button"
                  onClick={() => onOpenProjectSettings("policy")}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                >
                  <Scale className="w-3 h-3 text-rose-400" />
                  <span>评分标准</span>
                </button>
                <button
                  type="button"
                  onClick={() => onOpenProjectSettings("skills")}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                >
                  <Wand2 className="w-3 h-3 text-amber-400" />
                  <span>技能 {skillsCount > 0 ? `(${skillsCount})` : ""}</span>
                </button>
                <button
                  type="button"
                  onClick={() => onOpenProjectSettings("mcp")}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                >
                  <Plug className="w-3 h-3 text-sky-400" />
                  <span>MCP {mcpCount > 0 ? `(+${mcpCount})` : ""}</span>
                </button>
                <button
                  type="button"
                  onClick={() => onOpenProjectSettings("docker")}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                >
                  <Box className="w-3 h-3 text-emerald-400" />
                  <span>容器</span>
                </button>
                <button
                  type="button"
                  onClick={() => onOpenProjectSettings("gateway")}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                >
                  <Bot className="w-3 h-3 text-indigo-400" />
                  <span>网关</span>
                </button>
              </div>
            </div>
      </div>
      <MemoryEditorModal
        open={Boolean(editingMemory)}
        initialDraft={editingMemory}
        saving={savingMemory}
        onClose={() => setEditingMemory(null)}
        onSave={handleSaveMemoryModal}
      />
      {assetGraphModalOpen && (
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
            open={assetGraphModalOpen}
            workspace={workspace}
            onClose={() => setAssetGraphModalOpen(false)}
            onJumpToRun={onSelectRun}
            onLaunchWithTarget={onLaunchWithTarget}
            onStatusToast={onStatusToast}
            onAssetGraphChanged={() => void loadOverviewMeta()}
          />
        </Suspense>
      )}
    </div>
  );
};
