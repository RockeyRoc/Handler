import React, { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import {
  Archive,
  Bell,
  Bot,
  Coins,
  Cpu,
  Database,
  Globe,
  Info,
  Network,
  Palette,
  Search,
  ShieldCheck,
  Sliders,
  User,
  X,
} from "lucide-react";
import {
  v080Rpc,
  type ProjectUsageSummaryDto,
  type SystemSettingsV091Dto,
  type V080Config,
} from "../api/v080Rpc";
import type { SettingsTab } from "../types/handler";

export type SettingsModalSectionId =
  | "account_team"
  | "token_usage"
  | "appearance"
  | "general_concurrency"
  | "models_routing"
  | "jev_judge"
  | "proxy_network"
  | "privacy_notify"
  | "memory_kb"
  | "browser_ext"
  | "backup_export"
  | "developer_about";

interface SettingsNavItem {
  id: SettingsModalSectionId;
  group: string;
  label: string;
  keywords: string;
  icon: React.ReactNode;
  legacyTab?: SettingsTab;
}

const NAV_ITEMS: SettingsNavItem[] = [
  { id: "account_team", group: "账户与用量", label: "账户与团队", keywords: "profile avatar 头像 昵称 团队 team", icon: <User className="w-4 h-4 stroke-[1.75]" /> },
  { id: "token_usage", group: "账户与用量", label: "Token 用量", keywords: "token usage 账本 缓存 cache cost 费用", icon: <Coins className="w-4 h-4 stroke-[1.75]" /> },
  { id: "appearance", group: "通用与外观", label: "外观与语言", keywords: "theme dark light 主题 暗色 浅色 密度 语言", icon: <Palette className="w-4 h-4 stroke-[1.75]" />, legacyTab: "theme" },
  { id: "general_concurrency", group: "通用与外观", label: "通用与并发", keywords: "concurrency 并发 100 背压 backpressure shell 定时任务", icon: <Sliders className="w-4 h-4 stroke-[1.75]" />, legacyTab: "general" },
  { id: "models_routing", group: "模型、裁决与安全", label: "大模型与路由", keywords: "model llm provider api key 路由 legion strata", icon: <Cpu className="w-4 h-4 stroke-[1.75]" />, legacyTab: "models" },
  { id: "jev_judge", group: "模型、裁决与安全", label: "JEV 裁决链", keywords: "jev judge 裁决 置信度 双签", icon: <ShieldCheck className="w-4 h-4 stroke-[1.75]" />, legacyTab: "models" },
  { id: "proxy_network", group: "模型、裁决与安全", label: "代理与网络", keywords: "proxy 6521 上游代理 流量 dnslog interactsh 离线断网锁", icon: <Network className="w-4 h-4 stroke-[1.75]" /> },
  { id: "privacy_notify", group: "模型、裁决与安全", label: "隐私与通知", keywords: "privacy mask 脱敏 webhook 飞书 钉钉 企业微信 推送", icon: <Bell className="w-4 h-4 stroke-[1.75]" /> },
  { id: "memory_kb", group: "能力、数据与开发者", label: "记忆与知识库", keywords: "memory embedding kb 知识库 索引", icon: <Database className="w-4 h-4 stroke-[1.75]" />, legacyTab: "general" },
  { id: "browser_ext", group: "能力、数据与开发者", label: "浏览器与扩展", keywords: "browser chromium cdp omegaproxy", icon: <Globe className="w-4 h-4 stroke-[1.75]" />, legacyTab: "browser" },
  { id: "backup_export", group: "能力、数据与开发者", label: "导入导出与备份", keywords: "backup export import tar.zst 备份 迁移", icon: <Archive className="w-4 h-4 stroke-[1.75]" /> },
  { id: "developer_about", group: "能力、数据与开发者", label: "开发者与关于", keywords: "dump prompts preflight log about 版本 更新", icon: <Info className="w-4 h-4 stroke-[1.75]" />, legacyTab: "about" },
];

interface SettingsModalProps {
  open: boolean;
  initialSection?: SettingsModalSectionId;
  onClose: () => void;
  /** Renders the full existing SettingsView scoped to a specific legacy tab (100% feature preservation). */
  renderLegacySettingsTab: (tab: SettingsTab) => React.ReactNode;
  onOpenProfileModal?: () => void;
  onOpenTeamModal?: () => void;
  egressLocked?: boolean;
  onToggleEgressLock?: () => void;
  onStatusToast?: (msg: string) => void;
}

function fmtTokens(n: number): string {
  if (!n) return "0";
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(2)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}k`;
  return String(n);
}

/**
 * M5 §6.4: Centered Floating Settings Modal (`w-[min(940px,90vw)] h-[min(740px,86vh)]`).
 * Never interrupts ongoing chats or terminals; 100% preserves existing SettingsView tabs
 * while integrating M8 Token Usage, 1–100 Concurrency, and ARTEX System Settings.
 */
export const SettingsModal: React.FC<SettingsModalProps> = ({
  open,
  initialSection = "general_concurrency",
  onClose,
  renderLegacySettingsTab,
  onOpenProfileModal,
  onOpenTeamModal,
  egressLocked = false,
  onToggleEgressLock,
  onStatusToast,
}) => {
  const [activeSection, setActiveSection] = useState<SettingsModalSectionId>(initialSection);
  const [search, setSearch] = useState("");
  const [usageRange, setUsageRange] = useState<"today" | "7d" | "30d" | "all">("all");
  const [globalUsage, setGlobalUsage] = useState<ProjectUsageSummaryDto | null>(null);
  const [v080Cfg, setV080Cfg] = useState<V080Config | null>(null);
  const [sysCfg, setSysCfg] = useState<SystemSettingsV091Dto | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (open) setActiveSection(initialSection);
  }, [open, initialSection]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  useEffect(() => {
    if (!open) return;
    void v080Rpc<{ config: V080Config }>("config/get")
      .then((res) => setV080Cfg(res.config))
      .catch(() => {});
    void v080Rpc<SystemSettingsV091Dto>("config/system_settings/get")
      .then((res) => setSysCfg(res))
      .catch(() => {});
  }, [open]);

  useEffect(() => {
    if (!open || activeSection !== "token_usage") return;
    void v080Rpc<ProjectUsageSummaryDto>("usage/project_summary", {
      project_id: "*",
      range: usageRange,
    })
      .then(setGlobalUsage)
      .catch(() => setGlobalUsage(null));
  }, [open, activeSection, usageRange]);

  const filteredItems = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return NAV_ITEMS;
    return NAV_ITEMS.filter(
      (i) =>
        i.label.toLowerCase().includes(q) ||
        i.group.toLowerCase().includes(q) ||
        i.keywords.toLowerCase().includes(q),
    );
  }, [search]);

  const grouped = useMemo(() => {
    const map = new Map<string, SettingsNavItem[]>();
    for (const item of filteredItems) {
      const list = map.get(item.group) ?? [];
      list.push(item);
      map.set(item.group, list);
    }
    return Array.from(map.entries());
  }, [filteredItems]);

  const saveSysCfg = async (patch: Partial<SystemSettingsV091Dto>) => {
    if (!sysCfg) return;
    const next = { ...sysCfg, ...patch };
    setSysCfg(next);
    setSaving(true);
    try {
      await v080Rpc("config/system_settings/set", next as unknown as Record<string, unknown>);
      onStatusToast?.("系统配置已保存");
    } finally {
      setSaving(false);
    }
  };

  const saveV080Cfg = async (patch: Partial<V080Config>) => {
    if (!v080Cfg) return;
    const next = { ...v080Cfg, ...patch };
    setV080Cfg(next);
    setSaving(true);
    try {
      await v080Rpc("config/set", patch as unknown as Record<string, unknown>);
      if (typeof patch.worker_count === "number") {
        await v080Rpc("concurrency/set", {
          worker_count: patch.worker_count,
          enabled: next.concurrency_limit_enabled ?? false,
        });
      }
      onStatusToast?.("运行时配置已同步");
    } finally {
      setSaving(false);
    }
  };

  if (!open) return null;

  const currentItem = NAV_ITEMS.find((i) => i.id === activeSection) ?? NAV_ITEMS[0];

  return createPortal(
    <div
      className="fixed inset-0 z-[220] flex items-center justify-center bg-black/55 backdrop-blur-[2px] p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Handler 设置"
        className="w-[min(940px,90vw)] h-[min(740px,86vh)] rounded-2xl bg-[#242422] border border-white/[0.08] shadow-2xl flex overflow-hidden text-[var(--text-primary)] animate-modal-in"
      >
        {/* Left Navigation Column (224px) */}
        <aside className="w-[224px] shrink-0 bg-[#1f1f1d] border-r border-white/[0.07] flex flex-col">
          <div className="p-3 border-b border-white/[0.07]">
            <div className="relative">
              <Search className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-2.5 top-1/2 -translate-y-1/2" />
              <input
                type="text"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder="搜索设置..."
                className="w-full pl-8 pr-2.5 py-1.5 rounded-lg bg-[#282826] border border-white/[0.07] text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none focus:border-white/[0.18]"
              />
            </div>
          </div>

          <nav className="flex-1 overflow-y-auto px-2 py-2.5 space-y-4">
            {grouped.map(([groupName, items]) => (
              <div key={groupName} className="space-y-0.5">
                <div className="px-2.5 pb-1 text-[10.5px] font-medium text-[var(--text-muted)] tracking-wide">
                  {groupName}
                </div>
                {items.map((item) => {
                  const active = activeSection === item.id;
                  return (
                    <button
                      key={item.id}
                      type="button"
                      onClick={() => setActiveSection(item.id)}
                      className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[12.5px] transition-colors ${
                        active
                          ? "bg-[#32322e] text-[var(--text-primary)] font-medium"
                          : "text-[var(--text-secondary)] hover:bg-white/[0.05] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <span className="text-[var(--text-muted)]">{item.icon}</span>
                      <span className="truncate">{item.label}</span>
                    </button>
                  );
                })}
              </div>
            ))}
          </nav>
        </aside>

        {/* Right Content Pane */}
        <div className="flex-1 min-w-0 flex flex-col bg-[#242422]">
          <div className="h-12 shrink-0 px-5 border-b border-white/[0.07] flex items-center justify-between">
            <div className="flex items-center gap-2">
              <span className="text-[14px] font-medium text-[var(--text-primary)]">
                {currentItem.label}
              </span>
              {saving && (
                <span className="text-[11px] text-[var(--text-muted)]">保存中...</span>
              )}
            </div>
            <button
              type="button"
              onClick={onClose}
              className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-white/[0.06] transition"
              title="关闭设置 (Esc)"
            >
              <X className="w-4 h-4" />
            </button>
          </div>

          <div className="flex-1 overflow-y-auto p-5">
            {activeSection === "account_team" && (
              <div className="space-y-4">
                <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-4 flex items-center justify-between">
                  <div>
                    <div className="text-[13.5px] font-medium">操作员档案（头像与昵称）</div>
                    <p className="text-[12px] text-[var(--text-muted)] mt-0.5">
                      自定义本地头像、昵称，在个人与局域网红队空间同步显示。
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => onOpenProfileModal?.()}
                    className="px-3.5 py-1.5 rounded-lg bg-white/[0.08] hover:bg-white/[0.13] text-[12px] font-medium transition"
                  >
                    编辑资料
                  </button>
                </div>
                <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-4 flex items-center justify-between">
                  <div>
                    <div className="text-[13.5px] font-medium">局域网红队协同空间</div>
                    <p className="text-[12px] text-[var(--text-muted)] mt-0.5">
                      管理 `:6520` 团队协作房间、成员声明锁与事件广播。
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => onOpenTeamModal?.()}
                    className="px-3.5 py-1.5 rounded-lg bg-white/[0.08] hover:bg-white/[0.13] text-[12px] font-medium transition"
                  >
                    管理团队房间
                  </button>
                </div>
              </div>
            )}

            {activeSection === "token_usage" && (
              <div className="space-y-4">
                <div className="flex items-center justify-between">
                  <div className="text-[12.5px] text-[var(--text-secondary)]">
                    全项目、全会话与子智能体真实 LLM Token 总账（`token_usage_ledger`）
                  </div>
                  <div className="inline-flex rounded-lg bg-[#1f1f1d] p-0.5 border border-white/[0.07]">
                    {(["today", "7d", "30d", "all"] as const).map((r) => (
                      <button
                        key={r}
                        type="button"
                        onClick={() => setUsageRange(r)}
                        className={`px-2.5 py-1 rounded-md text-[11px] transition ${
                          usageRange === r
                            ? "bg-[#32322e] text-[var(--text-primary)] font-medium"
                            : "text-[var(--text-muted)] hover:text-[var(--text-secondary)]"
                        }`}
                      >
                        {r === "today" ? "今日" : r === "7d" ? "7天" : r === "30d" ? "30天" : "全部"}
                      </button>
                    ))}
                  </div>
                </div>

                {!globalUsage || globalUsage.total_tokens === 0 ? (
                  <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-6 text-center text-[12.5px] text-[var(--text-muted)]">
                    当前时间范围内暂无记录的 LLM Token 消耗。开始对话或运行任务后将实时入账。
                  </div>
                ) : (
                  <>
                    <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
                      <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-3.5">
                        <div className="text-[11px] text-[var(--text-muted)]">累计总 Token</div>
                        <div className="text-[20px] font-semibold mt-1">{fmtTokens(globalUsage.total_tokens)}</div>
                      </div>
                      <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-3.5">
                        <div className="text-[11px] text-[var(--text-muted)]">KV-Cache 命中率</div>
                        <div className="text-[20px] font-semibold text-emerald-400 mt-1">
                          {globalUsage.cache_hit_pct.toFixed(1)}%
                        </div>
                      </div>
                      <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-3.5">
                        <div className="text-[11px] text-[var(--text-muted)]">主会话 / 子智能体</div>
                        <div className="text-[13px] font-medium mt-2">
                          {fmtTokens(globalUsage.main_tokens)} / {fmtTokens(globalUsage.subagent_tokens)}
                        </div>
                      </div>
                      <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-3.5">
                        <div className="text-[11px] text-[var(--text-muted)]">调用次数</div>
                        <div className="text-[20px] font-semibold mt-1">{globalUsage.calls}</div>
                      </div>
                    </div>

                    {globalUsage.by_model.length > 0 && (
                      <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-4 space-y-2">
                        <div className="text-[12px] font-medium text-[var(--text-secondary)]">按模型分布</div>
                        <div className="space-y-1.5">
                          {globalUsage.by_model.map((m) => (
                            <div
                              key={`${m.provider}:${m.model}`}
                              className="flex items-center justify-between text-[12px] py-1 border-b border-white/[0.05] last:border-0"
                            >
                              <span className="font-mono text-[var(--text-primary)]">
                                {m.provider}/{m.model}
                              </span>
                              <span className="text-[var(--text-muted)]">
                                {fmtTokens(m.total_tokens)} tok · 缓存读 {fmtTokens(m.cache_read_tokens)} · {m.calls} 次
                              </span>
                            </div>
                          ))}
                        </div>
                      </div>
                    )}
                  </>
                )}
              </div>
            )}

            {activeSection === "general_concurrency" && (
              <div className="space-y-5">
                {v080Cfg && (
                  <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-4 space-y-4">
                    <div className="flex items-center justify-between">
                      <div>
                        <div className="text-[13px] font-medium flex items-center gap-2">
                          <Bot className="w-4 h-4 text-[var(--accent-coral)]" />
                          <span>子智能体并发上限（1–100，默认放开至 100）</span>
                        </div>
                        <p className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                          控制 MasterWorker 与 Swarm 模式同时执行的子智能体数量，支持运行期热伸缩。
                        </p>
                      </div>
                      <span className="font-mono text-[15px] font-semibold text-[var(--text-primary)]">
                        {v080Cfg.worker_count}
                      </span>
                    </div>
                    <input
                      type="range"
                      min={1}
                      max={100}
                      value={v080Cfg.worker_count}
                      onChange={(e) =>
                        void saveV080Cfg({ worker_count: Number(e.target.value) })
                      }
                      className="w-full accent-[var(--accent-coral)]"
                    />
                    <div className="flex items-center justify-between pt-2 border-t border-white/[0.06]">
                      <div>
                        <div className="text-[12.5px] font-medium">同源 HTTP 429/502/503 柔性背压</div>
                        <div className="text-[11.5px] text-[var(--text-muted)]">
                          仅对返回 429/502/503 的单一 HTTP 源退避；本地逆向/多靶标默认不限流。
                        </div>
                      </div>
                      <input
                        type="checkbox"
                        checked={v080Cfg.backpressure_enabled ?? true}
                        onChange={(e) =>
                          void saveV080Cfg({ backpressure_enabled: e.target.checked })
                        }
                        className="w-4 h-4 accent-[var(--accent-coral)]"
                      />
                    </div>
                  </div>
                )}
                {renderLegacySettingsTab("general")}
              </div>
            )}

            {activeSection === "proxy_network" && sysCfg && (
              <div className="space-y-4">
                <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-4 flex items-center justify-between">
                  <div>
                    <div className="text-[13px] font-medium">离线单兵断网锁</div>
                    <div className="text-[11.5px] text-[var(--text-muted)]">
                      开启后拦截所有非本地回环出站流量，确保纯离线环境作业安全。
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => onToggleEgressLock?.()}
                    className={`px-3 py-1 rounded-lg text-[12px] border transition ${
                      egressLocked
                        ? "bg-amber-500/15 border-amber-500/40 text-amber-300"
                        : "bg-white/[0.06] border-white/[0.1] text-[var(--text-secondary)]"
                    }`}
                  >
                    {egressLocked ? "已锁定" : "未锁定"}
                  </button>
                </div>

                <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-4 space-y-3">
                  <div className="text-[13px] font-medium">`:6521` 出站代理与流量留存配置</div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 text-[12px]">
                    <label className="space-y-1">
                      <span className="text-[var(--text-muted)]">上游代理地址 (HTTP/SOCKS5)</span>
                      <input
                        value={sysCfg.upstream_proxy}
                        onChange={(e) => setSysCfg({ ...sysCfg, upstream_proxy: e.target.value })}
                        placeholder="http://127.0.0.1:8080"
                        className="w-full px-3 py-1.5 rounded-lg bg-[#1f1f1d] border border-white/[0.08] font-mono"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[var(--text-muted)]">流量日志留存天数</span>
                      <input
                        type="number"
                        min={1}
                        max={365}
                        value={sysCfg.traffic_retention_days}
                        onChange={(e) =>
                          setSysCfg({ ...sysCfg, traffic_retention_days: Number(e.target.value) || 14 })
                        }
                        className="w-full px-3 py-1.5 rounded-lg bg-[#1f1f1d] border border-white/[0.08] font-mono"
                      />
                    </label>
                    <label className="space-y-1 sm:col-span-2">
                      <span className="text-[var(--text-muted)]">捕获 MIME 过滤白名单</span>
                      <input
                        value={sysCfg.traffic_filter_mime}
                        onChange={(e) => setSysCfg({ ...sysCfg, traffic_filter_mime: e.target.value })}
                        className="w-full px-3 py-1.5 rounded-lg bg-[#1f1f1d] border border-white/[0.08] font-mono"
                      />
                    </label>
                  </div>
                </div>

                <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-4 space-y-3">
                  <div className="text-[13px] font-medium">DNSLog / Interactsh 带外探测</div>
                  <div className="grid grid-cols-1 sm:grid-cols-3 gap-3 text-[12px]">
                    <label className="space-y-1">
                      <span className="text-[var(--text-muted)]">DNSLog 域名</span>
                      <input
                        value={sysCfg.dnslog_domain}
                        onChange={(e) => setSysCfg({ ...sysCfg, dnslog_domain: e.target.value })}
                        placeholder="oob.example.test"
                        className="w-full px-3 py-1.5 rounded-lg bg-[#1f1f1d] border border-white/[0.08] font-mono"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[var(--text-muted)]">Interactsh Server</span>
                      <input
                        value={sysCfg.interactsh_server}
                        onChange={(e) => setSysCfg({ ...sysCfg, interactsh_server: e.target.value })}
                        placeholder="oast.example.test"
                        className="w-full px-3 py-1.5 rounded-lg bg-[#1f1f1d] border border-white/[0.08] font-mono"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[var(--text-muted)]">Interactsh Token</span>
                      <input
                        type="password"
                        value={sysCfg.interactsh_token}
                        onChange={(e) => setSysCfg({ ...sysCfg, interactsh_token: e.target.value })}
                        className="w-full px-3 py-1.5 rounded-lg bg-[#1f1f1d] border border-white/[0.08] font-mono"
                      />
                    </label>
                  </div>
                  <div className="flex justify-end">
                    <button
                      type="button"
                      onClick={() => void saveSysCfg(sysCfg)}
                      className="px-4 py-1.5 rounded-lg bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[12px] font-medium"
                    >
                      保存网络配置
                    </button>
                  </div>
                </div>
              </div>
            )}

            {activeSection === "privacy_notify" && sysCfg && (
              <div className="space-y-4">
                <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-4 space-y-3 text-[12px]">
                  <div className="text-[13px] font-medium">Webhook / 飞书 / 钉钉 / 企业微信漏洞推送</div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                    <label className="space-y-1">
                      <span className="text-[var(--text-muted)]">通用 Webhook URL</span>
                      <input
                        value={sysCfg.webhook_url}
                        onChange={(e) => setSysCfg({ ...sysCfg, webhook_url: e.target.value })}
                        placeholder="https://hooks.example.test/handler"
                        className="w-full px-3 py-1.5 rounded-lg bg-[#1f1f1d] border border-white/[0.08] font-mono"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[var(--text-muted)]">飞书机器人 Webhook</span>
                      <input
                        value={sysCfg.feishu_webhook}
                        onChange={(e) => setSysCfg({ ...sysCfg, feishu_webhook: e.target.value })}
                        className="w-full px-3 py-1.5 rounded-lg bg-[#1f1f1d] border border-white/[0.08] font-mono"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[var(--text-muted)]">钉钉机器人 Webhook</span>
                      <input
                        value={sysCfg.dingtalk_webhook}
                        onChange={(e) => setSysCfg({ ...sysCfg, dingtalk_webhook: e.target.value })}
                        className="w-full px-3 py-1.5 rounded-lg bg-[#1f1f1d] border border-white/[0.08] font-mono"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[var(--text-muted)]">企业微信机器人 Webhook</span>
                      <input
                        value={sysCfg.wecom_webhook}
                        onChange={(e) => setSysCfg({ ...sysCfg, wecom_webhook: e.target.value })}
                        className="w-full px-3 py-1.5 rounded-lg bg-[#1f1f1d] border border-white/[0.08] font-mono"
                      />
                    </label>
                  </div>
                  <div className="flex items-center justify-between pt-2">
                    <div className="flex items-center gap-4 text-[12px]">
                      <label className="inline-flex items-center gap-1.5">
                        <input
                          type="checkbox"
                          checked={sysCfg.notify_on_confirmed}
                          onChange={(e) =>
                            setSysCfg({ ...sysCfg, notify_on_confirmed: e.target.checked })
                          }
                        />
                        <span>JEV 确认发现时推送</span>
                      </label>
                      <label className="inline-flex items-center gap-1.5">
                        <input
                          type="checkbox"
                          checked={sysCfg.notify_on_approval}
                          onChange={(e) =>
                            setSysCfg({ ...sysCfg, notify_on_approval: e.target.checked })
                          }
                        />
                        <span>等待高危审批时提醒</span>
                      </label>
                    </div>
                    <button
                      type="button"
                      onClick={() => void saveSysCfg(sysCfg)}
                      className="px-4 py-1.5 rounded-lg bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[12px] font-medium"
                    >
                      保存推送配置
                    </button>
                  </div>
                </div>
              </div>
            )}

            {activeSection === "backup_export" && (
              <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-5 space-y-3">
                <div className="text-[13.5px] font-medium">项目 `.tar.zst` 一键备份与配置迁移</div>
                <p className="text-[12px] text-[var(--text-muted)]">
                  通过单核 `handler-core::pivot_ledger` 提供的 zstd 完整性打包引擎，支持对工作区、记忆与配置进行 SHA-256 校验归档与跨机恢复。也可在 CLI 执行 `handler project backup` / `handler project restore`。
                </p>
              </div>
            )}

            {activeSection === "developer_about" && (
              <div className="space-y-4">
                {v080Cfg && (
                  <div className="rounded-xl border border-white/[0.07] bg-[#282826] p-4 flex items-center justify-between">
                    <div>
                      <div className="text-[13px] font-medium">
                        Prompt 落盘调试（`HANDLER_DUMP_PROMPTS`）
                      </div>
                      <p className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                        将每次发往模型的 6 层 `system[]` + `messages[]` + `tools[]` 记录到 `~/.handler/dump-prompts/` 供 `/context` 与对照实验分析。
                      </p>
                    </div>
                    <input
                      type="checkbox"
                      checked={v080Cfg.dump_prompts_enabled ?? false}
                      onChange={(e) =>
                        void saveV080Cfg({ dump_prompts_enabled: e.target.checked })
                      }
                      className="w-4 h-4 accent-[var(--accent-coral)]"
                    />
                  </div>
                )}
                {renderLegacySettingsTab("about")}
              </div>
            )}

            {(activeSection === "appearance" ||
              activeSection === "models_routing" ||
              activeSection === "jev_judge" ||
              activeSection === "memory_kb" ||
              activeSection === "browser_ext") &&
              currentItem.legacyTab &&
              renderLegacySettingsTab(currentItem.legacyTab)}
          </div>
        </div>
      </div>
    </div>,
    document.body,
  );
};
