import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal as XTerm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import {
  Activity,
  CheckCircle2,
  Cpu,
  Eraser,
  HardDrive,
  KeyRound,
  Laptop,
  Pencil,
  Plus,
  RefreshCw,
  RotateCw,
  Server,
  ShieldCheck,
  Star,
  Terminal,
  Trash2,
  Wifi,
  X,
} from "lucide-react";
import {
  closeHostPtySession,
  deleteSshHost,
  deleteWslHost,
  detectWindowsShells,
  getHostPoolConfig,
  getHostTelemetry,
  listHosts,
  listWslDistros,
  openHostPtySession,
  resizeHostPty,
  setDefaultHost,
  setWindowsShell,
  setWslAsHostEnabled,
  startWslHost,
  subscribeHostPtyExit,
  subscribeHostPtyOutput,
  upsertSshHost,
  upsertWslHost,
  writeHostPty,
} from "../api/bridge";
import { CapsuleSelect } from "./CapsuleSelect";
import { CapsuleSwitch } from "./CapsuleSwitch";
import type {
  HostOverviewDto,
  HostPoolConfigDto,
  HostTelemetryDto,
  UpsertSshHostRequest,
  WindowsShellAvailability,
  WslProbeReport,
} from "../types/handler";

interface HostsViewProps {
  onStatusToast: (msg: string) => void;
}

function clampPercent(val?: number | null): number {
  if (typeof val !== "number" || Number.isNaN(val)) return 0;
  return Math.max(0, Math.min(100, val));
}

function decodeBase64Bytes(b64: string): Uint8Array {
  if (!b64) return new Uint8Array(0);
  const bin = atob(b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) {
    bytes[i] = bin.charCodeAt(i);
  }
  return bytes;
}

