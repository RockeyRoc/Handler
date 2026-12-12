import React, { useCallback, useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  Activity,
  AlertTriangle,
  BookOpen,
  Box,
  Check,
  ChevronDown,
  ChevronUp,
  Copy,
  Database,
  ExternalLink,
  FolderOpen,
  KeyRound,
  Loader2,
  Plug,
  Plus,
  Radar,
  Shield,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import {
  cveGetSettings,
  cveSetSettings,
  mcpBusGetState,
  mcpInstallDiscover,
  mcpLibraryDelete,
  mcpLibraryProbe,
  mcpLibrarySetAgents,
  mcpLibraryToggle,
  mcpPreflightDiscover,
  mcpRouterToggle,
} from "../api/bridge";
import type {
  CveSettingsDto,
  McpBusStateDto,
  McpDiscoverItemDto,
  McpLibraryItemDto,
  McpPreflightCheckDto,
} from "../types/handler";
import { AgentBrandIcon } from "./BrandIcons";
import { CapsuleSelect } from "./CapsuleSelect";
import { CapsuleSwitch } from "./CapsuleSwitch";

const ROUTABLE_EXTERNAL_AGENTS = [
  { id: "claude", label: "Claude Code" },
  { id: "codex", label: "Codex" },
  { id: "grok", label: "Grok" },
  { id: "cyberstrike", label: "CyberStrike" },
  { id: "opencode", label: "OpenCode" },
];

interface McpBusPanelProps {
  egressLocked: boolean;
  onOpenAddCustomModal: () => void;
  onRefreshBootstrap: () => Promise<void>;
  onStatusToast: (msg: string) => void;
}

const McpServerGlyph: React.FC<{ id: string }> = ({ id }) => {
  const low = id.toLowerCase();
  if (low.includes("cve")) return <Shield className="w-4 h-4 text-emerald-400 shrink-0" />;
  if (low.includes("kb") || low.includes("知识"))
    return <BookOpen className="w-4 h-4 text-sky-400 shrink-0" />;
  if (low.includes("docker")) return <Box className="w-4 h-4 text-indigo-400 shrink-0" />;
  if (low.includes("aig")) return <Sparkles className="w-4 h-4 text-cyan-400 shrink-0" />;
  if (low.includes("kali") || low.includes("osint") || low.includes("yakit"))
    return <Radar className="w-4 h-4 text-amber-400 shrink-0" />;
  return <Plug className="w-4 h-4 text-sky-400 shrink-0" />;
};

export const McpBusPanel: React.FC<McpBusPanelProps> = ({
  egressLocked,
  onOpenAddCustomModal,
  onRefreshBootstrap,
  onStatusToast,
}) => {
  const [bus, setBus] = useState<McpBusStateDto | null>(null);
  const [loading, setLoading] = useState<boolean>(true);
  const [expandedTools, setExpandedTools] = useState<Record<string, boolean>>({});
  const [probingId, setProbingId] = useState<string | null>(null);
  const [installingDiscoverId, setInstallingDiscoverId] = useState<string | null>(null);
  const [showLogsDrawer, setShowLogsDrawer] = useState<boolean>(false);
  const [showCveKeys, setShowCveKeys] = useState<boolean>(false);
  const [copiedEndpoint, setCopiedEndpoint] = useState<boolean>(false);
  const [busyRouter, setBusyRouter] = useState<boolean>(false);

  // Centered Confirmation Modals
  const [confirmDisableRouter, setConfirmDisableRouter] = useState<boolean>(false);
  const [confirmDeleteItem, setConfirmDeleteItem] = useState<McpLibraryItemDto | null>(null);

  // 3-Exit Pre-Flight Fallback Modal for Discover MCPs missing host app / runtime
  const [preflightModal, setPreflightModal] = useState<{
    item: McpDiscoverItemDto;
    check: McpPreflightCheckDto;
  } | null>(null);
  const [customHostPath, setCustomHostPath] = useState<string>("");

  // CVE API keys vault state
  const [cveSettings, setCveSettings] = useState<CveSettingsDto | null>(null);
  const [nvdKeyDraft, setNvdKeyDraft] = useState("");
  const [ghTokenDraft, setGhTokenDraft] = useState("");
  const [savingCve, setSavingCve] = useState(false);

  const reloadBus = useCallback(async () => {
    try {
      const [st, cve] = await Promise.all([mcpBusGetState(), cveGetSettings().catch(() => null)]);
      setBus(st);
      if (cve) setCveSettings(cve);
    } catch (err) {
      onStatusToast(`加载 MCP 总线失败: ${String(err)}`);
    } finally {
      setLoading(false);
    }
  }, [onStatusToast]);

  useEffect(() => {
    void reloadBus();
  }, [reloadBus]);

  const handleCopyEndpoint = async () => {
    if (!bus) return;
    try {
      await navigator.clipboard.writeText(bus.router_http_endpoint);
      setCopiedEndpoint(true);
      setTimeout(() => setCopiedEndpoint(false), 1400);
    } catch {
      // ignore
    }
  };

  const handleToggleRouter = async (nextEnabled: boolean, modeOverride?: string) => {
    if (!nextEnabled && bus?.router_enabled && !confirmDisableRouter) {
      setConfirmDisableRouter(true);
      return;
    }
    setConfirmDisableRouter(false);
    setBusyRouter(true);
    try {
      const updated = await mcpRouterToggle(nextEnabled, modeOverride ?? bus?.router_mode ?? "global_write");
      setBus(updated);
      onStatusToast(
        nextEnabled
          ? updated.wired_agents.length > 0
            ? `已开启 MCP 路由并写入 ${updated.wired_agents.join(", ")} 配置`
            : "已开启 MCP 路由（本地聚合端点已就绪）"
          : "已关闭 MCP 路由并从 agent_stash.json 无损还原外部 Agent 配置",
      );
    } catch (err) {
      onStatusToast(`切换 MCP 路由失败: ${String(err)}`);
    } finally {
      setBusyRouter(false);
    }
  };

  const handleToggleLibraryItem = async (item: McpLibraryItemDto) => {
    try {
      const updated = await mcpLibraryToggle(item.id, !item.enabled);
      setBus(updated);
      onStatusToast(!item.enabled ? `已启用 ${item.name}` : `已停用 ${item.name}`);
    } catch (err) {
      onStatusToast(`切换 ${item.name} 失败: ${String(err)}`);
    }
  };

  const handleToggleAgentAuth = async (item: McpLibraryItemDto, agentId: string) => {
    const allIds = ROUTABLE_EXTERNAL_AGENTS.map((a) => a.id);
    const currentSet = new Set(
      item.allowed_agents.includes("*")
        ? allIds
        : item.allowed_agents.map((a) => a.toLowerCase()),
    );
    if (currentSet.has(agentId)) {
      currentSet.delete(agentId);
    } else {
      currentSet.add(agentId);
    }
    const nextList =
      currentSet.size === allIds.length ? ["*"] : Array.from(currentSet);
    try {
      const updated = await mcpLibrarySetAgents(item.id, nextList);
      setBus(updated);
    } catch (err) {
      onStatusToast(`更新 Agent 授权矩阵失败: ${String(err)}`);
    }
  };

  const handleProbeItem = async (item: McpLibraryItemDto) => {
    setProbingId(item.id);
    try {
      const res = await mcpLibraryProbe(item.id);
      await reloadBus();
      if (res.tools.length > 0) {
        setExpandedTools((prev) => ({ ...prev, [item.id]: true }));
      }
      onStatusToast(
        `${item.name} 探测完成：${res.message}（${res.tool_count} 个工具，${res.latency_ms}ms）`,
      );
    } catch (err) {
      onStatusToast(`探测 ${item.name} 失败: ${String(err)}`);
    } finally {
      setProbingId(null);
    }
  };

  const handleConfirmDelete = async () => {
    if (!confirmDeleteItem) return;
    const target = confirmDeleteItem;
    setConfirmDeleteItem(null);
    try {
      const updated = await mcpLibraryDelete(target.id);
      setBus(updated);
      await onRefreshBootstrap();
      onStatusToast(`已从资源库删除 ${target.name}`);
    } catch (err) {
      onStatusToast(`删除失败: ${String(err)}`);
    }
  };

  const handleClickAddDiscover = async (item: McpDiscoverItemDto) => {
    setInstallingDiscoverId(item.id);
    try {
      const check = await mcpPreflightDiscover(item.id);
      if (!check.ready) {
        setCustomHostPath(check.detected_host_path || "");
        setPreflightModal({ item, check });
        setInstallingDiscoverId(null);
        return;
      }
      const updated = await mcpInstallDiscover({
        id: item.id,
        host_app_path: check.detected_host_path ?? null,
        install_disabled: false,
      });
      setBus(updated);
      await onRefreshBootstrap();
      onStatusToast(`已添加并点亮 ${item.name}（ARTEX 安全校验通过）`);
    } catch (err) {
      onStatusToast(`添加 ${item.name} 失败: ${String(err)}`);
    } finally {
      setInstallingDiscoverId(null);
    }
  };

  const handlePreflightInstall = async (installDisabled: boolean) => {
    if (!preflightModal) return;
    const { item } = preflightModal;
    setPreflightModal(null);
    setInstallingDiscoverId(item.id);
    try {
      const updated = await mcpInstallDiscover({
        id: item.id,
        host_app_path: customHostPath.trim() || null,
        install_disabled: installDisabled,
      });
      setBus(updated);
      await onRefreshBootstrap();
      onStatusToast(
        installDisabled
          ? `已将 ${item.name} 添加至资源库（默认关闭，装好本体后点击「探测」即可亮灯）`
          : `已按指定本体路径添加 ${item.name}`,
      );
    } catch (err) {
      onStatusToast(`添加 ${item.name} 失败: ${String(err)}`);
    } finally {
      setInstallingDiscoverId(null);
    }
  };

  const handleSaveCveKeys = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingCve(true);
    try {
      const updated = await cveSetSettings({
        enabled: cveSettings?.enabled ?? true,
        nvd_api_key: nvdKeyDraft.trim() || null,
        github_token: ghTokenDraft.trim() || null,
      });
      setCveSettings(updated);
      setNvdKeyDraft("");
      setGhTokenDraft("");
      onStatusToast("CVE API 密钥已加密保存至系统保险库");
    } catch (err) {
      onStatusToast(`保存失败: ${String(err)}`);
    } finally {
      setSavingCve(false);
    }
  };

  if (loading && !bus) {
    return (
      <div className="py-16 flex items-center justify-center gap-2 text-xs text-[var(--text-muted)]">
        <Loader2 className="w-4 h-4 animate-spin" />
        <span>正在初始化 MCP 路由与资源库...</span>
      </div>
    );
  }

  return (
    <div className="space-y-6">
      {/* ================= Section 1: MCP 路由 & MCP 调用日志 ================= */}
      <section className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-3.5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="space-y-1 min-w-0">
            <div className="flex items-center gap-2.5 flex-wrap">
              <span
                className={`w-2 h-2 rounded-full ${
                  bus?.router_enabled ? "bg-emerald-400" : "bg-zinc-500"
                }`}
              />
              <h3 className="text-sm font-semibold text-[var(--text-primary)]">
                MCP 路由（Handler MCP Router）
              </h3>
              <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] font-mono text-[var(--text-secondary)]">
                {bus?.router_enabled ? "已开启对外聚合" : "未开启"}
              </span>
              {egressLocked && (
                <span className="px-2 py-0.5 rounded-full bg-amber-500/15 border border-amber-500/35 text-[10px] text-amber-300">
                  offline_solo 仅放行离线安全 MCP
                </span>
              )}
            </div>
            <p className="text-xs text-[var(--text-secondary)] leading-relaxed">
              开启后，Handler 在本地暴露统一聚合入口，外部 Claude Code / Codex / Grok / CyberStrike / OpenCode 只需连接一个 `handler` 地址即可使用下方全部启用 MCP。
            </p>
          </div>

          <div className="flex items-center gap-2.5 shrink-0">
            <CapsuleSelect
              size="xs"
              value={bus?.router_mode || "global_write"}
              onChange={(m) => {
                if (bus?.router_enabled) {
                  void handleToggleRouter(true, m);
                } else {
                  setBus((prev) => (prev ? { ...prev, router_mode: m } : prev));
                }
              }}
              options={[
                { value: "global_write", label: "写入外部 Agent 配置" },
                { value: "single_process", label: "仅单次进程注入" },
              ]}
            />
            <CapsuleSwitch
              checked={Boolean(bus?.router_enabled)}
              disabled={busyRouter}
              onChange={() => void handleToggleRouter(!bus?.router_enabled)}
              ariaLabel="MCP 路由总开关"
            />
          </div>
        </div>

        {/* Endpoint & Wired Agents Strip */}
        <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-[var(--border-subtle)]/60 text-[11px]">
          <div className="flex flex-wrap items-center gap-2 min-w-0">
            <button
              type="button"
              onClick={() => void handleCopyEndpoint()}
              className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] font-mono text-[11px] text-sky-300 transition"
              title="点击复制 Streamable HTTP 端点"
            >
              <span>{bus?.router_http_endpoint || "http://127.0.0.1:6520/mcp"}</span>
              {copiedEndpoint ? (
                <Check className="w-3 h-3 text-emerald-400" />
              ) : (
                <Copy className="w-3 h-3 text-[var(--text-muted)]" />
              )}
            </button>
            <span className="px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[10px] text-[var(--text-muted)]">
              stdio: handler-cli mcp-proxy
            </span>
            {bus && bus.wired_agents.length > 0 && (
              <span className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-emerald-500/10 border border-emerald-500/25 text-[10px] text-emerald-300">
                <span>已接入外部 Agent:</span>
                <span className="font-mono">{bus.wired_agents.join(", ")}</span>
              </span>
            )}
          </div>

          <button
            type="button"
            onClick={() => setShowLogsDrawer((v) => !v)}
            className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
          >
            <Activity className="w-3.5 h-3.5 text-sky-400" />
            <span>
              MCP 调用日志（7天 · {bus?.recent_logs.length ?? 0} 条）
            </span>
            {showLogsDrawer ? (
              <ChevronUp className="w-3 h-3" />
            ) : (
              <ChevronDown className="w-3 h-3" />
            )}
          </button>
        </div>

        {/* Expandable 7-Day MCP Call Logs & Telemetry */}
        <AnimatePresence initial={false}>
          {showLogsDrawer && (
            <motion.div
              initial={{ opacity: 0, height: 0 }}
              animate={{ opacity: 1, height: "auto" }}
              exit={{ opacity: 0, height: 0 }}
              className="overflow-hidden"
            >
              <div className="pt-3 border-t border-[var(--border-subtle)]/60 space-y-3">
                {(bus?.call_stats_7d.length ?? 0) === 0 ? (
                  <div className="py-4 text-center text-xs text-[var(--text-muted)]">
                    近 7 天暂无经由 MCP 路由的外部工具调用记录。开启路由并由外部 Agent 调用工具后将实时统计耗时与失败率。
                  </div>
                ) : (
                  <>
                    <div className="grid grid-cols-1 sm:grid-cols-3 gap-2">
                      {bus?.call_stats_7d.map((st) => (
                        <div
                          key={st.server_id}
                          className="p-3 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs space-y-1"
                        >
                          <div className="flex items-center justify-between font-mono">
                            <span className="font-semibold text-[var(--text-primary)]">
                              {st.server_id}
                            </span>
                            <span className="text-[11px] text-[var(--text-muted)]">
                              {st.total_calls} 次
                            </span>
                          </div>
                          <div className="flex items-center justify-between text-[11px] text-[var(--text-secondary)]">
                            <span>平均 {Math.round(st.avg_duration_ms)} ms</span>
                            <span
                              className={
                                st.failure_rate > 0.1
                                  ? "text-rose-300"
                                  : "text-emerald-300"
                              }
                            >
                              失败率 {(st.failure_rate * 100).toFixed(1)}%
                            </span>
                          </div>
                          {st.last_error && (
                            <div className="text-[10px] font-mono text-rose-300 truncate">
                              最近错误: {st.last_error}
                            </div>
                          )}
                        </div>
                      ))}
                    </div>

                    <div className="max-h-40 overflow-y-auto rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] divide-y divide-[var(--border-subtle)]/50 text-[11px] font-mono">
                      {bus?.recent_logs.slice(0, 20).map((log) => (
                        <div
                          key={log.id}
                          className="px-3 py-1.5 flex items-center justify-between gap-2"
                        >
                          <div className="flex items-center gap-2 min-w-0">
                            <span
                              className={`w-1.5 h-1.5 rounded-full shrink-0 ${
                                log.success ? "bg-emerald-400" : "bg-rose-400"
                              }`}
                            />
                            <span className="text-[var(--text-primary)] truncate">
                              {log.server_id}:{log.tool_name}
                            </span>
                            <span className="text-[10px] text-[var(--text-muted)] shrink-0">
                              via {log.caller_agent}
                            </span>
                          </div>
                          <span className="text-[10px] text-[var(--text-muted)] shrink-0">
                            {log.duration_ms}ms
                          </span>
                        </div>
                      ))}
                    </div>
                  </>
                )}
              </div>
            </motion.div>
          )}
        </AnimatePresence>
      </section>

      {/* ================= Section 2: 资源库中 (Installed MCP Library — Figure 8) ================= */}
      <section className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2 px-1">
          <div className="flex items-center gap-2">
            <Database className="w-4 h-4 text-[var(--text-secondary)]" />
            <h3 className="text-sm font-semibold text-[var(--text-primary)]">
              资源库中
            </h3>
            <span className="font-mono text-xs text-[var(--text-muted)]">
              {bus?.library.length ?? 0}
            </span>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => setShowCveKeys((v) => !v)}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
            >
              <KeyRound className="w-3.5 h-3.5 text-emerald-400" />
              <span>CVE 密钥保险库</span>
            </button>
            <button
              type="button"
              onClick={onOpenAddCustomModal}
              className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium hover:opacity-90 transition"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>添加自定义 MCP</span>
            </button>
          </div>
        </div>

        {/* Collapsible CVE API Key Vault */}
        <AnimatePresence initial={false}>
          {showCveKeys && (
            <motion.form
              initial={{ opacity: 0, height: 0 }}
              animate={{ opacity: 1, height: "auto" }}
              exit={{ opacity: 0, height: 0 }}
              onSubmit={(e) => void handleSaveCveKeys(e)}
              className="overflow-hidden"
            >
              <div className="p-3.5 rounded-2xl bg-[var(--bg-card)] border border-emerald-500/30 grid grid-cols-1 md:grid-cols-3 gap-2">
                <input
                  type="password"
                  value={nvdKeyDraft}
                  onChange={(e) => setNvdKeyDraft(e.target.value)}
                  placeholder={
                    cveSettings?.has_nvd_api_key
                      ? "NVD_API_KEY 已配置（留空保持不变）"
                      : "可选 NVD_API_KEY（提升速率上限）"
                  }
                  className="px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
                />
                <input
                  type="password"
                  value={ghTokenDraft}
                  onChange={(e) => setGhTokenDraft(e.target.value)}
                  placeholder={
                    cveSettings?.has_github_token
                      ? "GITHUB_TOKEN 已配置（留空保持不变）"
                      : "可选 GITHUB_TOKEN（PoC 检索防限流）"
                  }
                  className="px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
                />
                <div className="flex items-center justify-end">
                  <button
                    type="submit"
                    disabled={savingCve || (!nvdKeyDraft.trim() && !ghTokenDraft.trim())}
                    className="px-4 py-1.5 rounded-full bg-[var(--bg-popover)] hover:bg-[var(--accent-primary)] hover:text-[var(--accent-fg)] border border-[var(--border-strong)] text-xs font-medium text-[var(--text-primary)] disabled:opacity-45 transition"
                  >
                    {savingCve ? "加密保存中..." : "保存至系统保险库"}
                  </button>
                </div>
              </div>
            </motion.form>
          )}
        </AnimatePresence>

        {/* Installed MCP Rows */}
        <div className="space-y-2">
          {(bus?.library ?? []).map((item) => {
            const isExpanded = Boolean(expandedTools[item.id]);
            const isProbing = probingId === item.id;
            const isStopped = item.last_probe_status === "host_app_stopped";
            const isError = item.last_probe_status === "error";
            const allAgentsAllowed = item.allowed_agents.includes("*");

            return (
              <div
                key={item.id}
                className={`p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] transition space-y-2.5 ${
                  item.enabled ? "" : "opacity-65"
                }`}
              >
                <div className="flex flex-wrap items-center justify-between gap-3">
                  {/* Left: Icon + Name + Tool Count / Status + Command Summary */}
                  <div className="flex items-start gap-3 min-w-0 flex-1">
                    <div className="w-9 h-9 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-center shrink-0 mt-0.5">
                      <McpServerGlyph id={item.id} />
                    </div>
                    <div className="min-w-0 flex-1 space-y-1">
                      <div className="flex items-center gap-2 flex-wrap">
                        <span className="text-sm font-semibold text-[var(--text-primary)]">
                          {item.name}
                        </span>
                        <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] font-mono text-[var(--text-muted)]">
                          {item.transport}
                        </span>

                        {isStopped ? (
                          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-amber-500/12 border border-amber-500/30 text-[10px] text-amber-300">
                            <span className="w-1.5 h-1.5 rounded-full bg-amber-400" />
                            <span>等待本体启动</span>
                          </span>
                        ) : isError ? (
                          <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-rose-500/12 border border-rose-500/30 text-[10px] text-rose-300">
                            <span className="w-1.5 h-1.5 rounded-full bg-rose-400" />
                            <span>连接异常</span>
                          </span>
                        ) : (
                          <button
                            type="button"
                            onClick={() =>
                              setExpandedTools((prev) => ({
                                ...prev,
                                [item.id]: !prev[item.id],
                              }))
                            }
                            className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-emerald-500/10 border border-emerald-500/25 text-[10px] text-emerald-300 hover:bg-emerald-500/20 transition"
                          >
                            <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
                            <span>{item.last_tool_count} 个工具</span>
                            {isExpanded ? (
                              <ChevronUp className="w-2.5 h-2.5" />
                            ) : (
                              <ChevronDown className="w-2.5 h-2.5" />
                            )}
                          </button>
                        )}
                      </div>

                      <div className="text-[11px] text-[var(--text-secondary)] truncate">
                        {item.summary_hint}
                      </div>

                      {/* Docker-MCP Live Environment Chips */}
                      {item.docker_env && (
                        <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                          <span
                            className={`px-2 py-0.5 rounded-full text-[10px] font-mono border ${
                              item.docker_env.wsl_available
                                ? "bg-emerald-500/10 border-emerald-500/25 text-emerald-300"
                                : "bg-zinc-500/10 border-zinc-500/25 text-zinc-400"
                            }`}
                          >
                            WSL: {item.docker_env.wsl_available ? "就绪" : "未装"}
                          </span>
                          <span
                            className={`px-2 py-0.5 rounded-full text-[10px] font-mono border ${
                              item.docker_env.kali_available
                                ? "bg-emerald-500/10 border-emerald-500/25 text-emerald-300"
                                : "bg-zinc-500/10 border-zinc-500/25 text-zinc-400"
                            }`}
                          >
                            Kali: {item.docker_env.kali_available ? "就绪" : "未装"}
                          </span>
                          <span
                            className={`px-2 py-0.5 rounded-full text-[10px] font-mono border ${
                              item.docker_env.docker_available
                                ? "bg-emerald-500/10 border-emerald-500/25 text-emerald-300"
                                : "bg-amber-500/10 border-amber-500/25 text-amber-300"
                            }`}
                          >
                            Docker: {item.docker_env.docker_available ? "在线" : "未启动"}
                          </span>
                        </div>
                      )}
                    </div>
                  </div>

                  {/* Middle-Right: External Agent Authorization Icon Strip */}
                  <div className="flex items-center gap-3 shrink-0">
                    <div
                      className="hidden sm:flex items-center gap-1 px-2 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)]"
                      title="点击点亮/置灰单个外部 Agent 对该 MCP 的路由访问授权"
                    >
                      {ROUTABLE_EXTERNAL_AGENTS.map((ag) => {
                        const allowed =
                          allAgentsAllowed ||
                          item.allowed_agents.some(
                            (a) => a.toLowerCase() === ag.id,
                          );
                        return (
                          <button
                            key={ag.id}
                            type="button"
                            onClick={() => void handleToggleAgentAuth(item, ag.id)}
                            title={`${ag.label}: ${allowed ? "已授权访问（点击取消）" : "未授权（点击点亮）"}`}
                            className={`rounded-md p-0.5 transition ${
                              allowed
                                ? "opacity-100 ring-1 ring-white/20"
                                : "opacity-25 grayscale hover:opacity-55"
                            }`}
                          >
                            <AgentBrandIcon id={ag.id} size={18} />
                          </button>
                        );
                      })}
                    </div>

                    {/* Right Controls: 探测 + 删除 + CapsuleSwitch */}
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        disabled={isProbing}
                        onClick={() => void handleProbeItem(item)}
                        className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-popover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                      >
                        {isProbing ? (
                          <Loader2 className="w-3 h-3 animate-spin" />
                        ) : (
                          <Activity className="w-3 h-3 text-emerald-400" />
                        )}
                        <span>探测</span>
                      </button>

                      <button
                        type="button"
                        onClick={() => setConfirmDeleteItem(item)}
                        title={`从资源库删除 ${item.name}`}
                        className="p-1.5 rounded-full bg-[var(--bg-canvas)] hover:bg-rose-500/15 border border-[var(--border-subtle)] hover:border-rose-500/35 text-[var(--text-muted)] hover:text-rose-300 transition"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>

                      <CapsuleSwitch
                        checked={item.enabled}
                        onChange={() => void handleToggleLibraryItem(item)}
                        ariaLabel={`启用或停用 ${item.name}`}
                      />
                    </div>
                  </div>
                </div>

                {/* Expandable Tool List */}
                <AnimatePresence initial={false}>
                  {isExpanded && item.tools.length > 0 && (
                    <motion.div
                      initial={{ opacity: 0, height: 0 }}
                      animate={{ opacity: 1, height: "auto" }}
                      exit={{ opacity: 0, height: 0 }}
                      className="overflow-hidden"
                    >
                      <div className="pt-2 border-t border-[var(--border-subtle)]/50 flex flex-wrap gap-1.5">
                        {item.tools.map((t) => (
                          <span
                            key={t}
                            className="px-2.5 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[10px] text-emerald-300"
                          >
                            {t}
                          </span>
                        ))}
                      </div>
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>
            );
          })}
        </div>
      </section>

      {/* ================= Section 3: 发现 (Discover — 12 Curated Security MCPs, Figure 9) ================= */}
      <section className="space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2 px-1">
          <div className="flex items-center gap-2">
            <Sparkles className="w-4 h-4 text-sky-400" />
            <h3 className="text-sm font-semibold text-[var(--text-primary)]">
              发现（网安 MCP 精选库）
            </h3>
            <span className="font-mono text-xs text-[var(--text-muted)]">
              {bus?.discover.length ?? 0}
            </span>
          </div>
          <span className="text-[11px] text-[var(--text-muted)]">
            点击「添加」自动执行 1 秒前置环境与本体体检，无本体自动引导三出口兜底
          </span>
        </div>

        <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-3">
          {(bus?.discover ?? []).map((item) => {
            const busy = installingDiscoverId === item.id;
            return (
              <div
                key={item.id}
                className="p-4 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] flex flex-col justify-between gap-3 transition min-h-[176px]"
              >
                <div className="space-y-2">
                  <div className="flex items-start justify-between gap-2">
                    <div className="flex items-start gap-2.5 min-w-0">
                      <div className="w-8 h-8 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-center shrink-0">
                        <McpServerGlyph id={item.id} />
                      </div>
                      <div className="min-w-0">
                        <div className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
                          {item.name}
                        </div>
                        <div className="text-[10px] text-[var(--text-muted)] truncate">
                          {item.author} · {item.direction}
                        </div>
                      </div>
                    </div>
                  </div>

                  {/* Connection Mode & Host Dependency Badges */}
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[10px] text-sky-300">
                      {item.connection_badge}
                    </span>
                    <span
                      className={`px-2 py-0.5 rounded-full text-[10px] border ${
                        item.dependency_badge === "独立运行"
                          ? "bg-emerald-500/10 border-emerald-500/25 text-emerald-300"
                          : item.dependency_badge === "需 WSL"
                            ? "bg-sky-500/10 border-sky-500/25 text-sky-300"
                            : "bg-amber-500/10 border-amber-500/25 text-amber-300"
                      }`}
                    >
                      {item.dependency_badge}
                    </span>
                  </div>

                  <p className="text-[11px] text-[var(--text-secondary)] line-clamp-3 leading-relaxed">
                    {item.description}
                  </p>
                </div>

                <div className="flex items-center justify-between gap-2 pt-2 border-t border-[var(--border-subtle)]/50">
                  <span className="text-[10px] text-[var(--text-muted)] truncate">
                    {item.host_hint}
                  </span>
                  <button
                    type="button"
                    disabled={busy || item.installed}
                    onClick={() => void handleClickAddDiscover(item)}
                    className={`inline-flex items-center gap-1 px-3 py-1 rounded-full text-[11px] font-medium border transition shrink-0 ${
                      item.installed
                        ? "bg-emerald-500/10 border-emerald-500/25 text-emerald-300 cursor-default"
                        : "bg-[var(--bg-popover)] hover:bg-[var(--accent-primary)] hover:text-[var(--accent-fg)] border-[var(--border-strong)] text-[var(--text-primary)]"
                    }`}
                  >
                    {busy ? (
                      <>
                        <Loader2 className="w-3 h-3 animate-spin" />
                        <span>体检中</span>
                      </>
                    ) : item.installed ? (
                      <>
                        <Check className="w-3 h-3" />
                        <span>已添加</span>
                      </>
                    ) : (
                      <>
                        <Plus className="w-3 h-3" />
                        <span>添加</span>
                      </>
                    )}
                  </button>
                </div>
              </div>
            );
          })}
        </div>
      </section>

      {/* ================= Centered Modal 1: Disable MCP Router Confirm ================= */}
      <AnimatePresence>
        {confirmDisableRouter && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={() => setConfirmDisableRouter(false)}
            className="fixed inset-0 z-50 bg-black/65 backdrop-blur-[2px] flex items-center justify-center p-4"
          >
            <motion.div
              initial={{ opacity: 0, scale: 0.94 }}
              animate={{ opacity: 1, scale: 1 }}
              exit={{ opacity: 0, scale: 0.96 }}
              onClick={(e) => e.stopPropagation()}
              className="w-full max-w-md rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-5 shadow-2xl space-y-4"
            >
              <div className="space-y-1.5">
                <h3 className="text-sm font-semibold text-[var(--text-primary)]">
                  关闭 MCP 路由并还原外部 Agent 配置？
                </h3>
                <p className="text-xs text-[var(--text-secondary)] leading-relaxed">
                  关闭后，Handler 将停止对外暴露聚合端点 `/mcp`，并自动从 `agent_stash.json` 无损还原所有已写入的外部 CLI 配置。
                </p>
              </div>
              <div className="flex items-center justify-end gap-2">
                <button
                  type="button"
                  onClick={() => setConfirmDisableRouter(false)}
                  className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                >
                  取消
                </button>
                <button
                  type="button"
                  onClick={() => void handleToggleRouter(false)}
                  className="px-4 py-1.5 rounded-full bg-rose-500/85 hover:bg-rose-500 text-white text-xs font-medium"
                >
                  关闭并无损还原
                </button>
              </div>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* ================= Centered Modal 2: Delete Library MCP Confirm ================= */}
      <AnimatePresence>
        {confirmDeleteItem && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={() => setConfirmDeleteItem(null)}
            className="fixed inset-0 z-50 bg-black/65 backdrop-blur-[2px] flex items-center justify-center p-4"
          >
            <motion.div
              initial={{ opacity: 0, scale: 0.94 }}
              animate={{ opacity: 1, scale: 1 }}
              exit={{ opacity: 0, scale: 0.96 }}
              onClick={(e) => e.stopPropagation()}
              className="w-full max-w-md rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-5 shadow-2xl space-y-4"
            >
              <div className="space-y-1.5">
                <h3 className="text-sm font-semibold text-[var(--text-primary)]">
                  确认从资源库删除「{confirmDeleteItem.name}」？
                </h3>
                <p className="text-xs text-[var(--text-secondary)] leading-relaxed">
                  删除后将从 MCP 路由和配置表中移除该服务（发现库中的 MCP 可随时重新添加）。
                </p>
              </div>
              <div className="flex items-center justify-end gap-2">
                <button
                  type="button"
                  onClick={() => setConfirmDeleteItem(null)}
                  className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs text-[var(--text-secondary)]"
                >
                  取消
                </button>
                <button
                  type="button"
                  onClick={() => void handleConfirmDelete()}
                  className="px-4 py-1.5 rounded-full bg-rose-500/85 hover:bg-rose-500 text-white text-xs font-medium"
                >
                  确认删除
                </button>
              </div>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* ================= Centered Modal 3: Pre-Flight Host-App Missing 3-Exit Fallback ================= */}
      <AnimatePresence>
        {preflightModal && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={() => setPreflightModal(null)}
            className="fixed inset-0 z-50 bg-black/65 backdrop-blur-[2px] flex items-center justify-center p-4"
          >
            <motion.div
              initial={{ opacity: 0, scale: 0.94, y: 10 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.96, y: 6 }}
              onClick={(e) => e.stopPropagation()}
              className="w-full max-w-lg rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-5 shadow-2xl space-y-4"
            >
              <div className="flex items-start justify-between gap-3">
                <div className="flex items-start gap-2.5">
                  <AlertTriangle className="w-5 h-5 text-amber-400 shrink-0 mt-0.5" />
                  <div className="space-y-1">
                    <h3 className="text-sm font-semibold text-[var(--text-primary)]">
                      前置体检：未检测到「{preflightModal.item.name}」依赖本体
                    </h3>
                    <p className="text-xs text-[var(--text-secondary)] leading-relaxed">
                      {preflightModal.check.message}
                    </p>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => setPreflightModal(null)}
                  className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>

              {/* Exit 1: Manual host app path */}
              <div className="p-3.5 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2">
                <div className="text-xs font-medium text-[var(--text-primary)] flex items-center gap-1.5">
                  <FolderOpen className="w-3.5 h-3.5 text-sky-400" />
                  <span>① 手动指定已有本体路径 / 可执行文件</span>
                </div>
                <div className="flex items-center gap-2">
                  <input
                    value={customHostPath}
                    onChange={(e) => setCustomHostPath(e.target.value)}
                    placeholder={`例如 ${preflightModal.item.host_hint}`}
                    className="flex-1 px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-primary)] outline-none"
                  />
                  <button
                    type="button"
                    disabled={!customHostPath.trim()}
                    onClick={() => void handlePreflightInstall(false)}
                    className="px-3.5 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium disabled:opacity-45 shrink-0"
                  >
                    校验并添加
                  </button>
                </div>
              </div>

              {/* Exit 2 & Exit 3 */}
              <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                <a
                  href={preflightModal.check.download_url}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-xs text-sky-300 transition"
                >
                  <ExternalLink className="w-3.5 h-3.5" />
                  <span>② 前往官方下载页</span>
                </a>

                <button
                  type="button"
                  onClick={() => void handlePreflightInstall(true)}
                  className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-strong)] text-xs text-[var(--text-primary)] transition"
                >
                  ③ 先加入资源库（默认关闭）
                </button>
              </div>
            </motion.div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
};
