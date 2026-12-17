import React, { useCallback, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import {
  Background,
  Controls,
  Handle,
  MiniMap,
  Position,
  ReactFlow,
  useEdgesState,
  useNodesState,
  type Edge,
  type Node,
  type NodeProps,
} from "@xyflow/react";
import {
  AlertTriangle,
  Award,
  CheckCircle2,
  GitBranch,
  Lock,
  Maximize2,
  Minimize2,
  RefreshCw,
  ShieldAlert,
  Unlock,
  XCircle,
} from "lucide-react";
import {
  branchHypothesisFromNode,
  claimGraphNode,
  distillRunToBrain,
  markNodeStale,
  releaseGraphNode,
  reviseNodeVerdict,
} from "../api/bridge";
import type {
  GraphNode,
  NodeClaimLock,
  NodeExecutionTraceEntry,
  NodeType,
  ResearchGraph,
  TeamRoomStatus,
} from "../types/handler";
import { layoutResearchGraph, type ResearchNodeData } from "../utils/elkLayout";
import { EvidenceDrawer } from "./EvidenceDrawer";

function nodeAccent(
  type: NodeType,
  verdict?: string | null,
  isStale?: boolean,
): { border: string; badge: string; label: string } {
  if (isStale) {
    return {
      border: "border-dashed border-amber-400/80 bg-amber-500/10",
      badge: "bg-amber-500/25 text-amber-200",
      label: "STALE",
    };
  }
  if (type === "capability") {
    return {
      border: "border-indigo-400/70 bg-indigo-500/12",
      badge: "bg-indigo-500/25 text-indigo-200",
      label: "CAPABILITY",
    };
  }
  if (type === "finding") {
    return {
      border: "border-emerald-500/80 bg-emerald-500/14",
      badge: "bg-emerald-500/25 text-emerald-200",
      label: verdict === "confirmed" ? "FINDING · CONFIRMED" : "FINDING",
    };
  }
  if (type === "surface") {
    return {
      border: "border-cyan-400/65 bg-cyan-500/10",
      badge: "bg-cyan-500/20 text-cyan-200",
      label: "SURFACE",
    };
  }
  if (type === "lesson") {
    return {
      border: "border-amber-400/65 bg-amber-500/10",
      badge: "bg-amber-500/20 text-amber-200",
      label: "PIVOT",
    };
  }
  if (verdict === "confirmed") {
    return {
      border: "border-emerald-500/75 bg-emerald-500/10",
      badge: "bg-emerald-500/20 text-emerald-300",
      label: "CONFIRMED",
    };
  }
  if (verdict === "needs_verify") {
    return {
      border: "border-amber-500/65 bg-amber-500/10",
      badge: "bg-amber-500/20 text-amber-300",
      label: "NEEDS_VERIFY",
    };
  }
  if (verdict === "rejected") {
    return {
      border: "border-rose-500/65 bg-rose-500/10",
      badge: "bg-rose-500/20 text-rose-300",
      label: "REJECTED",
    };
  }
  return {
    border: "border-[var(--border-strong)] bg-[var(--bg-card)]",
    badge: "bg-[var(--bg-canvas)] text-[var(--text-secondary)]",
    label: type.toUpperCase(),
  };
}

function formatConciseSummary(raw: string): string {
  const s = (raw || "").trim();
  if (!s) return "";
  if (s.startsWith("{")) {
    try {
      const parsed = JSON.parse(s) as { output?: string; label?: string; exit_code?: number };
      if (typeof parsed.output === "string" && parsed.output.trim()) {
        return parsed.output
          .split(/\r?\n/)
          .map((l) => l.trim())
          .filter(Boolean)
          .slice(0, 2)
          .join(" · ");
      }
      if (parsed.label) {
        return `${parsed.label}${parsed.exit_code != null ? ` (exit=${parsed.exit_code})` : ""}`;
      }
    } catch {
      // Truncated JSON string from legacy nodes: extract "output": "..." snippet if present
      const m = s.match(/"output"\s*:\s*"([^"]{2,180})/);
      if (m?.[1]) {
        return m[1].replace(/\\n/g, " · ").replace(/\\"/g, '"');
      }
    }
  }
  return s;
}