export const HostsView: React.FC<HostsViewProps> = ({ onStatusToast }) => {
  const [hosts, setHosts] = useState<HostOverviewDto[]>([]);
  const [loadingHosts, setLoadingHosts] = useState(true);
  const [selectedHostId, setSelectedHostId] = useState<string>("host_local");
  const [telemetry, setTelemetry] = useState<HostTelemetryDto | null>(null);
  const [loadingTelemetry, setLoadingTelemetry] = useState(false);

  // Phase 21: Windows-first shell & WSL-as-Host state
  const [shellAvail, setShellAvail] = useState<WindowsShellAvailability[]>([]);
  const [hostPoolCfg, setHostPoolCfg] = useState<HostPoolConfigDto>({
    windows_shell: "power_shell",
    wsl_as_host_enabled: true,
    local_hostname: "此电脑",
  });
  const [wslProbe, setWslProbe] = useState<WslProbeReport | null>(null);
  const [loadingWslProbe, setLoadingWslProbe] = useState(false);
  const [showWslModal, setShowWslModal] = useState(false);
  const [selectedDistroName, setSelectedDistroName] = useState("");
  const [wslConnectOnLaunchDraft, setWslConnectOnLaunchDraft] = useState(false);

  // Interactive xterm.js PTY state
  const xtermHostRef = useRef<HTMLDivElement | null>(null);
  const xtermInstanceRef = useRef<XTerm | null>(null);
  const [ptyEpoch, setPtyEpoch] = useState(0);
  const [ptyConnected, setPtyConnected] = useState(false);
  const [ptyShellLabel, setPtyShellLabel] = useState<string>("");
  const [ptyError, setPtyError] = useState<string | null>(null);

  // Add/Edit SSH Host Modal
  const [showSshModal, setShowSshModal] = useState(false);
  const [editingHostId, setEditingHostId] = useState<string | null>(null);
  const [editingHasKey, setEditingHasKey] = useState(false);
  const [savingHost, setSavingHost] = useState(false);
  const [sshForm, setSshForm] = useState({
    alias: "",
    username: "root",
    host: "",
    port: 22,
    private_key: "",
    sync_ssh_config: true,
    notes: "",
  });

  const refreshHostsList = useCallback(async () => {
    setLoadingHosts(true);
    try {
      const [list, shells, poolCfg] = await Promise.all([
        listHosts(),
        detectWindowsShells(),
        getHostPoolConfig(),
      ]);
      setHosts(list);
      setShellAvail(shells);
      setHostPoolCfg(poolCfg);
      setSelectedHostId((curr) => {
        if (list.some((h) => h.id === curr)) return curr;
        return list.find((h) => h.is_default)?.id ?? list[0]?.id ?? "host_local";
      });
    } catch (err) {
      onStatusToast(`加载主机列表失败: ${String(err)}`);
    } finally {
      setLoadingHosts(false);
    }
  }, [onStatusToast]);

  const refreshWslDistros = useCallback(async () => {
    setLoadingWslProbe(true);
    try {
      const report = await listWslDistros();
      setWslProbe(report);
      if (report.distros.length > 0) {
        setSelectedDistroName((prev) =>
          report.distros.some((d) => d.name === prev) ? prev : report.distros[0].name,
        );
      }
    } catch (err) {
      onStatusToast(`探测 WSL 发行版失败: ${String(err)}`);
    } finally {
      setLoadingWslProbe(false);
    }
  }, [onStatusToast]);

  const refreshTelemetry = useCallback(async (hostId: string) => {
    if (!hostId) return;
    setLoadingTelemetry(true);
    try {
      const res = await getHostTelemetry(hostId);
      setTelemetry(res);
    } catch (err) {
      setTelemetry({
        host_id: hostId,
        connected: false,
        latency_ms: null,
        cpu_percent: null,
        mem_used_mb: null,
        mem_total_mb: null,
        disk_used_gb: null,
        disk_total_gb: null,
        uptime: "unknown",
        os_info: "unknown",
        error: String(err),
      });
    } finally {
      setLoadingTelemetry(false);
    }
  }, []);

  useEffect(() => {
    void refreshHostsList();
  }, [refreshHostsList]);

  useEffect(() => {
    if (selectedHostId) {
      void refreshTelemetry(selectedHostId);
    }
  }, [selectedHostId, refreshTelemetry]);

  const localWindowsHosts = useMemo(
    () => hosts.filter((h) => h.kind === "windows_host" || h.id === "host_local"),
    [hosts],
  );
  const wslHosts = useMemo(
    () => hosts.filter((h) => h.kind === "wsl_kali" && h.id !== "host_local"),
    [hosts],
  );
  const sshHosts = useMemo(
    () => hosts.filter((h) => h.kind === "ssh"),
    [hosts],
  );
  const selectedHost = useMemo(
    () => hosts.find((h) => h.id === selectedHostId) ?? hosts[0] ?? null,
    [hosts, selectedHostId],
  );
  const activeHostId = selectedHost?.id ?? "";

  // Attach/mount live PTY xterm session when activeHostId or ptyEpoch changes
  useEffect(() => {
    if (!activeHostId || !xtermHostRef.current) return;

    let disposed = false;
    setPtyError(null);
    setPtyConnected(false);

    const term = new XTerm({
      cursorBlink: true,
      fontSize: 12.5,
      lineHeight: 1.25,
      scrollback: 5000,
      fontFamily:
        "'JetBrains Mono', 'Cascadia Code', Consolas, 'Courier New', monospace",
      theme: {
        background: "#0e1013",
        foreground: "#e4e4e7",
        cursor: "#34d399",
        selectionBackground: "rgba(52, 211, 153, 0.28)",
      },
    });
    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    term.open(xtermHostRef.current);
    xtermInstanceRef.current = term;

    const safeFit = () => {
      if (disposed) return;
      try {
        fitAddon.fit();
      } catch {
        // Container may have 0 size during initial layout frame
      }
    };
    safeFit();

    term.attachCustomKeyEventHandler((ev: KeyboardEvent) => {
      if (ev.type === "keydown" && ev.ctrlKey && ev.shiftKey) {
        if (ev.key === "C" || ev.key === "c") {
          if (term.hasSelection()) {
            void navigator.clipboard?.writeText(term.getSelection());
            onStatusToast("已复制选中终端内容");
          }
          return false;
        }
        if (ev.key === "V" || ev.key === "v") {
          void navigator.clipboard
            ?.readText()
            .then((txt) => {
              if (txt && !disposed) {
                void writeHostPty(activeHostId, txt);
              }
            })
            .catch(() => {});
          return false;
        }
      }
      return true;
    });

    const openedAt = Date.now();
    const sanitizeTerminalReplies = (raw: string) => {
      let cleaned = raw
        .replace(/\x1b\[[?>=][0-9;]*c/g, "")
        .replace(/\x1b\](?:4;\d+|1[012]);[^\x07\x1b]*(?:\x07|\x1b\\)/g, "");
      if (Date.now() - openedAt < 2500) {
        cleaned = cleaned
          .replace(/\x1b\[\d+;\d+R/g, "")
          .replace(/\x1b\[[03]n/g, "");
      }
      return cleaned;
    };

    const dataSub = term.onData((data) => {
      if (disposed) return;
      const filtered = sanitizeTerminalReplies(data);
      if (!filtered) return;
      void writeHostPty(activeHostId, filtered);
    });

    const ro = new ResizeObserver(() => {
      if (disposed) return;
      requestAnimationFrame(() => {
        if (disposed) return;
        safeFit();
        if (term.cols > 0 && term.rows > 0) {
          void resizeHostPty(activeHostId, term.cols, term.rows);
        }
      });
    });
    ro.observe(xtermHostRef.current);

    let unOut: (() => void) | null = null;
    let unExit: (() => void) | null = null;

    const init = async () => {
      const u1 = await subscribeHostPtyOutput((ev) => {
        if (disposed || ev.host_id !== activeHostId) return;
        const bytes = decodeBase64Bytes(ev.data_b64);
        if (bytes.length > 0) {
          term.write(bytes);
        }
      });
      if (disposed) {
        u1();
        return;
      }
      unOut = u1;

      const u2 = await subscribeHostPtyExit((ev) => {
        if (disposed || ev.host_id !== activeHostId) return;
        setPtyConnected(false);
        term.writeln(`\r\n\x1b[33m[${ev.message}]\x1b[0m`);
      });
      if (disposed) {
        u2();
        return;
      }
      unExit = u2;

      try {
        safeFit();
        const cols = Math.max(40, term.cols || 80);
        const rows = Math.max(12, term.rows || 24);
        const res = await openHostPtySession(activeHostId, cols, rows);
        if (disposed) return;
        setPtyShellLabel(res.shell_label);
        setPtyConnected(true);
        if (res.scrollback_b64) {
          const prevBytes = decodeBase64Bytes(res.scrollback_b64);
          if (prevBytes.length > 0) {
            term.write(prevBytes);
          }
        }
        term.focus();
      } catch (err) {
        if (disposed) return;
        const msg = String(err);
        setPtyConnected(false);
        setPtyError(msg);
        term.writeln(`\x1b[31m[终端启动失败] ${msg}\x1b[0m`);
      }
    };

    void init();

    return () => {
      disposed = true;
      dataSub.dispose();
      ro.disconnect();
      unOut?.();
      unExit?.();
      if (xtermInstanceRef.current === term) {
        xtermInstanceRef.current = null;
      }
      term.dispose();
    };
  }, [activeHostId, ptyEpoch, onStatusToast]);

  const handleRestartPty = async () => {
    if (!activeHostId) return;
    try {
      await closeHostPtySession(activeHostId);
    } catch {
      // Ignore if session already closed
    }
    setPtyEpoch((e) => e + 1);
    onStatusToast("正在重建交互终端会话...");
  };

  const handleTerminalContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    const term = xtermInstanceRef.current;
    if (!term || !activeHostId) return;
    if (term.hasSelection()) {
      const text = term.getSelection();
      void navigator.clipboard?.writeText(text);
      term.clearSelection();
      onStatusToast("已复制终端选中文本");
    } else {
      void navigator.clipboard
        ?.readText()
        .then((txt) => {
          if (txt) {
            void writeHostPty(activeHostId, txt);
            term.focus();
          }
        })
        .catch(() => {});
    }
  };

  const openAddModal = () => {
    setEditingHostId(null);
    setEditingHasKey(false);
    setSshForm({
      alias: "",
      username: "root",
      host: "",
      port: 22,
      private_key: "",
      sync_ssh_config: true,
      notes: "",
    });
    setShowSshModal(true);
  };

  const openEditModal = (host: HostOverviewDto) => {
    setEditingHostId(host.id);
    setEditingHasKey(host.has_private_key);
    setSshForm({
      alias: host.alias,
      username: host.username || "root",
      host: host.host || "",
      port: host.port || 22,
      private_key: "",
      sync_ssh_config: host.sync_ssh_config,
      notes: host.notes || "",
    });
    setShowSshModal(true);
  };

  const handleSaveSshHost = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!sshForm.alias.trim() || !sshForm.username.trim() || !sshForm.host.trim()) {
      onStatusToast("请填写别名、用户名和主机地址");
      return;
    }
    setSavingHost(true);
    try {
      const payload: UpsertSshHostRequest = {
        id: editingHostId,
        alias: sshForm.alias.trim(),
        username: sshForm.username.trim(),
        host: sshForm.host.trim(),
        port: Number(sshForm.port) || 22,
        private_key: sshForm.private_key.trim() ? sshForm.private_key : null,
        sync_ssh_config: sshForm.sync_ssh_config,
        notes: sshForm.notes,
      };
      const updated = await upsertSshHost(payload);
      setHosts(updated);
      const target =
        updated.find((h) => h.alias === payload.alias && h.kind === "ssh") ??
        updated.find((h) => h.id === editingHostId);
      if (target) {
        setSelectedHostId(target.id);
      }
      setShowSshModal(false);
      onStatusToast(
        editingHostId
          ? `已更新 SSH 主机 ${payload.alias}`
          : `已添加 SSH 主机 ${payload.alias}（私钥已加密托管）`,
      );
    } catch (err) {
      onStatusToast(`保存 SSH 主机失败: ${String(err)}`);
    } finally {
      setSavingHost(false);
    }
  };

  const handleSwitchWindowsShell = async (shellId: string) => {
    try {
      const updated = await setWindowsShell(shellId);
      setHosts(updated);
      setHostPoolCfg((prev) => ({ ...prev, windows_shell: shellId }));
      setPtyEpoch((e) => e + 1);
      onStatusToast(`默认 Windows Shell 已切换为 ${shellId}`);
    } catch (err) {
      onStatusToast(`切换 Windows Shell 失败: ${String(err)}`);
    }
  };

  const handleToggleWslAsHost = async () => {
    try {
      const next = await setWslAsHostEnabled(!hostPoolCfg.wsl_as_host_enabled);
      setHostPoolCfg(next);
      onStatusToast(
        next.wsl_as_host_enabled
          ? "已开启「WSL 发行版作为主机」"
          : "已关闭新增 WSL 主机（已保存主机仍可使用）",
      );
    } catch (err) {
      onStatusToast(`更新 WSL 主机开关失败: ${String(err)}`);
    }
  };

  const handleOpenAddWslModal = () => {
    setShowWslModal(true);
    setWslConnectOnLaunchDraft(false);
    void refreshWslDistros();
  };

  const handleAddWslHost = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!selectedDistroName.trim()) {
      onStatusToast("请先选择或刷新可用的 WSL 发行版");
      return;
    }
    try {
      const updated = await upsertWslHost({
        distro_name: selectedDistroName.trim(),
        connect_on_launch: wslConnectOnLaunchDraft,
        enabled: true,
      });
      setHosts(updated);
      setShowWslModal(false);
      onStatusToast(`已添加 WSL 主机: ${selectedDistroName.trim()}`);
    } catch (err) {
      onStatusToast(`添加 WSL 主机失败: ${String(err)}`);
    }
  };

  const handleToggleWslConnectOnLaunch = async (host: HostOverviewDto) => {
    if (!host.distro_name) return;
    try {
      const updated = await upsertWslHost({
        distro_name: host.distro_name,
        connect_on_launch: !host.connect_on_launch,
        enabled: host.enabled ?? true,
      });
      setHosts(updated);
    } catch (err) {
      onStatusToast(`更新 Connect on launch 失败: ${String(err)}`);
    }
  };

  const handleStartWslHost = async (host: HostOverviewDto) => {
    try {
      const updated = await startWslHost(host.id);
      setHosts(updated);
      setSelectedHostId(host.id);
      void refreshTelemetry(host.id);
      onStatusToast(`WSL 主机 ${host.label} 已启动`);
    } catch (err) {
      onStatusToast(`启动 WSL 主机失败: ${String(err)}`);
    }
  };

  const handleDeleteWslHost = async (host: HostOverviewDto) => {
    try {
      const updated = await deleteWslHost(host.id);
      setHosts(updated);
      if (selectedHostId === host.id) {
        setSelectedHostId(updated[0]?.id ?? "host_local");
      }
      onStatusToast(`已移除 WSL 主机 ${host.label}`);
    } catch (err) {
      onStatusToast(`移除 WSL 主机失败: ${String(err)}`);
    }
  };

  const handleDeleteSshHost = async (host: HostOverviewDto) => {
    try {
      const updated = await deleteSshHost(host.id);
      setHosts(updated);
      if (selectedHostId === host.id) {
        setSelectedHostId(updated[0]?.id ?? "wsl_kali");
      }
      onStatusToast(`已删除主机 ${host.alias} 并清理 SSH 配置块`);
    } catch (err) {
      onStatusToast(`删除主机失败: ${String(err)}`);
    }
  };

  const handleSetDefault = async (host: HostOverviewDto) => {
    try {
      const updated = await setDefaultHost(host.id);
      setHosts(updated);
      onStatusToast(`已将 ${host.label} 设为默认执行环境`);
    } catch (err) {
      onStatusToast(`设置默认主机失败: ${String(err)}`);
    }
  };

  const memPercent =
    telemetry?.mem_used_mb != null &&
    telemetry?.mem_total_mb != null &&
    telemetry.mem_total_mb > 0
      ? (telemetry.mem_used_mb / telemetry.mem_total_mb) * 100
      : 0;
  const diskPercent =
    telemetry?.disk_used_gb != null &&
    telemetry?.disk_total_gb != null &&
    telemetry.disk_total_gb > 0
      ? (telemetry.disk_used_gb / telemetry.disk_total_gb) * 100
      : 0;

  return (
    <div className="flex-1 flex h-full min-h-0 overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* Left Sub-rail */}
      <aside className="w-[260px] shrink-0 border-r border-[var(--border-subtle)] bg-[var(--bg-rail)] flex flex-col min-h-0">
        <div className="p-4 border-b border-[var(--border-subtle)] flex items-center justify-between">
          <div className="flex items-center gap-2 text-sm font-semibold">
            <Server className="w-4 h-4 text-emerald-400" />
            <span>执行主机池</span>
          </div>
          <button
            type="button"
            onClick={() => void refreshHostsList()}
            className="p-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
            title="刷新主机列表"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${loadingHosts ? "animate-spin" : ""}`} />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto p-3 space-y-5">
          {/* 1. 此电脑（Local Windows） */}
          <div className="space-y-2">
            <div className="px-2 flex items-center justify-between">
              <span className="text-[11px] uppercase tracking-wider text-[var(--text-muted)]">
                此电脑（Local）
              </span>
              <span className="inline-flex items-center gap-1 text-[10px] text-emerald-300">
                <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
                在线
              </span>
            </div>
            {localWindowsHosts.map((host) => {
              const active = selectedHost?.id === host.id;
              return (
                <button
                  key={host.id}
                  type="button"
                  onClick={() => setSelectedHostId(host.id)}
                  className={`w-full text-left px-3 py-2.5 rounded-xl border transition flex items-start gap-2.5 ${
                    active
                      ? "bg-[var(--bg-card)] border-[var(--border-strong)]"
                      : "bg-transparent border-transparent hover:bg-[var(--bg-card)]/60"
                  }`}
                >
                  <Laptop className="w-4 h-4 text-sky-400 mt-0.5 shrink-0" />
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <div className="flex items-center justify-between gap-1.5">
                      <span className="text-xs font-medium truncate">
                        {hostPoolCfg.local_hostname || host.label}
                      </span>
                      {host.is_default && (
                        <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 shrink-0">
                          默认
                        </span>
                      )}
                    </div>
                    <div className="text-[11px] text-[var(--text-muted)] truncate">
                      {host.os_info || host.status}
                    </div>
                  </div>
                </button>
              );
            })}

            {/* Windows Shell 3-way segmented control */}
            <div className="px-1 space-y-1">
              <div className="text-[10px] text-[var(--text-muted)] px-1">
                默认本地终端 Shell
              </div>
              <div className="grid grid-cols-3 gap-1 p-1 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)]">
                {(shellAvail.length > 0
                  ? shellAvail
                  : ([
                      {
                        kind: "power_shell",
                        id: "power_shell",
                        label: "PowerShell",
                        installed: true,
                        binary_path: null,
                        install_hint: "",
                      },
                      {
                        kind: "cmd",
                        id: "cmd",
                        label: "命令提示符",
                        installed: true,
                        binary_path: null,
                        install_hint: "",
                      },
                      {
                        kind: "git_bash",
                        id: "git_bash",
                        label: "git bash",
                        installed: false,
                        binary_path: null,
                        install_hint: "未检测到 Git Bash",
                      },
                    ] as WindowsShellAvailability[])
                ).map((sh) => {
                  const isSel = hostPoolCfg.windows_shell === sh.id;
                  return (
                    <button
                      key={sh.id}
                      type="button"
                      disabled={!sh.installed}
                      title={sh.installed ? sh.binary_path || sh.label : sh.install_hint}
                      onClick={() => void handleSwitchWindowsShell(sh.id)}
                      className={`px-1.5 py-1 rounded-lg text-[10px] font-medium truncate transition ${
                        !sh.installed
                          ? "opacity-40 cursor-not-allowed text-[var(--text-muted)]"
                          : isSel
                            ? "bg-[var(--accent-primary)] text-[var(--accent-fg)] shadow-sm"
                            : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]"
                      }`}
                    >
                      {sh.label}
                    </button>
                  );
                })}
              </div>
            </div>
          </div>

          {/* 2. 服务器（SSH 主机） */}
          <div className="space-y-1.5">
            <div className="px-2 flex items-center justify-between">
              <span className="text-[11px] uppercase tracking-wider text-[var(--text-muted)]">
                服务器（SSH 主机）
              </span>
              <button
                type="button"
                onClick={openAddModal}
                className="inline-flex items-center gap-0.5 text-[10px] text-sky-300 hover:text-sky-200"
              >
                <Plus className="w-3 h-3" /> 添加服务器
              </button>
            </div>

            {sshHosts.length === 0 ? (
              <div className="px-3 py-2.5 rounded-xl border border-dashed border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)]">
                暂未配置 SSH 服务器。点击右上角「+ 添加服务器」。
              </div>
            ) : (
              sshHosts.map((host) => {
                const active = selectedHost?.id === host.id;
                return (
                  <button
                    key={host.id}
                    type="button"
                    onClick={() => setSelectedHostId(host.id)}
                    className={`w-full text-left px-3 py-2.5 rounded-xl border transition flex items-start gap-2.5 ${
                      active
                        ? "bg-[var(--bg-card)] border-[var(--border-strong)]"
                        : "bg-transparent border-transparent hover:bg-[var(--bg-card)]/60"
                    }`}
                  >
                    <Server className="w-4 h-4 text-violet-400 mt-0.5 shrink-0" />
                    <div className="min-w-0 flex-1 space-y-0.5">
                      <div className="flex items-center justify-between gap-1.5">
                        <span className="text-xs font-medium truncate">{host.alias}</span>
                        {host.is_default && (
                          <span className="text-[10px] px-1.5 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 shrink-0">
                            默认
                          </span>
                        )}
                      </div>
                      <div className="text-[11px] font-mono text-[var(--text-muted)] truncate">
                        {host.username}@{host.host}:{host.port || 22}
                      </div>
                    </div>
                  </button>
                );
              })
            )}
          </div>

          {/* 3. WSL 主机 */}
          <div className="space-y-2">
            <div className="px-2 flex items-center justify-between gap-2">
              <span className="text-[11px] uppercase tracking-wider text-[var(--text-muted)]">
                WSL 主机
              </span>
              <div className="inline-flex items-center gap-1.5">
                <span className="text-[10px] text-[var(--text-muted)]">作为主机</span>
                <CapsuleSwitch
                  checked={hostPoolCfg.wsl_as_host_enabled}
                  onChange={() => void handleToggleWslAsHost()}
                  title="开启后允许添加 WSL 发行版作为独立 Linux 主机"
                />
              </div>
            </div>

            {hostPoolCfg.wsl_as_host_enabled && (
              <button
                type="button"
                onClick={handleOpenAddWslModal}
                className="w-full inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)] transition"
              >
                <Plus className="w-3.5 h-3.5 text-emerald-400" />
                <span>添加 WSL 发行版</span>
              </button>
            )}

            {wslHosts.length === 0 ? (
              <div className="px-3 py-2.5 rounded-xl border border-dashed border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)]">
                未添加 WSL 发行版（无 WSL 不影响本地 Windows 核心功能）。
              </div>
            ) : (
              wslHosts.map((host) => {
                const active = selectedHost?.id === host.id;
                const running = Boolean(host.is_running);
                return (
                  <div
                    key={host.id}
                    className={`rounded-xl border transition p-2.5 space-y-2 ${
                      active
                        ? "bg-[var(--bg-card)] border-[var(--border-strong)]"
                        : "bg-transparent border-[var(--border-subtle)]/60 hover:bg-[var(--bg-card)]/60"
                    }`}
                  >
                    <button
                      type="button"
                      onClick={() => setSelectedHostId(host.id)}
                      className="w-full text-left flex items-start gap-2"
                    >
                      <Terminal className="w-4 h-4 text-emerald-400 mt-0.5 shrink-0" />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center justify-between gap-1.5">
                          <span className="text-xs font-medium truncate">{host.label}</span>
                          <span
                            className={`inline-flex items-center gap-1 text-[10px] shrink-0 ${
                              running ? "text-emerald-300" : "text-[var(--text-muted)]"
                            }`}
                          >
                            <span
                              className={`w-1.5 h-1.5 rounded-full ${
                                running ? "bg-emerald-400" : "bg-zinc-500"
                              }`}
                            />
                            {running ? "已连接" : "已停止"}
                          </span>
                        </div>
                        <div className="text-[10px] text-[var(--text-muted)] truncate mt-0.5">
                          {host.is_default ? "默认执行主机 · " : ""}
                          {host.os_info}
                        </div>
                      </div>
                    </button>

                    <div className="flex items-center justify-between gap-1 pt-1 border-t border-[var(--border-subtle)]/60 text-[10px]">
                      <label className="inline-flex items-center gap-1 text-[var(--text-secondary)] cursor-pointer">
                        <input
                          type="checkbox"
                          checked={Boolean(host.connect_on_launch)}
                          onChange={() => void handleToggleWslConnectOnLaunch(host)}
                          className="accent-emerald-400"
                        />
                        <span>Connect on launch</span>
                      </label>
                      <div className="flex items-center gap-1">
                        <button
                          type="button"
                          onClick={() => void handleStartWslHost(host)}
                          className="px-1.5 py-0.5 rounded bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:text-emerald-300"
                        >
                          启动
                        </button>
                        <button
                          type="button"
                          onClick={() => setSelectedHostId(host.id)}
                          className="px-1.5 py-0.5 rounded bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:text-sky-300"
                        >
                          终端
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleDeleteWslHost(host)}
                          className="px-1.5 py-0.5 rounded bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:text-rose-300"
                        >
                          移除
                        </button>
                      </div>
                    </div>
                  </div>
                );
              })
            )}
          </div>
        </div>

        <div className="p-3 border-t border-[var(--border-subtle)]">
          <button
            type="button"
            onClick={openAddModal}
            className="w-full inline-flex items-center justify-center gap-1.5 px-3 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium hover:opacity-90 transition"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>添加 SSH 服务器</span>
          </button>
        </div>
      </aside>

      {/* Right Detail + Telemetry + Live xterm.js PTY Terminal */}
      <main className="flex-1 min-w-0 flex flex-col min-h-0 overflow-hidden p-6 space-y-4">
        {!selectedHost ? (
          <div className="text-xs text-[var(--text-muted)]">请选择或添加主机。</div>
        ) : (
          <>
            {/* Host Header */}
            <div className="flex flex-wrap items-start justify-between gap-4 pb-3 border-b border-[var(--border-subtle)] shrink-0">
              <div className="space-y-1 min-w-0">
                <div className="flex flex-wrap items-center gap-2.5">
                  <h1 className="text-lg font-semibold tracking-tight truncate">
                    {selectedHost.label}
                  </h1>
                  <span className="px-2 py-0.5 rounded-full text-[11px] bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-secondary)]">
                    {selectedHost.kind === "wsl_kali"
                      ? "WSL2 Persistent Bash"
                      : selectedHost.kind === "windows_host"
                        ? "Windows ConPTY PowerShell"
                        : "SSH Remote PTY"}
                  </span>
                  {selectedHost.is_default && (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[11px] bg-emerald-500/15 text-emerald-300 border border-emerald-500/30">
                      <CheckCircle2 className="w-3 h-3" /> 默认执行环境
                    </span>
                  )}
                  {telemetry && (
                    <span
                      className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[11px] border ${
                        telemetry.connected
                          ? "bg-emerald-500/10 text-emerald-300 border-emerald-500/30"
                          : "bg-rose-500/10 text-rose-300 border-rose-500/30"
                      }`}
                    >
                      <Wifi className="w-3 h-3" />
                      {telemetry.connected
                        ? `在线${telemetry.latency_ms != null ? ` · ${telemetry.latency_ms}ms` : ""}`
                        : "未连通"}
                    </span>
                  )}
                </div>
                <div className="flex flex-wrap items-center gap-3 text-xs text-[var(--text-muted)] font-mono">
                  <span>id: {selectedHost.id}</span>
                  {selectedHost.kind === "ssh" && (
                    <span>
                      ssh {selectedHost.username}@{selectedHost.host} -p{" "}
                      {selectedHost.port || 22}
                    </span>
                  )}
                  {selectedHost.has_private_key && (
                    <span className="inline-flex items-center gap-1 text-emerald-300 font-sans">
                      <ShieldCheck className="w-3.5 h-3.5" /> DPAPI 私钥托管
                    </span>
                  )}
                  {selectedHost.sync_ssh_config && (
                    <span className="inline-flex items-center gap-1 text-sky-300 font-sans">
                      <KeyRound className="w-3.5 h-3.5" /> 已同步 ~/.ssh/config
                    </span>
                  )}
                </div>
              </div>

              <div className="flex flex-wrap items-center gap-2 shrink-0">
                <button
                  type="button"
                  disabled={loadingTelemetry}
                  onClick={() => void refreshTelemetry(selectedHost.id)}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs"
                >
                  <RefreshCw
                    className={`w-3.5 h-3.5 ${loadingTelemetry ? "animate-spin" : ""}`}
                  />
                  <span>刷新状态</span>
                </button>
                {!selectedHost.is_default && (
                  <button
                    type="button"
                    onClick={() => void handleSetDefault(selectedHost)}
                    className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-emerald-200 hover:bg-emerald-500/25 text-xs"
                  >
                    <Star className="w-3.5 h-3.5" />
                    <span>设为默认</span>
                  </button>
                )}
                {selectedHost.kind === "ssh" && (
                  <>
                    <button
                      type="button"
                      onClick={() => openEditModal(selectedHost)}
                      className="inline-flex items-center gap-1 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs"
                    >
                      <Pencil className="w-3.5 h-3.5" />
                      <span>编辑</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleDeleteSshHost(selectedHost)}
                      className="inline-flex items-center gap-1 px-3 py-1.5 rounded-full bg-rose-500/15 border border-rose-500/35 text-rose-200 hover:bg-rose-500/25 text-xs"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                      <span>删除</span>
                    </button>
                  </>
                )}
              </div>
            </div>

            {/* Resource Telemetry Grid */}
            <div className="grid grid-cols-1 md:grid-cols-3 gap-3 shrink-0">
              <div className="p-3.5 rounded-2xl bg-[var(--bg-card)]/60 border border-[var(--border-subtle)] space-y-2">
                <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
                  <span className="inline-flex items-center gap-1.5">
                    <Cpu className="w-3.5 h-3.5 text-emerald-400" />
                    CPU 负载
                  </span>
                  <span className="font-mono text-[var(--text-primary)]">
                    {telemetry?.cpu_percent != null
                      ? `${telemetry.cpu_percent.toFixed(1)}%`
                      : "--"}
                  </span>
                </div>
                <div className="h-1.5 rounded-full bg-white/10 overflow-hidden">
                  <div
                    className="h-full bg-emerald-400 transition-all duration-500"
                    style={{ width: `${clampPercent(telemetry?.cpu_percent)}%` }}
                  />
                </div>
                <div className="text-[11px] text-[var(--text-muted)] truncate">
                  OS: {telemetry?.os_info || selectedHost.os_info || "未知"}
                </div>
              </div>

              <div className="p-3.5 rounded-2xl bg-[var(--bg-card)]/60 border border-[var(--border-subtle)] space-y-2">
                <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
                  <span className="inline-flex items-center gap-1.5">
                    <Activity className="w-3.5 h-3.5 text-sky-400" />
                    内存占用
                  </span>
                  <span className="font-mono text-[var(--text-primary)]">
                    {telemetry?.mem_used_mb != null && telemetry?.mem_total_mb != null
                      ? `${telemetry.mem_used_mb} / ${telemetry.mem_total_mb} MB`
                      : "--"}
                  </span>
                </div>
                <div className="h-1.5 rounded-full bg-white/10 overflow-hidden">
                  <div
                    className="h-full bg-sky-400 transition-all duration-500"
                    style={{ width: `${clampPercent(memPercent)}%` }}
                  />
                </div>
                <div className="text-[11px] text-[var(--text-muted)] truncate">
                  Uptime: {telemetry?.uptime || "--"}
                </div>
              </div>

              <div className="p-3.5 rounded-2xl bg-[var(--bg-card)]/60 border border-[var(--border-subtle)] space-y-2">
                <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
                  <span className="inline-flex items-center gap-1.5">
                    <HardDrive className="w-3.5 h-3.5 text-violet-400" />
                    根分区磁盘
                  </span>
                  <span className="font-mono text-[var(--text-primary)]">
                    {telemetry?.disk_used_gb != null && telemetry?.disk_total_gb != null
                      ? `${telemetry.disk_used_gb.toFixed(1)} / ${telemetry.disk_total_gb.toFixed(1)} GB`
                      : "--"}
                  </span>
                </div>
                <div className="h-1.5 rounded-full bg-white/10 overflow-hidden">
                  <div
                    className="h-full bg-violet-400 transition-all duration-500"
                    style={{ width: `${clampPercent(diskPercent)}%` }}
                  />
                </div>
                <div className="text-[11px] text-[var(--text-muted)] truncate">
                  {telemetry?.error ? `提示: ${telemetry.error}` : "状态采样正常"}
                </div>
              </div>
            </div>

            {/* Planner Notes */}
            <div className="p-3 rounded-2xl bg-[var(--bg-card)]/40 border border-[var(--border-subtle)] space-y-1 shrink-0">
              <div className="text-[11px] font-medium text-[var(--text-secondary)]">
                Planner 注入备注（Agent 路由到该主机时可见）
              </div>
              <div className="text-xs text-[var(--text-muted)] whitespace-pre-wrap break-words">
                {selectedHost.notes?.trim() || "暂无主机备注。"}
              </div>
            </div>

            {/* Real Interactive PTY Terminal (xterm.js + ConPTY/WSL2/SSH) */}
            <div className="flex-1 min-h-[300px] rounded-2xl bg-[#0e1013] border border-[var(--border-subtle)] flex flex-col overflow-hidden">
              <div className="px-4 py-2 border-b border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-2 bg-[#14171c] shrink-0">
                <div className="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
                  <Terminal className="w-3.5 h-3.5 text-emerald-400" />
                  <span>交互 PTY 终端 · {selectedHost.alias}</span>
                  <span
                    className={`inline-flex items-center gap-1.5 text-[10px] px-2 py-0.5 rounded-full border ${
                      ptyConnected
                        ? "bg-emerald-500/15 text-emerald-300 border-emerald-500/30"
                        : "bg-amber-500/15 text-amber-300 border-amber-500/30"
                    }`}
                  >
                    <span
                      className={`w-1.5 h-1.5 rounded-full ${
                        ptyConnected ? "bg-emerald-400" : "bg-amber-400"
                      }`}
                    />
                    {ptyShellLabel ||
                      (selectedHost.kind === "windows_host"
                        ? "ConPTY 交互终端"
                        : selectedHost.kind === "wsl_kali"
                          ? "WSL2 Bash PTY"
                          : "SSH 交互 PTY")}
                    {ptyConnected ? " · 已连接" : " · 未连接"}
                  </span>
                  <span className="text-[10px] text-[var(--text-muted)] hidden md:inline">
                    支持 Tab 补全 / 上下历史 / Ctrl+Shift+C·V / 右键复制粘贴
                  </span>
                </div>

                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => {
                      if (activeHostId) {
                        void writeHostPty(activeHostId, "\x03");
                        xtermInstanceRef.current?.focus();
                      }
                    }}
                    className="px-2 py-1 rounded-md bg-white/5 hover:bg-white/10 text-[11px] font-mono text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                    title="发送中断信号 (Ctrl+C)"
                  >
                    Ctrl+C
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      xtermInstanceRef.current?.clear();
                      xtermInstanceRef.current?.focus();
                    }}
                    className="inline-flex items-center gap-1 px-2 py-1 rounded-md bg-white/5 hover:bg-white/10 text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                    title="清空当前屏幕"
                  >
                    <Eraser className="w-3 h-3" />
                    <span>清屏</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleRestartPty()}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded-md bg-emerald-500/15 hover:bg-emerald-500/25 border border-emerald-500/30 text-[11px] text-emerald-300 transition"
                    title="重建 PTY 会话"
                  >
                    <RotateCw className="w-3 h-3" />
                    <span>重启终端</span>
                  </button>
                </div>
              </div>

              {ptyError && (
                <div className="px-4 py-1.5 text-[11px] bg-rose-500/10 border-b border-rose-500/25 text-rose-300 shrink-0">
                  {ptyError}
                </div>
              )}

              <div
                ref={xtermHostRef}
                onClick={() => xtermInstanceRef.current?.focus()}
                onContextMenu={handleTerminalContextMenu}
                className="flex-1 min-h-0 p-2 bg-[#0e1013] overflow-hidden cursor-text"
              />
            </div>
          </>
        )}
      </main>

      {/* Add WSL Distro Modal (Fig 6) */}
      {showWslModal && (
        <div className="fixed inset-0 z-50 bg-black/65 backdrop-blur-sm flex items-center justify-center p-4">
          <form
            onSubmit={(e) => void handleAddWslHost(e)}
            className="w-full max-w-md rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-6 space-y-4 shadow-2xl text-xs"
          >
            <div className="flex items-start justify-between gap-2">
              <div>
                <h2 className="text-base font-semibold text-[var(--text-primary)]">
                  添加 WSL 发行版
                </h2>
                <p className="text-[11px] text-[var(--text-secondary)] mt-1 leading-relaxed">
                  git、文件和终端在 Linux 中原生运行。现有的 WSL 项目会留在 Windows 上，直到你在其项目菜单中选择‘移到 ... 主机’。
                </p>
              </div>
              <button
                type="button"
                onClick={() => setShowWslModal(false)}
                className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <label className="text-[11px] text-[var(--text-secondary)]">
                  选择本机 WSL 发行版（自动过滤 docker-desktop*）
                </label>
                <button
                  type="button"
                  disabled={loadingWslProbe}
                  onClick={() => void refreshWslDistros()}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] hover:border-[var(--border-strong)]"
                >
                  <RefreshCw className={`w-3 h-3 ${loadingWslProbe ? "animate-spin" : ""}`} />
                  <span>刷新</span>
                </button>
              </div>

              {wslProbe && !wslProbe.wsl_available ? (
                <div className="p-3 rounded-xl bg-amber-500/10 border border-amber-500/30 text-[11px] text-amber-200">
                  当前未检测到可用的 WSL 环境，可直接继续使用本地 Windows 主机（PowerShell / CMD / Git Bash）。
                </div>
              ) : wslProbe && wslProbe.distros.length === 0 ? (
                <div className="p-3 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)]">
                  未发现已安装的 Linux 发行版，可通过 `wsl --install -d kali-linux` 安装后点击「刷新」。
                </div>
              ) : (
                <CapsuleSelect
                  value={selectedDistroName}
                  onChange={setSelectedDistroName}
                  placeholder="选择 WSL 发行版..."
                  options={(wslProbe?.distros ?? []).map((d) => ({
                    value: d.name,
                    label: `${d.name} (${d.state}, WSL${d.version})`,
                  }))}
                  className="w-full"
                />
              )}

              <div className="flex items-center justify-between gap-3 pt-1.5 px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)]">
                <span className="truncate">
                  Connect on launch（仅连接运行中实例）
                </span>
                <CapsuleSwitch
                  checked={wslConnectOnLaunchDraft}
                  onChange={() => setWslConnectOnLaunchDraft((v) => !v)}
                  ariaLabel="Connect on launch"
                />
              </div>
            </div>

            <div className="flex justify-end gap-2 pt-2">
              <button
                type="button"
                onClick={() => setShowWslModal(false)}
                className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]"
              >
                取消
              </button>
              <button
                type="submit"
                disabled={!selectedDistroName}
                className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium disabled:opacity-50"
              >
                添加主机
              </button>
            </div>
          </form>
        </div>
      )}

      {/* Add / Edit SSH Host Modal */}
      {showSshModal && (
        <div className="fixed inset-0 z-50 bg-black/65 backdrop-blur-sm flex items-center justify-center p-4">
          <form
            onSubmit={(e) => void handleSaveSshHost(e)}
            className="w-full max-w-lg rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-6 space-y-4 shadow-2xl text-xs"
          >
            <div className="flex items-center justify-between">
              <div>
                <h2 className="text-base font-semibold text-[var(--text-primary)]">
                  {editingHostId ? "编辑 SSH 远程主机" : "添加 SSH 远程服务器"}
                </h2>
                <p className="text-[11px] text-[var(--text-muted)] mt-0.5">
                  私钥通过 Windows DPAPI 加密后写入本地保险库，绝不以明文或仓库文件形式提交。
                </p>
              </div>
              <button
                type="button"
                onClick={() => setShowSshModal(false)}
                className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="grid grid-cols-2 gap-3">
              <div className="space-y-1">
                <label className="text-[11px] text-[var(--text-secondary)]">
                  别名 (Alias)
                </label>
                <input
                  required
                  value={sshForm.alias}
                  onChange={(e) =>
                    setSshForm((f) => ({ ...f, alias: e.target.value }))
                  }
                  placeholder="例如：kali-vps-hk"
                  className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
                />
              </div>
              <div className="space-y-1">
                <label className="text-[11px] text-[var(--text-secondary)]">
                  用户名 (Username)
                </label>
                <input
                  required
                  value={sshForm.username}
                  onChange={(e) =>
                    setSshForm((f) => ({ ...f, username: e.target.value }))
                  }
                  placeholder="root / kali"
                  className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
                />
              </div>
              <div className="space-y-1">
                <label className="text-[11px] text-[var(--text-secondary)]">
                  主机地址 (Host / IP)
                </label>
                <input
                  required
                  value={sshForm.host}
                  onChange={(e) =>
                    setSshForm((f) => ({ ...f, host: e.target.value }))
                  }
                  placeholder="192.168.10.25"
                  className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none"
                />
              </div>
              <div className="space-y-1">
                <label className="text-[11px] text-[var(--text-secondary)]">
                  SSH 端口
                </label>
                <input
                  type="number"
                  min={1}
                  max={65535}
                  value={sshForm.port}
                  onChange={(e) =>
                    setSshForm((f) => ({
                      ...f,
                      port: Number(e.target.value) || 22,
                    }))
                  }
                  className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none"
                />
              </div>
            </div>

            <div className="space-y-1">
              <label className="text-[11px] text-[var(--text-secondary)]">
                SSH 私钥（可选 · DPAPI 加密存储）
              </label>
              <textarea
                rows={4}
                value={sshForm.private_key}
                onChange={(e) =>
                  setSshForm((f) => ({ ...f, private_key: e.target.value }))
                }
                placeholder={
                  editingHasKey
                    ? "已存有加密私钥；如需替换请粘贴新私钥，留空则保持不变"
                    : "-----BEGIN OPENSSH PRIVATE KEY----- ..."
                }
                className="w-full p-3 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11px] text-[var(--text-primary)] outline-none"
              />
            </div>

            <div className="space-y-1">
              <label className="text-[11px] text-[var(--text-secondary)]">
                Planner 备注（注入系统提示词中的可用环境说明）
              </label>
              <textarea
                rows={2}
                value={sshForm.notes}
                onChange={(e) =>
                  setSshForm((f) => ({ ...f, notes: e.target.value }))
                }
                placeholder="例如：内网跳板机，预装 httpx/nuclei/ffuf，仅用于授权资产扫描"
                className="w-full p-3 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
              />
            </div>

            <label className="inline-flex items-center gap-2 text-[11px] text-[var(--text-secondary)]">
              <input
                type="checkbox"
                checked={sshForm.sync_ssh_config}
                onChange={(e) =>
                  setSshForm((f) => ({ ...f, sync_ssh_config: e.target.checked }))
                }
              />
              <span>同步写入 ~/.ssh/config（托管区块，删除主机时自动清理）</span>
            </label>

            <div className="flex justify-end gap-2 pt-2">
              <button
                type="button"
                onClick={() => setShowSshModal(false)}
                className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]"
              >
                取消
              </button>
              <button
                type="submit"
                disabled={savingHost}
                className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium disabled:opacity-50"
              >
                {savingHost ? "保存中..." : "保存主机"}
              </button>
            </div>
          </form>
        </div>
      )}
    </div>
  );
};
