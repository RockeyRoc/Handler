import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  FileCode2,
  GitBranch,
  Maximize2,
  Minimize2,
  Network,
  PanelRightClose,
  X,
} from "lucide-react";
import { assetGraphGet } from "../../api/bridge";
import type {
  AssetGraphViewDto,
  ResearchGraph,
  TeamRoomStatus,
} from "../../types/handler";
import { CodeMirrorEditor } from "./CodeMirrorEditor";
import {
  GraphCanvas2D,
  type GraphCanvasEdge,
  type GraphCanvasNode,
} from "./GraphCanvas2D";

export type CanvasTabItem =
  | {
      id: string;
      kind: "file";
      title: string;
      workspacePath: string;
      relPath: string;
      diffOriginal?: string | null;
    }
  | {
      id: "motivation_graph";
      kind: "motivation_graph";
      title: string;
    }
  | {
      id: "situation_graph";
      kind: "situation_graph";
      title: string;
      workspacePath: string;
    };

interface UnifiedCanvasPaneProps {
  open: boolean;
  tabs: CanvasTabItem[];
  activeTabId: string | null;
  researchGraph: ResearchGraph | null;
  teamStatus: TeamRoomStatus;
  onSelectTab: (tabId: string) => void;
  onCloseTab: (tabId: string) => void;
  onCollapse: () => void;
  onFileSaved?: () => void;
  onStatusToast: (msg: string) => void;
}

/**
 * Unified Lightweight Built-in Canvas Workbench (v0.7.0).
 *
 * Consolidates File Viewing/Editing (CodeMirror 6), Conversation Motivation Graph
 * (HTML5 `<canvas>` 2D), and Global Asset Situation Graph (HTML5 `<canvas>` 2D)
 * into a single resizable multi-tab split pane.
 *
 * Strictly unmounts all active rendering instances when collapsed or closed so idle
 * memory returns to zero.
 */
