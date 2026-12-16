import ELK from "elkjs/lib/elk.bundled.js";
import { MarkerType, type Edge, type Node } from "@xyflow/react";
import type {
  GraphNode,
  NodeClaimLock,
  NodeExecutionTraceEntry,
  ResearchGraph,
} from "../types/handler";

const elk = new ELK();

const NODE_WIDTH = 276;
const NODE_HEIGHT = 110;
const HUB_WIDTH = 248;
const HUB_HEIGHT = 76;

export interface ResearchNodeData extends Record<string, unknown> {
  graphNode: GraphNode;
  claimLock?: NodeClaimLock | null;
  attachedTraces?: NodeExecutionTraceEntry[];
  direction?: "DOWN" | "RIGHT";
  hubKind?: "root" | "phase" | null;
  childCount?: number;
}

type PhaseKey = "recon" | "analysis" | "exploit" | "pivot" | "confirmed";

function parseEmbeddedTraces(node: GraphNode): NodeExecutionTraceEntry[] {
  if (!node.metadata_json) return [];
  try {
    const parsed = JSON.parse(node.metadata_json) as {
      execution_trace?: NodeExecutionTraceEntry[];
    };
    return Array.isArray(parsed?.execution_trace) ? parsed.execution_trace : [];
  } catch {
    return [];
  }
}

function classifyPhase(node: GraphNode): PhaseKey {
  if (
    node.node_type === "capability" ||
    node.verdict_status === "confirmed" ||
    node.title.includes("战果确认")
  ) {
    return "confirmed";
  }
  if (
    node.node_type === "lesson" ||
    node.verdict_status === "rejected" ||
    node.title.includes("思路切换")
  ) {
    return "pivot";
  }
  const hay = `${node.title} ${node.summary}`.toLowerCase();
  if (
    hay.includes("exploitation") ||
    hay.includes("attack chaining") ||
    hay.includes("构造利用") ||
    hay.includes("读取 flag") ||
    hay.includes("读到 flag") ||
    hay.includes("取 flag") ||
    hay.includes("rce") ||
    hay.includes("shell") ||
    hay.includes("flag")
  ) {
    // Keep initial "[Scope & Recon] 找到flag" under recon
    if (
      hay.includes("scope & recon") ||
      hay.includes("信息收集") ||
      hay.includes("surface & input")
    ) {
      return "recon";
    }
    return "exploit";
  }
  if (
    hay.includes("脚本利用") ||
    hay.includes("漏洞分析") ||
    hay.includes("编写") ||
    hay.includes("probe.py") ||
    hay.includes("payload") ||
    hay.includes("analysis") ||
    hay.includes("机制确认")
  ) {
    return "analysis";
  }
  return "recon";
}

function makeVirtualNode(
  runId: string,
  id: string,
  title: string,
  summary: string,
  nodeType: GraphNode["node_type"] = "hypothesis",
): GraphNode {
  return {
    id,
    run_id: runId,
    node_type: nodeType,
    title,
    summary,
    created_at: new Date().toISOString(),
  };
}