const ResearchNodeCard: React.FC<NodeProps<Node<ResearchNodeData>>> = React.memo(({
  data,
  selected,
}) => {
  const n = data.graphNode;
  const claim = data.claimLock;
  const traceCount = data.attachedTraces?.length ?? 0;
  const dir = data.direction ?? "DOWN";
  const targetPos = dir === "RIGHT" ? Position.Left : Position.Top;
  const sourcePos = dir === "RIGHT" ? Position.Right : Position.Bottom;

  if (data.hubKind === "root") {
    return (
      <div className="w-[268px] rounded-2xl border border-sky-400/55 bg-sky-500/12 px-3.5 py-2.5 shadow-xl">
        <div className="flex items-center justify-between gap-2 mb-1">
          <span className="px-2 py-0.5 rounded-full bg-sky-500/25 text-sky-200 text-[10px] font-mono font-semibold">
            GOAL ROOT
          </span>
          {typeof data.childCount === "number" && (
            <span className="text-[10px] font-mono text-sky-300/80">
              {data.childCount} 分支
            </span>
          )}
        </div>
        <div className="text-xs font-semibold text-[var(--text-primary)] truncate">
          {n.title}
        </div>
        <div className="text-[10px] font-mono text-[var(--text-secondary)] truncate mt-0.5">
          {n.summary}
        </div>
        <Handle
          type="source"
          position={sourcePos}
          className="!w-2 !h-2 !bg-sky-400 !border-0"
        />
      </div>
    );
  }

  if (data.hubKind === "phase") {
    const isConfirmedPhase = n.node_type === "capability";
    const isPivotPhase = n.node_type === "lesson";
    const borderCls = isConfirmedPhase
      ? "border-emerald-500/50 bg-emerald-500/10"
      : isPivotPhase
        ? "border-amber-500/45 bg-amber-500/10"
        : "border-[var(--border-strong)] bg-[var(--bg-popover)]";
    const badgeCls = isConfirmedPhase
      ? "bg-emerald-500/20 text-emerald-300"
      : isPivotPhase
        ? "bg-amber-500/20 text-amber-300"
        : "bg-[var(--bg-card)] text-[var(--text-secondary)]";
    return (
      <div className={`w-[248px] rounded-2xl border px-3.5 py-2.5 shadow-lg ${borderCls}`}>
        <Handle
          type="target"
          position={targetPos}
          className="!w-2 !h-2 !bg-sky-400 !border-0"
        />
        <div className="flex items-center justify-between gap-2 mb-1">
          <span className={`px-2 py-0.5 rounded-full text-[10px] font-mono font-semibold ${badgeCls}`}>
            PHASE
          </span>
          {typeof data.childCount === "number" && (
            <span className="text-[10px] font-mono text-[var(--text-muted)]">
              {data.childCount} 节点
            </span>
          )}
        </div>
        <div className="text-xs font-semibold text-[var(--text-primary)] truncate">
          {n.title}
        </div>
        <div className="text-[10px] text-[var(--text-muted)] truncate mt-0.5">
          {n.summary}
        </div>
        <Handle
          type="source"
          position={sourcePos}
          className="!w-2 !h-2 !bg-zinc-400 !border-0"
        />
      </div>
    );
  }

  const style = nodeAccent(n.node_type, n.verdict_status, n.is_stale);

  return (
    <div
      className={`w-[276px] rounded-2xl border p-3 shadow-lg transition ${style.border} ${
        selected ? "ring-2 ring-[var(--accent-primary)]" : ""
      }`}
    >
      <Handle
        type="target"
        position={targetPos}
        className="!w-2 !h-2 !bg-zinc-500 !border-0"
      />
      <div className="flex items-center justify-between gap-1.5 mb-1.5">
        <div className="flex items-center gap-1.5 min-w-0">
          <span
            className={`px-2 py-0.5 rounded-full text-[10px] font-mono font-semibold ${style.badge}`}
          >
            {style.label}
          </span>
          {traceCount > 0 && (
            <span className="px-2 py-0.5 rounded-full text-[10px] font-mono bg-sky-500/15 text-sky-300">
              {traceCount} 步
            </span>
          )}
          {n.revision && n.revision > 1 && (
            <span className="px-1.5 py-0.5 rounded-full text-[10px] font-mono bg-[var(--bg-canvas)] text-[var(--text-secondary)]">
              rev{n.revision}
            </span>
          )}
        </div>
        {claim ? (
          <span className="px-1.5 py-0.5 rounded-full bg-sky-500/20 text-sky-200 text-[10px] font-medium flex items-center gap-1 shrink-0">
            <Lock className="w-2.5 h-2.5" /> {claim.member_name}
          </span>
        ) : n.node_type === "capability" ? (
          <Award className="w-3.5 h-3.5 text-indigo-300 shrink-0" />
        ) : n.is_stale ? (
          <AlertTriangle className="w-3.5 h-3.5 text-amber-400 shrink-0" />
        ) : n.verdict_status === "confirmed" ? (
          <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400 shrink-0" />
        ) : n.verdict_status === "rejected" ? (
          <XCircle className="w-3.5 h-3.5 text-rose-400 shrink-0" />
        ) : null}
      </div>

      <div className="text-xs font-semibold text-[var(--text-primary)] line-clamp-2 leading-snug">
        {n.title}
      </div>
      <div className="text-[11px] text-[var(--text-secondary)] line-clamp-3 mt-1 leading-snug">
        {formatConciseSummary(n.summary)}
      </div>

      <Handle
        type="source"
        position={sourcePos}
        className="!w-2 !h-2 !bg-zinc-500 !border-0"
      />
    </div>
  );
});

