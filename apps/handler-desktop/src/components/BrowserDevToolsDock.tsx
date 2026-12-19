import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  Ban,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  Cpu,
  ExternalLink,
  FileCode2,
  KeyRound,
  Lock,
  MousePointerClick,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Smartphone,
  Terminal,
  Trash2,
  X,
} from "lucide-react";
import {
  hackerBrowserAction,
  hackerBrowserClearProxyLog,
  hackerBrowserDevtoolsCdp,
  hackerBrowserDevtoolsEval,
  hackerBrowserDevtoolsSnapshot,
  hackerBrowserGetCookies,
  hackerBrowserGetProxyLog,
  hackerBrowserSyncCookiesToWorkspace,
} from "../api/bridge";
import type {
  HackerBrowserCookiesResultDto,
  HackerProxyEntryDto,
} from "../types/handler";

export type ChromiumDevToolsTab =
  | "elements"
  | "console"
  | "sources"
  | "network"
  | "traffic"
  | "performance"
  | "memory"
  | "application"
  | "security";

interface CdpDomNode {
  nodeId: number;
  nodeType: number;
  nodeName: string;
  localName?: string;
  nodeValue?: string;
  childNodeCount?: number;
  children?: CdpDomNode[];
  attributes?: string[];
  publicId?: string;
  systemId?: string;
}

interface MatchedStyleRule {
  selector: string;
  origin: string;
  sourceLabel: string;
  properties: Array<{ name: string; value: string; disabled?: boolean }>;
  inheritedFrom?: string;
}

interface BoxModelInfo {
  width: number;
  height: number;
  margin: [number, number, number, number];
  border: [number, number, number, number];
  padding: [number, number, number, number];
}

interface PageResourceItem {
  url: string;
  type: string;
  mimeType: string;
  frameId: string;
}

interface ConsoleEntry {
  id: string;
  kind: "eval" | "log" | "warn" | "error";
  expr?: string;
  output: string;
  timestamp: string;
}

interface BrowserDevToolsDockProps {
  activeTab: ChromiumDevToolsTab;
  onChangeTab: (tab: ChromiumDevToolsTab) => void;
  height: number;
  onStartResize: (e: React.MouseEvent) => void;
  onClose: () => void;
  currentUrl: string;
  proxyMode: string;
  devicePreset: string;
  onToggleDevicePreset: () => void;
  fullCdpEnabled: boolean;
  onEnableFullCdp?: () => Promise<void>;
  onOpenBrowserSettings?: () => void;
  workspacePath?: string | null;
  onStatusToast: (msg: string) => void;
}

const DEVTOOLS_TABS: Array<{ id: ChromiumDevToolsTab; label: string }> = [
  { id: "elements", label: "元素" },
  { id: "console", label: "控制台" },
  { id: "sources", label: "源代码/来源" },
  { id: "network", label: "网络" },
  { id: "traffic", label: "抓包流量" },
  { id: "performance", label: "性能" },
  { id: "memory", label: "内存" },
  { id: "application", label: "应用" },
  { id: "security", label: "安全" },
];

function parseAttrPairs(attrs?: string[]): Array<[string, string]> {
  if (!attrs || attrs.length < 2) return [];
  const out: Array<[string, string]> = [];
  for (let i = 0; i + 1 < attrs.length; i += 2) {
    out.push([attrs[i], attrs[i + 1]]);
  }
  return out;
}

function isColorValue(val: string): boolean {
  const v = val.trim().toLowerCase();
  return (
    /^#[0-9a-f]{3,8}$/i.test(v) ||
    v.startsWith("rgb(") ||
    v.startsWith("rgba(") ||
    v.startsWith("hsl(") ||
    v.startsWith("hsla(")
  );
}

function formatBytesShort(n: number): string {
  if (!n || n <= 0) return "0 B";
  if (n < 1024) return `${n} B`;
  if (n < 1048576) return `${(n / 1024).toFixed(1)} kB`;
  return `${(n / 1048576).toFixed(2)} MB`;
}

function quadToRect(q?: number[]): { left: number; top: number; right: number; bottom: number } | null {
  if (!Array.isArray(q) || q.length < 8) return null;
  const xs = [q[0], q[2], q[4], q[6]];
  const ys = [q[1], q[3], q[5], q[7]];
  return {
    left: Math.min(...xs),
    right: Math.max(...xs),
    top: Math.min(...ys),
    bottom: Math.max(...ys),
  };
}

function updateDomNodeChildren(
  node: CdpDomNode,
  targetId: number,
  children: CdpDomNode[],
): CdpDomNode {
  if (node.nodeId === targetId) {
    return { ...node, children };
  }
  if (!node.children || node.children.length === 0) return node;
  let changed = false;
  const nextChildren = node.children.map((c) => {
    const updated = updateDomNodeChildren(c, targetId, children);
    if (updated !== c) changed = true;
    return updated;
  });
  return changed ? { ...node, children: nextChildren } : node;
}