export async function layoutResearchGraph(
  graph: ResearchGraph,
  direction: "DOWN" | "RIGHT" = "DOWN",
  claimLocks: NodeClaimLock[] = [],
  showRawActions = false,
): Promise<{ nodes: Node<ResearchNodeData>[]; edges: Edge[] }> {
  if (graph.nodes.length === 0) {
    return { nodes: [], edges: [] };
  }

  const nodeMap = new Map(graph.nodes.map((n) => [n.id, n]));
  const claimMap = new Map(claimLocks.map((c) => [c.node_id, c]));

  const isGraphNoiseNode = (n: GraphNode) => {
    if (showRawActions) return false;
    if (n.verdict_status === "confirmed" || n.is_stale) return false;
    if (n.node_type === "action") return true;
    const lowTitle = (n.title || "").toLowerCase();
    // Collapse housekeeping reads & repetitive raw HTTP surface dumps into parent attachedTraces
    if (
      lowTitle.includes("workspace.toml") ||
      (lowTitle.includes("worker_") && lowTitle.includes(".log")) ||
      (n.node_type === "surface" &&
        (lowTitle.includes("kali_http_request") ||
          lowTitle.includes("执行命令: cd ")))
    ) {
      return true;
    }
    return false;
  };

  const normalizeDedupKey = (n: GraphNode) =>
    `${n.node_type}:${(n.title || "")
      .replace(/^#\d+\s*/, "")
      .replace(/^\[[^\]]+\]\s*/, "")
      .replace(/^jev verdict \([^)]+\):\s*/i, "")
      .replace(/\([^)]*\)/g, "")
      .replace(/[^\p{L}\p{N}]+/gu, "")
      .toLowerCase()
      .slice(0, 22)}`;

  const verdictRank = (n: GraphNode) =>
    n.verdict_status === "confirmed"
      ? 3
      : n.verdict_status === "needs_verify"
        ? 2
        : n.verdict_status === "rejected"
          ? 1
          : 0;

  // Deduplicate redundant findings/verdicts/capabilities with the same core title in concise mode
  const dedupDroppedIds = new Set<string>();
  if (!showRawActions) {
    const bestByKey = new Map<string, GraphNode>();
    for (const n of graph.nodes) {
      if (isGraphNoiseNode(n)) continue;
      if (!["finding", "verdict", "capability", "surface"].includes(n.node_type)) continue;
      const key = normalizeDedupKey(n);
      if (key.length < 8) continue;
      const prev = bestByKey.get(key);
      if (!prev) {
        bestByKey.set(key, n);
      } else {
        const prevRank = verdictRank(prev);
        const curRank = verdictRank(n);
        if (curRank > prevRank || (curRank === prevRank && (n.created_at || "") > (prev.created_at || ""))) {
          dedupDroppedIds.add(prev.id);
          bestByKey.set(key, n);
        } else {
          dedupDroppedIds.add(n.id);
        }
      }
    }
  }

  const isTrivialAction = (n: GraphNode) =>
    isGraphNoiseNode(n) || dedupDroppedIds.has(n.id);

  const visibleNodes = graph.nodes.filter((n) => !isTrivialAction(n));
  const effectiveNodes = visibleNodes.length > 0 ? visibleNodes : graph.nodes;
  const visibleIds = new Set(effectiveNodes.map((n) => n.id));

  // Build adjacency from persisted edges to attach collapsed action traces
  const incoming = new Map<string, string[]>();
  const outgoing = new Map<string, string[]>();
  for (const e of graph.edges) {
    if (!nodeMap.has(e.from_node) || !nodeMap.has(e.to_node)) continue;
    outgoing.set(e.from_node, [...(outgoing.get(e.from_node) ?? []), e.to_node]);
    incoming.set(e.to_node, [...(incoming.get(e.to_node) ?? []), e.from_node]);
  }

  const attachedTraceMap = new Map<string, NodeExecutionTraceEntry[]>();
  for (const n of effectiveNodes) {
    attachedTraceMap.set(n.id, [...parseEmbeddedTraces(n)]);
  }

  if (!showRawActions && visibleNodes.length > 0) {
    const fallbackAnchorId = effectiveNodes[0].id;
    for (const n of graph.nodes) {
      if (!isTrivialAction(n)) continue;
      let cursor = n.id;
      let parentVisible: string | null = null;
      const visited = new Set<string>();
      while (!visited.has(cursor)) {
        visited.add(cursor);
        const preds = incoming.get(cursor) ?? [];
        const hit = preds.find((p) => visibleIds.has(p));
        if (hit) {
          parentVisible = hit;
          break;
        }
        if (preds.length === 0) break;
        cursor = preds[0];
      }
      const targetId = parentVisible ?? fallbackAnchorId;
      const list = attachedTraceMap.get(targetId) ?? [];
      list.push({
        id: n.id,
        kind: "action",
        title: n.title,
        detail: n.summary,
        evidence_path: n.evidence_path ?? null,
        created_at: n.created_at,
      });
      attachedTraceMap.set(targetId, list);
    }
  }

  // Re-link persisted edges across collapsed action nodes
  const relinkedEdges: typeof graph.edges = [];
  const seenEdgeKey = new Set<string>();
  for (const e of graph.edges) {
    if (!visibleIds.has(e.from_node)) continue;
    if (visibleIds.has(e.to_node) && e.from_node !== e.to_node) {
      const k = `${e.from_node}->${e.to_node}:${e.relation}`;
      if (!seenEdgeKey.has(k)) {
        seenEdgeKey.add(k);
        relinkedEdges.push(e);
      }
    } else if (!visibleIds.has(e.to_node)) {
      const queue = [e.to_node];
      const visited = new Set<string>([e.from_node]);
      while (queue.length > 0) {
        const cur = queue.shift()!;
        if (visited.has(cur)) continue;
        visited.add(cur);
        for (const nxt of outgoing.get(cur) ?? []) {
          if (visibleIds.has(nxt) && nxt !== e.from_node) {
            const k = `${e.from_node}->${nxt}:${e.relation}`;
            if (!seenEdgeKey.has(k)) {
              seenEdgeKey.add(k);
              relinkedEdges.push({
                ...e,
                id: `${e.id}_${nxt}`,
                to_node: nxt,
              });
            }
          } else if (!visited.has(nxt)) {
            queue.push(nxt);
          }
        }
      }
    }
  }

  // Decide layout items:
  // v0.6.1 Multi-Hop Causal TDG Graph (Plan 3.A: default 6–15 high-value milestone + capability + finding
  // core nodes, supporting 4–8 layers of real causal depth & multi-branch backtracking — NO rigid 3-layer PHASE buckets!).
  type LayoutItem = {
    node: GraphNode;
    width: number;
    height: number;
    hubKind: "root" | "phase" | null;
    childCount?: number;
  };
  type LayoutEdge = {
    id: string;
    from: string;
    to: string;
    relation: string;
    toStale: boolean;
  };

  const layoutItems: LayoutItem[] = [];
  const layoutEdges: LayoutEdge[] = [];

  if (!showRawActions && effectiveNodes.length >= 1) {
    // Score & select high-value core nodes when graph grows large (keeping default view crisp at <= 15 core nodes,
    // while ALWAYS keeping capabilities, findings, confirmed verdicts, stale nodes, and root/surfaces).
    const orderedNodes = [...effectiveNodes].sort((a, b) =>
      (a.created_at || "").localeCompare(b.created_at || ""),
    );
    const isCorePriority = (n: GraphNode) =>
      n.node_type === "capability" ||
      n.node_type === "finding" ||
      n.node_type === "surface" ||
      n.verdict_status === "confirmed" ||
      n.is_stale ||
      n.node_type === "lesson";

    let selectedNodes = orderedNodes;
    if (orderedNodes.length > 15) {
      const priority = orderedNodes.filter(isCorePriority);
      const others = orderedNodes.filter((n) => !isCorePriority(n));
      const budget = Math.max(0, 15 - priority.length);
      const keptIds = new Set<string>([
        ...priority.map((n) => n.id),
        ...others.slice(0, Math.min(2, budget)).map((n) => n.id),
        ...others.slice(Math.max(2, others.length - Math.max(0, budget - 2))).map((n) => n.id),
      ]);
      // Fold dropped intermediate nodes into nearest kept ancestor's attachedTraces
      let lastKeptId = orderedNodes.find((n) => keptIds.has(n.id))?.id ?? orderedNodes[0].id;
      for (const n of orderedNodes) {
        if (keptIds.has(n.id)) {
          lastKeptId = n.id;
        } else {
          const list = attachedTraceMap.get(lastKeptId) ?? [];
          list.push({
            id: n.id,
            kind: n.node_type,
            title: n.title,
            detail: n.summary,
            evidence_path: n.evidence_path ?? null,
            created_at: n.created_at,
          });
          attachedTraceMap.set(lastKeptId, list);
        }
      }
      selectedNodes = orderedNodes.filter((n) => keptIds.has(n.id));
    }

    const keptSet = new Set(selectedNodes.map((n) => n.id));
    const rootId = `__tdg_root_${graph.run.id}`;
    const goalTitle =
      (graph.run.title && graph.run.title.trim()) ||
      graph.run.goal ||
      graph.run.target ||
      "研究目标";
    const goalSummary = `${graph.run.target || ""}${
      graph.run.model_profile ? ` · ${graph.run.model_profile}` : ""
    }`.trim();

    // Reconstruct real multi-hop causal edges from persisted edges AND `parent_node_ids`
    const inDeg = new Map<string, number>();
    const edgeDedup = new Set<string>();
    for (const n of selectedNodes) {
      inDeg.set(n.id, 0);
    }

    const pushCausalEdge = (from: string, to: string, relation: string, idSeed: string) => {
      if (from === to || !keptSet.has(from) || !keptSet.has(to)) return;
      const key = `${from}->${to}`;
      if (edgeDedup.has(key)) return;
      edgeDedup.add(key);
      inDeg.set(to, (inDeg.get(to) ?? 0) + 1);
      layoutEdges.push({
        id: idSeed,
        from,
        to,
        relation,
        toStale: Boolean(nodeMap.get(to)?.is_stale),
      });
    };

    for (const e of relinkedEdges) {
      pushCausalEdge(e.from_node, e.to_node, e.relation, e.id);
    }
    for (const n of selectedNodes) {
      for (const pid of n.parent_node_ids ?? []) {
        const rel =
          n.node_type === "capability"
            ? "unlocks"
            : n.node_type === "finding"
              ? "verifies"
              : "derives";
        pushCausalEdge(pid, n.id, rel, `edge_parent_${pid}_${n.id}`);
      }
    }

    // Build chronological multi-hop causal fallback when legacy runs lack explicit edges
    // (chains TargetRoot -> Recon/Surface -> Analysis/Capability -> Exploit/Finding instead of flat star)
    const roots = selectedNodes.filter((n) => (inDeg.get(n.id) ?? 0) === 0);
    let lastByPhase = new Map<PhaseKey, string>();
    for (const n of selectedNodes) {
      const pk = classifyPhase(n);
      if ((inDeg.get(n.id) ?? 0) === 0 && roots.length > 2) {
        const prevPhase: PhaseKey | null =
          pk === "confirmed"
            ? lastByPhase.has("exploit")
              ? "exploit"
              : lastByPhase.has("analysis")
                ? "analysis"
                : lastByPhase.has("recon")
                  ? "recon"
                  : null
            : pk === "exploit"
              ? lastByPhase.has("analysis")
                ? "analysis"
                : lastByPhase.has("recon")
                  ? "recon"
                  : null
              : pk === "analysis"
                ? lastByPhase.has("recon")
                  ? "recon"
                  : null
                : pk === "pivot"
                  ? lastByPhase.has("analysis")
                    ? "analysis"
                    : lastByPhase.has("recon")
                      ? "recon"
                      : null
                  : null;
        if (prevPhase) {
          const anchor = lastByPhase.get(prevPhase)!;
          const rel =
            n.node_type === "capability"
              ? "unlocks"
              : n.node_type === "finding" || n.verdict_status === "confirmed"
                ? "verifies"
                : pk === "pivot"
                  ? "branches_to"
                  : "derives";
          pushCausalEdge(anchor, n.id, rel, `edge_tdg_${anchor}_${n.id}`);
        }
      }
      lastByPhase.set(pk, n.id);
    }

    const entryRoots = selectedNodes.filter((n) => (inDeg.get(n.id) ?? 0) === 0);
    layoutItems.push({
      node: makeVirtualNode(graph.run.id, rootId, goalTitle, goalSummary || "Target Root"),
      width: HUB_WIDTH + 20,
      height: HUB_HEIGHT,
      hubKind: "root",
      childCount: entryRoots.length,
    });
    for (const n of selectedNodes) {
      layoutItems.push({
        node: n,
        width: NODE_WIDTH,
        height: NODE_HEIGHT,
        hubKind: null,
      });
    }
    for (const r of entryRoots) {
      layoutEdges.push({
        id: `edge_root_${rootId}_${r.id}`,
        from: rootId,
        to: r.id,
        relation: "branches_to",
        toStale: Boolean(r.is_stale),
      });
    }
  } else {
    // Raw DAG mode: preserve persisted edges AND stitch any orphan disconnected roots to the primary root
    const inDeg = new Map<string, number>();
    for (const n of effectiveNodes) {
      inDeg.set(n.id, 0);
      layoutItems.push({
        node: n,
        width: NODE_WIDTH,
        height: NODE_HEIGHT,
        hubKind: null,
      });
    }
    for (const e of relinkedEdges) {
      inDeg.set(e.to_node, (inDeg.get(e.to_node) ?? 0) + 1);
      layoutEdges.push({
        id: e.id,
        from: e.from_node,
        to: e.to_node,
        relation: e.relation,
        toStale: Boolean(nodeMap.get(e.to_node)?.is_stale),
      });
    }

    // Guarantee single connected component: stitch secondary roots (orphan islands) to primary root
    const primaryRoot =
      effectiveNodes.find((n) => (inDeg.get(n.id) ?? 0) === 0) ?? effectiveNodes[0];
    if (primaryRoot) {
      for (const n of effectiveNodes) {
        if (n.id !== primaryRoot.id && (inDeg.get(n.id) ?? 0) === 0) {
          layoutEdges.push({
            id: `edge_stitch_${primaryRoot.id}_${n.id}`,
            from: primaryRoot.id,
            to: n.id,
            relation: "branches_to",
            toStale: Boolean(n.is_stale),
          });
        }
      }
    }
  }

  const elkGraph = {
    id: "root",
    layoutOptions: {
      "elk.algorithm": "layered",
      "elk.direction": direction,
      "elk.spacing.nodeNode": "40",
      "elk.layered.spacing.nodeNodeBetweenLayers": "72",
      "elk.layered.nodePlacement.strategy": "BRANDES_KOEPF",
      "elk.layered.crossingMinimization.strategy": "LAYER_SWEEP",
      "elk.layered.considerModelOrder.strategy": "NODES_AND_EDGES",
      "elk.edgeRouting": "POLYLINE",
    },
    children: layoutItems.map((it) => ({
      id: it.node.id,
      width: it.width,
      height: it.height,
    })),
    edges: layoutEdges.map((e) => ({
      id: e.id,
      sources: [e.from],
      targets: [e.to],
    })),
  };

  const laidOut = await elk.layout(elkGraph);
  const posMap = new Map<string, { x: number; y: number }>();
  for (const child of laidOut.children ?? []) {
    posMap.set(child.id, { x: child.x ?? 0, y: child.y ?? 0 });
  }

  const nodes: Node<ResearchNodeData>[] = layoutItems.map((it, index) => {
    const pos = posMap.get(it.node.id) ?? {
      x: (index % 3) * (NODE_WIDTH + 48),
      y: Math.floor(index / 3) * (NODE_HEIGHT + 64),
    };
    return {
      id: it.node.id,
      type: "researchNode",
      position: pos,
      data: {
        graphNode: it.node,
        claimLock: claimMap.get(it.node.id) ?? null,
        attachedTraces: attachedTraceMap.get(it.node.id) ?? [],
        direction,
        hubKind: it.hubKind,
        childCount: it.childCount,
      },
    };
  });

  const edges: Edge[] = layoutEdges.map((e) => {
    const isBranch = e.relation === "branches_to";
    const isUnlock = e.relation === "unlocks";
    const isRequire = e.relation === "requires";
    const isVerify =
      e.relation === "verifies" || e.relation === "produces" || e.relation === "judged_by";
    const stroke = e.toStale
      ? "#f59e0b"
      : isVerify
        ? "#10b981"
        : isUnlock
          ? "#818cf8"
          : isRequire
            ? "#fbbf24"
            : isBranch
              ? "#38bdf8"
              : "#52525b";
    return {
      id: e.id,
      type: "smoothstep",
      source: e.from,
      target: e.to,
      label: isBranch ? undefined : e.relation,
      animated: e.toStale || isUnlock,
      style: {
        stroke,
        strokeWidth: isBranch || isUnlock || isVerify ? 2 : e.toStale ? 2.1 : 1.6,
        strokeDasharray: e.toStale ? "5 4" : isRequire ? "3 3" : undefined,
      },
      labelStyle: {
        fill: "var(--graph-edge-text)",
        fontSize: 10,
        fontFamily: "monospace",
      },
      labelBgStyle: {
        fill: "var(--graph-edge-bg)",
        fillOpacity: 0.94,
      },
      markerEnd: {
        type: MarkerType.ArrowClosed,
        color: stroke,
        width: 14,
        height: 14,
      },
    };
  });

  return { nodes, edges };
}
