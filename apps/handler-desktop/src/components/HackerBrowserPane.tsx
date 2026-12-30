import React, { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  Activity,
  ArrowLeft,
  ArrowLeftRight,
  ArrowRight,
  Camera,
  Check,
  ChevronDown,
  ChevronRight,
  ChevronUp,
  Code2,
  Cookie,
  Copy,
  Download,
  ExternalLink,
  FolderLock,
  FolderPlus,
  Globe,
  History,
  KeyRound,
  Lock,
  Minus,
  Monitor,
  MoreHorizontal,
  Pin,
  PinOff,
  Plus,
  Power,
  Printer,
  Puzzle,
  RefreshCw,
  RotateCcw,
  Scan,
  Search,
  Settings,
  Smartphone,
  Tablet,
  Trash2,
  Upload,
  Users,
  Wrench,
  X,
} from "lucide-react";
import {
  hackerBrowserAction,
  hackerBrowserAddExtension,
  hackerBrowserCaptureScreenshot,
  hackerBrowserClearBrowsingData,
  hackerBrowserClearHistory,
  hackerBrowserDeleteHistoryItem,
  hackerBrowserFindInPage,
  hackerBrowserGetCookies,
  hackerBrowserGetState,
  hackerBrowserHide,
  hackerBrowserListHistory,
  hackerBrowserNavigate,
  hackerBrowserOpenOrSync,
  hackerBrowserQuickFrame,
  hackerBrowserRemoveExtension,
  hackerBrowserSetDeviceMode,
  hackerBrowserSetProxy,
  hackerBrowserSetZoom,
  hackerBrowserSyncCookiesToWorkspace,
  hackerBrowserUpdateExtension,
  hackerBrowserUpdateSettings,
  openExternalUrl,
  openLocalPath,
  pickLocalDirectory,
} from "../api/bridge";
import {
  BrowserDevToolsDock,
  type ChromiumDevToolsTab,
} from "./BrowserDevToolsDock";
import { BrowserDownloadsView } from "./BrowserDownloadsView";
import { BrowserImportModal } from "./BrowserImportModal";
import { HandlerLogo } from "./BrandIcons";
import type {
  BrowserExtensionRecord,
  BrowserHistoryEntryDto,
  BrowserScreenshotResultDto,
  HackerBrowserCookiesResultDto,
  HackerBrowserStateDto,
} from "../types/handler";

interface HackerBrowserPaneProps {
  visible: boolean;
  isResizing?: boolean;
  overlayBlocked?: boolean;
  workspacePath?: string | null;
  pendingNavigateUrl?: { url: string; nonce: number } | null;
  onOpenBrowserSettings?: () => void;
  onStatusToast: (msg: string) => void;
}

interface LocalBrowserTab {
  id: string;
  title: string;
  url: string;
}

type SubPanelKind =
  | "none"
  | "proxy_options"
  | "cookies"
  | "history"
  | "downloads"
  | "clear_data"
  | "screenshot"
  | "extensions_mgr";

const NEWTAB_URL = "handler://newtab";

const OMEGA_PROFILES = [
  {
    id: "direct",
    label: "[直接连接]",
    desc: "真正直连目标，绕过 Windows 系统代理 / VPN",
    ringColor: "border-neutral-400 text-neutral-300",
    dotColor: "bg-neutral-400",
  },
  {
    id: "system",
    label: "[系统代理]",
    desc: "自动继承 Windows 系统代理 / Clash / VPN",
    ringColor: "border-sky-400 text-sky-300",
    dotColor: "bg-sky-400",
  },
  {
    id: "builtin",
    label: "proxy (默认 6521)",
    desc: "Handler 内置 127.0.0.1:6521 抓包路由",
    ringColor: "border-cyan-400 text-cyan-300",
    dotColor: "bg-cyan-400",
  },
  {
    id: "burp",
    label: "burp",
    desc: "Burp Suite (127.0.0.1:8080)",
    ringColor: "border-emerald-400 text-emerald-300",
    dotColor: "bg-emerald-400",
  },
  {
    id: "yakit",
    label: "yakit",
    desc: "Yakit MITM (127.0.0.1:8083)",
    ringColor: "border-violet-400 text-violet-300",
    dotColor: "bg-violet-400",
  },
] as const;

const DEVICE_PRESETS = [
  { id: "desktop", label: "桌面端 (默认)", size: "自适应", icon: Monitor },
  { id: "iphone", label: "iPhone 15 Pro", size: "393 × 852", icon: Smartphone },
  { id: "ipad", label: "iPad Air", size: "820 × 1180", icon: Tablet },
  { id: "android", label: "Android Pixel 8", size: "412 × 915", icon: Smartphone },
] as const;

function labelFromUrl(url: string): string {
  if (!url || url === NEWTAB_URL) return "新标签页";
  try {
    const u = new URL(url);
    return u.hostname.replace(/^www\./, "") || url;
  } catch {
    return url.slice(0, 24);
  }
}

function displayAddressFromUrl(url: string, showFullUrl: boolean): string {
  if (!url || url === NEWTAB_URL) return "";
  if (showFullUrl) return url;
  try {
    const u = new URL(url);
    return u.host;
  } catch {
    return url;
  }
}

function makeNewTab(): LocalBrowserTab {
  return {
    id: `tab_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`,
    title: "新标签页",
    url: NEWTAB_URL,
  };
}

function recommendedAutoZoom(widthPx: number): number {
  if (widthPx <= 0 || widthPx >= 980) return 1.0;
  return Math.max(0.62, Math.min(1.0, Math.floor((widthPx / 980) * 100) / 100));
}