const nodeTypes = { researchNode: ResearchNodeCard };

interface ResearchGraphViewProps {
  workspacePath: string;
  graph: ResearchGraph | null;
  focusedNodeId?: string | null;
  teamStatus: TeamRoomStatus;
  operatorName: string;
  onRefreshGraph: () => Promise<void>;
  onStatusToast: (msg: string) => void;
}

export const ResearchGraphView: React.FC<ResearchGraphViewProps> = ({
  workspacePath,
  graph,
  focusedNodeId = null,
  teamStatus,
  operatorName,
  onRefreshGraph,
  onStatusToast,
}) => {
  const [nodes, setNodes, onNodesChange] = useNodesState<Node<ResearchNodeData>>([]);
  const [edges, setEdges, onEdgesChange] = useEdgesState<Edge>([]);
  const [direction, setDirection] = useState<"DOWN" | "RIGHT">("DOWN");
  const [conciseTree, setConciseTree] = useState(true);
  const [fullscreen, setFullscreen] = useState(false);
  const [selectedNode, setSelectedNode] = useState<GraphNode | null>(null);
  const [contextMenu, setContextMenu] = useState<{
    x: number;
    y: number;
    node: GraphNode;
  } | null>(null);

  useEffect(() => {
    if (!focusedNodeId || !graph) return;
    const target = graph.nodes.find((n) => n.id === focusedNodeId);
    if (target) {
      setSelectedNode(target);
      setNodes((prev) =>
        prev.map((rn) => ({
          ...rn,
          selected: rn.id === focusedNodeId,
        })),
      );
    }
  }, [focusedNodeId, graph, setNodes]);

  const rebuildLayout = useCallback(async () => {
    if (!graph) {
      setNodes([]);
      setEdges([]);
      return;
    }
    const res = await layoutResearchGraph(
      graph,
      direction,
      teamStatus.claims,
      !conciseTree,
    );
    setNodes(res.nodes);
    setEdges(res.edges);
    if (selectedNode) {
      const refreshed = graph.nodes.find((n) => n.id === selectedNode.id) ?? null;
      setSelectedNode(refreshed);
    }
  }, [graph, direction, conciseTree, teamStatus.claims, setNodes, setEdges, selectedNode]);

  useEffect(() => {
    void rebuildLayout();
  }, [graph, direction, conciseTree, teamStatus.claims]);

  const selectedTraces: NodeExecutionTraceEntry[] = selectedNode
    ? nodes.find((rn) => rn.id === selectedNode.id)?.data.attachedTraces ?? []
    : [];

  const activeClaimForSelected: NodeClaimLock | null = selectedNode
    ? teamStatus.claims.find((c) => c.node_id === selectedNode.id) ?? null
    : null;

  const handleRevise = async (
    node: GraphNode,
    status: "rejected" | "needs_verify",
  ) => {
    setContextMenu(null);
    try {
      const reason =
        status === "rejected"
          ? "人工证伪修订（下游自动标记 STALE）"
          : "标记存疑待复测";
      const res = await reviseNodeVerdict({
        workspace_path: workspacePath,
        run_id: node.run_id,
        node_id: node.id,
        status,
        reason,
        confidence: status === "rejected" ? 0.95 : 0.5,
        evidence_path: node.evidence_path ?? null,
      });
      await onRefreshGraph();
      onStatusToast(
        `已修订节点至 rev${res.updated_node.revision ?? 2}，传播 STALE 至 ${res.stale_node_ids.length} 个下游节点`,
      );
    } catch (e) {
      onStatusToast(`修订失败: ${String(e)}`);
    }
  };

  const handleMarkStale = async (node: GraphNode) => {
    setContextMenu(null);
    try {
      await markNodeStale(workspacePath, node.id, "分析师手动标记为过时节点");
      await onRefreshGraph();
      onStatusToast(`已将节点 ${node.title} 标记为 STALE`);
    } catch (e) {
      onStatusToast(`标记过时失败: ${String(e)}`);
    }
  };

  const handleBranch = async (node: GraphNode) => {
    setContextMenu(null);
    try {
      await branchHypothesisFromNode({
        workspace_path: workspacePath,
        run_id: node.run_id,
        parent_node_id: node.id,
        title: `Branch: ${node.title.slice(0, 26)}`,
        hypothesis: "基于该节点切入验证替代漏洞路径",
        prompt: "Verify alternate exploit branch with deterministic diff",
      });
      await onRefreshGraph();
      onStatusToast("已创建新分支假设与微任务节点");
    } catch (e) {
      onStatusToast(`分叉失败: ${String(e)}`);
    }
  };

  const handleClaimToggle = async (node: GraphNode) => {
    setContextMenu(null);
    const existing = teamStatus.claims.find((c) => c.node_id === node.id);
    try {
      if (existing) {
        await releaseGraphNode(node.id, operatorName);
        onStatusToast(`已释放节点锁: ${node.title}`);
      } else {
        await claimGraphNode(node.id, operatorName);
        onStatusToast(`已锁定跟进节点: ${node.title}`);
      }
      await onRefreshGraph();
    } catch (e) {
      onStatusToast(`锁操作失败: ${String(e)}`);
    }
  };

  const handleDistill = async () => {
    if (!graph) return;
    try {
      const res = await distillRunToBrain(workspacePath, graph.run.id);
      onStatusToast(
        `复盘完成：提取 ${res.cards.length} 条经验卡（跳过无证据 ${res.skipped_without_evidence}）`,
      );
      await onRefreshGraph();
    } catch (e) {
      onStatusToast(`蒸馏失败: ${String(e)}`);
    }
  };

  useEffect(() => {
    if (!fullscreen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setFullscreen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [fullscreen]);

  const staleCount = graph?.nodes.filter((n) => n.is_stale).length ?? 0;

  const graphShell = (
    <div
      className={
        fullscreen
          ? "w-full h-full rounded-2xl border border-[var(--border-strong)] bg-[var(--bg-canvas)] shadow-2xl flex flex-col overflow-hidden"
          : "h-full w-full flex flex-col overflow-hidden bg-[var(--bg-canvas)]"
      }
      onClick={() => setContextMenu(null)}
    >
      {/* Top Toolbar */}
      <div className="px-3 py-2 border-b border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-2 bg-[var(--bg-rail-deep)]/60">
        <div className="flex items-center gap-2 text-xs">
          <span className="font-semibold text-[var(--text-primary)]">
            Gatyusha 科研动机图
          </span>
          <span className="font-mono text-[11px] text-[var(--text-muted)]">
            {graph ? `${graph.nodes.length} 节点 · ${graph.edges.length} 边` : "未选择"}
          </span>
          {staleCount > 0 && (
            <span className="px-2 py-0.5 rounded-full bg-amber-500/15 border border-amber-500/35 text-amber-300 text-[10px] font-mono">
              {staleCount} STALE
            </span>
          )}
        </div>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            onClick={() => setConciseTree((v) => !v)}
            className={`px-3 py-1 rounded-full border text-[11px] transition ${
              conciseTree
                ? "bg-sky-500/15 border-sky-500/40 text-sky-200"
                : "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            }`}
            title="精简树图隐藏琐碎命令行节点并归集至右侧执行轨迹抽屉"
          >
            {conciseTree ? "精简树图" : "含原始命令"}
          </button>

          <button
            type="button"
            onClick={() => setDirection((d) => (d === "DOWN" ? "RIGHT" : "DOWN"))}
            className="px-3 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
          >
            方向: {direction === "DOWN" ? "纵向 TB" : "横向 LR"}
          </button>

          {graph && (
            <button
              type="button"
              onClick={() => void handleDistill()}
              className="px-3 py-1 rounded-full bg-emerald-500/12 border border-emerald-500/30 text-[11px] text-emerald-300 hover:bg-emerald-500/20"
            >
              沉淀至大脑
            </button>
          )}

          <button
            type="button"
            onClick={() => setFullscreen((v) => !v)}
            className="p-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            title={fullscreen ? "退出全屏" : "全屏展开图谱"}
          >
            {fullscreen ? (
              <Minimize2 className="w-3.5 h-3.5" />
            ) : (
              <Maximize2 className="w-3.5 h-3.5" />
            )}
          </button>
        </div>
      </div>

      {/* Canvas + Evidence Drawer */}
      <div className="flex-1 flex min-h-0 relative">
        <div className="flex-1 h-full relative">
          {!graph || graph.nodes.length === 0 ? (
            <div className="h-full flex flex-col items-center justify-center text-xs text-[var(--text-muted)] gap-2">
              <GitBranch className="w-6 h-6 opacity-40" />
              <span>当前任务暂无推理节点，发送提示词或运行任务后自动绘制 DAG</span>
            </div>
          ) : (
            <ReactFlow
              nodes={nodes}
              edges={edges}
              nodeTypes={nodeTypes}
              onNodesChange={onNodesChange}
              onEdgesChange={onEdgesChange}
              onNodeClick={(_, n) => {
                if (n.data.hubKind) return;
                setSelectedNode(n.data.graphNode);
              }}
              onNodeContextMenu={(e, n) => {
                e.preventDefault();
                if (n.data.hubKind) return;
                setContextMenu({
                  x: e.clientX,
                  y: e.clientY,
                  node: n.data.graphNode,
                });
              }}
              fitView
              fitViewOptions={{ padding: 0.18 }}
              proOptions={{ hideAttribution: true }}
            >
              <Background gap={22} size={1} color="rgba(161,161,161,0.12)" />
              <Controls />
              <MiniMap pannable zoomable />
            </ReactFlow>
          )}
        </div>

        <EvidenceDrawer
          node={selectedNode}
          attachedTraces={selectedTraces}
          claimLock={activeClaimForSelected}
          teamActive={teamStatus.active}
          onClose={() => setSelectedNode(null)}
          onBranchClick={(n) => void handleBranch(n)}
          onReviseClick={(n) => void handleRevise(n, "rejected")}
        />
      </div>

      {/* Right-click Context Menu */}
      {contextMenu && (
        <div
          style={{ left: contextMenu.x, top: contextMenu.y }}
          className="fixed z-50 w-56 rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-1.5 space-y-0.5 text-xs"
          onClick={(e) => e.stopPropagation()}
        >
          <button
            type="button"
            onClick={() => void handleRevise(contextMenu.node, "rejected")}
            className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full text-rose-300 hover:bg-[var(--bg-card)] text-left"
          >
            <XCircle className="w-3.5 h-3.5" /> 标记证伪并传播 STALE
          </button>
          <button
            type="button"
            onClick={() => void handleRevise(contextMenu.node, "needs_verify")}
            className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full text-amber-300 hover:bg-[var(--bg-card)] text-left"
          >
            <RefreshCw className="w-3.5 h-3.5" /> 标记存疑 (NeedsVerify)
          </button>
          <button
            type="button"
            onClick={() => void handleMarkStale(contextMenu.node)}
            className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full text-[var(--text-primary)] hover:bg-[var(--bg-card)] text-left"
          >
            <ShieldAlert className="w-3.5 h-3.5 text-amber-400" /> 标为逻辑过时
          </button>
          <button
            type="button"
            onClick={() => void handleBranch(contextMenu.node)}
            className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full text-sky-300 hover:bg-[var(--bg-card)] text-left"
          >
            <GitBranch className="w-3.5 h-3.5" /> 从此处重开分支
          </button>
          {teamStatus.active && (
            <button
              type="button"
              onClick={() => void handleClaimToggle(contextMenu.node)}
              className="w-full flex items-center gap-2 px-3 py-1.5 rounded-full text-emerald-300 hover:bg-[var(--bg-card)] text-left border-t border-[var(--border-subtle)] mt-1 pt-1.5"
            >
              {teamStatus.claims.some((c) => c.node_id === contextMenu.node.id) ? (
                <>
                  <Unlock className="w-3.5 h-3.5" /> 释放靶点锁
                </>
              ) : (
                <>
                  <Lock className="w-3.5 h-3.5" /> 领取靶点锁
                </>
              )}
            </button>
          )}
        </div>
      )}
    </div>
  );

  if (fullscreen && typeof document !== "undefined") {
    return createPortal(
      <div className="fixed inset-0 z-[90] bg-black/75 backdrop-blur-xs p-3 sm:p-4 flex flex-col">
        {graphShell}
      </div>,
      document.body,
    );
  }

  return graphShell;
};
