import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  ArrowLeft,
  ArrowRight,
  Box,
  ChevronDown,
  ChevronRight,
  Cpu,
  HardDrive,
  LayoutGrid,
  Loader2,
  RefreshCw,
  Search,
  Settings,
  ShieldCheck,
  Terminal,
} from "lucide-react";
import {
  deleteSshHost,
  deleteWslHost,
  getHostEnvironment,
  getHostTelemetry,
  setDefaultHost,
  setWindowsShell,
  upsertWslHost,
} from "../api/bridge";
import type {
  HostEnvDetailsDto,
  HostOverviewDto,
  HostPoolConfigDto,
  HostTelemetryDto,
  RunRecord,
  WindowsShellAvailability,
} from "../types/handler";
import { CapsuleSelect } from "./CapsuleSelect";
import { CapsuleSwitch } from "./CapsuleSwitch";
import { InteractivePtyTerminal } from "./InteractivePtyTerminal";

export type HostWorkspaceTab = "overview" | "environment" | "terminal" | "settings";

interface HostsViewProps {
  hosts: HostOverviewDto[];
  hostPoolCfg: HostPoolConfigDto;
  windowsShells: WindowsShellAvailability[];
  selectedHostId: string;
  activeTab: HostWorkspaceTab;
  onChangeTab: (tab: HostWorkspaceTab) => void;
  recentRuns: RunRecord[];
  workspacePath: string;
  operatorName: string;
  operatorAvatarUrl?: string | null;
  onSelectHost: (hostId: string) => void;
  onHostsUpdated: (hosts: HostOverviewDto[]) => void;
  onHostPoolCfgUpdated: (cfg: HostPoolConfigDto) => void;
  onStatusToast: (msg: string) => void;
  onHostsChanged?: () => void | Promise<void>;
}

const HOST_TAB_LABELS: Record<HostWorkspaceTab, string> = {
  overview: "概览",
  environment: "环境",
  terminal: "终端",
  settings: "设置",
};

function clampPct(val?: number | null): number {
  if (typeof val !== "number" || Number.isNaN(val)) return 0;
  return Math.max(0, Math.min(100, val));
}

function formatGiBFromMb(mb?: number | null): string {
  if (mb == null || Number.isNaN(mb)) return "--";
  return `${(mb / 1024).toFixed(2)} GiB`;
}

function formatGiB(gb?: number | null): string {
  if (gb == null || Number.isNaN(gb)) return "--";
  return `${gb.toFixed(2)} GiB`;
}

function formatRelativeTime(iso?: string): string {
  if (!iso) return "";
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return iso;
  const diffMin = Math.max(0, Math.floor((Date.now() - t) / 60000));
  if (diffMin < 1) return "刚刚";
  if (diffMin < 60) return `${diffMin} 分钟前`;
  const h = Math.floor(diffMin / 60);
  if (h < 24) return `${h} 小时前`;
  return `${Math.floor(h / 24)} 天前`;
}

interface WaveformSample {
  ts_ms: number;
  value: number;
  detail?: string;
}

function formatClockTime(tsMs: number): string {
  const d = new Date(tsMs);
  const hh = String(d.getHours()).padStart(2, "0");
  const mm = String(d.getMinutes()).padStart(2, "0");
  const ss = String(d.getSeconds()).padStart(2, "0");
  return `${hh}:${mm}:${ss}`;
}

function buildCatmullRomPath(coords: Array<[number, number]>): string {
  if (coords.length === 0) return "";
  if (coords.length === 1) return `M${coords[0][0].toFixed(1)},${coords[0][1].toFixed(1)}`;
  let d = `M${coords[0][0].toFixed(1)},${coords[0][1].toFixed(1)}`;
  for (let i = 0; i < coords.length - 1; i++) {
    const p0 = coords[Math.max(0, i - 1)];
    const p1 = coords[i];
    const p2 = coords[i + 1];
    const p3 = coords[Math.min(coords.length - 1, i + 2)];
    const cp1x = p1[0] + (p2[0] - p0[0]) / 6;
    const cp1y = p1[1] + (p2[1] - p0[1]) / 6;
    const cp2x = p2[0] - (p3[0] - p1[0]) / 6;
    const cp2y = p2[1] - (p3[1] - p1[1]) / 6;
    d += ` C${cp1x.toFixed(1)},${cp1y.toFixed(1)} ${cp2x.toFixed(1)},${cp2y.toFixed(1)} ${p2[0].toFixed(1)},${p2[1].toFixed(1)}`;
  }
  return d;
}

function formatIoRate(kbs?: number | null): string {
  if (kbs == null || Number.isNaN(kbs) || kbs < 0) return "0 KB/s";
  if (kbs >= 1024 * 1024) return `${(kbs / (1024 * 1024)).toFixed(2)} GB/s`;
  if (kbs >= 1024) return `${(kbs / 1024).toFixed(2)} MB/s`;
  return `${kbs.toFixed(kbs < 10 ? 1 : 0)} KB/s`;
}