export const BrowserDevToolsDock: React.FC<BrowserDevToolsDockProps> = ({
  activeTab,
  onChangeTab,
  height,
  onStartResize,
  onClose,
  currentUrl,
  proxyMode,
  devicePreset,
  onToggleDevicePreset,
  fullCdpEnabled,
  onEnableFullCdp,
  onOpenBrowserSettings,
  workspacePath,
  onStatusToast,
}) => {
  const [loading, setLoading] = useState(false);
  const [enablingCdp, setEnablingCdp] = useState(false);
  const [snap, setSnap] = useState<any>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  // Elements tab state
  const [domRoot, setDomRoot] = useState<CdpDomNode | null>(null);
  const [expandedNodeIds, setExpandedNodeIds] = useState<Record<number, boolean>>({});
  const [selectedNodeId, setSelectedNodeId] = useState<number | null>(null);
  const [elementSubTab, setElementSubTab] = useState<"styles" | "computed" | "layout" | "listeners">("styles");
  const [styleFilter, setStyleFilter] = useState("");
  const [inlineStyleProps, setInlineStyleProps] = useState<Array<{ name: string; value: string }>>([]);
  const [newInlineProp, setNewInlineProp] = useState("");
  const [editingHtmlNodeId, setEditingHtmlNodeId] = useState<number | null>(null);
  const [editingHtmlText, setEditingHtmlText] = useState("");
  const [nodeListeners, setNodeListeners] = useState<Array<{ type: string; useCapture: boolean; passive: boolean; once: boolean }>>([]);
  const [matchedRules, setMatchedRules] = useState<MatchedStyleRule[]>([]);
  const [computedStyles, setComputedStyles] = useState<Array<{ name: string; value: string }>>([]);
  const [boxModel, setBoxModel] = useState<BoxModelInfo | null>(null);
  const [inspectHoverActive, setInspectHoverActive] = useState(true);

  // Console tab state
  const [consoleInput, setConsoleInput] = useState("");
  const [consoleFilter, setConsoleFilter] = useState("");
  const [consoleLevelFilter, setConsoleLevelFilter] = useState<"all" | "error" | "eval">("all");
  const [consoleHistory, setConsoleHistory] = useState<string[]>([]);
  const [consoleHistIdx, setConsoleHistIdx] = useState(-1);
  const [consoleLogs, setConsoleLogs] = useState<ConsoleEntry[]>([]);
  const consoleEndRef = useRef<HTMLDivElement | null>(null);

  // Application Cookie Creator state
  const [newCookieName, setNewCookieName] = useState("");
  const [newCookieValue, setNewCookieValue] = useState("");

  // Sources tab state
  const [resources, setResources] = useState<PageResourceItem[]>([]);
  const [selectedResource, setSelectedResource] = useState<PageResourceItem | null>(null);
  const [resourceContent, setResourceContent] = useState<string>("");
  const [loadingSource, setLoadingSource] = useState(false);

  // Network tab state
  const [netFilter, setNetFilter] = useState("");
  const [netTypeFilter, setNetTypeFilter] = useState<string>("all");
  const [selectedNetIdx, setSelectedNetIdx] = useState<number | null>(null);

  // Traffic Capture tab state (127.0.0.1:6521)
  const [proxyEntries, setProxyEntries] = useState<HackerProxyEntryDto[]>([]);
  const [trafficFilter, setTrafficFilter] = useState("");
  const [trafficOnlyAuth, setTrafficOnlyAuth] = useState(false);
  const [trafficAutoRefresh, setTrafficAutoRefresh] = useState(true);
  const [selectedTrafficId, setSelectedTrafficId] = useState<string | null>(null);

  // Performance & Application state
  const [perfMetrics, setPerfMetrics] = useState<Array<{ name: string; value: number }>>([]);
  const [cookieData, setCookieData] = useState<HackerBrowserCookiesResultDto | null>(null);
  const [appSubTab, setAppSubTab] = useState<"cookies" | "local" | "session">("cookies");

  const copyText = async (key: string, text: string, toast?: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      if (toast) onStatusToast(toast);
      window.setTimeout(() => setCopiedKey(null), 1400);
    } catch {
      onStatusToast("复制失败");
    }
  };

  // Load real DOM tree via CDP DOM.getDocument
  const loadDomTree = useCallback(async () => {
    try {
      await hackerBrowserDevtoolsCdp("DOM.enable");
      await hackerBrowserDevtoolsCdp("CSS.enable");
      const docRes = await hackerBrowserDevtoolsCdp("DOM.getDocument", {
        depth: 4,
        pierce: false,
      });
      const root: CdpDomNode | undefined = docRes?.root;
      if (root) {
        setDomRoot(root);
        const initExpanded: Record<number, boolean> = { [root.nodeId]: true };
        let bodyId: number | null = null;
        for (const child of root.children ?? []) {
          if (child.nodeName.toLowerCase() === "html") {
            initExpanded[child.nodeId] = true;
            for (const sub of child.children ?? []) {
              if (sub.nodeName.toLowerCase() === "body") {
                initExpanded[sub.nodeId] = true;
                bodyId = sub.nodeId;
              }
            }
          }
        }
        setExpandedNodeIds((prev) => ({ ...initExpanded, ...prev }));
        if (bodyId != null) {
          setSelectedNodeId((prev) => prev ?? bodyId);
        }
      }
    } catch {
      // Fallback handled cleanly in UI
    }
  }, []);

  // Load CSS Styles, Computed Styles & Box Model for selected DOM node
  const loadNodeInspector = useCallback(async (nodeId: number) => {
    try {
      const [matchedRes, computedRes, boxRes] = await Promise.all([
        hackerBrowserDevtoolsCdp("CSS.getMatchedStylesForNode", { nodeId }).catch(() => null),
        hackerBrowserDevtoolsCdp("CSS.getComputedStyleForNode", { nodeId }).catch(() => null),
        hackerBrowserDevtoolsCdp("DOM.getBoxModel", { nodeId }).catch(() => null),
      ]);

      // Inline element.style
      const inlineProps: Array<{ name: string; value: string }> = [];
      for (const p of matchedRes?.inlineStyle?.cssProperties ?? []) {
        if (p?.name && p?.value) {
          inlineProps.push({ name: p.name, value: p.value });
        }
      }
      setInlineStyleProps(inlineProps);

      // Matched & Inherited CSS rules
      const rules: MatchedStyleRule[] = [];
      for (const m of matchedRes?.matchedCSSRules ?? []) {
        const r = m?.rule;
        if (!r) continue;
        const selector = r.selectorList?.text || "*";
        const origin = r.origin || "regular";
        const props = (r.style?.cssProperties ?? [])
          .filter((p: any) => p?.name && p?.value && !p.disabled)
          .map((p: any) => ({ name: p.name, value: p.value }));
        if (props.length === 0) continue;
        const sourceLabel =
          origin === "user-agent"
            ? "用户代理样式表"
            : r.styleSheetId
              ? `style:${String(r.styleSheetId).slice(-6)}`
              : "内联样式";
        rules.push({ selector, origin, sourceLabel, properties: props });
      }
      for (const inh of (matchedRes?.inherited ?? []).slice(0, 3)) {
        for (const m of (inh?.matchedCSSRules ?? []).slice(0, 2)) {
          const r = m?.rule;
          if (!r) continue;
          const props = (r.style?.cssProperties ?? [])
            .filter((p: any) => p?.name && p?.value && !p.disabled)
            .slice(0, 8)
            .map((p: any) => ({ name: p.name, value: p.value }));
          if (props.length === 0) continue;
          rules.push({
            selector: r.selectorList?.text || "inherited",
            origin: r.origin || "regular",
            sourceLabel: r.origin === "user-agent" ? "用户代理样式表" : "继承样式",
            properties: props,
            inheritedFrom: r.selectorList?.text || "父元素",
          });
        }
      }
      setMatchedRules(rules);

      // Computed styles
      const comp: Array<{ name: string; value: string }> = (computedRes?.computedStyle ?? [])
        .filter((c: any) => c?.name && c?.value && c.value !== "none" && c.value !== "auto" && c.value !== "normal" && c.value !== "0px")
        .map((c: any) => ({ name: c.name, value: c.value }));
      setComputedStyles(comp);

      // Box model
      const model = boxRes?.model;
      if (model) {
        const c = quadToRect(model.content);
        const p = quadToRect(model.padding);
        const b = quadToRect(model.border);
        const m = quadToRect(model.margin);
        if (c && p && b && m) {
          setBoxModel({
            width: Math.round(model.width ?? c.right - c.left),
            height: Math.round(model.height ?? c.bottom - c.top),
            padding: [
              Math.round(c.top - p.top),
              Math.round(p.right - c.right),
              Math.round(p.bottom - c.bottom),
              Math.round(c.left - p.left),
            ],
            border: [
              Math.round(p.top - b.top),
              Math.round(b.right - p.right),
              Math.round(b.bottom - p.bottom),
              Math.round(p.left - b.left),
            ],
            margin: [
              Math.round(b.top - m.top),
              Math.round(m.right - b.right),
              Math.round(m.bottom - b.bottom),
              Math.round(b.left - m.left),
            ],
          });
        }
      } else {
        setBoxModel(null);
      }

      // Event listeners via DOM.resolveNode -> DOMDebugger.getEventListeners
      try {
        const resolved = await hackerBrowserDevtoolsCdp("DOM.resolveNode", { nodeId });
        const objectId = resolved?.object?.objectId;
        if (objectId) {
          const evRes = await hackerBrowserDevtoolsCdp("DOMDebugger.getEventListeners", {
            objectId,
            depth: 1,
          });
          const list = Array.isArray(evRes?.listeners)
            ? evRes.listeners.map((l: any) => ({
                type: String(l.type || "event"),
                useCapture: Boolean(l.useCapture),
                passive: Boolean(l.passive),
                once: Boolean(l.once),
              }))
            : [];
          setNodeListeners(list);
        } else {
          setNodeListeners([]);
        }
      } catch {
        setNodeListeners([]);
      }
    } catch {
      // ignore transient CDP errors on navigation
    }
  }, []);

  const loadSources = useCallback(async () => {
    try {
      const tree = await hackerBrowserDevtoolsCdp("Page.getResourceTree");
      const out: PageResourceItem[] = [];
      const walk = (ft: any) => {
        if (!ft) return;
        const fid = ft.frame?.id || "";
        if (ft.frame?.url) {
          out.push({
            url: ft.frame.url,
            type: "Document",
            mimeType: ft.frame.mimeType || "text/html",
            frameId: fid,
          });
        }
        for (const r of ft.resources ?? []) {
          if (r?.url) {
            out.push({
              url: r.url,
              type: r.type || "Other",
              mimeType: r.mimeType || "",
              frameId: fid,
            });
          }
        }
        for (const cf of ft.childFrames ?? []) {
          walk(cf);
        }
      };
      walk(tree?.frameTree);
      setResources(out.slice(0, 120));
      if (out.length > 0 && !selectedResource) {
        setSelectedResource(out[0]);
      }
    } catch {
      // ignore
    }
  }, [selectedResource]);

  const loadTraffic = useCallback(async () => {
    try {
      const list = await hackerBrowserGetProxyLog(200);
      setProxyEntries(list);
    } catch {
      // ignore
    }
  }, []);

  const refreshActiveTab = useCallback(async () => {
    setLoading(true);
    try {
      const s = await hackerBrowserDevtoolsSnapshot().catch(() => null);
      if (s) setSnap(s);

      if (activeTab === "traffic") {
        await loadTraffic();
      } else if (activeTab === "application" || activeTab === "security") {
        const ck = await hackerBrowserGetCookies(currentUrl || undefined).catch(() => null);
        if (ck) setCookieData(ck);
      } else if (!fullCdpEnabled) {
        return;
      } else if (activeTab === "elements") {
        await loadDomTree();
      } else if (activeTab === "sources") {
        await loadSources();
      } else if (activeTab === "performance" || activeTab === "memory") {
        await hackerBrowserDevtoolsCdp("Performance.enable").catch(() => {});
        const pm = await hackerBrowserDevtoolsCdp("Performance.getMetrics").catch(() => null);
        if (Array.isArray(pm?.metrics)) {
          setPerfMetrics(pm.metrics);
        }
      }
    } finally {
      setLoading(false);
    }
  }, [activeTab, currentUrl, fullCdpEnabled, loadDomTree, loadSources, loadTraffic]);

  useEffect(() => {
    void refreshActiveTab();
  }, [activeTab, currentUrl, fullCdpEnabled, refreshActiveTab]);

  useEffect(() => {
    if (fullCdpEnabled && selectedNodeId != null && activeTab === "elements") {
      void loadNodeInspector(selectedNodeId);
    }
  }, [selectedNodeId, activeTab, fullCdpEnabled, loadNodeInspector]);

  // Auto-refresh live proxy traffic when Traffic tab is open
  useEffect(() => {
    if (activeTab !== "traffic" || !trafficAutoRefresh) return;
    void loadTraffic();
    const id = window.setInterval(() => {
      void loadTraffic();
    }, 2000);
    return () => window.clearInterval(id);
  }, [activeTab, trafficAutoRefresh, loadTraffic]);

  // Fetch resource content when Sources item changes
  useEffect(() => {
    if (!fullCdpEnabled || activeTab !== "sources" || !selectedResource) return;
    setLoadingSource(true);
    void hackerBrowserDevtoolsCdp("Page.getResourceContent", {
      frameId: selectedResource.frameId,
      url: selectedResource.url,
    })
      .then((res) => {
        if (res?.base64Encoded) {
          setResourceContent(`[Base64 编码资源: ${selectedResource.mimeType}]`);
        } else {
          setResourceContent(String(res?.content ?? "").slice(0, 60000));
        }
      })
      .catch((e) => setResourceContent(`// 无法加载资源源码: ${String(e)}`))
      .finally(() => setLoadingSource(false));
  }, [activeTab, selectedResource, fullCdpEnabled]);

  // Hide overlay highlight on unmount
  useEffect(() => {
    return () => {
      if (fullCdpEnabled) {
        void hackerBrowserDevtoolsCdp("Overlay.hideHighlight").catch(() => {});
      }
    };
  }, [fullCdpEnabled]);

  const handleApplyInlineStyle = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!fullCdpEnabled || selectedNodeId == null) return;
    const raw = newInlineProp.trim();
    const colonIdx = raw.indexOf(":");
    if (colonIdx <= 0) {
      onStatusToast("格式示例: color: #22c55e");
      return;
    }
    const prop = raw.slice(0, colonIdx).trim();
    const val = raw.slice(colonIdx + 1).replace(/;$/, "").trim();
    try {
      const resolved = await hackerBrowserDevtoolsCdp("DOM.resolveNode", { nodeId: selectedNodeId });
      const objectId = resolved?.object?.objectId;
      if (!objectId) throw new Error("无法解析所选 DOM 节点");
      await hackerBrowserDevtoolsCdp("Runtime.callFunctionOn", {
        objectId,
        functionDeclaration: `function(k, v) { this.style.setProperty(k, v); }`,
        arguments: [{ value: prop }, { value: val }],
      });
      setNewInlineProp("");
      await loadNodeInspector(selectedNodeId);
      onStatusToast(`已应用内联样式 ${prop}: ${val}`);
    } catch (err) {
      onStatusToast(`应用样式失败: ${String(err)}`);
    }
  };

  const handleCopyNodeHtml = async () => {
    if (!fullCdpEnabled || selectedNodeId == null) return;
    try {
      const res = await hackerBrowserDevtoolsCdp("DOM.getOuterHTML", { nodeId: selectedNodeId });
      await copyText("outer_html", String(res?.outerHTML ?? ""), "已复制节点 outerHTML");
    } catch (err) {
      onStatusToast(`复制失败: ${String(err)}`);
    }
  };

  const handleBeginEditHtml = async () => {
    if (!fullCdpEnabled || selectedNodeId == null) return;
    try {
      const res = await hackerBrowserDevtoolsCdp("DOM.getOuterHTML", { nodeId: selectedNodeId });
      setEditingHtmlNodeId(selectedNodeId);
      setEditingHtmlText(String(res?.outerHTML ?? ""));
    } catch (err) {
      onStatusToast(`读取 HTML 失败: ${String(err)}`);
    }
  };

  const handleCommitEditHtml = async () => {
    if (!fullCdpEnabled || editingHtmlNodeId == null) return;
    try {
      await hackerBrowserDevtoolsCdp("DOM.setOuterHTML", {
        nodeId: editingHtmlNodeId,
        outerHTML: editingHtmlText,
      });
      setEditingHtmlNodeId(null);
      await loadDomTree();
      onStatusToast("已实时更新页面 DOM");
    } catch (err) {
      onStatusToast(`修改 DOM 失败: ${String(err)}`);
    }
  };

  const handleDeleteSelectedNode = async () => {
    if (!fullCdpEnabled || selectedNodeId == null) return;
    try {
      await hackerBrowserDevtoolsCdp("DOM.removeNode", { nodeId: selectedNodeId });
      setSelectedNodeId(null);
      await loadDomTree();
      onStatusToast("已从页面移除所选节点");
    } catch (err) {
      onStatusToast(`删除节点失败: ${String(err)}`);
    }
  };

  const handleDeleteCookie = async (name: string, domain: string) => {
    if (!fullCdpEnabled) {
      onStatusToast("删除 Cookie 需开启完整 CDP 权限");
      return;
    }
    try {
      await hackerBrowserDevtoolsCdp("Network.deleteCookies", { name, domain });
      const ck = await hackerBrowserGetCookies(currentUrl || undefined).catch(() => null);
      if (ck) setCookieData(ck);
      onStatusToast(`已删除 Cookie: ${name}`);
    } catch (err) {
      onStatusToast(`删除 Cookie 失败: ${String(err)}`);
    }
  };

  const handleAddCookie = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!fullCdpEnabled) {
      onStatusToast("新增 Cookie 需开启完整 CDP 权限");
      return;
    }
    if (!newCookieName.trim() || !currentUrl) return;
    try {
      await hackerBrowserDevtoolsCdp("Network.setCookie", {
        name: newCookieName.trim(),
        value: newCookieValue,
        url: currentUrl,
      });
      setNewCookieName("");
      setNewCookieValue("");
      const ck = await hackerBrowserGetCookies(currentUrl || undefined).catch(() => null);
      if (ck) setCookieData(ck);
      onStatusToast(`已写入 Cookie: ${newCookieName.trim()}`);
    } catch (err) {
      onStatusToast(`写入 Cookie 失败: ${String(err)}`);
    }
  };

  const handleToggleDomNode = async (node: CdpDomNode) => {
    const isExp = Boolean(expandedNodeIds[node.nodeId]);
    if (isExp) {
      setExpandedNodeIds((prev) => ({ ...prev, [node.nodeId]: false }));
      return;
    }
    setExpandedNodeIds((prev) => ({ ...prev, [node.nodeId]: true }));
    if ((!node.children || node.children.length === 0) && (node.childNodeCount ?? 0) > 0) {
      try {
        await hackerBrowserDevtoolsCdp("DOM.requestChildNodes", {
          nodeId: node.nodeId,
          depth: 2,
        });
        const desc = await hackerBrowserDevtoolsCdp("DOM.describeNode", {
          nodeId: node.nodeId,
          depth: 2,
        });
        const kids: CdpDomNode[] = desc?.node?.children ?? [];
        if (kids.length > 0) {
          setDomRoot((prev) => (prev ? updateDomNodeChildren(prev, node.nodeId, kids) : prev));
        }
      } catch {
        // ignore
      }
    }
  };

  const handleHoverDomNode = (nodeId: number | null) => {
    if (!fullCdpEnabled || !inspectHoverActive) return;
    if (nodeId == null) {
      void hackerBrowserDevtoolsCdp("Overlay.hideHighlight").catch(() => {});
      return;
    }
    void hackerBrowserDevtoolsCdp("Overlay.highlightNode", {
      nodeId,
      highlightConfig: {
        showInfo: true,
        contentColor: { r: 111, g: 168, b: 220, a: 0.45 },
        paddingColor: { r: 147, g: 196, b: 125, a: 0.35 },
        marginColor: { r: 246, g: 178, b: 107, a: 0.35 },
      },
    }).catch(() => {});
  };

  const handleRunConsole = async () => {
    const expr = consoleInput.trim();
    if (!expr || !fullCdpEnabled) return;
    setConsoleInput("");
    setConsoleHistory((prev) => [expr, ...prev.slice(0, 49)]);
    setConsoleHistIdx(-1);
    const ts = new Date().toLocaleTimeString();
    try {
      let res: any;
      if (expr.includes("$0") && selectedNodeId != null) {
        const resolved = await hackerBrowserDevtoolsCdp("DOM.resolveNode", {
          nodeId: selectedNodeId,
        });
        const objectId = resolved?.object?.objectId;
        if (objectId) {
          res = await hackerBrowserDevtoolsCdp("Runtime.callFunctionOn", {
            objectId,
            functionDeclaration: `function() { const $0 = this; return (${expr}); }`,
            returnByValue: true,
            awaitPromise: true,
          });
        } else {
          res = await hackerBrowserDevtoolsEval(expr);
        }
      } else {
        res = await hackerBrowserDevtoolsEval(expr);
      }
      const exc = res?.exceptionDetails?.text || res?.exceptionDetails?.exception?.description;
      const val = res?.result?.value;
      const desc = res?.result?.description;
      const formatted = exc
        ? String(exc)
        : val !== undefined
          ? typeof val === "string"
            ? JSON.stringify(val)
            : JSON.stringify(val, null, 2)
          : desc ?? String(res?.result?.type ?? "undefined");
      setConsoleLogs((prev) => [
        ...prev.slice(-120),
        {
          id: `${Date.now()}_${Math.random()}`,
          kind: exc ? "error" : "eval",
          expr,
          output: formatted,
          timestamp: ts,
        },
      ]);
      window.setTimeout(() => consoleEndRef.current?.scrollIntoView({ behavior: "smooth" }), 20);
    } catch (e) {
      setConsoleLogs((prev) => [
        ...prev.slice(-120),
        {
          id: `${Date.now()}_${Math.random()}`,
          kind: "error",
          expr,
          output: String(e),
          timestamp: ts,
        },
      ]);
    }
  };

  const renderDomNode = (node: CdpDomNode, depth = 0): React.ReactNode => {
    // Document node -> render children directly
    if (node.nodeType === 9) {
      return (node.children ?? []).map((c) => renderDomNode(c, depth));
    }
    // DOCTYPE
    if (node.nodeType === 10) {
      return (
        <div
          key={node.nodeId}
          style={{ paddingLeft: depth * 12 + 4 }}
          className="text-neutral-500 py-0.5 leading-5 whitespace-nowrap"
        >
          &lt;!DOCTYPE {node.nodeName || "html"}&gt;
        </div>
      );
    }
    // Comment
    if (node.nodeType === 8) {
      const text = (node.nodeValue || "").trim();
      if (!text) return null;
      return (
        <div
          key={node.nodeId}
          style={{ paddingLeft: depth * 12 + 4 }}
          className="text-emerald-400/70 py-0.5 leading-5 truncate"
        >
          &lt;!-- {text.slice(0, 90)} --&gt;
        </div>
      );
    }
    // Text node
    if (node.nodeType === 3) {
      const text = (node.nodeValue || "").trim();
      if (!text) return null;
      return (
        <div
          key={node.nodeId}
          style={{ paddingLeft: depth * 12 + 16 }}
          className="text-neutral-200 py-0.5 leading-5 truncate"
        >
          {text.slice(0, 140)}
        </div>
      );
    }

    // Element node (nodeType === 1)
    const tag = (node.localName || node.nodeName || "div").toLowerCase();
    const attrs = parseAttrPairs(node.attributes);
    const hasKids = (node.childNodeCount ?? 0) > 0 || (node.children?.length ?? 0) > 0;
    const isExp = Boolean(expandedNodeIds[node.nodeId]);
    const isSel = selectedNodeId === node.nodeId;
    const inlineText =
      hasKids &&
      node.children?.length === 1 &&
      node.children[0].nodeType === 3 &&
      (node.children[0].nodeValue || "").trim().length <= 64
        ? (node.children[0].nodeValue || "").trim()
        : null;

    return (
      <div key={node.nodeId}>
        <div
          style={{ paddingLeft: depth * 12 + 2 }}
          onClick={() => setSelectedNodeId(node.nodeId)}
          onMouseEnter={() => handleHoverDomNode(node.nodeId)}
          onMouseLeave={() => handleHoverDomNode(null)}
          className={`flex items-center gap-0.5 py-0.5 pr-2 leading-5 cursor-pointer whitespace-nowrap rounded-sm ${
            isSel ? "bg-[#2c3e5a] text-white" : "hover:bg-white/[0.06]"
          }`}
        >
          {hasKids && !inlineText ? (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                void handleToggleDomNode(node);
              }}
              className="w-3.5 h-3.5 inline-flex items-center justify-center text-neutral-400 hover:text-white shrink-0"
            >
              {isExp ? (
                <ChevronDown className="w-2.5 h-2.5" />
              ) : (
                <ChevronRight className="w-2.5 h-2.5" />
              )}
            </button>
          ) : (
            <span className="w-3.5 shrink-0" />
          )}
          <span className="text-[#7cacf8]">&lt;{tag}</span>
          {attrs.slice(0, 6).map(([k, v], i) => (
            <span key={i} className="ml-1">
              <span className="text-[#a8c7fa]">{k}</span>
              <span className="text-neutral-400">=</span>
              <span className="text-[#f28b82]">"{v.length > 48 ? `${v.slice(0, 48)}…` : v}"</span>
            </span>
          ))}
          <span className="text-[#7cacf8]">&gt;</span>
          {inlineText != null ? (
            <>
              <span className="text-neutral-200 mx-0.5">{inlineText}</span>
              <span className="text-[#7cacf8]">&lt;/{tag}&gt;</span>
            </>
          ) : hasKids && !isExp ? (
            <>
              <span className="text-neutral-500 px-0.5">…</span>
              <span className="text-[#7cacf8]">&lt;/{tag}&gt;</span>
            </>
          ) : !hasKids ? (
            <span className="text-[#7cacf8]">&lt;/{tag}&gt;</span>
          ) : null}
          {isSel && <span className="ml-1.5 text-neutral-400 text-[10px]">== $0</span>}
        </div>
        {hasKids && !inlineText && isExp && (
          <>
            {(node.children ?? []).map((c) => renderDomNode(c, depth + 1))}
            <div
              style={{ paddingLeft: depth * 12 + 16 }}
              className="text-[#7cacf8] py-0.5 leading-5 whitespace-nowrap"
            >
              &lt;/{tag}&gt;
            </div>
          </>
        )}
      </div>
    );
  };

  const filteredNetwork = useMemo(() => {
    const list: any[] = Array.isArray(snap?.resources) ? snap.resources : [];
    const q = netFilter.trim().toLowerCase();
    return list.filter((r) => {
      if (netTypeFilter !== "all") {
        const t = String(r.type || "").toLowerCase();
        if (netTypeFilter === "fetch" && !["fetch", "xmlhttprequest"].includes(t)) return false;
        if (netTypeFilter === "js" && t !== "script") return false;
        if (netTypeFilter === "css" && !["link", "css"].includes(t)) return false;
        if (netTypeFilter === "img" && t !== "img") return false;
      }
      if (q && !String(r.name || "").toLowerCase().includes(q)) return false;
      return true;
    });
  }, [snap, netFilter, netTypeFilter]);

  const filteredTraffic = useMemo(() => {
    const q = trafficFilter.trim().toLowerCase();
    return proxyEntries.filter((item) => {
      if (trafficOnlyAuth && !item.has_cookie && !item.has_auth) return false;
      if (!q) return true;
      return (
        item.target.toLowerCase().includes(q) ||
        item.host.toLowerCase().includes(q) ||
        item.method.toLowerCase().includes(q) ||
        item.forwarded_via.toLowerCase().includes(q)
      );
    });
  }, [proxyEntries, trafficFilter, trafficOnlyAuth]);

  const selectedTraffic = useMemo(
    () => filteredTraffic.find((t) => t.id === selectedTrafficId) ?? filteredTraffic[0] ?? null,
    [filteredTraffic, selectedTrafficId],
  );

  const errorCount = useMemo(
    () => consoleLogs.filter((l) => l.kind === "error").length,
    [consoleLogs],
  );

  const isHttps = currentUrl.startsWith("https://");
  const mixedResources = useMemo(
    () =>
      isHttps
        ? (snap?.resources ?? []).filter((r: any) => String(r.name || "").startsWith("http://"))
        : [],
    [isHttps, snap],
  );

  const isCdpGatedTab =
    activeTab === "elements" ||
    activeTab === "console" ||
    activeTab === "sources" ||
    activeTab === "performance" ||
    activeTab === "memory";

  const renderCdpPermissionGate = (featureTitle: string) => (
    <div className="flex-1 min-w-0 flex items-center justify-center p-6 bg-[#202124]">
      <div className="max-w-md w-full p-5 rounded-2xl bg-[#26282c] border border-white/10 space-y-3 text-center">
        <div className="w-10 h-10 mx-auto rounded-xl bg-amber-500/15 border border-amber-500/30 flex items-center justify-center">
          <Lock className="w-5 h-5 text-amber-300" />
        </div>
        <div className="text-xs font-semibold text-white">
          「{featureTitle}」需要开启完整 CDP 访问权限
        </div>
        <p className="text-[11px] text-neutral-400 leading-relaxed font-sans">
          依据安全最小权限策略，实时 DOM/CSS 编辑、JavaScript 控制台执行、页面源码提取及性能/内存剖析默认受限。请在「设置 → 集成 → 浏览器 → 开发者模式」中开启完整 CDP 访问权限后使用。
        </p>
        <div className="flex items-center justify-center gap-2 pt-1 font-sans">
          {onEnableFullCdp && (
            <button
              type="button"
              disabled={enablingCdp}
              onClick={async () => {
                setEnablingCdp(true);
                try {
                  await onEnableFullCdp();
                  onStatusToast("已开启完整 CDP 访问权限");
                } finally {
                  setEnablingCdp(false);
                }
              }}
              className="px-3.5 py-1.5 rounded-full bg-emerald-500 hover:bg-emerald-400 text-black font-semibold text-xs disabled:opacity-50 transition"
            >
              {enablingCdp ? "开启中..." : "立即开启完整 CDP 权限"}
            </button>
          )}
          {onOpenBrowserSettings && (
            <button
              type="button"
              onClick={onOpenBrowserSettings}
              className="px-3.5 py-1.5 rounded-full bg-white/8 hover:bg-white/15 border border-white/10 text-neutral-200 text-xs transition"
            >
              前往浏览器设置
            </button>
          )}
        </div>
      </div>
    </div>
  );

  return (
    <div
      style={{ height }}
      className="shrink-0 bg-[#202124] border-t border-white/12 flex flex-col overflow-hidden text-[#e8eaed]"
    >
      {/* Draggable splitter */}
      <div
        onMouseDown={onStartResize}
        className="h-1 cursor-row-resize hover:bg-[#8ab4f8]/60 transition shrink-0"
        title="拖动调整开发者工具高度"
      />

      {/* Chromium DevTools Header Strip (Figure 2 layout) */}
      <div className="h-8 px-1.5 bg-[#292a2d] border-b border-white/[0.08] flex items-center justify-between gap-1 shrink-0 text-[11px]">
        <div className="flex items-center gap-0.5 min-w-0 flex-1 overflow-x-auto no-scrollbar">
          {/* Inspect & Device Toolbar icons (Chromium left icons) */}
          <button
            type="button"
            onClick={() => setInspectHoverActive((v) => !v)}
            className={`w-6 h-6 rounded flex items-center justify-center shrink-0 transition ${
              inspectHoverActive
                ? "text-[#8ab4f8] bg-[#8ab4f8]/15"
                : "text-neutral-400 hover:text-white hover:bg-white/10"
            }`}
            title={inspectHoverActive ? "悬停高亮页面元素：已开启" : "悬停高亮页面元素：已关闭"}
          >
            <MousePointerClick className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={onToggleDevicePreset}
            className={`w-6 h-6 rounded flex items-center justify-center shrink-0 transition ${
              devicePreset !== "desktop"
                ? "text-[#8ab4f8] bg-[#8ab4f8]/15"
                : "text-neutral-400 hover:text-white hover:bg-white/10"
            }`}
            title="切换设备仿真工具栏"
          >
            <Smartphone className="w-3.5 h-3.5" />
          </button>
          <span className="w-px h-4 bg-white/10 mx-1 shrink-0" />

          {DEVTOOLS_TABS.map((t) => {
            const active = activeTab === t.id;
            const locked =
              !fullCdpEnabled &&
              (t.id === "elements" ||
                t.id === "console" ||
                t.id === "sources" ||
                t.id === "performance" ||
                t.id === "memory");
            return (
              <button
                key={t.id}
                type="button"
                onClick={() => onChangeTab(t.id)}
                className={`px-2.5 h-8 flex items-center gap-1 whitespace-nowrap shrink-0 border-b-2 transition ${
                  active
                    ? "text-[#8ab4f8] border-[#8ab4f8] bg-white/[0.04] font-medium"
                    : "text-neutral-400 border-transparent hover:text-neutral-200 hover:bg-white/[0.03]"
                }`}
              >
                {locked && <Lock className="w-2.5 h-2.5 text-amber-400/80 shrink-0" />}
                <span>{t.label}</span>
                {t.id === "traffic" && proxyEntries.length > 0 && (
                  <span className="px-1 rounded bg-emerald-500/20 text-emerald-300 font-mono text-[9.5px]">
                    {proxyEntries.length}
                  </span>
                )}
              </button>
            );
          })}
        </div>

        {/* Right controls */}
        <div className="flex items-center gap-1 shrink-0 pl-1">
          {errorCount > 0 && (
            <button
              type="button"
              onClick={() => onChangeTab("console")}
              className="px-1.5 h-5 rounded bg-rose-500/20 text-rose-300 font-mono text-[10px] flex items-center gap-1"
              title="查看控制台错误"
            >
              × {errorCount}
            </button>
          )}
          <button
            type="button"
            onClick={() => void refreshActiveTab()}
            className="w-6 h-6 rounded hover:bg-white/10 text-neutral-400 hover:text-white flex items-center justify-center"
            title="刷新当前面板"
          >
            <RefreshCw className={`w-3 h-3 ${loading ? "animate-spin" : ""}`} />
          </button>
          <button
            type="button"
            onClick={() => void hackerBrowserAction("devtools")}
            className="px-2 h-6 rounded hover:bg-white/10 text-neutral-300 hover:text-white flex items-center gap-1 text-[10px]"
            title="独立窗口弹出原生 Chromium DevTools"
          >
            <ExternalLink className="w-3 h-3" />
            <span className="hidden sm:inline">独立窗口</span>
          </button>
          <button
            type="button"
            onClick={onClose}
            className="w-6 h-6 rounded hover:bg-white/10 text-neutral-400 hover:text-white flex items-center justify-center"
            title="关闭开发者工具 (F12)"
          >
            <X className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* Body */}
      <div className="flex-1 min-h-0 overflow-hidden font-mono text-[11px] select-text flex">
        {!fullCdpEnabled && isCdpGatedTab ? (
          renderCdpPermissionGate(
            DEVTOOLS_TABS.find((t) => t.id === activeTab)?.label ?? "高级开发者工具",
          )
        ) : (
        <>
        {/* 1. ELEMENTS TAB (Exact 2-column Chromium layout matching Figure 2!) */}
        {activeTab === "elements" && (
          <div className="flex-1 min-w-0 flex overflow-hidden">
            {/* Left DOM Tree + Chromium Node Toolbar */}
            <div className="flex-1 min-w-0 flex flex-col overflow-hidden bg-[#202124]">
              {selectedNodeId != null && (
                <div className="h-7 px-2 bg-[#242528] border-b border-white/[0.06] flex items-center gap-1.5 shrink-0 text-[10px]">
                  <span className="text-neutral-400">节点 #{selectedNodeId} ($0)</span>
                  <button
                    type="button"
                    onClick={() => void handleBeginEditHtml()}
                    className="px-1.5 py-0.5 rounded bg-white/8 hover:bg-white/15 text-neutral-200"
                  >
                    编辑 HTML
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleCopyNodeHtml()}
                    className="px-1.5 py-0.5 rounded bg-white/8 hover:bg-white/15 text-neutral-200"
                  >
                    复制 outerHTML
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleDeleteSelectedNode()}
                    className="px-1.5 py-0.5 rounded bg-rose-500/15 hover:bg-rose-500/25 text-rose-300 ml-auto"
                  >
                    删除节点
                  </button>
                </div>
              )}

              {editingHtmlNodeId != null ? (
                <div className="flex-1 min-h-0 flex flex-col p-2 gap-1.5">
                  <textarea
                    value={editingHtmlText}
                    onChange={(e) => setEditingHtmlText(e.target.value)}
                    className="flex-1 min-h-0 w-full p-2 rounded bg-[#18191c] border border-[#8ab4f8]/50 text-[11px] text-neutral-100 outline-none resize-none"
                  />
                  <div className="flex items-center justify-end gap-1.5">
                    <button
                      type="button"
                      onClick={() => setEditingHtmlNodeId(null)}
                      className="px-2.5 py-1 rounded bg-white/8 text-neutral-300 text-[10.5px]"
                    >
                      取消
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleCommitEditHtml()}
                      className="px-2.5 py-1 rounded bg-[#8ab4f8] text-black font-semibold text-[10.5px]"
                    >
                      应用 DOM 修改
                    </button>
                  </div>
                </div>
              ) : (
                <div className="flex-1 min-h-0 overflow-auto p-1.5">
                  {domRoot ? (
                    renderDomNode(domRoot, 0)
                  ) : (
                    <div className="p-3 text-neutral-400 space-y-2">
                      <div>正在通过 Chromium CDP 读取实时 DOM 树...</div>
                      {snap?.htmlPreview && (
                        <pre className="text-[10px] text-neutral-300 whitespace-pre-wrap break-all">
                          {snap.htmlPreview}
                        </pre>
                      )}
                    </div>
                  )}
                </div>
              )}
            </div>

            {/* Right Styles / Computed / Layout / Event Listeners Inspector */}
            <div className="w-[40%] min-w-[210px] max-w-[390px] border-l border-white/10 bg-[#242528] flex flex-col overflow-hidden">
              <div className="h-7 px-1.5 bg-[#292a2d] border-b border-white/[0.08] flex items-center gap-1 shrink-0 text-[10.5px]">
                {(
                  [
                    { id: "styles", label: "样式" },
                    { id: "computed", label: "计算样式" },
                    { id: "layout", label: "布局" },
                    { id: "listeners", label: `事件 (${nodeListeners.length})` },
                  ] as const
                ).map((st) => (
                  <button
                    key={st.id}
                    type="button"
                    onClick={() => setElementSubTab(st.id)}
                    className={`px-2 h-7 border-b-2 transition ${
                      elementSubTab === st.id
                        ? "text-[#8ab4f8] border-[#8ab4f8]"
                        : "text-neutral-400 border-transparent hover:text-neutral-200"
                    }`}
                  >
                    {st.label}
                  </button>
                ))}
              </div>

              {(elementSubTab === "styles" || elementSubTab === "computed") && (
                <div className="px-2 py-1 border-b border-white/[0.06] shrink-0">
                  <input
                    value={styleFilter}
                    onChange={(e) => setStyleFilter(e.target.value)}
                    placeholder="过滤 CSS 属性..."
                    className="w-full h-6 px-2 rounded bg-[#1b1c1f] border border-white/10 text-[10.5px] text-white outline-none focus:border-[#8ab4f8]"
                  />
                </div>
              )}

              <div className="flex-1 min-h-0 overflow-y-auto p-2 space-y-2 text-[10.5px]">
                {elementSubTab === "styles" && (
                  <>
                    {/* element.style */}
                    <div className="border-b border-white/[0.08] pb-1.5">
                      <div className="text-neutral-300">
                        element.style <span className="text-neutral-500">{"{"}</span>
                      </div>
                      {inlineStyleProps
                        .filter(
                          (p) =>
                            !styleFilter.trim() ||
                            `${p.name}:${p.value}`.toLowerCase().includes(styleFilter.toLowerCase()),
                        )
                        .map((p, i) => (
                          <div key={i} className="pl-3 flex items-center gap-1 leading-5">
                            <span className="text-[#8ab4f8]">{p.name}</span>
                            <span className="text-neutral-400">:</span>
                            {isColorValue(p.value) && (
                              <span
                                className="w-2.5 h-2.5 rounded-[2px] border border-white/30 inline-block shrink-0"
                                style={{ backgroundColor: p.value }}
                              />
                            )}
                            <span className="text-[#e8eaed] break-all">{p.value};</span>
                          </div>
                        ))}
                      <form onSubmit={(e) => void handleApplyInlineStyle(e)} className="pl-3 py-0.5">
                        <input
                          value={newInlineProp}
                          onChange={(e) => setNewInlineProp(e.target.value)}
                          placeholder="+ 新增样式 (如 color: #22c55e) 回车"
                          className="w-full bg-transparent text-[10px] text-emerald-300 placeholder:text-neutral-500 outline-none"
                        />
                      </form>
                      <div className="text-neutral-500">{"}"}</div>
                    </div>

                    {matchedRules.map((rule, idx) => {
                      const visibleProps = rule.properties.filter(
                        (p) =>
                          !styleFilter.trim() ||
                          `${p.name}:${p.value}`.toLowerCase().includes(styleFilter.toLowerCase()),
                      );
                      if (visibleProps.length === 0) return null;
                      return (
                        <div key={idx} className="border-b border-white/[0.08] pb-1.5 space-y-0.5">
                          {rule.inheritedFrom && (
                            <div className="text-[10px] text-neutral-400 bg-white/[0.04] px-1.5 py-0.5 rounded mb-1">
                              继承自 {rule.inheritedFrom}
                            </div>
                          )}
                          <div className="flex items-center justify-between gap-2">
                            <span className="text-[#e8eaed] truncate">
                              {rule.selector} <span className="text-neutral-500">{"{"}</span>
                            </span>
                            <span className="text-[10px] text-neutral-500 underline shrink-0">
                              {rule.sourceLabel}
                            </span>
                          </div>
                          {visibleProps.map((p, pi) => (
                            <div key={pi} className="pl-3 flex items-center gap-1 leading-5">
                              <span className="text-[#8ab4f8] shrink-0">{p.name}</span>
                              <span className="text-neutral-400">:</span>
                              {isColorValue(p.value) && (
                                <span
                                  className="w-2.5 h-2.5 rounded-[2px] border border-white/30 inline-block shrink-0"
                                  style={{ backgroundColor: p.value }}
                                />
                              )}
                              <span className="text-[#e8eaed] break-all">{p.value};</span>
                            </div>
                          ))}
                          <div className="text-neutral-500">{"}"}</div>
                        </div>
                      );
                    })}
                  </>
                )}

                {elementSubTab === "computed" && (
                  <div className="space-y-0.5">
                    {computedStyles
                      .filter(
                        (c) =>
                          !styleFilter.trim() ||
                          `${c.name}:${c.value}`.toLowerCase().includes(styleFilter.toLowerCase()),
                      )
                      .map((c, i) => (
                        <div
                          key={i}
                          className="flex items-center justify-between gap-2 py-0.5 border-b border-white/[0.04]"
                        >
                          <span className="text-[#8ab4f8] truncate">{c.name}</span>
                          <span className="text-neutral-200 truncate flex items-center gap-1">
                            {isColorValue(c.value) && (
                              <span
                                className="w-2.5 h-2.5 rounded-[2px] border border-white/30 inline-block shrink-0"
                                style={{ backgroundColor: c.value }}
                              />
                            )}
                            {c.value}
                          </span>
                        </div>
                      ))}
                  </div>
                )}

                {elementSubTab === "layout" && (
                  <div className="flex flex-col items-center justify-center py-2">
                    {boxModel ? (
                      <div className="w-full max-w-[230px] text-[10px] text-center select-none">
                        <div className="p-2 bg-[#f6b26b]/25 border border-dashed border-[#f6b26b]/60 rounded">
                          <div className="flex justify-between text-[#f6b26b] mb-0.5">
                            <span>margin</span>
                            <span>{boxModel.margin[0]}</span>
                            <span />
                          </div>
                          <div className="flex items-center gap-1">
                            <span className="w-5 text-[#f6b26b]">{boxModel.margin[3]}</span>
                            <div className="flex-1 p-2 bg-[#ffe599]/20 border border-[#ffe599]/60 rounded">
                              <div className="text-[#ffe599] mb-0.5">border {boxModel.border[0]}</div>
                              <div className="p-2 bg-[#93c47d]/25 border border-dashed border-[#93c47d]/60 rounded">
                                <div className="text-[#93c47d] mb-0.5">padding {boxModel.padding[0]}</div>
                                <div className="py-2 px-1 bg-[#6fa8dc]/35 border border-[#6fa8dc]/70 rounded text-white font-semibold">
                                  {boxModel.width} × {boxModel.height}
                                </div>
                                <div className="text-[#93c47d] mt-0.5">{boxModel.padding[2]}</div>
                              </div>
                              <div className="text-[#ffe599] mt-0.5">{boxModel.border[2]}</div>
                            </div>
                            <span className="w-5 text-[#f6b26b]">{boxModel.margin[1]}</span>
                          </div>
                          <div className="text-[#f6b26b] mt-0.5">{boxModel.margin[2]}</div>
                        </div>
                      </div>
                    ) : (
                      <div className="text-neutral-500">点击左侧 DOM 元素查看盒模型尺寸</div>
                    )}
                  </div>
                )}

                {elementSubTab === "listeners" && (
                  <div className="space-y-1">
                    {nodeListeners.length === 0 ? (
                      <div className="text-neutral-500">该 DOM 节点未挂载原生事件监听器</div>
                    ) : (
                      nodeListeners.map((ev, idx) => (
                        <div
                          key={idx}
                          className="px-2 py-1 rounded bg-[#292a2d] flex items-center justify-between gap-2 text-[10px]"
                        >
                          <span className="text-[#8ab4f8] font-semibold">{ev.type}</span>
                          <span className="text-neutral-400">
                            {[
                              ev.useCapture ? "capture" : "bubble",
                              ev.passive ? "passive" : "",
                              ev.once ? "once" : "",
                            ]
                              .filter(Boolean)
                              .join(" · ")}
                          </span>
                        </div>
                      ))
                    )}
                  </div>
                )}
              </div>
            </div>
          </div>
        )}

        {/* 2. CONSOLE TAB */}
        {activeTab === "console" && (
          <div className="flex-1 min-w-0 flex flex-col overflow-hidden bg-[#202124]">
            <div className="h-7 px-2 bg-[#242528] border-b border-white/[0.06] flex items-center gap-2 shrink-0">
              <button
                type="button"
                onClick={() => setConsoleLogs([])}
                className="p-1 rounded hover:bg-white/10 text-neutral-400 hover:text-white"
                title="清空控制台"
              >
                <Ban className="w-3 h-3" />
              </button>
              <input
                value={consoleFilter}
                onChange={(e) => setConsoleFilter(e.target.value)}
                placeholder="过滤控制台输出..."
                className="flex-1 max-w-xs h-5 px-2 rounded bg-[#1b1c1f] border border-white/10 text-[10.5px] text-white outline-none focus:border-[#8ab4f8]"
              />
              {(["all", "eval", "error"] as const).map((lvl) => (
                <button
                  key={lvl}
                  type="button"
                  onClick={() => setConsoleLevelFilter(lvl)}
                  className={`px-1.5 py-0.5 rounded text-[10px] ${
                    consoleLevelFilter === lvl
                      ? "bg-[#8ab4f8]/20 text-[#8ab4f8]"
                      : "text-neutral-400 hover:text-white"
                  }`}
                >
                  {lvl === "all" ? "全部" : lvl === "eval" ? "输出" : "错误"}
                </button>
              ))}
              <span className="ml-auto text-[10px] text-neutral-500">
                CDP Runtime · 支持 $0 &amp; await
              </span>
            </div>

            <div className="flex-1 min-h-0 overflow-y-auto p-2 space-y-1.5">
              {consoleLogs.length === 0 ? (
                <div className="text-neutral-500 text-[11px] py-2 space-y-1">
                  <div>
                    输入 JavaScript 表达式直接通过 Chromium CDP 执行（如{" "}
                    <span className="text-[#8ab4f8]">document.cookie</span>、
                    <span className="text-[#8ab4f8]">localStorage</span>、
                    <span className="text-[#8ab4f8]">performance.timing</span>）
                  </div>
                </div>
              ) : (
                consoleLogs
                  .filter(
                    (l) =>
                      (consoleLevelFilter === "all" || l.kind === consoleLevelFilter) &&
                      (!consoleFilter.trim() ||
                        `${l.expr ?? ""} ${l.output}`
                          .toLowerCase()
                          .includes(consoleFilter.toLowerCase())),
                  )
                  .map((l) => (
                    <div
                      key={l.id}
                      className={`border-b border-white/[0.06] pb-1 px-1.5 py-0.5 rounded ${
                        l.kind === "error" ? "bg-rose-500/10" : ""
                      }`}
                    >
                      {l.expr && (
                        <div className="text-[#8ab4f8] flex items-center justify-between gap-2">
                          <span>&gt; {l.expr}</span>
                          <span className="text-[9.5px] text-neutral-500">{l.timestamp}</span>
                        </div>
                      )}
                      <pre
                        className={`whitespace-pre-wrap break-all mt-0.5 ${
                          l.kind === "error" ? "text-rose-300" : "text-[#e8eaed]"
                        }`}
                      >
                        &lt; {l.output}
                      </pre>
                    </div>
                  ))
              )}
              <div ref={consoleEndRef} />
            </div>

            <form
              onSubmit={(e) => {
                e.preventDefault();
                void handleRunConsole();
              }}
              className="flex items-center gap-1.5 px-2 py-1.5 border-t border-white/10 bg-[#1a1b1e] shrink-0"
            >
              <Terminal className="w-3.5 h-3.5 text-[#8ab4f8] shrink-0" />
              <input
                value={consoleInput}
                onChange={(e) => setConsoleInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "ArrowUp" && consoleHistory.length > 0) {
                    e.preventDefault();
                    const nextIdx = Math.min(consoleHistory.length - 1, consoleHistIdx + 1);
                    setConsoleHistIdx(nextIdx);
                    setConsoleInput(consoleHistory[nextIdx]);
                  } else if (e.key === "ArrowDown") {
                    e.preventDefault();
                    const nextIdx = consoleHistIdx - 1;
                    setConsoleHistIdx(nextIdx);
                    setConsoleInput(nextIdx >= 0 ? consoleHistory[nextIdx] : "");
                  }
                }}
                placeholder="输入 JS 表达式并回车执行 (↑/↓ 切换历史)..."
                className="flex-1 bg-transparent text-white outline-none text-[11px]"
              />
            </form>
          </div>
        )}

        {/* 3. SOURCES TAB */}
        {activeTab === "sources" && (
          <div className="flex-1 min-w-0 flex overflow-hidden bg-[#202124]">
            <div className="w-[34%] min-w-[160px] max-w-[260px] border-r border-white/10 overflow-y-auto p-1.5 space-y-0.5">
              {resources.length === 0 ? (
                <div className="p-2 text-neutral-500">暂无已加载源码资源</div>
              ) : (
                resources.map((r, i) => {
                  const name = r.url.split("/").filter(Boolean).pop() || r.url;
                  const active = selectedResource?.url === r.url;
                  return (
                    <button
                      key={`${r.url}_${i}`}
                      type="button"
                      onClick={() => setSelectedResource(r)}
                      className={`w-full px-2 py-1 rounded text-left flex items-center gap-1.5 truncate transition ${
                        active
                          ? "bg-[#2c3e5a] text-white"
                          : "text-neutral-300 hover:bg-white/[0.06]"
                      }`}
                      title={r.url}
                    >
                      <FileCode2 className="w-3 h-3 text-[#8ab4f8] shrink-0" />
                      <span className="truncate flex-1">{name}</span>
                      <span className="text-[9px] text-neutral-500 shrink-0">{r.type}</span>
                    </button>
                  );
                })
              )}
            </div>
            <div className="flex-1 min-w-0 flex flex-col overflow-hidden">
              {selectedResource && (
                <div className="h-7 px-2.5 bg-[#242528] border-b border-white/[0.06] flex items-center justify-between gap-2 shrink-0 text-[10.5px]">
                  <span className="truncate text-neutral-300">{selectedResource.url}</span>
                  <button
                    type="button"
                    onClick={() => void copyText("src", resourceContent, "已复制源码")}
                    className="px-2 py-0.5 rounded bg-white/8 hover:bg-white/15 text-neutral-200 shrink-0"
                  >
                    {copiedKey === "src" ? "已复制" : "复制"}
                  </button>
                </div>
              )}
              <pre className="flex-1 min-h-0 overflow-auto p-2.5 text-[10.5px] leading-5 text-neutral-200 whitespace-pre-wrap break-all">
                {loadingSource ? "加载源码中..." : resourceContent || "在左侧选择文件查看源码"}
              </pre>
            </div>
          </div>
        )}

        {/* 4. NETWORK TAB */}
        {activeTab === "network" && (
          <div className="flex-1 min-w-0 flex flex-col overflow-hidden bg-[#202124]">
            <div className="h-7 px-2 bg-[#242528] border-b border-white/[0.06] flex items-center gap-1.5 shrink-0">
              <input
                value={netFilter}
                onChange={(e) => setNetFilter(e.target.value)}
                placeholder="过滤 URL..."
                className="w-40 h-5 px-2 rounded bg-[#1b1c1f] border border-white/10 text-[10.5px] text-white outline-none focus:border-[#8ab4f8]"
              />
              {(
                [
                  ["all", "全部"],
                  ["fetch", "Fetch/XHR"],
                  ["js", "JS"],
                  ["css", "CSS"],
                  ["img", "Img"],
                ] as const
              ).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  onClick={() => setNetTypeFilter(id)}
                  className={`px-2 py-0.5 rounded text-[10px] transition ${
                    netTypeFilter === id
                      ? "bg-[#8ab4f8]/20 text-[#8ab4f8]"
                      : "text-neutral-400 hover:text-white"
                  }`}
                >
                  {label}
                </button>
              ))}
              <span className="ml-auto text-[10px] text-neutral-500">
                {filteredNetwork.length} 项请求
              </span>
            </div>

            <div className="flex-1 min-h-0 overflow-auto">
              <div className="grid grid-cols-12 px-2 py-1 bg-[#292a2d] border-b border-white/[0.06] text-[10px] text-neutral-400 sticky top-0">
                <div className="col-span-6">名称</div>
                <div className="col-span-2">状态</div>
                <div className="col-span-2">类型</div>
                <div className="col-span-1 text-right">大小</div>
                <div className="col-span-1 text-right">时间</div>
              </div>
              {filteredNetwork.map((r, i) => {
                const shortName = String(r.name || "").split("/").filter(Boolean).pop() || r.name;
                return (
                  <div
                    key={i}
                    onClick={() => setSelectedNetIdx(i === selectedNetIdx ? null : i)}
                    className={`grid grid-cols-12 px-2 py-1 border-b border-white/[0.04] cursor-pointer text-[10.5px] ${
                      selectedNetIdx === i ? "bg-[#2c3e5a] text-white" : "hover:bg-white/[0.04]"
                    }`}
                    title={r.name}
                  >
                    <div className="col-span-6 truncate pr-2 text-neutral-200">{shortName}</div>
                    <div className="col-span-2 text-emerald-300">{r.status || 200}</div>
                    <div className="col-span-2 text-neutral-400 truncate">{r.type || "other"}</div>
                    <div className="col-span-1 text-right text-neutral-400">
                      {formatBytesShort(r.size || 0)}
                    </div>
                    <div className="col-span-1 text-right text-neutral-400">{r.duration}ms</div>
                  </div>
                );
              })}
            </div>
          </div>
        )}

        {/* 5. TRAFFIC CAPTURE TAB (127.0.0.1:6521 Live Proxy Capture — moved into DevTools!) */}
        {activeTab === "traffic" && (
          <div className="flex-1 min-w-0 flex flex-col overflow-hidden bg-[#202124]">
            <div className="h-7 px-2 bg-[#242528] border-b border-white/[0.06] flex items-center gap-1.5 shrink-0">
              <span className="inline-flex items-center gap-1 px-1.5 py-0.5 rounded bg-emerald-500/15 text-emerald-300 text-[10px]">
                <Activity className="w-3 h-3" />
                127.0.0.1:6521 ({proxyMode})
              </span>
              <input
                value={trafficFilter}
                onChange={(e) => setTrafficFilter(e.target.value)}
                placeholder="过滤 Method / Host / URL..."
                className="flex-1 max-w-[220px] h-5 px-2 rounded bg-[#1b1c1f] border border-white/10 text-[10.5px] text-white outline-none focus:border-[#8ab4f8]"
              />
              <button
                type="button"
                onClick={() => setTrafficOnlyAuth((v) => !v)}
                className={`px-2 py-0.5 rounded text-[10px] transition ${
                  trafficOnlyAuth
                    ? "bg-amber-500/20 text-amber-300 border border-amber-500/35"
                    : "bg-white/6 text-neutral-400 hover:text-white"
                }`}
              >
                仅含 Cookie/Auth
              </button>
              <button
                type="button"
                onClick={() => setTrafficAutoRefresh((v) => !v)}
                className={`px-2 py-0.5 rounded text-[10px] transition ${
                  trafficAutoRefresh
                    ? "bg-sky-500/20 text-sky-300"
                    : "bg-white/6 text-neutral-400 hover:text-white"
                }`}
              >
                {trafficAutoRefresh ? "实时监控中" : "已暂停"}
              </button>
              <button
                type="button"
                onClick={() => {
                  void hackerBrowserClearProxyLog().then(() => {
                    setProxyEntries([]);
                    setSelectedTrafficId(null);
                  });
                }}
                className="ml-auto p-1 rounded hover:bg-rose-500/20 text-neutral-400 hover:text-rose-300"
                title="清空抓包日志"
              >
                <Trash2 className="w-3 h-3" />
              </button>
            </div>

            <div className="flex-1 min-h-0 flex overflow-hidden">
              {/* Left request stream */}
              <div className="flex-1 min-w-0 overflow-y-auto divide-y divide-white/[0.04]">
                {filteredTraffic.length === 0 ? (
                  <div className="p-4 text-center text-neutral-500">
                    暂无代理抓包记录——当前内置浏览器所有流量经由本地 127.0.0.1:6521 路由，刷新或访问网页即可实时捕获。
                  </div>
                ) : (
                  filteredTraffic.map((item) => {
                    const sel = selectedTraffic?.id === item.id;
                    return (
                      <div
                        key={item.id}
                        onClick={() => setSelectedTrafficId(item.id)}
                        className={`px-2.5 py-1.5 cursor-pointer flex items-center gap-2 text-[10.5px] ${
                          sel ? "bg-[#2c3e5a] text-white" : "hover:bg-white/[0.04]"
                        }`}
                      >
                        <span
                          className={`px-1.5 py-0.2 rounded font-semibold text-[9.5px] shrink-0 ${
                            item.method === "CONNECT"
                              ? "bg-violet-500/20 text-violet-300"
                              : item.method === "POST"
                                ? "bg-amber-500/20 text-amber-300"
                                : "bg-sky-500/20 text-sky-300"
                          }`}
                        >
                          {item.method}
                        </span>
                        <span className="truncate flex-1 text-neutral-200">{item.target}</span>
                        {item.has_cookie && (
                          <span className="px-1 rounded bg-amber-500/20 text-amber-300 text-[9px] shrink-0">
                            Cookie
                          </span>
                        )}
                        {item.has_auth && (
                          <span className="px-1 rounded bg-rose-500/20 text-rose-300 text-[9px] shrink-0">
                            Auth
                          </span>
                        )}
                        <span className="text-[9.5px] text-neutral-400 shrink-0">
                          {item.forwarded_via}
                        </span>
                      </div>
                    );
                  })
                )}
              </div>

              {/* Right request detail inspector */}
              {selectedTraffic && (
                <div className="w-[42%] min-w-[200px] max-w-[380px] border-l border-white/10 bg-[#242528] overflow-y-auto p-2.5 space-y-2 text-[10.5px]">
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-semibold text-white truncate">
                      {selectedTraffic.method} {selectedTraffic.host}
                    </span>
                    <button
                      type="button"
                      onClick={() => {
                        const curl = `curl -i -s -k -X ${selectedTraffic.method} "${selectedTraffic.target}"${
                          selectedTraffic.cookie_preview
                            ? ` -H "Cookie: ${selectedTraffic.cookie_preview}"`
                            : ""
                        }${
                          selectedTraffic.auth_preview
                            ? ` -H "Authorization: ${selectedTraffic.auth_preview}"`
                            : ""
                        }`;
                        void copyText(`curl_${selectedTraffic.id}`, curl, "已复制 cURL 命令");
                      }}
                      className="px-2 py-0.5 rounded bg-[#8ab4f8]/20 hover:bg-[#8ab4f8]/30 text-[#8ab4f8] flex items-center gap-1 shrink-0"
                    >
                      {copiedKey === `curl_${selectedTraffic.id}` ? (
                        <Check className="w-3 h-3" />
                      ) : (
                        <Copy className="w-3 h-3" />
                      )}
                      <span>复制 cURL</span>
                    </button>
                  </div>

                  <div className="space-y-1 text-[10px]">
                    <div>
                      <span className="text-neutral-400">目标: </span>
                      <span className="text-neutral-200 break-all">{selectedTraffic.target}</span>
                    </div>
                    <div>
                      <span className="text-neutral-400">路由通道: </span>
                      <span className="text-emerald-300">{selectedTraffic.forwarded_via}</span>
                    </div>
                    {selectedTraffic.cookie_preview && (
                      <div className="p-1.5 rounded bg-amber-500/10 border border-amber-500/25">
                        <div className="text-amber-300 font-semibold">Cookie</div>
                        <div className="text-neutral-200 break-all mt-0.5">
                          {selectedTraffic.cookie_preview}
                        </div>
                      </div>
                    )}
                    {selectedTraffic.auth_preview && (
                      <div className="p-1.5 rounded bg-rose-500/10 border border-rose-500/25">
                        <div className="text-rose-300 font-semibold">Authorization</div>
                        <div className="text-neutral-200 break-all mt-0.5">
                          {selectedTraffic.auth_preview}
                        </div>
                      </div>
                    )}
                    {selectedTraffic.request_headers && selectedTraffic.request_headers.length > 0 && (
                      <div className="pt-1 border-t border-white/8 space-y-0.5">
                        <div className="text-neutral-400 font-semibold">Request Headers</div>
                        {selectedTraffic.request_headers.map((h, i) => (
                          <div key={i} className="text-neutral-300 break-all">
                            {h}
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                </div>
              )}
            </div>
          </div>
        )}

        {/* 6. PERFORMANCE TAB */}
        {activeTab === "performance" && (
          <div className="flex-1 min-w-0 overflow-y-auto p-3 space-y-3 bg-[#202124]">
            <div className="text-xs text-neutral-200 font-semibold">
              Chromium CDP 实时性能指标 (Performance.getMetrics)
            </div>
            <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
              {(perfMetrics.length > 0
                ? perfMetrics.filter((m) =>
                    [
                      "Nodes",
                      "Documents",
                      "Frames",
                      "JSEventListeners",
                      "LayoutCount",
                      "RecalcStyleCount",
                      "ScriptDuration",
                      "TaskDuration",
                    ].includes(m.name),
                  )
                : []
              ).map((m) => (
                <div
                  key={m.name}
                  className="p-2.5 rounded-lg bg-[#292a2d] border border-white/[0.07]"
                >
                  <div className="text-[10px] text-neutral-400">{m.name}</div>
                  <div className="text-sm font-semibold text-[#8ab4f8] mt-0.5">
                    {m.name.includes("Duration")
                      ? `${(m.value * 1000).toFixed(1)} ms`
                      : Math.round(m.value)}
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}

        {/* 7. MEMORY TAB */}
        {activeTab === "memory" && (
          <div className="flex-1 min-w-0 overflow-y-auto p-3 space-y-3 bg-[#202124]">
            <div className="flex items-center gap-2 text-neutral-200 font-semibold">
              <Cpu className="w-4 h-4 text-[#8ab4f8]" />
              <span>JavaScript V8 堆内存监控</span>
            </div>
            {snap?.memory ? (
              <div className="grid grid-cols-3 gap-2">
                <div className="p-2.5 rounded-lg bg-[#292a2d] border border-white/[0.07]">
                  <div className="text-[10px] text-neutral-400">已用 JS 堆</div>
                  <div className="text-sm font-semibold text-emerald-300 mt-0.5">
                    {snap.memory.usedMB} MB
                  </div>
                </div>
                <div className="p-2.5 rounded-lg bg-[#292a2d] border border-white/[0.07]">
                  <div className="text-[10px] text-neutral-400">已分配 JS 堆</div>
                  <div className="text-sm font-semibold text-[#8ab4f8] mt-0.5">
                    {snap.memory.totalMB} MB
                  </div>
                </div>
                <div className="p-2.5 rounded-lg bg-[#292a2d] border border-white/[0.07]">
                  <div className="text-[10px] text-neutral-400">堆内存上限</div>
                  <div className="text-sm font-semibold text-neutral-200 mt-0.5">
                    {snap.memory.limitMB} MB
                  </div>
                </div>
              </div>
            ) : (
              <div className="text-neutral-500">当前站点未暴露 performance.memory</div>
            )}
          </div>
        )}

        {/* 8. APPLICATION TAB */}
        {activeTab === "application" && (
          <div className="flex-1 min-w-0 flex overflow-hidden bg-[#202124]">
            <div className="w-36 border-r border-white/10 p-1.5 space-y-0.5 bg-[#242528] shrink-0">
              {(
                [
                  ["cookies", `Cookies (${cookieData?.count ?? 0})`],
                  ["local", `Local Storage (${Object.keys(snap?.localStorage ?? {}).length})`],
                  ["session", `Session Storage (${Object.keys(snap?.sessionStorage ?? {}).length})`],
                ] as const
              ).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  onClick={() => setAppSubTab(id)}
                  className={`w-full px-2 py-1.5 rounded text-left text-[10.5px] truncate transition ${
                    appSubTab === id
                      ? "bg-[#2c3e5a] text-white"
                      : "text-neutral-400 hover:bg-white/[0.05] hover:text-white"
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
            <div className="flex-1 min-w-0 overflow-auto p-2.5 space-y-2">
              {appSubTab === "cookies" && (
                <>
                  <div className="flex items-center justify-between gap-2">
                    <span className="text-neutral-400">
                      共 {cookieData?.count ?? 0} 条（HttpOnly {cookieData?.http_only_count ?? 0}）
                    </span>
                    <div className="flex items-center gap-1.5">
                      {cookieData?.cookie_header && (
                        <button
                          type="button"
                          onClick={() =>
                            void copyText("ck_hdr", cookieData.cookie_header, "已复制 Cookie 头")
                          }
                          className="px-2 py-0.5 rounded bg-white/8 hover:bg-white/15 text-neutral-200"
                        >
                          复制 Header
                        </button>
                      )}
                      {workspacePath && (
                        <button
                          type="button"
                          onClick={() =>
                            void hackerBrowserSyncCookiesToWorkspace(workspacePath, currentUrl)
                              .then((p) => onStatusToast(`已同步 Cookie 至 ${p}`))
                              .catch((e) => onStatusToast(String(e)))
                          }
                          className="px-2 py-0.5 rounded bg-emerald-500/20 text-emerald-300 flex items-center gap-1"
                        >
                          <KeyRound className="w-3 h-3" />
                          同步给 Agent
                        </button>
                      )}
                    </div>
                  </div>
                  {fullCdpEnabled && (
                    <form
                      onSubmit={(e) => void handleAddCookie(e)}
                      className="flex items-center gap-1.5 text-[10.5px]"
                    >
                      <input
                        value={newCookieName}
                        onChange={(e) => setNewCookieName(e.target.value)}
                        placeholder="新增 Cookie 名称"
                        className="w-36 h-6 px-2 rounded bg-[#1b1c1f] border border-white/10 text-white outline-none focus:border-[#8ab4f8]"
                      />
                      <input
                        value={newCookieValue}
                        onChange={(e) => setNewCookieValue(e.target.value)}
                        placeholder="Cookie 值"
                        className="flex-1 h-6 px-2 rounded bg-[#1b1c1f] border border-white/10 text-white outline-none focus:border-[#8ab4f8]"
                      />
                      <button
                        type="submit"
                        className="px-2.5 h-6 rounded bg-emerald-500/20 hover:bg-emerald-500/30 text-emerald-300 shrink-0"
                      >
                        写入
                      </button>
                    </form>
                  )}
                  <div className="space-y-1">
                    {(cookieData?.cookies ?? []).map((c, idx) => (
                      <div
                        key={idx}
                        className="grid grid-cols-12 gap-2 px-2 py-1 rounded bg-[#292a2d] items-center text-[10.5px]"
                      >
                        <div className="col-span-3 text-emerald-300 truncate">{c.name}</div>
                        <div className="col-span-4 text-neutral-200 truncate">{c.value}</div>
                        <div className="col-span-2 text-neutral-400 truncate">{c.domain}</div>
                        <div className="col-span-3 flex justify-end items-center gap-1">
                          {c.http_only && (
                            <span className="px-1 rounded bg-amber-500/20 text-amber-300 text-[9px]">
                              HttpOnly
                            </span>
                          )}
                          {c.secure && (
                            <span className="px-1 rounded bg-sky-500/20 text-sky-300 text-[9px]">
                              Secure
                            </span>
                          )}
                          {fullCdpEnabled && (
                            <button
                              type="button"
                              onClick={() => void handleDeleteCookie(c.name, c.domain)}
                              className="p-0.5 rounded hover:bg-rose-500/20 text-neutral-400 hover:text-rose-300"
                              title="删除 Cookie"
                            >
                              <Trash2 className="w-3 h-3" />
                            </button>
                          )}
                        </div>
                      </div>
                    ))}
                  </div>
                </>
              )}
              {appSubTab === "local" && (
                <pre className="text-[10.5px] text-emerald-300 whitespace-pre-wrap break-all">
                  {JSON.stringify(snap?.localStorage ?? {}, null, 2)}
                </pre>
              )}
              {appSubTab === "session" && (
                <pre className="text-[10.5px] text-sky-300 whitespace-pre-wrap break-all">
                  {JSON.stringify(snap?.sessionStorage ?? {}, null, 2)}
                </pre>
              )}
            </div>
          </div>
        )}

        {/* 9. SECURITY TAB */}
        {activeTab === "security" && (
          <div className="flex-1 min-w-0 overflow-y-auto p-3 space-y-3 bg-[#202124]">
            <div className="flex items-center gap-2 text-xs font-semibold">
              {isHttps ? (
                <>
                  <ShieldCheck className="w-4 h-4 text-emerald-400" />
                  <span className="text-emerald-300">此页面通过 HTTPS 安全传输</span>
                </>
              ) : (
                <>
                  <ShieldAlert className="w-4 h-4 text-amber-400" />
                  <span className="text-amber-300">此页面使用明文 HTTP 连接</span>
                </>
              )}
            </div>
            <div className="grid grid-cols-2 sm:grid-cols-4 gap-2 text-[10.5px]">
              <div className="p-2.5 rounded-lg bg-[#292a2d] border border-white/[0.07]">
                <div className="text-neutral-400 flex items-center gap-1">
                  <Lock className="w-3 h-3" /> 协议
                </div>
                <div className="text-white font-semibold mt-0.5">
                  {isHttps ? "HTTPS / TLS" : "HTTP (明文)"}
                </div>
              </div>
              <div className="p-2.5 rounded-lg bg-[#292a2d] border border-white/[0.07]">
                <div className="text-neutral-400">混合内容资源</div>
                <div className="text-white font-semibold mt-0.5">{mixedResources.length} 项</div>
              </div>
              <div className="p-2.5 rounded-lg bg-[#292a2d] border border-white/[0.07]">
                <div className="text-neutral-400">表单数量</div>
                <div className="text-white font-semibold mt-0.5">{snap?.forms?.length ?? 0} 个</div>
              </div>
              <div className="p-2.5 rounded-lg bg-[#292a2d] border border-white/[0.07]">
                <div className="text-neutral-400">外链脚本</div>
                <div className="text-white font-semibold mt-0.5">{snap?.scripts?.length ?? 0} 个</div>
              </div>
            </div>
          </div>
        )}
        </>
        )}
      </div>
    </div>
  );
};
