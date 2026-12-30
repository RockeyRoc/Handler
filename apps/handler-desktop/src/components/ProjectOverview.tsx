import React, { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { AnimatePresence } from "motion/react";
import {
  Bot,
  Box,
  Brain,
  ChevronDown,
  ChevronRight,
  Eye,
  EyeOff,
  FileCode2,
  FilePlus,
  FileText,
  Folder,
  FolderOpen,
  FolderPlus,
  Network,
  Plug,
  RefreshCw,
  Scale,
  Search,
  Settings,
  Sparkles,
  Trash2,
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
  pickLocalDirectory,
  pickLocalFilesDialog,
  saveProjectMeta,
  stageWorkspaceFilesFromPaths,
  updateMemoryItem,
} from "../api/bridge";
import { PortalPopover } from "./PortalPopover";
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
  TopAppMode,
  WorkspaceFileDto,
  WorkspaceSummaryDto,
} from "../types/handler";
const AssetGraphModal = lazy(() =>
  import("./AssetGraphModal").then((m) => ({ default: m.AssetGraphModal })),
);
import type { ProjectSettingsTab } from "./ProjectSettingsModal";
import { MemoryEditorModal, type MemoryEditorDraft } from "./MemoryEditorModal";
import { MemoryListView } from "./MemoryListView";
import { ProjectConsoleDashboard } from "./pentest/ProjectConsoleDashboard";
import type { PentestSubView } from "./pentest/PentestWorkbenchView";
import { WorkspaceFileEditorPane } from "./WorkspaceFileEditorPane";

