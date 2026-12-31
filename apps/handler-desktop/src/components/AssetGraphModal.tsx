import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { listen } from "@tauri-apps/api/event";
import {
  Import,
  Network,
  Plus,
  RefreshCw,
  Upload,
  X,
} from "lucide-react";
import {
  assetAnchorHumanVerify,
  assetAnchorOverrideSeverity,
  assetGraphGet,
  assetGraphGetAll,
  assetImportBatch,
  assetNodeDelete,
  assetNodeUpdateManual,
  assetNodeUpsert,
  generateSrcReport,
  honeypotAction,
  setAssetManualOverride,
  trafficReadPair,
  updateAssetBusinessTier,
} from "../api/bridge";
import { CapsuleSelect } from "./CapsuleSelect";
import type {
  AssetGraphViewDto,
  AssetTestStatus,
  AssetType,
  BusinessTier,
  GeneratedSrcReportDto,
  HoneypotActionKind,
  TrafficEvidenceRecord,
  TrafficPairDto,
  VulnSeverity,
  WorkspaceSummaryDto,
} from "../types/handler";
import {
  ASSET_TYPE_LABELS,
  SEVERITY_META,
  buildEnrichedGraph,
  buildFallbackSrcReport,
  type ExtendedStatusFilter,
  type SeverityFilterKey,
} from "./asset-graph/graphHelpers";
import { AssetTreeSidebar } from "./asset-graph/AssetTreeSidebar";
import { ForceGraphCanvas } from "./asset-graph/ForceGraphCanvas";
import { AssetInspectorPane } from "./asset-graph/AssetInspectorPane";
import { SrcReportDrawer } from "./asset-graph/SrcReportDrawer";
import {
  UNIFIED_ASSET_META,
  UNIFIED_ASSET_ORDER,
  UNIFIED_STATUS_RINGS,
  mapAssetNodeToBucket,
  mapAssetNodeToPrimaryTab,
  type UnifiedAssetBucket,
} from "./asset-graph/assetSync";

export interface AssetGraphModalProps {
  open: boolean;
  embedded?: boolean;
  allEnterprises?: boolean;
  initialFocusedNodeId?: string | null;
  companiesCount?: number;
  workspace: WorkspaceSummaryDto;
  onClose: () => void;
  onJumpToRun: (runId: string) => void;
  onLaunchWithTarget?: (target: string) => void;
  onStatusToast: (msg: string) => void;
  onAssetGraphChanged?: () => void;
}

const LEFT_MIN_W = 220;
const LEFT_MAX_W = 420;
const RIGHT_MIN_W = 320;
const RIGHT_MAX_W = 520;

