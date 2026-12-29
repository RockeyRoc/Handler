import React, { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  Activity,
  ChevronDown,
  ChevronUp,
  Download,
  Laptop,
  Loader2,
  Plus,
  Send,
  Server,
  Square,
  Terminal,
  X,
} from "lucide-react";
import {
  cancelToolInstall,
  closeHostPtySession,
  clusterFreezeWorker,
  clusterPtyTakeoverSet,
  writeHostPty,
} from "../api/bridge";
import type {
  ExternalAgentStatusDto,
  HostOverviewDto,
  ResearchGraph,
  TaskStreamEvent,
  WindowsShellAvailability,
} from "../types/handler";
import { AgentBrandIcon } from "./BrandIcons";
import { InteractivePtyTerminal } from "./InteractivePtyTerminal";
import { PortalPopover } from "./PortalPopover";

export type BottomPanelTab = "terminal" | "agent_stream";

export interface BottomTerminalSession {
  id: string;
  label: string;
  hostId: string;
  kind: "pty" | "install";
  agentId?: string;
}

export interface ActiveToolInstallState {
  targetId: string;
  title: string;
  running: boolean;
  percent: number;
  stage: string;
  lines: string[];
}

interface BottomTerminalPanelProps {
  open: boolean;
  height: number;
  onHeightChange: (h: number) => void;
  onClose: () => void;
  activeTab: BottomPanelTab;
  onChangeTab: (tab: BottomPanelTab) => void;
  defaultHostId: string;
  wslAsHostEnabled?: boolean;
  defaultWindowsShell: string;
  hosts: HostOverviewDto[];
  externalAgents?: ExternalAgentStatusDto[];
  windowsShells: WindowsShellAvailability[];
  workspacePath: string;
  terminalOutput: string;
  taskStreamEvents?: TaskStreamEvent[];
  graph?: ResearchGraph | null;
  activeInstall: ActiveToolInstallState | null;
  onClearInstallLog?: () => void;
  onStatusToast: (msg: string) => void;
}

const MAX_TERMINAL_SESSIONS = 8;

function labelForShellId(
  hostId: string,
  defaultWindowsShell: string,
  hosts: HostOverviewDto[],
): string {
  if (hostId === "shell:power_shell") return "powershell";
  if (hostId === "shell:cmd") return "cmd";
  if (hostId === "shell:git_bash") return "git bash";
  if (hostId === "host_local" || !hostId) {
    if (defaultWindowsShell === "cmd") return "cmd";
    if (defaultWindowsShell === "git_bash") return "git bash";
    return "powershell";
  }
  const found = hosts.find((h) => h.id === hostId);
  if (found) {
    return found.distro_name ? found.distro_name : found.alias || found.label;
  }
  if (hostId.startsWith("host_wsl:")) {
    return hostId.slice("host_wsl:".length);
  }
  return hostId;
}