export const HackerBrowserPane: React.FC<HackerBrowserPaneProps> = ({
  visible,
  isResizing = false,
  overlayBlocked = false,
  workspacePath,
  pendingNavigateUrl = null,
  onOpenBrowserSettings,
  onStatusToast,
}) => {
  const viewportRef = useRef<HTMLDivElement | null>(null);
  const [browserState, setBrowserState] = useState<HackerBrowserStateDto | null>(null);
  const [tabs, setTabs] = useState<LocalBrowserTab[]>(() => [makeNewTab()]);
  const [activeTabId, setActiveTabId] = useState<string>(() => tabs[0].id);
  const [urlInput, setUrlInput] = useState("");
  const [urlFocused, setUrlFocused] = useState(false);
  const [startQuery, setStartQuery] = useState("");
  const [subPanel, setSubPanel] = useState<SubPanelKind>("none");

  // Popovers + frozen live frame backdrop (prevents black screen when clicking plugins/menus!)
  const [menuOpen, setMenuOpen] = useState(false);
  const [extMenuOpen, setExtMenuOpen] = useState(false);
  const [omegaOpen, setOmegaOpen] = useState(false);
  const [frozenFrame, setFrozenFrame] = useState<string | null>(null);
  const [deviceSubmenuOpen, setDeviceSubmenuOpen] = useState(false);
  const [hidePinnedBar, setHidePinnedBar] = useState(false);
  const [importModalOpen, setImportModalOpen] = useState(false);
  const [browserError, setBrowserError] = useState<string | null>(null);

  // Track manual zoom override so auto-fit never fights user's explicit zoom choice
  const manualZoomRef = useRef<boolean>(false);
  const lastAutoZoomRef = useRef<number>(1.0);

  // Find in page
  const [findOpen, setFindOpen] = useState(false);
  const [findQuery, setFindQuery] = useState("");
  const findInputRef = useRef<HTMLInputElement | null>(null);

  // Docked Chromium-Consistent DevTools (with integrated 抓包流量 tab!)
  const [devtoolsOpen, setDevtoolsOpen] = useState(false);
  const [devtoolsTab, setDevtoolsTab] = useState<ChromiumDevToolsTab>("elements");
  const [devtoolsHeight, setDevtoolsHeight] = useState(260);

  // Proxy Options Draft
  const [proxyModeDraft, setProxyModeDraft] = useState("system");
  const [customProxyDraft, setCustomProxyDraft] = useState("http://127.0.0.1:8080");
  const [upstreamProxyDraft, setUpstreamProxyDraft] = useState("");
  const [savingProxy, setSavingProxy] = useState(false);

  // Cookies Inspector
  const [cookieData, setCookieData] = useState<HackerBrowserCookiesResultDto | null>(null);
  const [loadingCookies, setLoadingCookies] = useState(false);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  // History
  const [historyItems, setHistoryItems] = useState<BrowserHistoryEntryDto[]>([]);
  const [historyFilter, setHistoryFilter] = useState("");

  // Clear browsing data options
  const [clearCookiesOpt, setClearCookiesOpt] = useState(true);
  const [clearCacheOpt, setClearCacheOpt] = useState(true);
  const [clearHistoryOpt, setClearHistoryOpt] = useState(false);
  const [clearDownloadsOpt, setClearDownloadsOpt] = useState(false);
  const [clearingData, setClearingData] = useState(false);

  // Screenshot preview
  const [lastScreenshot, setLastScreenshot] = useState<BrowserScreenshotResultDto | null>(null);
  const [capturingShot, setCapturingShot] = useState(false);

  const activeTab = tabs.find((t) => t.id === activeTabId) ?? tabs[0];
  const activeTabRef = useRef<LocalBrowserTab>(activeTab);
  activeTabRef.current = activeTab;

  const isNewTab = !activeTab || activeTab.url === NEWTAB_URL;
  const showFullUrl = browserState?.settings?.show_full_url ?? true;
  const zoomFactor = browserState?.zoom_factor ?? 1.0;
  const devicePreset = browserState?.device_preset ?? "desktop";
  const extensions: BrowserExtensionRecord[] = browserState?.settings?.extensions ?? [];
  const omegaExt = extensions.find((e) => e.id === "handler-omega-proxy");
  const activeProxyMode = browserState?.proxy_mode || "system";

  const anyPopoverOpen = menuOpen || extMenuOpen || omegaOpen;
  const nativeBlocked =
    !visible ||
    isResizing ||
    overlayBlocked ||
    anyPopoverOpen ||
    importModalOpen ||
    subPanel !== "none" ||
    isNewTab;

  const closeAllPopovers = useCallback(() => {
    setMenuOpen(false);
    setExtMenuOpen(false);
    setOmegaOpen(false);
    setDeviceSubmenuOpen(false);
    setFrozenFrame(null);
  }, []);

  // Capture live webpage frame (~15ms) right before opening any floating toolbar popover
  // so the webpage stays visibly rendered behind the popover with ZERO blackout flash!
  const toggleToolbarPopover = useCallback(
    async (kind: "menu" | "ext" | "omega") => {
      const alreadyOpen =
        (kind === "menu" && menuOpen) ||
        (kind === "ext" && extMenuOpen) ||
        (kind === "omega" && omegaOpen);
      if (alreadyOpen) {
        closeAllPopovers();
        return;
      }
      if (!isNewTab && subPanel === "none" && !anyPopoverOpen) {
        const frame = await hackerBrowserQuickFrame().catch(() => null);
        if (frame) setFrozenFrame(frame);
      }
      setMenuOpen(kind === "menu");
      setExtMenuOpen(kind === "ext");
      setOmegaOpen(kind === "omega");
      if (kind !== "menu") setDeviceSubmenuOpen(false);
    },
    [menuOpen, extMenuOpen, omegaOpen, isNewTab, subPanel, anyPopoverOpen, closeAllPopovers],
  );

  // Sync workspace context
  useEffect(() => {
    void hackerBrowserAction(`sync_workspace:${workspacePath ?? ""}`)
      .then((st) => {
        setBrowserState(st);
        setProxyModeDraft(st.proxy_mode || "system");
        setCustomProxyDraft(st.custom_proxy_url || "http://127.0.0.1:8080");
        setUpstreamProxyDraft(st.upstream_proxy_url || "");
      })
      .catch(() => {});
  }, [workspacePath]);

  // Initial state & recent history
  useEffect(() => {
    let active = true;
    void hackerBrowserGetState()
      .then((st) => {
        if (!active) return;
        setBrowserState(st);
        setProxyModeDraft(st.proxy_mode || "system");
        setCustomProxyDraft(st.custom_proxy_url || "http://127.0.0.1:8080");
        setUpstreamProxyDraft(st.upstream_proxy_url || "");
      })
      .catch(() => {});
    void hackerBrowserListHistory(8)
      .then((items) => {
        if (active) setHistoryItems(items);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);

  // Listen to native Chromium navigation, title, and download events
  useEffect(() => {
    let disposed = false;
    let unlistenNav: (() => void) | null = null;
    let unlistenTitle: (() => void) | null = null;
    let unlistenDl: (() => void) | null = null;

    void listen<{ url: string }>("handler://hacker-browser-navigated", (ev) => {
      const nextUrl = ev.payload?.url;
      if (!nextUrl) return;
      setBrowserError(null);
      setTabs((prev) =>
        prev.map((t) =>
          t.id === activeTabRef.current.id
            ? { ...t, url: nextUrl, title: t.url === nextUrl ? t.title : labelFromUrl(nextUrl) }
            : t,
        ),
      );
      if (!urlFocused) {
        setUrlInput(displayAddressFromUrl(nextUrl, showFullUrl));
      }
      setBrowserState((prev) => (prev ? { ...prev, current_url: nextUrl, active: true } : prev));
    }).then((fn) => {
      if (disposed) fn();
      else unlistenNav = fn;
    });

    void listen<{ title: string }>("handler://hacker-browser-title-changed", (ev) => {
      const nextTitle = ev.payload?.title?.trim();
      if (!nextTitle) return;
      setTabs((prev) =>
        prev.map((t) =>
          t.id === activeTabRef.current.id && t.url !== NEWTAB_URL
            ? { ...t, title: nextTitle }
            : t,
        ),
      );
    }).then((fn) => {
      if (disposed) fn();
      else unlistenTitle = fn;
    });

    void listen<{ url: string; path: string; status: string }>(
      "handler://hacker-browser-download",
      (ev) => {
        if (ev.payload?.status === "completed") {
          onStatusToast(`下载完成: ${ev.payload.path}`);
        }
      },
    ).then((fn) => {
      if (disposed) fn();
      else unlistenDl = fn;
    });

    return () => {
      disposed = true;
      unlistenNav?.();
      unlistenTitle?.();
      unlistenDl?.();
    };
  }, [onStatusToast, showFullUrl, urlFocused]);

  // Keep address bar synced
  useEffect(() => {
    if (!urlFocused) {
      setUrlInput(displayAddressFromUrl(activeTab?.url ?? NEWTAB_URL, showFullUrl));
    }
  }, [activeTab?.id, activeTab?.url, showFullUrl, urlFocused]);

  // Global keyboard shortcuts when browser pane is visible:
  // F12 / Ctrl+Shift+I -> Docked Chromium DevTools (Figure 2)
  // Alt+Shift+P -> OmegaProxy (Zero-freeze 6521 router)
  // Alt+Shift+T -> Open DevTools directly to 抓包流量 (Traffic) tab
  // Ctrl+F -> Find in page
  useEffect(() => {
    if (!visible) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "F12" || (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === "i")) {
        e.preventDefault();
        if (activeTabRef.current.url === NEWTAB_URL) {
          onStatusToast("请先打开目标网页再启动 F12 开发者工具");
          return;
        }
        setDevtoolsOpen((prev) => !prev);
      } else if (e.altKey && e.shiftKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        void toggleToolbarPopover("omega");
      } else if (e.altKey && e.shiftKey && e.key.toLowerCase() === "t") {
        e.preventDefault();
        closeAllPopovers();
        if (activeTabRef.current.url === NEWTAB_URL) {
          onStatusToast("请先打开目标网页再查看控制台抓包流量");
          return;
        }
        setDevtoolsTab("traffic");
        setDevtoolsOpen(true);
      } else if (e.ctrlKey && !e.shiftKey && e.key.toLowerCase() === "f" && !isNewTab) {
        e.preventDefault();
        setFindOpen(true);
        window.setTimeout(() => findInputRef.current?.focus(), 20);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [visible, isNewTab, closeAllPopovers, onStatusToast, toggleToolbarPopover]);

  // Sync native Chromium WebView2 bounds (integer-aligned pixels to prevent 1px white border) + proportional auto-fit zoom
  const syncViewportBounds = useCallback(
    async (explicitUrl?: string, forceShow?: boolean) => {
      const el = viewportRef.current;
      const shouldShow = forceShow ?? !nativeBlocked;
      if (!el || !shouldShow) {
        try {
          await hackerBrowserHide();
        } catch {
          // ignore
        }
        return;
      }
      const rect = el.getBoundingClientRect();
      const bx = Math.round(rect.left);
      const by = Math.round(rect.top);
      const bw = Math.floor(rect.width);
      const bh = Math.floor(rect.height);
      if (bw < 40 || bh < 40) {
        try {
          await hackerBrowserHide();
        } catch {
          // ignore
        }
        return;
      }
      const targetUrl = explicitUrl ?? activeTabRef.current.url;
      if (!targetUrl || targetUrl === NEWTAB_URL) {
        try {
          await hackerBrowserHide();
        } catch {
          // ignore
        }
        return;
      }
      try {
        const st = await hackerBrowserOpenOrSync({
          url: targetUrl,
          x: bx,
          y: by,
          width: bw,
          height: bh,
          visible: true,
        });
        setBrowserState(st);
        setBrowserError(null);

        // Proportional Auto-Fit Zoom for narrow drawer widths (eliminates horizontal clipping/scrollbars!)
        if (!manualZoomRef.current && (st.settings?.auto_fit_zoom ?? true)) {
          const targetZoom = recommendedAutoZoom(bw);
          if (Math.abs(targetZoom - lastAutoZoomRef.current) >= 0.03) {
            lastAutoZoomRef.current = targetZoom;
            const zSt = await hackerBrowserSetZoom(targetZoom).catch(() => null);
            if (zSt) setBrowserState(zSt);
          }
        }
      } catch (e) {
        setBrowserError(String(e));
      }
    },
    [nativeBlocked],
  );

  useEffect(() => {
    const timer = window.setTimeout(() => {
      void syncViewportBounds();
    }, 40);
    return () => window.clearTimeout(timer);
  }, [syncViewportBounds, activeTab?.id, activeTab?.url, findOpen, devtoolsOpen, devtoolsHeight]);

  // Re-sync bounds on ResizeObserver, window resize, AND Tauri native onResized (Fixes Figure 1 Maximize/Fullscreen blackout!)
  useEffect(() => {
    if (nativeBlocked) return;
    const el = viewportRef.current;
    if (!el) return;
    let rafId = 0;
    let t1 = 0;
    let t2 = 0;
    const trigger = () => {
      if (rafId) cancelAnimationFrame(rafId);
      rafId = requestAnimationFrame(() => {
        void syncViewportBounds();
      });
    };
    const triggerWithSettle = () => {
      trigger();
      window.clearTimeout(t1);
      window.clearTimeout(t2);
      t1 = window.setTimeout(() => void syncViewportBounds(), 120);
      t2 = window.setTimeout(() => void syncViewportBounds(), 280);
    };
    const ro = new ResizeObserver(trigger);
    ro.observe(el);
    window.addEventListener("resize", triggerWithSettle);

    let unlistenTauriResize: (() => void) | null = null;
    try {
      void getCurrentWindow()
        .onResized(() => triggerWithSettle())
        .then((fn) => {
          unlistenTauriResize = fn;
        })
        .catch(() => {});
    } catch {
      // ignore outside tauri
    }

    return () => {
      if (rafId) cancelAnimationFrame(rafId);
      window.clearTimeout(t1);
      window.clearTimeout(t2);
      ro.disconnect();
      window.removeEventListener("resize", triggerWithSettle);
      unlistenTauriResize?.();
    };
  }, [nativeBlocked, syncViewportBounds]);

  // Hide native child WebView cleanly on unmount
  useEffect(() => {
    return () => {
      void hackerBrowserHide().catch(() => {});
    };
  }, []);

  // Handle external navigation requests (e.g. RightDrawer launcher URL search bar)
  const lastNavNonceRef = useRef<number>(0);
  useEffect(() => {
    if (!visible || !pendingNavigateUrl?.url || pendingNavigateUrl.nonce === lastNavNonceRef.current) {
      return;
    }
    lastNavNonceRef.current = pendingNavigateUrl.nonce;
    const timer = window.setTimeout(() => {
      void navigateCurrentTab(pendingNavigateUrl.url);
    }, 60);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [visible, pendingNavigateUrl?.url, pendingNavigateUrl?.nonce]);

  const navigateCurrentTab = async (rawInput: string) => {
    const trimmed = rawInput.trim();
    if (!trimmed) return;
    closeAllPopovers();
    setSubPanel("none");
    setBrowserError(null);

    if (trimmed === NEWTAB_URL) {
      setTabs((prev) =>
        prev.map((t) =>
          t.id === activeTab.id ? { ...t, url: NEWTAB_URL, title: "新标签页" } : t,
        ),
      );
      setUrlInput("");
      await hackerBrowserHide().catch(() => {});
      return;
    }

    const el = viewportRef.current;
    const rect = el?.getBoundingClientRect();
    try {
      let st: HackerBrowserStateDto;
      if (rect && rect.width >= 40 && rect.height >= 40) {
        st = await hackerBrowserOpenOrSync({
          url: trimmed,
          x: Math.round(rect.left),
          y: Math.round(rect.top),
          width: Math.floor(rect.width),
          height: Math.floor(rect.height),
          visible: true,
        });
      } else {
        st = await hackerBrowserNavigate(trimmed);
      }
      const resolvedUrl = st.current_url || trimmed;
      setTabs((prev) =>
        prev.map((t) =>
          t.id === activeTab.id
            ? { ...t, url: resolvedUrl, title: labelFromUrl(resolvedUrl) }
            : t,
        ),
      );
      setUrlInput(displayAddressFromUrl(resolvedUrl, showFullUrl));
      setBrowserState(st);
      setBrowserError(null);
    } catch (e) {
      setBrowserError(String(e));
      onStatusToast(`访问失败: ${String(e)}`);
    }
  };

  const handleOpenNewTab = (initialUrl?: string) => {
    const nt = makeNewTab();
    if (initialUrl && initialUrl !== NEWTAB_URL) {
      nt.url = initialUrl;
      nt.title = labelFromUrl(initialUrl);
    }
    setTabs((prev) => [...prev, nt]);
    setActiveTabId(nt.id);
    setSubPanel("none");
    closeAllPopovers();
    setBrowserError(null);
    if (nt.url === NEWTAB_URL) {
      setUrlInput("");
      void hackerBrowserHide().catch(() => {});
    } else {
      setUrlInput(displayAddressFromUrl(nt.url, showFullUrl));
      window.setTimeout(() => {
        void syncViewportBounds(nt.url, true);
      }, 40);
    }
  };

  const handleCloseTab = (tabId: string, e: React.MouseEvent) => {
    e.stopPropagation();
    setTabs((prev) => {
      if (prev.length <= 1) {
        const fresh = makeNewTab();
        setActiveTabId(fresh.id);
        setUrlInput("");
        void hackerBrowserHide().catch(() => {});
        return [fresh];
      }
      const idx = prev.findIndex((t) => t.id === tabId);
      const next = prev.filter((t) => t.id !== tabId);
      if (tabId === activeTabId) {
        const fallback = next[Math.max(0, idx - 1)] ?? next[0];
        setActiveTabId(fallback.id);
      }
      return next;
    });
  };

  const handleSleepBrowser = async () => {
    try {
      const st = await hackerBrowserAction("sleep");
      setBrowserState(st);
      const fresh = makeNewTab();
      setTabs([fresh]);
      setActiveTabId(fresh.id);
      setUrlInput("");
      setSubPanel("none");
      setDevtoolsOpen(false);
      closeAllPopovers();
      onStatusToast("内置 Chromium 已休眠并释放渲染内存");
    } catch (e) {
      onStatusToast(`休眠失败: ${String(e)}`);
    }
  };

  const handleToggleProfileMode = async () => {
    const isProject = (browserState?.profile_mode ?? "project") === "project";
    const action = isProject ? "set_profile_shared" : "set_profile_project";
    try {
      const st = await hackerBrowserAction(action);
      setBrowserState(st);
      onStatusToast(
        isProject
          ? "已切换为全局共享 Profile（跨项目复用登录态）"
          : "已切换为项目级独立 Profile（按项目隔离 Cookie）",
      );
      if (!isNewTab) {
        window.setTimeout(() => void syncViewportBounds(activeTab.url, true), 120);
      }
    } catch (e) {
      onStatusToast(`切换 Profile 失败: ${String(e)}`);
    }
  };

  // Zero-freeze <1ms live proxy switch (no WebView2 close/reopen!)
  const handleSelectOmegaProfile = async (profileId: string) => {
    closeAllPopovers();
    setSavingProxy(true);
    try {
      const st = await hackerBrowserSetProxy(
        profileId,
        customProxyDraft,
        upstreamProxyDraft,
      );
      setBrowserState(st);
      setProxyModeDraft(st.proxy_mode);
      const label = OMEGA_PROFILES.find((p) => p.id === profileId)?.label ?? profileId;
      onStatusToast(`代理已瞬时切换至：${label}`);
    } catch (e) {
      onStatusToast(`切换代理失败: ${String(e)}`);
    } finally {
      setSavingProxy(false);
    }
  };

  const handleSaveProxyOptions = async () => {
    setSavingProxy(true);
    try {
      const st = await hackerBrowserSetProxy(
        proxyModeDraft,
        customProxyDraft,
        upstreamProxyDraft,
      );
      setBrowserState(st);
      setSubPanel("none");
      onStatusToast(`代理配置已瞬时生效 (${st.proxy_mode})`);
    } catch (e) {
      onStatusToast(`保存代理失败: ${String(e)}`);
    } finally {
      setSavingProxy(false);
    }
  };

  const handleRefreshCookies = async () => {
    setLoadingCookies(true);
    try {
      const res = await hackerBrowserGetCookies(isNewTab ? undefined : activeTab.url);
      setCookieData(res);
    } catch (e) {
      onStatusToast(`读取 Cookie 失败: ${String(e)}`);
    } finally {
      setLoadingCookies(false);
    }
  };

  const handleSyncCookiesToWorkspace = async () => {
    if (!workspacePath) {
      onStatusToast("请先打开一个项目工作区再同步 Cookie");
      return;
    }
    try {
      const path = await hackerBrowserSyncCookiesToWorkspace(
        workspacePath,
        isNewTab ? undefined : activeTab.url,
      );
      onStatusToast(`已同步登录态 Cookie（含 HttpOnly）至 ${path}`);
    } catch (e) {
      onStatusToast(`同步 Cookie 失败: ${String(e)}`);
    }
  };

  const handleOpenHistory = async () => {
    closeAllPopovers();
    setSubPanel("history");
    try {
      const list = await hackerBrowserListHistory(200);
      setHistoryItems(list);
    } catch {
      setHistoryItems([]);
    }
  };

  const handleAdjustZoom = async (nextScale: number, resetManual = false) => {
    manualZoomRef.current = !resetManual;
    const clamped = Math.round(Math.min(2.5, Math.max(0.5, nextScale)) * 100) / 100;
    try {
      const st = await hackerBrowserSetZoom(clamped);
      setBrowserState(st);
    } catch (e) {
      onStatusToast(`缩放失败: ${String(e)}`);
    }
  };

  const handleSetDevice = async (preset: string) => {
    try {
      const st = await hackerBrowserSetDeviceMode(preset);
      setBrowserState(st);
      closeAllPopovers();
      const label = DEVICE_PRESETS.find((d) => d.id === preset)?.label ?? preset;
      onStatusToast(`设备仿真已切换：${label}`);
    } catch (e) {
      onStatusToast(`切换设备工具栏失败: ${String(e)}`);
    }
  };

  const handleCaptureScreenshot = async () => {
    if (isNewTab) {
      onStatusToast("请先打开目标网页后再截取屏幕截图");
      return;
    }
    closeAllPopovers();
    setCapturingShot(true);
    try {
      const res = await hackerBrowserCaptureScreenshot(workspacePath);
      setLastScreenshot(res);
      setSubPanel("screenshot");
      onStatusToast(`截图已保存：${res.path}`);
    } catch (e) {
      onStatusToast(`截图失败: ${String(e)}`);
    } finally {
      setCapturingShot(false);
    }
  };

  const handleClearBrowsingData = async () => {
    setClearingData(true);
    try {
      const st = await hackerBrowserClearBrowsingData({
        cookies: clearCookiesOpt,
        cache: clearCacheOpt,
        history: clearHistoryOpt,
        downloads: clearDownloadsOpt,
      });
      setBrowserState(st);
      if (clearHistoryOpt) setHistoryItems([]);
      setSubPanel("none");
      onStatusToast("已清除选定的浏览数据");
    } catch (e) {
      onStatusToast(`清除浏览数据失败: ${String(e)}`);
    } finally {
      setClearingData(false);
    }
  };

  const handleLoadUnpackedExtension = async () => {
    try {
      const picked = await pickLocalDirectory();
      if (!picked) return;
      const st = await hackerBrowserAddExtension(picked);
      setBrowserState(st);
      onStatusToast("已加载 Chromium 扩展程序，重新打开网页后生效");
    } catch (e) {
      onStatusToast(`加载扩展失败: ${String(e)}`);
    }
  };

  const handleCopy = async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      window.setTimeout(() => setCopiedKey(null), 1500);
    } catch {
      onStatusToast("复制失败");
    }
  };

  const startDevtoolsResize = (e: React.MouseEvent) => {
    e.preventDefault();
    const startY = e.clientY;
    const startH = devtoolsHeight;
    const onMove = (ev: MouseEvent) => {
      const delta = startY - ev.clientY;
      setDevtoolsHeight(Math.max(160, Math.min(540, startH + delta)));
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  const isProjectProfile = (browserState?.profile_mode ?? "project") === "project";
  const scopeTargets = browserState?.scope_targets ?? [];
  const activeOmegaMeta =
    OMEGA_PROFILES.find((p) => p.id === activeProxyMode) ?? OMEGA_PROFILES[1];

  const filteredHistory = historyFilter.trim()
    ? historyItems.filter(
        (h) =>
          h.title.toLowerCase().includes(historyFilter.toLowerCase()) ||
          h.url.toLowerCase().includes(historyFilter.toLowerCase()),
      )
    : historyItems;

  return (
    <div className="h-full flex flex-col bg-[#141517] text-[var(--text-primary)] select-none overflow-hidden relative border-0">
      {/* Row 1: Codex-style Multi-Tab Strip */}
      <div className="h-9 px-2 bg-[#111214] border-b border-white/[0.06] flex items-center gap-1 shrink-0 overflow-hidden">
        <div className="flex items-center gap-1 flex-1 min-w-0 overflow-x-auto no-scrollbar">
          {tabs.map((tab) => {
            const isActive = tab.id === activeTab.id;
            const isTabNew = tab.url === NEWTAB_URL;
            return (
              <div
                key={tab.id}
                onClick={() => {
                  setActiveTabId(tab.id);
                  setSubPanel("none");
                  closeAllPopovers();
                  setBrowserError(null);
                }}
                className={`group h-7 max-w-[180px] min-w-[92px] px-2.5 rounded-lg flex items-center gap-1.5 text-[11px] cursor-pointer transition shrink-0 ${
                  isActive
                    ? "bg-[#222428] text-white border border-white/10 shadow-sm"
                    : "text-neutral-400 hover:bg-white/[0.05] hover:text-neutral-200 border border-transparent"
                }`}
                title={tab.url === NEWTAB_URL ? "Handler 新标签页" : `${tab.title} — ${tab.url}`}
              >
                {isTabNew ? (
                  <HandlerLogo size={13} className="shrink-0" />
                ) : (
                  <Globe className="w-3 h-3 text-emerald-400 shrink-0" />
                )}
                <span className="truncate flex-1 font-medium">{tab.title}</span>
                <button
                  type="button"
                  onClick={(e) => handleCloseTab(tab.id, e)}
                  className="w-4 h-4 rounded hover:bg-white/10 flex items-center justify-center opacity-60 group-hover:opacity-100 text-neutral-400 hover:text-white shrink-0"
                  title="关闭标签页"
                >
                  <X className="w-2.5 h-2.5" />
                </button>
              </div>
            );
          })}

          <button
            type="button"
            onClick={() => handleOpenNewTab()}
            className="h-7 px-2 rounded-lg text-[11px] text-neutral-400 hover:text-white hover:bg-white/[0.06] flex items-center gap-1 shrink-0 transition"
            title="新建标签页"
          >
            <Plus className="w-3.5 h-3.5" />
          </button>
        </div>

        {/* Right tab-bar controls */}
        <div className="flex items-center gap-1 shrink-0 pl-1">
          <button
            type="button"
            onClick={() => void handleToggleProfileMode()}
            className={`h-6 px-2 rounded-md text-[10px] flex items-center gap-1 border transition ${
              isProjectProfile
                ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-300"
                : "bg-sky-500/10 border-sky-500/30 text-sky-300"
            }`}
            title={
              isProjectProfile
                ? `项目隔离 (${browserState?.active_project_slug || "默认"}) · 点击切共享`
                : "全局共享 Profile · 点击切项目隔离"
            }
          >
            {isProjectProfile ? (
              <FolderLock className="w-3 h-3" />
            ) : (
              <Users className="w-3 h-3" />
            )}
            <span>{isProjectProfile ? "隔离" : "共享"}</span>
          </button>

          {!isNewTab && (
            <button
              type="button"
              onClick={() => setDevtoolsOpen((v) => !v)}
              className={`w-6 h-6 rounded-md flex items-center justify-center transition ${
                devtoolsOpen
                  ? "bg-emerald-500/20 text-emerald-300"
                  : "hover:bg-white/10 text-neutral-400 hover:text-white"
              }`}
              title="切换底部 Chromium 开发者工具 (F12)"
            >
              <Code2 className="w-3.5 h-3.5" />
            </button>
          )}

          {!isNewTab && (
            <button
              type="button"
              onClick={() => void openExternalUrl(activeTab.url)}
              className="w-6 h-6 rounded-md hover:bg-white/10 text-neutral-400 hover:text-white flex items-center justify-center transition"
              title="在系统默认浏览器中打开"
            >
              <ExternalLink className="w-3.5 h-3.5" />
            </button>
          )}

          {browserState?.active && (
            <button
              type="button"
              onClick={() => void handleSleepBrowser()}
              className="w-6 h-6 rounded-md hover:bg-rose-500/20 text-neutral-400 hover:text-rose-300 flex items-center justify-center transition"
              title="休眠内置 Chromium 并释放内存"
            >
              <Power className="w-3.5 h-3.5" />
            </button>
          )}
        </div>
      </div>

      {/* Row 2: Navigation Bar + Pill Omnibox + Pinned Plugins (ZeroOmega / Sniffer) + Extensions (Figure 5) + `...` */}
      <div className="h-10 px-2 bg-[#16171a] border-b border-white/[0.06] flex items-center gap-1 shrink-0">
        <button
          type="button"
          disabled={isNewTab}
          onClick={() => void hackerBrowserAction("back")}
          className="w-7 h-7 rounded-full hover:bg-white/10 flex items-center justify-center text-neutral-300 disabled:opacity-30 transition"
          title="后退"
        >
          <ArrowLeft className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          disabled={isNewTab}
          onClick={() => void hackerBrowserAction("forward")}
          className="w-7 h-7 rounded-full hover:bg-white/10 flex items-center justify-center text-neutral-300 disabled:opacity-30 transition"
          title="前进"
        >
          <ArrowRight className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          disabled={isNewTab}
          onClick={() => void hackerBrowserAction("reload")}
          className="w-7 h-7 rounded-full hover:bg-white/10 flex items-center justify-center text-neutral-300 disabled:opacity-30 transition"
          title="刷新"
        >
          <RefreshCw className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          disabled={isNewTab || capturingShot}
          onClick={() => void handleCaptureScreenshot()}
          className="w-7 h-7 rounded-full hover:bg-white/10 flex items-center justify-center text-neutral-300 disabled:opacity-30 transition"
          title="截取屏幕截图"
        >
          <Scan className="w-3.5 h-3.5" />
        </button>

        {/* Pill Omnibox */}
        <form
          className="flex-1 min-w-0 flex items-center gap-1.5 h-7 px-3 rounded-full bg-[#24262b] border border-white/[0.08] focus-within:border-emerald-500/60 transition"
          onSubmit={(e) => {
            e.preventDefault();
            void navigateCurrentTab(urlInput);
          }}
        >
          {isNewTab ? (
            <Search className="w-3.5 h-3.5 text-neutral-400 shrink-0" />
          ) : activeTab.url.startsWith("https://") ? (
            <Lock className="w-3 h-3 text-emerald-400 shrink-0" />
          ) : (
            <Globe className="w-3 h-3 text-amber-400 shrink-0" />
          )}
          <input
            type="text"
            value={urlInput}
            onFocus={(e) => {
              setUrlFocused(true);
              if (!isNewTab) {
                setUrlInput(activeTab.url);
                window.setTimeout(() => e.target.select(), 0);
              }
            }}
            onBlur={() => {
              setUrlFocused(false);
              setUrlInput(displayAddressFromUrl(activeTab?.url ?? NEWTAB_URL, showFullUrl));
            }}
            onChange={(e) => setUrlInput(e.target.value)}
            placeholder="输入目标 URL 或搜索词回车..."
            className="flex-1 min-w-0 bg-transparent text-[12px] font-mono text-white placeholder:text-neutral-500 outline-none text-center focus:text-left"
          />
          {devicePreset !== "desktop" && (
            <span className="px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 text-[9px] font-mono shrink-0">
              {devicePreset.toUpperCase()}
            </span>
          )}
        </form>

        {/* Pinned Built-in OmegaProxy Icon (Zero-Freeze 6521 Router) */}
        {!hidePinnedBar && (omegaExt?.pinned ?? true) && (
          <button
            type="button"
            onClick={() => void toggleToolbarPopover("omega")}
            className={`w-7 h-7 rounded-full flex items-center justify-center transition ${
              omegaOpen ? "bg-white/20" : "hover:bg-white/10"
            }`}
            title={`OmegaProxy: ${activeOmegaMeta.label} (${omegaExt?.shortcut || "Alt+Shift+P"})`}
          >
            <span
              className={`w-4 h-4 rounded-full border-[3px] block ${activeOmegaMeta.ringColor}`}
            />
          </button>
        )}

        {/* Extensions Puzzle Button */}
        <button
          type="button"
          onClick={() => void toggleToolbarPopover("ext")}
          className={`w-7 h-7 rounded-full flex items-center justify-center transition ${
            extMenuOpen
              ? "bg-white/20 text-white"
              : "bg-white/[0.06] hover:bg-white/15 text-neutral-200"
          }`}
          title="扩展程序"
        >
          <Puzzle className="w-3.5 h-3.5" />
        </button>

        {/* Circular `...` Browser Menu Button */}
        <button
          type="button"
          onClick={() => void toggleToolbarPopover("menu")}
          className={`w-7 h-7 rounded-full flex items-center justify-center transition ${
            menuOpen
              ? "bg-white/20 text-white"
              : "bg-white/[0.06] hover:bg-white/15 text-neutral-200"
          }`}
          title="更多浏览器功能"
        >
          <MoreHorizontal className="w-4 h-4" />
        </button>
      </div>

      {/* Inline Find-in-page bar */}
      {findOpen && (
        <div className="px-3 py-1.5 bg-[#1b1c20] border-b border-white/10 flex items-center gap-2 text-xs shrink-0">
          <Search className="w-3.5 h-3.5 text-neutral-400 shrink-0" />
          <input
            ref={findInputRef}
            value={findQuery}
            onChange={(e) => {
              setFindQuery(e.target.value);
              if (e.target.value.trim()) {
                void hackerBrowserFindInPage(e.target.value, true);
              }
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void hackerBrowserFindInPage(findQuery, !e.shiftKey);
              } else if (e.key === "Escape") {
                setFindOpen(false);
              }
            }}
            placeholder="在当前页面中查找..."
            className="flex-1 bg-transparent text-white outline-none text-xs"
          />
          <button
            type="button"
            onClick={() => void hackerBrowserFindInPage(findQuery, false)}
            className="w-6 h-6 rounded hover:bg-white/10 flex items-center justify-center text-neutral-300"
          >
            <ChevronUp className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => void hackerBrowserFindInPage(findQuery, true)}
            className="w-6 h-6 rounded hover:bg-white/10 flex items-center justify-center text-neutral-300"
          >
            <ChevronDown className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => setFindOpen(false)}
            className="w-6 h-6 rounded hover:bg-white/10 flex items-center justify-center text-neutral-400 hover:text-white"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      )}

      {/* ZeroOmega-Style Compact Proxy Switcher Popover (Zero-Freeze 127.0.0.1:6521) */}
      {omegaOpen && (
        <div
          className="absolute inset-0 top-[76px] z-40 bg-black/15"
          onClick={() => closeAllPopovers()}
        >
          <div
            className="absolute right-10 top-1.5 w-[236px] rounded-2xl bg-[#1f2228]/95 backdrop-blur-md border border-white/10 shadow-2xl py-1.5 text-[13px] text-neutral-100 overflow-hidden"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="px-3.5 py-1.5 flex items-center justify-between text-[11px] text-neutral-400 border-b border-white/8 mb-1">
              <span className="font-semibold text-neutral-200">OmegaProxy · :6521</span>
              <span className="font-mono text-[10px] text-emerald-400">
                {omegaExt?.shortcut || "Alt+Shift+P"}
              </span>
            </div>
            {OMEGA_PROFILES.map((prof) => {
              const active = activeProxyMode === prof.id;
              return (
                <button
                  key={prof.id}
                  type="button"
                  disabled={savingProxy}
                  onClick={() => void handleSelectOmegaProfile(prof.id)}
                  className={`w-full px-3.5 py-2 flex items-center justify-between gap-2 text-left transition ${
                    active
                      ? "bg-sky-500/20 text-sky-200 ring-1 ring-inset ring-sky-400/40"
                      : "hover:bg-white/10 text-neutral-200"
                  }`}
                >
                  <span className="flex items-center gap-2.5 min-w-0">
                    {prof.id === "direct" ? (
                      <ArrowLeftRight className="w-3.5 h-3.5 text-neutral-400 shrink-0" />
                    ) : prof.id === "system" ? (
                      <Power className="w-3.5 h-3.5 text-sky-400 shrink-0" />
                    ) : (
                      <span className={`w-2.5 h-2.5 rounded-full shrink-0 ${prof.dotColor}`} />
                    )}
                    <span className="truncate font-medium">{prof.label}</span>
                  </span>
                  {active && <Check className="w-3.5 h-3.5 text-sky-300 shrink-0" />}
                </button>
              );
            })}
            <div className="my-1 border-t border-white/10" />
            <button
              type="button"
              onClick={() => {
                closeAllPopovers();
                setSubPanel("proxy_options");
              }}
              className="w-full px-3.5 py-2 flex items-center gap-2.5 hover:bg-white/10 text-neutral-200 transition text-left"
            >
              <Wrench className="w-3.5 h-3.5 text-sky-400" />
              <span>选项</span>
            </button>
            {!isNewTab && (
              <button
                type="button"
                onClick={() => {
                  closeAllPopovers();
                  setDevtoolsTab("traffic");
                  setDevtoolsOpen(true);
                }}
                className="w-full px-3.5 py-2 flex items-center gap-2.5 hover:bg-white/10 text-emerald-300 transition text-left"
              >
                <Activity className="w-3.5 h-3.5" />
                <span>在控制台查看抓包流量</span>
              </button>
            )}
          </div>
        </div>
      )}

      {/* Chromium-Style Extensions Popover */}
      {extMenuOpen && (
        <div
          className="absolute inset-0 top-[76px] z-40 bg-black/15"
          onClick={() => closeAllPopovers()}
        >
          <div
            className="absolute right-6 top-1.5 w-[272px] rounded-2xl bg-[#22252b]/95 backdrop-blur-md border border-white/10 shadow-2xl py-2 text-[13px] text-neutral-100 overflow-hidden"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="px-3.5 pb-1.5 text-xs font-medium text-neutral-400">
              扩展程序 ({extensions.length})
            </div>

            {extensions.length === 0 ? (
              <div className="px-3.5 py-2 text-xs text-neutral-500">未安装扩展程序</div>
            ) : (
              <div className="px-1.5 space-y-0.5 max-h-52 overflow-y-auto">
                {extensions.map((ext) => (
                  <div
                    key={ext.id}
                    className="px-2.5 py-2 rounded-xl hover:bg-white/[0.06] flex items-center justify-between gap-2 transition"
                  >
                    <button
                      type="button"
                      onClick={() => {
                        if (ext.id === "handler-omega-proxy") {
                          setExtMenuOpen(false);
                          setOmegaOpen(true);
                        } else {
                          closeAllPopovers();
                          setSubPanel("extensions_mgr");
                        }
                      }}
                      className="min-w-0 flex-1 text-left"
                    >
                      <div className="text-xs font-medium text-white truncate flex items-center gap-1.5">
                        <span>{ext.name}</span>
                        {ext.builtin && (
                          <span className="px-1.5 py-0.2 rounded bg-emerald-500/15 text-emerald-300 text-[9px]">
                            内置
                          </span>
                        )}
                      </div>
                      <div className="text-[10px] font-mono text-neutral-400 truncate">
                        {ext.shortcut || `v${ext.version}`}
                      </div>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        void hackerBrowserUpdateExtension({
                          id: ext.id,
                          pinned: !ext.pinned,
                        }).then(setBrowserState);
                      }}
                      className={`w-7 h-7 rounded-lg flex items-center justify-center transition ${
                        ext.pinned
                          ? "text-sky-300 bg-sky-500/15"
                          : "text-neutral-500 hover:bg-white/10 hover:text-neutral-200"
                      }`}
                      title={ext.pinned ? "取消固定到工具栏" : "固定到工具栏"}
                    >
                      {ext.pinned ? (
                        <Pin className="w-3.5 h-3.5" />
                      ) : (
                        <PinOff className="w-3.5 h-3.5" />
                      )}
                    </button>
                  </div>
                ))}
              </div>
            )}

            <div className="my-1.5 border-t border-white/10" />

            <button
              type="button"
              onClick={() => {
                setExtMenuOpen(false);
                setSubPanel("extensions_mgr");
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 transition text-left"
            >
              <span>管理扩展程序</span>
              <ExternalLink className="w-3.5 h-3.5 text-neutral-400" />
            </button>

            <button
              type="button"
              onClick={() => {
                setExtMenuOpen(false);
                handleOpenNewTab("https://chromewebstore.google.com/");
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 transition text-left"
            >
              <span>访问网上应用商店</span>
              <ExternalLink className="w-3.5 h-3.5 text-neutral-400" />
            </button>

            <button
              type="button"
              onClick={() => {
                setHidePinnedBar((v) => !v);
                setExtMenuOpen(false);
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 transition text-left"
            >
              <span>{hidePinnedBar ? "在工具栏中显示插件" : "从工具栏中隐藏"}</span>
              <PinOff className="w-3.5 h-3.5 text-neutral-400" />
            </button>
          </div>
        </div>
      )}

      {/* `...` Popover Menu */}
      {menuOpen && (
        <div
          className="absolute inset-0 top-[76px] z-40 bg-black/15"
          onClick={() => closeAllPopovers()}
        >
          <div
            className="absolute right-2.5 top-1.5 w-[264px] rounded-2xl bg-[#22252b]/95 backdrop-blur-md border border-white/10 shadow-2xl py-1.5 text-[13px] text-neutral-100 overflow-hidden"
            onClick={(e) => e.stopPropagation()}
          >
            <button
              type="button"
              disabled={isNewTab}
              onClick={() => {
                closeAllPopovers();
                setFindOpen(true);
                window.setTimeout(() => findInputRef.current?.focus(), 30);
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 disabled:opacity-40 transition text-left"
            >
              <span>在页面中查找</span>
              <span className="text-[10px] font-mono text-neutral-400">Ctrl+F</span>
            </button>

            <button
              type="button"
              disabled={isNewTab}
              onClick={() => {
                closeAllPopovers();
                void hackerBrowserAction("print").catch((e) =>
                  onStatusToast(`打印失败: ${String(e)}`),
                );
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 disabled:opacity-40 transition text-left"
            >
              <span>打印</span>
              <Printer className="w-3.5 h-3.5 text-neutral-400" />
            </button>

            <div className="my-1 border-t border-white/10" />

            <div className="px-3.5 py-2 flex items-center justify-between gap-2">
              <span className="text-neutral-200">缩放</span>
              <div className="flex items-center gap-1.5">
                <div className="inline-flex items-center rounded-lg border border-white/12 bg-black/25 overflow-hidden">
                  <button
                    type="button"
                    onClick={() => void handleAdjustZoom(zoomFactor - 0.1)}
                    className="w-7 h-6 hover:bg-white/10 flex items-center justify-center text-neutral-300"
                  >
                    <Minus className="w-3 h-3" />
                  </button>
                  <span className="px-2 text-[11px] font-mono text-white min-w-[44px] text-center">
                    {Math.round(zoomFactor * 100)}%
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleAdjustZoom(zoomFactor + 0.1)}
                    className="w-7 h-6 hover:bg-white/10 flex items-center justify-center text-neutral-300"
                  >
                    <Plus className="w-3 h-3" />
                  </button>
                </div>
                <button
                  type="button"
                  onClick={() => void handleAdjustZoom(1.0, true)}
                  className="w-6 h-6 rounded-lg hover:bg-white/10 flex items-center justify-center text-neutral-400 hover:text-white"
                  title="重置并恢复自适应比例"
                >
                  <RotateCcw className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            <div className="my-1 border-t border-white/10" />

            <button
              type="button"
              onClick={() => setDeviceSubmenuOpen((o) => !o)}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 transition text-left"
            >
              <span>设备工具栏</span>
              <ChevronRight
                className={`w-3.5 h-3.5 text-neutral-400 transition-transform ${
                  deviceSubmenuOpen ? "rotate-90" : ""
                }`}
              />
            </button>
            {deviceSubmenuOpen && (
              <div className="mx-2 mb-1.5 p-1 rounded-xl bg-black/30 border border-white/8 space-y-0.5">
                {DEVICE_PRESETS.map((preset) => {
                  const Icon = preset.icon;
                  const active = devicePreset === preset.id;
                  return (
                    <button
                      key={preset.id}
                      type="button"
                      onClick={() => void handleSetDevice(preset.id)}
                      className={`w-full px-2.5 py-1.5 rounded-lg flex items-center justify-between text-[11px] transition ${
                        active
                          ? "bg-emerald-500/20 text-emerald-300"
                          : "text-neutral-300 hover:bg-white/8"
                      }`}
                    >
                      <span className="flex items-center gap-2">
                        <Icon className="w-3.5 h-3.5" />
                        <span>{preset.label}</span>
                      </span>
                      <span className="font-mono text-[10px] text-neutral-400">
                        {preset.size}
                      </span>
                    </button>
                  );
                })}
              </div>
            )}

            <button
              type="button"
              disabled={isNewTab || capturingShot}
              onClick={() => void handleCaptureScreenshot()}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 disabled:opacity-40 transition text-left"
            >
              <span>{capturingShot ? "正在截取截图..." : "截取屏幕截图"}</span>
              <Camera className="w-3.5 h-3.5 text-neutral-400" />
            </button>

            <div className="my-1 border-t border-white/10" />

            <button
              type="button"
              onClick={() => {
                closeAllPopovers();
                setImportModalOpen(true);
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 transition text-left"
            >
              <span>导入 Cookie 和密码...</span>
              <Upload className="w-3.5 h-3.5 text-neutral-400" />
            </button>

            <button
              type="button"
              onClick={() => {
                closeAllPopovers();
                setSubPanel("cookies");
                void handleRefreshCookies();
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 transition text-left"
            >
              <span>密码、Cookie 与登录态</span>
              <ChevronRight className="w-3.5 h-3.5 text-neutral-400" />
            </button>

            <button
              type="button"
              onClick={() => {
                closeAllPopovers();
                setSubPanel("downloads");
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 transition text-left"
            >
              <span>下载</span>
              <Download className="w-3.5 h-3.5 text-neutral-400" />
            </button>

            <button
              type="button"
              onClick={() => void handleOpenHistory()}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 transition text-left"
            >
              <span>历史记录</span>
              <History className="w-3.5 h-3.5 text-neutral-400" />
            </button>

            <button
              type="button"
              onClick={() => {
                closeAllPopovers();
                setSubPanel("clear_data");
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 transition text-left"
            >
              <span>清除浏览数据</span>
              <Trash2 className="w-3.5 h-3.5 text-neutral-400" />
            </button>

            <div className="my-1 border-t border-white/10" />

            <button
              type="button"
              disabled={isNewTab}
              onClick={() => {
                closeAllPopovers();
                setDevtoolsOpen(true);
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 disabled:opacity-40 transition text-left"
            >
              <span>开发者工具 (停靠 F12)</span>
              <Code2 className="w-3.5 h-3.5 text-neutral-400" />
            </button>

            <button
              type="button"
              disabled={isNewTab}
              onClick={() => {
                closeAllPopovers();
                setDevtoolsTab("traffic");
                setDevtoolsOpen(true);
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 disabled:opacity-40 transition text-left"
            >
              <span>代理抓包流量 (6521)</span>
              <Activity className="w-3.5 h-3.5 text-emerald-400" />
            </button>

            <button
              type="button"
              disabled={isNewTab}
              onClick={() => {
                closeAllPopovers();
                void hackerBrowserAction("devtools");
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 disabled:opacity-40 transition text-left"
            >
              <span>独立窗口 DevTools</span>
              <ExternalLink className="w-3.5 h-3.5 text-neutral-400" />
            </button>

            <button
              type="button"
              onClick={() => {
                closeAllPopovers();
                if (onOpenBrowserSettings) {
                  onOpenBrowserSettings();
                } else {
                  onStatusToast("请从左侧边栏打开 设置 → 集成 → 浏览器");
                }
              }}
              className="w-full px-3.5 py-2 flex items-center justify-between hover:bg-white/10 text-emerald-300 font-medium transition text-left"
            >
              <span>浏览器设置</span>
              <Settings className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      )}

      {/* Main Viewport Area (above Docked DevTools so ResizeObserver shrinks WebView2 cleanly!) */}
      <div ref={viewportRef} className="flex-1 min-h-0 relative bg-[#141517] border-0 outline-none overflow-hidden">
        {/* Live frozen webpage snapshot underneath floating toolbar popovers -> ZERO blackout flash! */}
        {anyPopoverOpen && frozenFrame && subPanel === "none" && !isNewTab && (
          <img
            src={frozenFrame}
            alt=""
            draggable={false}
            className="absolute inset-0 w-full h-full object-fill pointer-events-none select-none"
          />
        )}

        {/* Full-page Downloads Manager */}
        {subPanel === "downloads" && (
          <div className="absolute inset-0 z-10">
            <BrowserDownloadsView
              onBack={() => setSubPanel("none")}
              onStatusToast={onStatusToast}
            />
          </div>
        )}

        {/* Extensions Manager Page */}
        {subPanel === "extensions_mgr" && (
          <div className="absolute inset-0 overflow-y-auto p-4 space-y-4 bg-[#141517]">
            <div className="flex items-center justify-between gap-2">
              <div className="text-xs font-semibold text-white flex items-center gap-2">
                <Puzzle className="w-4 h-4 text-emerald-400" />
                扩展程序管理 (Chromium Extensions)
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => void handleLoadUnpackedExtension()}
                  className="px-3 py-1.5 rounded-full bg-emerald-500 hover:bg-emerald-400 text-neutral-950 font-medium text-[11px] flex items-center gap-1 transition"
                >
                  <FolderPlus className="w-3.5 h-3.5" />
                  加载已解压扩展
                </button>
                <button
                  type="button"
                  onClick={() => setSubPanel("none")}
                  className="p-1.5 rounded-lg hover:bg-white/10 text-neutral-400"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            <div className="space-y-2">
              {extensions.map((ext) => (
                <div
                  key={ext.id}
                  className="p-3.5 rounded-2xl bg-[#1b1c20] border border-white/[0.08] space-y-2"
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="text-xs font-semibold text-white">{ext.name}</span>
                        <span className="text-[10px] font-mono text-neutral-500">
                          v{ext.version}
                        </span>
                        {ext.builtin && (
                          <span className="px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 text-[10px]">
                            核心内置 · 不可卸载
                          </span>
                        )}
                      </div>
                      <p className="text-[11px] text-neutral-400 mt-1">{ext.description}</p>
                    </div>
                    <div className="flex items-center gap-1 shrink-0">
                      <button
                        type="button"
                        onClick={() =>
                          void hackerBrowserUpdateExtension({
                            id: ext.id,
                            pinned: !ext.pinned,
                          }).then(setBrowserState)
                        }
                        className={`px-2 py-1 rounded-lg text-[10px] transition ${
                          ext.pinned
                            ? "bg-sky-500/15 text-sky-300"
                            : "bg-white/8 text-neutral-400"
                        }`}
                      >
                        {ext.pinned ? "已固定" : "固定"}
                      </button>
                      {ext.removable && (
                        <button
                          type="button"
                          onClick={() =>
                            void hackerBrowserRemoveExtension(ext.id)
                              .then((st) => {
                                setBrowserState(st);
                                onStatusToast(`已移除扩展：${ext.name}`);
                              })
                              .catch((e) => onStatusToast(String(e)))
                          }
                          className="p-1.5 rounded-lg hover:bg-rose-500/20 text-neutral-400 hover:text-rose-300"
                          title="卸载扩展"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      )}
                    </div>
                  </div>
                  <div className="flex items-center justify-between text-[10px] text-neutral-500 pt-1 border-t border-white/[0.06]">
                    <span>快捷键：{ext.shortcut || "未绑定"}</span>
                    {ext.path && <span className="font-mono truncate max-w-[60%]">{ext.path}</span>}
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}

        {/* OmegaProxy Advanced Options */}
        {subPanel === "proxy_options" && (
          <div className="absolute inset-0 overflow-y-auto p-4 space-y-3 bg-[#141517]">
            <div className="flex items-center justify-between">
              <div className="text-xs font-semibold text-white flex items-center gap-2">
                <Wrench className="w-4 h-4 text-sky-400" />
                OmegaProxy 代理情景与上游配置
              </div>
              <button
                type="button"
                onClick={() => setSubPanel("none")}
                className="p-1 rounded-lg hover:bg-white/10 text-neutral-400"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>

            <div className="grid grid-cols-1 gap-1.5">
              {[...OMEGA_PROFILES, { id: "custom", label: "自定义代理", desc: "指定任意 HTTP / SOCKS5 代理地址", dotColor: "bg-pink-400" }].map((m) => (
                <button
                  key={m.id}
                  type="button"
                  onClick={() => setProxyModeDraft(m.id)}
                  className={`p-2.5 rounded-xl border text-left transition ${
                    proxyModeDraft === m.id
                      ? "bg-emerald-500/12 border-emerald-500/40"
                      : "bg-white/[0.03] border-white/[0.07] hover:border-white/20"
                  }`}
                >
                  <div className="text-xs font-medium text-white flex items-center gap-2">
                    <span className={`w-2 h-2 rounded-full ${m.dotColor}`} />
                    {m.label}
                  </div>
                  <div className="text-[11px] text-neutral-400 mt-0.5">{m.desc}</div>
                </button>
              ))}
            </div>

            {proxyModeDraft === "custom" && (
              <div className="space-y-1">
                <label className="text-[11px] text-neutral-400">自定义代理地址</label>
                <input
                  value={customProxyDraft}
                  onChange={(e) => setCustomProxyDraft(e.target.value)}
                  placeholder="http://127.0.0.1:8080 或 socks5://127.0.0.1:1080"
                  className="w-full h-8 px-2.5 rounded-lg bg-[#1c1e22] border border-white/10 text-xs font-mono text-white outline-none focus:border-emerald-500/60"
                />
              </div>
            )}

            {proxyModeDraft === "builtin" && (
              <div className="space-y-1">
                <label className="text-[11px] text-neutral-400">
                  上游代理（留空自动读取 Windows 系统代理 / VPN）
                </label>
                <input
                  value={upstreamProxyDraft}
                  onChange={(e) => setUpstreamProxyDraft(e.target.value)}
                  placeholder="例如 http://127.0.0.1:7890"
                  className="w-full h-8 px-2.5 rounded-lg bg-[#1c1e22] border border-white/10 text-xs font-mono text-white outline-none focus:border-emerald-500/60"
                />
              </div>
            )}

            <div className="flex items-center justify-end gap-2 pt-1">
              <button
                type="button"
                onClick={() => setSubPanel("none")}
                className="px-3 py-1.5 rounded-full bg-white/8 text-xs text-neutral-300"
              >
                取消
              </button>
              <button
                type="button"
                disabled={savingProxy}
                onClick={() => void handleSaveProxyOptions()}
                className="px-3.5 py-1.5 rounded-full bg-emerald-500 hover:bg-emerald-400 text-neutral-950 font-medium text-xs disabled:opacity-50"
              >
                {savingProxy ? "应用中..." : "保存并应用"}
              </button>
            </div>
          </div>
        )}

        {/* Cookies Inspector */}
        {subPanel === "cookies" && (
          <div className="absolute inset-0 overflow-y-auto p-4 space-y-3 bg-[#141517]">
            <div className="flex items-center justify-between gap-2">
              <div className="text-xs font-semibold text-white flex items-center gap-2">
                <Cookie className="w-4 h-4 text-amber-400" />
                Cookie 与登录态管理（含 HttpOnly）
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => setImportModalOpen(true)}
                  className="px-2.5 py-1 rounded-lg bg-white/8 hover:bg-white/14 text-[11px] text-neutral-200 flex items-center gap-1"
                >
                  <Upload className="w-3 h-3" />
                  导入
                </button>
                <button
                  type="button"
                  onClick={() => void handleSyncCookiesToWorkspace()}
                  className="px-2.5 py-1 rounded-lg bg-emerald-500/15 border border-emerald-500/35 text-[11px] text-emerald-300 flex items-center gap-1"
                >
                  <KeyRound className="w-3 h-3" />
                  同步给 Agent
                </button>
                <button
                  type="button"
                  onClick={() => void handleRefreshCookies()}
                  className="p-1.5 rounded-lg hover:bg-white/10 text-neutral-400"
                >
                  <RefreshCw className={`w-3.5 h-3.5 ${loadingCookies ? "animate-spin" : ""}`} />
                </button>
                <button
                  type="button"
                  onClick={() => setSubPanel("none")}
                  className="p-1.5 rounded-lg hover:bg-white/10 text-neutral-400"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            {cookieData && cookieData.cookie_header && (
              <div className="p-2.5 rounded-xl bg-white/[0.03] border border-white/[0.08] space-y-1.5">
                <div className="flex items-center justify-between text-[11px] text-neutral-400">
                  <span>
                    共 {cookieData.count} 条（HttpOnly {cookieData.http_only_count} 条）
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleCopy("hdr", cookieData.cookie_header)}
                    className="flex items-center gap-1 text-emerald-300 hover:underline"
                  >
                    {copiedKey === "hdr" ? <Check className="w-3 h-3" /> : <Copy className="w-3 h-3" />}
                    复制 Cookie 头
                  </button>
                </div>
                <div className="font-mono text-[10px] text-neutral-300 break-all max-h-16 overflow-y-auto select-text">
                  {cookieData.cookie_header}
                </div>
              </div>
            )}

            <div className="space-y-1.5">
              {(cookieData?.cookies ?? []).length === 0 ? (
                <div className="py-8 text-center text-xs text-neutral-500">
                  当前页面暂无 Cookie（请先访问目标网站或点击右上角「导入」）
                </div>
              ) : (
                cookieData!.cookies.map((c, idx) => (
                  <div
                    key={`${c.domain}:${c.name}:${idx}`}
                    className="p-2.5 rounded-xl bg-white/[0.03] border border-white/[0.06] flex items-center justify-between gap-2 text-[11px]"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-1.5">
                        <span className="font-mono font-medium text-emerald-300 truncate">
                          {c.name}
                        </span>
                        {c.http_only && (
                          <span className="px-1.5 py-0.5 rounded bg-amber-500/15 text-amber-300 text-[9px]">
                            HttpOnly
                          </span>
                        )}
                        {c.secure && (
                          <span className="px-1.5 py-0.5 rounded bg-sky-500/15 text-sky-300 text-[9px]">
                            Secure
                          </span>
                        )}
                      </div>
                      <div className="font-mono text-[10px] text-neutral-400 truncate select-text mt-0.5">
                        {c.value}
                      </div>
                    </div>
                    <button
                      type="button"
                      onClick={() => void handleCopy(`c_${idx}`, `${c.name}=${c.value}`)}
                      className="p-1.5 rounded hover:bg-white/10 text-neutral-400 hover:text-white shrink-0"
                    >
                      {copiedKey === `c_${idx}` ? (
                        <Check className="w-3 h-3 text-emerald-400" />
                      ) : (
                        <Copy className="w-3 h-3" />
                      )}
                    </button>
                  </div>
                ))
              )}
            </div>
          </div>
        )}

        {/* History Panel */}
        {subPanel === "history" && (
          <div className="absolute inset-0 overflow-y-auto p-4 space-y-3 bg-[#141517]">
            <div className="flex items-center justify-between gap-2">
              <div className="text-xs font-semibold text-white flex items-center gap-2">
                <History className="w-4 h-4 text-emerald-400" />
                浏览历史记录 ({historyItems.length})
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => {
                    void hackerBrowserClearHistory().then(() => {
                      setHistoryItems([]);
                      onStatusToast("已清空浏览历史记录");
                    });
                  }}
                  className="px-2.5 py-1 rounded-lg bg-rose-500/15 text-rose-300 text-[11px] hover:bg-rose-500/25"
                >
                  全部清除
                </button>
                <button
                  type="button"
                  onClick={() => setSubPanel("none")}
                  className="p-1.5 rounded-lg hover:bg-white/10 text-neutral-400"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            <input
              value={historyFilter}
              onChange={(e) => setHistoryFilter(e.target.value)}
              placeholder="搜索历史标题或网址..."
              className="w-full h-8 px-3 rounded-lg bg-[#1d1f24] border border-white/10 text-xs text-white outline-none focus:border-emerald-500/60"
            />

            <div className="space-y-1">
              {filteredHistory.length === 0 ? (
                <div className="py-8 text-center text-xs text-neutral-500">暂无历史记录</div>
              ) : (
                filteredHistory.map((item) => (
                  <div
                    key={item.id}
                    className="group px-3 py-2 rounded-xl bg-white/[0.02] hover:bg-white/[0.06] border border-white/[0.05] flex items-center justify-between gap-2 transition"
                  >
                    <button
                      type="button"
                      onClick={() => void navigateCurrentTab(item.url)}
                      className="min-w-0 flex-1 text-left"
                    >
                      <div className="text-xs text-white truncate">{item.title || item.url}</div>
                      <div className="text-[10px] font-mono text-neutral-500 truncate mt-0.5">
                        {item.url}
                      </div>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        void hackerBrowserDeleteHistoryItem(item.id).then(setHistoryItems);
                      }}
                      className="p-1 rounded hover:bg-white/10 text-neutral-500 hover:text-rose-300 opacity-60 group-hover:opacity-100"
                    >
                      <Trash2 className="w-3 h-3" />
                    </button>
                  </div>
                ))
              )}
            </div>
          </div>
        )}

        {/* Clear Browsing Data */}
        {subPanel === "clear_data" && (
          <div className="absolute inset-0 overflow-y-auto p-4 space-y-3 bg-[#141517]">
            <div className="flex items-center justify-between">
              <div className="text-xs font-semibold text-white flex items-center gap-2">
                <Trash2 className="w-4 h-4 text-rose-400" />
                清除浏览数据
              </div>
              <button
                type="button"
                onClick={() => setSubPanel("none")}
                className="p-1 rounded-lg hover:bg-white/10 text-neutral-400"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
            <div className="rounded-xl bg-white/[0.03] border border-white/[0.08] divide-y divide-white/[0.06] text-xs">
              <label className="px-3.5 py-2.5 flex items-center justify-between cursor-pointer">
                <span>Cookie 及网站登录态</span>
                <input
                  type="checkbox"
                  checked={clearCookiesOpt}
                  onChange={(e) => setClearCookiesOpt(e.target.checked)}
                  className="accent-emerald-500"
                />
              </label>
              <label className="px-3.5 py-2.5 flex items-center justify-between cursor-pointer">
                <span>缓存的图片和文件</span>
                <input
                  type="checkbox"
                  checked={clearCacheOpt}
                  onChange={(e) => setClearCacheOpt(e.target.checked)}
                  className="accent-emerald-500"
                />
              </label>
              <label className="px-3.5 py-2.5 flex items-center justify-between cursor-pointer">
                <span>浏览历史记录</span>
                <input
                  type="checkbox"
                  checked={clearHistoryOpt}
                  onChange={(e) => setClearHistoryOpt(e.target.checked)}
                  className="accent-emerald-500"
                />
              </label>
              <label className="px-3.5 py-2.5 flex items-center justify-between cursor-pointer">
                <span>下载历史记录</span>
                <input
                  type="checkbox"
                  checked={clearDownloadsOpt}
                  onChange={(e) => setClearDownloadsOpt(e.target.checked)}
                  className="accent-emerald-500"
                />
              </label>
            </div>
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setSubPanel("none")}
                className="px-3.5 py-1.5 rounded-full bg-white/8 text-xs text-neutral-300"
              >
                取消
              </button>
              <button
                type="button"
                disabled={clearingData}
                onClick={() => void handleClearBrowsingData()}
                className="px-4 py-1.5 rounded-full bg-rose-500 hover:bg-rose-400 text-white font-medium text-xs disabled:opacity-50"
              >
                {clearingData ? "清除中..." : "立即清除"}
              </button>
            </div>
          </div>
        )}

        {/* Screenshot Preview */}
        {subPanel === "screenshot" && lastScreenshot && (
          <div className="absolute inset-0 overflow-y-auto p-4 space-y-3 bg-[#141517]">
            <div className="flex items-center justify-between">
              <div className="text-xs font-semibold text-white flex items-center gap-2">
                <Camera className="w-4 h-4 text-emerald-400" />
                屏幕截图已保存
              </div>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => void openLocalPath(lastScreenshot.path)}
                  className="px-2.5 py-1 rounded-lg bg-white/10 hover:bg-white/20 text-[11px] text-white"
                >
                  打开文件
                </button>
                <button
                  type="button"
                  onClick={() => setSubPanel("none")}
                  className="p-1.5 rounded-lg hover:bg-white/10 text-neutral-400"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
            <div className="text-[11px] font-mono text-neutral-400 break-all select-text">
              {lastScreenshot.path} ({Math.round(lastScreenshot.bytes / 1024)} KB)
            </div>
            <div className="rounded-xl overflow-hidden border border-white/10 bg-black">
              <img
                src={lastScreenshot.data_url}
                alt="Browser screenshot"
                className="w-full h-auto block"
              />
            </div>
          </div>
        )}

        {/* Minimalist Hacker-Pro HANDLER Start Page (preserves obsidian background, 0 MB WebView2 RAM) */}
        {subPanel === "none" && isNewTab && (
          <div className="absolute inset-0 overflow-y-auto flex flex-col items-center justify-center px-6 py-8 bg-[#141517]">
            <div className="w-full max-w-[440px] space-y-6">
              {/* Brand Mark + Minimal Telemetry Strip */}
              <div className="flex flex-col items-center space-y-3">
                <HandlerLogo variant="full" size={42} />
                <div className="flex items-center flex-wrap justify-center gap-x-2.5 gap-y-1 text-[10px] font-mono tracking-wider text-neutral-500 uppercase">
                  <span className="text-emerald-400/90">● v0.9.0 CHROMIUM</span>
                  <span>/</span>
                  <span>{isProjectProfile ? "PROJECT ISOLATED" : "SHARED PROFILE"}</span>
                  <span>/</span>
                  <span>{activeOmegaMeta.label}</span>
                </div>
              </div>

              {/* Sleek Command-Bar Omnibox */}
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  void navigateCurrentTab(startQuery);
                }}
                className="flex items-center gap-2 h-11 pl-4 pr-1.5 rounded-full bg-[#1b1d21] border border-white/10 focus-within:border-emerald-500/60 transition shadow-lg"
              >
                <span className="font-mono text-emerald-400 text-xs select-none">$</span>
                <input
                  type="text"
                  value={startQuery}
                  onChange={(e) => setStartQuery(e.target.value)}
                  placeholder="https://target.local 或输入关键词检索..."
                  className="flex-1 min-w-0 bg-transparent text-xs font-mono text-white placeholder:text-neutral-500 outline-none"
                />
                <button
                  type="submit"
                  className="h-8 px-4 rounded-full bg-emerald-500 hover:bg-emerald-400 text-neutral-950 font-semibold text-xs transition shrink-0"
                >
                  GO
                </button>
              </form>

              {/* Scope Targets from current workspace scope.md */}
              {scopeTargets.length > 0 && (
                <div className="space-y-2">
                  <div className="text-[10px] font-mono uppercase tracking-widest text-neutral-500 px-1">
                    SCOPE // 授权靶标
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {scopeTargets.slice(0, 8).map((target) => (
                      <button
                        key={target}
                        type="button"
                        onClick={() => void navigateCurrentTab(target)}
                        className="px-2.5 py-1 rounded-md bg-emerald-500/[0.08] hover:bg-emerald-500/20 border border-emerald-500/25 text-[11px] font-mono text-emerald-300 transition truncate max-w-full"
                      >
                        {target}
                      </button>
                    ))}
                  </div>
                </div>
              )}

              {/* Recent Visits (Clean Minimal Pills) */}
              {historyItems.length > 0 && (
                <div className="space-y-2">
                  <div className="text-[10px] font-mono uppercase tracking-widest text-neutral-500 px-1">
                    RECENT // 最近会话
                  </div>
                  <div className="grid grid-cols-2 gap-1.5">
                    {historyItems.slice(0, 4).map((h) => (
                      <button
                        key={h.id}
                        type="button"
                        onClick={() => void navigateCurrentTab(h.url)}
                        className="px-3 py-2 rounded-xl bg-white/[0.025] hover:bg-white/[0.06] border border-white/[0.06] text-left transition min-w-0"
                      >
                        <div className="text-[11px] font-medium text-neutral-200 truncate">
                          {h.title || labelFromUrl(h.url)}
                        </div>
                        <div className="text-[10px] font-mono text-neutral-500 truncate mt-0.5">
                          {labelFromUrl(h.url)}
                        </div>
                      </button>
                    ))}
                  </div>
                </div>
              )}

              {/* Minimal Hotkey & Quick Actions Footer */}
              <div className="pt-2 border-t border-white/[0.06] flex items-center justify-between text-[10px] font-mono text-neutral-500">
                <div className="flex items-center gap-3">
                  <button
                    type="button"
                    onClick={() => void toggleToolbarPopover("omega")}
                    className="hover:text-neutral-200 transition"
                  >
                    Alt+Shift+P 代理 (:6521)
                  </button>
                  <span>Alt+Shift+T 抓包</span>
                  <span>F12 控制台</span>
                </div>
                <div className="flex items-center gap-2.5">
                  <button
                    type="button"
                    onClick={() => setImportModalOpen(true)}
                    className="hover:text-emerald-300 transition"
                  >
                    导入 Cookie
                  </button>
                  <button
                    type="button"
                    onClick={() => onOpenBrowserSettings?.()}
                    className="hover:text-emerald-300 transition"
                  >
                    设置
                  </button>
                </div>
              </div>
            </div>
          </div>
        )}

        {/* Error card */}
        {subPanel === "none" && !isNewTab && browserError && (
          <div className="absolute inset-0 flex items-center justify-center p-6 bg-[#141517]">
            <div className="max-w-sm w-full p-5 rounded-2xl bg-rose-950/35 border border-rose-500/30 text-center space-y-3">
              <div className="text-xs font-semibold text-rose-300">内置 Chromium 加载失败</div>
              <div className="text-[11px] font-mono text-rose-200/80 break-all leading-relaxed select-text">
                {browserError}
              </div>
              <div className="flex items-center justify-center gap-2 pt-1">
                <button
                  type="button"
                  onClick={() => {
                    setBrowserError(null);
                    void syncViewportBounds(activeTab.url, true);
                  }}
                  className="px-3.5 py-1.5 rounded-full bg-rose-500/25 hover:bg-rose-500/35 border border-rose-400/30 text-xs text-rose-100 transition"
                >
                  重试渲染
                </button>
                <button
                  type="button"
                  onClick={() => void openExternalUrl(activeTab.url)}
                  className="px-3.5 py-1.5 rounded-full bg-white/10 hover:bg-white/15 text-xs text-neutral-200 transition"
                >
                  系统浏览器打开
                </button>
              </div>
            </div>
          </div>
        )}
      </div>

      {/* Chromium-Consistent Bottom-Docked DevTools (Elements+Styles / Console / Sources / Network / 抓包流量 / Perf / Memory / App / Security) */}
      {devtoolsOpen && !isNewTab && (
        <BrowserDevToolsDock
          activeTab={devtoolsTab}
          onChangeTab={setDevtoolsTab}
          height={devtoolsHeight}
          onStartResize={startDevtoolsResize}
          onClose={() => setDevtoolsOpen(false)}
          currentUrl={activeTab.url}
          proxyMode={activeProxyMode}
          devicePreset={devicePreset}
          onToggleDevicePreset={() =>
            void handleSetDevice(devicePreset === "desktop" ? "iphone" : "desktop")
          }
          fullCdpEnabled={Boolean(browserState?.settings?.full_cdp_enabled)}
          onEnableFullCdp={async () => {
            const cur = browserState?.settings;
            if (!cur) return;
            const next = await hackerBrowserUpdateSettings({
              ...cur,
              full_cdp_enabled: true,
            });
            setBrowserState(next);
          }}
          onOpenBrowserSettings={onOpenBrowserSettings}
          workspacePath={workspacePath}
          onStatusToast={onStatusToast}
        />
      )}

      {/* Import from Chrome / Edge Modal (Figure 7) */}
      <BrowserImportModal
        open={importModalOpen}
        currentUrl={isNewTab ? undefined : activeTab.url}
        onClose={() => setImportModalOpen(false)}
        onImported={() => {
          void hackerBrowserListHistory(20).then(setHistoryItems).catch(() => {});
        }}
        onStatusToast={onStatusToast}
      />
    </div>
  );
};
