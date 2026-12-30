import React, { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import {
  Crosshair,
  Flame,
  KeyRound,
  Network,
  Radio,
  Shield,
  Terminal,
  Users,
  X,
} from "lucide-react";
import { createLanTeam, detectLanEndpoint, joinLanTeam } from "../api/bridge";
import type { LanEndpointDto, TeamRoomStatus, UserProfileDto } from "../types/handler";

interface TeamCreateJoinModalProps {
  open: boolean;
  initialMode?: "create" | "join";
  profile: UserProfileDto;
  activeWorkspacePath: string;
  onClose: () => void;
  onTeamConnected: (status: TeamRoomStatus) => void;
  onStatusToast: (msg: string) => void;
}

const TEAM_ICONS = [
  { id: "shield", label: "红队盾牌", Icon: Shield },
  { id: "crosshair", label: "精确靶点", Icon: Crosshair },
  { id: "flame", label: "突击尖兵", Icon: Flame },
  { id: "terminal", label: "协作终端", Icon: Terminal },
];

export const TeamCreateJoinModal: React.FC<TeamCreateJoinModalProps> = ({
  open,
  initialMode = "create",
  profile,
  activeWorkspacePath,
  onClose,
  onTeamConnected,
  onStatusToast,
}) => {
  const [mode, setMode] = useState<"create" | "join">(initialMode);
  const [teamName, setTeamName] = useState("Red Team Ops");
  const [teamIcon, setTeamIcon] = useState("shield");
  const [teamDesc, setTeamDesc] = useState("局域网协同红队作战室");
  const [lanInfo, setLanInfo] = useState<LanEndpointDto | null>(null);

  const [hostAddr, setHostAddr] = useState("192.168.1.50:6520");
  const [inviteCode, setInviteCode] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) {
      setMode(initialMode);
      void detectLanEndpoint()
        .then((info) => {
          setLanInfo(info);
          if (info.suggested_connect_addr) {
            setHostAddr((prev) => (prev === "192.168.1.50:6520" ? info.suggested_connect_addr : prev));
          }
        })
        .catch(() => {});
    }
  }, [open, initialMode]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;

  const handleCreate = async () => {
    if (!teamName.trim()) {
      onStatusToast("请输入团队名称");
      return;
    }
    setBusy(true);
    try {
      const st = await createLanTeam({
        team_name: teamName.trim(),
        team_icon: teamIcon,
        team_description: teamDesc.trim(),
        workspace_path: activeWorkspacePath || null,
      });
      onTeamConnected(st);
      onStatusToast(
        `已创建并开启 Host 团队「${st.team_name || teamName}」，邀请码：${st.invite_code || ""}`,
      );
      onClose();
    } catch (err) {
      onStatusToast(`创建团队失败: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleJoin = async () => {
    if (!hostAddr.trim() || !inviteCode.trim()) {
      onStatusToast("请填写队长局域网 IP:Port 与 6 位邀请码");
      return;
    }
    setBusy(true);
    try {
      const st = await joinLanTeam({
        host_addr: hostAddr.trim(),
        invite_code: inviteCode.trim().toUpperCase(),
        workspace_path: activeWorkspacePath || null,
      });
      onTeamConnected(st);
      onStatusToast(`已加入局域网团队「${st.team_name || st.project_slug || "Team"}」`);
      onClose();
    } catch (err) {
      onStatusToast(`加入团队失败: ${String(err)}`);
    } finally {
      setBusy(false);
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
        className="w-full max-w-lg rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-strong)] shadow-2xl overflow-hidden animate-popover-in"
        onMouseDown={(e) => e.stopPropagation()}
      >
        {/* Header + Top Capsule Mode Switcher (Claude Desktop warm-charcoal editorial style) */}
        <div className="h-12 px-5 border-b border-[var(--border-subtle)] bg-[var(--bg-rail)]/60 flex items-center justify-between gap-3">
          <div className="flex items-center gap-2 text-[14px] font-medium text-[var(--text-primary)]">
            <Users className="w-4 h-4 text-[var(--text-secondary)] stroke-[1.75]" />
            <span>局域网红队协同空间</span>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-6 space-y-5">
          {/* Dual Mode Capsule Toggle */}
          <div className="p-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] grid grid-cols-2 gap-1">
            <button
              type="button"
              onClick={() => setMode("create")}
              className={`py-2 rounded-full text-xs font-semibold transition flex items-center justify-center gap-1.5 ${
                mode === "create"
                  ? "bg-[var(--accent-primary)] text-[var(--accent-fg)] shadow-sm"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
            >
              <Radio className="w-3.5 h-3.5" />
              <span>创建团队 (Host)</span>
            </button>
            <button
              type="button"
              onClick={() => setMode("join")}
              className={`py-2 rounded-full text-xs font-semibold transition flex items-center justify-center gap-1.5 ${
                mode === "join"
                  ? "bg-[var(--accent-primary)] text-[var(--accent-fg)] shadow-sm"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
            >
              <Network className="w-3.5 h-3.5" />
              <span>加入团队 (Peer)</span>
            </button>
          </div>

          {mode === "create" ? (
            <div className="space-y-4">
              <div className="space-y-1.5">
                <label className="text-xs font-medium text-[var(--text-secondary)]">团队名称</label>
                <input
                  type="text"
                  value={teamName}
                  onChange={(e) => setTeamName(e.target.value)}
                  placeholder="例如 Alpha Red Team"
                  className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-sm text-[var(--text-primary)] focus:outline-none focus:border-[var(--border-strong)]"
                />
              </div>

              <div className="space-y-1.5">
                <label className="text-xs font-medium text-[var(--text-secondary)]">团队图标</label>
                <div className="grid grid-cols-4 gap-2">
                  {TEAM_ICONS.map(({ id, label, Icon }) => {
                    const active = teamIcon === id;
                    return (
                      <button
                        key={id}
                        type="button"
                        onClick={() => setTeamIcon(id)}
                        className={`px-2.5 py-2 rounded-xl border text-[11px] flex flex-col items-center gap-1 transition ${
                          active
                            ? "bg-emerald-500/15 border-emerald-500/45 text-emerald-300"
                            : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:border-[var(--border-strong)]"
                        }`}
                      >
                        <Icon className="w-4 h-4" />
                        <span>{label}</span>
                      </button>
                    );
                  })}
                </div>
              </div>

              <div className="space-y-1.5">
                <label className="text-xs font-medium text-[var(--text-secondary)]">团队描述</label>
                <input
                  type="text"
                  value={teamDesc}
                  onChange={(e) => setTeamDesc(e.target.value)}
                  placeholder="红队任务目标或作战说明"
                  className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] focus:outline-none focus:border-[var(--border-strong)]"
                />
              </div>

              {/* Auto-detected LAN Teamserver Preview */}
              <div className="p-3.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between text-xs">
                <div className="space-y-0.5">
                  <div className="text-[11px] text-[var(--text-muted)]">自动侦测局域网 Teamserver 地址</div>
                  <div className="font-mono font-semibold text-[var(--text-primary)]">
                    {lanInfo?.suggested_connect_addr ?? "0.0.0.0:6520"}
                  </div>
                </div>
                <span className="px-2.5 py-1 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-[10.5px] font-mono text-emerald-300">
                  自动生成 6 位邀请码
                </span>
              </div>

              <button
                type="button"
                disabled={busy}
                onClick={() => void handleCreate()}
                className="w-full py-2.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-semibold hover:opacity-90 disabled:opacity-50 transition"
              >
                {busy ? "正在启动 Host Teamserver..." : "创建并开启 Host 房间"}
              </button>
            </div>
          ) : (
            <div className="space-y-4">
              {/* Auto-carried Operator Identity Preview */}
              <div className="p-3 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center gap-3">
                {profile.avatar_data_url ? (
                  <img
                    src={profile.avatar_data_url}
                    alt={profile.nickname}
                    className="w-9 h-9 rounded-full object-cover border border-[var(--border-strong)]"
                  />
                ) : (
                  <span className="w-9 h-9 rounded-full bg-sky-500/15 border border-sky-500/35 text-sky-300 text-sm font-bold flex items-center justify-center">
                    {(profile.nickname || "O").slice(0, 1).toUpperCase()}
                  </span>
                )}
                <div className="min-w-0">
                  <div className="text-[11px] text-[var(--text-muted)]">红队 Operator 身份（来自个人资料）</div>
                  <div className="text-xs font-semibold text-[var(--text-primary)] truncate">
                    {profile.nickname}
                  </div>
                </div>
              </div>

              <div className="space-y-1.5">
                <label className="text-xs font-medium text-[var(--text-secondary)]">
                  队长局域网地址 (`IP:Port`)
                </label>
                <input
                  type="text"
                  value={hostAddr}
                  onChange={(e) => setHostAddr(e.target.value)}
                  placeholder="192.168.1.50:6520"
                  className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-sm font-mono text-[var(--text-primary)] focus:outline-none focus:border-[var(--border-strong)]"
                />
              </div>

              <div className="space-y-1.5">
                <label className="text-xs font-medium text-[var(--text-secondary)] flex items-center gap-1.5">
                  <KeyRound className="w-3.5 h-3.5 text-amber-400" />
                  <span>6 位动态邀请码</span>
                </label>
                <input
                  type="text"
                  value={inviteCode}
                  onChange={(e) => setInviteCode(e.target.value.toUpperCase())}
                  maxLength={8}
                  placeholder="例如 A9F3C2"
                  className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-sm font-mono tracking-widest uppercase text-[var(--text-primary)] focus:outline-none focus:border-[var(--border-strong)]"
                />
              </div>

              <button
                type="button"
                disabled={busy}
                onClick={() => void handleJoin()}
                className="w-full py-2.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-semibold hover:opacity-90 disabled:opacity-50 transition"
              >
                {busy ? "正在连接并同步团队空间..." : "连接并同步团队空间"}
              </button>
            </div>
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
};
