import React, { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  Activity,
  ArrowLeft,
  ArrowRight,
  Check,
  Code2,
  Cookie,
  Copy,
  ExternalLink,
  Globe,
  KeyRound,
  RefreshCw,
  Shield,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import {
  hackerBrowserAction,
  hackerBrowserClearProxyLog,
  hackerBrowserGetCookies,
  hackerBrowserGetProxyLog,
  hackerBrowserGetState,
  hackerBrowserHide,
  hackerBrowserNavigate,
  hackerBrowserOpenOrSync,
  hackerBrowserSetProxy,
  hackerBrowserSyncCookiesToWorkspace,
  openExternalUrl,
} from "../api/bridge";
import type {
  HackerBrowserCookiesResultDto,
  HackerBrowserStateDto,
  HackerProxyEntryDto,
} from "../types/handler";

interface HackerBrowserPaneProps {
  visible: boolean;
  isResizing?: boolean;
  workspacePath?: string | null;
  onStatusToast: (msg: string) => void;
}

const PROXY_MODE_META: Record<string, { label: string; hint: string }> = {
  builtin: { label: "内置代理", hint: "Handler 持久化代理 (自动抓包 + 可选链路上游)" },
  burp: { label: "Burp 8080", hint: "转发至 Burp Suite http://127.0.0.1:8080" },
  yakit: { label: "Yakit 8083", hint: "转发至 Yakit MITM http://127.0.0.1:8083" },
  custom: { label: "自定义代理", hint: "指定任意 HTTP/SOCKS5 代理地址" },
  direct: { label: "直连", hint: "不走代理直接访问（仍保留持久化 Cookie/登录态）" },
};

export const HackerBrowserPane: React.FC<HackerBrowserPaneProps> = ({
  visible,
  isResizing = false,
  workspacePath,
  onStatusToast,
}) => {
  const viewportRef = useRef<HTMLDivElement | null>(null);
  const [browserState, setBrowserState] = useState<HackerBrowserStateDto | null>(null);
  const [urlInput, setUrlInput] = useState("https://www.bilibili.com/");
  const [subPanel, setSubPanel] = useState<"none" | "proxy" | "cookies" | "traffic">("none");
  const [proxyModeDraft, setProxyModeDraft] = useState("builtin");
  const [customProxyDraft, setCustomProxyDraft] = useState("http://127.0.0.1:8080");
  const [upstreamProxyDraft, setUpstreamProxyDraft] = useState("");
  const [savingProxy, setSavingProxy] = useState(false);

  const [cookieData, setCookieData] = useState<HackerBrowserCookiesResultDto | null>(null);
  const [loadingCookies, setLoadingCookies] = useState(false);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const [proxyEntries, setProxyEntries] = useState<HackerProxyEntryDto[]>([]);
  const [loadingTraffic, setLoadingTraffic] = useState(false);
  const [modalBlocked, setModalBlocked] = useState(false);

  // Detect any fixed full-screen modal overlays in the DOM so native child WebView hides cleanly underneath
  useEffect(() => {
    const checkModalOverlay = () => {
      const hasModal = Boolean(
        document.querySelector(".fixed.inset-0.z-50, .fixed.inset-0.z-\\[50\\], .fixed.inset-0.z-\\[60\\], .fixed.inset-0.z-\\[90\\], .fixed.inset-0.z-\\[100\\]"),
      );
      setModalBlocked(hasModal);
    };
    checkModalOverlay();
    const obs = new MutationObserver(checkModalOverlay);
    obs.observe(document.body, { childList: true, subtree: true });
    return () => obs.disconnect();
  }, []);

  const shouldShowNativeWebview = visible && !isResizing && subPanel === "none" && !modalBlocked;

  // Initial state load + live navigation listener
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    void hackerBrowserGetState()
      .then((st) => {
        if (disposed) return;
        setBrowserState(st);
        if (st.current_url) setUrlInput(st.current_url);
        setProxyModeDraft(st.proxy_mode || "builtin");
        if (st.custom_proxy_url) setCustomProxyDraft(st.custom_proxy_url);
        setUpstreamProxyDraft(st.upstream_proxy_url || "");
      })
      .catch(() => {});

    void listen<{ url?: string }>("handler://hacker-browser-navigated", (ev) => {
      if (disposed) return;
      const nextUrl = ev.payload?.url;
      if (nextUrl) {
        setUrlInput(nextUrl);
        setBrowserState((prev) => (prev ? { ...prev, current_url: nextUrl } : prev));
      }
    })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const syncBounds = useCallback(() => {
    const el = viewportRef.current;
    if (!shouldShowNativeWebview || !el) {
      void hackerBrowserHide().catch(() => {});
      return;
    }
    const rect = el.getBoundingClientRect();
    if (rect.width < 40 || rect.height < 40) {
      void hackerBrowserHide().catch(() => {});
      return;
    }
    void hackerBrowserOpenOrSync({
      x: Math.round(rect.left),
      y: Math.round(rect.top),
      width: Math.round(rect.width),
      height: Math.round(rect.height),
      visible: true,
    })
      .then(setBrowserState)
      .catch(() => {});
  }, [shouldShowNativeWebview]);

  useEffect(() => {
    syncBounds();
    const el = viewportRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    let raf = 0;
    const schedule = () => {
      if (raf) window.cancelAnimationFrame(raf);
      raf = window.requestAnimationFrame(() => {
        raf = 0;
        syncBounds();
      });
    };
    const ro = new ResizeObserver(schedule);
    ro.observe(el);
    window.addEventListener("resize", schedule);
    return () => {
      if (raf) window.cancelAnimationFrame(raf);
      ro.disconnect();
      window.removeEventListener("resize", schedule);
    };
  }, [syncBounds]);

  // Always hide native WebView when this pane unmounts
  useEffect(() => {
    return () => {
      void hackerBrowserHide().catch(() => {});
    };
  }, []);

  const handleNavigate = async (e?: React.FormEvent) => {
    e?.preventDefault();
    const target = urlInput.trim();
    if (!target) return;
    try {
      const st = await hackerBrowserNavigate(target);
      setBrowserState(st);
      setUrlInput(st.current_url);
      if (subPanel !== "none") setSubPanel("none");
    } catch (err) {
      onStatusToast(`打开 URL 失败: ${String(err)}`);
    }
  };

  const handleBrowserAction = async (
    action: "back" | "forward" | "reload" | "devtools" | "clear_data",
  ) => {
    try {
      const st = await hackerBrowserAction(action);
      setBrowserState(st);
      if (action === "clear_data") {
        onStatusToast("已清空内置黑客浏览器缓存与 Cookie");
      }
    } catch (err) {
      onStatusToast(`浏览器操作失败: ${String(err)}`);
    }
  };

  const loadCookies = async () => {
    setLoadingCookies(true);
    try {
      const res = await hackerBrowserGetCookies(urlInput.trim() || undefined);
      setCookieData(res);
    } catch (err) {
      onStatusToast(`读取 Cookie 失败: ${String(err)}`);
    } finally {
      setLoadingCookies(false);
    }
  };

  const loadTraffic = async () => {
    setLoadingTraffic(true);
    try {
      const list = await hackerBrowserGetProxyLog(120);
      setProxyEntries(list);
    } catch {
      setProxyEntries([]);
    } finally {
      setLoadingTraffic(false);
    }
  };

  const toggleSubPanel = (next: "proxy" | "cookies" | "traffic") => {
    setSubPanel((prev) => {
      const target = prev === next ? "none" : next;
      if (target === "cookies") void loadCookies();
      if (target === "traffic") void loadTraffic();
      return target;
    });
  };

  const handleSaveProxy = async () => {
    setSavingProxy(true);
    try {
      const st = await hackerBrowserSetProxy(
        proxyModeDraft,
        customProxyDraft.trim() || undefined,
        upstreamProxyDraft.trim(),
      );
      setBrowserState(st);
      setSubPanel("none");
      onStatusToast(
        st.active_proxy_url
          ? `黑客浏览器已切换代理: ${st.active_proxy_url}（登录态 Cookie 已保持）`
          : "黑客浏览器已切换为直连模式（登录态 Cookie 已保持）",
      );
    } catch (err) {
      onStatusToast(`应用代理配置失败: ${String(err)}`);
    } finally {
      setSavingProxy(false);
    }
  };

  const handleCopyText = async (key: string, text: string, label: string) => {
    if (!text) {
      onStatusToast(`暂无可复制的${label}`);
      return;
    }
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      window.setTimeout(() => setCopiedKey(null), 1500);
      onStatusToast(`已复制${label}`);
    } catch {
      onStatusToast("复制失败，请检查剪贴板权限");
    }
  };

  const handleSyncCookiesToWorkspace = async () => {
    if (!workspacePath) {
      onStatusToast("当前无打开的工作区，已复制 Cookie 到剪贴板");
      if (cookieData?.cookie_header) {
        await handleCopyText("header", cookieData.cookie_header, "Cookie Header");
      }
      return;
    }
    try {
      const savedPath = await hackerBrowserSyncCookiesToWorkspace(
        workspacePath,
        urlInput.trim() || undefined,
      );
      onStatusToast(`已将登录态 Cookie 同步至工作区 (${savedPath})，Agent 可直接调用 hacker_browser_get_cookies 复用`);
    } catch (err) {
      onStatusToast(`同步 Cookie 失败: ${String(err)}`);
    }
  };

  const activeProxyLabel = browserState
    ? browserState.proxy_mode === "direct"
      ? "直连"
      : browserState.active_proxy_url?.replace(/^https?:\/\//, "") ||
        PROXY_MODE_META[browserState.proxy_mode]?.label ||
        "内置代理"
    : "内置代理";

  return (
    <div className="h-full flex flex-col bg-[var(--bg-canvas)] text-xs min-h-0 min-w-0 overflow-hidden">
      {/* Top Browser Chrome Toolbar (matching Screenshot 5 sleek embedded browser bar) */}
      <div className="px-2.5 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-rail)]/80 space-y-1.5 shrink-0">
        <div className="flex items-center gap-1.5 min-w-0">
          <button
            type="button"
            onClick={() => void handleBrowserAction("back")}
            className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition shrink-0"
            title="后退"
          >
            <ArrowLeft className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => void handleBrowserAction("forward")}
            className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition shrink-0"
            title="前进"
          >
            <ArrowRight className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => void handleBrowserAction("reload")}
            className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition shrink-0"
            title="刷新页面"
          >
            <RefreshCw className="w-3.5 h-3.5" />
          </button>

          {/* Address Bar */}
          <form onSubmit={(e) => void handleNavigate(e)} className="flex-1 min-w-0 flex items-center">
            <div className="w-full flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus-within:border-[var(--border-strong)] transition">
              <Globe className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
              <input
                type="text"
                value={urlInput}
                onChange={(e) => setUrlInput(e.target.value)}
                placeholder="输入授权目标 URL (例如 https://target.example.com)"
                className="flex-1 min-w-0 bg-transparent text-[11.5px] font-mono text-[var(--text-primary)] outline-none placeholder:text-[var(--text-muted)]"
              />
            </div>
          </form>

          <button
            type="button"
            onClick={() => void handleBrowserAction("devtools")}
            className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition shrink-0"
            title="打开 DevTools 控制台"
          >
            <Code2 className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => void openExternalUrl(urlInput.trim() || "https://www.bilibili.com/")}
            className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition shrink-0"
            title="在系统外部浏览器打开"
          >
            <ExternalLink className="w-3.5 h-3.5" />
          </button>
        </div>

        {/* Second Micro-Bar: Persistent Proxy Pill + Cookie Vault + Traffic Log */}
        <div className="flex items-center justify-between gap-1.5 flex-wrap">
          <div className="flex items-center gap-1.5 min-w-0">
            <button
              type="button"
              onClick={() => toggleSubPanel("proxy")}
              className={`inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full border text-[10.5px] font-mono transition ${
                subPanel === "proxy"
                  ? "bg-emerald-500/20 border-emerald-500/45 text-emerald-300 font-medium"
                  : browserState?.proxy_mode === "direct"
                    ? "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    : "bg-emerald-500/10 border-emerald-500/30 text-emerald-300 hover:bg-emerald-500/20"
              }`}
              title="配置黑客浏览器持久代理（支持 Handler 内置代理 / Burp / Yakit / 自定义代理）"
            >
              <Shield className="w-3 h-3 shrink-0" />
              <span className="truncate max-w-[155px]">代理: {activeProxyLabel}</span>
            </button>

            <button
              type="button"
              onClick={() => toggleSubPanel("cookies")}
              className={`inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full border text-[10.5px] transition ${
                subPanel === "cookies"
                  ? "bg-amber-500/20 border-amber-500/45 text-amber-300 font-medium"
                  : "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:border-[var(--border-strong)]"
              }`}
              title="查看并提取当前站点全部 Cookie（含 HttpOnly），一键同步给 Agent"
            >
              <Cookie className="w-3 h-3 shrink-0 text-amber-400" />
              <span>Cookie / 登录态</span>
              {cookieData && cookieData.count > 0 && (
                <span className="font-mono text-[9.5px] text-amber-300">({cookieData.count})</span>
              )}
            </button>

            <button
              type="button"
              onClick={() => toggleSubPanel("traffic")}
              className={`inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full border text-[10.5px] transition ${
                subPanel === "traffic"
                  ? "bg-sky-500/20 border-sky-500/45 text-sky-300 font-medium"
                  : "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:border-[var(--border-strong)]"
              }`}
              title="查看内置代理捕获的请求记录"
            >
              <Activity className="w-3 h-3 shrink-0 text-sky-400" />
              <span>代理记录</span>
              {(browserState?.proxy_log_count ?? 0) > 0 && (
                <span className="font-mono text-[9.5px] text-sky-300">
                  ({browserState?.proxy_log_count})
                </span>
              )}
            </button>
          </div>

          <span className="text-[10px] text-[var(--text-muted)] hidden sm:inline">
            持久化会话 · Agent 自动读取 Cookie
          </span>
        </div>
      </div>

      {/* Sub-Panels (Proxy Config / Cookie Extractor / Traffic Log) — Native WebView hides cleanly while open */}
      {subPanel === "proxy" && (
        <div className="flex-1 overflow-y-auto p-3.5 space-y-3 bg-[var(--bg-canvas)]">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 font-semibold text-[var(--text-primary)]">
              <Shield className="w-4 h-4 text-emerald-400" />
              <span>持久化代理设置（Burp 风格）</span>
            </div>
            <button
              type="button"
              onClick={() => setSubPanel("none")}
              className="p-1 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-muted)]"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
          <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
            像 Burp 内置浏览器一样持久保持代理与独立浏览器配置目录（
            <code className="font-mono text-[10px]">{browserState?.profile_dir || "~/.handler/hacker_browser_profile"}</code>
            ），切换代理或重启 Handler 均不会丢失已登录的授权账号 Cookie。
          </p>

          <div className="grid grid-cols-1 gap-1.5">
            {(["builtin", "burp", "yakit", "custom", "direct"] as const).map((m) => {
              const active = proxyModeDraft === m;
              return (
                <button
                  key={m}
                  type="button"
                  onClick={() => setProxyModeDraft(m)}
                  className={`p-2.5 rounded-xl border text-left transition ${
                    active
                      ? "bg-emerald-500/12 border-emerald-500/45 text-[var(--text-primary)]"
                      : "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:border-[var(--border-strong)]"
                  }`}
                >
                  <div className="flex items-center justify-between">
                    <span className="font-medium text-xs">{PROXY_MODE_META[m].label}</span>
                    {m === "builtin" && browserState?.builtin_proxy_listen && (
                      <span className="font-mono text-[10px] text-emerald-300">
                        {browserState.builtin_proxy_listen}
                      </span>
                    )}
                  </div>
                  <div className="text-[10.5px] text-[var(--text-muted)] mt-0.5">
                    {PROXY_MODE_META[m].hint}
                  </div>
                </button>
              );
            })}
          </div>

          {proxyModeDraft === "custom" && (
            <div className="space-y-1">
              <label className="text-[11px] text-[var(--text-secondary)]">自定义代理地址</label>
              <input
                value={customProxyDraft}
                onChange={(e) => setCustomProxyDraft(e.target.value)}
                placeholder="http://127.0.0.1:8080 或 socks5://127.0.0.1:1080"
                className="w-full px-3 py-1.5 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-xs text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
              />
            </div>
          )}

          {proxyModeDraft === "builtin" && (
            <div className="space-y-1">
              <label className="text-[11px] text-[var(--text-secondary)]">
                可选上游级联代理（如同时转发给 Burp / Yakit / TscanPlus 代理池）
              </label>
              <input
                value={upstreamProxyDraft}
                onChange={(e) => setUpstreamProxyDraft(e.target.value)}
                placeholder="留空则直出，例: http://127.0.0.1:8080"
                className="w-full px-3 py-1.5 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-xs text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
              />
            </div>
          )}

          <div className="flex items-center justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={() => setSubPanel("none")}
              className="px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs text-[var(--text-secondary)]"
            >
              返回浏览器
            </button>
            <button
              type="button"
              disabled={savingProxy}
              onClick={() => void handleSaveProxy()}
              className="px-4 py-1.5 rounded-full bg-emerald-500/20 border border-emerald-500/45 text-emerald-300 hover:bg-emerald-500/30 text-xs font-medium transition disabled:opacity-50"
            >
              {savingProxy ? "应用中..." : "保存并保持代理"}
            </button>
          </div>
        </div>
      )}

      {subPanel === "cookies" && (
        <div className="flex-1 overflow-y-auto p-3.5 space-y-3 bg-[var(--bg-canvas)]">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 font-semibold text-[var(--text-primary)]">
              <KeyRound className="w-4 h-4 text-amber-400" />
              <span>当前站点登录态 Cookie（含 HttpOnly）</span>
            </div>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => void loadCookies()}
                className="p-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                title="重新读取 Cookie"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${loadingCookies ? "animate-spin" : ""}`} />
              </button>
              <button
                type="button"
                onClick={() => setSubPanel("none")}
                className="p-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-muted)]"
                title="返回浏览器"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          <div className="p-2.5 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2">
            <div className="flex items-center justify-between text-[11px]">
              <span className="font-mono text-sky-300 truncate">{cookieData?.url || urlInput}</span>
              <span className="font-mono text-amber-300 shrink-0">
                共 {cookieData?.count ?? 0} 条 · HttpOnly {cookieData?.http_only_count ?? 0}
              </span>
            </div>
            <div className="flex items-center gap-1.5 flex-wrap">
              <button
                type="button"
                onClick={() =>
                  void handleCopyText("header", cookieData?.cookie_header || "", "Cookie Header")
                }
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)]"
              >
                {copiedKey === "header" ? <Check className="w-3 h-3 text-emerald-400" /> : <Copy className="w-3 h-3" />}
                <span>复制 Cookie Header</span>
              </button>
              <button
                type="button"
                onClick={() =>
                  void handleCopyText(
                    "curl",
                    cookieData?.cookie_header
                      ? `curl -i -s -k -H "Cookie: ${cookieData.cookie_header}" "${cookieData.url}"`
                      : "",
                    "带 Cookie 的 cURL",
                  )
                }
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)]"
              >
                {copiedKey === "curl" ? <Check className="w-3 h-3 text-emerald-400" /> : <Copy className="w-3 h-3" />}
                <span>复制 cURL</span>
              </button>
              <button
                type="button"
                onClick={() => void handleSyncCookiesToWorkspace()}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-emerald-500/20 border border-emerald-500/45 text-emerald-300 hover:bg-emerald-500/30 text-[11px] font-medium"
              >
                <Upload className="w-3 h-3" />
                <span>同步给当前项目 Agent</span>
              </button>
              <button
                type="button"
                onClick={() => void handleBrowserAction("clear_data")}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-rose-500/12 border border-rose-500/35 text-rose-300 hover:bg-rose-500/20 text-[11px] ml-auto"
                title="清空浏览器全部 Cookie 与会话缓存"
              >
                <Trash2 className="w-3 h-3" />
                <span>清空会话</span>
              </button>
            </div>
          </div>

          {!cookieData || cookieData.cookies.length === 0 ? (
            <div className="py-10 text-center text-[11px] text-[var(--text-muted)]">
              当前站点暂无 Cookie。请在内置黑客浏览器中登录授权测试账号后重新点击「Cookie / 登录态」。
            </div>
          ) : (
            <div className="space-y-1.5">
              {cookieData.cookies.map((ck) => (
                <div
                  key={`${ck.domain}:${ck.name}`}
                  className="p-2 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-[10.5px] space-y-1"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-semibold text-[var(--text-primary)] truncate">{ck.name}</span>
                    <div className="flex items-center gap-1 shrink-0">
                      {ck.http_only && (
                        <span className="px-1.5 py-0.2 rounded-full bg-amber-500/15 text-amber-300 text-[9px]">
                          HttpOnly
                        </span>
                      )}
                      {ck.secure && (
                        <span className="px-1.5 py-0.2 rounded-full bg-emerald-500/15 text-emerald-300 text-[9px]">
                          Secure
                        </span>
                      )}
                      <span className="text-[9.5px] text-[var(--text-muted)]">{ck.domain}</span>
                    </div>
                  </div>
                  <div className="text-[10px] text-[var(--text-secondary)] break-all line-clamp-2">
                    {ck.value}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {subPanel === "traffic" && (
        <div className="flex-1 overflow-y-auto p-3.5 space-y-2.5 bg-[var(--bg-canvas)]">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 font-semibold text-[var(--text-primary)]">
              <Activity className="w-4 h-4 text-sky-400" />
              <span>持久化代理捕获记录 ({proxyEntries.length})</span>
            </div>
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={() => void loadTraffic()}
                className="p-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-secondary)]"
                title="刷新"
              >
                <RefreshCw className={`w-3.5 h-3.5 ${loadingTraffic ? "animate-spin" : ""}`} />
              </button>
              <button
                type="button"
                onClick={async () => {
                  await hackerBrowserClearProxyLog();
                  setProxyEntries([]);
                }}
                className="p-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-rose-300"
                title="清空记录"
              >
                <Trash2 className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={() => setSubPanel("none")}
                className="p-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-muted)]"
                title="返回浏览器"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          {proxyEntries.length === 0 ? (
            <div className="py-10 text-center text-[11px] text-[var(--text-muted)]">
              暂无代理流量记录。在内置黑客浏览器中浏览目标站时将自动记录经由本地代理的请求。
            </div>
          ) : (
            <div className="space-y-1.5">
              {proxyEntries.map((item) => (
                <div
                  key={item.id}
                  className="p-2 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-[10.5px] space-y-0.5"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-sky-300 font-semibold">{item.method}</span>
                    <span className="truncate flex-1 text-[var(--text-primary)]">{item.host}</span>
                    <div className="flex items-center gap-1 shrink-0">
                      {item.has_cookie && (
                        <span className="px-1.5 rounded-full bg-amber-500/15 text-amber-300 text-[9px]">
                          Cookie
                        </span>
                      )}
                      {item.has_auth && (
                        <span className="px-1.5 rounded-full bg-rose-500/15 text-rose-300 text-[9px]">
                          Auth
                        </span>
                      )}
                    </div>
                  </div>
                  <div className="text-[10px] text-[var(--text-muted)] truncate">{item.target}</div>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Native Embedded Chromium WebView2 Mount Surface */}
      {subPanel === "none" && (
        <div
          ref={viewportRef}
          className="flex-1 min-h-0 w-full relative bg-[#0c0d10] flex flex-col items-center justify-center text-center px-6"
        >
          <div className="space-y-2 max-w-xs pointer-events-none select-none opacity-75">
            <Globe className="w-7 h-7 mx-auto text-[var(--text-muted)]" />
            <div className="text-xs font-medium text-[var(--text-secondary)]">
              {isResizing
                ? "正在调整浏览器窗口尺寸..."
                : modalBlocked
                  ? "弹窗打开时已自动暂隐内置浏览器"
                  : "Handler 内置黑客浏览器（持久代理 + 登录态 Cookie 引擎）"}
            </div>
            <div className="text-[11px] text-[var(--text-muted)]">
              在上方地址栏输入授权目标 URL 回车即可打开；登录测试账号后 Agent 可直接调用{" "}
              <code className="font-mono">hacker_browser_get_cookies</code> 复用登录态。
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
