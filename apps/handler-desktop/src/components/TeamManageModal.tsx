import React, { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import {
  Copy,
  Eye,
  EyeOff,
  FolderKanban,
  Lock,
  LogOut,
  Plus,
  RefreshCw,
  Settings,
  Shield,
  Trash2,
  UserPlus,
  Users,
  X,
} from "lucide-react";
import {
  createTeamProject,
  leaveTeamRoom,
  publishProjectToTeam,
  resetTeamInviteCode,
  setTeamProjectHidden,
  updateTeamMeta,
} from "../api/bridge";
import type {
  ProjectMode,
  TeamRoomStatus,
  TeamSharedProject,
  WorkspaceSummaryDto,
} from "../types/handler";
import { CapsuleSelect } from "./CapsuleSelect";

type ManageSection = "general" | "members" | "projects" | "hidden";

interface TeamManageModalProps {
  open: boolean;
  teamStatus: TeamRoomStatus;
  personalWorkspaces: WorkspaceSummaryDto[];
  onClose: () => void;
  onTeamUpdated: (status: TeamRoomStatus) => void;
  onOpenTeamProject: (project: TeamSharedProject) => void;
  onStatusToast: (msg: string) => void;
}

export const TeamManageModal: React.FC<TeamManageModalProps> = ({
  open,
  teamStatus,
  personalWorkspaces,
  onClose,
  onTeamUpdated,
  onOpenTeamProject,
  onStatusToast,
}) => {
  const [section, setSection] = useState<ManageSection>("general");
  const [editName, setEditName] = useState(teamStatus.team_name || "Red Team");
  const [editDesc, setEditDesc] = useState(teamStatus.team_description || "");
  const [newProjName, setNewProjName] = useState("");
  const [newProjMode, setNewProjMode] = useState<ProjectMode>("pentest");
  const [busy, setBusy] = useState(false);

  const sharedProjects = useMemo(
    () => teamStatus.shared_projects ?? [],
    [teamStatus.shared_projects],
  );
  const visibleProjects = useMemo(
    () => sharedProjects.filter((p) => !p.hidden),
    [sharedProjects],
  );
  const hiddenProjects = useMemo(
    () => sharedProjects.filter((p) => p.hidden),
    [sharedProjects],
  );

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;

  const isHost = Boolean(teamStatus.is_host);
  const ownerName = teamStatus.owner_name || teamStatus.host_name || "Operator";
  const onlineCount = teamStatus.members.filter((m) => m.online !== false).length;

  const copyInviteSnippet = () => {
    const snippet = `地址: ${teamStatus.listen_addr || "127.0.0.1:6520"} | 邀请码: ${teamStatus.invite_code || "--"}`;
    void navigator.clipboard?.writeText(snippet);
    onStatusToast("已复制局域网入队地址与邀请码");
  };

  const handleResetInvite = async () => {
    setBusy(true);
    try {
      const next = await resetTeamInviteCode();
      onTeamUpdated(next);
      onStatusToast(`已重置 6 位动态邀请码：${next.invite_code}`);
    } catch (err) {
      onStatusToast(`重置邀请码失败: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleSaveMeta = async () => {
    setBusy(true);
    try {
      const meta = await updateTeamMeta(editName.trim(), null, editDesc.trim());
      onTeamUpdated({
        ...teamStatus,
        team_name: meta.team_name,
        team_description: meta.team_description,
      });
      onStatusToast("团队信息已更新并广播至在线成员");
    } catch (err) {
      onStatusToast(`更新团队信息失败: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleDissolveOrLeave = async () => {
    setBusy(true);
    try {
      const next = await leaveTeamRoom();
      onTeamUpdated(next);
      onStatusToast(isHost ? "已解散局域网团队空间" : "已退出局域网团队空间");
      onClose();
    } catch (err) {
      onStatusToast(`操作失败: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleCreateTeamProject = async () => {
    if (!newProjName.trim()) return;
    setBusy(true);
    try {
      const proj = await createTeamProject(newProjName.trim(), newProjMode);
      onTeamUpdated({
        ...teamStatus,
        shared_projects: [
          ...sharedProjects.filter((p) => p.slug !== proj.slug),
          proj,
        ],
      });
      setNewProjName("");
      onStatusToast(`已创建并同步团队项目「${proj.display_name}」`);
    } catch (err) {
      onStatusToast(`新建团队项目失败: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handlePublishLocal = async (ws: WorkspaceSummaryDto) => {
    setBusy(true);
    try {
      const proj = await publishProjectToTeam(ws.path);
      onTeamUpdated({
        ...teamStatus,
        shared_projects: [
          ...sharedProjects.filter((p) => p.slug !== proj.slug),
          proj,
        ],
      });
      onStatusToast(`已将项目「${proj.display_name}」发布至团队共享资源池`);
    } catch (err) {
      onStatusToast(`发布项目失败: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleToggleHidden = async (slug: string, hidden: boolean) => {
    try {
      await setTeamProjectHidden(slug, hidden);
      onTeamUpdated({
        ...teamStatus,
        shared_projects: sharedProjects.map((p) => (p.slug === slug ? { ...p, hidden } : p)),
      });
      onStatusToast(hidden ? "已移入团队「已隐藏」列表" : "已恢复显示该团队项目");
    } catch (err) {
      onStatusToast(`切换项目可见性失败: ${String(err)}`);
    }
  };

  return createPortal(
    <div
      className="fixed inset-0 z-[260] flex items-center justify-center bg-black/60 backdrop-blur-[2px] p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        className="w-full max-w-3xl h-[600px] max-h-[86vh] rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-strong)] shadow-2xl overflow-hidden flex animate-popover-in"
        onMouseDown={(e) => e.stopPropagation()}
      >
        {/* Left Navigation (Streamlined LAN Red Team — Zero Cloud Billing Items) */}
        <aside className="w-48 shrink-0 border-r border-[var(--border-subtle)] bg-[var(--bg-rail)] p-3 flex flex-col gap-4">
          <div className="px-2 pt-1">
            <div className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-muted)] mb-1.5">
              团队
            </div>
            <div className="space-y-1">
              <button
                type="button"
                onClick={() => setSection("general")}
                className={`w-full flex items-center gap-2 px-2.5 py-1.5 rounded-xl text-xs transition ${
                  section === "general"
                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-semibold border border-[var(--border-subtle)]"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-card-hover)]"
                }`}
              >
                <Settings className="w-3.5 h-3.5" />
                <span>通用</span>
              </button>
              <button
                type="button"
                onClick={() => setSection("members")}
                className={`w-full flex items-center justify-between px-2.5 py-1.5 rounded-xl text-xs transition ${
                  section === "members"
                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-semibold border border-[var(--border-subtle)]"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-card-hover)]"
                }`}
              >
                <span className="inline-flex items-center gap-2">
                  <Users className="w-3.5 h-3.5" />
                  <span>成员</span>
                </span>
                <span className="font-mono text-[10px] text-[var(--text-muted)]">
                  {onlineCount}/{teamStatus.members.length}
                </span>
              </button>
            </div>
          </div>

          <div className="px-2">
            <div className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-muted)] mb-1.5">
              资源
            </div>
            <div className="space-y-1">
              <button
                type="button"
                onClick={() => setSection("projects")}
                className={`w-full flex items-center justify-between px-2.5 py-1.5 rounded-xl text-xs transition ${
                  section === "projects"
                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-semibold border border-[var(--border-subtle)]"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-card-hover)]"
                }`}
              >
                <span className="inline-flex items-center gap-2">
                  <FolderKanban className="w-3.5 h-3.5" />
                  <span>项目列表</span>
                </span>
                <span className="font-mono text-[10px] text-[var(--text-muted)]">
                  {visibleProjects.length}
                </span>
              </button>
              <button
                type="button"
                onClick={() => setSection("hidden")}
                className={`w-full flex items-center justify-between px-2.5 py-1.5 rounded-xl text-xs transition ${
                  section === "hidden"
                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-semibold border border-[var(--border-subtle)]"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-card-hover)]"
                }`}
              >
                <span className="inline-flex items-center gap-2">
                  <EyeOff className="w-3.5 h-3.5" />
                  <span>已隐藏</span>
                </span>
                <span className="font-mono text-[10px] text-[var(--text-muted)]">
                  {hiddenProjects.length}
                </span>
              </button>
            </div>
          </div>
        </aside>

        {/* Right Content Pane */}
        <div className="flex-1 flex flex-col min-w-0">
          {/* Top Bar — Claude editorial header */}
          <div className="h-12 px-6 border-b border-[var(--border-subtle)] bg-[var(--bg-rail)]/40 flex items-center justify-between gap-4 shrink-0">
            <div className="flex items-center gap-2 text-[14px] font-medium text-[var(--text-primary)]">
              <Shield className="w-4 h-4 text-[var(--text-secondary)] stroke-[1.75]" />
              <span>
                {section === "general"
                  ? "团队 · 通用"
                  : section === "members"
                    ? "团队 · 成员"
                    : section === "projects"
                      ? "资源 · 项目列表"
                      : "资源 · 已隐藏"}
              </span>
            </div>
            <div className="flex items-center gap-3 shrink-0">
              {section === "members" && (
                <button
                  type="button"
                  onClick={copyInviteSnippet}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium hover:opacity-90 transition"
                >
                  <UserPlus className="w-3.5 h-3.5" />
                  <span>+ 邀请成员</span>
                </button>
              )}
              <button
                type="button"
                onClick={onClose}
                className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
                aria-label="关闭"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
          </div>

          <div className="flex-1 overflow-y-auto p-6 space-y-5">
            {section === "general" && (
              <>
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-4 text-xs">
                  <div className="space-y-1.5">
                    <label className="text-[11px] text-[var(--text-muted)]">团队名称</label>
                    <input
                      type="text"
                      disabled={!isHost}
                      value={editName}
                      onChange={(e) => setEditName(e.target.value)}
                      className="w-full px-3 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] disabled:opacity-70"
                    />
                  </div>
                  <div className="space-y-1.5">
                    <label className="text-[11px] text-[var(--text-muted)]">所有者</label>
                    <div className="px-3 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-medium text-[var(--text-primary)]">
                      {ownerName}
                    </div>
                  </div>
                  <div className="space-y-1.5 sm:col-span-2">
                    <label className="text-[11px] text-[var(--text-muted)]">团队描述</label>
                    <input
                      type="text"
                      disabled={!isHost}
                      value={editDesc}
                      onChange={(e) => setEditDesc(e.target.value)}
                      className="w-full px-3 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] disabled:opacity-70"
                    />
                  </div>
                </div>

                {isHost && (
                  <div className="flex justify-end">
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleSaveMeta()}
                      className="px-4 py-1.5 rounded-full bg-[var(--bg-popover)] border border-[var(--border-strong)] text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
                    >
                      保存团队信息
                    </button>
                  </div>
                )}

                {/* LAN Address & Dynamic 6-char Invite Code */}
                <div className="p-4 rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] space-y-3 text-xs">
                  <div className="flex items-center justify-between">
                    <span className="text-[var(--text-muted)]">局域网 Teamserver 地址</span>
                    <span className="font-mono font-semibold text-[var(--text-primary)]">
                      {teamStatus.listen_addr || "--"}
                    </span>
                  </div>
                  <div className="flex items-center justify-between">
                    <span className="text-[var(--text-muted)]">在线 / 总成员数</span>
                    <span className="font-mono text-emerald-400">
                      {onlineCount} / {teamStatus.members.length}
                    </span>
                  </div>
                  <div className="flex items-center justify-between">
                    <span className="text-[var(--text-muted)]">创建时间</span>
                    <span className="font-mono text-[var(--text-secondary)]">
                      {teamStatus.created_at ? new Date(teamStatus.created_at).toLocaleString() : "--"}
                    </span>
                  </div>
                  <div className="pt-2 border-t border-[var(--border-subtle)] flex items-center justify-between gap-2">
                    <div>
                      <div className="text-[11px] text-[var(--text-muted)]">6 位动态邀请码</div>
                      <div className="font-mono text-base font-bold tracking-widest text-amber-300">
                        {teamStatus.invite_code || "------"}
                      </div>
                    </div>
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={copyInviteSnippet}
                        className="inline-flex items-center gap-1 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] hover:border-[var(--border-strong)] transition"
                      >
                        <Copy className="w-3 h-3" />
                        <span>一键复制</span>
                      </button>
                      {isHost && (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void handleResetInvite()}
                          className="inline-flex items-center gap-1 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] hover:border-[var(--border-strong)] transition"
                        >
                          <RefreshCw className="w-3 h-3" />
                          <span>重置邀请码</span>
                        </button>
                      )}
                    </div>
                  </div>
                </div>

                {/* Danger Zone: Dissolve (Host) / Leave (Peer) */}
                <div className="pt-3 border-t border-[var(--border-subtle)] flex items-center justify-between">
                  <div className="text-xs text-[var(--text-muted)]">
                    {isHost ? "解散团队将断开所有在线 Peer 连接" : "退出团队后将切回个人工作空间"}
                  </div>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void handleDissolveOrLeave()}
                    className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-rose-500/15 border border-rose-500/40 text-rose-400 text-xs font-medium hover:bg-rose-500/25 transition"
                  >
                    {isHost ? <Trash2 className="w-3.5 h-3.5" /> : <LogOut className="w-3.5 h-3.5" />}
                    <span>{isHost ? "解散团队 (Host)" : "退出团队 (Peer)"}</span>
                  </button>
                </div>
              </>
            )}

            {section === "members" && (
              <div className="space-y-2.5">
                {teamStatus.members.map((m) => {
                  const lockCount = teamStatus.claims.filter((c) => c.member_name === m.name).length;
                  return (
                    <div
                      key={m.member_id}
                      className="p-3.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between gap-3"
                    >
                      <div className="flex items-center gap-3 min-w-0">
                        <div className="relative">
                          {m.avatar_data_url ? (
                            <img
                              src={m.avatar_data_url}
                              alt={m.name}
                              className="w-9 h-9 rounded-full object-cover border border-[var(--border-strong)]"
                            />
                          ) : (
                            <span className="w-9 h-9 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-emerald-300 text-xs font-bold flex items-center justify-center">
                              {(m.name || "O").slice(0, 1).toUpperCase()}
                            </span>
                          )}
                          <span
                            className={`absolute -right-0.5 -bottom-0.5 w-2.5 h-2.5 rounded-full border-2 border-[var(--bg-canvas)] ${
                              m.online !== false ? "bg-emerald-400" : "bg-zinc-500"
                            }`}
                          />
                        </div>
                        <div className="min-w-0">
                          <div className="flex items-center gap-2">
                            <span className="text-xs font-semibold text-[var(--text-primary)] truncate">
                              {m.name}
                            </span>
                            <span
                              className={`px-1.5 py-0.5 rounded-full text-[10px] font-mono uppercase ${
                                m.role === "host"
                                  ? "bg-amber-500/15 text-amber-300 border border-amber-500/35"
                                  : "bg-sky-500/15 text-sky-300 border border-sky-500/35"
                              }`}
                            >
                              {m.role}
                            </span>
                          </div>
                          <div className="text-[10.5px] text-[var(--text-muted)]">
                            在线 · 加入于 {new Date(m.joined_at).toLocaleTimeString()}
                          </div>
                        </div>
                      </div>
                      <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] font-mono text-[var(--text-secondary)]">
                        <Lock className="w-3 h-3 text-amber-400" />
                        <span>{lockCount} 靶点锁</span>
                      </span>
                    </div>
                  );
                })}
              </div>
            )}

            {section === "projects" && (
              <div className="space-y-4">
                {/* Create New Team Project */}
                <div className="p-4 rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] space-y-2.5">
                  <div className="text-xs font-semibold text-[var(--text-primary)]">
                    在团队资源池新建共享项目
                  </div>
                  <div className="flex items-center gap-2">
                    <input
                      type="text"
                      value={newProjName}
                      onChange={(e) => setNewProjName(e.target.value)}
                      placeholder="共享项目名称（如 Corp-RedTeam-Q4）"
                      className="flex-1 px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
                    />
                    <CapsuleSelect
                      size="xs"
                      value={newProjMode}
                      onChange={(v) => setNewProjMode(v as ProjectMode)}
                      options={[
                        { value: "pentest", label: "评估" },
                        { value: "src", label: "SRC" },
                        { value: "ctf", label: "CTF" },
                        { value: "audit", label: "代码审计" },
                      ]}
                      className="min-w-[92px]"
                    />
                    <button
                      type="button"
                      disabled={busy || !newProjName.trim()}
                      onClick={() => void handleCreateTeamProject()}
                      className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium disabled:opacity-50"
                    >
                      <Plus className="w-3.5 h-3.5" />
                      <span>新建</span>
                    </button>
                  </div>
                </div>

                {/* Publish Existing Local Project to Team Pool */}
                {personalWorkspaces.filter((w) => !w.is_standalone).length > 0 && (
                  <div className="space-y-2">
                    <div className="text-[11px] font-medium text-[var(--text-muted)]">
                      将本地项目发布至团队资源池（实时同步全员可见）
                    </div>
                    <div className="flex flex-wrap gap-1.5">
                      {personalWorkspaces
                        .filter(
                          (w) =>
                            !w.is_standalone &&
                            !sharedProjects.some((sp) => sp.slug === w.slug),
                        )
                        .slice(0, 8)
                        .map((w) => (
                          <button
                            key={w.path}
                            type="button"
                            disabled={busy}
                            onClick={() => void handlePublishLocal(w)}
                            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-emerald-500/45 text-[11px] text-[var(--text-secondary)] hover:text-emerald-300 transition"
                          >
                            <Plus className="w-3 h-3" />
                            <span>{w.display_name || w.slug}</span>
                          </button>
                        ))}
                    </div>
                  </div>
                )}

                {/* Active Shared Team Projects */}
                <div className="space-y-2">
                  {visibleProjects.length === 0 ? (
                    <div className="py-8 text-center text-xs text-[var(--text-muted)] border border-dashed border-[var(--border-subtle)] rounded-2xl">
                      暂无团队共享项目，请在上方新建或发布本地项目
                    </div>
                  ) : (
                    visibleProjects.map((p) => (
                      <div
                        key={p.slug}
                        className="p-3.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between gap-3"
                      >
                        <button
                          type="button"
                          onClick={() => {
                            onOpenTeamProject(p);
                            onClose();
                          }}
                          className="text-left min-w-0 flex-1"
                        >
                          <div className="flex items-center gap-2">
                            <span className="text-xs font-semibold text-[var(--text-primary)] truncate hover:underline">
                              {p.display_name}
                            </span>
                            <span className="px-1.5 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-[9.5px] font-mono uppercase text-emerald-300">
                              {p.project_mode}
                            </span>
                          </div>
                          <div className="text-[10.5px] text-[var(--text-muted)] mt-0.5">
                            由 {p.published_by} 发布 · 全员实时协同可见
                          </div>
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleToggleHidden(p.slug, true)}
                          className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                          title="移入已隐藏"
                        >
                          <EyeOff className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    ))
                  )}
                </div>
              </div>
            )}

            {section === "hidden" && (
              <div className="space-y-2">
                {hiddenProjects.length === 0 ? (
                  <div className="py-10 text-center text-xs text-[var(--text-muted)] border border-dashed border-[var(--border-subtle)] rounded-2xl">
                    暂无已隐藏的团队项目
                  </div>
                ) : (
                  hiddenProjects.map((p) => (
                    <div
                      key={p.slug}
                      className="p-3.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between gap-3"
                    >
                      <div className="min-w-0">
                        <div className="text-xs font-semibold text-[var(--text-primary)] truncate">
                          {p.display_name}
                        </div>
                        <div className="text-[10.5px] text-[var(--text-muted)]">
                          模式: {p.project_mode.toUpperCase()} · 发布者: {p.published_by}
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() => void handleToggleHidden(p.slug, false)}
                        className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] hover:border-[var(--border-strong)] transition"
                      >
                        <Eye className="w-3 h-3" />
                        <span>恢复显示</span>
                      </button>
                    </div>
                  ))
                )}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>,
    document.body,
  );
};
