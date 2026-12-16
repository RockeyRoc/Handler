import React, { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  Activity,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Crosshair,
  ExternalLink,
  Filter,
  Globe,
  Import,
  Layers,
  Network,
  Plus,
  RefreshCw,
  Save,
  ShieldAlert,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import {
  assetAnchorOverrideSeverity,
  assetGraphGet,
  assetImportBatch,
  assetNodeDelete,
  assetNodeUpdateManual,
  assetNodeUpsert,
  trafficReadPair,
} from "../api/bridge";
import { CapsuleSelect } from "./CapsuleSelect";
import type {
  AssetAnchorRecord,
  AssetGraphViewDto,
  AssetNodeRecord,
  AssetTestStatus,
  AssetType,
  TrafficEvidenceRecord,
  TrafficPairDto,
  VulnSeverity,
  WorkspaceSummaryDto,
} from "../types/handler";

interface AssetGraphModalProps {
  open: boolean;
  workspace: WorkspaceSummaryDto;
  onClose: () => void;
  onJumpToRun: (runId: string) => void;
  onLaunchWithTarget?: (target: string) => void;
  onStatusToast: (msg: string) => void;
  onAssetGraphChanged?: () => void;
}

const ASSET_TYPE_LABELS: Record<AssetType, string> = {
  root_domain: "根域名",
  subdomain: "子域名",
  site: "站点",
  service: "服务",
  endpoint: "接口",
  parameter: "参数",
  fingerprint: "指纹",
  credential_ref: "凭证引用",
};

const TEST_STATUS_LABELS: Record<AssetTestStatus, { label: string; cls: string }> = {
  untested: {
    label: "未测",
    cls: "bg-zinc-500/15 text-zinc-300 border-zinc-500/30",
  },
  in_progress: {
    label: "进行中",
    cls: "bg-sky-500/15 text-sky-300 border-sky-500/30",
  },
  tested: {
    label: "已测",
    cls: "bg-emerald-500/15 text-emerald-300 border-emerald-500/30",
  },
  out_of_scope: {
    label: "越界屏蔽",
    cls: "bg-rose-500/15 text-rose-300 border-rose-500/30",
  },
};

const SEVERITY_BADGE: Record<string, { label: string; cls: string }> = {
  critical: {
    label: "严重",
    cls: "bg-[var(--sev-critical-bg)] text-[var(--sev-critical-text)] border-[var(--sev-critical-border)]",
  },
  high: {
    label: "高危",
    cls: "bg-[var(--sev-high-bg)] text-[var(--sev-high-text)] border-[var(--sev-high-border)]",
  },
  medium: {
    label: "中危",
    cls: "bg-[var(--sev-medium-bg)] text-[var(--sev-medium-text)] border-[var(--sev-medium-border)]",
  },
  low: {
    label: "低危",
    cls: "bg-[var(--sev-low-bg)] text-[var(--sev-low-text)] border-[var(--sev-low-border)]",
  },
  info: {
    label: "信息",
    cls: "bg-[var(--bg-pill-hover)] text-[var(--text-secondary)] border-[var(--border-subtle)]",
  },
};

export const AssetGraphModal: React.FC<AssetGraphModalProps> = ({
  open,
  workspace,
  onClose,
  onJumpToRun,
  onLaunchWithTarget,
  onStatusToast,
  onAssetGraphChanged,
}) => {
  const [data, setData] = useState<AssetGraphViewDto | null>(null);
  const [loading, setLoading] = useState(false);
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [searchQuery, setSearchQuery] = useState("");
  const [statusFilter, setStatusFilter] = useState<string>("all");
  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});

  // Manual add / import states
  const [showAddForm, setShowAddForm] = useState(false);
  const [newAssetType, setNewAssetType] = useState<AssetType>("site");
  const [newAssetName, setNewAssetName] = useState("");
  const [newAssetSecondary, setNewAssetSecondary] = useState("");

  const [showImportPanel, setShowImportPanel] = useState(false);
  const [importFormat, setImportFormat] = useState<"scope_txt" | "httpx" | "burp_xml" | "har">("scope_txt");
  const [importContent, setImportContent] = useState("");
  const [importing, setImporting] = useState(false);

  // Right pane manual edit states
  const [editName, setEditName] = useState("");
  const [editStatus, setEditStatus] = useState<AssetTestStatus>("untested");
  const [editMeta, setEditMeta] = useState("{}");
  const [savingNode, setSavingNode] = useState(false);

  // Traffic pair viewer
  const [activeTrafficPair, setActiveTrafficPair] = useState<TrafficPairDto | null>(null);
  const [loadingTraffic, setLoadingTraffic] = useState(false);

  const loadGraph = useCallback(async () => {
    setLoading(true);
    try {
      const view = await assetGraphGet(workspace.path);
      setData(view);
      if (view.nodes.length > 0 && !selectedNodeId) {
        setSelectedNodeId(view.nodes[0].id);
      }
    } catch (e) {
      onStatusToast(`加载资产母图失败: ${String(e)}`);
    } finally {
      setLoading(false);
    }
  }, [workspace.path, selectedNodeId, onStatusToast]);

  useEffect(() => {
    if (!open) return;
    void loadGraph();
  }, [open, loadGraph]);

  useEffect(() => {
    if (!open) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        unlisten = await listen<{ project_id?: string }>(
          "handler://asset-graph-updated",
          (ev) => {
            if (disposed) return;
            if (!ev.payload?.project_id || ev.payload.project_id === workspace.slug) {
              void loadGraph();
            }
          },
        );
      } catch {
        // non-Tauri preview
      }
    })();
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [open, workspace.slug, loadGraph]);

  const selectedNode = useMemo<AssetNodeRecord | null>(() => {
    if (!data || !selectedNodeId) return null;
    return data.nodes.find((n) => n.id === selectedNodeId) ?? null;
  }, [data, selectedNodeId]);

  useEffect(() => {
    if (!selectedNode) return;
    setEditName(selectedNode.display_name);
    setEditStatus(selectedNode.test_status);
    setEditMeta(selectedNode.metadata_json || "{}");
    setActiveTrafficPair(null);
  }, [selectedNode]);

  const anchorsByAsset = useMemo(() => {
    const map = new Map<string, AssetAnchorRecord[]>();
    for (const a of data?.anchors ?? []) {
      const list = map.get(a.asset_id) ?? [];
      list.push(a);
      map.set(a.asset_id, list);
    }
    return map;
  }, [data]);

  const trafficByAsset = useMemo(() => {
    const map = new Map<string, TrafficEvidenceRecord[]>();
    for (const t of data?.traffic ?? []) {
      if (!t.asset_id) continue;
      const list = map.get(t.asset_id) ?? [];
      list.push(t);
      map.set(t.asset_id, list);
    }
    return map;
  }, [data]);

  const filteredNodes = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return (data?.nodes ?? []).filter((n) => {
      if (statusFilter !== "all" && n.test_status !== statusFilter) return false;
      if (!q) return true;
      return (
        n.display_name.toLowerCase().includes(q) ||
        n.canonical_key.toLowerCase().includes(q) ||
        n.metadata_json.toLowerCase().includes(q)
      );
    });
  }, [data, searchQuery, statusFilter]);

  const childrenMap = useMemo(() => {
    const map = new Map<string, AssetNodeRecord[]>();
    const ids = new Set(filteredNodes.map((n) => n.id));
    for (const n of filteredNodes) {
      const parentKey = n.parent_id && ids.has(n.parent_id) ? n.parent_id : "__root__";
      const arr = map.get(parentKey) ?? [];
      arr.push(n);
      map.set(parentKey, arr);
    }
    return map;
  }, [filteredNodes]);

  if (!open) return null;

  const handleAddNode = async () => {
    const name = newAssetName.trim();
    if (!name) return;
    try {
      const created = await assetNodeUpsert(workspace.path, {
        asset_type: newAssetType,
        display_name: name,
        secondary: newAssetSecondary.trim() || null,
        parent_id: selectedNode?.id ?? null,
        manual_override: true,
      });
      setNewAssetName("");
      setNewAssetSecondary("");
      setShowAddForm(false);
      setSelectedNodeId(created.id);
      await loadGraph();
      onAssetGraphChanged?.();
      onStatusToast(`已新增资产节点: ${created.display_name}`);
    } catch (e) {
      onStatusToast(`新增资产失败: ${String(e)}`);
    }
  };

  const handleSaveManualEdit = async () => {
    if (!selectedNode) return;
    setSavingNode(true);
    try {
      await assetNodeUpdateManual(workspace.path, {
        asset_id: selectedNode.id,
        display_name: editName.trim() || selectedNode.display_name,
        test_status: editStatus,
        metadata_json: editMeta,
        manual_override: true,
      });
      await loadGraph();
      onAssetGraphChanged?.();
      onStatusToast("已保存人工修正（manual_override 已锁定，自动扫描不覆写）");
    } catch (e) {
      onStatusToast(`保存节点失败: ${String(e)}`);
    } finally {
      setSavingNode(false);
    }
  };

  const handleDeleteSelected = async () => {
    if (!selectedNode) return;
    try {
      await assetNodeDelete(workspace.path, selectedNode.id);
      setSelectedNodeId(null);
      await loadGraph();
      onAssetGraphChanged?.();
      onStatusToast("已删除资产节点");
    } catch (e) {
      onStatusToast(`删除节点失败: ${String(e)}`);
    }
  };

  const handleImport = async () => {
    if (!importContent.trim()) return;
    setImporting(true);
    try {
      const res = await assetImportBatch(workspace.path, importFormat, importContent);
      setImportContent("");
      setShowImportPanel(false);
      await loadGraph();
      onAssetGraphChanged?.();
      onStatusToast(
        `导入完成：归并 ${res.nodes_upserted} 个资产节点，写入 ${res.traffic_inserted} 条流量证据`,
      );
    } catch (e) {
      onStatusToast(`批量导入失败: ${String(e)}`);
    } finally {
      setImporting(false);
    }
  };

  const handleImportFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const text = await file.text();
    setImportContent(text);
    const low = file.name.toLowerCase();
    if (low.endsWith(".xml")) setImportFormat("burp_xml");
    else if (low.endsWith(".har")) setImportFormat("har");
    else if (low.endsWith(".jsonl") || low.endsWith(".json")) setImportFormat("httpx");
    else setImportFormat("scope_txt");
    e.target.value = "";
  };

  const handleSelectTraffic = async (item: TrafficEvidenceRecord) => {
    setLoadingTraffic(true);
    try {
      const pair = await trafficReadPair(workspace.path, item.id);
      setActiveTrafficPair(pair);
    } catch (e) {
      onStatusToast(`读取流量快照失败: ${String(e)}`);
    } finally {
      setLoadingTraffic(false);
    }
  };

  const handleOverrideSeverity = async (anchorId: string, sev: VulnSeverity) => {
    try {
      await assetAnchorOverrideSeverity(workspace.path, anchorId, sev);
      await loadGraph();
      onAssetGraphChanged?.();
      onStatusToast(`已手动调整漏洞等级为 ${SEVERITY_BADGE[sev]?.label ?? sev}`);
    } catch (e) {
      onStatusToast(`修改等级失败: ${String(e)}`);
    }
  };

  const renderTree = (parentKey: string, depth: number): React.ReactNode => {
    const items = childrenMap.get(parentKey) ?? [];
    return items.map((node) => {
      const kids = childrenMap.get(node.id) ?? [];
      const expanded = expandedIds[node.id] ?? depth < 2;
      const selected = node.id === selectedNodeId;
      const nodeAnchors = anchorsByAsset.get(node.id) ?? [];
      const vulnCount = nodeAnchors.filter(
        (a) => a.relation === "vuln_confirmed" || a.relation === "vuln_verify",
      ).length;
      const st = TEST_STATUS_LABELS[node.test_status] ?? TEST_STATUS_LABELS.untested;

      return (
        <div key={node.id}>
          <div
            onClick={() => setSelectedNodeId(node.id)}
            style={{ paddingLeft: `${depth * 14 + 8}px` }}
            className={`flex items-center gap-1.5 py-1.5 pr-2 rounded-xl cursor-pointer text-[11px] transition ${
              selected
                ? "bg-[var(--accent-primary)]/18 text-[var(--text-primary)] font-medium"
                : "text-[var(--text-secondary)] hover:bg-[var(--bg-canvas)]"
            }`}
          >
            {kids.length > 0 ? (
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  setExpandedIds((prev) => ({ ...prev, [node.id]: !expanded }));
                }}
                className="p-0.5 text-[var(--text-muted)]"
              >
                {expanded ? (
                  <ChevronDown className="w-3 h-3" />
                ) : (
                  <ChevronRight className="w-3 h-3" />
                )}
              </button>
            ) : (
              <span className="w-4 shrink-0" />
            )}
            <span className="px-1.5 py-0.5 rounded bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[9px] text-[var(--text-muted)] shrink-0">
              {ASSET_TYPE_LABELS[node.asset_type] ?? node.asset_type}
            </span>
            <span className="truncate flex-1 font-mono">{node.display_name}</span>
            {vulnCount > 0 && (
              <span className="px-1.5 py-0.5 rounded-full bg-rose-500/20 text-rose-300 border border-rose-500/40 text-[9px] font-mono shrink-0">
                {vulnCount} 洞
              </span>
            )}
            <span className={`px-1.5 py-0.5 rounded-full border text-[9px] shrink-0 ${st.cls}`}>
              {st.label}
            </span>
          </div>
          {kids.length > 0 && expanded && renderTree(node.id, depth + 1)}
        </div>
      );
    });
  };

  const summary = data?.summary;
  const selectedAnchors = selectedNode ? anchorsByAsset.get(selectedNode.id) ?? [] : [];
  const selectedTraffic = selectedNode
    ? trafficByAsset.get(selectedNode.id) ?? (data?.traffic ?? []).slice(0, 20)
    : data?.traffic ?? [];

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 backdrop-blur-xs p-4">
      <div className="w-full max-w-[1440px] h-[90vh] rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl flex flex-col overflow-hidden">
        {/* Top Header */}
        <div className="px-5 py-3 border-b border-[var(--border-subtle)] flex items-center justify-between gap-3 shrink-0">
          <div className="flex items-center gap-3 min-w-0">
            <Network className="w-4 h-4 text-emerald-400 shrink-0" />
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <h2 className="text-sm font-semibold text-[var(--text-primary)] truncate">
                  全局态势图工作台 · {workspace.display_name || workspace.slug}
                </h2>
                <span className="px-2 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-emerald-300 text-[10px] font-mono uppercase">
                  {data?.project_mode || workspace.project_mode || "pentest"}
                </span>
              </div>
              <p className="text-[11px] text-[var(--text-muted)]">
                跨对话共享项目资产母图 · JEV 核验漏洞自动晋升 · 人工修正锁定保护 (`manual_override`)
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            {summary && (
              <div className="hidden lg:flex items-center gap-1.5 text-[10px] font-mono">
                <span className="px-2.5 py-0.5 rounded-full bg-[var(--sev-critical-bg)] text-[var(--sev-critical-text)] border border-[var(--sev-critical-border)]">
                  严重 {summary.critical_count}
                </span>
                <span className="px-2.5 py-0.5 rounded-full bg-[var(--sev-high-bg)] text-[var(--sev-high-text)] border border-[var(--sev-high-border)]">
                  高危 {summary.high_count}
                </span>
                <span className="px-2.5 py-0.5 rounded-full bg-[var(--sev-medium-bg)] text-[var(--sev-medium-text)] border border-[var(--sev-medium-border)]">
                  中危 {summary.medium_count}
                </span>
                <span className="px-2.5 py-0.5 rounded-full bg-[var(--sev-low-bg)] text-[var(--sev-low-text)] border border-[var(--sev-low-border)]">
                  低危 {summary.low_count}
                </span>
                <span className="px-2.5 py-0.5 rounded-full bg-[var(--bg-pill-hover)] text-[var(--text-secondary)] border border-[var(--border-subtle)]">
                  覆盖率 {summary.coverage_pct.toFixed(0)}%
                </span>
              </div>
            )}
            <button
              type="button"
              onClick={() => setShowAddForm((v) => !v)}
              className="inline-flex items-center gap-1 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs text-[var(--text-primary)]"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>新增资产</span>
            </button>
            <button
              type="button"
              onClick={() => setShowImportPanel((v) => !v)}
              className="inline-flex items-center gap-1 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs text-[var(--text-primary)]"
            >
              <Import className="w-3.5 h-3.5" />
              <span>批量导入</span>
            </button>
            <button
              type="button"
              onClick={() => void loadGraph()}
              className="p-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              title="刷新母图"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
            </button>
            <button
              type="button"
              onClick={onClose}
              className="p-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Optional Add / Import Drawer Bars */}
        {showAddForm && (
          <div className="px-5 py-2.5 bg-[var(--bg-card)] border-b border-[var(--border-subtle)] flex flex-wrap items-center gap-2 text-xs">
            <CapsuleSelect
              size="sm"
              value={newAssetType}
              onChange={(v) => setNewAssetType(v as AssetType)}
              options={Object.entries(ASSET_TYPE_LABELS).map(([k, lbl]) => ({
                value: k,
                label: `${lbl} (${k})`,
              }))}
            />
            <input
              value={newAssetName}
              onChange={(e) => setNewAssetName(e.target.value)}
              placeholder="资产标识（如 https://api.example.com 或 /api/v1/users）"
              className="flex-1 min-w-[220px] px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] font-mono outline-none"
            />
            <input
              value={newAssetSecondary}
              onChange={(e) => setNewAssetSecondary(e.target.value)}
              placeholder="附加字段（可选，如 Method / 指纹 / 参数名）"
              className="w-56 px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] font-mono outline-none"
            />
            <button
              type="button"
              onClick={() => void handleAddNode()}
              className="px-3.5 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold"
            >
              确认新增
            </button>
          </div>
        )}

        {showImportPanel && (
          <div className="px-5 py-3 bg-[var(--bg-card)] border-b border-[var(--border-subtle)] space-y-2 text-xs">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <span className="font-medium text-[var(--text-primary)]">导入格式：</span>
                {(
                  [
                    ["scope_txt", "scope.txt 域名/URL列表"],
                    ["httpx", "httpx JSONL"],
                    ["burp_xml", "Burp XML"],
                    ["har", "HAR 1.2 JSON"],
                  ] as const
                ).map(([fmt, lbl]) => (
                  <button
                    key={fmt}
                    type="button"
                    onClick={() => setImportFormat(fmt)}
                    className={`px-2.5 py-1 rounded-full border text-[11px] transition ${
                      importFormat === fmt
                        ? "bg-[var(--accent-primary)]/20 border-[var(--accent-primary)] text-[var(--text-primary)]"
                        : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)]"
                    }`}
                  >
                    {lbl}
                  </button>
                ))}
              </div>
              <label className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] cursor-pointer hover:border-[var(--border-strong)]">
                <Upload className="w-3 h-3" />
                <span>选择本地文件</span>
                <input
                  type="file"
                  accept=".txt,.jsonl,.json,.xml,.har"
                  className="hidden"
                  onChange={(e) => void handleImportFile(e)}
                />
              </label>
            </div>
            <textarea
              rows={4}
              value={importContent}
              onChange={(e) => setImportContent(e.target.value)}
              placeholder="粘贴 scope.txt / httpx JSONL / Burp XML / HAR 内容，或点击右上角选择本地文件..."
              className="w-full px-3 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11px] text-[var(--text-primary)] outline-none"
            />
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setShowImportPanel(false)}
                className="px-3 py-1 rounded-full border border-[var(--border-subtle)] text-[var(--text-secondary)]"
              >
                取消
              </button>
              <button
                type="button"
                disabled={importing || !importContent.trim()}
                onClick={() => void handleImport()}
                className="px-4 py-1 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold disabled:opacity-45"
              >
                {importing ? "导入中..." : "开始归并导入"}
              </button>
            </div>
          </div>
        )}

        {/* 3-Column Workbench Body */}
        <div className="flex-1 min-h-0 grid grid-cols-12 divide-x divide-[var(--border-subtle)]">
          {/* Left Pane: Asset Hierarchy Tree & Filter */}
          <div className="col-span-3 flex flex-col min-h-0 bg-[var(--bg-card)]/40">
            <div className="p-3 border-b border-[var(--border-subtle)] space-y-2">
              <input
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                placeholder="筛选域名 / 接口 / 指纹..."
                className="w-full px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
              />
              <div className="flex items-center gap-1 flex-wrap text-[10px]">
                <Filter className="w-3 h-3 text-[var(--text-muted)]" />
                {(
                  [
                    ["all", "全部"],
                    ["untested", "未测"],
                    ["in_progress", "进行中"],
                    ["tested", "已测"],
                    ["out_of_scope", "越界"],
                  ] as const
                ).map(([val, lbl]) => (
                  <button
                    key={val}
                    type="button"
                    onClick={() => setStatusFilter(val)}
                    className={`px-2 py-0.5 rounded-full border transition ${
                      statusFilter === val
                        ? "bg-[var(--accent-primary)]/20 border-[var(--accent-primary)] text-[var(--text-primary)]"
                        : "border-[var(--border-subtle)] text-[var(--text-muted)]"
                    }`}
                  >
                    {lbl}
                  </button>
                ))}
              </div>
            </div>
            <div className="flex-1 overflow-y-auto p-2 space-y-0.5">
              {filteredNodes.length === 0 ? (
                <div className="py-10 text-center text-xs text-[var(--text-muted)] space-y-1">
                  <Globe className="w-6 h-6 mx-auto opacity-40" />
                  <p>暂无资产节点</p>
                  <p className="text-[11px]">点击上方「新增资产」或「批量导入」快速构建项目母图</p>
                </div>
              ) : (
                renderTree("__root__", 0)
              )}
            </div>
          </div>

          {/* Center Pane: Interactive Asset & Vulnerability Topology Canvas */}
          <div className="col-span-5 flex flex-col min-h-0 bg-[var(--bg-canvas)]/50">
            <div className="px-4 py-2.5 border-b border-[var(--border-subtle)] flex items-center justify-between text-xs">
              <span className="font-medium text-[var(--text-primary)] flex items-center gap-1.5">
                <Layers className="w-3.5 h-3.5 text-sky-400" />
                <span>资产与漏洞拓扑画布 ({filteredNodes.length} 节点)</span>
              </span>
              {selectedNode && onLaunchWithTarget && (
                <button
                  type="button"
                  onClick={() => {
                    onLaunchWithTarget(selectedNode.display_name);
                    onClose();
                  }}
                  className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-emerald-500/20 border border-emerald-500/45 text-emerald-300 hover:bg-emerald-500/30 text-[11px] font-medium transition"
                >
                  <Crosshair className="w-3 h-3" />
                  <span>以此资产为靶标发起新对话</span>
                </button>
              )}
            </div>
            <div className="flex-1 overflow-y-auto p-4">
              {filteredNodes.length === 0 ? (
                <div className="h-full flex flex-col items-center justify-center text-xs text-[var(--text-muted)] gap-2">
                  <Network className="w-10 h-10 opacity-30" />
                  <span>等待资产导入或 Agent 测绘上报...</span>
                </div>
              ) : (
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                  {filteredNodes.map((node) => {
                    const isSel = node.id === selectedNodeId;
                    const anchors = anchorsByAsset.get(node.id) ?? [];
                    const vulns = anchors.filter(
                      (a) => a.relation === "vuln_confirmed" || a.relation === "vuln_verify",
                    );
                    const st = TEST_STATUS_LABELS[node.test_status] ?? TEST_STATUS_LABELS.untested;
                    return (
                      <div
                        key={node.id}
                        onClick={() => setSelectedNodeId(node.id)}
                        className={`p-3 rounded-2xl border cursor-pointer transition space-y-2 ${
                          isSel
                            ? "bg-[var(--accent-primary)]/12 border-[var(--accent-primary)] shadow-md"
                            : "bg-[var(--bg-card)] border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                        }`}
                      >
                        <div className="flex items-center justify-between gap-1.5">
                          <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] text-[var(--text-secondary)]">
                            {ASSET_TYPE_LABELS[node.asset_type] ?? node.asset_type}
                          </span>
                          <div className="flex items-center gap-1">
                            {node.manual_override && (
                              <span
                                className="px-1.5 py-0.5 rounded-full bg-amber-500/15 text-amber-300 border border-amber-500/35 text-[9px]"
                                title="人工覆写已锁定"
                              >
                                人工锁定
                              </span>
                            )}
                            <span className={`px-1.5 py-0.5 rounded-full border text-[9px] ${st.cls}`}>
                              {st.label}
                            </span>
                          </div>
                        </div>
                        <div className="font-mono text-xs text-[var(--text-primary)] break-all font-medium">
                          {node.display_name}
                        </div>
                        {vulns.length > 0 && (
                          <div className="flex flex-wrap gap-1 pt-1">
                            {vulns.map((v) => {
                              const sb = SEVERITY_BADGE[v.severity || "info"] ?? SEVERITY_BADGE.info;
                              return (
                                <span
                                  key={v.id}
                                  className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full border text-[10px] ${sb.cls}`}
                                >
                                  <ShieldAlert className="w-2.5 h-2.5" />
                                  <span>
                                    {sb.label} · {v.vuln_title || v.relation}
                                  </span>
                                </span>
                              );
                            })}
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </div>

          {/* Right Pane: Manual Edit + HTTP Traffic Timeline + Sub-Run Anchors */}
          <div className="col-span-4 flex flex-col min-h-0 overflow-y-auto p-4 space-y-4 bg-[var(--bg-card)]/30 text-xs">
            {selectedNode ? (
              <>
                <div className="p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2.5">
                  <div className="flex items-center justify-between">
                    <span className="font-semibold text-[var(--text-primary)]">
                      节点详情与人工覆写
                    </span>
                    <button
                      type="button"
                      onClick={() => void handleDeleteSelected()}
                      className="p-1 rounded-full text-[var(--text-muted)] hover:text-rose-400"
                      title="删除节点"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>

                  <div className="space-y-1">
                    <label className="text-[11px] text-[var(--text-muted)]">显示名称</label>
                    <input
                      value={editName}
                      onChange={(e) => setEditName(e.target.value)}
                      className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11px] text-[var(--text-primary)] outline-none"
                    />
                  </div>

                  <div className="space-y-1">
                    <label className="text-[11px] text-[var(--text-muted)]">测试状态</label>
                    <CapsuleSelect
                      size="xs"
                      className="w-full"
                      value={editStatus}
                      onChange={(v) => setEditStatus(v as AssetTestStatus)}
                      options={[
                        { value: "untested", label: "未测 (untested)" },
                        { value: "in_progress", label: "进行中 (in_progress)" },
                        { value: "tested", label: "已测 (tested)" },
                        { value: "out_of_scope", label: "越界屏蔽 (out_of_scope)" },
                      ]}
                    />
                  </div>

                  <div className="space-y-1">
                    <label className="text-[11px] text-[var(--text-muted)]">
                      元数据 / 指纹 / 备注 (JSON)
                    </label>
                    <textarea
                      rows={3}
                      value={editMeta}
                      onChange={(e) => setEditMeta(e.target.value)}
                      className="w-full px-3 py-1.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11px] text-[var(--text-primary)] outline-none"
                    />
                  </div>

                  <div className="flex items-center justify-between pt-1">
                    <span className="text-[10px] font-mono text-[var(--text-muted)] truncate max-w-[180px]">
                      key: {selectedNode.canonical_key}
                    </span>
                    <button
                      type="button"
                      disabled={savingNode}
                      onClick={() => void handleSaveManualEdit()}
                      className="inline-flex items-center gap-1 px-3 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-semibold text-[11px]"
                    >
                      <Save className="w-3 h-3" />
                      <span>{savingNode ? "保存中..." : "保存并锁定"}</span>
                    </button>
                  </div>
                </div>

                {/* Linked Sub-Conversation Runs & Anchors */}
                <div className="p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2">
                  <div className="font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
                    <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400" />
                    <span>子对话动机图锚点与漏洞 ({selectedAnchors.length})</span>
                  </div>
                  {selectedAnchors.length === 0 ? (
                    <p className="text-[11px] text-[var(--text-muted)]">
                      尚无子对话触达或 JEV 确认锚点。
                    </p>
                  ) : (
                    <div className="space-y-1.5">
                      {selectedAnchors.map((a) => (
                        <div
                          key={a.id}
                          className="p-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between gap-2"
                        >
                          <div className="min-w-0">
                            <div className="text-[11px] font-medium text-[var(--text-primary)] truncate">
                              {a.vuln_title || a.relation}
                            </div>
                            <div className="text-[10px] font-mono text-[var(--text-muted)] truncate">
                              run: {a.run_id} · node: {a.graph_node_id}
                            </div>
                          </div>
                          <div className="flex items-center gap-1 shrink-0">
                            {(a.relation === "vuln_confirmed" || a.relation === "vuln_verify") && (
                              <CapsuleSelect
                                size="xs"
                                value={a.severity || "medium"}
                                onChange={(v) =>
                                  void handleOverrideSeverity(a.id, v as VulnSeverity)
                                }
                                options={[
                                  { value: "critical", label: "严重" },
                                  { value: "high", label: "高危" },
                                  { value: "medium", label: "中危" },
                                  { value: "low", label: "低危" },
                                  { value: "info", label: "信息" },
                                ]}
                              />
                            )}
                            <button
                              type="button"
                              onClick={() => {
                                onJumpToRun(a.run_id);
                                onClose();
                              }}
                              className="inline-flex items-center gap-0.5 px-2 py-0.5 rounded-full bg-sky-500/15 text-sky-300 border border-sky-500/35 text-[10px]"
                            >
                              <span>跳转动机图</span>
                              <ExternalLink className="w-2.5 h-2.5" />
                            </button>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              </>
            ) : (
              <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-muted)] text-center">
                点击左侧或中间资产节点查看详情与编辑
              </div>
            )}

            {/* HTTP Traffic & Evidence Timeline (ARTEX traffic.png style) */}
            <div className="p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2">
              <div className="font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
                <Activity className="w-3.5 h-3.5 text-amber-400" />
                <span>HTTP 流量与证据时间线 ({selectedTraffic.length})</span>
              </div>
              {selectedTraffic.length === 0 ? (
                <p className="text-[11px] text-[var(--text-muted)]">
                  暂无关联流量；可通过 Burp XML / HAR 批量导入或 Agent 实测自动沉淀。
                </p>
              ) : (
                <div className="space-y-1 max-h-44 overflow-y-auto">
                  {selectedTraffic.map((trf) => (
                    <button
                      key={trf.id}
                      type="button"
                      onClick={() => void handleSelectTraffic(trf)}
                      className={`w-full text-left px-2.5 py-1.5 rounded-xl border font-mono text-[10px] flex items-center gap-2 transition ${
                        activeTrafficPair?.id === trf.id
                          ? "bg-[var(--accent-primary)]/15 border-[var(--accent-primary)]"
                          : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                      }`}
                    >
                      <span className="px-1.5 py-0.5 rounded bg-sky-500/20 text-sky-300 shrink-0">
                        {trf.method}
                      </span>
                      <span className="truncate flex-1 text-[var(--text-primary)]">{trf.url}</span>
                      <span className="text-emerald-300 shrink-0">{trf.status_code ?? "-"}</span>
                    </button>
                  ))}
                </div>
              )}

              {loadingTraffic && (
                <div className="text-[11px] text-[var(--text-muted)]">正在读取原始流量快照...</div>
              )}

              {activeTrafficPair && (
                <div className="space-y-2 pt-2 border-t border-[var(--border-subtle)]">
                  <div className="text-[10px] font-mono text-[var(--text-muted)] flex items-center justify-between">
                    <span>SHA-256: {activeTrafficPair.sha256.slice(0, 16)}...</span>
                    <span>来源: {activeTrafficPair.source}</span>
                  </div>
                  <div className="grid grid-cols-1 gap-2">
                    <div>
                      <div className="text-[10px] font-semibold text-sky-300 mb-1">Request</div>
                      <pre className="p-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] font-mono max-h-36 overflow-auto whitespace-pre-wrap break-all">
                        {activeTrafficPair.request_raw || "(empty)"}
                      </pre>
                    </div>
                    <div>
                      <div className="text-[10px] font-semibold text-emerald-300 mb-1">Response</div>
                      <pre className="p-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] font-mono max-h-36 overflow-auto whitespace-pre-wrap break-all">
                        {activeTrafficPair.response_raw || "(empty)"}
                      </pre>
                    </div>
                  </div>
                </div>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