const RealtimeWaveformChart: React.FC<{
  samples: WaveformSample[];
  strokeColor: string;
  gradientId: string;
  scaleMode?: "full" | "dynamic" | "tight";
  clampTo100?: boolean;
  formatValue?: (val: number) => string;
}> = React.memo(
  ({
    samples,
    strokeColor,
    gradientId,
    scaleMode = "full",
    clampTo100 = true,
    formatValue,
  }) => {
    const [hoverIdx, setHoverIdx] = useState<number | null>(null);
    const now = Date.now();
    const normalized: WaveformSample[] =
      samples.length >= 2
        ? samples
        : [
            {
              ts_ms: (samples[0]?.ts_ms ?? now) - 2000,
              value: samples[0]?.value ?? 0,
              detail: samples[0]?.detail,
            },
            samples[0] ?? { ts_ms: now, value: 0 },
          ];

    const w = 260;
    const h = 68;
    const padTop = 8;
    const padBottom = 6;
    const plotH = h - padTop - padBottom;

    const sanitize = (v: number) => {
      if (typeof v !== "number" || Number.isNaN(v)) return 0;
      return clampTo100 ? clampPct(v) : Math.max(0, v);
    };

    const vals = normalized.map((s) => sanitize(s.value));
    const dataMax = Math.max(...vals);
    const dataMin = Math.min(...vals);

    let minVal = 0;
    let maxVal = 100;
    if (scaleMode === "tight") {
      // Adaptive tight zoom around live memory/metric micro-fluctuations so 0.2%-2% shifts
      // render as a clear, smooth real-time curve instead of a flat horizontal line.
      const spread = dataMax - dataMin;
      const halfWindow = Math.max(0.45, spread * 0.65);
      const center = (dataMax + dataMin) / 2;
      minVal = Math.max(0, center - halfWindow);
      maxVal = clampTo100 ? Math.min(100, center + halfWindow) : center + halfWindow;
      if (maxVal - minVal < 0.8) {
        maxVal = clampTo100 ? Math.min(100, minVal + 0.8) : minVal + 0.8;
      }
    } else if (scaleMode === "dynamic") {
      if (clampTo100) {
        maxVal = Math.min(100, Math.max(15, Math.ceil((dataMax * 1.25) / 5) * 5));
        minVal = 0;
      } else {
        // Throughput (KB/s): auto-scale smoothly from 0 to nice ceiling
        const ceilBase = Math.max(16, dataMax * 1.25);
        const mag = Math.pow(10, Math.floor(Math.log10(ceilBase)));
        maxVal = Math.ceil(ceilBase / mag) * mag;
        minVal = 0;
      }
    }
    const span = Math.max(0.001, maxVal - minVal);

    const coords: Array<[number, number]> = normalized.map((s, idx) => {
      const x = (idx / Math.max(1, normalized.length - 1)) * w;
      const normY = (sanitize(s.value) - minVal) / span;
      const y = padTop + (1 - Math.max(0, Math.min(1, normY))) * plotH;
      return [x, y];
    });

    const lineD = buildCatmullRomPath(coords);
    const areaD = `${lineD} L${w},${h} L0,${h} Z`;
    const gridFractions = [0.25, 0.5, 0.75];
    const fmt = formatValue ?? ((v: number) => `${v.toFixed(1)}%`);

    const activePoint =
      hoverIdx != null && hoverIdx >= 0 && hoverIdx < normalized.length
        ? {
            sample: normalized[hoverIdx],
            x: coords[hoverIdx][0],
            y: coords[hoverIdx][1],
          }
        : null;

    const handleMouseMove = (e: React.MouseEvent<SVGSVGElement>) => {
      const rect = e.currentTarget.getBoundingClientRect();
      if (rect.width <= 0) return;
      const relX = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
      const idx = Math.round(relX * (normalized.length - 1));
      setHoverIdx(idx);
    };

    return (
      <div className="relative select-none">
        <svg
          viewBox={`0 0 ${w} ${h}`}
          preserveAspectRatio="none"
          className="w-full h-[68px] block overflow-visible cursor-crosshair"
          onMouseMove={handleMouseMove}
          onMouseLeave={() => setHoverIdx(null)}
        >
          <defs>
            <linearGradient id={gradientId} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stopColor={strokeColor} stopOpacity="0.28" />
              <stop offset="100%" stopColor={strokeColor} stopOpacity="0.01" />
            </linearGradient>
          </defs>

          {/* 3 faint horizontal gridlines */}
          {gridFractions.map((frac) => {
            const gy = padTop + frac * plotH;
            return (
              <line
                key={frac}
                x1={0}
                y1={gy}
                x2={w}
                y2={gy}
                stroke="currentColor"
                strokeOpacity={0.08}
                strokeWidth={0.8}
                strokeDasharray="3 3"
              />
            );
          })}

          <path d={areaD} fill={`url(#${gradientId})`} />
          <path
            d={lineD}
            fill="none"
            stroke={strokeColor}
            strokeWidth={1.7}
            strokeLinecap="round"
            strokeLinejoin="round"
          />

          {/* Hover vertical crosshair & glowing node */}
          {activePoint && (
            <>
              <line
                x1={activePoint.x}
                y1={0}
                x2={activePoint.x}
                y2={h}
                stroke={strokeColor}
                strokeOpacity={0.55}
                strokeWidth={1}
                strokeDasharray="2 2"
              />
              <circle
                cx={activePoint.x}
                cy={activePoint.y}
                r={3.2}
                fill={strokeColor}
                stroke="var(--bg-card)"
                strokeWidth={1.5}
              />
            </>
          )}
        </svg>

        {/* Faint Y-axis scale range hints */}
        {scaleMode !== "full" && (
          <>
            <span className="pointer-events-none absolute top-0 right-0 text-[9px] font-mono text-[var(--text-muted)]/60 leading-none">
              {fmt(maxVal)}
            </span>
            {scaleMode === "tight" && (
              <span className="pointer-events-none absolute bottom-0 right-0 text-[9px] font-mono text-[var(--text-muted)]/60 leading-none">
                {fmt(minVal)}
              </span>
            )}
          </>
        )}

        {activePoint && (
          <div
            className="pointer-events-none absolute -top-7 z-20 px-2 py-0.5 rounded-md bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-md text-[10px] font-mono text-[var(--text-primary)] whitespace-nowrap"
            style={{
              left: `${Math.max(14, Math.min(84, (activePoint.x / w) * 100))}%`,
              transform: "translateX(-50%)",
            }}
          >
            <span className="text-[var(--text-muted)] mr-1.5">
              {formatClockTime(activePoint.sample.ts_ms)}
            </span>
            <span className="font-semibold">{fmt(activePoint.sample.value)}</span>
            {activePoint.sample.detail ? (
              <span className="text-[var(--text-muted)] ml-1">· {activePoint.sample.detail}</span>
            ) : null}
          </div>
        )}
      </div>
    );
  },
);

RealtimeWaveformChart.displayName = "RealtimeWaveformChart";

