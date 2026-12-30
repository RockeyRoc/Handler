import React, { useState } from "react";
import { Copy, Lock, LogIn, LogOut, Radio, Users, X } from "lucide-react";
import {
  hostTeamRoom,
  joinTeamRoom,
  leaveTeamRoom,
} from "../api/bridge";
import type { RoomHostInfo, TeamRoomStatus } from "../types/handler";

interface TeamRoomModalProps {
  open: boolean;
  onClose: () => void;
  workspacePath: string;
  gatewayListen: string;
  teamStatus: TeamRoomStatus;
  operatorName: string;
  onChangeOperatorName: (name: string) => void;
  onTeamStatusChanged: (status: TeamRoomStatus) => void;
  onStatusToast: (msg: string) => void;
}

export const TeamRoomModal: React.FC<TeamRoomModalProps> = ({
  open,
  onClose,
  workspacePath,
  gatewayListen,
  teamStatus,
  operatorName,
  onChangeOperatorName,
  onTeamStatusChanged,
  onStatusToast,
}) => {
  const [hostInput, setHostInput] = useState("192.168.1.50:6520");
  const [inviteInput, setInviteInput] = useState("");
  const [hostInfo, setHostInfo] = useState<RoomHostInfo | null>(null);
  const [busy, setBusy] = useState(false);

  if (!open) return null;

  const handleHost = async () => {
    setBusy(true);
    try {
      const info = await hostTeamRoom(workspacePath, operatorName || "Operator");
      setHostInfo(info);
      onTeamStatusChanged({
        active: true,
        room_id: info.room_id,
        project_slug: info.project_slug,
        listen_addr: info.listen_addr,
        invite_code: info.invite_code,
        host_name: info.host_name,
        current_seq: 1,
        members: [
          {
            member_id: "host",
            name: info.host_name,
            role: "host",
            joined_at: new Date().toISOString(),
          },
        ],
        claims: [],
      });
      onStatusToast(`已开启团队协作主机房间，邀请码: ${info.invite_code}`);
    } catch (e) {
      onStatusToast(`开启团队房间失败: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleJoin = async () => {
    if (!inviteInput.trim()) return;
    setBusy(true);
    try {
      const st = await joinTeamRoom(
        hostInput.trim(),
        inviteInput.trim().toUpperCase(),
        operatorName || "Operator",
        workspacePath,
      );
      onTeamStatusChanged(st);
      onStatusToast(`已加入局域网团队房间 (${st.project_slug ?? hostInput})`);
    } catch (e) {
      onStatusToast(`加入团队房间失败: ${String(e)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleLeave = async () => {
    setBusy(true);
    try {
      const st = await leaveTeamRoom();
      setHostInfo(null);
      onTeamStatusChanged(st);
      onStatusToast("已退出局域网团队房间，切回个人独立空间");
    } finally {
      setBusy(false);
    }
  };

  const inviteCode = hostInfo?.invite_code || teamStatus.invite_code;

  return (
    <div
      className="fixed inset-0 z-[260] bg-black/60 backdrop-blur-[2px] flex items-center justify-center px-4"
      onClick={onClose}
    >
      <div
        className="w-full max-w-lg rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] flex items-center justify-between">
          <div className="flex items-center gap-2 text-sm font-semibold text-[var(--text-primary)]">
            <Users className="w-4 h-4 text-emerald-400" />
            <span>局域网实时团队协作 (Host-Peer)</span>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded hover:bg-[var(--bg-card)] text-[var(--text-muted)]"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-5 space-y-4 text-xs">
          <div>
            <label className="text-[var(--text-secondary)] block mb-1">
              我的协作代号 (Operator Name)
            </label>
            <input
              value={operatorName}
              onChange={(e) => onChangeOperatorName(e.target.value)}
              className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
            />
          </div>

          {teamStatus.active ? (
            <div className="p-4 rounded-xl bg-emerald-500/10 border border-emerald-500/30 space-y-3">
              <div className="flex items-center justify-between">
                <span className="font-semibold text-emerald-300 flex items-center gap-1.5">
                  <Radio className="w-3.5 h-3.5 animate-pulse" />
                  房间已连接 · {teamStatus.project_slug || "LAN Workspace"}
                </span>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleLeave()}
                  className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-rose-500/15 text-rose-200 hover:bg-rose-500/25"
                >
                  <LogOut className="w-3 h-3" /> 断开退出
                </button>
              </div>

              {inviteCode && (
                <div className="flex items-center justify-between px-3 py-2 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)]">
                  <div>
                    <div className="text-[10px] text-[var(--text-muted)]">
                      6 位房间邀请码（监听 {teamStatus.listen_addr || gatewayListen}）
                    </div>
                    <div className="text-base font-mono font-bold tracking-widest text-emerald-300">
                      {inviteCode}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      void navigator.clipboard?.writeText(inviteCode);
                      onStatusToast(`已复制邀请码 ${inviteCode}`);
                    }}
                    className="p-1.5 rounded-full bg-[var(--bg-card)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    title="复制邀请码"
                  >
                    <Copy className="w-3.5 h-3.5" />
                  </button>
                </div>
              )}

              <div>
                <div className="text-[11px] text-[var(--text-secondary)] mb-1">
                  在线队员 ({teamStatus.members.length}) · 活跃靶点锁 ({teamStatus.claims.length})
                </div>
                <div className="flex flex-wrap gap-1.5">
                  {teamStatus.members.map((m) => (
                    <span
                      key={m.member_id}
                      className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px]"
                    >
                      {m.name} ({m.role})
                    </span>
                  ))}
                  {teamStatus.claims.map((c) => (
                    <span
                      key={c.node_id}
                      className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-sky-500/15 text-sky-300 text-[11px]"
                    >
                      <Lock className="w-2.5 h-2.5" /> {c.member_name} → {c.node_id}
                    </span>
                  ))}
                </div>
              </div>
            </div>
          ) : (
            <div className="grid grid-cols-1 gap-3">
              <div className="p-3.5 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2">
                <div className="font-semibold text-[var(--text-primary)]">
                  1. 作为 Host 开启局域网房间
                </div>
                <div className="text-[11px] text-[var(--text-secondary)]">
                  共享当前项目 SQLite 图谱、靶点互斥锁与 `/v1/team/artifacts` 按需拉取，当前监听：{" "}
                  <span className="font-mono">{gatewayListen}</span>
                </div>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleHost()}
                  className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium"
                >
                  开启 Host 房间
                </button>
              </div>

              <div className="p-3.5 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2">
                <div className="font-semibold text-[var(--text-primary)]">
                  2. 作为 Peer 加入队长房间
                </div>
                <div className="grid grid-cols-3 gap-2">
                  <input
                    value={hostInput}
                    onChange={(e) => setHostInput(e.target.value)}
                    placeholder="Host IP:6520"
                    className="col-span-2 px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none"
                  />
                  <input
                    value={inviteInput}
                    onChange={(e) => setInviteInput(e.target.value)}
                    placeholder="6位邀请码"
                    maxLength={6}
                    className="px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono uppercase text-[var(--text-primary)] outline-none"
                  />
                </div>
                <button
                  type="button"
                  disabled={busy || !inviteInput.trim()}
                  onClick={() => void handleJoin()}
                  className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-emerald-500/20 border border-emerald-500/35 text-emerald-200 font-medium disabled:opacity-40"
                >
                  <LogIn className="w-3.5 h-3.5" /> 连接并镜像工作区
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
