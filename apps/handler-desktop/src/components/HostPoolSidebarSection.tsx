import React, { useCallback, useMemo, useState } from "react";
import {
  Laptop,
  Plus,
  RefreshCw,
  Server,
  Terminal,
  X,
} from "lucide-react";
import {
  clearSshHostCredentials,
  deleteSshHost,
  deleteWslHost,
  listWslDistros,
  setWindowsShell,
  setWslAsHostEnabled,
  startWslHost,
  upsertSshHost,
  upsertWslHost,
} from "../api/bridge";
import type {
  HostOverviewDto,
  HostPoolConfigDto,
  UpsertSshHostRequest,
  WindowsShellAvailability,
  WslProbeReport,
} from "../types/handler";
import {
  AddSshHostModal,
  DEFAULT_SSH_HOST_FORM,
  type SshHostFormState,
} from "./AddSshHostModal";
import { CapsuleSelect } from "./CapsuleSelect";
import { CapsuleSwitch } from "./CapsuleSwitch";

interface HostPoolSidebarSectionProps {
  hosts: HostOverviewDto[];
  loadingHosts: boolean;
  hostPoolCfg: HostPoolConfigDto;
  windowsShells: WindowsShellAvailability[];
  selectedHostId: string;
  onSelectHost: (hostId: string) => void;
  onOpenHostTerminal: (hostId: string) => void;
  onRefreshHosts: () => Promise<void>;
  onHostsUpdated: (hosts: HostOverviewDto[]) => void;
  onHostPoolCfgUpdated: (cfg: HostPoolConfigDto) => void;
  onStatusToast: (msg: string) => void;
}