export const HostsView: React.FC<HostsViewProps> = ({
  hosts,
  hostPoolCfg,
  windowsShells,
  selectedHostId,
  activeTab,
  onChangeTab,
  recentRuns,
  workspacePath,
  operatorName,
  operatorAvatarUrl,
  onSelectHost,
  onHostsUpdated,
  onHostPoolCfgUpdated,
  onStatusToast,
  onHostsChanged,
}) => {
  const [telemetry, setTelemetry] = useState<HostTelemetryDto | null>(null);
  const [loadingTelemetry, setLoadingTelemetry] = useState(false);
  const [cpuHistory, setCpuHistory] = useState<Record<string, WaveformSample[]>>({});
  const [memHistory, setMemHistory] = useState<Record<string, WaveformSample[]>>({});
  const [diskHistory, setDiskHistory] = useState<Record<string, WaveformSample[]>>({});

  // Environment tab cache per hostId
  const [envByHost, setEnvByHost] = useState<Record<string, HostEnvDetailsDto>>({});
  const [loadingEnv, setLoadingEnv] = useState(false);
  const [toolchainsOpen, setToolchainsOpen] = useState(true);
  const [secToolsOpen, setSecToolsOpen] = useState(true);
  const [pythonOpen, setPythonOpen] = useState(true);
  const [pythonQuery, setPythonQuery] = useState("");
  const [npmOpen, setNpmOpen] = useState(true);

  // Per-host custom display name & teammate permission (persisted in localStorage, Figures 2 & 3)
  const [hostDisplayNames, setHostDisplayNames] = useState<Record<string, string>>(() => {
    try {
      const raw = window.localStorage.getItem("handler.hosts.displayNames.v1");
      return raw ? (JSON.parse(raw) as Record<string, string>) : {};
    } catch {
      return {};
    }
  });
  const [hostTeammatePerms, setHostTeammatePerms] = useState<
    Record<string, "self_only" | "can_dispatch" | "full_control">
  >(() => {
    try {
      const raw = window.localStorage.getItem("handler.hosts.teammatePerms.v1");
      return raw
        ? (JSON.parse(raw) as Record<string, "self_only" | "can_dispatch" | "full_control">)
        : {};
    } catch {
      return {};
    }
  });

  // Breadcrumb back/forward history across Host tabs
  const [tabHistory, setTabHistory] = useState<HostWorkspaceTab[]>([activeTab]);
  const [tabHistoryIdx, setTabHistoryIdx] = useState(0);
  const tabHistoryRef = useRef({ list: tabHistory, idx: tabHistoryIdx });
  tabHistoryRef.current = { list: tabHistory, idx: tabHistoryIdx };

  const selectedHost = useMemo(
    () => hosts.find((h) => h.id === selectedHostId) ?? hosts[0] ?? null,
    [hosts, selectedHostId],
  );
  const activeHostId = selectedHost?.id ?? "host_local";
  const baseHostName =
    selectedHost?.kind === "windows_host" || selectedHost?.id === "host_local"
      ? hostPoolCfg.local_hostname || selectedHost?.label || "此电脑"
      : selectedHost?.label || selectedHost?.alias || activeHostId;
  const displayHostName = hostDisplayNames[activeHostId]?.trim() || baseHostName;
  const currentTeammatePerm = hostTeammatePerms[activeHostId] ?? "self_only";

  const handleUpdateDisplayName = (val: string) => {
    setHostDisplayNames((prev) => {
      const next = { ...prev, [activeHostId]: val };
      try {
        window.localStorage.setItem("handler.hosts.displayNames.v1", JSON.stringify(next));
      } catch {
        // ignore storage errors
      }
      return next;
    });
  };

  const handleUpdateTeammatePerm = (perm: "self_only" | "can_dispatch" | "full_control") => {
    setHostTeammatePerms((prev) => {
      const next = { ...prev, [activeHostId]: perm };
      try {
        window.localStorage.setItem("handler.hosts.teammatePerms.v1", JSON.stringify(next));
      } catch {
        // ignore storage errors
      }
      return next;
    });
    const labels = {
      self_only: "仅自己",
      can_dispatch: "可派任务",
      full_control: "完全控制",
    };
    onStatusToast(`已将 ${displayHostName} 队友权限设为「${labels[perm]}」`);
  };

  const navigateTab = useCallback(
    (next: HostWorkspaceTab) => {
      if (next === activeTab) return;
      const cur = tabHistoryRef.current;
      const truncated = cur.list.slice(0, cur.idx + 1);
      truncated.push(next);
      setTabHistory(truncated);
      setTabHistoryIdx(truncated.length - 1);
      onChangeTab(next);
    },
    [activeTab, onChangeTab],
  );

  const canGoBack = tabHistoryIdx > 0;
  const canGoForward = tabHistoryIdx < tabHistory.length - 1;

  const goBack = () => {
    if (!canGoBack) return;
    const nextIdx = tabHistoryIdx - 1;
    setTabHistoryIdx(nextIdx);
    onChangeTab(tabHistory[nextIdx]);
  };

  const goForward = () => {
    if (!canGoForward) return;
    const nextIdx = tabHistoryIdx + 1;
    setTabHistoryIdx(nextIdx);
    onChangeTab(tabHistory[nextIdx]);
  };

  const refreshTelemetry = useCallback(async (hostId: string, silent = false) => {
    if (!hostId) return;
    if (!silent) setLoadingTelemetry(true);
    try {
      const res = await getHostTelemetry(hostId);
      setTelemetry(res);
      const nowMs = Date.now();
      const cpuVal = clampPct(res.cpu_percent);
      const memVal =
        res.mem_used_mb != null && res.mem_total_mb != null && res.mem_total_mb > 0
          ? clampPct((res.mem_used_mb / res.mem_total_mb) * 100)
          : 0;
      const diskVal =
        res.disk_used_gb != null && res.disk_total_gb != null && res.disk_total_gb > 0
          ? clampPct((res.disk_used_gb / res.disk_total_gb) * 100)
          : 0;

      const diskIoVal = Math.max(0, res.disk_io_kbs ?? 0);

      if (Array.isArray(res.history) && res.history.length > 0) {
        setCpuHistory((prev) => ({
          ...prev,
          [hostId]: res.history!.map((p) => ({
            ts_ms: p.ts_ms,
            value: clampPct(p.cpu_percent),
          })),
        }));
        setMemHistory((prev) => ({
          ...prev,
          [hostId]: res.history!.map((p) => ({
            ts_ms: p.ts_ms,
            value: clampPct(p.mem_percent),
            detail: formatGiBFromMb(p.mem_used_mb),
          })),
        }));
        setDiskHistory((prev) => ({
          ...prev,
          [hostId]: res.history!.map((p) => ({
            ts_ms: p.ts_ms,
            value: Math.max(0, p.disk_io_kbs ?? 0),
            detail: `已用 ${formatGiB(p.disk_used_gb)} (${clampPct(p.disk_percent).toFixed(1)}%)`,
          })),
        }));
      } else {
        setCpuHistory((prev) => {
          const arr = prev[hostId] ?? [];
          return { ...prev, [hostId]: [...arr.slice(-59), { ts_ms: nowMs, value: cpuVal }] };
        });
        setMemHistory((prev) => {
          const arr = prev[hostId] ?? [];
          return {
            ...prev,
            [hostId]: [
              ...arr.slice(-59),
              { ts_ms: nowMs, value: memVal, detail: formatGiBFromMb(res.mem_used_mb) },
            ],
          };
        });
        setDiskHistory((prev) => {
          const arr = prev[hostId] ?? [];
          return {
            ...prev,
            [hostId]: [
              ...arr.slice(-59),
              {
                ts_ms: nowMs,
                value: diskIoVal,
                detail: `已用 ${formatGiB(res.disk_used_gb)} (${diskVal.toFixed(1)}%)`,
              },
            ],
          };
        });
      }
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
      if (!silent) setLoadingTelemetry(false);
    }
  }, []);

  const refreshEnvironment = useCallback(
    async (hostId: string, force = false) => {
      if (!hostId) return;
      if (!force && envByHost[hostId]) return;
      setLoadingEnv(true);
      try {
        const res = await getHostEnvironment(hostId, force);
        setEnvByHost((prev) => ({ ...prev, [hostId]: res }));
      } catch (err) {
        onStatusToast(`读取主机环境失败: ${String(err)}`);
      } finally {
        setLoadingEnv(false);
      }
    },
    [envByHost, onStatusToast],
  );

  // Live telemetry polling ONLY while on "overview" tab (0% idle CPU on other tabs!)
  useEffect(() => {
    if (!activeHostId) return;
    if (activeTab === "overview") {
      void refreshTelemetry(activeHostId);
      const timer = window.setInterval(() => {
        void refreshTelemetry(activeHostId, true);
      }, 2000);
      return () => window.clearInterval(timer);
    }
    if (activeTab === "environment") {
      void refreshEnvironment(activeHostId, false);
    }
  }, [activeHostId, activeTab, refreshTelemetry, refreshEnvironment]);

  const handleSetDefault = async () => {
    if (!selectedHost) return;
    try {
      const updated = await setDefaultHost(selectedHost.id);
      onHostsUpdated(updated);
      void onHostsChanged?.();
      onStatusToast(`已将 ${displayHostName} 设为默认执行主机`);
    } catch (err) {
      onStatusToast(`设置默认主机失败: ${String(err)}`);
    }
  };

  const handleSwitchWindowsShell = async (shellId: string) => {
    try {
      const updated = await setWindowsShell(shellId);
      onHostsUpdated(updated);
      onHostPoolCfgUpdated({ ...hostPoolCfg, windows_shell: shellId });
      void onHostsChanged?.();
      onStatusToast(`默认本地终端 Shell 已切换为 ${shellId}`);
    } catch (err) {
      onStatusToast(`切换本地 Shell 失败: ${String(err)}`);
    }
  };

  const handleToggleWslAutoConnect = async () => {
    if (!selectedHost?.distro_name) return;
    try {
      const updated = await upsertWslHost({
        distro_name: selectedHost.distro_name,
        connect_on_launch: !selectedHost.connect_on_launch,
        enabled: selectedHost.enabled ?? true,
      });
      onHostsUpdated(updated);
    } catch (err) {
      onStatusToast(`更新启动时自动连接失败: ${String(err)}`);
    }
  };

  const handleRemoveHost = async () => {
    if (!selectedHost || selectedHost.id === "host_local") return;
    try {
      const updated =
        selectedHost.kind === "ssh"
          ? await deleteSshHost(selectedHost.id)
          : await deleteWslHost(selectedHost.id);
      onHostsUpdated(updated);
      onSelectHost(updated[0]?.id ?? "host_local");
      void onHostsChanged?.();
      onStatusToast(`已移除主机 ${displayHostName}`);
    } catch (err) {
      onStatusToast(`移除主机失败: ${String(err)}`);
    }
  };

  const cpuPct = clampPct(telemetry?.cpu_percent);
  const memPct =
    telemetry?.mem_used_mb != null &&
    telemetry?.mem_total_mb != null &&
    telemetry.mem_total_mb > 0
      ? clampPct((telemetry.mem_used_mb / telemetry.mem_total_mb) * 100)
      : 0;
  const diskPct =
    telemetry?.disk_used_gb != null &&
    telemetry?.disk_total_gb != null &&
    telemetry.disk_total_gb > 0
      ? clampPct((telemetry.disk_used_gb / telemetry.disk_total_gb) * 100)
      : 0;

  const envData = envByHost[activeHostId] ?? null;
  const pythonPackages = envData?.python_packages ?? [];

  const cpuCountHint =
    typeof navigator !== "undefined" && navigator.hardwareConcurrency
      ? `${navigator.hardwareConcurrency} CPU`
      : "CPU";
  const ramSpecHint =
    telemetry?.mem_total_mb != null
      ? `${Math.round(telemetry.mem_total_mb / 1024)} GB RAM`
      : "-- RAM";

  const subTabs: Array<{ id: HostWorkspaceTab; label: string; icon: React.ReactNode }> = [
    { id: "overview", label: "概览", icon: <LayoutGrid className="w-3.5 h-3.5" /> },
    { id: "environment", label: "环境", icon: <Box className="w-3.5 h-3.5" /> },
    { id: "terminal", label: "终端", icon: <Terminal className="w-3.5 h-3.5" /> },
    { id: "settings", label: "设置", icon: <Settings className="w-3.5 h-3.5" /> },
  ];

  return (
    <div className="flex-1 flex flex-col h-full min-h-0 overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* Top Breadcrumb Header (ClawsGO Figure 11/13/14/15) */}
      <div className="h-11 px-4 border-b border-[var(--border-subtle)] flex items-center justify-between gap-3 shrink-0">
        <div className="flex items-center gap-2 text-xs min-w-0">
          <div className="flex items-center gap-1 shrink-0">
            <button
              type="button"
              disabled={!canGoBack}
              onClick={goBack}
              className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] disabled:opacity-35 transition"
              title="后退"
            >
              <ArrowLeft className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              disabled={!canGoForward}
              onClick={goForward}
              className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] disabled:opacity-35 transition"
              title="前进"
            >
              <ArrowRight className="w-3.5 h-3.5" />
            </button>
          </div>
          <span className="text-[var(--text-secondary)] truncate">{displayHostName}</span>
          <span className="text-[var(--text-muted)]">&gt;</span>
          <span className="font-semibold text-[var(--text-primary)] shrink-0">
            {HOST_TAB_LABELS[activeTab]}
          </span>
        </div>

        <div className="flex items-center gap-2 text-[11px] shrink-0">
          <span
            className={`inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full border ${
              telemetry?.connected ?? selectedHost?.is_running ?? true
                ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-300"
                : "bg-zinc-500/10 border-zinc-500/30 text-zinc-400"
            }`}
          >
            <span
              className={`w-1.5 h-1.5 rounded-full ${
                telemetry?.connected ?? selectedHost?.is_running ?? true
                  ? "bg-emerald-400"
                  : "bg-zinc-500"
              }`}
            />
            <span>{selectedHost?.kind === "ssh" ? "SSH" : selectedHost?.kind === "wsl_kali" ? "WSL2" : "Local"}</span>
            {telemetry?.latency_ms != null && (
              <span className="font-mono opacity-80">{telemetry.latency_ms}ms</span>
            )}
          </span>
        </div>
      </div>

      {/* Main Split: Left Narrow Sub-Nav (这台主机: 概览 / 环境 / 终端 / 设置) + Right Content */}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        <nav className="w-44 shrink-0 border-r border-[var(--border-subtle)] p-3 space-y-1.5">
          <div className="px-2.5 pt-1 pb-1 text-[11px] font-medium text-[var(--text-muted)]">
            这台主机
          </div>
          {subTabs.map((t) => {
            const active = activeTab === t.id;
            return (
              <button
                key={t.id}
                type="button"
                onClick={() => navigateTab(t.id)}
                className={`w-full flex items-center gap-2.5 px-3 py-2 rounded-full text-xs font-medium transition ${
                  active
                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] border border-[var(--border-strong)]"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]/60 border border-transparent"
                }`}
              >
                {t.icon}
                <span>{t.label}</span>
              </button>
            );
          })}
        </nav>

        {/* Right Host Content Canvas */}
        <section className="flex-1 min-w-0 min-h-0 flex flex-col overflow-hidden">
          {/* 1. 概览 (Figure 11) */}
          {activeTab === "overview" && (
            <div className="flex-1 overflow-y-auto px-7 py-6">
              <div className="max-w-4xl space-y-5">
                <div className="flex items-center justify-between gap-3">
                  <h2 className="text-base font-semibold text-[var(--text-primary)]">概览</h2>
                  <button
                    type="button"
                    onClick={() => void refreshTelemetry(activeHostId)}
                    className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium hover:opacity-90 transition"
                  >
                    <RefreshCw className={`w-3.5 h-3.5 ${loadingTelemetry ? "animate-spin" : ""}`} />
                    <span>刷新</span>
                  </button>
                </div>

                {/* 3 Live Telemetry Cards with Catmull-Rom Real-Time Waveforms */}
                <div className="grid grid-cols-1 md:grid-cols-3 gap-3.5">
                  {/* CPU */}
                  <div className="p-4 rounded-2xl bg-[var(--bg-card)]/80 border border-[var(--border-subtle)] space-y-2.5">
                    <div className="flex items-center justify-between text-[11px] text-[var(--text-muted)]">
                      <span className="inline-flex items-center gap-1.5">
                        <Cpu className="w-3.5 h-3.5 text-sky-400" />
                        <span>CPU</span>
                      </span>
                      <span className="font-mono">{cpuCountHint}</span>
                    </div>
                    <div className="text-2xl font-bold font-mono tracking-tight">
                      {telemetry?.cpu_percent != null ? `${cpuPct.toFixed(1)}%` : "--"}
                    </div>
                    <RealtimeWaveformChart
                      samples={cpuHistory[activeHostId] ?? [{ ts_ms: Date.now(), value: cpuPct }]}
                      strokeColor="#38bdf8"
                      gradientId={`cpu-grad-${activeHostId}`}
                      scaleMode="dynamic"
                    />
                  </div>

                  {/* Memory */}
                  <div className="p-4 rounded-2xl bg-[var(--bg-card)]/80 border border-[var(--border-subtle)] space-y-2.5">
                    <div className="flex items-center justify-between text-[11px] text-[var(--text-muted)]">
                      <span className="inline-flex items-center gap-1.5">
                        <Activity className="w-3.5 h-3.5 text-emerald-400" />
                        <span>内存</span>
                      </span>
                      <span className="font-mono">
                        共 {formatGiBFromMb(telemetry?.mem_total_mb)}
                      </span>
                    </div>
                    <div className="flex items-baseline justify-between gap-2">
                      <div className="text-2xl font-bold font-mono tracking-tight">
                        {formatGiBFromMb(telemetry?.mem_used_mb)}
                      </div>
                      <span className="text-[11px] font-mono text-[var(--text-muted)]">
                        {memPct.toFixed(1)}%
                      </span>
                    </div>
                    <div className="h-1.5 rounded-full bg-[var(--bg-canvas)] overflow-hidden">
                      <div
                        className="h-full rounded-full bg-emerald-400 transition-all duration-300"
                        style={{ width: `${Math.max(2, memPct)}%` }}
                      />
                    </div>
                    <RealtimeWaveformChart
                      samples={
                        memHistory[activeHostId] ?? [
                          { ts_ms: Date.now(), value: memPct, detail: formatGiBFromMb(telemetry?.mem_used_mb) },
                        ]
                      }
                      strokeColor="#34d399"
                      gradientId={`mem-grad-${activeHostId}`}
                      scaleMode="tight"
                    />
                  </div>

                  {/* Disk */}
                  <div className="p-4 rounded-2xl bg-[var(--bg-card)]/80 border border-[var(--border-subtle)] space-y-2.5">
                    <div className="flex items-center justify-between text-[11px] text-[var(--text-muted)]">
                      <span className="inline-flex items-center gap-1.5">
                        <HardDrive className="w-3.5 h-3.5 text-amber-400" />
                        <span>磁盘</span>
                      </span>
                      <span className="font-mono">
                        共 {formatGiB(telemetry?.disk_total_gb)}
                      </span>
                    </div>
                    <div className="flex items-baseline justify-between gap-2">
                      <div className="text-2xl font-bold font-mono tracking-tight">
                        {formatGiB(telemetry?.disk_used_gb)}
                      </div>
                      <span className="text-[11px] font-mono text-[var(--text-muted)]">
                        {diskPct.toFixed(1)}% ·{" "}
                        <span className="text-amber-300/90">
                          {formatIoRate(telemetry?.disk_io_kbs ?? 0)}
                        </span>
                      </span>
                    </div>
                    <div className="h-1.5 rounded-full bg-[var(--bg-canvas)] overflow-hidden">
                      <div
                        className="h-full rounded-full bg-amber-400 transition-all duration-300"
                        style={{ width: `${Math.max(2, diskPct)}%` }}
                      />
                    </div>
                    <RealtimeWaveformChart
                      samples={
                        diskHistory[activeHostId] ?? [
                          {
                            ts_ms: Date.now(),
                            value: Math.max(0, telemetry?.disk_io_kbs ?? 0),
                            detail: `已用 ${formatGiB(telemetry?.disk_used_gb)} (${diskPct.toFixed(1)}%)`,
                          },
                        ]
                      }
                      strokeColor="#fbbf24"
                      gradientId={`disk-grad-${activeHostId}`}
                      scaleMode="dynamic"
                      clampTo100={false}
                      formatValue={formatIoRate}
                    />
                  </div>
                </div>

                {/* Recent Activity Card */}
                <div className="p-4 rounded-2xl bg-[var(--bg-card)]/80 border border-[var(--border-subtle)] space-y-3">
                  <div className="flex items-center gap-2 text-xs font-medium text-[var(--text-secondary)]">
                    <Activity className="w-3.5 h-3.5 text-[var(--text-muted)]" />
                    <span>最近活动</span>
                  </div>
                  {recentRuns.length === 0 ? (
                    <div className="text-xs text-[var(--text-muted)] py-2">
                      暂无最近执行记录。发起任务后将在此展示活动时间线。
                    </div>
                  ) : (
                    <div className="space-y-2">
                      {recentRuns.slice(0, 5).map((r) => (
                        <div
                          key={r.id}
                          className="flex items-center justify-between gap-3 text-xs py-1"
                        >
                          <div className="flex items-center gap-2.5 min-w-0">
                            {operatorAvatarUrl ? (
                              <img
                                src={operatorAvatarUrl}
                                alt={operatorName || "Operator"}
                                className="w-5 h-5 rounded-full object-cover border border-[var(--border-strong)] shrink-0"
                              />
                            ) : (
                              <span className="w-5 h-5 rounded-full bg-emerald-500/15 border border-emerald-500/30 text-emerald-300 text-[10px] font-bold flex items-center justify-center shrink-0">
                                {(operatorName || "O").slice(0, 1).toUpperCase()}
                              </span>
                            )}
                            <span className="font-medium text-[var(--text-primary)] shrink-0">
                              {operatorName || "Operator"}
                            </span>
                            <span className="text-[var(--text-muted)]">·</span>
                            <span className="text-[var(--text-secondary)] truncate">
                              {r.title || r.goal || r.target}
                            </span>
                          </div>
                          <span className="text-[11px] text-[var(--text-muted)] shrink-0">
                            {formatRelativeTime(r.created_at)}
                          </span>
                        </div>
                      ))}
                    </div>
                  )}
                </div>

                {/* Host Metadata Specs Card */}
                <div className="p-5 rounded-2xl bg-[var(--bg-card)]/80 border border-[var(--border-subtle)] grid grid-cols-1 sm:grid-cols-2 gap-y-4 gap-x-8 text-xs">
                  <div className="space-y-1">
                    <div className="text-[11px] text-[var(--text-muted)]">规格</div>
                    <div className="font-semibold text-[var(--text-primary)]">
                      {cpuCountHint} · {ramSpecHint}
                    </div>
                  </div>
                  <div className="space-y-1">
                    <div className="text-[11px] text-[var(--text-muted)]">工作目录</div>
                    <div className="font-semibold font-mono text-[var(--text-primary)] truncate" title={workspacePath || "默认工作区"}>
                      {workspacePath || "默认工作区"}
                    </div>
                  </div>
                  <div className="space-y-1">
                    <div className="text-[11px] text-[var(--text-muted)]">系统 / 执行通道</div>
                    <div className="font-semibold text-[var(--text-primary)] truncate">
                      {telemetry?.os_info && telemetry.os_info !== "unknown"
                        ? telemetry.os_info
                        : selectedHost?.os_info || displayHostName}
                    </div>
                  </div>
                  <div className="space-y-1">
                    <div className="text-[11px] text-[var(--text-muted)]">运行时长</div>
                    <div className="font-semibold text-[var(--text-primary)]">
                      {telemetry?.uptime && telemetry.uptime !== "unknown"
                        ? telemetry.uptime
                        : "运行中"}
                    </div>
                  </div>
                </div>
              </div>
            </div>
          )}

          {/* 2. 环境 (Figure 13) */}
          {activeTab === "environment" && (
            <div className="flex-1 overflow-y-auto px-7 py-6">
              <div className="max-w-4xl space-y-4">
                <div className="flex items-center justify-between gap-3">
                  <h2 className="text-base font-semibold text-[var(--text-primary)]">环境</h2>
                  <button
                    type="button"
                    disabled={loadingEnv}
                    onClick={() => void refreshEnvironment(activeHostId, true)}
                    className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs text-[var(--text-primary)] transition"
                  >
                    <RefreshCw className={`w-3.5 h-3.5 ${loadingEnv ? "animate-spin" : ""}`} />
                    <span>{loadingEnv ? "探测中..." : "刷新环境"}</span>
                  </button>
                </div>

                {loadingEnv && !envData ? (
                  <div className="p-8 rounded-2xl bg-[var(--bg-card)]/70 border border-[var(--border-subtle)] flex items-center justify-center gap-2 text-xs text-[var(--text-muted)]">
                    <Loader2 className="w-4 h-4 animate-spin" />
                    <span>正在探测主机系统、工具链与依赖包...</span>
                  </div>
                ) : (
                  <>
                    {/* System / Kernel / Arch / OpenSSL Summary Card */}
                    <div className="p-5 rounded-2xl bg-[var(--bg-card)]/80 border border-[var(--border-subtle)] grid grid-cols-1 sm:grid-cols-3 gap-4 text-xs">
                      <div className="space-y-1 min-w-0">
                        <div className="text-[11px] text-[var(--text-muted)]">系统</div>
                        <div className="font-semibold text-[var(--text-primary)] truncate" title={envData?.system}>
                          {envData?.system || selectedHost?.os_info || "--"}
                        </div>
                      </div>
                      <div className="space-y-1 min-w-0">
                        <div className="text-[11px] text-[var(--text-muted)]">内核</div>
                        <div className="font-semibold font-mono text-[var(--text-primary)] truncate" title={envData?.kernel}>
                          {envData?.kernel || "--"}
                        </div>
                      </div>
                      <div className="space-y-1 min-w-0">
                        <div className="text-[11px] text-[var(--text-muted)]">架构</div>
                        <div className="font-semibold font-mono text-[var(--text-primary)]">
                          {envData?.arch || "--"}
                        </div>
                      </div>
                      <div className="space-y-1 min-w-0">
                        <div className="text-[11px] text-[var(--text-muted)]">OpenSSL</div>
                        <div className="font-semibold font-mono text-[var(--text-primary)]">
                          {envData?.openssl || "--"}
                        </div>
                      </div>
                    </div>

                    {/* Toolchains Accordion */}
                    <div className="rounded-2xl bg-[var(--bg-card)]/80 border border-[var(--border-subtle)] overflow-hidden">
                      <button
                        type="button"
                        onClick={() => setToolchainsOpen((v) => !v)}
                        className="w-full px-5 py-3.5 flex items-center justify-between text-xs font-semibold text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
                      >
                        <span>工具链</span>
                        <span className="inline-flex items-center gap-1.5 font-mono text-[var(--text-muted)]">
                          <span>{envData?.toolchains.length ?? 0}</span>
                          {toolchainsOpen ? <ChevronDown className="w-3.5 h-3.5" /> : <ChevronRight className="w-3.5 h-3.5" />}
                        </span>
                      </button>
                      {toolchainsOpen && (
                        <div className="px-5 pb-4 pt-1 border-t border-[var(--border-subtle)] grid grid-cols-1 sm:grid-cols-2 gap-x-8 gap-y-2 text-xs">
                          {(envData?.toolchains ?? []).length === 0 ? (
                            <div className="text-[var(--text-muted)] py-1">未检测到常用工具链</div>
                          ) : (
                            (envData?.toolchains ?? []).map((t) => (
                              <div key={t.name} className="flex items-center justify-between gap-3 py-0.5">
                                <span className="font-semibold text-[var(--text-primary)]">{t.name}</span>
                                <span className="font-mono text-[11px] text-[var(--text-muted)] truncate">
                                  {t.version}
                                </span>
                              </div>
                            ))
                          )}
                        </div>
                      )}
                    </div>

                    {/* Security Toolchain Readiness Accordion */}
                    {(envData?.security_tools ?? []).length > 0 && (
                      <div className="rounded-2xl bg-[var(--bg-card)]/80 border border-[var(--border-subtle)] overflow-hidden">
                        <button
                          type="button"
                          onClick={() => setSecToolsOpen((v) => !v)}
                          className="w-full px-5 py-3.5 flex items-center justify-between text-xs font-semibold text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
                        >
                          <span className="inline-flex items-center gap-1.5">
                            <ShieldCheck className="w-3.5 h-3.5 text-emerald-400" />
                            <span>安全工具链</span>
                          </span>
                          <span className="inline-flex items-center gap-1.5 font-mono text-[var(--text-muted)]">
                            <span>
                              {(envData?.security_tools ?? []).filter((t) => t.version !== "未安装").length}/
                              {(envData?.security_tools ?? []).length} 就绪
                            </span>
                            {secToolsOpen ? (
                              <ChevronDown className="w-3.5 h-3.5" />
                            ) : (
                              <ChevronRight className="w-3.5 h-3.5" />
                            )}
                          </span>
                        </button>
                        {secToolsOpen && (
                          <div className="px-5 pb-4 pt-2 border-t border-[var(--border-subtle)] grid grid-cols-1 sm:grid-cols-2 gap-x-8 gap-y-2 text-xs">
                            {(envData?.security_tools ?? []).map((t) => {
                              const installed = t.version !== "未安装";
                              return (
                                <div key={t.name} className="flex items-center justify-between gap-3 py-0.5">
                                  <span className="inline-flex items-center gap-2 font-semibold text-[var(--text-primary)]">
                                    <span
                                      className={`w-1.5 h-1.5 rounded-full ${
                                        installed ? "bg-emerald-400" : "bg-[var(--text-muted)]/40"
                                      }`}
                                    />
                                    <span>{t.name}</span>
                                  </span>
                                  <span
                                    className={`font-mono text-[11px] truncate ${
                                      installed ? "text-[var(--text-secondary)]" : "text-[var(--text-muted)]/60"
                                    }`}
                                    title={t.version}
                                  >
                                    {t.version}
                                  </span>
                                </div>
                              );
                            })}
                          </div>
                        )}
                      </div>
                    )}

                    {/* Python Packages Accordion (Zero-stub importlib.metadata + interpreter path + 2-column list) */}
                    <div className="rounded-2xl bg-[var(--bg-card)]/80 border border-[var(--border-subtle)] overflow-hidden">
                      <button
                        type="button"
                        onClick={() => setPythonOpen((v) => !v)}
                        className="w-full px-5 py-3.5 flex items-center justify-between text-xs font-semibold text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
                      >
                        <span className="inline-flex items-center gap-2">
                          <span>Python 包</span>
                          {envData?.python_env_kind && (
                            <span className="px-1.5 py-0.5 rounded-full bg-sky-500/15 border border-sky-500/30 text-[10px] font-mono text-sky-300">
                              {envData.python_env_kind}
                            </span>
                          )}
                        </span>
                        <span className="inline-flex items-center gap-1.5 font-mono text-[var(--text-muted)]">
                          <span>{pythonPackages.length}</span>
                          {pythonOpen ? <ChevronDown className="w-3.5 h-3.5" /> : <ChevronRight className="w-3.5 h-3.5" />}
                        </span>
                      </button>
                      {pythonOpen && (
                        <div className="px-5 pb-4 pt-2 border-t border-[var(--border-subtle)] space-y-2.5">
                          {envData?.python_executable && (
                            <div className="flex items-center justify-between gap-3 px-3 py-1.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px]">
                              <span className="text-[var(--text-muted)] shrink-0">解释器路径</span>
                              <span
                                className="font-mono text-[var(--text-primary)] truncate"
                                title={envData.python_executable}
                              >
                                {envData.python_executable}
                              </span>
                            </div>
                          )}
                          {pythonPackages.length > 10 && (
                            <div className="relative">
                              <Search className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-3 top-1/2 -translate-y-1/2" />
                              <input
                                type="text"
                                value={pythonQuery}
                                onChange={(e) => setPythonQuery(e.target.value)}
                                placeholder={`筛选 ${pythonPackages.length} 个 Python 包...`}
                                className="w-full pl-8 pr-3 py-1.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none focus:border-[var(--border-strong)]"
                              />
                            </div>
                          )}
                          {pythonPackages.length === 0 ? (
                            <div className="text-xs text-[var(--text-muted)] py-1">未检测到已安装的 Python 包</div>
                          ) : (
                            <div
                              className="grid grid-cols-1 sm:grid-cols-2 gap-x-10 gap-y-2 text-xs max-h-[460px] overflow-y-auto pr-1 pt-1"
                              style={{
                                WebkitMaskImage:
                                  pythonPackages.length > 24
                                    ? "linear-gradient(to bottom, black 86%, transparent 100%)"
                                    : undefined,
                                maskImage:
                                  pythonPackages.length > 24
                                    ? "linear-gradient(to bottom, black 86%, transparent 100%)"
                                    : undefined,
                              }}
                            >
                              {pythonPackages
                                .filter((p) =>
                                  pythonQuery.trim()
                                    ? p.name.toLowerCase().includes(pythonQuery.trim().toLowerCase())
                                    : true,
                                )
                                .map((p) => (
                                  <div key={`${p.name}@${p.version}`} className="flex items-center justify-between gap-3 py-0.5">
                                    <span className="font-semibold text-[var(--text-primary)] truncate">
                                      {p.name}
                                    </span>
                                    <span className="font-mono text-[11px] text-[var(--text-muted)] shrink-0">
                                      {p.version}
                                    </span>
                                  </div>
                                ))}
                            </div>
                          )}
                        </div>
                      )}
                    </div>

                    {/* npm Global Packages Accordion */}
                    <div className="rounded-2xl bg-[var(--bg-card)]/80 border border-[var(--border-subtle)] overflow-hidden">
                      <button
                        type="button"
                        onClick={() => setNpmOpen((v) => !v)}
                        className="w-full px-5 py-3.5 flex items-center justify-between text-xs font-semibold text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
                      >
                        <span>npm 全局包</span>
                        <span className="inline-flex items-center gap-1.5 font-mono text-[var(--text-muted)]">
                          <span>{envData?.npm_packages.length ?? 0}</span>
                          {npmOpen ? <ChevronDown className="w-3.5 h-3.5" /> : <ChevronRight className="w-3.5 h-3.5" />}
                        </span>
                      </button>
                      {npmOpen && (
                        <div className="px-5 pb-4 pt-1 border-t border-[var(--border-subtle)] grid grid-cols-1 sm:grid-cols-2 gap-x-8 gap-y-2 text-xs">
                          {(envData?.npm_packages ?? []).length === 0 ? (
                            <div className="text-[var(--text-muted)] py-1">暂无 npm 全局包</div>
                          ) : (
                            (envData?.npm_packages ?? []).map((p) => (
                              <div key={p.name} className="flex items-center justify-between gap-3 py-0.5">
                                <span className="font-medium text-[var(--text-primary)] truncate">{p.name}</span>
                                <span className="font-mono text-[11px] text-[var(--text-muted)] shrink-0">
                                  {p.version}
                                </span>
                              </div>
                            ))
                          )}
                        </div>
                      )}
                    </div>
                  </>
                )}
              </div>
            </div>
          )}

          {/* 3. 终端 (Figure 14) */}
          {activeTab === "terminal" && (
            <div className="flex-1 min-h-0 flex flex-col px-7 py-5 gap-3 overflow-hidden">
              <div className="flex items-center justify-between shrink-0">
                <h2 className="text-base font-semibold text-[var(--text-primary)]">终端</h2>
                <span className="text-[11px] font-mono text-[var(--text-muted)]">
                  {displayHostName} ({activeHostId})
                </span>
              </div>
              <div className="keep-dark flex-1 min-h-0 rounded-2xl bg-[#111113] border border-[var(--border-subtle)] overflow-hidden">
                <InteractivePtyTerminal
                  key={`host_term_${activeHostId}_${hostPoolCfg.windows_shell}`}
                  sessionKey={activeHostId}
                  mode="workspace"
                  hostId={activeHostId}
                  cwd={workspacePath || undefined}
                  title={displayHostName}
                  onStatusToast={onStatusToast}
                />
              </div>
            </div>
          )}

          {/* 4. 设置 (Figures 2 & 3 exact layout) */}
          {activeTab === "settings" && (
            <div className="flex-1 overflow-y-auto px-7 py-6">
              <div className="max-w-3xl space-y-4">
                <h2 className="text-base font-semibold text-[var(--text-primary)]">设置</h2>

                <div className="divide-y divide-[var(--border-subtle)]">
                  {/* 名称 */}
                  <div className="py-4 flex items-center justify-between gap-6">
                    <div className="space-y-0.5 min-w-0">
                      <div className="text-xs font-semibold text-[var(--text-primary)]">名称</div>
                      <div className="text-[11px] text-[var(--text-muted)]">
                        在团队里显示的主机名
                      </div>
                    </div>
                    <input
                      value={hostDisplayNames[activeHostId] ?? baseHostName}
                      onChange={(e) => handleUpdateDisplayName(e.target.value)}
                      placeholder={baseHostName}
                      className="w-56 px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-xs font-medium text-[var(--text-primary)] outline-none transition"
                    />
                  </div>

                  {/* 队友权限 (Figure 3 dropdown: 仅自己 / 可派任务 / 完全控制) */}
                  <div className="py-4 flex items-center justify-between gap-6">
                    <div className="space-y-0.5 min-w-0">
                      <div className="text-xs font-semibold text-[var(--text-primary)]">队友权限</div>
                      <div className="text-[11px] text-[var(--text-muted)]">
                        允许队友在这台设备上做什么
                      </div>
                    </div>
                    <div className="w-56">
                      <CapsuleSelect
                        size="sm"
                        value={currentTeammatePerm}
                        onChange={(v) =>
                          handleUpdateTeammatePerm(
                            v as "self_only" | "can_dispatch" | "full_control",
                          )
                        }
                        options={[
                          { value: "self_only", label: "仅自己" },
                          { value: "can_dispatch", label: "可派任务" },
                          { value: "full_control", label: "完全控制" },
                        ]}
                      />
                    </div>
                  </div>

                  {/* 本地连接 / 远程连接 */}
                  <div className="py-4 flex items-center justify-between gap-6">
                    <div className="space-y-0.5 min-w-0">
                      <div className="text-xs font-semibold text-[var(--text-primary)]">
                        {selectedHost?.id === "host_local" ? "本地连接" : "主机连接"}
                      </div>
                      <div className="text-[11px] text-[var(--text-muted)]">
                        {selectedHost?.id === "host_local"
                          ? "此电脑上的 Handler 后台服务"
                          : `${displayHostName} 上的 Handler 执行通道`}
                      </div>
                    </div>
                    <span className="text-xs text-[var(--text-secondary)]">
                      {selectedHost?.is_running ?? true ? "运行中" : "已停止"}
                    </span>
                  </div>

                  {/* 默认执行主机 */}
                  <div className="py-4 flex items-center justify-between gap-6">
                    <div className="space-y-0.5 min-w-0">
                      <div className="text-xs font-semibold text-[var(--text-primary)]">默认执行主机</div>
                      <div className="text-[11px] text-[var(--text-muted)]">
                        新建任务与底部终端点击「+」时默认打开此主机
                      </div>
                    </div>
                    {selectedHost?.is_default ? (
                      <span className="px-3.5 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs text-emerald-300">
                        当前默认
                      </span>
                    ) : (
                      <button
                        type="button"
                        onClick={() => void handleSetDefault()}
                        className="px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs text-[var(--text-primary)] transition"
                      >
                        设为默认主机
                      </button>
                    )}
                  </div>

                  {/* Local Shell Selector OR WSL Auto-connect */}
                  {selectedHost?.id === "host_local" && (
                    <div className="py-4 flex items-center justify-between gap-6">
                      <div className="space-y-0.5 min-w-0">
                        <div className="text-xs font-semibold text-[var(--text-primary)]">
                          默认本地终端 Shell
                        </div>
                        <div className="text-[11px] text-[var(--text-muted)]">
                          本地主机 PTY 与底部终端使用的默认命令行
                        </div>
                      </div>
                      <div className="inline-flex items-center gap-1 p-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)]">
                        {(windowsShells.length > 0
                          ? windowsShells
                          : [
                              { id: "power_shell", label: "PowerShell", installed: true },
                              { id: "cmd", label: "命令提示符", installed: true },
                              { id: "git_bash", label: "git bash", installed: true },
                            ]
                        ).map((sh) => (
                          <button
                            key={sh.id}
                            type="button"
                            disabled={!sh.installed}
                            onClick={() => void handleSwitchWindowsShell(sh.id)}
                            className={`px-3 py-1 rounded-full text-xs transition ${
                              hostPoolCfg.windows_shell === sh.id
                                ? "bg-[var(--bg-popover)] text-[var(--text-primary)] border border-[var(--border-strong)] font-medium"
                                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] disabled:opacity-40"
                            }`}
                          >
                            {sh.label}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {selectedHost?.kind === "wsl_kali" && (
                    <div className="py-4 flex items-center justify-between gap-6">
                      <div className="space-y-0.5 min-w-0">
                        <div className="text-xs font-semibold text-[var(--text-primary)]">
                          启动时自动连接
                        </div>
                        <div className="text-[11px] text-[var(--text-muted)]">
                          打开 Handler 时自动拉起 {selectedHost.distro_name || selectedHost.label}
                        </div>
                      </div>
                      <CapsuleSwitch
                        checked={Boolean(selectedHost.connect_on_launch)}
                        onChange={() => void handleToggleWslAutoConnect()}
                      />
                    </div>
                  )}

                  {/* 移出团队 (Figure 2 & 3) */}
                  <div className="py-4 flex items-center justify-between gap-6">
                    <div className="space-y-0.5 min-w-0">
                      <div className="text-xs font-semibold text-rose-400">移出团队</div>
                      <div className="text-[11px] text-[var(--text-muted)]">
                        其上的项目与任务将一并移除，设备本身不受影响
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => {
                        handleUpdateTeammatePerm("self_only");
                        onStatusToast(`已将 ${displayHostName} 移出团队共享范围`);
                      }}
                      className="px-4 py-1.5 rounded-full bg-transparent hover:bg-rose-500/15 border border-rose-500/35 text-xs font-medium text-rose-400 transition shrink-0"
                    >
                      移出团队
                    </button>
                  </div>

                  {/* 断开此电脑 / 移除此主机 (Figure 2 & 3) */}
                  <div className="py-4 flex items-center justify-between gap-6">
                    <div className="space-y-0.5 min-w-0">
                      <div className="text-xs font-semibold text-rose-400">
                        {selectedHost?.id === "host_local" ? "断开此电脑" : "移除此主机"}
                      </div>
                      <div className="text-[11px] text-[var(--text-muted)]">
                        {selectedHost?.id === "host_local"
                          ? "吊销设备凭据并从所有团队移除，其上的项目与任务一并移除"
                          : "从 Handler 执行主机池中移除配置（不会删除远程或 WSL 发行版数据）"}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => {
                        if (selectedHost && selectedHost.id !== "host_local") {
                          void handleRemoveHost();
                        } else {
                          handleUpdateTeammatePerm("self_only");
                          onStatusToast("已重置本地设备团队凭据与连接状态");
                        }
                      }}
                      className="px-4 py-1.5 rounded-full bg-transparent hover:bg-rose-500/15 border border-rose-500/35 text-xs font-medium text-rose-400 transition shrink-0"
                    >
                      {selectedHost?.id === "host_local" ? "断开此电脑" : "移除主机"}
                    </button>
                  </div>
                </div>
              </div>
            </div>
          )}
        </section>
      </div>
    </div>
  );
};