export const AssetGraphModal: React.FC<AssetGraphModalProps> = ({
  open,
  embedded = false,
  allEnterprises = false,
  initialFocusedNodeId = null,
  companiesCount = 0,
  workspace,
  onClose,
  onJumpToRun,
  onLaunchWithTarget,
  onStatusToast,
  onAssetGraphChanged,
}) => {
  const [data, setData] = useState<AssetGraphViewDto | null>(null);
  const [loading, setLoading] = useState(false);
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(initialFocusedNodeId);

  // Smooth canvas focus request triggered when clicking left tree nodes
  const [focusRequestSeq, setFocusRequestSeq] = useState(0);
  const [focusTargetNodeId, setFocusTargetNodeId] = useState<string | null>(null);

  // Filters
  const [searchQuery, setSearchQuery] = useState("");
  const [statusFilter, setStatusFilter] = useState<ExtendedStatusFilter>("all");
  const [activeTypeFilter, setActiveTypeFilter] = useState<UnifiedAssetBucket | null>(null);
  const [activeSeverities, setActiveSeverities] = useState<Set<SeverityFilterKey>>(new Set());
  const [filterPendingVerify, setFilterPendingVerify] = useState(false);

  // 3-Pane Collapsible & Resizable State (both sidebars default collapsed when embedded)
  const [leftWidth, setLeftWidth] = useState(280);
  const [rightWidth, setRightWidth] = useState(392);
  const [leftCollapsed, setLeftCollapsed] = useState(embedded);
  const [rightCollapsed, setRightCollapsed] = useState(embedded);
  const [resizingSide, setResizingSide] = useState<"left" | "right" | null>(null);
  const resizeOriginRef = useRef<{ startX: number; startW: number }>({ startX: 0, startW: 0 });

  // Add / Import Drawer States
  const [showAddForm, setShowAddForm] = useState(false);
  const [newAssetType, setNewAssetType] = useState<AssetType>("site");
  const [newAssetName, setNewAssetName] = useState("");
  const [newAssetSecondary, setNewAssetSecondary] = useState("");
  const [newAssetTier, setNewAssetTier] = useState<BusinessTier>("L2");

  const [showImportPanel, setShowImportPanel] = useState(false);
  const [importFormat, setImportFormat] = useState<"scope_txt" | "httpx" | "burp_xml" | "har">(
    "scope_txt",
  );
  const [importContent, setImportContent] = useState("");
  const [importing, setImporting] = useState(false);

  // Inspector operation states
  const [savingNode, setSavingNode] = useState(false);
  const [togglingLock, setTogglingLock] = useState(false);
  const [generatingReport, setGeneratingReport] = useState(false);
  const [generatedReport, setGeneratedReport] = useState<GeneratedSrcReportDto | null>(null);

  // Traffic reader states
  const [activeTrafficPair, setActiveTrafficPair] = useState<TrafficPairDto | null>(null);
  const [loadingTraffic, setLoadingTraffic] = useState(false);

  const loadGraph = useCallback(async () => {
    setLoading(true);
    try {
      const view = allEnterprises
        ? await assetGraphGetAll("pentest")
        : await assetGraphGet(workspace.path);
      setData(view);
      setSelectedNodeId((prev) => {
        if (prev && view.nodes.some((n) => n.id === prev)) return prev;
        return view.nodes[0]?.id ?? null;
      });
    } catch (e) {
      onStatusToast(`加载资产母图失败: ${String(e)}`);
    } finally {
      setLoading(false);
    }
  }, [allEnterprises, workspace.path, onStatusToast]);

  useEffect(() => {
    if (!open) return;
    void loadGraph();
  }, [open, loadGraph]);

  // Honor external focus request (e.g. clicking "定位节点 ↗" from 资产 or 发现)
  useEffect(() => {
    if (!initialFocusedNodeId) return;
    setSelectedNodeId(initialFocusedNodeId);
    setFocusTargetNodeId(initialFocusedNodeId);
    setFocusRequestSeq((s) => s + 1);
  }, [initialFocusedNodeId]);

  // Listen for live Tauri asset-graph & L3 honeypot security alerts
  useEffect(() => {
    if (!open) return;
    let disposed = false;
    let unlistenGraph: (() => void) | undefined;
    let unlistenAlert: (() => void) | undefined;

    void (async () => {
      try {
        const ug = await listen<{ project_id?: string }>(
          "handler://asset-graph-updated",
          (ev) => {
            if (disposed) return;
            if (!ev.payload?.project_id || ev.payload.project_id === workspace.slug) {
              void loadGraph();
            }
          },
        );
        if (disposed) ug();
        else unlistenGraph = ug;
        const ua = await listen<{ layer?: string; workspace_path?: string }>(
          "handler://security-alert",
          (ev) => {
            if (disposed) return;
            if (
              ev.payload?.layer === "L3_HONEYPOT" &&
              (!ev.payload.workspace_path || ev.payload.workspace_path === workspace.path)
            ) {
              void loadGraph();
            }
          },
        );
        if (disposed) ua();
        else unlistenAlert = ua;
      } catch {
        // non-Tauri browser preview
      }
    })();

    return () => {
      disposed = true;
      unlistenGraph?.();
      unlistenAlert?.();
    };
  }, [open, workspace.slug, workspace.path, loadGraph]);

  // Escape key closes report drawer first, otherwise closes modal (modal mode only)
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (generatedReport) {
          setGeneratedReport(null);
        } else if (!embedded) {
          onClose();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, embedded, generatedReport, onClose]);

  // Drag-resize handlers for left & right sidebars
  useEffect(() => {
    if (!resizingSide) return;
    document.body.classList.add("is-resizing-panel");

    const onMouseMove = (e: MouseEvent) => {
      const dx = e.clientX - resizeOriginRef.current.startX;
      if (resizingSide === "left") {
        const next = Math.min(LEFT_MAX_W, Math.max(LEFT_MIN_W, resizeOriginRef.current.startW + dx));
        setLeftWidth(next);
      } else {
        const next = Math.min(
          RIGHT_MAX_W,
          Math.max(RIGHT_MIN_W, resizeOriginRef.current.startW - dx),
        );
        setRightWidth(next);
      }
    };

    const onMouseUp = () => {
      setResizingSide(null);
      document.body.classList.remove("is-resizing-panel");
    };

    window.addEventListener("mousemove", onMouseMove);
    window.addEventListener("mouseup", onMouseUp);
    return () => {
      document.body.classList.remove("is-resizing-panel");
      window.removeEventListener("mousemove", onMouseMove);
      window.removeEventListener("mouseup", onMouseUp);
    };
  }, [resizingSide]);

  const startResize = (side: "left" | "right", e: React.MouseEvent) => {
    e.preventDefault();
    resizeOriginRef.current = {
      startX: e.clientX,
      startW: side === "left" ? leftWidth : rightWidth,
    };
    setResizingSide(side);
  };

  // Enrich full graph
  const fullGraph = useMemo(() => {
    return buildEnrichedGraph(
      data?.nodes ?? [],
      data?.anchors ?? [],
      data?.traffic ?? [],
      data?.cross_asset_edges,
    );
  }, [data]);

  const honeypotCount = useMemo(
    () => fullGraph.enrichedNodes.filter((n) => n.suspectedHoneypot).length,
    [fullGraph.enrichedNodes],
  );

  // Unified 7-bucket counts for Image 4 floating legend (aligned with 资产 tabs)
  const legendTypeCounts = useMemo(() => {
    const counts: Record<UnifiedAssetBucket, number> = {
      company: companiesCount,
      root_domain: 0,
      ip: 0,
      subdomain: 0,
      app: 0,
      service: 0,
      endpoint: 0,
    };
    for (const item of fullGraph.enrichedNodes) {
      const bucket = mapAssetNodeToPrimaryTab(item.node);
      if (bucket) counts[bucket] += 1;
    }
    return counts;
  }, [fullGraph.enrichedNodes, companiesCount]);

  // Real-time search (domain / path / fingerprint / vuln / notes) + status + type + severity filters
  const filtered = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    const matchedIds = new Set<string>();

    const filteredEnriched = fullGraph.enrichedNodes.filter((item) => {
      if (activeTypeFilter && activeTypeFilter !== "company") {
        const b = mapAssetNodeToBucket(item.node);
        if (b !== activeTypeFilter) return false;
      }

      if (statusFilter === "suspected_honeypot") {
        if (!item.suspectedHoneypot) return false;
      } else if (statusFilter !== "all") {
        if (item.node.test_status !== statusFilter) return false;
      }

      if (activeSeverities.size > 0 || filterPendingVerify) {
        const hasMatchVuln = item.vulns.some((v) => {
          if (v.severity === "ignore") return false;
          if (filterPendingVerify && v.anchor.relation === "vuln_confirmed") {
            return false;
          }
          if (
            activeSeverities.size > 0 &&
            !activeSeverities.has(v.severity as SeverityFilterKey)
          ) {
            return false;
          }
          return true;
        });
        if (!hasMatchVuln) return false;
      }

      if (!q) return true;
      const haystack = [
        item.node.display_name,
        item.node.canonical_key,
        item.node.metadata_json,
        item.businessTier,
        ...item.meta.fingerprints,
        item.meta.notes,
        ...item.vulns.map((v) => v.title),
        ...item.vulns.map((v) => v.policyClauseMatched ?? ""),
      ]
        .join(" ")
        .toLowerCase();
      return haystack.includes(q);
    });

    for (const item of filteredEnriched) matchedIds.add(item.node.id);

    const filteredForceNodes = fullGraph.forceNodes.filter((n) => matchedIds.has(n.id));
    const filteredForceEdges = fullGraph.forceEdges.filter(
      (e) => matchedIds.has(e.source) && matchedIds.has(e.target),
    );

    return {
      enrichedNodes: filteredEnriched,
      forceNodes: filteredForceNodes,
      forceEdges: filteredForceEdges,
    };
  }, [fullGraph, searchQuery, statusFilter, activeTypeFilter, activeSeverities, filterPendingVerify]);

  const selectedEnriched = useMemo(() => {
    if (!selectedNodeId) return null;
    return fullGraph.enrichedById.get(selectedNodeId) ?? null;
  }, [fullGraph.enrichedById, selectedNodeId]);

  // Clear traffic pair preview when switching nodes
  useEffect(() => {
    setActiveTrafficPair(null);
  }, [selectedNodeId]);

  const handleSelectNode = useCallback((nodeId: string | null, centerOnCanvas = false) => {
    setSelectedNodeId(nodeId);
    if (nodeId && centerOnCanvas) {
      setFocusTargetNodeId(nodeId);
      setFocusRequestSeq((s) => s + 1);
    }
  }, []);

  const handleToggleSeverity = useCallback((sev: SeverityFilterKey) => {
    setActiveSeverities((prev) => {
      const next = new Set(prev);
      if (next.has(sev)) next.delete(sev);
      else next.add(sev);
      return next;
    });
  }, []);

  const handleAddNode = async () => {
    const name = newAssetName.trim();
    if (!name) return;
    try {
      const created = await assetNodeUpsert(workspace.path, {
        asset_type: newAssetType,
        display_name: name,
        secondary: newAssetSecondary.trim() || null,
        parent_id: selectedEnriched?.node.id ?? null,
        manual_override: true,
        business_tier: newAssetTier,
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

  const handleToggleManualOverride = async (assetId: string, nextLocked: boolean) => {
    setTogglingLock(true);
    try {
      try {
        await setAssetManualOverride(workspace.path, assetId, nextLocked);
      } catch {
        await assetNodeUpdateManual(workspace.path, {
          asset_id: assetId,
          manual_override: nextLocked,
        });
      }
      await loadGraph();
      onAssetGraphChanged?.();
      onStatusToast(
        nextLocked
          ? "已锁定节点（manual_override = 1，自动扫描与 Agent 不可覆写）"
          : "已解锁节点（manual_override = 0，恢复自动同步）",
      );
    } catch (e) {
      onStatusToast(`切换锁定状态失败: ${String(e)}`);
    } finally {
      setTogglingLock(false);
    }
  };

  const handleUpdateBusinessTier = async (assetId: string, tier: BusinessTier) => {
    try {
      try {
        await updateAssetBusinessTier(workspace.path, assetId, tier);
      } catch {
        await assetNodeUpdateManual(workspace.path, {
          asset_id: assetId,
          business_tier: tier,
        });
      }
      await loadGraph();
      onAssetGraphChanged?.();
      onStatusToast(`已更新业务重要等级为 ${tier}`);
    } catch (e) {
      onStatusToast(`更新业务等级失败: ${String(e)}`);
    }
  };

  const handleSaveNodeDetails = async (payload: {
    assetId: string;
    displayName: string;
    testStatus: AssetTestStatus;
    businessTier: BusinessTier;
    metadataJson: string;
    manualOverride: boolean;
  }) => {
    setSavingNode(true);
    try {
      await assetNodeUpdateManual(workspace.path, {
        asset_id: payload.assetId,
        display_name: payload.displayName,
        test_status: payload.testStatus,
        business_tier: payload.businessTier,
        metadata_json: payload.metadataJson,
        manual_override: payload.manualOverride,
      });
      await loadGraph();
      onAssetGraphChanged?.();
      onStatusToast("已保存资产属性修改");
    } catch (e) {
      onStatusToast(`保存节点失败: ${String(e)}`);
    } finally {
      setSavingNode(false);
    }
  };

  const handleDeleteNode = async (assetId: string) => {
    try {
      await assetNodeDelete(workspace.path, assetId);
      setSelectedNodeId(null);
      await loadGraph();
      onAssetGraphChanged?.();
      onStatusToast("已删除资产节点");
    } catch (e) {
      onStatusToast(`删除节点失败: ${String(e)}`);
    }
  };

  const handleOverrideSeverity = async (anchorId: string, sev: VulnSeverity) => {
    try {
      await assetAnchorOverrideSeverity(workspace.path, anchorId, sev);
      await loadGraph();
      onAssetGraphChanged?.();
      onStatusToast(`已手动调整漏洞等级为 ${SEVERITY_META[sev]?.label ?? sev}`);
    } catch (e) {
      onStatusToast(`修改等级失败: ${String(e)}`);
    }
  };

  const handleHumanVerifyAnchor = async (
    anchorId: string,
    decision: "confirm" | "reject",
  ) => {
    try {
      await assetAnchorHumanVerify(workspace.path, anchorId, decision);
      await loadGraph();
      onAssetGraphChanged?.();
      onStatusToast(
        decision === "confirm"
          ? "已标记为 Human Confirmed（人工确认）"
          : "已驳回并忽略该待复核发现",
      );
    } catch (e) {
      onStatusToast(`人工复核标记失败: ${String(e)}`);
    }
  };

  const handleHoneypotAction = async (assetId: string, action: HoneypotActionKind) => {
    try {
      await honeypotAction(workspace.path, assetId, action);
      await loadGraph();
      onAssetGraphChanged?.();
      onStatusToast(
        action === "confirm_skip"
          ? "已确认跳过该疑似蜜罐节点"
          : "已解除蜜罐熔断并允许强制继续探测",
      );
    } catch (e) {
      onStatusToast(`执行蜜罐处置失败: ${String(e)}`);
    }
  };

  const handleGenerateSrcReport = async (assetId: string, anchorId?: string | null) => {
    setGeneratingReport(true);
    try {
      const rep = await generateSrcReport(workspace.path, assetId, anchorId ?? null);
      setGeneratedReport(rep);
      onStatusToast(`已生成 SRC 标准报告: ${rep.report_path}`);
    } catch {
      const item = fullGraph.enrichedById.get(assetId);
      if (item) {
        const finding = item.vulns.find((v) => v.anchor.id === anchorId) ?? item.vulns[0] ?? null;
        const fallback = buildFallbackSrcReport(
          allEnterprises ? "全部企业" : workspace.display_name || workspace.slug,
          item,
          finding,
        );
        setGeneratedReport(fallback);
        onStatusToast("已生成本地 SRC 标准报告草稿（支持逐字段一键复制）");
      } else {
        onStatusToast("生成 SRC 报告失败：未找到资产节点");
      }
    } finally {
      setGeneratingReport(false);
    }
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

  // Consistent real vulnerability counts across ALL active (non-ignored) findings: confirmed + pending verify
  const liveSevStats = useMemo(() => {
    const totals = { critical: 0, high: 0, medium: 0, low: 0, confirmed: 0, verify: 0 };
    const bySevBreakdown: Record<
      "critical" | "high" | "medium" | "low",
      { confirmed: number; verify: number }
    > = {
      critical: { confirmed: 0, verify: 0 },
      high: { confirmed: 0, verify: 0 },
      medium: { confirmed: 0, verify: 0 },
      low: { confirmed: 0, verify: 0 },
    };
    for (const item of fullGraph.enrichedNodes) {
      for (const v of item.vulns) {
        if (v.severity === "ignore") continue;
        const isConfirmed = v.anchor.relation === "vuln_confirmed";
        if (isConfirmed) totals.confirmed += 1;
        else totals.verify += 1;
        if (v.severity === "critical" || v.severity === "high" || v.severity === "medium" || v.severity === "low") {
          totals[v.severity] += 1;
          if (isConfirmed) bySevBreakdown[v.severity].confirmed += 1;
          else bySevBreakdown[v.severity].verify += 1;
        }
      }
    }
    return { totals, bySevBreakdown };
  }, [fullGraph.enrichedNodes]);

  if (!open) return null;

  const summary = data?.summary;
  const inScopeTotal =
    summary?.total_in_scope ??
    fullGraph.enrichedNodes.filter((n) => n.node.test_status !== "out_of_scope").length;
  const testedTotal =
    summary?.tested_in_scope ??
    fullGraph.enrichedNodes.filter((n) => n.node.test_status === "tested").length;

  // Image 4 floating top-left legend card (100% color-aligned with 资产 & 发现)
  const floatingLegendCard = (
    <div className="w-[264px] rounded-2xl bg-[var(--bg-card)]/94 backdrop-blur-md border border-[var(--border-subtle)] shadow-xl p-3.5 space-y-3 text-xs">
      <div className="flex items-center justify-between gap-2">
        <div className="font-mono text-[11.5px] font-semibold text-[var(--text-primary)] tracking-tight">
          In scope {inScopeTotal} · Tested {testedTotal}
        </div>
        <button
          type="button"
          onClick={() => void loadGraph()}
          className="p-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
          title="刷新态势图"
        >
          <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
        </button>
      </div>

      <div className="grid grid-cols-2 gap-1.5 text-[11px]">
        {UNIFIED_ASSET_ORDER.map((key) => {
          const meta = UNIFIED_ASSET_META[key];
          const active = activeTypeFilter === key;
          const cnt = legendTypeCounts[key] ?? 0;
          return (
            <button
              key={key}
              type="button"
              onClick={() =>
                setActiveTypeFilter((prev) => (prev === key ? null : key))
              }
              className={`flex items-center justify-between gap-1 px-2.5 py-1 rounded-full border transition text-left ${
                active
                  ? "bg-[var(--bg-popover)] border-[var(--border-strong)] text-[var(--text-primary)] font-medium"
                  : "bg-[var(--bg-canvas)]/90 border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-secondary)]"
              }`}
              title={`点击筛选「${meta.label}」节点`}
            >
              <span className="flex items-center gap-1.5 min-w-0">
                <span
                  className="w-2 h-2 rounded-full shrink-0"
                  style={{ backgroundColor: meta.color }}
                />
                <span className="truncate">{meta.label}</span>
              </span>
              <span className="font-mono text-[10px] text-[var(--text-muted)] shrink-0">
                {cnt}
              </span>
            </button>
          );
        })}
      </div>

      <div className="pt-2 border-t border-[var(--border-subtle)] flex items-center justify-between text-[10.5px]">
        {UNIFIED_STATUS_RINGS.map((st) => {
          const active = statusFilter === st.key;
          return (
            <button
              key={st.key}
              type="button"
              onClick={() =>
                setStatusFilter((prev) => (prev === st.key ? "all" : st.key))
              }
              className={`inline-flex items-center gap-1.5 px-1.5 py-0.5 rounded-full transition ${
                active
                  ? "bg-[var(--bg-popover)] text-[var(--text-primary)] font-medium"
                  : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              }`}
              title={`按「${st.label}」筛选`}
            >
              <span
                className="w-2.5 h-2.5 rounded-full border-2 shrink-0"
                style={{ borderColor: st.color }}
              />
              <span>{st.label}</span>
            </button>
          );
        })}
      </div>
    </div>
  );

  const shellContent = (
    <div
      className={
        embedded
          ? "flex-1 min-h-0 h-full w-full flex flex-col overflow-hidden bg-[var(--bg-canvas)]"
          : "w-full max-w-[1600px] h-[calc(100vh-56px)] rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl flex flex-col overflow-hidden animate-modal-in"
      }
    >
        {/* Top Toolbar */}
        <div className="px-4 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-rail)]/80 flex items-center justify-between gap-3 shrink-0">
          {/* Left: Collapse Toggle (global icon style) + Project Name + Mode Badge */}
          <div className="flex items-center gap-2.5 min-w-0">
            <button
              type="button"
              onClick={() => setLeftCollapsed((v) => !v)}
              className={`p-1.5 rounded-full border transition shrink-0 ${
                !leftCollapsed
                  ? "bg-[var(--bg-pill-selected)] border-[var(--border-strong)] text-[var(--text-primary)]"
                  : "bg-[var(--bg-card)] border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
              title={leftCollapsed ? "展开左侧资产树" : "收起左侧资产树"}
            >
              <svg className="w-4 h-4" viewBox="0 0 18 18" fill="none">
                <rect
                  x="2.2"
                  y="2.2"
                  width="13.6"
                  height="13.6"
                  rx="3"
                  stroke="currentColor"
                  strokeWidth="1.6"
                />
                <line
                  x1="6.6"
                  y1="2.2"
                  x2="6.6"
                  y2="15.8"
                  stroke="currentColor"
                  strokeWidth="1.6"
                />
                {leftCollapsed ? (
                  <path
                    d="M10.1 6.7L12.4 9L10.1 11.3"
                    stroke="currentColor"
                    strokeWidth="1.6"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                  />
                ) : (
                  <path
                    d="M12.2 6.7L9.9 9L12.2 11.3"
                    stroke="currentColor"
                    strokeWidth="1.6"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                  />
                )}
              </svg>
            </button>

            <Network className="w-4 h-4 text-emerald-400 shrink-0" />
            <div className="min-w-0 flex items-center gap-2">
              <h2 className="text-sm font-semibold text-[var(--text-primary)] truncate">
                {allEnterprises ? "全部企业" : workspace.display_name || workspace.slug}
              </h2>
              <span className="px-2 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-emerald-300 text-[10px] font-mono uppercase shrink-0">
                {data?.project_mode || workspace.project_mode || "src"}
              </span>
            </div>
          </div>

          {/* Center: 4-Level Vuln Counts (Confirmed + Verify consistent with tree/nodes) + Pending Verify + Coverage */}
          {summary && (
            <div className="hidden lg:flex items-center gap-1.5 text-[10px] font-mono shrink-0">
              {(
                [
                  ["critical", "严重", liveSevStats.totals.critical],
                  ["high", "高危", liveSevStats.totals.high],
                  ["medium", "中危", liveSevStats.totals.medium],
                  ["low", "低危", liveSevStats.totals.low],
                ] as const
              ).map(([sevKey, lbl, cnt]) => {
                const isFiltered = activeSeverities.has(sevKey);
                const bd = liveSevStats.bySevBreakdown[sevKey];
                return (
                  <button
                    key={sevKey}
                    type="button"
                    onClick={() => handleToggleSeverity(sevKey)}
                    className={`px-2.5 py-0.5 rounded-full border transition ${
                      SEVERITY_META[sevKey].cls
                    } ${isFiltered ? "ring-2 ring-current/40 font-semibold" : "opacity-90 hover:opacity-100"}`}
                    title={`点击按「${lbl}」筛选（已确认 ${bd.confirmed} · 待复核 ${bd.verify}）`}
                  >
                    {lbl} {cnt}
                  </button>
                );
              })}
              {liveSevStats.totals.verify > 0 && (
                <button
                  type="button"
                  onClick={() => setFilterPendingVerify((v) => !v)}
                  className={`px-2.5 py-0.5 rounded-full bg-amber-500/15 text-amber-300 border border-amber-500/35 transition cursor-pointer ${
                    filterPendingVerify
                      ? "ring-2 ring-amber-400/50 font-semibold opacity-100"
                      : "opacity-90 hover:opacity-100"
                  }`}
                  title={`点击按「待复核」筛选资产与漏洞（当前共 ${liveSevStats.totals.verify} 条待人工复核，已确认 ${liveSevStats.totals.confirmed} 条）`}
                >
                  待复核 {liveSevStats.totals.verify}
                </button>
              )}
              <span className="px-2.5 py-0.5 rounded-full bg-[var(--bg-card)] text-[var(--text-secondary)] border border-[var(--border-subtle)]">
                覆盖率 {summary.coverage_pct.toFixed(0)}%
              </span>
            </div>
          )}

          {/* Right: Add / Import / Refresh / Right Collapse / Close */}
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => {
                setShowAddForm((v) => !v);
                setShowImportPanel(false);
              }}
              className={`inline-flex items-center gap-1 px-3 py-1.5 rounded-full border text-xs transition ${
                showAddForm
                  ? "bg-[var(--bg-pill-selected)] border-[var(--border-strong)] text-[var(--text-primary)] font-medium"
                  : "bg-[var(--bg-card)] border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)]"
              }`}
            >
              <Plus className="w-3.5 h-3.5" />
              <span>新增资产</span>
            </button>

            <button
              type="button"
              onClick={() => {
                setShowImportPanel((v) => !v);
                setShowAddForm(false);
              }}
              className={`inline-flex items-center gap-1 px-3 py-1.5 rounded-full border text-xs transition ${
                showImportPanel
                  ? "bg-[var(--bg-pill-selected)] border-[var(--border-strong)] text-[var(--text-primary)] font-medium"
                  : "bg-[var(--bg-card)] border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)]"
              }`}
            >
              <Import className="w-3.5 h-3.5" />
              <span>批量导入</span>
            </button>

            <button
              type="button"
              onClick={() => void loadGraph()}
              className="p-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
              title="刷新母图"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`} />
            </button>

            <button
              type="button"
              onClick={() => setRightCollapsed((v) => !v)}
              className={`p-1.5 rounded-full border transition ${
                !rightCollapsed
                  ? "bg-[var(--bg-pill-selected)] border-[var(--border-strong)] text-[var(--text-primary)]"
                  : "bg-[var(--bg-card)] border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
              title={rightCollapsed ? "展开右侧详情面板" : "收起右侧详情面板"}
            >
              <svg className="w-4 h-4" viewBox="0 0 18 18" fill="none">
                <rect
                  x="2.2"
                  y="2.2"
                  width="13.6"
                  height="13.6"
                  rx="3"
                  stroke="currentColor"
                  strokeWidth="1.6"
                />
                <line
                  x1="11.4"
                  y1="2.2"
                  x2="11.4"
                  y2="15.8"
                  stroke="currentColor"
                  strokeWidth="1.6"
                />
                {rightCollapsed ? (
                  <path
                    d="M7.9 6.7L5.6 9L7.9 11.3"
                    stroke="currentColor"
                    strokeWidth="1.6"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                  />
                ) : (
                  <path
                    d="M5.8 6.7L8.1 9L5.8 11.3"
                    stroke="currentColor"
                    strokeWidth="1.6"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                  />
                )}
              </svg>
            </button>

            {!embedded && (
              <button
                type="button"
                onClick={onClose}
                className="p-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition"
                title="关闭工作台 (Esc)"
              >
                <X className="w-4 h-4" />
              </button>
            )}
          </div>
        </div>

        {/* Inline Add Asset Drawer */}
        {showAddForm && (
          <div className="px-4 py-2.5 bg-[var(--bg-card)] border-b border-[var(--border-subtle)] flex flex-wrap items-center gap-2 text-xs shrink-0">
            <CapsuleSelect
              size="sm"
              value={newAssetType}
              onChange={(v) => setNewAssetType(v as AssetType)}
              options={Object.entries(ASSET_TYPE_LABELS).map(([k, lbl]) => ({
                value: k,
                label: `${lbl} (${k})`,
              }))}
            />
            <CapsuleSelect
              size="sm"
              value={newAssetTier}
              onChange={(v) => setNewAssetTier(v as BusinessTier)}
              options={[
                { value: "L0", label: "L0 核心" },
                { value: "L1", label: "L1 重要" },
                { value: "L2", label: "L2 一般" },
                { value: "L3", label: "L3 其他" },
              ]}
            />
            <input
              value={newAssetName}
              onChange={(e) => setNewAssetName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") void handleAddNode();
              }}
              placeholder="资产标识（如 https://api.example.com 或 /api/v1/users）"
              className="flex-1 min-w-[220px] px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[var(--text-primary)] font-mono outline-none"
            />
            <input
              value={newAssetSecondary}
              onChange={(e) => setNewAssetSecondary(e.target.value)}
              placeholder="附加字段（可选：Method / 指纹 / 参数）"
              className="w-52 px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-[var(--text-primary)] font-mono outline-none"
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

        {/* Inline Batch Import Drawer */}
        {showImportPanel && (
          <div className="px-4 py-3 bg-[var(--bg-card)] border-b border-[var(--border-subtle)] space-y-2 text-xs shrink-0">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-1.5 flex-wrap">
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
                        ? "bg-[var(--bg-pill-selected)] border-[var(--border-strong)] text-[var(--text-primary)] font-medium"
                        : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    {lbl}
                  </button>
                ))}
              </div>
              <label className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] cursor-pointer hover:border-[var(--border-strong)] text-[var(--text-primary)]">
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
              className="w-full px-3 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-[11px] text-[var(--text-primary)] outline-none"
            />
            <div className="flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setShowImportPanel(false)}
                className="px-3 py-1 rounded-full border border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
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

        {/* Collapsible & Resizable 3-Pane Body */}
        <div className="flex-1 min-h-0 flex overflow-hidden">
          {/* Left Resizable & Collapsible Sidebar (220px-420px / 0px) */}
          <div
            style={{ width: leftCollapsed ? 0 : leftWidth }}
            className={`shrink-0 h-full overflow-hidden border-r border-[var(--border-subtle)] ${
              resizingSide ? "" : "transition-[width] duration-200 ease-out"
            } ${leftCollapsed ? "border-r-0" : ""}`}
          >
            {!leftCollapsed && (
              <AssetTreeSidebar
                nodes={filtered.enrichedNodes}
                totalCount={fullGraph.enrichedNodes.length}
                selectedNodeId={selectedNodeId}
                searchQuery={searchQuery}
                onSearchChange={setSearchQuery}
                statusFilter={statusFilter}
                onStatusFilterChange={setStatusFilter}
                onSelectNode={(id, center) => handleSelectNode(id, center)}
                honeypotCount={honeypotCount}
              />
            )}
          </div>

          {/* Left Drag Resize Handle */}
          {!leftCollapsed && (
            <div
              onMouseDown={(e) => startResize("left", e)}
              className={`w-1.5 -ml-[3px] z-20 cursor-col-resize shrink-0 group flex items-center justify-center ${
                resizingSide === "left" ? "bg-[var(--accent-primary)]/30" : "hover:bg-[var(--accent-primary)]/20"
              }`}
              title="拖拽调节左侧栏宽度 (220px–420px)"
            >
              <div className="w-[1px] h-8 rounded-full bg-[var(--border-strong)] opacity-0 group-hover:opacity-100 transition-opacity" />
            </div>
          )}

          {/* Center Force-Directed / Layered Topology Canvas (fills remaining space) */}
          <ForceGraphCanvas
            nodes={filtered.enrichedNodes}
            forceNodes={filtered.forceNodes}
            forceEdges={filtered.forceEdges}
            selectedNodeId={selectedNodeId}
            focusRequestSeq={focusRequestSeq}
            focusTargetNodeId={focusTargetNodeId}
            activeSeverities={activeSeverities}
            filterPendingVerify={filterPendingVerify}
            topLeftOverlay={floatingLegendCard}
            onToggleSeverity={handleToggleSeverity}
            onClearSeverities={() => {
              setActiveSeverities(new Set());
              setFilterPendingVerify(false);
              setActiveTypeFilter(null);
              setStatusFilter("all");
            }}
            onSelectNode={(id) => handleSelectNode(id, false)}
            onLaunchWithTarget={
              onLaunchWithTarget
                ? (target) => {
                    onLaunchWithTarget(target);
                    if (!embedded) onClose();
                  }
                : undefined
            }
          />

          {/* Right Drag Resize Handle */}
          {!rightCollapsed && (
            <div
              onMouseDown={(e) => startResize("right", e)}
              className={`w-1.5 -mr-[3px] z-20 cursor-col-resize shrink-0 group flex items-center justify-center ${
                resizingSide === "right" ? "bg-[var(--accent-primary)]/30" : "hover:bg-[var(--accent-primary)]/20"
              }`}
              title="拖拽调节右侧栏宽度 (320px–520px)"
            >
              <div className="w-[1px] h-8 rounded-full bg-[var(--border-strong)] opacity-0 group-hover:opacity-100 transition-opacity" />
            </div>
          )}

          {/* Right Resizable & Collapsible Inspector Sidebar (320px-520px / 0px) */}
          <div
            style={{ width: rightCollapsed ? 0 : rightWidth }}
            className={`shrink-0 h-full overflow-hidden border-l border-[var(--border-subtle)] ${
              resizingSide ? "" : "transition-[width] duration-200 ease-out"
            } ${rightCollapsed ? "border-l-0" : ""}`}
          >
            {!rightCollapsed && (
              <AssetInspectorPane
                selected={selectedEnriched}
                fallbackTraffic={data?.traffic ?? []}
                activeTrafficPair={activeTrafficPair}
                loadingTraffic={loadingTraffic}
                savingNode={savingNode}
                togglingLock={togglingLock}
                generatingReport={generatingReport}
                onToggleManualOverride={handleToggleManualOverride}
                onUpdateBusinessTier={handleUpdateBusinessTier}
                onSaveNodeDetails={handleSaveNodeDetails}
                onDeleteNode={handleDeleteNode}
                onOverrideSeverity={handleOverrideSeverity}
                onHumanVerifyAnchor={handleHumanVerifyAnchor}
                onHoneypotAction={handleHoneypotAction}
                onGenerateSrcReport={handleGenerateSrcReport}
                onSelectTraffic={handleSelectTraffic}
                onJumpToRun={(runId) => {
                  onJumpToRun(runId);
                  if (!embedded) onClose();
                }}
                onStatusToast={onStatusToast}
              />
            )}
          </div>
        </div>
      </div>
  );

  if (embedded) {
    return (
      <>
        {shellContent}
        <SrcReportDrawer
          report={generatedReport}
          onClose={() => setGeneratedReport(null)}
          onCopied={(label) => onStatusToast(`已复制「${label}」到剪贴板`)}
        />
      </>
    );
  }

  const modalContent = (
    <div className="fixed top-9 inset-x-0 bottom-0 z-[80] flex items-center justify-center bg-black/72 backdrop-blur-xs p-3 sm:p-4">
      {shellContent}

      {/* SRC Standard Report Preview & Per-Field One-Click Copy Drawer */}
      <SrcReportDrawer
        report={generatedReport}
        onClose={() => setGeneratedReport(null)}
        onCopied={(label) => onStatusToast(`已复制「${label}」到剪贴板`)}
      />
    </div>
  );

  if (typeof document !== "undefined") {
    return createPortal(modalContent, document.body);
  }
  return modalContent;
};