export const UnifiedCanvasPane: React.FC<UnifiedCanvasPaneProps> = ({
  open,
  tabs,
  activeTabId,
  researchGraph,
  teamStatus,
  onSelectTab,
  onCloseTab,
  onCollapse,
  onFileSaved,
  onStatusToast,
}) => {
  const [width, setWidth] = useState(560);
  const [fullscreen, setFullscreen] = useState(false);
  const [situationData, setSituationData] = useState<AssetGraphViewDto | null>(null);
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const dragResizeRef = useRef<{ startX: number; startW: number } | null>(null);

  const activeTab = useMemo(
    () => tabs.find((t) => t.id === activeTabId) ?? tabs[0] ?? null,
    [tabs, activeTabId],
  );

  // Lazy-fetch Global Asset Situation Graph ONLY when the situation_graph tab is active & open
  useEffect(() => {
    if (!open || !activeTab || activeTab.kind !== "situation_graph") {
      setSituationData(null);
      return;
    }
    let disposed = false;
    void assetGraphGet(activeTab.workspacePath)
      .then((dto) => {
        if (!disposed) setSituationData(dto);
      })
      .catch(() => {
        if (!disposed) setSituationData(null);
      });
    return () => {
      disposed = true;
    };
  }, [open, activeTab]);

  // Drag-to-resize split pane width
  useEffect(() => {
    const onMove = (e: MouseEvent) => {
      if (!dragResizeRef.current) return;
      const dx = dragResizeRef.current.startX - e.clientX;
      setWidth(Math.max(380, Math.min(window.innerWidth * 0.72, dragResizeRef.current.startW + dx)));
    };
    const onUp = () => {
      dragResizeRef.current = null;
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, []);

  // Memoized graph projections (prevents click/selection re-renders from wiping node coordinates!)
  const motivationNodes = React.useMemo<GraphCanvasNode[]>(
    () =>
      (researchGraph?.nodes ?? []).map((n) => {
        const lock = teamStatus.claims.find((c) => c.node_id === n.id);
        const vStatus = String(n.verdict_status || "").toLowerCase();
        const severity: GraphCanvasNode["severity"] = n.is_stale
          ? "stale"
          : vStatus === "confirmed"
            ? "confirmed"
            : vStatus === "verify" || vStatus === "needs_probe"
              ? "verify"
              : undefined;
        return {
          id: n.id,
          label: n.title || n.id,
          subtitle: n.summary || "",
          category: String(n.node_type || "analysis"),
          severity,
          lockedBy: lock?.member_name ?? null,
        };
      }),
    [researchGraph?.nodes, teamStatus.claims],
  );
  const motivationEdges = React.useMemo<GraphCanvasEdge[]>(
    () =>
      (researchGraph?.edges ?? []).map((e) => ({
        id: e.id,
        source: e.from_node,
        target: e.to_node,
        label: String(e.relation || ""),
      })),
    [researchGraph?.edges],
  );

  const situationNodes = React.useMemo<GraphCanvasNode[]>(() => {
    const severityRank: Record<string, number> = {
      critical: 4,
      high: 3,
      medium: 2,
      low: 1,
      info: 0,
    };
    const anchorSeverityByAsset = new Map<string, GraphCanvasNode["severity"]>();
    for (const anchor of situationData?.anchors ?? []) {
      const sev = String(anchor.severity || "").toLowerCase();
      if (!(sev in severityRank)) continue;
      const prev = anchorSeverityByAsset.get(anchor.asset_id);
      if (!prev || severityRank[sev] > (severityRank[prev] ?? -1)) {
        anchorSeverityByAsset.set(anchor.asset_id, sev as GraphCanvasNode["severity"]);
      }
    }
    return (situationData?.nodes ?? []).map((n) => ({
      id: n.id,
      label: n.display_name || n.canonical_key || n.id,
      subtitle: `${n.asset_type} · ${n.test_status}`,
      category: String(n.asset_type || "site"),
      severity: anchorSeverityByAsset.get(n.id) ?? "info",
    }));
  }, [situationData?.nodes, situationData?.anchors]);

  const situationEdges = React.useMemo<GraphCanvasEdge[]>(
    () => [
      ...(situationData?.nodes ?? [])
        .filter((n) => n.parent_id)
        .map((n) => ({
          id: `parent_${n.parent_id}_${n.id}`,
          source: n.parent_id!,
          target: n.id,
          label: "contains",
        })),
      ...(situationData?.cross_asset_edges ?? []).map((ce, idx) => ({
        id: ce.id || `cross_${idx}_${ce.from_asset_id}_${ce.to_asset_id}`,
        source: ce.from_asset_id,
        target: ce.to_asset_id,
        label: ce.label || ce.relation || "links",
      })),
    ],
    [situationData?.nodes, situationData?.cross_asset_edges],
  );

  // Conditional unmount: zero idle memory when collapsed or empty
  if (!open || tabs.length === 0 || !activeTab) {
    return null;
  }

  const containerClass = fullscreen
    ? "fixed inset-0 z-[80] flex flex-col bg-[var(--bg-canvas)]"
    : "relative h-full shrink-0 flex flex-col bg-[var(--bg-canvas)] border-l border-[var(--border-subtle)]";

  return (
    <section className={containerClass} style={fullscreen ? undefined : { width }}>
      {/* Left Resizer Handle */}
      {!fullscreen && (
        <div
          onMouseDown={(e) => {
            dragResizeRef.current = { startX: e.clientX, startW: width };
          }}
          className="absolute left-0 top-0 bottom-0 w-1.5 -ml-0.5 cursor-col-resize hover:bg-[var(--border-strong)] transition z-20"
          title="拖拽调整 Canvas 宽度"
        />
      )}

      {/* Capsule Multi-Tab Header */}
      <div className="px-3 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-rail)] flex items-center justify-between gap-2">
        <div className="flex items-center gap-1 overflow-x-auto no-scrollbar min-w-0">
          {tabs.map((tab) => {
            const isActive = tab.id === activeTab.id;
            const Icon =
              tab.kind === "file"
                ? FileCode2
                : tab.kind === "motivation_graph"
                  ? GitBranch
                  : Network;
            return (
              <div
                key={tab.id}
                onClick={() => onSelectTab(tab.id)}
                className={`group inline-flex items-center gap-1.5 pl-2.5 pr-1.5 py-1 rounded-full text-[11.5px] cursor-pointer transition shrink-0 ${
                  isActive
                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-semibold border border-[var(--border-strong)] shadow-sm"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/60 border border-transparent"
                }`}
              >
                <Icon className="w-3.5 h-3.5 text-[var(--text-secondary)] shrink-0" />
                <span className="max-w-[140px] truncate">{tab.title}</span>
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    onCloseTab(tab.id);
                  }}
                  className="p-0.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-canvas)] transition"
                  title="关闭标签并释放内存"
                >
                  <X className="w-3 h-3" />
                </button>
              </div>
            );
          })}
        </div>

        <div className="flex items-center gap-1 shrink-0">
          <button
            type="button"
            onClick={() => setFullscreen((v) => !v)}
            className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
            title={fullscreen ? "退出全屏" : "一键全屏"}
          >
            {fullscreen ? <Minimize2 className="w-3.5 h-3.5" /> : <Maximize2 className="w-3.5 h-3.5" />}
          </button>
          <button
            type="button"
            onClick={() => {
              setFullscreen(false);
              onCollapse();
            }}
            className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
            title="收起工作台（释放内存）"
          >
            <PanelRightClose className="w-3.5 h-3.5" />
          </button>
        </div>
      </div>

      {/* Active Canvas Surface */}
      <div className="flex-1 min-h-0 overflow-hidden">
        {activeTab.kind === "file" && (
          <CodeMirrorEditor
            key={`${activeTab.workspacePath}::${activeTab.relPath}`}
            workspacePath={activeTab.workspacePath}
            relPath={activeTab.relPath}
            diffOriginal={activeTab.diffOriginal}
            onSaved={onFileSaved}
            onStatusToast={onStatusToast}
          />
        )}

        {activeTab.kind === "motivation_graph" && (
          <GraphCanvas2D
            mode="motivation"
            title="当前对话动机图 (Canvas 2D)"
            nodes={motivationNodes}
            edges={motivationEdges}
            selectedNodeId={selectedNodeId}
            onSelectNode={(n) => setSelectedNodeId(n?.id ?? null)}
            onExportPng={(dataUrl) => {
              const a = document.createElement("a");
              a.href = dataUrl;
              a.download = `handler-motivation-${researchGraph?.run?.id || "graph"}.png`;
              a.click();
              onStatusToast("已导出高清动机图 PNG");
            }}
          />
        )}

        {activeTab.kind === "situation_graph" && (
          <GraphCanvas2D
            mode="situation"
            title="项目全局态势图 (Canvas 2D)"
            nodes={situationNodes}
            edges={situationEdges}
            selectedNodeId={selectedNodeId}
            onSelectNode={(n) => setSelectedNodeId(n?.id ?? null)}
            onExportPng={(dataUrl) => {
              const a = document.createElement("a");
              a.href = dataUrl;
              a.download = "handler-global-situation-graph.png";
              a.click();
              onStatusToast("已导出高清全局态势图 PNG");
            }}
          />
        )}
      </div>
    </section>
  );
};
