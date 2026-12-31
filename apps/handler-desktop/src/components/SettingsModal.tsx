import React, { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import {
  BarChart2,
  Check,
  Cpu,
  Globe,
  Info,
  KeyRound,
  Network,
  Palette,
  Plus,
  Radio,
  RefreshCw,
  Search,
  Sliders,
  Table2,
  Trash2,
  User,
  Users,
  X,
} from "lucide-react";
import {
  memoryGetEmbeddingConfig,
  memoryTestAndSyncEmbeddings,
  memoryUpdateEmbeddingConfig,
  type EmbeddingSyncReportDto,
} from "../api/bridge";
import {
  v080Rpc,
  type ProjectUsageSummaryDto,
  type ProxyPoolConfigDto,
  type ProxyTestResultDto,
  type ScopeSentryConfigDto,
  type SystemSettingsV091Dto,
  type V080Config,
} from "../api/v080Rpc";
import { CapsuleSelect } from "./CapsuleSelect";
import { CapsuleSwitch } from "./CapsuleSwitch";
import type {
  EmbeddingConfig,
  SettingsTab,
  UserProfileDto,
} from "../types/handler";

export type SettingsModalSectionId =
  | "account_team"
  | "token_usage"
  | "general_concurrency"
  | "appearance"
  | "models_routing"
  | "external_apis_memory"
  | "browser_ext"
  | "proxy_network"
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
    keywords: "model llm provider 路由 jev 裁决 网关",
    icon: <Cpu className="w-4 h-4 stroke-[1.75]" />,
    legacyTab: "models",
  },
  {
    id: "external_apis_memory",
    group: "模型与裁决",
    label: "外部 API 与语义检索",
    keywords: "api key scopesentry dnslog interactsh webhook shared memory embeddings rrf 语义 向量",
    icon: <KeyRound className="w-4 h-4 stroke-[1.75]" />,
  },
  {
    id: "browser_ext",
    group: "集成",
    label: "浏览器",
    keywords: "browser chromium cdp 扩展 集成",
    icon: <Globe className="w-4 h-4 stroke-[1.75]" />,
    legacyTab: "browser",
  },
  {
    id: "proxy_network",
    group: "集成",
    label: "代理",
    keywords: "proxy global proxy pool 全局代理 代理池 socks5 http 回显 出口",
    icon: <Radio className="w-4 h-4 stroke-[1.75]" />,
  },
  {
    id: "developer_about",
    group: "开发者与关于",
    label: "关于",
    keywords: "about developer dump prompts 版本 0.9.16 更新 日志",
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

  // Shared Memory Embeddings RRF state (dedicated tab under 模型与裁决)
  const [embeddingCfg, setEmbeddingCfg] = useState<EmbeddingConfig>({
    enabled: false,
    base_url: "",
    api_key: "",
    model: "text-embedding-3-small",
  });
  const [embeddingTesting, setEmbeddingTesting] = useState(false);
  const [embeddingReport, setEmbeddingReport] = useState<EmbeddingSyncReportDto | null>(null);

  // ARTEX-aligned Global Proxy & Proxy Pool state (Figs 9, 10, 11 — under 集成 -> 代理)
  const [proxyCfg, setProxyCfg] = useState<ProxyPoolConfigDto>({
    global_proxy: "",
    active_pool_id: null,
    echo_url: "",
    entries: [],
  });
  const [globalProxyDraft, setGlobalProxyDraft] = useState("");
  const [echoUrlDraft, setEchoUrlDraft] = useState("");
  const [proxyTesting, setProxyTesting] = useState(false);
  const [proxyTestMsg, setProxyTestMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [proxySaving, setProxySaving] = useState(false);
  const [addPoolModalOpen, setAddPoolModalOpen] = useState(false);
  const [poolLabelDraft, setPoolLabelDraft] = useState("");
  const [poolAddressDraft, setPoolAddressDraft] = useState("");
  const [testingEntryId, setTestingEntryId] = useState<string | null>(null);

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

  const loadProxyConfig = () => {
    void v080Rpc<ProxyPoolConfigDto>("proxy/config/get")
      .then((res) => {
        setProxyCfg(res);
        setGlobalProxyDraft(res.global_proxy || "");
        setEchoUrlDraft(res.echo_url || "");
      })
      .catch(() => {});
  };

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
    void memoryGetEmbeddingConfig()
      .then((res) => setEmbeddingCfg(res))
      .catch(() => {});
    loadProxyConfig();
  }, [open]);

  const usageReqSeqRef = React.useRef(0);
  const localDayStr = (d: Date) =>
    `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;

  const computeUsageBounds = (targetRange: "today" | "7d" | "30d" | "all") => {
    const now = new Date();
    const tz_offset_minutes = -now.getTimezoneOffset();
    if (targetRange === "all") {
      return { tz_offset_minutes };
    }
    const daysBack = targetRange === "today" ? 0 : targetRange === "7d" ? 6 : 29;
    const startLocal = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate() - daysBack,
      0,
      0,
      0,
      0,
    );
    const endLocal = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate(),
      23,
      59,
      59,
      999,
    );
    return {
      start_date: startLocal.toISOString(),
      end_date: endLocal.toISOString(),
      tz_offset_minutes,
    };
  };

  const loadUsage = (targetRange = usageRange) => {
    const seq = ++usageReqSeqRef.current;
    const bounds = computeUsageBounds(targetRange);
    void v080Rpc<ProjectUsageSummaryDto>("usage/project_summary", {
      project_id: "*",
      range: targetRange,
      ...bounds,
    })
      .then((res) => {
        if (seq !== usageReqSeqRef.current) return;
        setGlobalUsage(res);
        const now = new Date();
        setUsageUpdatedAt(
          `${String(now.getHours()).padStart(2, "0")}:${String(now.getMinutes()).padStart(2, "0")}:${String(now.getSeconds()).padStart(2, "0")} 更新`,
        );
      })
      .catch(() => {
        if (seq === usageReqSeqRef.current) setGlobalUsage(null);
      });
  };

  useEffect(() => {
    if (!open || activeSection !== "token_usage") return;
    loadUsage(usageRange);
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

                  {/* Coral Daily/Hourly Bar Chart matching Image 6/7 — dynamically reshapes with date range */}
                  {usageViewMode === "chart" && (
                    <div className="pt-2">
                      {(() => {
                        const now = new Date();
                        const todayKey = localDayStr(now);
                        const byKey = new Map<
                          string,
                          { day: string; label: string; input_tokens: number; output_tokens: number; cache_read_tokens: number; total_tokens: number }
                        >();
                        for (const pt of dailyPoints) {
                          const prev = byKey.get(pt.day);
                          if (prev) {
                            prev.input_tokens += pt.input_tokens;
                            prev.output_tokens += pt.output_tokens;
                            prev.cache_read_tokens += pt.cache_read_tokens;
                            prev.total_tokens += pt.total_tokens;
                          } else {
                            byKey.set(pt.day, { ...pt, label: pt.day });
                          }
                        }

                        let bars: Array<{
                          day: string;
                          label: string;
                          input_tokens: number;
                          output_tokens: number;
                          cache_read_tokens: number;
                          total_tokens: number;
                        }> = [];

                        if (usageRange === "today") {
                          const maxHour = Math.max(now.getHours(), 1);
                          for (let h = 0; h <= maxHour; h += 1) {
                            const hh = `${String(h).padStart(2, "0")}:00`;
                            const fullKey = `${todayKey} ${hh}`;
                            const found = byKey.get(fullKey);
                            bars.push(
                              found
                                ? { ...found, label: hh }
                                : {
                                    day: fullKey,
                                    label: hh,
                                    input_tokens: 0,
                                    output_tokens: 0,
                                    cache_read_tokens: 0,
                                    total_tokens: 0,
                                  },
                            );
                          }
                        } else if (usageRange === "7d" || usageRange === "30d") {
                          const span = usageRange === "7d" ? 7 : 30;
                          for (let i = span - 1; i >= 0; i -= 1) {
                            const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() - i);
                            const key = localDayStr(d);
                            const found = byKey.get(key);
                            bars.push(
                              found
                                ? { ...found, label: key.slice(5) }
                                : {
                                    day: key,
                                    label: key.slice(5),
                                    input_tokens: 0,
                                    output_tokens: 0,
                                    cache_read_tokens: 0,
                                    total_tokens: 0,
                                  },
                            );
                          }
                        } else {
                          bars =
                            dailyPoints.length > 0
                              ? dailyPoints.slice(-60).map((pt) => ({ ...pt, label: pt.day }))
                              : Array.from({ length: 7 }, (_, i) => {
                                  const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() - (6 - i));
                                  const key = localDayStr(d);
                                  return {
                                    day: key,
                                    label: key,
                                    input_tokens: 0,
                                    output_tokens: 0,
                                    cache_read_tokens: 0,
                                    total_tokens: 0,
                                  };
                                });
                        }

                        const fmtAxisTok = (val: number) => {
                          if (val <= 0) return "0";
                          if (val >= 1_000_000) {
                            const m = val / 1_000_000;
                            return Number.isInteger(m) ? `${m}M` : `${m.toFixed(1).replace(/\.0$/, "")}M`;
                          }
                          if (val >= 1_000) {
                            const k = val / 1_000;
                            return Number.isInteger(k) ? `${k}K` : `${k.toFixed(1).replace(/\.0$/, "")}K`;
                          }
                          return String(Math.round(val));
                        };
                        const fmtSlashLbl = (raw: string) => {
                          const dm = raw.match(/^(\d{4})-(\d{2})-(\d{2})$/);
                          if (dm) return `${Number(dm[2])}/${Number(dm[3])}`;
                          const hm = raw.match(/^\d{4}-\d{2}-\d{2}\s+(\d{2}):\d{2}$/);
                          if (hm) return `${Number(hm[1])}:00`;
                          return raw;
                        };
                        const rawMax = Math.max(
                          0,
                          ...bars.map((b) => b.total_tokens || b.input_tokens + b.output_tokens + b.cache_read_tokens),
                        );
                        let yMax = 4;
                        let yTicks = [4, 3, 2, 1, 0];
                        if (rawMax > 0) {
                          const tStep = rawMax / 4;
                          const pow = Math.pow(10, Math.floor(Math.log10(tStep)));
                          const frac = tStep / pow;
                          const niceF = frac <= 1 ? 1 : frac <= 2 ? 2 : frac <= 2.5 ? 2.5 : frac <= 5 ? 5 : 10;
                          const step = niceF * pow;
                          yMax = step * 4;
                          yTicks = [yMax, step * 3, step * 2, step, 0];
                        }
                        const hasAny = rawMax > 0;
                        const labelStep = bars.length <= 8 ? 1 : Math.ceil(bars.length / 7);
                        const showTick = (idx: number) =>
                          idx === 0 || (idx % labelStep === 0 && bars.length - 1 - idx >= Math.ceil(labelStep * 0.55));
                        return (
                          <div className="space-y-1.5 relative w-full min-w-0 overflow-hidden">
                            {!hasAny && (
                              <div className="pointer-events-none absolute inset-x-0 top-14 text-center text-[12px] text-[var(--text-muted)] z-10">
                                暂无此时间段内的真实模型调用记录
                              </div>
                            )}
                            <div className="h-44 flex gap-2 min-w-0">
                              <div className="flex flex-col justify-between items-end pr-1 text-[10.5px] tabular-nums text-[var(--text-muted)] shrink-0 w-10 select-none pb-0.5">
                                {yTicks.map((t) => (
                                  <span key={`sy_${t}`} className="leading-none">
                                    {hasAny ? fmtAxisTok(t) : t === 0 ? "0" : ""}
                                  </span>
                                ))}
                              </div>
                              <div className="flex-1 relative min-w-0 flex flex-col">
                                <div className="pointer-events-none absolute inset-0 flex flex-col justify-between">
                                  {yTicks.map((t, ti) => (
                                    <div
                                      key={`sg_${t}`}
                                      className={`w-full ${
                                        ti === yTicks.length - 1
                                          ? "border-b border-[var(--border-subtle)]"
                                          : "border-b border-dashed border-white/[0.06]"
                                      }`}
                                    />
                                  ))}
                                </div>
                                <div className="relative z-[1] flex-1 flex items-end gap-[3px] min-w-0 px-0.5">
                                  {bars.map((pt) => {
                                    const io = pt.total_tokens || pt.input_tokens + pt.output_tokens + pt.cache_read_tokens;
                                    const pct = io > 0 ? Math.max(2.5, (io / yMax) * 100) : 0;
                                    return (
                                      <div
                                        key={pt.day}
                                        className="flex-1 min-w-0 h-full flex items-end justify-center group relative"
                                        title={`${pt.day}\n总计: ${fmtInt(io)}\nInput(未命中): ${fmtInt(pt.input_tokens)}\nOutput: ${fmtInt(pt.output_tokens)}\nCache read: ${fmtInt(pt.cache_read_tokens)}`}
                                      >
                                        {io > 0 ? (
                                          <div
                                            style={{ height: `${pct}%` }}
                                            className="w-full max-w-[24px] rounded-t-[3px] bg-[#d96b27] group-hover:bg-[#ea7a33] transition-all duration-200"
                                          />
                                        ) : (
                                          <div className="w-full max-w-[24px] h-[1px] bg-transparent" />
                                        )}
                                      </div>
                                    );
                                  })}
                                </div>
                              </div>
                            </div>
                            <div className="flex items-center gap-[3px] pl-12 pr-0.5 min-w-0 h-4 select-none">
                              {bars.map((pt, idx) => (
                                <div key={`sl_${pt.day}`} className="flex-1 min-w-0 flex justify-center overflow-visible">
                                  {showTick(idx) ? (
                                    <span className="text-[10.5px] tabular-nums text-[var(--text-muted)] whitespace-nowrap leading-none">
                                      {fmtSlashLbl(pt.day)}
                                    </span>
                                  ) : null}
                                </div>
                              ))}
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
                        {(globalUsage?.by_model ?? []).map((m) => {
                          const cw = m.cache_write_tokens ?? 0;
                          const hitPct =
                            typeof m.cache_hit_pct === "number"
                              ? m.cache_hit_pct
                              : m.input_tokens + m.cache_read_tokens + cw > 0
                                ? (m.cache_read_tokens / (m.input_tokens + m.cache_read_tokens + cw)) * 100
                                : 0;
                          return (
                            <tr key={`${m.provider}/${m.model}`}>
                              <td className="py-2 text-[var(--text-secondary)] pl-4">
                                <span>{m.provider}/{m.model}</span>
                                <span className="ml-2 text-[10.5px] text-[var(--text-muted)]">
                                  ({m.calls} 次)
                                </span>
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
                              <td className="py-2 text-right text-[var(--text-muted)]">
                                {fmtInt(cw)}
                              </td>
                              <td className="py-2 text-right text-emerald-400">
                                {hitPct.toFixed(1)}%
                              </td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  </div>

                  <div className="text-[11.5px] text-[var(--text-muted)] pt-1">
                    仅统计本机 <code className="font-mono">handler.db</code> 中记录的真实模型用量。
                  </div>
                </div>

                <button
                  type="button"
                  onClick={() => loadUsage(usageRange)}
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

            {/* 5A. 模型与网关 (纯粹聚焦模型提供商、路由组与 JEV 裁决) */}
            {activeSection === "models_routing" && (
              <div className="space-y-6">
                {renderLegacySettingsTab("models")}
              </div>
            )}

            {/* 5B. 外部 API 与语义检索 (独立标签：外部安全工具 API + Shared Memory /v1/embeddings RRF) */}
            {activeSection === "external_apis_memory" && (
              <div className="space-y-6">
                {/* 1. 外部集成与安全工具 API 集中配置 */}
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
                    <label className="space-y-1 sm:col-span-2">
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

                {/* 2. Shared Memory 可选语义检索 (/v1/embeddings RRF) */}
                <div className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-card)] p-5 space-y-4 text-xs">
                  <div className="flex items-center justify-between gap-3">
                    <div>
                      <h3 className="text-[14px] font-semibold text-[var(--text-primary)]">
                        Shared Memory 可选语义检索 (/v1/embeddings RRF)
                      </h3>
                      <p className="text-[11.5px] text-[var(--text-muted)] mt-0.5">
                        默认使用本地 SQLite FTS5 + [[slug]] 双向图扩散（零外部依赖）；启用后融合向量余弦 RRF 排序，同步赋能 Shared Memory 与知识库检索。
                      </p>
                    </div>
                    <div className="inline-flex items-center gap-2.5 shrink-0">
                      <span className="text-[12px] text-[var(--text-primary)] font-medium">启用向量检索</span>
                      <CapsuleSwitch
                        checked={embeddingCfg.enabled}
                        onChange={() =>
                          setEmbeddingCfg((prev) => ({ ...prev, enabled: !prev.enabled }))
                        }
                        ariaLabel="启用向量检索"
                      />
                    </div>
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
                    <input
                      value={embeddingCfg.base_url}
                      onChange={(e) =>
                        setEmbeddingCfg((prev) => ({ ...prev, base_url: e.target.value }))
                      }
                      placeholder="Base URL (如 https://api.openai.com/v1)"
                      className="px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11.5px] text-[var(--text-primary)] outline-none"
                    />
                    <input
                      type="password"
                      value={embeddingCfg.api_key}
                      onChange={(e) =>
                        setEmbeddingCfg((prev) => ({ ...prev, api_key: e.target.value }))
                      }
                      placeholder="Embedding API Key"
                      className="px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11.5px] text-[var(--text-primary)] outline-none"
                    />
                    <input
                      value={embeddingCfg.model}
                      onChange={(e) =>
                        setEmbeddingCfg((prev) => ({ ...prev, model: e.target.value }))
                      }
                      placeholder="Model (如 text-embedding-3-small)"
                      className="px-3 py-1.5 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11.5px] text-[var(--text-primary)] outline-none"
                    />
                  </div>
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="text-[11px] font-mono">
                      {embeddingReport &&
                        (embeddingReport.connected && !embeddingReport.error ? (
                          <span className="text-emerald-400">
                            ✓ 向量检索已就绪 · 维度 {embeddingReport.dim} · 已向量化{" "}
                            {embeddingReport.indexed + embeddingReport.skipped}/{embeddingReport.total}{" "}
                            条记忆 ({embeddingReport.latency_ms}ms)
                          </span>
                        ) : (
                          <span className="text-rose-400 break-all">
                            ✕ {embeddingReport.error || "连接失败"}
                          </span>
                        ))}
                    </div>
                    <div className="flex items-center gap-2 ml-auto">
                      <button
                        type="button"
                        disabled={embeddingTesting}
                        onClick={async () => {
                          setEmbeddingTesting(true);
                          try {
                            const rep = await memoryTestAndSyncEmbeddings(embeddingCfg);
                            setEmbeddingReport(rep);
                            onStatusToast?.(
                              rep.connected && !rep.error
                                ? `向量检索测试通过 (dim=${rep.dim})，已同步 ${rep.indexed + rep.skipped}/${rep.total} 条记忆`
                                : `Embedding 测试失败: ${rep.error || "未知错误"}`,
                            );
                          } catch (e) {
                            onStatusToast?.(`Embedding 测试失败: ${String(e)}`);
                          } finally {
                            setEmbeddingTesting(false);
                          }
                        }}
                        className="px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11.5px] text-[var(--text-primary)] font-medium disabled:opacity-50"
                      >
                        {embeddingTesting ? "测试与向量化中..." : "测试连接并向量化同步"}
                      </button>
                      <button
                        type="button"
                        onClick={async () => {
                          try {
                            const saved = await memoryUpdateEmbeddingConfig(embeddingCfg);
                            setEmbeddingCfg(saved);
                            onStatusToast?.(
                              saved.enabled
                                ? "Shared Memory & 知识库向量检索配置已保存"
                                : "Shared Memory 向量检索配置已保存",
                            );
                          } catch (e) {
                            onStatusToast?.(`保存 Embedding 配置失败: ${String(e)}`);
                          }
                        }}
                        className="px-3.5 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[11.5px] font-medium"
                      >
                        保存语义检索配置
                      </button>
                    </div>
                  </div>
                </div>
              </div>
            )}

            {/* 6A. 浏览器 (集成) */}
            {activeSection === "browser_ext" && (
              <div className="space-y-5">
                {renderLegacySettingsTab("browser")}
              </div>
            )}

            {/* 6B. 代理 (集成 — Figs 9, 10, 11 ARTEX 全局代理 & 代理池) */}
            {activeSection === "proxy_network" && (
              <div className="space-y-5">
                {/* Fig 9: 全局代理 Card */}
                <div className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-card)] p-5 space-y-4">
                  <div className="space-y-1.5">
                    <div className="flex items-center gap-2 text-[14.5px] font-semibold text-[var(--text-primary)]">
                      <Radio className="w-4 h-4 text-[var(--text-secondary)] stroke-[1.8]" />
                      <span>全局代理</span>
                    </div>
                    <div className="text-[12px] leading-[1.65] text-[var(--text-secondary)] space-y-1">
                      <p>
                        所有智能体的<strong className="text-[var(--text-primary)]">目标流量</strong>均通过此代理出站（隐藏源 IP / 使用跳板）。支持{" "}
                        <strong className="text-[var(--text-primary)] font-mono">http / https / socks5</strong>，可选配{" "}
                        <code className="font-mono text-[var(--text-primary)]">user:pass</code> 认证。留空表示直连。
                      </p>
                      <p>
                        开启<strong className="text-[var(--text-primary)]">流量捕获</strong>时，它作为录制代理的<strong className="text-[var(--text-primary)]">上游</strong>（流量仍完整保存，然后通过此代理出站）；关闭捕获时，则直接注入智能体的 Bash / WebFetch 出站配置。与网页搜索代理、LLM 代理相互独立。
                      </p>
                      <p className="text-[var(--text-muted)]">
                        注意：关闭流量捕获时，socks5 依赖各命令行工具遵循 ALL_PROXY（curl 支持，部分工具可能忽略）。如果主要使用 socks5，建议开启流量捕获——该路径由 MITM 代理自行建立连接，工具无感且能可靠生效。
                      </p>
                    </div>
                  </div>

                  <div className="space-y-2">
                    <div className="text-[12px] font-medium text-[var(--text-secondary)]">代理地址</div>
                    <div className="flex flex-wrap items-center gap-2">
                      <input
                        value={globalProxyDraft}
                        onChange={(e) => setGlobalProxyDraft(e.target.value)}
                        placeholder="socks5://user:pass@host:1080 或 http://host:port（留空=直连）"
                        className="flex-1 min-w-[240px] px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[12.5px] font-mono text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none"
                      />
                      <button
                        type="button"
                        disabled={proxyTesting}
                        onClick={async () => {
                          setProxyTesting(true);
                          setProxyTestMsg(null);
                          try {
                            const res = await v080Rpc<ProxyTestResultDto>("proxy/test", {
                              proxy_url: globalProxyDraft.trim(),
                              echo_url: echoUrlDraft.trim(),
                            });
                            setProxyTestMsg({ ok: res.ok, text: res.message });
                            onStatusToast?.(res.message);
                          } catch (e) {
                            setProxyTestMsg({ ok: false, text: String(e) });
                            onStatusToast?.(`代理测试失败: ${String(e)}`);
                          } finally {
                            setProxyTesting(false);
                          }
                        }}
                        className="px-4 py-2 rounded-xl bg-[var(--bg-canvas)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[12.5px] text-[var(--text-primary)] transition disabled:opacity-50"
                      >
                        {proxyTesting ? "测试中..." : "测试连接"}
                      </button>
                      <button
                        type="button"
                        disabled={proxySaving}
                        onClick={async () => {
                          setProxySaving(true);
                          try {
                            const next = await v080Rpc<ProxyPoolConfigDto>("proxy/config/set", {
                              action: "save_global",
                              global_proxy: globalProxyDraft.trim(),
                            });
                            setProxyCfg(next);
                            setGlobalProxyDraft(next.global_proxy || "");
                            onStatusToast?.(
                              next.global_proxy
                                ? "全局代理已保存并生效（代理池激活状态已自动停用）"
                                : "已切换为直连出网模式",
                            );
                          } catch (e) {
                            onStatusToast?.(`保存全局代理失败: ${String(e)}`);
                          } finally {
                            setProxySaving(false);
                          }
                        }}
                        className="px-4 py-2 rounded-xl bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[12.5px] font-medium hover:opacity-90 transition disabled:opacity-50"
                      >
                        保存
                      </button>
                    </div>
                    <div className="text-[11.5px] text-[var(--text-muted)]">
                      {proxyTestMsg ? (
                        <span className={proxyTestMsg.ok ? "text-emerald-400" : "text-rose-400"}>
                          {proxyTestMsg.ok ? "✓ " : "✕ "}
                          {proxyTestMsg.text}
                        </span>
                      ) : proxyCfg.global_proxy ? (
                        <span>
                          已配置 · 当前出站代理：<code className="font-mono text-[var(--text-secondary)]">{proxyCfg.global_proxy}</code>
                          {proxyCfg.active_pool_id ? "（来自代理池激活条目）" : ""}
                        </span>
                      ) : (
                        "未配置 · 目标流量设置为直连出网"
                      )}
                    </div>
                  </div>
                </div>

                {/* Fig 10: 代理池 Card */}
                <div className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-card)] p-5 space-y-4">
                  <div className="space-y-1.5">
                    <div className="flex items-center gap-2 text-[14.5px] font-semibold text-[var(--text-primary)]">
                      <Network className="w-4 h-4 text-[var(--text-secondary)] stroke-[1.8]" />
                      <span>代理池</span>
                    </div>
                    <div className="text-[12px] leading-[1.65] text-[var(--text-secondary)] space-y-1">
                      <p>
                        全局代理的候选列表。激活某个条目会把它的地址设为全局代理，因此代理池覆盖的流量与全局代理完全相同，不多也不少。手动保存全局代理会停用代理池。
                      </p>
                      <p className="text-[var(--text-muted)]">
                        切换是渐进的：已经打开的连接和隧道会继续使用它们开始时的代理。关闭流量捕获时，正在运行的浏览器只有在重启后才会使用新代理，而且它拿到的地址不含用户名和密码；需要它们的条目可能通过检查，但浏览器仍然无法连接。开启捕获时，由录制代理代它向上游登录。地址只能写入，保存后不会再显示。
                      </p>
                    </div>
                  </div>

                  {/* 条目 Header + 刷新 + 添加 */}
                  <div className="space-y-2.5">
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-[12.5px] font-medium text-[var(--text-primary)]">条目</span>
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          onClick={loadProxyConfig}
                          className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl bg-[var(--bg-canvas)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-primary)] transition"
                        >
                          <RefreshCw className="w-3.5 h-3.5" />
                          <span>刷新</span>
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            setPoolLabelDraft("");
                            setPoolAddressDraft("");
                            setAddPoolModalOpen(true);
                          }}
                          className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-xl bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[12px] font-medium hover:opacity-90 transition"
                        >
                          <Plus className="w-3.5 h-3.5" />
                          <span>添加</span>
                        </button>
                      </div>
                    </div>

                    {proxyCfg.entries.length === 0 ? (
                      <div className="text-[12px] text-[var(--text-muted)] py-1">
                        代理池中还没有条目。
                      </div>
                    ) : (
                      <div className="divide-y divide-[var(--border-subtle)] rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)] overflow-hidden">
                        {proxyCfg.entries.map((ent) => {
                          const isActive = proxyCfg.active_pool_id === ent.id;
                          return (
                            <div
                              key={ent.id}
                              className="px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-2 text-[12px]"
                            >
                              <div className="min-w-0 flex-1 space-y-0.5">
                                <div className="flex items-center gap-2">
                                  <span className="font-medium text-[var(--text-primary)] truncate">
                                    {ent.label}
                                  </span>
                                  {isActive && (
                                    <span className="px-2 py-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-strong)] text-[10px] text-[var(--text-primary)] inline-flex items-center gap-1">
                                      <Check className="w-2.5 h-2.5" /> 已激活
                                    </span>
                                  )}
                                  {ent.exit_ip && (
                                    <span className="text-[10.5px] font-mono text-[var(--text-muted)]">
                                      出口 {ent.exit_ip}
                                    </span>
                                  )}
                                  {typeof ent.latency_ms === "number" && (
                                    <span className="text-[10.5px] font-mono text-[var(--text-muted)]">
                                      {ent.latency_ms}ms
                                    </span>
                                  )}
                                </div>
                                <div className="text-[11px] font-mono text-[var(--text-muted)] truncate">
                                  {ent.address_masked || "已加密保存（仅写入可见）"}
                                </div>
                              </div>
                              <div className="flex items-center gap-1.5 shrink-0">
                                <button
                                  type="button"
                                  disabled={testingEntryId === ent.id}
                                  onClick={async () => {
                                    setTestingEntryId(ent.id);
                                    try {
                                      const res = await v080Rpc<ProxyTestResultDto>("proxy/test", {
                                        entry_id: ent.id,
                                        echo_url: echoUrlDraft.trim(),
                                      });
                                      onStatusToast?.(`${ent.label}: ${res.message}`);
                                      loadProxyConfig();
                                    } catch (e) {
                                      onStatusToast?.(`检测失败: ${String(e)}`);
                                    } finally {
                                      setTestingEntryId(null);
                                    }
                                  }}
                                  className="px-2.5 py-1 rounded-lg bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                                >
                                  {testingEntryId === ent.id ? "检测中..." : "检查"}
                                </button>
                                <button
                                  type="button"
                                  onClick={async () => {
                                    try {
                                      const next = await v080Rpc<ProxyPoolConfigDto>("proxy/config/set", {
                                        action: isActive ? "deactivate_pool" : "activate_entry",
                                        id: ent.id,
                                      });
                                      setProxyCfg(next);
                                      setGlobalProxyDraft(next.global_proxy || "");
                                      onStatusToast?.(
                                        isActive
                                          ? `已停用代理池条目「${ent.label}」`
                                          : `已激活「${ent.label}」为全局代理`,
                                      );
                                    } catch (e) {
                                      onStatusToast?.(`切换失败: ${String(e)}`);
                                    }
                                  }}
                                  className={`px-2.5 py-1 rounded-lg border text-[11px] transition ${
                                    isActive
                                      ? "bg-[var(--bg-card)] border-[var(--border-strong)] text-[var(--text-primary)]"
                                      : "bg-[var(--accent-primary)] border-transparent text-[var(--accent-fg)]"
                                  }`}
                                >
                                  {isActive ? "停用" : "激活"}
                                </button>
                                <button
                                  type="button"
                                  onClick={async () => {
                                    try {
                                      const next = await v080Rpc<ProxyPoolConfigDto>("proxy/config/set", {
                                        action: "delete_entry",
                                        id: ent.id,
                                      });
                                      setProxyCfg(next);
                                      setGlobalProxyDraft(next.global_proxy || "");
                                      onStatusToast?.(`已删除代理池条目「${ent.label}」`);
                                    } catch (e) {
                                      onStatusToast?.(`删除失败: ${String(e)}`);
                                    }
                                  }}
                                  className="p-1.5 rounded-lg hover:bg-rose-500/15 text-[var(--text-muted)] hover:text-rose-400 transition"
                                  title="删除条目"
                                >
                                  <Trash2 className="w-3.5 h-3.5" />
                                </button>
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>

                  {/* 检查用的回显 URL */}
                  <div className="space-y-2 pt-2 border-t border-[var(--border-subtle)]">
                    <div className="text-[12.5px] font-medium text-[var(--text-primary)]">
                      检查用的回显 URL
                    </div>
                    <p className="text-[11.5px] text-[var(--text-muted)] leading-relaxed">
                      未设置回显 URL 时，检查只测试可达性：http 测 TCP，https 测 TLS，SOCKS5 测握手和登录。设置后，会通过代理请求该 URL，并在响应正文是 IP 地址时记录出口 IP。不内置任何第三方主机。
                    </p>
                    <div className="flex items-center gap-2">
                      <input
                        value={echoUrlDraft}
                        onChange={(e) => setEchoUrlDraft(e.target.value)}
                        placeholder="https://echo.example/ip（留空 = 仅测试可达性）"
                        className="flex-1 px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[12.5px] font-mono text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none"
                      />
                      <button
                        type="button"
                        onClick={async () => {
                          try {
                            const next = await v080Rpc<ProxyPoolConfigDto>("proxy/config/set", {
                              action: "save_echo_url",
                              echo_url: echoUrlDraft.trim(),
                            });
                            setProxyCfg(next);
                            onStatusToast?.("回显 URL 已保存");
                          } catch (e) {
                            onStatusToast?.(`保存失败: ${String(e)}`);
                          }
                        }}
                        className="px-4 py-2 rounded-xl bg-[var(--bg-canvas)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[12.5px] text-[var(--text-primary)] transition"
                      >
                        保存
                      </button>
                    </div>
                  </div>
                </div>

                {/* Fig 11: 添加代理池条目 Modal */}
                {addPoolModalOpen && (
                  <div
                    onMouseDown={(e) => {
                      if (e.target === e.currentTarget) setAddPoolModalOpen(false);
                    }}
                    className="fixed inset-0 z-[130] bg-black/55 backdrop-blur-[2px] flex items-center justify-center p-4"
                  >
                    <div className="w-full max-w-[440px] rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden animate-popover-in">
                      <div className="px-5 pt-5 pb-3 flex items-start justify-between gap-2">
                        <div>
                          <h4 className="text-[15px] font-semibold text-[var(--text-primary)]">
                            添加代理池条目
                          </h4>
                          <p className="text-[12px] text-[var(--text-muted)] mt-1">
                            添加或编辑条目不会改变全局代理，除非激活该条目。
                          </p>
                        </div>
                        <button
                          type="button"
                          onClick={() => setAddPoolModalOpen(false)}
                          className="p-1 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
                        >
                          <X className="w-4 h-4" />
                        </button>
                      </div>
                      <div className="px-5 pb-5 space-y-3.5 text-[12.5px]">
                        <label className="block space-y-1.5">
                          <span className="text-[var(--text-secondary)] font-medium">标签</span>
                          <input
                            autoFocus
                            value={poolLabelDraft}
                            onChange={(e) => setPoolLabelDraft(e.target.value)}
                            placeholder="例如：出口节点 A"
                            className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[var(--text-primary)] outline-none"
                          />
                        </label>
                        <label className="block space-y-1.5">
                          <span className="text-[var(--text-secondary)] font-medium">代理地址</span>
                          <input
                            value={poolAddressDraft}
                            onChange={(e) => setPoolAddressDraft(e.target.value)}
                            placeholder="socks5://user:pass@host:1080 或 http://host:port"
                            className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none"
                          />
                        </label>
                      </div>
                      <div className="px-5 py-3.5 border-t border-[var(--border-subtle)] flex items-center justify-end gap-2">
                        <button
                          type="button"
                          onClick={() => setAddPoolModalOpen(false)}
                          className="px-4 py-1.5 rounded-xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[12.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                        >
                          取消
                        </button>
                        <button
                          type="button"
                          disabled={!poolLabelDraft.trim() || !poolAddressDraft.trim()}
                          onClick={async () => {
                            try {
                              const next = await v080Rpc<ProxyPoolConfigDto>("proxy/config/set", {
                                action: "add_entry",
                                label: poolLabelDraft.trim(),
                                address: poolAddressDraft.trim(),
                              });
                              setProxyCfg(next);
                              setAddPoolModalOpen(false);
                              onStatusToast?.(`已添加代理池条目「${poolLabelDraft.trim()}」`);
                            } catch (e) {
                              onStatusToast?.(`添加失败: ${String(e)}`);
                            }
                          }}
                          className="px-4 py-1.5 rounded-xl bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[12.5px] font-medium disabled:opacity-40 transition"
                        >
                          保存
                        </button>
                      </div>
                    </div>
                  </div>
                )}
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
