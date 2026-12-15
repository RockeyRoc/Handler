import React, { useState } from "react";
import {
  ArrowUpLeft,
  Check,
  Cloud,
  Folder,
  FolderOpen,
  FolderPlus,
  RefreshCw,
  X,
} from "lucide-react";
import {
  createHostDirectory,
  listHostDirectories,
  pickLocalDirectory,
} from "../api/bridge";
import { CapsuleSelect } from "./CapsuleSelect";
import type { HostDirEntryDto, HostEnvironmentDto, ProjectMode } from "../types/handler";

const PROJECT_MODE_OPTIONS: {
  value: ProjectMode;
  label: string;
  badge: string;
  hint: string;
}[] = [
  {
    value: "src",
    label: "SRC 漏洞挖掘",
    badge: "SRC",
    hint: "自动初始化 scope.md 授权边界、开启目标范围强护栏与全局资产态势母图，优先调度 src-* 技能",
  },
  {
    value: "pentest",
    label: "常规渗透",
    badge: "PENTEST",
    hint: "均衡调度 Web / 内网 / 提权与常见 CVE 技能，启用标准背压与目标段范围提醒",
  },
  {
    value: "ctf",
    label: "CTF 竞赛",
    badge: "CTF",
    hint: "优先 ctf-fast-triage 与 Pwn / Reverse / Crypto / Web 技能，低超时快速取证",
  },
  {
    value: "audit",
    label: "代码审计",
    badge: "AUDIT",
    hint: "默认关闭外连扫描聚焦本地源码/Git 仓库，优先 semgrep_scan 与白盒污点分析",
  },
];

const LAST_PROJECT_MODE_KEY = "handler.lastProjectMode";

interface CreateProjectModalProps {
  open: boolean;
  hostEnvironments: HostEnvironmentDto[];
  defaultHostId: string;
  onClose: () => void;
  onCreate: (params: {
    displayName: string;
    sourceDir: string | null;
    defaultHost: string;
    projectMode: ProjectMode;
  }) => Promise<void>;
}

function parentHostPath(currentPath: string): string {
  if (currentPath.startsWith("/")) {
    const clean = currentPath.replace(/\/+$/, "");
    const idx = clean.lastIndexOf("/");
    if (idx <= 0) return "/";
    return clean.slice(0, idx);
  }
  const cleanWin = currentPath.replace(/\\+$/, "");
  const idx = cleanWin.lastIndexOf("\\");
  if (idx <= 2) return cleanWin;
  return cleanWin.slice(0, idx);
}

