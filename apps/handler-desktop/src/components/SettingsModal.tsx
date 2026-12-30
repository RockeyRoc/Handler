import React, { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import {
  BarChart2,
  Cpu,
  Globe,
  Info,
  KeyRound,
  Palette,
  RefreshCw,
  Search,
  Sliders,
  Table2,
  User,
  Users,
  X,
} from "lucide-react";
import {
  v080Rpc,
  type ProjectUsageSummaryDto,
  type ScopeSentryConfigDto,
  type SystemSettingsV091Dto,
  type V080Config,
} from "../api/v080Rpc";
import { CapsuleSelect } from "./CapsuleSelect";
import type { SettingsTab, UserProfileDto } from "../types/handler";

export type SettingsModalSectionId =
  | "account_team"
  | "token_usage"
  | "general_concurrency"
  | "appearance"
  | "models_routing"
  | "browser_ext"
  | "developer_about";

interface SettingsNavItem {
  id: SettingsModalSectionId;
  group: string;
  label: string;
  keywords: string;
  icon: React.ReactNode;
  legacyTab?: SettingsTab;
}

/**
 * Unified Single-Sidebar Settings Navigation (v0.9.11 — zero nested sidebars):
 * - 账户与团队：账号（图5）、用量（图6）
 * - 通用与外观：通用（图8）、外观（图7）
 * - 模型与裁决：模型与网关（图9 + 集中全部 API 配置）
 * - 集成：浏览器
 * - 开发者与关于：关于
 */
const NAV_ITEMS: SettingsNavItem[] = [
  {
    id: "account_team",
    group: "账户与团队",
    label: "账号",
    keywords: "account profile avatar 账号 头像 昵称 团队 team",
    icon: <User className="w-4 h-4 stroke-[1.75]" />,
  },
  {
    id: "token_usage",
    group: "账户与团队",
    label: "用量",
    keywords: "usage token 账本 缓存 cache cost 每日 柱状图",
    icon: <BarChart2 className="w-4 h-4 stroke-[1.75]" />,
  },
  {
    id: "general_concurrency",
    group: "通用与外观",
    label: "通用",
    keywords: "general concurrency 并发 100 超时 工作目录 shell 网关端口",
    icon: <Sliders className="w-4 h-4 stroke-[1.75]" />,
    legacyTab: "general",
  },
  {
    id: "appearance",
    group: "通用与外观",
    label: "外观",
    keywords: "appearance theme dark light 主题 深色 浅色 密度",
    icon: <Palette className="w-4 h-4 stroke-[1.75]" />,
    legacyTab: "theme",
  },
  {
    id: "models_routing",
    group: "模型与裁决",
    label: "模型与网关",
    keywords: "model llm provider api key 路由 jev 裁决 scopesentry dnslog interactsh webhook",
    icon: <Cpu className="w-4 h-4 stroke-[1.75]" />,
    legacyTab: "models",
  },
  {
    id: "browser_ext",
    group: "集成",
    label: "浏览器",
    keywords: "browser chromium cdp proxy 扩展 集成",
    icon: <Globe className="w-4 h-4 stroke-[1.75]" />,
    legacyTab: "browser",
  },
  {
    id: "developer_about",
    group: "开发者与关于",
    label: "关于",
    keywords: "about developer dump prompts 版本 0.9.12 更新 日志",
    icon: <Info className="w-4 h-4 stroke-[1.75]" />,
    legacyTab: "about",
  },
];

interface SettingsModalProps {
  open: boolean;
  initialSection?: SettingsModalSectionId;
  onClose: () => void;
  /** Renders the full existing SettingsView in `embedded` mode (no inner sidebar). */
  renderLegacySettingsTab: (tab: SettingsTab) => React.ReactNode;
  userProfile?: UserProfileDto | null;
  onOpenProfileModal?: () => void;
  onOpenTeamModal?: () => void;
  egressLocked?: boolean;
  onToggleEgressLock?: () => void;
  onStatusToast?: (msg: string) => void;
}

function fmtTokens(n: number): string {
  if (!n) return "0";
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}K`;
  return String(n);
}

function fmtInt(n: number): string {
  return Math.round(n || 0).toLocaleString();
}

export const SettingsModal: React.FC<SettingsModalProps> = ({
  open,
  initialSection = "account_team",
  onClose,
  renderLegacySettingsTab,
  userProfile,
  onOpenProfileModal,
  onOpenTeamModal,
  egressLocked = false,
  onToggleEgressLock,
  onStatusToast,
}) => {
  const [activeSection, setActiveSection] = useState<SettingsModalSectionId>(initialSection);
  const [search, setSearch] = useState("");
  const [usageRange, setUsageRange] = useState<"today" | "7d" | "30d" | "all">("30d");
  const [usageViewMode, setUsageViewMode] = useState<"chart" | "table">("chart");
  const [globalUsage, setGlobalUsage] = useState<ProjectUsageSummaryDto | null>(null);
  const [usageUpdatedAt, setUsageUpdatedAt] = useState<string>("刚刚");
  const [v080Cfg, setV080Cfg] = useState<V080Config | null>(null);
  const [sysCfg, setSysCfg] = useState<SystemSettingsV091Dto | null>(null);
  const [scopeSentryCfg, setScopeSentryCfg] = useState<ScopeSentryConfigDto>({
    mcp_url: "",
    api_key: "",
    connected: false,
    synced_count: 0,
  });
  const [savingApi, setSavingApi] = useState(false);

  // Image 5 local profile preferences (synced with localStorage & UserProfileModal)
  const [callMeName, setCallMeName] = useState<string>(() => {
    try {
      return localStorage.getItem("handler.profile.callMe") || "";
    } catch {
      return "";
    }
  });
  const [greetByName, setGreetByName] = useState<boolean>(() => {
    try {
      return localStorage.getItem("handler.profile.greetByName") !== "false";
    } catch {
      return true;
    }
  });
  const [workRole, setWorkRole] = useState<string>(() => {
    try {
      return localStorage.getItem("handler.profile.workRole") || "";
    } catch {
      return "";
    }
  });

  useEffect(() => {
    if (open) setActiveSection(initialSection);
  }, [open, initialSection]);

  useEffect(() => {
    if (userProfile?.nickname && !callMeName) {
      setCallMeName(userProfile.nickname);
    }
  }, [userProfile?.nickname, callMeName]);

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
    void v080Rpc<ScopeSentryConfigDto>("scopesentry/config/get")
      .then((res) => setScopeSentryCfg(res))
      .catch(() => {});
  }, [open]);

  const loadUsage = () => {
    void v080Rpc<ProjectUsageSummaryDto>("usage/project_summary", {
      project_id: "*",
      range: usageRange,
    })
      .then((res) => {
        setGlobalUsage(res);
        setUsageUpdatedAt("不到 1 分钟前");
      })
      .catch(() => setGlobalUsage(null));
  };

  useEffect(() => {
    if (!open || activeSection !== "token_usage") return;
    loadUsage();
    // eslint-disable-next-line react-hooks/exhaustive-deps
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

  const handleSaveProfilePrefs = (nextName: string, nextGreet: boolean, nextRole: string) => {
    setCallMeName(nextName);
    setGreetByName(nextGreet);
    setWorkRole(nextRole);
    try {
      localStorage.setItem("handler.profile.callMe", nextName);
      localStorage.setItem("handler.profile.greetByName", String(nextGreet));
      localStorage.setItem("handler.profile.workRole", nextRole);
    } catch {
      // ignore storage quota errors
    }
  };

  const handleSaveUnifiedApiIntegrations = async () => {
    setSavingApi(true);
    try {
      if (sysCfg) {
        await v080Rpc("config/system_settings/set", sysCfg as unknown as Record<string, unknown>);
      }
      await v080Rpc("scopesentry/config/set", scopeSentryCfg as unknown as Record<string, unknown>);
      if (v080Cfg) {
        await v080Rpc("config/set", { config: v080Cfg });
      }
      onStatusToast?.("全部 API 与外部服务配置已保存");
    } catch (e) {
      onStatusToast?.(`保存失败: ${String(e)}`);
    } finally {
      setSavingApi(false);
    }
  };

  if (!open) return null;

  const activeNav = NAV_ITEMS.find((i) => i.id === activeSection) ?? NAV_ITEMS[0];
  const dailyPoints = globalUsage?.daily_series ?? [];
  const maxDailyTok = Math.max(1, ...dailyPoints.map((d) => d.input_tokens + d.output_tokens));

  return createPortal(
    <div
      className="fixed inset-0 z-[220] flex items-center justify-center bg-black/55 backdrop-blur-[2px] p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="w-[min(980px,92vw)] h-[min(760px,88vh)] rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-strong)] shadow-2xl overflow-hidden flex flex-col">
        {/* Top Modal Header (matching Figure 5/6) */}
        <div className="h-12 px-5 border-b border-[var(--border-subtle)] flex items-center justify-between shrink-0 bg-[var(--bg-rail)]/60">
          <span className="text-[14px] font-medium text-[var(--text-primary)]">设置</span>
          <button
            type="button"
            onClick={onClose}
            className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
            title="关闭 (Esc)"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Single-Sidebar Split Body (Zero nested sidebar fragmentation) */}
        <div className="flex-1 min-h-0 flex overflow-hidden">
          {/* Left Unified Navigation */}
          <aside className="w-[216px] shrink-0 bg-[var(--bg-rail)] border-r border-[var(--border-subtle)] flex flex-col p-3 gap-3">
            <div className="relative">
              <Search className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-2.5 top-1/2 -translate-y-1/2" />
              <input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder="搜索设置..."
                className="w-full pl-8 pr-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--border-strong)]"
              />
            </div>

            <nav className="flex-1 overflow-y-auto space-y-4 pr-0.5">
              {grouped.map(([group, items], gIdx) => (
                <div key={group} className="space-y-0.5">
                  {gIdx > 0 && <div className="mb-2.5 border-t border-[var(--border-subtle)]" />}
                  <div className="px-2.5 pb-1 text-[10.5px] font-medium text-[var(--text-muted)] tracking-wide">
                    {group}
                  </div>
                  {items.map((item) => {
                    const active = item.id === activeSection;
                    return (
                      <button
                        key={item.id}
                        type="button"
                        onClick={() => setActiveSection(item.id)}
                        className={`w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[12.5px] text-left transition-colors ${
                          active
                            ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-medium"
                            : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
                        }`}
                      >
                        <span className="text-[var(--text-secondary)] shrink-0">{item.icon}</span>
                        <span className="truncate">{item.label}</span>
                      </button>
                    );
                  })}
                </div>
              ))}
            </nav>
          </aside>

          {/* Right Content Pane */}
          <div className="flex-1 min-w-0 overflow-y-auto px-7 py-6">
            {/* 1. 账号 (Image 5 Claude Desktop Account layout) */}
            {activeSection === "account_team" && (
              <div className="max-w-2xl space-y-6">
                <div>
                  <h2 className="text-[15px] font-semibold text-[var(--text-primary)]">个人资料</h2>
                </div>

                <div className="divide-y divide-[var(--border-subtle)] border-y border-[var(--border-subtle)]">
                  <div className="py-4 flex items-center justify-between gap-4">
                    <div>
                      <div className="text-[13px] text-[var(--text-primary)]">个人头像</div>
                      <div className="text-[11.5px] text-[var(--text-muted)]">
                        点击编辑头像、昵称与本地签名资料
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => onOpenProfileModal?.()}
                      className="w-10 h-10 rounded-full bg-[var(--bg-card)] border border-[var(--border-strong)] hover:bg-[var(--bg-card-hover)] flex items-center justify-center text-[var(--text-primary)] text-[13px] font-semibold overflow-hidden transition"
                      title="编辑头像与资料"
                    >
                      {userProfile?.avatar_data_url ? (
                        <img
                          src={userProfile.avatar_data_url}
                          alt={callMeName || userProfile.nickname || "Avatar"}
                          className="w-full h-full object-cover"
                        />
                      ) : (
                        (callMeName || userProfile?.nickname || "H").slice(0, 1).toUpperCase()
                      )}
                    </button>
                  </div>

                  <div className="py-4 flex items-center justify-between gap-4">
                    <label className="text-[13px] text-[var(--text-primary)]">
                      希望 Handler 如何称呼你？
                    </label>
                    <input
                      value={callMeName}
                      onChange={(e) => handleSaveProfilePrefs(e.target.value, greetByName, workRole)}
                      placeholder="例如 Operator / 安全研究员"
                      className="w-60 px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[12.5px] text-[var(--text-primary)]"
                    />
                  </div>

                  <div className="py-4 flex items-center justify-between gap-4">
                    <span className="text-[13px] text-[var(--text-primary)]">
                      在欢迎页按名称向你问好
                    </span>
                    <button
                      type="button"
                      role="switch"
                      aria-checked={greetByName}
                      onClick={() => handleSaveProfilePrefs(callMeName, !greetByName, workRole)}
                      className={`w-10 h-5 rounded-full transition-colors p-0.5 ${
                        greetByName ? "bg-[#3b82f6]" : "bg-[var(--bg-card)] border border-[var(--border-strong)]"
                      }`}
                    >
                      <span
                        className={`block w-4 h-4 rounded-full bg-white transition-transform ${
                          greetByName ? "translate-x-5" : "translate-x-0"
                        }`}
                      />
                    </button>
                  </div>

                  <div className="py-4 flex items-center justify-between gap-4">
                    <label className="text-[13px] text-[var(--text-primary)]">
                      你的主要工作方向
                    </label>
                    <CapsuleSelect
                      size="sm"
                      value={workRole}
                      onChange={(v) => handleSaveProfilePrefs(callMeName, greetByName, v)}
                      options={[
                        { value: "", label: "请选择" },
                        { value: "pentest", label: "渗透测试 / SRC 漏洞挖掘" },
                        { value: "ctf", label: "CTF 竞赛 / 安全研究" },
                        { value: "appsec", label: "白盒代码审计 / AppSec" },
                        { value: "redteam", label: "红队演练与攻防编排" },
                      ]}
                      className="w-56"
                    />
                  </div>
                </div>

                {/* LAN Red-Team Collaboration Card */}
                <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-card)] p-4 flex items-center justify-between gap-4">
                  <div className="flex items-center gap-3">
                    <Users className="w-4 h-4 text-[var(--text-secondary)] shrink-0" />
                    <div>
                      <div className="text-[13px] font-medium text-[var(--text-primary)]">
                        局域网红队协同房间
                      </div>
                      <div className="text-[11.5px] text-[var(--text-muted)]">
                        创建或加入局域网团队空间，共享项目资产、漏洞节点与认领锁
                      </div>
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => onOpenTeamModal?.()}
                    className="px-3.5 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-strong)] text-[12px] text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] shrink-0"
                  >
                    管理团队
                  </button>
                </div>
              </div>
            )}

            {/* 2. 用量 (Image 6 Claude Desktop Daily Token Usage Chart + Breakdown Table) */}
            {activeSection === "token_usage" && (
              <div className="max-w-3xl space-y-4">
                <div className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-card)] p-5 space-y-5">
                  <div className="flex flex-wrap items-start justify-between gap-3">
                    <div>
                      <div className="text-[13px] font-medium text-[var(--text-primary)]">
                        每日 Token 消耗（按任务与模型）
                      </div>
                      <div className="mt-1 flex items-baseline gap-2">
                        <span className="text-[24px] font-semibold font-mono text-[var(--text-primary)] tracking-tight">
                          {fmtTokens((globalUsage?.input_tokens ?? 0) + (globalUsage?.output_tokens ?? 0))}
                        </span>
                        <span className="text-[12.5px] text-[var(--text-muted)]">
                          input and output tokens
                        </span>
                      </div>
                    </div>

                    <div className="flex items-center gap-2">
                      <CapsuleSelect
                        size="xs"
                        value={usageRange}
                        onChange={(v) => setUsageRange(v as "today" | "7d" | "30d" | "all")}
                        options={[
                          { value: "today", label: "今日" },
                          { value: "7d", label: "近 7 天" },
                          { value: "30d", label: "近 30 天" },
                          { value: "all", label: "全部累计" },
                        ]}
                        className="min-w-[104px]"
                      />

                      <div className="inline-flex rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-0.5">
                        <button
                          type="button"
                          onClick={() => setUsageViewMode("chart")}
                          className={`p-1 rounded-full transition ${
                            usageViewMode === "chart"
                              ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
                              : "text-[var(--text-muted)]"
                          }`}
                          title="每日柱状图"
                        >
                          <BarChart2 className="w-3.5 h-3.5" />
                        </button>
                        <button
                          type="button"
                          onClick={() => setUsageViewMode("table")}
                          className={`p-1 rounded-full transition ${
                            usageViewMode === "table"
                              ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)]"
                              : "text-[var(--text-muted)]"
                          }`}
                          title="分模型柱状图"
                        >
                          <Table2 className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    </div>
                  </div>

                  {/* Coral Daily Bar Chart matching Image 6 (always renders bar-chart axes) */}
                  {usageViewMode === "chart" && (
                    <div className="pt-2">
                      {(() => {
                        const bars =
                          dailyPoints.length > 0
                            ? dailyPoints.slice(-30)
                            : Array.from({ length: 7 }, (_, i) => {
                                const d = new Date();
                                d.setDate(d.getDate() - (6 - i));
                                const day = d.toISOString().slice(0, 10);
                                return { day, input_tokens: 0, output_tokens: 0, cache_read_tokens: 0 };
                              });
                        const hasAny = dailyPoints.length > 0;
                        return (
                          <div className="space-y-2 relative">
                            {!hasAny && (
                              <div className="pointer-events-none absolute inset-x-0 top-12 text-center text-[12px] text-[var(--text-muted)]">
                                暂无此时间段内的真实模型调用记录
                              </div>
                            )}
                            <div className="h-40 flex items-end gap-2 px-1 border-b border-[var(--border-subtle)] pb-1">
                              {bars.map((pt) => {
                                const io = pt.input_tokens + pt.output_tokens;
                                const pct = io > 0 ? Math.max(6, Math.round((io / maxDailyTok) * 100)) : 3;
                                return (
                                  <div
                                    key={pt.day}
                                    className="flex-1 min-w-[8px] h-full flex items-end justify-center group relative"
                                    title={`${pt.day}\nInput: ${fmtInt(pt.input_tokens)}\nOutput: ${fmtInt(pt.output_tokens)}\nCache read: ${fmtInt(pt.cache_read_tokens)}`}
                                  >
                                    <div
                                      style={{ height: `${pct}%` }}
                                      className={`w-full max-w-[32px] rounded-t-md transition-colors ${
                                        io > 0
                                          ? "bg-[#d96b27] group-hover:bg-[#ea7a33]"
                                          : "bg-[var(--border-subtle)]"
                                      }`}
                                    />
                                  </div>
                                );
                              })}
                            </div>
                            <div className="flex items-center justify-between text-[10.5px] font-mono text-[var(--text-muted)] px-1">
                              <span>{bars[0]?.day}</span>
                              {bars.length > 2 && (
                                <span>{bars[Math.floor(bars.length / 2)]?.day}</span>
                              )}
                              <span>{bars[bars.length - 1]?.day}</span>
                            </div>
                          </div>
                        );
                      })()}
                    </div>
                  )}

                  {/* Claude-style Model Usage Cards Grid when switched to Box/Table icon */}
                  {usageViewMode === "table" && (
                    <div className="pt-2">
                      {(() => {
                        const modelBars = globalUsage?.by_model ?? [];
                        const grandTotal = Math.max(
                          1,
                          modelBars.reduce(
                            (acc, m) => acc + m.input_tokens + m.output_tokens + m.cache_read_tokens,
                            0,
                          ),
                        );
                        if (modelBars.length === 0) {
                          return (
                            <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                              <div className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-4 space-y-2">
                                <div className="text-[12.5px] font-medium text-[var(--text-primary)]">
                                  Tasks（全部会话汇总）
                                </div>
                                <div className="text-[20px] font-semibold font-mono text-[var(--text-primary)]">
                                  {fmtTokens((globalUsage?.input_tokens ?? 0) + (globalUsage?.output_tokens ?? 0))}
                                </div>
                                <div className="text-[11px] text-[var(--text-muted)]">
                                  暂无分模型调用明细记录
                                </div>
                              </div>
                            </div>
                          );
                        }
                        return (
                          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                            {modelBars.map((m) => {
                              const tot = m.input_tokens + m.output_tokens + m.cache_read_tokens;
                              const sharePct = Math.max(4, Math.round((tot / grandTotal) * 100));
                              const cachePct =
                                m.input_tokens + m.cache_read_tokens > 0
                                  ? Math.round(
                                      (m.cache_read_tokens / (m.input_tokens + m.cache_read_tokens)) * 100,
                                    )
                                  : 0;
                              return (
                                <div
                                  key={`${m.provider}/${m.model}`}
                                  className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] p-4 space-y-2.5"
                                >
                                  <div className="flex items-center justify-between gap-2">
                                    <span className="inline-flex items-center gap-2 min-w-0">
                                      <span className="w-2.5 h-2.5 rounded-sm bg-[#d96b27] shrink-0" />
                                      <span className="text-[12.5px] font-medium text-[var(--text-primary)] truncate">
                                        {m.model}
                                      </span>
                                    </span>
                                    <span className="text-[10.5px] font-mono text-[var(--text-muted)] shrink-0">
                                      {m.calls} 次
                                    </span>
                                  </div>
                                  <div className="flex items-baseline justify-between font-mono">
                                    <span className="text-[18px] font-semibold text-[var(--text-primary)]">
                                      {fmtTokens(tot)}
                                    </span>
                                    <span className="text-[11px] text-[var(--text-muted)]">
                                      {m.provider} · 占比 {sharePct}%
                                    </span>
                                  </div>
                                  <div className="h-1.5 rounded-full bg-[var(--bg-card)] overflow-hidden">
                                    <div
                                      style={{ width: `${sharePct}%` }}
                                      className="h-full rounded-full bg-[#d96b27]"
                                    />
                                  </div>
                                  <div className="grid grid-cols-3 gap-2 pt-1 text-[10.5px] font-mono text-[var(--text-muted)]">
                                    <div>
                                      <div className="text-[10px]">Input</div>
                                      <div className="text-[var(--text-secondary)]">{fmtInt(m.input_tokens)}</div>
                                    </div>
                                    <div>
                                      <div className="text-[10px]">Output</div>
                                      <div className="text-[var(--text-secondary)]">{fmtInt(m.output_tokens)}</div>
                                    </div>
                                    <div>
                                      <div className="text-[10px]">Cache {cachePct}%</div>
                                      <div className="text-[var(--text-secondary)]">{fmtInt(m.cache_read_tokens)}</div>
                                    </div>
                                  </div>
                                </div>
                              );
                            })}
                          </div>
                        );
                      })()}
                    </div>
                  )}

                  {/* Summary Table matching Image 6 (`Product/Model | Input | Output | Cache read | Cache write | Cache Hit`) */}
                  <div className="overflow-x-auto">
                    <table className="w-full text-[12px]">
                      <thead>
                        <tr className="text-[11px] text-[var(--text-muted)] border-b border-[var(--border-subtle)]">
                          <th className="py-2 text-left font-normal">模型 / 来源</th>
                          <th className="py-2 text-right font-normal">Input</th>
                          <th className="py-2 text-right font-normal">Output</th>
                          <th className="py-2 text-right font-normal">Cache read</th>
                          <th className="py-2 text-right font-normal">Cache write</th>
                          <th className="py-2 text-right font-normal">KV 命中</th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-[var(--border-subtle)] font-mono">
                        <tr>
                          <td className="py-2.5 font-sans flex items-center gap-2 text-[var(--text-primary)]">
                            <span className="w-2.5 h-2.5 rounded-sm bg-[#d96b27] shrink-0" />
                            <span>Tasks（全部会话汇总）</span>
                          </td>
                          <td className="py-2.5 text-right text-[var(--text-primary)]">
                            {fmtInt(globalUsage?.input_tokens ?? 0)}
                          </td>
                          <td className="py-2.5 text-right text-[var(--text-primary)]">
                            {fmtInt(globalUsage?.output_tokens ?? 0)}
                          </td>
                          <td className="py-2.5 text-right text-[var(--text-primary)]">
                            {fmtInt(globalUsage?.cache_read_tokens ?? 0)}
                          </td>
                          <td className="py-2.5 text-right text-[var(--text-secondary)]">
                            {fmtInt(globalUsage?.cache_write_tokens ?? 0)}
                          </td>
                          <td className="py-2.5 text-right text-[var(--text-secondary)]">
                            {(globalUsage?.cache_hit_pct ?? 0).toFixed(1)}%
                          </td>
                        </tr>
                        {(globalUsage?.by_model ?? []).map((m) => (
                          <tr key={`${m.provider}/${m.model}`}>
                            <td className="py-2 text-[var(--text-secondary)] pl-4">
                              {m.provider}/{m.model}
                            </td>
                            <td className="py-2 text-right text-[var(--text-secondary)]">
                              {fmtInt(m.input_tokens)}
                            </td>
                            <td className="py-2 text-right text-[var(--text-secondary)]">
                              {fmtInt(m.output_tokens)}
                            </td>
                            <td className="py-2 text-right text-[var(--text-secondary)]">
                              {fmtInt(m.cache_read_tokens)}
                            </td>
                            <td className="py-2 text-right text-[var(--text-muted)]">0</td>
                            <td className="py-2 text-right text-[var(--text-muted)]">
                              {m.calls} 次
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>

                  <div className="text-[11.5px] text-[var(--text-muted)] pt-1">
                    仅统计本机 <code className="font-mono">handler.db</code> 中记录的真实模型用量。
                  </div>
                </div>

                <button
                  type="button"
                  onClick={loadUsage}
                  className="inline-flex items-center gap-2 text-[12px] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                >
                  <RefreshCw className="w-3.5 h-3.5" />
                  <span>最近更新：{usageUpdatedAt}</span>
                </button>
              </div>
            )}

            {/* 3. 通用 (Image 8 — directly rendered via embedded SettingsView, zero nested sidebar) */}
            {activeSection === "general_concurrency" && (
              <div className="space-y-5">
                {renderLegacySettingsTab("general")}
              </div>
            )}

            {/* 4. 外观 (Image 7 — directly rendered via embedded SettingsView, zero nested sidebar) */}
            {activeSection === "appearance" && (
              <div className="space-y-5">
                {renderLegacySettingsTab("theme")}
              </div>
            )}

            {/* 5. 模型与网关 (Image 9 + ALL API Key / External Service API Configs consolidated here!) */}
            {activeSection === "models_routing" && (
              <div className="space-y-6">
                {renderLegacySettingsTab("models")}

                {/* Unified External Services & Security APIs Vault (ScopeSentry / DNSLog / Interactsh / Upstream Proxy / Webhooks) */}
                <div className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-card)] p-5 space-y-4">
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div className="flex items-center gap-2">
                      <KeyRound className="w-4 h-4 text-[var(--text-secondary)]" />
                      <div>
                        <h3 className="text-[14px] font-semibold text-[var(--text-primary)]">
                          外部集成与安全工具 API 集中配置
                        </h3>
                        <p className="text-[11.5px] text-[var(--text-muted)]">
                          所有第三方接口密钥、资产测绘 API、OOB 探测凭据与推送 Webhook 均统一在此管理
                        </p>
                      </div>
                    </div>
                    <button
                      type="button"
                      disabled={savingApi}
                      onClick={() => void handleSaveUnifiedApiIntegrations()}
                      className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[12px] font-medium disabled:opacity-50"
                    >
                      {savingApi ? "保存中..." : "保存全部 API 配置"}
                    </button>
                  </div>

                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 text-[12px]">
                    <label className="space-y-1">
                      <span className="text-[11.5px] text-[var(--text-secondary)]">ScopeSentry MCP / API URL</span>
                      <input
                        value={scopeSentryCfg.mcp_url}
                        onChange={(e) => setScopeSentryCfg({ ...scopeSentryCfg, mcp_url: e.target.value })}
                        placeholder="http://198.51.100.10:8082/mcp"
                        className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[11.5px] text-[var(--text-secondary)]">ScopeSentry API Key</span>
                      <input
                        type="password"
                        value={scopeSentryCfg.api_key}
                        onChange={(e) => setScopeSentryCfg({ ...scopeSentryCfg, api_key: e.target.value })}
                        placeholder="sk-scopesentry-..."
                        className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono"
                      />
                    </label>

                    <label className="space-y-1">
                      <span className="text-[11.5px] text-[var(--text-secondary)]">上游抓包代理地址</span>
                      <input
                        value={sysCfg?.upstream_proxy ?? ""}
                        onChange={(e) =>
                          setSysCfg((prev) => ({ ...(prev ?? ({} as SystemSettingsV091Dto)), upstream_proxy: e.target.value }))
                        }
                        placeholder="http://127.0.0.1:8080"
                        className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[11.5px] text-[var(--text-secondary)]">DNSLog / OOB 域名</span>
                      <input
                        value={sysCfg?.dnslog_domain ?? ""}
                        onChange={(e) =>
                          setSysCfg((prev) => ({ ...(prev ?? ({} as SystemSettingsV091Dto)), dnslog_domain: e.target.value }))
                        }
                        placeholder="oob.example.test"
                        className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono"
                      />
                    </label>

                    <label className="space-y-1">
                      <span className="text-[11.5px] text-[var(--text-secondary)]">Interactsh Server</span>
                      <input
                        value={sysCfg?.interactsh_server ?? ""}
                        onChange={(e) =>
                          setSysCfg((prev) => ({ ...(prev ?? ({} as SystemSettingsV091Dto)), interactsh_server: e.target.value }))
                        }
                        placeholder="oast.example.test"
                        className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[11.5px] text-[var(--text-secondary)]">Interactsh API Token</span>
                      <input
                        type="password"
                        value={sysCfg?.interactsh_token ?? ""}
                        onChange={(e) =>
                          setSysCfg((prev) => ({ ...(prev ?? ({} as SystemSettingsV091Dto)), interactsh_token: e.target.value }))
                        }
                        placeholder="token"
                        className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono"
                      />
                    </label>

                    <label className="space-y-1">
                      <span className="text-[11.5px] text-[var(--text-secondary)]">飞书 Webhook URL</span>
                      <input
                        value={sysCfg?.feishu_webhook ?? ""}
                        onChange={(e) =>
                          setSysCfg((prev) => ({ ...(prev ?? ({} as SystemSettingsV091Dto)), feishu_webhook: e.target.value }))
                        }
                        placeholder="https://open.feishu.cn/open-apis/bot/v2/hook/..."
                        className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="text-[11.5px] text-[var(--text-secondary)]">钉钉 / 企业微信 / 通用 Webhook</span>
                      <input
                        value={sysCfg?.webhook_url ?? ""}
                        onChange={(e) =>
                          setSysCfg((prev) => ({ ...(prev ?? ({} as SystemSettingsV091Dto)), webhook_url: e.target.value }))
                        }
                        placeholder="https://hooks.example.test/handler"
                        className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono"
                      />
                    </label>
                  </div>

                  {onToggleEgressLock && (
                    <div className="pt-2 border-t border-[var(--border-subtle)] flex items-center justify-between">
                      <span className="text-[12px] text-[var(--text-secondary)]">
                        离线断网锁（禁止外部云 API 与在线出网请求）
                      </span>
                      <button
                        type="button"
                        onClick={onToggleEgressLock}
                        className={`px-3 py-1 rounded-lg text-[11.5px] font-medium border transition ${
                          egressLocked
                            ? "bg-amber-500/15 border-amber-500/40 text-amber-300"
                            : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-secondary)]"
                        }`}
                      >
                        {egressLocked ? "已锁定离线" : "允许出网"}
                      </button>
                    </div>
                  )}
                </div>
              </div>
            )}

            {/* 6. 浏览器 (集成) */}
            {activeSection === "browser_ext" && (
              <div className="space-y-5">
                {renderLegacySettingsTab("browser")}
              </div>
            )}

            {/* 7. 关于 (开发者与关于) */}
            {activeSection === "developer_about" && (
              <div className="space-y-5">
                {renderLegacySettingsTab("about")}
              </div>
            )}

            {/* Safety fallback */}
            {!activeNav && null}
          </div>
        </div>
      </div>
    </div>,
    document.body,
  );
};