export const BottomTerminalPanel: React.FC<BottomTerminalPanelProps> = React.memo(({
  open,
  height,
  onHeightChange,
  onClose,
  activeTab,
  onChangeTab,
  defaultHostId,
  wslAsHostEnabled = false,
  defaultWindowsShell,
  hosts,
  externalAgents = [],
  windowsShells,
  workspacePath,
  terminalOutput,
  taskStreamEvents = [],
  graph = null,
  activeInstall,
  onClearInstallLog,
  onStatusToast,
}) => {
  const [sessions, setSessions] = useState<BottomTerminalSession[]>([]);
  const [activeSessionId, setActiveSessionId] = useState<string | null>(null);
  const [profileMenuOpen, setProfileMenuOpen] = useState(false);
  const [maximized, setMaximized] = useState(false);
  const [draggingHeight, setDraggingHeight] = useState(false);
  const [takeoverBySession, setTakeoverBySession] = useState<Record<string, boolean>>({});
  const [frozenBySession, setFrozenBySession] = useState<Record<string, boolean>>({});
  const [steerInput, setSteerInput] = useState("");
  const profileAnchorRef = useRef<HTMLButtonElement>(null);
  const installEndRef = useRef<HTMLDivElement>(null);

  const enabledExternalClis = useMemo(
    () => externalAgents.filter((a) => a.installed || a.gateway_bound),
    [externalAgents],
  );

  const sendSteerToActiveCli = async () => {
    if (!activeSession || activeSession.kind !== "pty" || !steerInput.trim()) return;
    const text = steerInput.trim();
    setSteerInput("");
    try {
      await writeHostPty(activeSession.id, `${text}\r`);
      onStatusToast(`已向 ${activeSession.label} 注入控制指令`);
    } catch (e) {
      onStatusToast(`注入指令失败: ${String(e)}`);
    }
  };

  const wslHosts = useMemo(
    () => hosts.filter((h) => h.kind === "wsl_kali" && h.id !== "host_local"),
    [hosts],
  );
  const sshHosts = useMemo(
    () => hosts.filter((h) => h.kind === "ssh"),
    [hosts],
  );

  // If "WSL 作为主机" is enabled and a WSL host exists, prefer WSL as the default terminal!
  const effectiveDefaultHostId = useMemo(() => {
    if (wslAsHostEnabled && wslHosts.length > 0) {
      const preferredWsl =
        wslHosts.find((h) => h.is_default) ??
        wslHosts.find((h) => h.is_running) ??
        wslHosts[0];
      if (preferredWsl) return preferredWsl.id;
    }
    return defaultHostId || "host_local";
  }, [wslAsHostEnabled, wslHosts, defaultHostId]);

  const ptySessionsCount = useMemo(
    () => sessions.filter((s) => s.kind === "pty").length,
    [sessions],
  );
  const atSessionLimit = ptySessionsCount >= MAX_TERMINAL_SESSIONS;

  const createPtySession = (
    targetHostId: string,
    customLabel?: string,
    agentId?: string,
  ) => {
    const currentPtyCount = sessions.filter((s) => s.kind === "pty").length;
    if (currentPtyCount >= MAX_TERMINAL_SESSIONS) {
      onStatusToast(`最多同时打开 ${MAX_TERMINAL_SESSIONS} 个终端会话`);
      return;
    }
    const id = `btm_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`;
    const label =
      customLabel || labelForShellId(targetHostId, defaultWindowsShell, hosts);
    const next: BottomTerminalSession = {
      id,
      label,
      hostId: targetHostId,
      kind: "pty",
      agentId,
    };
    setSessions((prev) => [...prev, next]);
    setActiveSessionId(id);
    onChangeTab("terminal");
  };

  // Ensure at least one default-host PTY session exists when panel opens
  useEffect(() => {
    if (!open) {
      setProfileMenuOpen(false);
      return;
    }
    if (sessions.length === 0) {
      if (activeInstall?.running) {
        const instSession: BottomTerminalSession = {
          id: "install_stream",
          label: `安装: ${activeInstall.title}`,
          hostId: "install",
          kind: "install",
        };
        setSessions([instSession]);
        setActiveSessionId("install_stream");
      } else {
        createPtySession(effectiveDefaultHostId);
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, effectiveDefaultHostId]);

  // Surface streaming install console session whenever a tool/pack install starts
  useEffect(() => {
    if (!activeInstall?.running) return;
    setSessions((prev) => {
      const exists = prev.some((s) => s.id === "install_stream");
      const updated: BottomTerminalSession = {
        id: "install_stream",
        label: `安装: ${activeInstall.title}`,
        hostId: "install",
        kind: "install",
      };
      if (exists) {
        return prev.map((s) => (s.id === "install_stream" ? updated : s));
      }
      return [...prev, updated];
    });
    setActiveSessionId("install_stream");
    onChangeTab("terminal");
  }, [activeInstall?.running, activeInstall?.targetId, activeInstall?.title, onChangeTab]);

  useEffect(() => {
    if (activeSessionId === "install_stream") {
      installEndRef.current?.scrollIntoView({ behavior: "smooth" });
    }
  }, [activeInstall?.lines.length, activeSessionId]);

  const handleCloseSession = (sid: string, e?: React.MouseEvent) => {
    e?.stopPropagation();
    const target = sessions.find((s) => s.id === sid);
    if (target?.kind === "pty") {
      void closeHostPtySession(sid).catch(() => {});
    } else if (target?.kind === "install") {
      onClearInstallLog?.();
    }
    setSessions((prev) => {
      const next = prev.filter((s) => s.id !== sid);
      if (activeSessionId === sid) {
        setActiveSessionId(next[next.length - 1]?.id ?? null);
      }
      if (next.length === 0) {
        onClose();
      }
      return next;
    });
  };

  const startResize = (e: React.MouseEvent) => {
    e.preventDefault();
    setDraggingHeight(true);
    const startY = e.clientY;
    const startH = height;
    const onMove = (ev: MouseEvent) => {
      const delta = startY - ev.clientY;
      onHeightChange(Math.max(170, Math.min(580, startH + delta)));
    };
    const onUp = () => {
      setDraggingHeight(false);
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  const agentStreamLines = useMemo(() => {
    const lines: string[] = [];
    const live = terminalOutput.trim();
    if (live) lines.push(...live.split("\n"));
    const seen = new Set<string>();
    for (const ev of taskStreamEvents) {
      if (ev.event === "step_group_updated") {
        for (const item of ev.items) {
          if (seen.has(item.id) && item.status === "running") continue;
          seen.add(item.id);
          const tag =
            item.status === "error" || (item.exit_code != null && item.exit_code !== 0)
              ? "ERR"
              : item.status === "running"
                ? "RUN"
                : "OK";
          const ms = item.elapsed_ms ? ` (${item.elapsed_ms}ms)` : "";
          if (!live || !live.includes(item.title)) {
            lines.push(`[${tag}] ${item.title}${ms}`);
            if (item.output_preview) {
              for (const pl of item.output_preview.split("\n").slice(0, 10)) {
                lines.push(`  ${pl}`);
              }
            }
          }
        }
      }
    }
    if (lines.length === 0 && graph?.nodes?.length) {
      for (const n of graph.nodes) {
        if (n.summary) lines.push(`[${n.node_type}] ${n.title}`);
      }
    }
    return lines.length > 0
      ? lines.slice(-1500)
      : ["$ 暂无 Agent 输出流，执行安全评估任务后将在此实时流式展示..."];
  }, [terminalOutput, taskStreamEvents, graph]);

  const activeSession =
    sessions.find((s) => s.id === activeSessionId) ?? sessions[0] ?? null;
  const gitBashInstalled =
    windowsShells.find((s) => s.id === "git_bash")?.installed ?? true;
  const effectiveHeight = maximized ? Math.max(height, 440) : height;
  const defaultShellLabel = labelForShellId(
    effectiveDefaultHostId,
    defaultWindowsShell,
    hosts,
  );

  const functionalTabs: Array<{
    id: BottomPanelTab;
    label: string;
    icon: React.ReactNode;
    badge?: number;
  }> = [
    {
      id: "terminal",
      label: "终端",
      icon: <Terminal className="w-3.5 h-3.5" />,
      badge: ptySessionsCount > 0 ? ptySessionsCount : undefined,
    },
    {
      id: "agent_stream",
      label: "Agent 输出流",
      icon: <Activity className="w-3.5 h-3.5" />,
    },
  ];

  return (
    <AnimatePresence initial={false}>
      {open && (
        <motion.section
          key="bottom-terminal-dock"
          initial={{ height: 0, opacity: 0 }}
          animate={{ height: effectiveHeight, opacity: 1 }}
          exit={{ height: 0, opacity: 0 }}
          transition={
            draggingHeight
              ? { duration: 0 }
              : { duration: 0.22, ease: [0.22, 1, 0.36, 1] }
          }
          className="keep-dark shrink-0 bg-[var(--bg-rail)] flex flex-col overflow-hidden text-zinc-200 select-none will-change-[height,opacity]"
        >
          {/* Subtle Top Drag Resize Handle */}
          <div
            onMouseDown={startResize}
            className="h-1.5 cursor-row-resize flex items-center justify-center group shrink-0"
            title="拖动调整终端面板高度"
          >
            <div className="w-10 h-[2px] rounded-full bg-transparent group-hover:bg-white/20 transition-colors" />
          </div>

          {/* Row 1: Functional Capsule Dock (matches Figure 5 RightDrawer pill dock!) + Right Controls */}
          <div className="h-9 px-2.5 flex items-center justify-between gap-2 shrink-0 text-xs">
            <div className="inline-flex items-center gap-0.5 p-0.5 rounded-full bg-[var(--bg-pill-dock)]">
              {functionalTabs.map((t) => {
                const active = activeTab === t.id;
                return (
                  <button
                    key={t.id}
                    type="button"
                    onClick={() => onChangeTab(t.id)}
                    className={`relative inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-xs font-medium whitespace-nowrap shrink-0 transition-colors duration-150 ${
                      active
                        ? "text-[var(--text-primary)]"
                        : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    {active && (
                      <motion.span
                        layoutId="bottom-panel-tab-pill"
                        transition={{
                          type: "spring",
                          stiffness: 440,
                          damping: 32,
                        }}
                        className="absolute inset-0 rounded-full bg-[var(--bg-pill-active)] shadow-sm -z-0"
                      />
                    )}
                    <span className="relative z-10 inline-flex items-center gap-1.5">
                      {t.icon}
                      <span>{t.label}</span>
                      {t.badge != null && (
                        <span className="px-1.5 py-0.2 rounded-full bg-white/[0.08] text-zinc-300 text-[9.5px] font-mono">
                          {t.badge}
                        </span>
                      )}
                    </span>
                  </button>
                );
              })}
            </div>

            {/* Right Controls: Muteki-style PTY Interrupt/Takeover/Freeze + `+` (default host, max 8) + `v` (PortalPopover profile picker) + expand + close */}
            <div className="flex items-center gap-1 shrink-0">
              {activeTab === "terminal" && activeSession?.hostId.startsWith("cli:") && (
                <div className="flex items-center gap-1 mr-1">
                  <button
                    type="button"
                    onClick={() => {
                      void writeHostPty(activeSession.id, "\x03").catch(() => {});
                      onStatusToast(`已向 ${activeSession.label} 发送中断信号 (Ctrl+C)`);
                    }}
                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10.5px] font-medium border bg-rose-500/15 border-rose-500/35 text-rose-200 hover:bg-rose-500/25 transition"
                    title="向当前外部 Agent 发送 SIGINT / Ctrl+C 中断"
                  >
                    <Square className="w-2.5 h-2.5" />
                    <span>中断</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      const nextOwned = !takeoverBySession[activeSession.id];
                      setTakeoverBySession((prev) => ({
                        ...prev,
                        [activeSession.id]: nextOwned,
                      }));
                      void clusterPtyTakeoverSet(activeSession.id, nextOwned);
                      onStatusToast(
                        nextOwned
                          ? `已接管 ${activeSession.label} 键盘输入（人工干预模式）`
                          : `已将 ${activeSession.label} 交还集群调度`,
                      );
                    }}
                    className={`px-2 py-0.5 rounded-full text-[10.5px] font-medium border transition ${
                      takeoverBySession[activeSession.id]
                        ? "bg-sky-500/20 border-sky-400/45 text-sky-200"
                        : "bg-white/[0.06] border-white/[0.12] text-zinc-300 hover:bg-white/10"
                    }`}
                  >
                    {takeoverBySession[activeSession.id] ? "交还集群" : "接管输入"}
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      const nextFrozen = !frozenBySession[activeSession.id];
                      setFrozenBySession((prev) => ({
                        ...prev,
                        [activeSession.id]: nextFrozen,
                      }));
                      void clusterFreezeWorker(activeSession.hostId, nextFrozen);
                      onStatusToast(
                        nextFrozen
                          ? `已冻结 ${activeSession.label}（不中断任务）`
                          : `已解冻 ${activeSession.label}`,
                      );
                    }}
                    className={`px-2 py-0.5 rounded-full text-[10.5px] font-medium border transition ${
                      frozenBySession[activeSession.id]
                        ? "bg-amber-500/25 border-amber-400/50 text-amber-200"
                        : "bg-white/[0.06] border-white/[0.12] text-zinc-300 hover:bg-white/10"
                    }`}
                  >
                    {frozenBySession[activeSession.id] ? "Unfreeze" : "Freeze"}
                  </button>
                </div>
              )}
              <div className="flex items-center">
                <button
                  type="button"
                  disabled={atSessionLimit}
                  onClick={() => createPtySession(effectiveDefaultHostId)}
                  className="h-6 px-1.5 rounded-l-md hover:bg-white/10 disabled:opacity-35 disabled:cursor-not-allowed text-zinc-300 hover:text-white flex items-center justify-center transition"
                  title={
                    atSessionLimit
                      ? `已达上限（最多 ${MAX_TERMINAL_SESSIONS} 个终端）`
                      : `新建默认主机终端 (${defaultShellLabel})`
                  }
                >
                  <Plus className="w-3.5 h-3.5" />
                </button>
                <button
                  ref={profileAnchorRef}
                  type="button"
                  onClick={() => setProfileMenuOpen((v) => !v)}
                  className={`h-6 px-1 rounded-r-md flex items-center justify-center transition ${
                    profileMenuOpen
                      ? "bg-white/15 text-white"
                      : "hover:bg-white/10 text-zinc-400 hover:text-white"
                  }`}
                  title="选择终端类型 / 主机"
                >
                  <ChevronDown className="w-3 h-3" />
                </button>
              </div>

              <PortalPopover
                open={profileMenuOpen}
                anchorRef={profileAnchorRef}
                onClose={() => setProfileMenuOpen(false)}
                placement="top-end"
                offset={8}
                className="w-56 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl py-1.5 text-[12px] text-zinc-200"
              >
                <button
                  type="button"
                  disabled={atSessionLimit}
                  onClick={() => {
                    setProfileMenuOpen(false);
                    createPtySession(effectiveDefaultHostId);
                  }}
                  className="w-full px-3 py-1.5 hover:bg-white/10 disabled:opacity-40 flex items-center justify-between text-left transition"
                >
                  <span>新建默认主机终端</span>
                  <span className="text-[10px] font-mono text-zinc-400">
                    {defaultShellLabel}
                  </span>
                </button>

                <div className="my-1 border-t border-white/[0.08]" />
                <div className="px-3 py-0.5 text-[10px] text-zinc-500 uppercase flex items-center justify-between">
                  <span>本地终端</span>
                  <span className="font-mono">
                    {ptySessionsCount}/{MAX_TERMINAL_SESSIONS}
                  </span>
                </div>

                <button
                  type="button"
                  disabled={atSessionLimit}
                  onClick={() => {
                    setProfileMenuOpen(false);
                    createPtySession("shell:power_shell", "powershell");
                  }}
                  className="w-full px-3 py-1.5 hover:bg-white/10 disabled:opacity-40 flex items-center justify-between text-left transition"
                >
                  <span className="flex items-center gap-2">
                    <Laptop className="w-3.5 h-3.5 text-sky-400" />
                    PowerShell
                  </span>
                  {effectiveDefaultHostId === "host_local" &&
                    defaultWindowsShell === "power_shell" && (
                      <span className="text-[10px] text-emerald-400">默认</span>
                    )}
                </button>

                <button
                  type="button"
                  disabled={atSessionLimit}
                  onClick={() => {
                    setProfileMenuOpen(false);
                    createPtySession("shell:cmd", "cmd");
                  }}
                  className="w-full px-3 py-1.5 hover:bg-white/10 disabled:opacity-40 flex items-center justify-between text-left transition"
                >
                  <span className="flex items-center gap-2">
                    <Terminal className="w-3.5 h-3.5 text-zinc-400" />
                    Command Prompt (cmd)
                  </span>
                  {effectiveDefaultHostId === "host_local" &&
                    defaultWindowsShell === "cmd" && (
                      <span className="text-[10px] text-emerald-400">默认</span>
                    )}
                </button>

                <button
                  type="button"
                  disabled={!gitBashInstalled || atSessionLimit}
                  onClick={() => {
                    setProfileMenuOpen(false);
                    createPtySession("shell:git_bash", "git bash");
                  }}
                  className="w-full px-3 py-1.5 hover:bg-white/10 disabled:opacity-40 flex items-center justify-between text-left transition"
                >
                  <span className="flex items-center gap-2">
                    <Terminal className="w-3.5 h-3.5 text-amber-400" />
                    Git Bash
                  </span>
                  {effectiveDefaultHostId === "host_local" &&
                    defaultWindowsShell === "git_bash" && (
                      <span className="text-[10px] text-emerald-400">默认</span>
                    )}
                </button>

                {(wslHosts.length > 0 || sshHosts.length > 0) && (
                  <>
                    <div className="my-1 border-t border-white/[0.08]" />
                    <div className="px-3 py-0.5 text-[10px] text-zinc-500 uppercase">
                      WSL / SSH 主机
                    </div>
                    {wslHosts.map((h) => (
                      <button
                        key={h.id}
                        type="button"
                        disabled={atSessionLimit}
                        onClick={() => {
                          setProfileMenuOpen(false);
                          createPtySession(h.id, h.distro_name || h.label);
                        }}
                        className="w-full px-3 py-1.5 hover:bg-white/10 disabled:opacity-40 flex items-center justify-between text-left transition"
                      >
                        <span className="flex items-center gap-2 truncate">
                          <Terminal className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                          <span className="truncate">{h.distro_name || h.label} (WSL)</span>
                        </span>
                        {effectiveDefaultHostId === h.id && (
                          <span className="text-[10px] text-emerald-400 shrink-0">默认</span>
                        )}
                      </button>
                    ))}
                    {sshHosts.map((h) => (
                      <button
                        key={h.id}
                        type="button"
                        disabled={atSessionLimit}
                        onClick={() => {
                          setProfileMenuOpen(false);
                          createPtySession(h.id, h.alias);
                        }}
                        className="w-full px-3 py-1.5 hover:bg-white/10 disabled:opacity-40 flex items-center justify-between text-left transition"
                      >
                        <span className="flex items-center gap-2 truncate">
                          <Server className="w-3.5 h-3.5 text-violet-400 shrink-0" />
                          <span className="truncate">{h.alias} (SSH)</span>
                        </span>
                        {effectiveDefaultHostId === h.id && (
                          <span className="text-[10px] text-emerald-400 shrink-0">默认</span>
                        )}
                      </button>
                    ))}
                  </>
                )}

                {enabledExternalClis.length > 0 && (
                  <>
                    <div className="my-1 border-t border-white/[0.08]" />
                    <div className="px-3 py-0.5 text-[10px] text-sky-400 uppercase flex items-center justify-between">
                      <span>外部 CLI（网关隔离环境）</span>
                      <span className="font-mono text-[9px] text-emerald-400">:6520/:6522</span>
                    </div>
                    {enabledExternalClis.map((cli) => (
                      <button
                        key={cli.id}
                        type="button"
                        disabled={atSessionLimit}
                        onClick={() => {
                          setProfileMenuOpen(false);
                          const bin = cli.binary || cli.id;
                          const hostSuffix =
                            cli.bound_host && cli.bound_host !== "host_local"
                              ? `@${cli.bound_host}`
                              : "";
                          createPtySession(
                            `cli:${bin}${hostSuffix}`,
                            cli.label,
                            cli.id,
                          );
                          onStatusToast(
                            `已在独立终端中启动 ${cli.label}（自动注入网关与项目目录）`,
                          );
                        }}
                        className="w-full px-3 py-1.5 hover:bg-white/10 disabled:opacity-40 flex items-center justify-between text-left transition"
                      >
                        <span className="flex items-center gap-2 truncate">
                          <AgentBrandIcon id={cli.id} size={18} />
                          <span className="truncate">{cli.label}</span>
                        </span>
                        <span className="text-[9.5px] font-mono text-emerald-400/90 shrink-0">
                          就绪
                        </span>
                      </button>
                    ))}
                  </>
                )}
              </PortalPopover>

              <button
                type="button"
                onClick={() => setMaximized((m) => !m)}
                className="w-6 h-6 rounded-md hover:bg-white/10 text-zinc-400 hover:text-white flex items-center justify-center transition"
                title={maximized ? "还原高度" : "展开终端面板"}
              >
                {maximized ? (
                  <ChevronDown className="w-3.5 h-3.5" />
                ) : (
                  <ChevronUp className="w-3.5 h-3.5" />
                )}
              </button>

              <button
                type="button"
                onClick={onClose}
                className="w-6 h-6 rounded-md hover:bg-white/10 text-zinc-400 hover:text-white flex items-center justify-center transition"
                title="关闭底部终端"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          {/* Row 2: Terminal Session Tabs Strip (below Functional Dock, matching video 00:01-00:09, max 8) */}
          {activeTab === "terminal" && sessions.length > 0 && (
            <div className="px-2.5 pb-1.5 flex items-center gap-1 overflow-x-auto no-scrollbar shrink-0">
              {sessions.map((s) => {
                const isAct = activeSession?.id === s.id;
                return (
                  <div
                    key={s.id}
                    onClick={() => setActiveSessionId(s.id)}
                    className={`group inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full text-[11px] cursor-pointer transition shrink-0 ${
                      isAct
                        ? "bg-white/[0.11] text-zinc-100 font-medium"
                        : "text-zinc-400 hover:bg-white/[0.06] hover:text-zinc-200"
                    }`}
                    title={s.label}
                  >
                    {s.kind === "install" ? (
                      activeInstall?.running ? (
                        <Loader2 className="w-3 h-3 text-sky-400 animate-spin shrink-0" />
                      ) : (
                        <Download className="w-3 h-3 text-emerald-400 shrink-0" />
                      )
                    ) : s.agentId || s.hostId.startsWith("cli:") ? (
                      <AgentBrandIcon
                        id={
                          s.agentId ||
                          s.hostId.slice("cli:".length).split("@")[0]
                        }
                        size={15}
                      />
                    ) : (
                      <Terminal className="w-3 h-3 text-zinc-400 shrink-0" />
                    )}
                    <span className="font-mono truncate max-w-[120px]">{s.label}</span>
                    {s.kind === "install" && activeInstall && (
                      <span className="font-mono text-[10px] text-sky-300">
                        {activeInstall.percent}%
                      </span>
                    )}
                    <button
                      type="button"
                      onClick={(e) => handleCloseSession(s.id, e)}
                      className="p-0.5 rounded-full hover:bg-white/15 text-zinc-500 hover:text-zinc-200 opacity-0 group-hover:opacity-100 transition"
                      title="关闭此终端"
                    >
                      <X className="w-2.5 h-2.5" />
                    </button>
                  </div>
                );
              })}
            </div>
          )}

          {/* Muteki-style Live Operator Steer Bar for active External CLI PTY */}
          {activeTab === "terminal" && activeSession?.hostId.startsWith("cli:") && (
            <div className="px-2.5 pb-1.5 flex items-center gap-1.5 shrink-0">
              <input
                value={steerInput}
                onChange={(e) => setSteerInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && steerInput.trim()) {
                    e.preventDefault();
                    void sendSteerToActiveCli();
                  }
                }}
                placeholder={`向 ${activeSession.label} 实时下发转向指令或人工干预（回车发送）...`}
                className="flex-1 px-3 py-1 rounded-full bg-white/[0.05] border border-white/[0.1] focus:border-sky-400/50 text-[11px] text-zinc-100 placeholder:text-zinc-500 outline-none"
              />
              <button
                type="button"
                disabled={!steerInput.trim()}
                onClick={() => void sendSteerToActiveCli()}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-sky-500/20 hover:bg-sky-500/30 border border-sky-400/40 text-[10.5px] text-sky-200 disabled:opacity-35 transition shrink-0"
              >
                <Send className="w-3 h-3" />
                <span>发送</span>
              </button>
            </div>
          )}

          {/* Body — keep open PTY sessions mounted (CSS toggle) for 0ms instant tab switching! */}
          {activeTab === "terminal" ? (
            <div className="flex-1 min-h-0 flex overflow-hidden">
              <div className="flex-1 min-w-0 min-h-0 relative">
                {activeSession?.kind === "install" && activeInstall && (
                  <div className="h-full flex flex-col px-3 pb-2.5 pt-0.5 gap-2 select-text">
                    <div className="flex items-center justify-between gap-3 shrink-0">
                      <div className="flex items-center gap-2 text-xs font-medium text-white min-w-0">
                        {activeInstall.running ? (
                          <Loader2 className="w-3.5 h-3.5 text-sky-400 animate-spin shrink-0" />
                        ) : (
                          <Download className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
                        )}
                        <span className="truncate">{activeInstall.title}</span>
                        <span className="text-[11px] font-mono text-sky-300">
                          {activeInstall.percent}%
                        </span>
                      </div>
                      <div className="flex items-center gap-2 shrink-0">
                        <div className="w-40 h-1.5 rounded-full bg-white/10 overflow-hidden">
                          <div
                            className={`h-full transition-all duration-300 ${
                              activeInstall.stage === "error"
                                ? "bg-rose-400"
                                : activeInstall.running
                                  ? "bg-sky-400"
                                  : "bg-emerald-400"
                            }`}
                            style={{ width: `${Math.max(8, activeInstall.percent)}%` }}
                          />
                        </div>
                        {activeInstall.running && (
                          <button
                            type="button"
                            onClick={() => {
                              void cancelToolInstall()
                                .then((stopped) => {
                                  if (stopped) onStatusToast("已发送停止安装指令…");
                                })
                                .catch(() => {});
                            }}
                            className="px-2 py-0.5 rounded-full bg-rose-500/15 hover:bg-rose-500/25 border border-rose-500/35 text-[10px] font-medium text-rose-300 transition"
                            title="中止当前工具安装"
                          >
                            停止
                          </button>
                        )}
                      </div>
                    </div>
                    <div className="flex-1 min-h-0 overflow-y-auto rounded-xl bg-black/25 p-2.5 font-mono text-[11px] leading-5 text-zinc-300 space-y-0.5">
                      {activeInstall.lines.map((line, i) => (
                        <div
                          key={i}
                          className={`whitespace-pre-wrap break-all ${
                            line.includes("[WARN]") || line.includes("失败")
                              ? "text-amber-300"
                              : line.includes("[Handler]") || line.includes("完成")
                                ? "text-emerald-300"
                                : "text-zinc-300"
                          }`}
                        >
                          {line}
                        </div>
                      ))}
                      <div ref={installEndRef} />
                    </div>
                  </div>
                )}
                {sessions
                  .filter((s) => s.kind === "pty")
                  .map((s) => {
                    const isCurrent = activeSession?.id === s.id;
                    return (
                      <div
                        key={s.id}
                        className={`absolute inset-0 ${isCurrent ? "block" : "hidden"}`}
                      >
                        <InteractivePtyTerminal
                          sessionKey={s.id}
                          mode="workspace"
                          hostId={s.hostId}
                          cwd={workspacePath || undefined}
                          title={s.label}
                          hideHeader
                          bgColor="#1c1c1e"
                          onStatusToast={onStatusToast}
                        />
                      </div>
                    );
                  })}
                {!activeSession && (
                  <div className="h-full flex items-center justify-center text-xs text-zinc-500">
                    点击右上角「+」新建终端会话
                  </div>
                )}
              </div>
            </div>
          ) : (
            /* Agent 输出流 Tab */
            <div className="flex-1 min-h-0 overflow-y-auto px-3.5 pb-2.5 pt-1 font-mono text-[11.5px] leading-5 space-y-0.5 select-text">
              {agentStreamLines.map((line, i) => {
                const tone = line.startsWith("[ERR]")
                  ? "text-rose-300"
                  : line.startsWith("[OK]")
                    ? "text-emerald-300"
                    : line.startsWith("[RUN]")
                      ? "text-sky-300"
                      : line.startsWith("$ ") || line.startsWith("[MCP")
                        ? "text-cyan-300"
                        : "text-zinc-300";
                return (
                  <div key={i} className={`${tone} whitespace-pre-wrap break-all`}>
                    {line || " "}
                  </div>
                );
              })}
            </div>
          )}
        </motion.section>
      )}
    </AnimatePresence>
  );
});

BottomTerminalPanel.displayName = "BottomTerminalPanel";
