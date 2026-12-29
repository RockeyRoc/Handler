import React, { useEffect, useState } from "react";
import {
  AlertTriangle,
  Download,
  Globe,
  History,
  Plus,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import {
  DEFAULT_BROWSER_SETTINGS,
  hackerBrowserClearBrowsingData,
  hackerBrowserClearDownloads,
  hackerBrowserClearHistory,
  hackerBrowserDeleteHistoryItem,
  hackerBrowserGetSettings,
  hackerBrowserListDownloads,
  hackerBrowserListHistory,
  hackerBrowserUpdateSettings,
  openLocalPath,
} from "../api/bridge";
import { BrowserDownloadsView } from "./BrowserDownloadsView";
import { BrowserImportModal } from "./BrowserImportModal";
import { CapsuleSelect } from "./CapsuleSelect";
import { CapsuleSwitch } from "./CapsuleSwitch";
import type {
  BrowserDownloadEntryDto,
  BrowserHistoryEntryDto,
  BrowserSitePermissionRule,
  HackerBrowserConfigDto,
} from "../types/handler";

interface BrowserSettingsPanelProps {
  onStatusToast: (msg: string) => void;
}

const PERM_OPTIONS = [
  { value: "ask", label: "需要批准" },
  { value: "allow", label: "始终允许" },
  { value: "deny", label: "禁止" },
];

export const BrowserSettingsPanel: React.FC<BrowserSettingsPanelProps> = ({
  onStatusToast,
}) => {
  const [cfg, setCfg] = useState<HackerBrowserConfigDto>(DEFAULT_BROWSER_SETTINGS);
  const [loading, setLoading] = useState(true);
  const [importOpen, setImportOpen] = useState(false);

  const [historyOpen, setHistoryOpen] = useState(false);
  const [historyList, setHistoryList] = useState<BrowserHistoryEntryDto[]>([]);
  const [downloadsOpen, setDownloadsOpen] = useState(false);
  const [downloadsList, setDownloadsList] = useState<BrowserDownloadEntryDto[]>([]);

  const [addingSite, setAddingSite] = useState(false);
  const [newSitePattern, setNewSitePattern] = useState("");

  useEffect(() => {
    let active = true;
    void hackerBrowserGetSettings()
      .then((res) => {
        if (active) setCfg(res);
      })
      .catch(() => {})
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, []);

  const persist = async (next: HackerBrowserConfigDto, toastMsg?: string) => {
    setCfg(next);
    try {
      await hackerBrowserUpdateSettings(next);
      if (toastMsg) onStatusToast(toastMsg);
    } catch (e) {
      onStatusToast(`保存浏览器设置失败: ${String(e)}`);
    }
  };

  const patchCfg = (patch: Partial<HackerBrowserConfigDto>, toastMsg?: string) => {
    void persist({ ...cfg, ...patch }, toastMsg);
  };

  const updateSiteRule = (
    idx: number,
    patch: Partial<BrowserSitePermissionRule>,
  ) => {
    const nextRules = cfg.site_permissions.map((r, i) =>
      i === idx ? { ...r, ...patch } : r,
    );
    patchCfg({ site_permissions: nextRules }, "已更新网站权限规则");
  };

  const handleAddSiteRule = () => {
    const raw = newSitePattern.trim();
    if (!raw) return;
    const normalized =
      raw.startsWith("http://") || raw.startsWith("https://") ? raw : `https://${raw}`;
    if (cfg.site_permissions.some((r) => r.pattern === normalized)) {
      onStatusToast("该网站规则已存在");
      return;
    }
    const nextRules: BrowserSitePermissionRule[] = [
      ...cfg.site_permissions,
      {
        pattern: normalized,
        browse: "ask",
        download: "allow",
        upload: "ask",
      },
    ];
    patchCfg({ site_permissions: nextRules }, `已添加网站权限：${normalized}`);
    setNewSitePattern("");
    setAddingSite(false);
  };

  const handleDeleteSiteRule = (idx: number) => {
    const target = cfg.site_permissions[idx];
    if (!target || target.pattern === "default") return;
    const nextRules = cfg.site_permissions.filter((_, i) => i !== idx);
    patchCfg({ site_permissions: nextRules }, `已移除 ${target.pattern}`);
  };

  const handleClearAllData = async () => {
    try {
      await hackerBrowserClearBrowsingData({
        cookies: true,
        cache: true,
        history: true,
        downloads: false,
      });
      setHistoryList([]);
      onStatusToast("已清除内置浏览器的 Cookie、缓存与历史记录");
    } catch (e) {
      onStatusToast(`清除浏览数据失败: ${String(e)}`);
    }
  };

  const openHistoryManager = async () => {
    setHistoryOpen((o) => !o);
    setDownloadsOpen(false);
    try {
      const list = await hackerBrowserListHistory(200);
      setHistoryList(list);
    } catch {
      setHistoryList([]);
    }
  };

  const openDownloadsManager = async () => {
    setDownloadsOpen((o) => !o);
    setHistoryOpen(false);
    try {
      const list = await hackerBrowserListDownloads(100);
      setDownloadsList(list);
    } catch {
      setDownloadsList([]);
    }
  };

  if (loading) {
    return (
      <div className="p-6 text-xs text-[var(--text-secondary)]">
        正在加载内置浏览器配置...
      </div>
    );
  }

  if (downloadsOpen) {
    return (
      <div className="min-h-[520px] rounded-2xl overflow-hidden border border-[var(--border-subtle)]">
        <BrowserDownloadsView
          onBack={() => setDownloadsOpen(false)}
          onStatusToast={onStatusToast}
        />
      </div>
    );
  }

  return (
    <div className="space-y-6">
      {/* Header */}
      <div>
        <h2 className="text-lg font-semibold text-[var(--text-primary)]">浏览器</h2>
        <p className="text-xs text-[var(--text-secondary)] mt-0.5">
          管理你的浏览器偏好设置和网站访问权限。
        </p>
      </div>

      {/* Master Enable Card */}
      <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-between gap-4">
        <div className="flex items-center gap-3">
          <div className="w-9 h-9 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-center text-[var(--text-primary)] shrink-0">
            <Globe className="w-5 h-5" />
          </div>
          <div>
            <div className="text-xs font-semibold text-[var(--text-primary)]">
              浏览器
            </div>
            <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
              允许 Handler Agent 控制浏览器、采集登录态 Cookie 与执行页面验证
            </div>
          </div>
        </div>
        <CapsuleSwitch
          checked={cfg.agent_control_enabled}
          onChange={() => {
            const next = !cfg.agent_control_enabled;
            patchCfg(
              { agent_control_enabled: next },
              next ? "已允许 Agent 控制内置浏览器" : "已关闭 Agent 浏览器控制",
            );
          }}
        />
      </div>

      {/* Section: 常规 (General — Figure 9) */}
      <div className="space-y-2.5">
        <div className="flex items-center justify-between">
          <h3 className="text-xs font-semibold text-[var(--text-primary)]">常规</h3>
          <button
            type="button"
            onClick={() => setImportOpen(true)}
            className="px-3 py-1 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-active)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)] flex items-center gap-1.5 transition"
          >
            <Upload className="w-3 h-3 text-emerald-400" />
            导入...
          </button>
        </div>

        <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] divide-y divide-[var(--border-subtle)] text-xs">
          {/* Web URL open target */}
          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">
                网页 URL 和链接打开位置
              </div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                在任务工作台点击目标网页链接时的默认打开方式
              </div>
            </div>
            <CapsuleSelect
              value={cfg.external_link_target}
              onChange={(v) => patchCfg({ external_link_target: v }, "已更新外部链接打开方式")}
              options={[
                { value: "builtin", label: "Handler" },
                { value: "system", label: "浏览器" },
              ]}
              className="w-40 bg-[var(--bg-canvas)]"
            />
          </div>

          {/* Local URL open target */}
          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">
                本地 URL 打开位置
              </div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                localhost / 内网靶机站点的默认打开位置
              </div>
            </div>
            <CapsuleSelect
              value={cfg.local_link_target}
              onChange={(v) => patchCfg({ local_link_target: v }, "已更新本地 URL 打开方式")}
              options={[
                { value: "builtin", label: "Handler" },
                { value: "system", label: "浏览器" },
              ]}
              className="w-40 bg-[var(--bg-canvas)]"
            />
          </div>

          {/* Default Search Engine */}
          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">默认搜索引擎</div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                在地址栏或起始页输入关键词搜索时使用的引擎
              </div>
            </div>
            <CapsuleSelect
              value={cfg.search_engine}
              onChange={(v) => patchCfg({ search_engine: v }, `已切换默认搜索引擎为 ${v}`)}
              options={[
                { value: "bing", label: "Bing（国内外通用）" },
                { value: "google", label: "Google" },
                { value: "baidu", label: "百度" },
                { value: "duckduckgo", label: "DuckDuckGo" },
              ]}
              className="w-44 bg-[var(--bg-canvas)]"
            />
          </div>

          {/* Show full URL */}
          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">显示完整 URL</div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                在地址栏中显示完整路径、查询参数和片段
              </div>
            </div>
            <CapsuleSwitch
              checked={cfg.show_full_url}
              onChange={() => patchCfg({ show_full_url: !cfg.show_full_url })}
            />
          </div>

          {/* Profile isolation */}
          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">Profile 隔离策略</div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                与本机 Edge 彻底隔离，防止不同安全评估项目的登录态 Cookie 串号
              </div>
            </div>
            <CapsuleSelect
              value={cfg.profile_mode}
              onChange={(v) => patchCfg({ profile_mode: v }, "已更新 Profile 隔离策略")}
              options={[
                { value: "project", label: "按项目自动隔离" },
                { value: "shared", label: "全局共享 Profile" },
              ]}
              className="w-44 bg-[var(--bg-canvas)]"
            />
          </div>

          {/* Proxy routing */}
          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">默认代理路由</div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                本地 127.0.0.1:6521 零重启实时切换，支持真直连、系统代理、Burp 与 Yakit
              </div>
            </div>
            <CapsuleSelect
              value={cfg.proxy_mode}
              onChange={(v) => patchCfg({ proxy_mode: v }, "已更新内置浏览器代理路由")}
              options={[
                { value: "direct", label: "[直接连接]（绕过系统代理）" },
                { value: "system", label: "[系统代理]（继承 VPN）" },
                { value: "builtin", label: "内置抓包代理 (6521)" },
                { value: "burp", label: "Burp Suite (8080)" },
                { value: "yakit", label: "Yakit (8083)" },
                { value: "custom", label: "自定义代理" },
              ]}
              className="w-48 bg-[var(--bg-canvas)]"
            />
          </div>

          {/* Browsing Data */}
          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">浏览数据</div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                清除应用内浏览器中的浏览历史记录、网站 Cookie 与缓存
              </div>
            </div>
            <button
              type="button"
              onClick={() => void handleClearAllData()}
              className="px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] hover:bg-rose-500/15 border border-[var(--border-subtle)] hover:border-rose-500/40 text-xs text-[var(--text-primary)] hover:text-rose-300 transition"
            >
              清除浏览数据
            </button>
          </div>

          {/* Browsing History */}
          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">浏览历史记录</div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                查看和管理在内置浏览器中访问过的页面
              </div>
            </div>
            <button
              type="button"
              onClick={() => void openHistoryManager()}
              className="px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-card-active)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] transition"
            >
              {historyOpen ? "收起" : "管理"}
            </button>
          </div>

          {historyOpen && (
            <div className="px-4 py-3 bg-[var(--bg-canvas)]/60 space-y-2">
              <div className="flex items-center justify-between text-[11px] text-[var(--text-secondary)]">
                <span className="flex items-center gap-1.5">
                  <History className="w-3.5 h-3.5 text-emerald-400" />
                  共 {historyList.length} 条记录
                </span>
                {historyList.length > 0 && (
                  <button
                    type="button"
                    onClick={() => {
                      void hackerBrowserClearHistory().then(() => {
                        setHistoryList([]);
                        onStatusToast("已清空历史记录");
                      });
                    }}
                    className="text-rose-300 hover:underline"
                  >
                    清空全部
                  </button>
                )}
              </div>
              {historyList.length === 0 ? (
                <div className="text-[11px] text-[var(--text-muted)] py-2">暂无访问记录</div>
              ) : (
                <div className="max-h-44 overflow-y-auto space-y-1">
                  {historyList.slice(0, 50).map((h) => (
                    <div
                      key={h.id}
                      className="px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] flex items-center justify-between gap-2 text-[11px]"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="text-[var(--text-primary)] truncate">{h.title}</div>
                        <div className="font-mono text-[10px] text-[var(--text-muted)] truncate">
                          {h.url}
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() =>
                          void hackerBrowserDeleteHistoryItem(h.id).then(setHistoryList)
                        }
                        className="p-1 rounded hover:bg-white/10 text-[var(--text-muted)] hover:text-rose-300"
                      >
                        <Trash2 className="w-3 h-3" />
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}

          {/* Screenshot annotation */}
          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">批注截图</div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                截图可帮助 Handler Agent 更好地理解页面状态与漏洞证据
              </div>
            </div>
            <CapsuleSelect
              value={cfg.annotate_screenshot_mode}
              onChange={(v) => patchCfg({ annotate_screenshot_mode: v })}
              options={[
                { value: "always", label: "始终包含" },
                { value: "manual", label: "仅手动触发" },
                { value: "never", label: "从不包含" },
              ]}
              className="w-44 bg-[var(--bg-canvas)]"
            />
          </div>

          {/* Ask download location */}
          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">下载前询问保存位置</div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                对在内置浏览器中发起的下载显示保存对话框
              </div>
            </div>
            <CapsuleSwitch
              checked={cfg.ask_download_location}
              onChange={() =>
                patchCfg({ ask_download_location: !cfg.ask_download_location })
              }
            />
          </div>

          {/* Download history */}
          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">下载历史记录</div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                查看和管理从内置浏览器下载的文件
              </div>
            </div>
            <button
              type="button"
              onClick={() => void openDownloadsManager()}
              className="px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-card-active)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] transition"
            >
              {downloadsOpen ? "收起" : "管理"}
            </button>
          </div>

          {downloadsOpen && (
            <div className="px-4 py-3 bg-[var(--bg-canvas)]/60 space-y-2">
              <div className="flex items-center justify-between text-[11px] text-[var(--text-secondary)]">
                <span className="flex items-center gap-1.5">
                  <Download className="w-3.5 h-3.5 text-sky-400" />
                  共 {downloadsList.length} 条下载记录
                </span>
                {downloadsList.length > 0 && (
                  <button
                    type="button"
                    onClick={() => {
                      void hackerBrowserClearDownloads().then(() => setDownloadsList([]));
                    }}
                    className="text-rose-300 hover:underline"
                  >
                    清空列表
                  </button>
                )}
              </div>
              {downloadsList.length === 0 ? (
                <div className="text-[11px] text-[var(--text-muted)] py-2">暂无下载记录</div>
              ) : (
                <div className="max-h-44 overflow-y-auto space-y-1">
                  {downloadsList.map((d) => (
                    <div
                      key={d.id}
                      className="px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] flex items-center justify-between gap-2 text-[11px]"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="text-[var(--text-primary)] truncate">{d.filename}</div>
                        <div className="font-mono text-[10px] text-[var(--text-muted)] truncate">
                          {d.path}
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() => void openLocalPath(d.path)}
                        className="px-2 py-0.5 rounded bg-white/10 hover:bg-white/20 text-[10px]"
                      >
                        打开
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>
      </div>

      {/* Section: 浏览器权限 (Permissions — Figure 8) */}
      <div className="space-y-2.5">
        <h3 className="text-xs font-semibold text-[var(--text-primary)]">浏览器权限</h3>

        <div className="rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] divide-y divide-[var(--border-subtle)] text-xs">
          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">历史记录访问</div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                选择 Handler Agent 是否可访问你的内置浏览器历史记录
              </div>
            </div>
            <CapsuleSelect
              value={cfg.agent_history_access}
              onChange={(v) => patchCfg({ agent_history_access: v })}
              options={[
                { value: "ask", label: "始终询问" },
                { value: "allow", label: "始终允许" },
                { value: "deny", label: "禁止" },
              ]}
              className="w-44 bg-[var(--bg-canvas)]"
            />
          </div>

          <div className="px-4 py-3 flex items-center justify-between gap-4">
            <div>
              <div className="font-medium text-[var(--text-primary)]">默认使用网站工具</div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                允许 Handler Agent 读取当前授权页面结构与登录态 Cookie，除非你为某网站设置了其他权限
              </div>
            </div>
            <CapsuleSwitch
              checked={cfg.default_allow_web_tools}
              onChange={() =>
                patchCfg({ default_allow_web_tools: !cfg.default_allow_web_tools })
              }
            />
          </div>

          {/* Site Permissions Table (Figure 8) */}
          <div className="p-4 space-y-3">
            <div className="flex items-center justify-between gap-2">
              <div>
                <div className="font-medium text-[var(--text-primary)]">网站权限</div>
                <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                  设置默认权限，并为特定授权网站添加例外规则
                </div>
              </div>
              <button
                type="button"
                onClick={() => setAddingSite((v) => !v)}
                className="px-3 py-1 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-card-active)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)] flex items-center gap-1 transition"
              >
                <Plus className="w-3 h-3" />
                添加
              </button>
            </div>

            {addingSite && (
              <div className="flex items-center gap-2 p-2.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)]">
                <input
                  value={newSitePattern}
                  onChange={(e) => setNewSitePattern(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") handleAddSiteRule();
                  }}
                  placeholder="输入网站域名或 URL，例如 https://target.example.com"
                  className="flex-1 bg-transparent text-xs font-mono text-[var(--text-primary)] outline-none px-2"
                />
                <button
                  type="button"
                  onClick={handleAddSiteRule}
                  className="px-3 py-1 rounded-full bg-emerald-500 text-neutral-950 font-medium text-[11px]"
                >
                  添加
                </button>
                <button
                  type="button"
                  onClick={() => setAddingSite(false)}
                  className="p-1 text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            )}

            <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)]/50 overflow-hidden">
              <div className="grid grid-cols-12 gap-2 px-3 py-2 text-[11px] text-[var(--text-muted)] border-b border-[var(--border-subtle)]">
                <div className="col-span-4">网站或模式</div>
                <div className="col-span-2">浏览</div>
                <div className="col-span-3">下载</div>
                <div className="col-span-2">上传</div>
                <div className="col-span-1 text-right" />
              </div>
              <div className="divide-y divide-[var(--border-subtle)]">
                {cfg.site_permissions.map((rule, idx) => {
                  const isDefault = rule.pattern === "default";
                  return (
                    <div
                      key={rule.pattern}
                      className="grid grid-cols-12 gap-2 px-3 py-2 items-center text-[11px]"
                    >
                      <div className="col-span-4 font-mono text-[var(--text-primary)] truncate">
                        {isDefault ? "默认" : rule.pattern}
                      </div>
                      <div className="col-span-2">
                        <CapsuleSelect
                          value={rule.browse}
                          onChange={(v) => updateSiteRule(idx, { browse: v })}
                          options={PERM_OPTIONS}
                          className="w-full bg-[var(--bg-card)] text-[11px]"
                        />
                      </div>
                      <div className="col-span-3">
                        <CapsuleSelect
                          value={rule.download}
                          onChange={(v) => updateSiteRule(idx, { download: v })}
                          options={PERM_OPTIONS}
                          className="w-full bg-[var(--bg-card)] text-[11px]"
                        />
                      </div>
                      <div className="col-span-2">
                        <CapsuleSelect
                          value={rule.upload}
                          onChange={(v) => updateSiteRule(idx, { upload: v })}
                          options={PERM_OPTIONS}
                          className="w-full bg-[var(--bg-card)] text-[11px]"
                        />
                      </div>
                      <div className="col-span-1 flex justify-end">
                        {!isDefault && (
                          <button
                            type="button"
                            onClick={() => handleDeleteSiteRule(idx)}
                            className="p-1 rounded hover:bg-rose-500/15 text-[var(--text-muted)] hover:text-rose-300"
                            title="移除规则"
                          >
                            <Trash2 className="w-3.5 h-3.5" />
                          </button>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
            <div className="text-[10px] text-[var(--text-muted)]">
              此处显示默认规则及已设置自定义权限的网站
            </div>
          </div>
        </div>
      </div>

      {/* Section: 开发者模式 (Developer Mode — Figure 8 bottom) */}
      <div className="space-y-2.5">
        <h3 className="text-xs font-semibold text-[var(--text-primary)]">开发者模式</h3>
        <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-between gap-4">
          <div className="space-y-1">
            <div className="inline-flex items-center gap-1 text-[11px] font-medium text-amber-400">
              <AlertTriangle className="w-3.5 h-3.5" />
              风险升高
            </div>
            <div className="text-xs font-semibold text-[var(--text-primary)]">
              启用完整 CDP 访问权限
            </div>
            <div className="text-[11px] text-[var(--text-secondary)] leading-relaxed max-w-xl">
              允许 Handler Agent 在已连接的内置 Chromium 会话中使用完整的 Chrome DevTools Protocol (CDP) 访问权限（DOM、Network、Emulation、Runtime）。完整 CDP 权限可让 Agent 检查并控制浏览器内部能力，请仅在授权测试场景下开启。
            </div>
          </div>
          <CapsuleSwitch
            checked={cfg.full_cdp_enabled}
            onChange={() => {
              const next = !cfg.full_cdp_enabled;
              patchCfg(
                { full_cdp_enabled: next },
                next ? "已启用完整 Chromium CDP 访问权限" : "已关闭完整 CDP 访问权限",
              );
            }}
          />
        </div>
      </div>

      {/* Shared Figure 7 Import Modal */}
      <BrowserImportModal
        open={importOpen}
        onClose={() => setImportOpen(false)}
        onImported={() => {
          void hackerBrowserListHistory(100).then(setHistoryList).catch(() => {});
        }}
        onStatusToast={onStatusToast}
      />
    </div>
  );
};