export const CreateProjectModal: React.FC<CreateProjectModalProps> = ({
  open,
  hostEnvironments,
  defaultHostId,
  onClose,
  onCreate,
}) => {
  const [name, setName] = useState("");
  const [projectMode, setProjectMode] = useState<ProjectMode>(() => {
    try {
      const saved = localStorage.getItem(LAST_PROJECT_MODE_KEY) as ProjectMode | null;
      if (saved && ["src", "pentest", "ctf", "audit"].includes(saved)) return saved;
    } catch {
      // ignore
    }
    return "pentest";
  });
  const [sourceDir, setSourceDir] = useState("");
  const [hostId, setHostId] = useState(defaultHostId || "wsl_kali");
  const [submitting, setSubmitting] = useState(false);

  // Built-in host/Kali directory browser & creator
  const [browserOpen, setBrowserOpen] = useState(false);
  const [browsePath, setBrowsePath] = useState("");
  const [browseEntries, setBrowseEntries] = useState<HostDirEntryDto[]>([]);
  const [browseLoading, setBrowseLoading] = useState(false);
  const [browseError, setBrowseError] = useState<string | null>(null);
  const [newFolderName, setNewFolderName] = useState("");
  const [creatingFolder, setCreatingFolder] = useState(false);
  const [pickingDir, setPickingDir] = useState(false);

  if (!open) return null;

  const hostOptions = hostEnvironments.map((h) => ({
    value: h.id,
    label: h.label,
    icon: <Cloud className="w-3 h-3 text-[var(--text-secondary)]" />,
  }));

  const loadDirectoryListing = async (targetPath?: string) => {
    setBrowseLoading(true);
    setBrowseError(null);
    try {
      const res = await listHostDirectories(hostId, targetPath);
      setBrowsePath(res.current_path);
      setBrowseEntries(res.entries);
    } catch (e) {
      setBrowseError(String(e));
    } finally {
      setBrowseLoading(false);
    }
  };

  const handleBrowse = async () => {
    if (pickingDir) return;
    setPickingDir(true);
    setBrowseError(null);
    try {
      const picked = await pickLocalDirectory(hostId, sourceDir || undefined);
      if (picked) {
        setSourceDir(picked);
        if (!name.trim()) {
          const parts = picked.replace(/\\/g, "/").split("/").filter(Boolean);
          if (parts.length > 0) {
            setName(parts[parts.length - 1]);
          }
        }
        return;
      }
      // If system dialog cancelled or unavailable, fall back to built-in host directory browser
      if (!browserOpen) {
        setBrowserOpen(true);
        await loadDirectoryListing(sourceDir || undefined);
      }
    } catch (e) {
      setBrowseError(String(e));
      setBrowserOpen(true);
      await loadDirectoryListing(sourceDir || undefined);
    } finally {
      setPickingDir(false);
    }
  };

  const handleCreateSubfolder = async () => {
    const clean = newFolderName.trim().replace(/[\\/]+/g, "");
    if (!clean) return;
    const base = browsePath || (hostId === "wsl_kali" ? "~/handler-work" : "");
    if (!base) return;
    const joined =
      base.startsWith("/") || base.startsWith("~/") || base === "~"
        ? `${base.replace(/\/+$/, "")}/${clean}`
        : `${base.replace(/\\+$/, "")}\\${clean}`;

    setCreatingFolder(true);
    setBrowseError(null);
    try {
      const created = await createHostDirectory(hostId, joined);
      setNewFolderName("");
      await loadDirectoryListing(created);
      setSourceDir(created);
      if (!name.trim()) {
        setName(clean);
      }
    } catch (e) {
      setBrowseError(String(e));
    } finally {
      setCreatingFolder(false);
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) return;
    setSubmitting(true);
    setBrowseError(null);
    try {
      try {
        localStorage.setItem(LAST_PROJECT_MODE_KEY, projectMode);
      } catch {
        // ignore
      }
      await onCreate({
        displayName: trimmed,
        sourceDir: sourceDir.trim() || null,
        defaultHost: hostId,
        projectMode,
      });
      setName("");
      setSourceDir("");
      setBrowserOpen(false);
      onClose();
    } catch (e) {
      setBrowseError(String(e));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-xs px-4">
      <form
        onSubmit={(e) => void handleSubmit(e)}
        className="w-full max-w-lg rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-6 space-y-4 animate-popover-in max-h-[90vh] overflow-y-auto"
      >
        <div className="space-y-1">
          <div className="flex items-center justify-between">
            <h2 className="text-base font-semibold text-[var(--text-primary)]">
              新建项目
            </h2>
            <button
              type="button"
              onClick={onClose}
              className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
          <p className="text-xs text-[var(--text-muted)]">
            项目在选定主机上有自己的工作目录；选择 WSL 主机时默认存储在 ~/handler-work 下。
          </p>
        </div>

        <label className="block space-y-2 text-xs">
          <span className="text-[var(--text-primary)] font-medium block">
            名称
          </span>
          <input
            autoFocus
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="输入项目名称（支持中文、字母、数字）"
            className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)] transition"
          />
        </label>

        <div className="space-y-2 text-xs">
          <span className="text-[var(--text-primary)] font-medium block">
            项目模式
          </span>
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-1.5">
            {PROJECT_MODE_OPTIONS.map((opt) => {
              const active = projectMode === opt.value;
              return (
                <button
                  key={opt.value}
                  type="button"
                  onClick={() => setProjectMode(opt.value)}
                  className={`px-2.5 py-2 rounded-xl border text-center transition flex flex-col items-center gap-0.5 ${
                    active
                      ? "bg-[var(--accent-primary)]/15 border-[var(--accent-primary)] text-[var(--text-primary)] font-semibold"
                      : "bg-[var(--bg-canvas)]/60 border-[var(--border-subtle)] text-[var(--text-secondary)] hover:border-[var(--border-strong)]"
                  }`}
                >
                  <span className="text-[11px] leading-tight">{opt.label}</span>
                  <span className="text-[9px] font-mono opacity-65">{opt.badge}</span>
                </button>
              );
            })}
          </div>
          <p className="text-[11px] text-[var(--text-muted)] leading-snug">
            {PROJECT_MODE_OPTIONS.find((o) => o.value === projectMode)?.hint}
          </p>
        </div>

        <div className="space-y-2 text-xs">
          <span className="text-[var(--text-primary)] font-medium block">
            源文件夹（可选）
          </span>

          <div className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)]/45 p-4 flex flex-col gap-3">
            <div className="flex items-center flex-wrap justify-center gap-1.5 text-xs text-[var(--text-secondary)]">
              <span>在</span>
              <CapsuleSelect
                size="xs"
                value={hostId}
                onChange={(nextHost) => {
                  setHostId(nextHost);
                  if (browserOpen) {
                    void loadDirectoryListing(undefined);
                  }
                }}
                options={hostOptions}
              />
              <span>上选择或新建目录</span>
            </div>

            {sourceDir ? (
              <div className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px]">
                <FolderOpen className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                <input
                  value={sourceDir}
                  onChange={(e) => setSourceDir(e.target.value)}
                  className="flex-1 bg-transparent font-mono text-[var(--text-primary)] outline-none min-w-0"
                />
                <button
                  type="button"
                  onClick={() => setSourceDir("")}
                  className="text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            ) : (
              <div className="flex items-center justify-center flex-wrap gap-2">
                <button
                  type="button"
                  disabled={pickingDir}
                  onClick={() => void handleBrowse()}
                  className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] disabled:opacity-55 text-xs font-medium text-[var(--text-primary)] transition"
                >
                  <FolderOpen className="w-3.5 h-3.5" />
                  <span>{pickingDir ? "等待选择..." : "系统选择器"}</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    const next = !browserOpen;
                    setBrowserOpen(next);
                    if (next) {
                      void loadDirectoryListing(sourceDir || undefined);
                    }
                  }}
                  className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs font-medium text-sky-300 transition"
                >
                  <FolderPlus className="w-3.5 h-3.5" />
                  <span>{browserOpen ? "收起目录浏览器" : "内置目录浏览 / 新建文件夹"}</span>
                </button>
              </div>
            )}

            {browserOpen && (
              <div className="rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] p-3 space-y-2.5 text-[11px]">
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() =>
                      browsePath &&
                      void loadDirectoryListing(parentHostPath(browsePath))
                    }
                    className="p-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-secondary)]"
                    title="返回上级目录"
                  >
                    <ArrowUpLeft className="w-3.5 h-3.5" />
                  </button>
                  <input
                    value={browsePath}
                    onChange={(e) => setBrowsePath(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        void loadDirectoryListing(browsePath);
                      }
                    }}
                    placeholder="~/handler-work"
                    className="flex-1 min-w-0 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none"
                  />
                  <button
                    type="button"
                    onClick={() => void loadDirectoryListing(browsePath)}
                    className="p-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    title="刷新"
                  >
                    <RefreshCw
                      className={`w-3.5 h-3.5 ${browseLoading ? "animate-spin" : ""}`}
                    />
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      if (!browsePath) return;
                      setSourceDir(browsePath);
                      if (!name.trim()) {
                        const parts = browsePath
                          .replace(/\\/g, "/")
                          .split("/")
                          .filter(Boolean);
                        if (parts.length > 0) setName(parts[parts.length - 1]);
                      }
                      setBrowserOpen(false);
                    }}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-emerald-500/20 border border-emerald-500/35 text-emerald-200 hover:bg-emerald-500/30"
                  >
                    <Check className="w-3 h-3" />
                    <span>选定</span>
                  </button>
                </div>

                {/* New folder inside Kali / Host */}
                <div className="flex items-center gap-1.5">
                  <input
                    value={newFolderName}
                    onChange={(e) => setNewFolderName(e.target.value)}
                    placeholder="输入新文件夹名（如 web-ctf）"
                    className="flex-1 min-w-0 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
                  />
                  <button
                    type="button"
                    disabled={!newFolderName.trim() || creatingFolder}
                    onClick={() => void handleCreateSubfolder()}
                    className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)] disabled:opacity-45"
                  >
                    <FolderPlus className="w-3 h-3 text-sky-400" />
                    <span>{creatingFolder ? "创建中..." : "新建文件夹"}</span>
                  </button>
                </div>

                <div className="max-h-40 overflow-y-auto space-y-1 pr-0.5">
                  {browseEntries.length === 0 ? (
                    <div className="py-3 text-center text-[var(--text-muted)]">
                      {browseLoading ? "正在读取目录..." : "当前目录下暂无子文件夹"}
                    </div>
                  ) : (
                    browseEntries.map((item) => (
                      <div
                        key={item.path}
                        className="flex items-center justify-between gap-2 px-2.5 py-1 rounded-lg hover:bg-[var(--bg-canvas)] transition"
                      >
                        <button
                          type="button"
                          onClick={() => void loadDirectoryListing(item.path)}
                          className="flex-1 min-w-0 flex items-center gap-2 text-left text-[var(--text-primary)]"
                        >
                          <Folder className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                          <span className="truncate font-mono">{item.name}</span>
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            setSourceDir(item.path);
                            if (!name.trim()) setName(item.name);
                            setBrowserOpen(false);
                          }}
                          className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                        >
                          绑定
                        </button>
                      </div>
                    ))
                  )}
                </div>
              </div>
            )}

            {browseError && (
              <div className="px-3 py-2 rounded-xl bg-rose-500/12 border border-rose-500/35 text-[11px] text-rose-200 break-words">
                {browseError}
              </div>
            )}

            <p className="text-[11px] text-[var(--text-muted)] text-center">
              {sourceDir
                ? "已绑定源目录，将在项目概览与工作区中使用。"
                : "不添加源文件夹时，将按主机位置自动创建隔离项目目录。"}
            </p>
          </div>
        </div>

        <div className="flex items-center justify-end gap-2 pt-1">
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
          >
            取消
          </button>
          <button
            type="submit"
            disabled={!name.trim() || submitting}
            className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium disabled:opacity-40 transition"
          >
            {submitting ? "创建中..." : "创建"}
          </button>
        </div>
      </form>
    </div>
  );
};