interface ProjectOverviewProps {
  workspace: WorkspaceSummaryDto;
  topAppMode?: TopAppMode;
  showAssetGraph: boolean;
  runs: RunRecord[];
  workspaceFiles: WorkspaceFileDto[];
  showHiddenFiles?: boolean;
  onToggleShowHiddenFiles?: () => void;
  checkpoint: CapabilityCheckpoint | null;
  skillsCount?: number;
  mcpCount?: number;
  metaRefreshNonce?: number;
  onSelectRun: (runId: string) => void;
  onNavigateWorkbench?: (view: PentestSubView) => void;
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
  topAppMode = "contest",
  showAssetGraph,
  runs,
  workspaceFiles,
  showHiddenFiles,
  onToggleShowHiddenFiles,
  skillsCount = 0,
  mcpCount = 0,
  metaRefreshNonce = 0,
  onSelectRun,
  onNavigateWorkbench,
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
    linked_folders: [],
  });
  const [folderMenuOpen, setFolderMenuOpen] = useState(false);
  const [folderSearch, setFolderSearch] = useState("");
  const folderBtnRef = useRef<HTMLButtonElement>(null);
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

  const isCtf = workspace.project_mode === "ctf";
  const loadOverviewMeta = useCallback(async () => {
    try {
      const m = await getProjectMeta(workspace.path);
      setMeta({
        ...m,
        scope: m.scope || "",
        custom_prompt: m.custom_prompt || "",
        memory_summary: isCtf ? "" : m.memory_summary || "",
        goal_url: m.goal_url || "",
        goal_prompt: m.goal_prompt || "",
        linked_folders: Array.isArray(m.linked_folders) ? m.linked_folders : [],
      });
    } catch {
      // ignore
    }
    // Legacy project records can span multiple challenges. Only the explicit
    // management dialog may fetch these records in a CTF workspace.
    if (isCtf || !workspace.project_mode) return;
    try {
      const list = await memoryList("project", workspace.slug, 40);
      setMemories(list);
    } catch {
      setMemories([]);
    }
    if (showAssetGraph) {
      try {
        const sum = await assetGraphSummary(workspace.path);
        setAssetSummary(sum);
      } catch {
        setAssetSummary(null);
      }
    } else {
      setAssetSummary(null);
    }
  }, [workspace.path, workspace.slug, workspace.project_mode, isCtf, showAssetGraph]);

  useEffect(() => {
    setOpenEditorFiles([]);
    setActiveEditorFile(null);
    setCreatingEntry(null);
    setLazyDirFiles({});
    setLoadingDirs({});
    void loadOverviewMeta();
  }, [loadOverviewMeta, metaRefreshNonce]);

  useEffect(() => {
    if (isCtf || !workspace.project_mode) return;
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
  }, [workspace.slug, workspace.project_mode, isCtf, loadOverviewMeta]);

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

  const handleAddLinkedFolder = async () => {
    setFolderMenuOpen(false);
    const picked = await pickLocalDirectory("选择要关联到此项目的文件夹");
    if (!picked) return;
    const norm = picked.trim();
    if (!norm) return;
    const existing = Array.isArray(meta.linked_folders) ? meta.linked_folders : [];
    if (existing.some((p) => p.toLowerCase() === norm.toLowerCase())) {
      onStatusToast("该文件夹已关联到此项目");
      return;
    }
    const nextMeta: ProjectMetaDto = {
      ...meta,
      linked_folders: [...existing, norm],
    };
    try {
      const saved = await saveProjectMeta(workspace.path, nextMeta);
      setMeta({
        ...saved,
        linked_folders: Array.isArray(saved.linked_folders) ? saved.linked_folders : nextMeta.linked_folders,
      });
      const baseName = norm.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || norm;
      onStatusToast(`已关联文件夹「${baseName}」到当前项目`);
    } catch (e) {
      onStatusToast(`保存关联文件夹失败: ${String(e)}`);
    }
  };

  const handleRemoveLinkedFolder = async (folderPath: string) => {
    const existing = Array.isArray(meta.linked_folders) ? meta.linked_folders : [];
    const nextMeta: ProjectMetaDto = {
      ...meta,
      linked_folders: existing.filter((p) => p !== folderPath),
    };
    try {
      const saved = await saveProjectMeta(workspace.path, nextMeta);
      setMeta({
        ...saved,
        linked_folders: Array.isArray(saved.linked_folders) ? saved.linked_folders : nextMeta.linked_folders,
      });
      onStatusToast("已移除关联文件夹");
    } catch (e) {
      onStatusToast(`移除文件夹失败: ${String(e)}`);
    }
  };

  const linkedFolders = Array.isArray(meta.linked_folders) ? meta.linked_folders : [];
  const filteredLinkedFolders = useMemo(() => {
    const q = folderSearch.trim().toLowerCase();
    const list = [
      ...(workspace.source_dir && workspace.source_dir !== workspace.path
        ? [{ path: workspace.source_dir, removable: false }]
        : []),
      ...linkedFolders.map((p) => ({ path: p, removable: true })),
    ];
    if (!q) return list;
    return list.filter((item) => item.path.toLowerCase().includes(q));
  }, [workspace.source_dir, workspace.path, linkedFolders, folderSearch]);

  const hasInstructions = Boolean(
    meta.custom_prompt.trim() || meta.goal_prompt?.trim() || meta.goal_url?.trim(),
  );

  return (
    <div className="h-full flex gap-8 px-7 py-6 min-h-0 overflow-hidden bg-[var(--bg-canvas)]">
      {/* Col 1 (Left): Project Main Area (Editorial Serif Title, Composer, Tasks) */}
      <div className="flex-1 min-w-[290px] h-full overflow-y-auto pr-1">
        <div
          className={`${
            activeEditorFile ? "max-w-none" : "max-w-[680px] mx-auto"
          } space-y-6`}
        >
            <div className="flex items-start justify-between gap-3">
              <div className="min-w-0">
                <div className="flex items-center gap-2.5">
                  <h1 className="font-editorial-serif text-[28px] sm:text-[32px] font-normal text-[var(--text-primary)] tracking-[-0.015em] leading-tight truncate">
                    {workspace.display_name || workspace.slug}
                  </h1>
                </div>
                <div className="text-[11.5px] font-mono text-[var(--text-muted)] mt-1.5 flex flex-wrap items-center gap-2">
                  <span className="inline-flex items-center gap-1.5 text-[var(--text-secondary)]">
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
                    className="hover:text-[var(--text-primary)] underline-offset-2 hover:underline text-left truncate max-w-md transition-colors"
                    title="点击在资源管理器中打开项目工作目录"
                  >
                    {workspace.path}
                  </button>
                </div>
              </div>

              <div className="flex items-center gap-1.5 shrink-0 pt-1">
                <button
                  type="button"
                  onClick={() => onOpenProjectSettings("basics")}
                  className="p-2 rounded-lg hover:bg-white/[0.06] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                  title="项目设置"
                >
                  <Settings className="w-4 h-4" />
                </button>
              </div>
            </div>

            {/* Embedded Composer */}
            {composerElement}

            {/* Fig 10 Claude Desktop Multi-Folder Bar (`添加文件夹 ⌄` right below Project Home Composer) */}
            <div className="flex flex-wrap items-center gap-2 -mt-3 px-1">
              <button
                ref={folderBtnRef}
                type="button"
                onClick={() => setFolderMenuOpen((v) => !v)}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg hover:bg-[var(--bg-card)] text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
              >
                <Folder className="w-3.5 h-3.5 text-[var(--text-muted)] stroke-[1.75]" />
                <span>
                  {linkedFolders.length > 0 ? `已关联文件夹 (${linkedFolders.length})` : "添加文件夹"}
                </span>
                <ChevronDown className="w-3 h-3 text-[var(--text-muted)]" />
              </button>

              {linkedFolders.slice(0, 4).map((fp) => {
                const bname = fp.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || fp;
                return (
                  <span
                    key={fp}
                    className="group inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] max-w-[200px]"
                    title={fp}
                  >
                    <button
                      type="button"
                      onClick={() => void openLocalPath(fp).catch(() => {})}
                      className="inline-flex items-center gap-1 min-w-0 hover:text-[var(--text-primary)] transition"
                    >
                      <Folder className="w-3 h-3 shrink-0 text-[var(--text-muted)]" />
                      <span className="truncate">{bname}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleRemoveLinkedFolder(fp)}
                      className="text-[var(--text-muted)] hover:text-rose-400 transition shrink-0"
                      title="取消关联"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  </span>
                );
              })}

              <PortalPopover
                open={folderMenuOpen}
                anchorRef={folderBtnRef}
                onClose={() => setFolderMenuOpen(false)}
                placement="auto"
                offset={6}
                className="w-[420px] max-w-[90vw] rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden"
              >
                <div className="px-3 py-2.5 border-b border-[var(--border-subtle)] flex items-center gap-2">
                  <Search className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                  <input
                    value={folderSearch}
                    onChange={(e) => setFolderSearch(e.target.value)}
                    placeholder="搜索文件夹"
                    className="w-full bg-transparent text-[12.5px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none"
                  />
                </div>
                <div className="max-h-64 overflow-y-auto p-1.5 space-y-0.5">
                  {filteredLinkedFolders.length === 0 ? (
                    <div className="px-3 py-4 text-center text-[11.5px] text-[var(--text-muted)]">
                      暂无已关联的本地文件夹，点击下方按钮添加
                    </div>
                  ) : (
                    filteredLinkedFolders.map((item) => {
                      const bname = item.path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || item.path;
                      return (
                        <div
                          key={item.path}
                          className="group flex items-center justify-between gap-2 px-3 py-2 rounded-xl hover:bg-[var(--bg-card)] transition"
                        >
                          <button
                            type="button"
                            onClick={() => {
                              setFolderMenuOpen(false);
                              void openLocalPath(item.path).catch((e) =>
                                onStatusToast(`打开文件夹失败: ${String(e)}`),
                              );
                            }}
                            className="flex items-start gap-2.5 min-w-0 flex-1 text-left"
                          >
                            <Folder className="w-4 h-4 text-[var(--text-secondary)] shrink-0 mt-0.5 stroke-[1.75]" />
                            <span className="min-w-0 flex-1">
                              <span className="block text-[12.5px] font-medium text-[var(--text-primary)] truncate">
                                {bname}
                              </span>
                              <span className="block text-[11px] font-mono text-[var(--text-muted)] truncate mt-0.5">
                                {item.path}
                              </span>
                            </span>
                          </button>
                          {item.removable && (
                            <button
                              type="button"
                              onClick={() => void handleRemoveLinkedFolder(item.path)}
                              className="opacity-0 group-hover:opacity-100 p-1.5 rounded-lg text-[var(--text-muted)] hover:text-rose-400 hover:bg-[var(--bg-canvas)] transition shrink-0"
                              title="移除此关联文件夹"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          )}
                        </div>
                      );
                    })
                  )}
                </div>
                <div className="border-t border-[var(--border-subtle)] p-1.5">
                  <button
                    type="button"
                    onClick={() => void handleAddLinkedFolder()}
                    className="w-full flex items-center gap-2.5 px-3 py-2 rounded-xl text-[12.5px] text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                  >
                    <FolderPlus className="w-4 h-4 text-[var(--text-secondary)] stroke-[1.75]" />
                    <span>添加文件夹</span>
                  </button>
                </div>
              </PortalPopover>
            </div>

            {/* Pentest mode ONLY: Enterprise console statistics dashboard (removed from CTF / Competition mode) */}
            {topAppMode === "pentest" && !isCtf ? (
              <ProjectConsoleDashboard
                projectId={workspace.slug || workspace.path}
                workspacePath={workspace.path}
                projectMode={workspace.project_mode}
                runs={safeRuns}
                onSelectRun={onSelectRun}
                onNavigateWorkbench={onNavigateWorkbench}
              />
            ) : (
              <div className="space-y-2 pt-2">
                <div className="text-[12px] font-medium text-[var(--text-muted)] px-1">
                  项目会话 ({safeRuns.length})
                </div>
                {safeRuns.length === 0 ? (
                  <div className="rounded-xl border border-dashed border-[var(--border-subtle)] px-4 py-6 text-center text-[12px] text-[var(--text-muted)]">
                    在上方输入框发起任务，会话将自动归档到此项目下。
                  </div>
                ) : (
                  <div className="divide-y divide-[var(--border-subtle)] rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-card)]/40 overflow-hidden">
                    {safeRuns.slice(0, 12).map((r) => (
                      <button
                        key={r.id}
                        type="button"
                        onClick={() => onSelectRun(r.id)}
                        className="w-full px-4 py-2.5 flex items-center justify-between gap-3 text-left hover:bg-[var(--bg-card-hover)] transition"
                      >
                        <span className="text-[13px] text-[var(--text-primary)] truncate">
                          {(r.title && r.title.trim()) || r.goal || r.target || r.id.slice(0, 14)}
                        </span>
                        <span className="text-[11px] font-mono text-[var(--text-muted)] shrink-0">
                          {r.created_at ? r.created_at.replace("T", " ").slice(0, 16) : r.status}
                        </span>
                      </button>
                    ))}
                  </div>
                )}
              </div>
            )}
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

      {/* Col 3 (Right): Serene Reference Metadata Column (人格与指令 / 文件 / 记忆 / 能力) */}
      <div className="w-[300px] xl:w-[324px] shrink-0 h-full overflow-y-auto divide-y divide-[var(--border-subtle)] pr-1">
            {/* Section 1: 人格与指令 Prompt */}
            <div className="py-3.5 first:pt-1 space-y-2">
              <div className="flex items-center justify-between gap-2">
                <span className="text-[13px] font-medium text-[var(--text-primary)] flex items-center gap-2">
                  <Sparkles className="w-3.5 h-3.5 text-[var(--text-muted)]" />
                  <span>人格与指令</span>
                </span>
                <button
                  type="button"
                  onClick={() => onOpenProjectSettings("persona")}
                  className="text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                >
                  {hasInstructions ? "编辑" : "添加"}
                </button>
              </div>

              {hasInstructions ? (
                <div className="space-y-1.5 text-xs pl-5">
                  {meta.goal_url?.trim() && (
                    <div className="px-2 py-0.5 rounded-md bg-white/[0.04] font-mono text-[10.5px] text-[var(--text-secondary)] truncate">
                      Goal: {meta.goal_url.trim()}
                    </div>
                  )}
                  <p className="text-[12px] text-[var(--text-muted)] line-clamp-3 leading-relaxed whitespace-pre-wrap">
                    {meta.custom_prompt.trim() || meta.goal_prompt?.trim()}
                  </p>
                </div>
              ) : (
                <p className="text-[11.5px] text-[var(--text-muted)] leading-relaxed pl-5">
                  写下课题背景、术语与工作约定，每次会话前自动读取。
                </p>
              )}
            </div>

            {/* Section 2: 文件 (Live tree + click to view & edit + native WebView2 drag-drop upload) */}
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
              className="relative py-3.5 space-y-2.5"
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

            {/* Card 2.5: 仅普通项目显示态势图 */}
            {!isCtf && showAssetGraph && workspace.project_mode !== "src" && workspace.project_mode !== "pentest" && (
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

            {/* Section 3: 记忆 */}
            <div className="py-3.5 space-y-2.5">
              <div className="flex items-center justify-between gap-2">
                <span className="text-[13px] font-medium text-[var(--text-primary)] flex items-center gap-2">
                  <Brain className="w-3.5 h-3.5 text-[var(--text-muted)]" />
                  <span>{isCtf ? "历史项目记忆（不自动载入）" : "记忆"}</span>
                  {!isCtf && (
                    <span className="font-mono text-[11px] font-normal text-[var(--text-muted)]">
                      {memories.length}
                    </span>
                  )}
                </span>
                <button
                  type="button"
                  onClick={() => onOpenProjectSettings("memory")}
                  className="text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                >
                  查看
                </button>
              </div>

              {isCtf ? (
                <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
                  本题新笔记位于 <code className="break-all">{"challenges/<分类>/<会话ID>/memory/"}</code>。
                  点击「管理」可查看历史项目记忆。
                </p>
              ) : memories.length === 0 ? (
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

            {/* Section 4: 能力 (Skills / MCP / Docker / Agent Gateway) */}
            <div className="py-3.5 space-y-2.5">
              <div className="flex items-center justify-between gap-2">
                <span className="text-[13px] font-medium text-[var(--text-primary)] flex items-center gap-2">
                  <Sparkles className="w-3.5 h-3.5 text-[var(--text-muted)]" />
                  <span>能力与扩展</span>
                </span>
                <button
                  type="button"
                  onClick={() => onOpenProjectSettings("mcp")}
                  className="text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                  title="配置项目能力"
                >
                  配置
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
        open={!isCtf && Boolean(editingMemory)}
        initialDraft={editingMemory}
        saving={savingMemory}
        onClose={() => setEditingMemory(null)}
        onSave={handleSaveMemoryModal}
      />
      {showAssetGraph && assetGraphModalOpen && (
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
