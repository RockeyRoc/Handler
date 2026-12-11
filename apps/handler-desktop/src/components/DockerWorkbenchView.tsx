import React, { useCallback, useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  AlertTriangle,
  Box,
  Download,
  FolderOpen,
  Layers,
  Loader2,
  Play,
  Plus,
  RefreshCw,
  Settings2,
  Square,
  Terminal,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import {
  dockerGetOverview,
  dockerImportArchive,
  dockerKillContainer,
  dockerPullSlotImage,
  dockerRemoveImage,
  dockerSessionStart,
  dockerSessionStop,
  dockerSetWorkRoot,
  dockerUpsertSlot,
  openLocalPath,
  pickLocalDirectory,
  subscribeDockerImportProgress,
} from "../api/bridge";
import type {
  DockerOverviewDto,
  DockerSlotStatusDto,
  DockerUpsertSlotRequest,
} from "../types/handler";
import { InteractivePtyTerminal } from "./InteractivePtyTerminal";

interface DockerWorkbenchViewProps {
  workspaceSlug?: string;
  onStatusToast: (msg: string) => void;
}

interface ActivePtyModal {
  sessionKey: string;
  title: string;
  containerId?: string | null;
  slotOrImage?: string | null;
  workdirRel?: string | null;
  shell?: string | null;
}

export const DockerWorkbenchView: React.FC<DockerWorkbenchViewProps> = ({
  workspaceSlug = ".",
  onStatusToast,
}) => {
  const [overview, setOverview] = useState<DockerOverviewDto | null>(null);
  const [loading, setLoading] = useState(false);
  const [lowerTab, setLowerTab] = useState<"images" | "containers">("images");
  const [busyId, setBusyId] = useState<string | null>(null);

  // Offline archive import state
  const [showImportModal, setShowImportModal] = useState(false);
  const [archivePathInput, setArchivePathInput] = useState("");
  const [importing, setImporting] = useState(false);
  const [importProgress, setImportProgress] = useState<{
    done_bytes: number;
    total_bytes: number;
    percent: number;
  } | null>(null);

  // Add / Edit slot modal
  const [editingSlot, setEditingSlot] = useState<DockerUpsertSlotRequest | null>(null);

  // Interactive Docker PTY Terminal modal
  const [activePty, setActivePty] = useState<ActivePtyModal | null>(null);

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      const res = await dockerGetOverview();
      setOverview(res);
    } catch (err) {
      onStatusToast(`探测 Docker 环境失败: ${String(err)}`);
    } finally {
      setLoading(false);
    }
  }, [onStatusToast]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    void subscribeDockerImportProgress((ev) => {
      setImportProgress(ev);
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      unlisten?.();
    };
  }, []);

  const handleChangeWorkRoot = async () => {
    const chosen = await pickLocalDirectory("host_local", overview?.work_root);
    if (!chosen) return;
    try {
      const updated = await dockerSetWorkRoot(chosen);
      onStatusToast(`已更新 CTF_WORK_ROOT: ${updated}`);
      await refresh();
    } catch (err) {
      onStatusToast(`更新工作目录失败: ${String(err)}`);
    }
  };

  const handlePullImage = async (imageRef: string) => {
    setBusyId(`pull:${imageRef}`);
    try {
      await dockerPullSlotImage(imageRef);
      onStatusToast(`已拉取镜像: ${imageRef}`);
      await refresh();
    } catch (err) {
      onStatusToast(`拉取镜像失败: ${String(err)}`);
    } finally {
      setBusyId(null);
    }
  };

  const handleStartSession = async (slot: DockerSlotStatusDto) => {
    setBusyId(`start:${slot.slot.slot_id}`);
    try {
      const sess = await dockerSessionStart(
        slot.slot.slot_id,
        workspaceSlug || ".",
        slot.slot.default_network || "none",
      );
      onStatusToast(`已启动会话容器 ${sess.session_id} (${slot.slot.display_name})`);
      await refresh();
    } catch (err) {
      onStatusToast(`启动会话容器失败: ${String(err)}`);
    } finally {
      setBusyId(null);
    }
  };

  const handleStopSession = async (sessionId: string) => {
    setBusyId(`stop:${sessionId}`);
    try {
      await dockerSessionStop(sessionId);
      onStatusToast(`已销毁会话容器 ${sessionId}`);
      await refresh();
    } catch (err) {
      onStatusToast(`销毁会话失败: ${String(err)}`);
    } finally {
      setBusyId(null);
    }
  };

  const handleImportArchive = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!archivePathInput.trim()) return;
    setImporting(true);
    setImportProgress({ done_bytes: 0, total_bytes: 0, percent: 0 });
    try {
      const res = await dockerImportArchive(archivePathInput.trim());
      setShowImportModal(false);
      setArchivePathInput("");
      onStatusToast(
        `离线镜像导入完成 (${res.format}): ${
          res.loaded_images.join(", ") || "已载入本地仓库"
        }`,
      );
      await refresh();
    } catch (err) {
      onStatusToast(`离线镜像导入失败: ${String(err)}`);
    } finally {
      setImporting(false);
      setImportProgress(null);
    }
  };

  const handleSaveSlot = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editingSlot || !editingSlot.slot_id.trim() || !editingSlot.image_ref.trim()) {
      return;
    }
    try {
      await dockerUpsertSlot(editingSlot);
      setEditingSlot(null);
      onStatusToast(`已保存容器槽位: ${editingSlot.slot_id}`);
      await refresh();
    } catch (err) {
      onStatusToast(`保存槽位失败: ${String(err)}`);
    }
  };

  const handleKillContainer = async (cid: string) => {
    setBusyId(`kill:${cid}`);
    try {
      await dockerKillContainer(cid);
      onStatusToast(`已强制清理容器 ${cid}`);
      await refresh();
    } catch (err) {
      onStatusToast(`清理容器失败: ${String(err)}`);
    } finally {
      setBusyId(null);
    }
  };

  const handleRemoveImage = async (img: string) => {
    setBusyId(`rmi:${img}`);
    try {
      await dockerRemoveImage(img);
      onStatusToast(`已删除镜像 ${img}`);
      await refresh();
    } catch (err) {
      onStatusToast(`删除镜像失败: ${String(err)}`);
    } finally {
      setBusyId(null);
    }
  };

  return (
    <div className="space-y-5 text-xs">
      {/* Top Status & Action Bar (All Capsule Pills) */}
      <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] p-4 flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-3 min-w-0">
          <div className="inline-flex items-center gap-2 px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)]">
            <span
              className={`w-2 h-2 rounded-full ${
                overview?.available ? "bg-emerald-400" : "bg-amber-400"
              }`}
            />
            <span className="font-medium text-[var(--text-primary)]">
              Docker Engine {overview?.available ? `v${overview.version || "ready"}` : "未连接"}
            </span>
          </div>

          <div
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11px] text-[var(--text-secondary)] max-w-[360px]"
            title={overview?.work_root || ""}
          >
            <FolderOpen className="w-3.5 h-3.5 text-amber-400 shrink-0" />
            <span className="truncate">
              CTF_WORK_ROOT: {overview?.work_root || "~/.handler/ctf_work"}
            </span>
          </div>

          <button
            type="button"
            onClick={() => void handleChangeWorkRoot()}
            className="px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
          >
            修改目录
          </button>

          {overview?.work_root && (
            <button
              type="button"
              onClick={() =>
                void openLocalPath(overview.work_root).catch((e) =>
                  onStatusToast(`打开目录失败: ${String(e)}`),
                )
              }
              className="px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
            >
              打开目录
            </button>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onClick={() => void refresh()}
            disabled={loading}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)] transition"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
            <span>刷新状态</span>
          </button>

          <button
            type="button"
            onClick={() => setShowImportModal(true)}
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)] transition"
          >
            <Upload className="w-3.5 h-3.5 text-sky-400" />
            <span>导入离线镜像 (.tar / .tar.zst)</span>
          </button>

          <button
            type="button"
            onClick={() =>
              setEditingSlot({
                slot_id: "",
                display_name: "",
                category: "ctf",
                image_ref: "",
                description: "",
                default_shell: "bash",
                default_network: "none",
                enabled: true,
              })
            }
            className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[11px] font-medium hover:opacity-90 transition"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>添加工具槽位</span>
          </button>
        </div>
      </div>

      {/* Graceful Degraded State when Docker is Offline/Uninstalled */}
      {overview && !overview.available && (
        <div className="rounded-2xl bg-amber-500/10 border border-amber-500/30 p-4 flex items-start gap-3">
          <AlertTriangle className="w-4 h-4 text-amber-300 shrink-0 mt-0.5" />
          <div className="space-y-1 text-xs">
            <div className="font-semibold text-amber-200">
              当前未检测到运行中的 Docker 守护进程（不影响主机 / WSL2 本地终端与单兵能力）
            </div>
            <div className="text-[11px] text-amber-200/80">
              {overview.error || "请启动 Docker Desktop / WSL Docker Engine 后点击「刷新状态」，即可使用断网隔离容器工作台、流式 .tar.zst 离线导入和容器内 PTY 终端。"}
            </div>
          </div>
        </div>
      )}

      {/* Universal Toolchain Slots (3x2 Grid) */}
      <div className="space-y-2.5">
        <div className="flex items-center justify-between">
          <h2 className="text-xs font-semibold text-[var(--text-primary)] flex items-center gap-2">
            <Box className="w-4 h-4 text-sky-400" />
            <span>通用安全工具链槽位（挂载 /work · 默认 --network none）</span>
          </h2>
          <span className="text-[11px] text-[var(--text-muted)]">
            上传到对话的题目附件会自动镜像至 CTF_WORK_ROOT/{workspaceSlug || "default"}
          </span>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-3">
          {(overview?.slots ?? []).map((item) => {
            const { slot, image_present, active_session } = item;
            const pulling = busyId === `pull:${slot.image_ref}`;
            const starting = busyId === `start:${slot.slot_id}`;
            const stopping = active_session && busyId === `stop:${active_session.session_id}`;
            return (
              <div
                key={slot.slot_id}
                className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] p-4 flex flex-col justify-between gap-3 transition"
              >
                <div className="space-y-2">
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
                          {slot.display_name}
                        </span>
                        <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] font-mono text-[10px] text-[var(--text-muted)]">
                          {slot.slot_id}
                        </span>
                      </div>
                      <div className="text-[11px] font-mono text-[var(--text-muted)] truncate mt-0.5">
                        {slot.image_ref}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() =>
                        setEditingSlot({
                          slot_id: slot.slot_id,
                          display_name: slot.display_name,
                          category: slot.category,
                          image_ref: slot.image_ref,
                          description: slot.description,
                          default_shell: slot.default_shell,
                          default_network: slot.default_network,
                          enabled: slot.enabled,
                        })
                      }
                      className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-canvas)] transition"
                      title="配置镜像槽位"
                    >
                      <Settings2 className="w-3.5 h-3.5" />
                    </button>
                  </div>

                  <p className="text-[11px] text-[var(--text-secondary)] line-clamp-2 leading-relaxed">
                    {slot.description}
                  </p>

                  <div className="flex flex-wrap items-center gap-1.5">
                    <span
                      className={`px-2 py-0.5 rounded-full text-[10px] font-mono border ${
                        image_present
                          ? "bg-emerald-500/12 border-emerald-500/35 text-emerald-300"
                          : "bg-white/5 border-[var(--border-subtle)] text-[var(--text-muted)]"
                      }`}
                    >
                      {image_present ? "镜像就绪" : "未拉取"}
                    </span>
                    <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] font-mono text-[var(--text-muted)]">
                      net: {slot.default_network}
                    </span>
                    {active_session && (
                      <span className="px-2 py-0.5 rounded-full bg-sky-500/15 border border-sky-500/35 text-[10px] font-mono text-sky-300">
                        会话运行中
                      </span>
                    )}
                  </div>
                </div>

                {/* Action Capsules */}
                <div className="flex flex-wrap items-center gap-1.5 pt-1">
                  {!image_present && overview?.available && (
                    <button
                      type="button"
                      disabled={Boolean(busyId)}
                      onClick={() => void handlePullImage(slot.image_ref)}
                      className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-popover)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)] transition"
                    >
                      {pulling ? (
                        <Loader2 className="w-3 h-3 animate-spin" />
                      ) : (
                        <Download className="w-3 h-3" />
                      )}
                      <span>{pulling ? "拉取中..." : "拉取镜像"}</span>
                    </button>
                  )}

                  <button
                    type="button"
                    disabled={!overview?.available}
                    onClick={() =>
                      setActivePty({
                        sessionKey: `docker:eph:${slot.slot_id}:${Date.now()}`,
                        title: `临时终端 · ${slot.display_name}`,
                        slotOrImage: slot.slot_id,
                        workdirRel: workspaceSlug || ".",
                        shell: slot.default_shell,
                      })
                    }
                    className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-popover)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)] disabled:opacity-40 transition"
                  >
                    <Terminal className="w-3 h-3 text-emerald-400" />
                    <span>临时终端</span>
                  </button>

                  {active_session ? (
                    <>
                      <button
                        type="button"
                        onClick={() =>
                          setActivePty({
                            sessionKey: `docker:sess:${active_session.session_id}`,
                            title: `会话容器 · ${slot.display_name} (${active_session.session_id})`,
                            containerId: active_session.container_id,
                            shell: slot.default_shell,
                          })
                        }
                        className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-sky-500/20 hover:bg-sky-500/30 border border-sky-500/40 text-[11px] text-sky-200 transition"
                      >
                        <Terminal className="w-3 h-3" />
                        <span>进入会话</span>
                      </button>
                      <button
                        type="button"
                        disabled={Boolean(stopping)}
                        onClick={() => void handleStopSession(active_session.session_id)}
                        className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/30 text-[11px] text-rose-300 transition"
                      >
                        <Square className="w-3 h-3" />
                        <span>销毁</span>
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      disabled={!overview?.available || starting}
                      onClick={() => void handleStartSession(item)}
                      className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--bg-popover)] hover:bg-[var(--accent-primary)] hover:text-[var(--accent-fg)] border border-[var(--border-strong)] text-[11px] text-[var(--text-primary)] disabled:opacity-40 transition"
                    >
                      {starting ? (
                        <Loader2 className="w-3 h-3 animate-spin" />
                      ) : (
                        <Play className="w-3 h-3" />
                      )}
                      <span>启动会话</span>
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      </div>

      {/* Lower Tabs: Challenge Images & Managed Active Containers */}
      <div className="space-y-3">
        <div className="inline-flex items-center gap-1 p-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]">
          <button
            type="button"
            onClick={() => setLowerTab("images")}
            className={`inline-flex items-center gap-1.5 px-3.5 py-1 rounded-full text-xs font-medium transition ${
              lowerTab === "images"
                ? "bg-[var(--bg-popover)] text-[var(--text-primary)] border border-[var(--border-strong)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            }`}
          >
            <Layers className="w-3.5 h-3.5" />
            <span>题目专用镜像 ({overview?.challenge_images.length ?? 0})</span>
          </button>
          <button
            type="button"
            onClick={() => setLowerTab("containers")}
            className={`inline-flex items-center gap-1.5 px-3.5 py-1 rounded-full text-xs font-medium transition ${
              lowerTab === "containers"
                ? "bg-[var(--bg-popover)] text-[var(--text-primary)] border border-[var(--border-strong)]"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            }`}
          >
            <Box className="w-3.5 h-3.5" />
            <span>活跃托管容器 ({overview?.managed_containers.length ?? 0})</span>
          </button>
        </div>

        {lowerTab === "images" ? (
          <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] divide-y divide-[var(--border-subtle)] overflow-hidden">
            {(overview?.challenge_images ?? []).length === 0 ? (
              <div className="p-6 text-center text-[var(--text-muted)]">
                暂无额外本地题目镜像。可通过右上角「导入离线镜像」流式载入 .tar / .tar.zst 题目包。
              </div>
            ) : (
              (overview?.challenge_images ?? []).map((img) => (
                <div
                  key={`${img.id}-${img.full_ref}`}
                  className="px-4 py-3 flex flex-wrap items-center justify-between gap-2"
                >
                  <div className="min-w-0">
                    <div className="font-mono text-xs text-[var(--text-primary)] truncate">
                      {img.full_ref}
                    </div>
                    <div className="text-[10px] font-mono text-[var(--text-muted)]">
                      ID: {img.id} · Size: {img.size} · {img.created_since}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() =>
                        setActivePty({
                          sessionKey: `docker:img:${img.id}:${Date.now()}`,
                          title: `题目镜像 · ${img.full_ref}`,
                          slotOrImage: img.full_ref,
                          workdirRel: workspaceSlug || ".",
                          shell: "sh",
                        })
                      }
                      className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-popover)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)] transition"
                    >
                      <Terminal className="w-3 h-3 text-emerald-400" />
                      <span>进入终端</span>
                    </button>
                    <button
                      type="button"
                      disabled={busyId === `rmi:${img.full_ref}`}
                      onClick={() => void handleRemoveImage(img.full_ref)}
                      className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-rose-500/12 hover:bg-rose-500/25 text-[11px] text-rose-300 transition"
                    >
                      <Trash2 className="w-3 h-3" />
                      <span>移除</span>
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>
        ) : (
          <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] divide-y divide-[var(--border-subtle)] overflow-hidden">
            {(overview?.managed_containers ?? []).length === 0 ? (
              <div className="p-6 text-center text-[var(--text-muted)]">
                当前无 Handler 托管的活跃容器 (`handler.managed=true`)。
              </div>
            ) : (
              (overview?.managed_containers ?? []).map((c) => (
                <div
                  key={c.id}
                  className="px-4 py-3 flex flex-wrap items-center justify-between gap-2"
                >
                  <div className="min-w-0">
                    <div className="font-mono text-xs text-[var(--text-primary)] truncate">
                      {c.name} <span className="text-[var(--text-muted)]">({c.image})</span>
                    </div>
                    <div className="text-[10px] font-mono text-[var(--text-muted)]">
                      ID: {c.id} · {c.status} {c.session_id ? `· Session ${c.session_id}` : ""}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() =>
                        setActivePty({
                          sessionKey: `docker:cid:${c.id}`,
                          title: `容器终端 · ${c.name}`,
                          containerId: c.id,
                          shell: "sh",
                        })
                      }
                      className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-popover)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)] transition"
                    >
                      <Terminal className="w-3 h-3 text-sky-400" />
                      <span>接入终端</span>
                    </button>
                    <button
                      type="button"
                      disabled={busyId === `kill:${c.id}`}
                      onClick={() => void handleKillContainer(c.id)}
                      className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-rose-500/15 hover:bg-rose-500/25 text-[11px] text-rose-300 transition"
                    >
                      <Trash2 className="w-3 h-3" />
                      <span>强杀清理</span>
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>
        )}
      </div>

      {/* Offline Archive Streaming Import Modal */}
      <AnimatePresence>
        {showImportModal && (
          <div className="fixed inset-0 z-50 bg-black/65 flex items-center justify-center p-4">
            <motion.form
              initial={{ opacity: 0, scale: 0.93, y: 10 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.95 }}
              transition={{ type: "spring", stiffness: 380, damping: 25 }}
              onSubmit={(e) => void handleImportArchive(e)}
              className="w-full max-w-lg rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-5 space-y-4"
            >
              <div className="flex items-center justify-between">
                <h3 className="text-sm font-semibold text-[var(--text-primary)]">
                  流式导入离线镜像包 (.tar / .tar.zst)
                </h3>
                <button
                  type="button"
                  onClick={() => setShowImportModal(false)}
                  className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>
              <p className="text-[11px] text-[var(--text-secondary)]">
                支持零临时大文件解压，Rust 内置 `zstd` 流式直通管道喂入 `docker load`。
              </p>
              <input
                value={archivePathInput}
                onChange={(e) => setArchivePathInput(e.target.value)}
                placeholder="输入本地绝对路径，例如 C:\path\to\pwndocker.tar.zst"
                className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
              />
              {importing && importProgress && (
                <div className="space-y-1.5">
                  <div className="flex justify-between text-[11px] font-mono text-[var(--text-secondary)]">
                    <span>流式载入中...</span>
                    <span>{importProgress.percent}%</span>
                  </div>
                  <div className="h-1.5 rounded-full bg-[var(--bg-canvas)] overflow-hidden">
                    <div
                      className="h-full rounded-full bg-sky-400 transition-all"
                      style={{ width: `${importProgress.percent}%` }}
                    />
                  </div>
                </div>
              )}
              <div className="flex justify-end gap-2">
                <button
                  type="button"
                  onClick={() => setShowImportModal(false)}
                  className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] text-xs text-[var(--text-secondary)]"
                >
                  取消
                </button>
                <button
                  type="submit"
                  disabled={importing || !archivePathInput.trim()}
                  className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium disabled:opacity-50"
                >
                  {importing ? "导入中..." : "开始导入"}
                </button>
              </div>
            </motion.form>
          </div>
        )}
      </AnimatePresence>

      {/* Upsert Slot Modal */}
      <AnimatePresence>
        {editingSlot && (
          <div className="fixed inset-0 z-50 bg-black/65 flex items-center justify-center p-4">
            <motion.form
              initial={{ opacity: 0, scale: 0.93, y: 10 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.95 }}
              transition={{ type: "spring", stiffness: 380, damping: 25 }}
              onSubmit={(e) => void handleSaveSlot(e)}
              className="w-full max-w-lg rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-5 space-y-3"
            >
              <div className="flex items-center justify-between">
                <h3 className="text-sm font-semibold text-[var(--text-primary)]">
                  配置工具槽位
                </h3>
                <button
                  type="button"
                  onClick={() => setEditingSlot(null)}
                  className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>
              <div className="grid grid-cols-2 gap-2.5">
                <input
                  value={editingSlot.slot_id}
                  onChange={(e) =>
                    setEditingSlot({ ...editingSlot, slot_id: e.target.value })
                  }
                  placeholder="槽位 ID (如 pwn / custom)"
                  className="px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-primary)] outline-none"
                />
                <input
                  value={editingSlot.display_name}
                  onChange={(e) =>
                    setEditingSlot({ ...editingSlot, display_name: e.target.value })
                  }
                  placeholder="显示名称"
                  className="px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
                />
              </div>
              <input
                value={editingSlot.image_ref}
                onChange={(e) =>
                  setEditingSlot({ ...editingSlot, image_ref: e.target.value })
                }
                placeholder="Docker 镜像地址 (如 skysider/pwndocker:latest)"
                className="w-full px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-primary)] outline-none"
              />
              <input
                value={editingSlot.description || ""}
                onChange={(e) =>
                  setEditingSlot({ ...editingSlot, description: e.target.value })
                }
                placeholder="工具清单描述"
                className="w-full px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
              />
              <div className="grid grid-cols-2 gap-2.5">
                <input
                  value={editingSlot.default_shell || "bash"}
                  onChange={(e) =>
                    setEditingSlot({ ...editingSlot, default_shell: e.target.value })
                  }
                  placeholder="默认 Shell (bash/sh)"
                  className="px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-primary)] outline-none"
                />
                <input
                  value={editingSlot.default_network || "none"}
                  onChange={(e) =>
                    setEditingSlot({ ...editingSlot, default_network: e.target.value })
                  }
                  placeholder="默认网络 (none/bridge)"
                  className="px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-primary)] outline-none"
                />
              </div>
              <div className="flex justify-end gap-2 pt-1">
                <button
                  type="button"
                  onClick={() => setEditingSlot(null)}
                  className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] text-xs text-[var(--text-secondary)]"
                >
                  取消
                </button>
                <button
                  type="submit"
                  className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium"
                >
                  保存槽位
                </button>
              </div>
            </motion.form>
          </div>
        )}
      </AnimatePresence>

      {/* Embedded Interactive Docker PTY Terminal Modal */}
      <AnimatePresence>
        {activePty && (
          <div className="fixed inset-0 z-50 bg-black/70 flex items-center justify-center p-4">
            <motion.div
              initial={{ opacity: 0, scale: 0.94, y: 12 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.96 }}
              transition={{ type: "spring", stiffness: 360, damping: 24 }}
              className="w-full max-w-4xl h-[75vh] rounded-2xl bg-[#111113] border border-[var(--border-strong)] shadow-2xl flex flex-col overflow-hidden"
            >
              <div className="px-4 py-2.5 border-b border-white/10 flex items-center justify-between">
                <span className="inline-flex items-center gap-2 text-xs font-semibold text-zinc-100">
                  <Terminal className="w-4 h-4 text-emerald-400" />
                  <span>{activePty.title}</span>
                </span>
                <button
                  type="button"
                  onClick={() => setActivePty(null)}
                  className="p-1 rounded-full text-zinc-400 hover:text-zinc-100 hover:bg-white/10 transition"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>
              <div className="flex-1 min-h-0">
                <InteractivePtyTerminal
                  sessionKey={activePty.sessionKey}
                  mode="docker"
                  dockerContainerId={activePty.containerId}
                  dockerSlotOrImage={activePty.slotOrImage}
                  dockerWorkdirRel={activePty.workdirRel}
                  dockerShell={activePty.shell}
                  title={activePty.title}
                  onStatusToast={onStatusToast}
                />
              </div>
            </motion.div>
          </div>
        )}
      </AnimatePresence>
    </div>
  );
};