export const HostPoolSidebarSection: React.FC<HostPoolSidebarSectionProps> = React.memo(({
  hosts,
  loadingHosts,
  hostPoolCfg,
  windowsShells,
  selectedHostId,
  onSelectHost,
  onOpenHostTerminal,
  onRefreshHosts,
  onHostsUpdated,
  onHostPoolCfgUpdated,
  onStatusToast,
}) => {
  const [wslProbe, setWslProbe] = useState<WslProbeReport | null>(null);
  const [loadingWslProbe, setLoadingWslProbe] = useState(false);
  const [showWslModal, setShowWslModal] = useState(false);
  const [selectedDistroName, setSelectedDistroName] = useState("");
  const [wslConnectOnLaunchDraft, setWslConnectOnLaunchDraft] = useState(false);

  // Add/Edit SSH Host Modal
  const [showSshModal, setShowSshModal] = useState(false);
  const [editingHostId, setEditingHostId] = useState<string | null>(null);
  const [editingHasKey, setEditingHasKey] = useState(false);
  const [editingHasPassword, setEditingHasPassword] = useState(false);
  const [savingHost, setSavingHost] = useState(false);
  const [sshForm, setSshForm] = useState<SshHostFormState>({
    ...DEFAULT_SSH_HOST_FORM,
  });

  const localWindowsHosts = useMemo(
    () => hosts.filter((h) => h.kind === "windows_host" || h.id === "host_local"),
    [hosts],
  );
  const wslHosts = useMemo(
    () => hosts.filter((h) => h.kind === "wsl_kali" && h.id !== "host_local"),
    [hosts],
  );
  const sshHosts = useMemo(() => hosts.filter((h) => h.kind === "ssh"), [hosts]);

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

  const handleSwitchWindowsShell = async (shellId: string) => {
    try {
      const updated = await setWindowsShell(shellId);
      onHostsUpdated(updated);
      onHostPoolCfgUpdated({ ...hostPoolCfg, windows_shell: shellId });
      onStatusToast(`默认本地终端 Shell 已切换为 ${shellId}`);
    } catch (err) {
      onStatusToast(`切换本地 Shell 失败: ${String(err)}`);
    }
  };

  const handleToggleWslAsHost = async () => {
    try {
      const next = await setWslAsHostEnabled(!hostPoolCfg.wsl_as_host_enabled);
      onHostPoolCfgUpdated(next);
      onStatusToast(
        next.wsl_as_host_enabled
          ? "已开启「WSL 发行版作为主机」"
          : "已关闭新增 WSL 主机",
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
      onHostsUpdated(updated);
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
      onHostsUpdated(updated);
    } catch (err) {
      onStatusToast(`更新启动时自动连接失败: ${String(err)}`);
    }
  };

  const handleStartWslHost = async (host: HostOverviewDto) => {
    try {
      const updated = await startWslHost(host.id);
      onHostsUpdated(updated);
      onSelectHost(host.id);
      onStatusToast(`WSL 主机 ${host.label} 已启动`);
    } catch (err) {
      onStatusToast(`启动 WSL 主机失败: ${String(err)}`);
    }
  };

  const handleDeleteWslHost = async (host: HostOverviewDto) => {
    try {
      const updated = await deleteWslHost(host.id);
      onHostsUpdated(updated);
      if (selectedHostId === host.id) {
        onSelectHost(updated[0]?.id ?? "host_local");
      }
      onStatusToast(`已移除 WSL 主机 ${host.label}`);
    } catch (err) {
      onStatusToast(`移除 WSL 主机失败: ${String(err)}`);
    }
  };

  const handleDeleteSshHost = async (host: HostOverviewDto) => {
    try {
      const updated = await deleteSshHost(host.id);
      onHostsUpdated(updated);
      if (selectedHostId === host.id) {
        onSelectHost(updated[0]?.id ?? "host_local");
      }
      onStatusToast(`已移除 SSH 主机 ${host.alias}`);
    } catch (err) {
      onStatusToast(`移除 SSH 主机失败: ${String(err)}`);
    }
  };

  const openAddSshModal = () => {
    setEditingHostId(null);
    setEditingHasKey(false);
    setEditingHasPassword(false);
    setSshForm({ ...DEFAULT_SSH_HOST_FORM });
    setShowSshModal(true);
  };

  const openEditSshModal = (host: HostOverviewDto) => {
    setEditingHostId(host.id);
    setEditingHasKey(Boolean(host.has_private_key));
    setEditingHasPassword(Boolean(host.has_password));
    setSshForm({
      alias: host.alias,
      username: host.username || "root",
      host: host.host || "",
      port: host.port || 22,
      auth_method:
        host.auth_method ||
        (host.has_password ? "password" : host.has_private_key ? "private_key" : "agent"),
      private_key: "",
      password: "",
      remember_password: host.remember_password ?? Boolean(host.has_password),
      sync_ssh_config: Boolean(host.sync_ssh_config),
      notes: host.notes || "",
    });
    setShowSshModal(true);
  };

  const handleClearSshCredentials = async () => {
    if (!editingHostId) return;
    try {
      const updated = await clearSshHostCredentials(editingHostId);
      onHostsUpdated(updated);
      setEditingHasKey(false);
      setEditingHasPassword(false);
      setSshForm((prev) => ({
        ...prev,
        auth_method: "agent",
        private_key: "",
        password: "",
        remember_password: false,
      }));
      onStatusToast("已清除该 SSH 主机在系统凭据库中的私钥与密码");
    } catch (err) {
      onStatusToast(`清除 SSH 凭据失败: ${String(err)}`);
    }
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
        auth_method: sshForm.auth_method,
        private_key:
          sshForm.auth_method === "private_key" && sshForm.private_key.trim()
            ? sshForm.private_key
            : null,
        password:
          sshForm.auth_method === "password" && sshForm.password
            ? sshForm.password
            : null,
        remember_password: sshForm.remember_password,
        sync_ssh_config: sshForm.sync_ssh_config,
        notes: sshForm.notes,
      };
      const updated = await upsertSshHost(payload);
      onHostsUpdated(updated);
      const target = updated.find((h) => h.alias === payload.alias && h.kind === "ssh");
      if (target) onSelectHost(target.id);
      setShowSshModal(false);
      onStatusToast(`已保存 SSH 主机 ${payload.alias}`);
    } catch (err) {
      onStatusToast(`保存 SSH 主机失败: ${String(err)}`);
    } finally {
      setSavingHost(false);
    }
  };

  const effectiveShells: WindowsShellAvailability[] =
    windowsShells.length > 0
      ? windowsShells
      : [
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
            installed: true,
            binary_path: null,
            install_hint: "未检测到 Git Bash",
          },
        ];

  return (
    <div className="space-y-4 pb-2">
      {/* Header: 执行主机池 */}
      <div className="px-1.5 pt-1 flex items-center justify-between">
        <div className="flex items-center gap-1.5 text-xs font-semibold text-[var(--text-primary)]">
          <Server className="w-3.5 h-3.5 text-emerald-400" />
          <span>执行主机池</span>
        </div>
        <button
          type="button"
          onClick={() => void onRefreshHosts()}
          className="p-1 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
          title="刷新主机列表"
        >
          <RefreshCw className={`w-3.5 h-3.5 ${loadingHosts ? "animate-spin" : ""}`} />
        </button>
      </div>

      {/* 1. 此电脑 (LOCAL) */}
      <div className="space-y-2">
        <div className="px-1.5 flex items-center justify-between">
          <span className="text-[10.5px] uppercase tracking-wider text-[var(--text-muted)]">
            此电脑（Local）
          </span>
          <span className="inline-flex items-center gap-1 text-[10px] text-emerald-400">
            <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
            在线
          </span>
        </div>

        {localWindowsHosts.map((host) => {
          const active = selectedHostId === host.id;
          return (
            <button
              key={host.id}
              type="button"
              onClick={() => onSelectHost(host.id)}
              className={`w-full text-left px-3 py-2.5 rounded-2xl border outline-none focus:outline-none transition flex items-start gap-2.5 ${
                active
                  ? "bg-[var(--bg-pill-selected)] border-white/[0.08]"
                  : "bg-transparent border-transparent hover:bg-[var(--bg-pill-hover)]"
              }`}
            >
              <Laptop className="w-4 h-4 text-sky-400 mt-0.5 shrink-0" />
              <div className="min-w-0 flex-1 space-y-0.5">
                <div className="flex items-center justify-between gap-1.5">
                  <span className="text-xs font-semibold text-[var(--text-primary)] truncate">
                    {hostPoolCfg.local_hostname || host.label}
                  </span>
                  {host.is_default && (
                    <span className="text-[9.5px] px-1.5 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 shrink-0">
                      默认
                    </span>
                  )}
                </div>
                <div className="text-[10.5px] text-[var(--text-muted)] truncate">
                  {host.os_info || host.status}
                </div>
              </div>
            </button>
          );
        })}

        {/* 默认本地终端 Shell 3-way pill */}
        <div className="space-y-1">
          <div className="text-[10px] text-[var(--text-muted)] px-1.5">
            默认本地终端 Shell
          </div>
          <div className="grid grid-cols-3 gap-0.5 p-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)]">
            {effectiveShells.map((sh) => {
              const isSel = hostPoolCfg.windows_shell === sh.id;
              return (
                <button
                  key={sh.id}
                  type="button"
                  disabled={!sh.installed}
                  title={sh.installed ? sh.binary_path || sh.label : sh.install_hint}
                  onClick={() => void handleSwitchWindowsShell(sh.id)}
                  className={`px-1.5 py-1 rounded-full text-[10px] font-medium truncate transition ${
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

      {/* 2. 服务器 (SSH 主机) */}
      <div className="space-y-1.5">
        <div className="px-1.5 flex items-center justify-between">
          <span className="text-[10.5px] uppercase tracking-wider text-[var(--text-muted)]">
            服务器（SSH 主机）
          </span>
          <button
            type="button"
            onClick={openAddSshModal}
            className="inline-flex items-center gap-0.5 text-[10.5px] text-sky-400 hover:text-sky-300"
          >
            <Plus className="w-3 h-3" /> 添加服务器
          </button>
        </div>

        {sshHosts.length === 0 ? (
          <div className="px-3 py-2.5 rounded-xl border border-dashed border-[var(--border-subtle)] text-[10.5px] text-[var(--text-muted)] leading-relaxed">
            暂未配置 SSH 服务器。点击右上角「+ 添加服务器」。
          </div>
        ) : (
          sshHosts.map((host) => {
            const active = selectedHostId === host.id;
            return (
              <div
                key={host.id}
                onClick={() => onSelectHost(host.id)}
                className={`px-3 py-2.5 rounded-2xl border outline-none transition cursor-pointer space-y-1 ${
                  active
                    ? "bg-[var(--bg-pill-selected)] border-white/[0.08]"
                    : "bg-transparent border-transparent hover:bg-[var(--bg-pill-hover)]"
                }`}
              >
                <div className="flex items-center justify-between gap-1.5">
                  <span className="flex items-center gap-2 min-w-0">
                    <Server className="w-3.5 h-3.5 text-violet-400 shrink-0" />
                    <span className="text-xs font-medium text-[var(--text-primary)] truncate">
                      {host.alias}
                    </span>
                  </span>
                  {host.is_default && (
                    <span className="text-[9.5px] px-1.5 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/30 shrink-0">
                      默认
                    </span>
                  )}
                </div>
                <div className="text-[10px] font-mono text-[var(--text-muted)] truncate pl-5">
                  {host.username}@{host.host}:{host.port || 22}
                  {host.auth_method === "password"
                    ? host.has_password
                      ? " · 密码(已存)"
                      : " · 密码"
                    : host.has_private_key
                      ? " · 私钥"
                      : " · Agent"}
                </div>
                <div className="flex items-center gap-1.5 pt-1 pl-5">
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      onOpenHostTerminal(host.id);
                    }}
                    className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] text-[var(--text-secondary)] hover:text-sky-300"
                  >
                    终端
                  </button>
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      openEditSshModal(host);
                    }}
                    className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] text-[var(--text-secondary)] hover:text-emerald-300"
                  >
                    编辑
                  </button>
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      void handleDeleteSshHost(host);
                    }}
                    className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] text-[var(--text-muted)] hover:text-rose-300"
                  >
                    移除
                  </button>
                </div>
              </div>
            );
          })
        )}
      </div>

      {/* 3. WSL 主机 */}
      <div className="space-y-2">
        <div className="px-1.5 flex items-center justify-between gap-2">
          <span className="text-[10.5px] uppercase tracking-wider text-[var(--text-muted)]">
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
          <div className="px-3 py-2.5 rounded-xl border border-dashed border-[var(--border-subtle)] text-[10.5px] text-[var(--text-muted)]">
            未添加 WSL 发行版。
          </div>
        ) : (
          wslHosts.map((host) => {
            const active = selectedHostId === host.id;
            const running = Boolean(host.is_running);
            return (
              <div
                key={host.id}
                className={`rounded-2xl border outline-none transition p-3 space-y-2.5 ${
                  active
                    ? "bg-[var(--bg-pill-selected)] border-white/[0.08]"
                    : "bg-[var(--bg-card)]/40 border-white/[0.04] hover:bg-[var(--bg-pill-hover)]"
                }`}
              >
                <button
                  type="button"
                  onClick={() => onSelectHost(host.id)}
                  className="w-full text-left flex items-start gap-2"
                >
                  <Terminal className="w-4 h-4 text-emerald-400 mt-0.5 shrink-0" />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center justify-between gap-1.5">
                      <span className="text-xs font-semibold text-[var(--text-primary)] truncate">
                        {host.label}
                      </span>
                      <span
                        className={`inline-flex items-center gap-1 text-[10px] shrink-0 ${
                          running ? "text-emerald-400" : "text-[var(--text-muted)]"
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
                      {host.is_default ? "默认 · " : ""}
                      {host.os_info}
                    </div>
                  </div>
                </button>

                <div className="pt-2 border-t border-[var(--divider-hairline)] space-y-2 text-[10.5px]">
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-[var(--text-secondary)]">启动时自动连接</span>
                    <CapsuleSwitch
                      checked={Boolean(host.connect_on_launch)}
                      onChange={() => void handleToggleWslConnectOnLaunch(host)}
                      title="启动 Handler 时自动连接该 WSL 发行版"
                    />
                  </div>
                  <div className="grid grid-cols-3 gap-1.5">
                    <button
                      type="button"
                      onClick={() => void handleStartWslHost(host)}
                      className="px-2 py-1 rounded-full whitespace-nowrap bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-emerald-400/50 hover:text-emerald-300 transition text-center"
                    >
                      {running ? "已启动" : "启动"}
                    </button>
                    <button
                      type="button"
                      onClick={() => onOpenHostTerminal(host.id)}
                      className="px-2 py-1 rounded-full whitespace-nowrap bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-sky-400/50 hover:text-sky-300 transition text-center"
                    >
                      终端
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleDeleteWslHost(host)}
                      className="px-2 py-1 rounded-full whitespace-nowrap bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-rose-400/50 hover:text-rose-300 transition text-center"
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

      {/* Add / Edit SSH Host Modal */}
      {showSshModal && (
        <AddSshHostModal
          open={showSshModal}
          editingHostId={editingHostId}
          editingHasKey={editingHasKey}
          editingHasPassword={editingHasPassword}
          saving={savingHost}
          form={sshForm}
          onChange={setSshForm}
          onClearCredentials={handleClearSshCredentials}
          onSubmit={handleSaveSshHost}
          onClose={() => setShowSshModal(false)}
        />
      )}

      {/* Add WSL Distro Modal */}
      {showWslModal && (
        <div
          onClick={() => setShowWslModal(false)}
          className="fixed inset-0 z-50 bg-black/65 backdrop-blur-[2px] flex items-center justify-center p-4"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden"
          >
            <div className="px-5 py-4 border-b border-[var(--border-subtle)] flex items-center justify-between">
              <div className="flex items-center gap-2 text-sm font-semibold text-[var(--text-primary)]">
                <Terminal className="w-4 h-4 text-emerald-400" />
                <span>添加 WSL 发行版主机</span>
              </div>
              <button
                type="button"
                onClick={() => setShowWslModal(false)}
                className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <form onSubmit={(e) => void handleAddWslHost(e)} className="p-5 space-y-4 text-xs">
              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <span className="text-[var(--text-secondary)]">选择已安装的 WSL 发行版</span>
                  <button
                    type="button"
                    onClick={() => void refreshWslDistros()}
                    className="inline-flex items-center gap-1 text-[11px] text-sky-400 hover:text-sky-300"
                  >
                    <RefreshCw className={`w-3 h-3 ${loadingWslProbe ? "animate-spin" : ""}`} />
                    重新探测
                  </button>
                </div>
                {wslProbe && wslProbe.distros.length > 0 ? (
                  <CapsuleSelect
                    size="sm"
                    value={selectedDistroName}
                    onChange={setSelectedDistroName}
                    options={wslProbe.distros.map((d) => ({
                      value: d.name,
                      label: `${d.name} (${d.state} · WSL${d.version})`,
                    }))}
                  />
                ) : (
                  <input
                    value={selectedDistroName}
                    onChange={(e) => setSelectedDistroName(e.target.value)}
                    placeholder="如 kali-linux 或 Ubuntu"
                    className="w-full px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
                  />
                )}
              </div>

              <div className="flex items-center justify-between px-3 py-2.5 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)]">
                <span>启动 Handler 时自动连接</span>
                <CapsuleSwitch
                  checked={wslConnectOnLaunchDraft}
                  onChange={() => setWslConnectOnLaunchDraft((v) => !v)}
                />
              </div>

              <div className="flex items-center justify-end gap-2 pt-2">
                <button
                  type="button"
                  onClick={() => setShowWslModal(false)}
                  className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-secondary)]"
                >
                  取消
                </button>
                <button
                  type="submit"
                  className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium"
                >
                  添加主机
                </button>
              </div>
            </form>
          </div>
        </div>
      )}
    </div>
  );
});

HostPoolSidebarSection.displayName = "HostPoolSidebarSection";
