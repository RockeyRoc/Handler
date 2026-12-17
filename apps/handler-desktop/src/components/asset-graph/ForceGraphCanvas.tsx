import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Crosshair,
  GitBranch,
  Maximize2,
  Network,
  RotateCcw,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import {
  ForceSimulation,
  computeLayeredPositions,
  computeOneHopNeighborhood,
  type ForceEdgeInput,
  type ForceNodeInput,
  type GraphLayoutMode,
} from "./forceLayout";
import {
  ASSET_TYPE_LABELS,
  SEVERITY_META,
  type EnrichedAssetNode,
  type SeverityFilterKey,
} from "./graphHelpers";

interface ForceGraphCanvasProps {
  nodes: EnrichedAssetNode[];
  forceNodes: ForceNodeInput[];
  forceEdges: ForceEdgeInput[];
  selectedNodeId: string | null;
  focusRequestSeq: number;
  focusTargetNodeId: string | null;
  activeSeverities: Set<SeverityFilterKey>;
  filterPendingVerify?: boolean;
  onToggleSeverity: (sev: SeverityFilterKey) => void;
  onClearSeverities: () => void;
  onSelectNode: (nodeId: string | null) => void;
  onLaunchWithTarget?: (target: string) => void;
}

interface CameraState {
  tx: number;
  ty: number;
  scale: number;
}

const SEVERITY_LEGEND: Array<{ key: SeverityFilterKey; label: string; dotVar: string }> = [
  { key: "critical", label: "严重", dotVar: "var(--sev-critical-text)" },
  { key: "high", label: "高危", dotVar: "var(--sev-high-text)" },
  { key: "medium", label: "中危", dotVar: "var(--sev-medium-text)" },
  { key: "low", label: "低危", dotVar: "var(--sev-low-text)" },
];

export const ForceGraphCanvas: React.FC<ForceGraphCanvasProps> = ({
  nodes,
  forceNodes,
  forceEdges,
  selectedNodeId,
  focusRequestSeq,
  focusTargetNodeId,
  activeSeverities,
  filterPendingVerify = false,
  onToggleSeverity,
  onClearSeverities,
  onSelectNode,
  onLaunchWithTarget,
}) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const svgRef = useRef<SVGSVGElement>(null);
  const worldGroupRef = useRef<SVGGElement>(null);
  const nodeGroupRefs = useRef<Map<string, SVGGElement>>(new Map());
  const edgeLineRefs = useRef<Map<string, SVGLineElement>>(new Map());

  const [layoutMode, setLayoutMode] = useState<GraphLayoutMode>("force");
  const [hoveredNodeId, setHoveredNodeId] = useState<string | null>(null);
  const [dimUnrelated, setDimUnrelated] = useState<boolean>(true);
  const [zoomPct, setZoomPct] = useState<number>(100);
  const [viewportSize, setViewportSize] = useState<{ w: number; h: number }>({ w: 800, h: 600 });

  // Physics simulation & camera refs (mutated at 60fps with zero React re-renders)
  const simRef = useRef<ForceSimulation>(new ForceSimulation());
  const positionsRef = useRef<Map<string, { x: number; y: number }>>(new Map());
  const layoutModeRef = useRef<GraphLayoutMode>("force");
  const cameraRef = useRef<CameraState>({ tx: 400, ty: 300, scale: 1 });
  const cameraAnimRef = useRef<{
    start: CameraState;
    target: CameraState;
    startTime: number;
    duration: number;
  } | null>(null);
  const layoutTweenRef = useRef<{
    from: Map<string, { x: number; y: number }>;
    to: Map<string, { x: number; y: number }>;
    startTime: number;
    duration: number;
  } | null>(null);

  // Pointer interaction state ref
  const dragRef = useRef<{
    kind: "pan" | "node";
    nodeId?: string;
    startClientX: number;
    startClientY: number;
    startTx: number;
    startTy: number;
    moved: boolean;
  } | null>(null);

  const enrichedById = useMemo(() => {
    const m = new Map<string, EnrichedAssetNode>();
    for (const e of nodes) m.set(e.node.id, e);
    return m;
  }, [nodes]);

  const selectedEnriched = selectedNodeId ? enrichedById.get(selectedNodeId) ?? null : null;

  // Compute 1-hop neighborhood around hovered or selected node
  const focalId = hoveredNodeId ?? (dimUnrelated ? selectedNodeId : null);
  const oneHopSet = useMemo(() => {
    if (!focalId) return null;
    return computeOneHopNeighborhood(focalId, forceEdges);
  }, [focalId, forceEdges]);

  // Apply camera transform directly to SVG <g>
  const applyCameraDom = useCallback(() => {
    const g = worldGroupRef.current;
    if (!g) return;
    const { tx, ty, scale } = cameraRef.current;
    g.setAttribute("transform", `translate(${tx.toFixed(2)} ${ty.toFixed(2)}) scale(${scale.toFixed(4)})`);
  }, []);

  // Apply current node/edge coordinates directly to SVG DOM elements at 60fps
  const applyGraphDom = useCallback(() => {
    const pos = positionsRef.current;
    pos.forEach((pt, id) => {
      const el = nodeGroupRefs.current.get(id);
      if (el) {
        el.setAttribute("transform", `translate(${pt.x.toFixed(2)} ${pt.y.toFixed(2)})`);
      }
    });
    for (const e of forceEdges) {
      const line = edgeLineRefs.current.get(e.id);
      if (!line) continue;
      const a = pos.get(e.source);
      const b = pos.get(e.target);
      if (!a || !b) continue;
      line.setAttribute("x1", a.x.toFixed(2));
      line.setAttribute("y1", a.y.toFixed(2));
      line.setAttribute("x2", b.x.toFixed(2));
      line.setAttribute("y2", b.y.toFixed(2));
    }
  }, [forceEdges]);

  const animateCameraTo = useCallback((target: CameraState, duration = 320) => {
    cameraAnimRef.current = {
      start: { ...cameraRef.current },
      target,
      startTime: performance.now(),
      duration,
    };
  }, []);

  const fitToView = useCallback(
    (animate = true) => {
      const box = containerRef.current?.getBoundingClientRect();
      const w = box?.width || viewportSize.w || 800;
      const h = box?.height || viewportSize.h || 600;
      const pos = positionsRef.current;

      if (pos.size === 0) {
        const next = { tx: w / 2, ty: h / 2, scale: 1 };
        if (animate) animateCameraTo(next, 260);
        else {
          cameraRef.current = next;
          applyCameraDom();
          setZoomPct(100);
        }
        return;
      }

      let minX = Infinity;
      let maxX = -Infinity;
      let minY = Infinity;
      let maxY = -Infinity;
      pos.forEach((pt, id) => {
        const r = (enrichedById.get(id)?.radius ?? 18) + 34;
        if (pt.x - r < minX) minX = pt.x - r;
        if (pt.x + r > maxX) maxX = pt.x + r;
        if (pt.y - r < minY) minY = pt.y - r;
        if (pt.y + r > maxY) maxY = pt.y + r;
      });

      const gw = Math.max(120, maxX - minX);
      const gh = Math.max(120, maxY - minY);
      const padX = 72;
      const padY = 92;
      const scale = Math.min(
        1.45,
        Math.max(0.28, Math.min((w - padX) / gw, (h - padY) / gh)),
      );
      const cx = (minX + maxX) / 2;
      const cy = (minY + maxY) / 2;
      const target: CameraState = {
        tx: w / 2 - cx * scale,
        ty: h / 2 - cy * scale - 14, // subtle offset above bottom dock
        scale,
      };
      if (animate) {
        animateCameraTo(target, 340);
      } else {
        cameraRef.current = target;
        applyCameraDom();
        setZoomPct(Math.round(scale * 100));
      }
    },
    [animateCameraTo, applyCameraDom, enrichedById, viewportSize.h, viewportSize.w],
  );

  const centerOnNode = useCallback(
    (nodeId: string) => {
      const pt = positionsRef.current.get(nodeId);
      const box = containerRef.current?.getBoundingClientRect();
      if (!pt || !box) return;
      const desiredScale = Math.min(1.6, Math.max(1.05, cameraRef.current.scale));
      animateCameraTo(
        {
          tx: box.width / 2 - pt.x * desiredScale,
          ty: box.height / 2 - pt.y * desiredScale - 12,
          scale: desiredScale,
        },
        340,
      );
    },
    [animateCameraTo],
  );

  // Track container resize cleanly (e.g. when sidebars drag-resize or collapse)
  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      const rect = entries[0]?.contentRect;
      if (!rect || rect.width < 10 || rect.height < 10) return;
      setViewportSize((prev) => {
        // Keep graph centered when container width changes during sidebar resize
        const dx = (rect.width - prev.w) / 2;
        const dy = (rect.height - prev.h) / 2;
        if (prev.w > 0 && (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5)) {
          cameraRef.current = {
            ...cameraRef.current,
            tx: cameraRef.current.tx + dx,
            ty: cameraRef.current.ty + dy,
          };
          applyCameraDom();
        }
        return { w: rect.width, h: rect.height };
      });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [applyCameraDom]);

  // Sync simulation graph whenever filtered nodes/edges change
  const hasFittedInitialRef = useRef(false);
  useEffect(() => {
    const sim = simRef.current;
    const prevCount = sim.nodes.length;
    sim.setGraph(forceNodes, forceEdges, prevCount > 0);
    if (prevCount === 0 || forceNodes.length !== prevCount) {
      sim.warmup(prevCount === 0 ? 110 : 45);
    }

    if (layoutModeRef.current === "layered") {
      const layered = computeLayeredPositions(forceNodes, forceEdges);
      positionsRef.current = layered;
    } else {
      const nextPos = new Map<string, { x: number; y: number }>();
      for (const n of sim.nodes) nextPos.set(n.id, { x: n.x, y: n.y });
      positionsRef.current = nextPos;
    }

    applyGraphDom();

    if (!hasFittedInitialRef.current && forceNodes.length > 0) {
      hasFittedInitialRef.current = true;
      fitToView(false);
    }
  }, [forceNodes, forceEdges, applyGraphDom, fitToView]);

  // Switch between Force-Directed & Layered Topology with smooth tween
  const handleSwitchLayoutMode = useCallback(
    (nextMode: GraphLayoutMode) => {
      if (nextMode === layoutModeRef.current) return;
      layoutModeRef.current = nextMode;
      setLayoutMode(nextMode);

      const from = new Map<string, { x: number; y: number }>();
      positionsRef.current.forEach((pt, id) => from.set(id, { ...pt }));

      if (nextMode === "layered") {
        const to = computeLayeredPositions(forceNodes, forceEdges);
        layoutTweenRef.current = {
          from,
          to,
          startTime: performance.now(),
          duration: 380,
        };
      } else {
        layoutTweenRef.current = null;
        const sim = simRef.current;
        for (const n of sim.nodes) {
          const cur = from.get(n.id);
          if (cur) {
            n.x = cur.x;
            n.y = cur.y;
            n.vx = 0;
            n.vy = 0;
          }
        }
        sim.reheat(0.65);
      }

      setTimeout(() => fitToView(true), 120);
    },
    [forceEdges, forceNodes, fitToView],
  );

  // Trigger smooth center when user clicks a node in the left tree
  useEffect(() => {
    if (focusRequestSeq > 0 && focusTargetNodeId) {
      setDimUnrelated(true);
      centerOnNode(focusTargetNodeId);
    }
  }, [focusRequestSeq, focusTargetNodeId, centerOnNode]);

  // Single 60fps RAF loop driving physics, layout tween, and camera easing
  useEffect(() => {
    let rafId = 0;
    let lastZoomReport = 0;

    const frame = (now: number) => {
      let dirtyGraph = false;

      // 1. Camera interpolation
      const camAnim = cameraAnimRef.current;
      if (camAnim) {
        const rawT = Math.min(1, (now - camAnim.startTime) / camAnim.duration);
        // Cubic ease-out
        const t = 1 - Math.pow(1 - rawT, 3);
        cameraRef.current = {
          tx: camAnim.start.tx + (camAnim.target.tx - camAnim.start.tx) * t,
          ty: camAnim.start.ty + (camAnim.target.ty - camAnim.start.ty) * t,
          scale: camAnim.start.scale + (camAnim.target.scale - camAnim.start.scale) * t,
        };
        applyCameraDom();
        if (rawT >= 1) {
          cameraAnimRef.current = null;
          setZoomPct(Math.round(cameraRef.current.scale * 100));
        }
      }

      // 2. Layered layout tween OR force physics tick
      const tween = layoutTweenRef.current;
      if (tween) {
        const rawT = Math.min(1, (now - tween.startTime) / tween.duration);
        const t = 1 - Math.pow(1 - rawT, 3);
        tween.to.forEach((dst, id) => {
          const src = tween.from.get(id) ?? dst;
          positionsRef.current.set(id, {
            x: src.x + (dst.x - src.x) * t,
            y: src.y + (dst.y - src.y) * t,
          });
        });
        dirtyGraph = true;
        if (rawT >= 1) {
          layoutTweenRef.current = null;
        }
      } else if (layoutModeRef.current === "force") {
        const sim = simRef.current;
        if (sim.isActive()) {
          sim.tick();
          for (const n of sim.nodes) {
            positionsRef.current.set(n.id, { x: n.x, y: n.y });
          }
          dirtyGraph = true;
        }
      }

      if (dirtyGraph) {
        applyGraphDom();
      }

      if (now - lastZoomReport > 140) {
        const pct = Math.round(cameraRef.current.scale * 100);
        setZoomPct((prev) => (prev === pct ? prev : pct));
        lastZoomReport = now;
      }

      rafId = requestAnimationFrame(frame);
    };

    rafId = requestAnimationFrame(frame);
    return () => cancelAnimationFrame(rafId);
  }, [applyCameraDom, applyGraphDom]);

  // Wheel zoom centered at pointer
  const handleWheel = useCallback(
    (e: React.WheelEvent<SVGSVGElement>) => {
      e.preventDefault();
      cameraAnimRef.current = null;
      const box = svgRef.current?.getBoundingClientRect();
      if (!box) return;
      const mx = e.clientX - box.left;
      const my = e.clientY - box.top;
      const cam = cameraRef.current;
      const factor = e.deltaY < 0 ? 1.12 : 0.89;
      const nextScale = Math.min(3.2, Math.max(0.24, cam.scale * factor));
      const wx = (mx - cam.tx) / cam.scale;
      const wy = (my - cam.ty) / cam.scale;
      cameraRef.current = {
        tx: mx - wx * nextScale,
        ty: my - wy * nextScale,
        scale: nextScale,
      };
      applyCameraDom();
    },
    [applyCameraDom],
  );

  const handleZoomStep = useCallback(
    (mult: number) => {
      const box = containerRef.current?.getBoundingClientRect();
      const cx = (box?.width ?? 800) / 2;
      const cy = (box?.height ?? 600) / 2;
      const cam = cameraRef.current;
      const nextScale = Math.min(3.2, Math.max(0.24, cam.scale * mult));
      const wx = (cx - cam.tx) / cam.scale;
      const wy = (cy - cam.ty) / cam.scale;
      animateCameraTo(
        {
          tx: cx - wx * nextScale,
          ty: cy - wy * nextScale,
          scale: nextScale,
        },
        180,
      );
    },
    [animateCameraTo],
  );

  // Background pointer down -> pan
  const handleSvgPointerDown = useCallback((e: React.PointerEvent<SVGSVGElement>) => {
    if (e.button !== 0) return;
    // Only start canvas pan when clicking background
    const target = e.target as Element | null;
    if (target?.closest("[data-asset-node]")) return;
    cameraAnimRef.current = null;
    dragRef.current = {
      kind: "pan",
      startClientX: e.clientX,
      startClientY: e.clientY,
      startTx: cameraRef.current.tx,
      startTy: cameraRef.current.ty,
      moved: false,
    };
    e.currentTarget.setPointerCapture(e.pointerId);
  }, []);

  // Node pointer down -> drag node or click
  const handleNodePointerDown = useCallback(
    (nodeId: string, e: React.PointerEvent<SVGGElement>) => {
      if (e.button !== 0) return;
      e.stopPropagation();
      cameraAnimRef.current = null;
      layoutTweenRef.current = null;
      dragRef.current = {
        kind: "node",
        nodeId,
        startClientX: e.clientX,
        startClientY: e.clientY,
        startTx: 0,
        startTy: 0,
        moved: false,
      };
      svgRef.current?.setPointerCapture(e.pointerId);
    },
    [],
  );

  const handleSvgPointerMove = useCallback(
    (e: React.PointerEvent<SVGSVGElement>) => {
      const drag = dragRef.current;
      if (!drag) return;
      const dx = e.clientX - drag.startClientX;
      const dy = e.clientY - drag.startClientY;
      if (!drag.moved && Math.hypot(dx, dy) > 4) {
        drag.moved = true;
        if (drag.kind === "node" && drag.nodeId && layoutModeRef.current === "force") {
          simRef.current.alphaTarget = 0.22;
          simRef.current.reheat(0.3);
        }
      }
      if (!drag.moved) return;

      if (drag.kind === "pan") {
        cameraRef.current = {
          ...cameraRef.current,
          tx: drag.startTx + dx,
          ty: drag.startTy + dy,
        };
        applyCameraDom();
      } else if (drag.kind === "node" && drag.nodeId) {
        const box = svgRef.current?.getBoundingClientRect();
        if (!box) return;
        const cam = cameraRef.current;
        const wx = (e.clientX - box.left - cam.tx) / cam.scale;
        const wy = (e.clientY - box.top - cam.ty) / cam.scale;
        positionsRef.current.set(drag.nodeId, { x: wx, y: wy });
        if (layoutModeRef.current === "force") {
          simRef.current.pinNode(drag.nodeId, wx, wy);
        }
        applyGraphDom();
      }
    },
    [applyCameraDom, applyGraphDom],
  );

  const handleSvgPointerUp = useCallback(
    (e: React.PointerEvent<SVGSVGElement>) => {
      const drag = dragRef.current;
      if (!drag) return;
      dragRef.current = null;
      try {
        e.currentTarget.releasePointerCapture(e.pointerId);
      } catch {
        // ignore
      }

      if (drag.kind === "node" && drag.nodeId) {
        if (layoutModeRef.current === "force") {
          simRef.current.unpinNode(drag.nodeId);
          simRef.current.alphaTarget = 0;
        }
        if (!drag.moved) {
          setDimUnrelated(true);
          onSelectNode(drag.nodeId);
        }
      } else if (drag.kind === "pan" && !drag.moved) {
        // Clicking empty canvas restores full 100% opacity view cleanly
        setDimUnrelated(false);
      }
    },
    [onSelectNode],
  );

  const registerNodeRef = useCallback((id: string, el: SVGGElement | null) => {
    if (el) nodeGroupRefs.current.set(id, el);
    else nodeGroupRefs.current.delete(id);
  }, []);

  const registerEdgeRef = useCallback((id: string, el: SVGLineElement | null) => {
    if (el) edgeLineRefs.current.set(id, el);
    else edgeLineRefs.current.delete(id);
  }, []);

  const hoveredItem = hoveredNodeId ? enrichedById.get(hoveredNodeId) ?? null : null;

  return (
    <div
      ref={containerRef}
      className="relative flex-1 min-w-0 min-h-0 h-full overflow-hidden bg-[var(--bg-canvas)] select-none"
    >
      {/* Subtle Connected Papers Dot Grid Backdrop */}
      <div
        className="pointer-events-none absolute inset-0 opacity-60"
        style={{
          backgroundImage:
            "radial-gradient(circle at 1px 1px, var(--border-subtle) 1px, transparent 0)",
          backgroundSize: "24px 24px",
        }}
      />

      {/* Top-Left Minimal Status & Focus HUD */}
      <div className="pointer-events-none absolute top-3 left-3.5 z-10 flex items-center gap-2 flex-wrap">
        <div className="pointer-events-auto inline-flex items-center gap-2 px-3 py-1 rounded-full bg-[var(--bg-popover)]/85 backdrop-blur-md border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] shadow-sm">
          <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
          <span className="font-medium text-[var(--text-primary)]">
            {layoutMode === "force" ? "力导向网状视图" : "分层拓扑视图"}
          </span>
          <span className="text-[var(--text-muted)]">·</span>
          <span className="font-mono text-[10px]">
            {nodes.length} 节点 / {forceEdges.length} 连线
          </span>
        </div>

        {focalId && dimUnrelated && (
          <button
            type="button"
            onClick={() => setDimUnrelated(false)}
            className="pointer-events-auto inline-flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-[var(--bg-popover)]/90 backdrop-blur-md border border-[var(--border-strong)] text-[10px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition shadow-sm"
            title="点击恢复全部节点 100% 透明度"
          >
            <span>1跳邻域聚焦</span>
            <RotateCcw className="w-2.5 h-2.5" />
          </button>
        )}

        {(activeSeverities.size > 0 || filterPendingVerify) && (
          <button
            type="button"
            onClick={onClearSeverities}
            className="pointer-events-auto inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-popover)]/90 border border-[var(--border-strong)] text-[10px] text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          >
            <span>
              清除过滤 ({activeSeverities.size + (filterPendingVerify ? 1 : 0)})
            </span>
          </button>
        )}
      </div>

      {/* Top-Right Compact Edge Legend */}
      <div className="pointer-events-none absolute top-3 right-3.5 z-10 hidden sm:flex items-center gap-3 px-3 py-1 rounded-full bg-[var(--bg-popover)]/80 backdrop-blur-md border border-[var(--border-subtle)] text-[10px] text-[var(--text-muted)]">
        <span className="inline-flex items-center gap-1.5">
          <span className="w-4 h-[1.5px] bg-[var(--text-secondary)] opacity-70" />
          <span>资产层级</span>
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="w-4 border-t border-dashed border-sky-400" />
          <span>跨资产引用</span>
        </span>
        <span className="inline-flex items-center gap-1.5">
          <span className="w-2.5 h-2.5 rounded-full border border-dashed border-amber-400" />
          <span>疑似蜜罐</span>
        </span>
      </div>

      {/* Empty State */}
      {nodes.length === 0 ? (
        <div className="relative z-10 h-full flex flex-col items-center justify-center text-xs text-[var(--text-muted)] gap-2.5 px-6 text-center">
          <div className="w-14 h-14 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] flex items-center justify-center">
            <Network className="w-6 h-6 opacity-45" />
          </div>
          <p className="text-sm font-medium text-[var(--text-secondary)]">
            全局态势图等待资产汇聚
          </p>
          <p className="text-[11px] max-w-sm leading-relaxed">
            支持通过顶部「+ 新增资产」或「批量导入 (scope.txt / httpx / Burp XML / HAR)」快速构建，或启动对话让 Agent 自动测绘上报。
          </p>
        </div>
      ) : (
        <svg
          ref={svgRef}
          className="w-full h-full cursor-grab active:cursor-grabbing touch-none"
          onWheel={handleWheel}
          onPointerDown={handleSvgPointerDown}
          onPointerMove={handleSvgPointerMove}
          onPointerUp={handleSvgPointerUp}
          onPointerCancel={handleSvgPointerUp}
        >
          <defs>
            <filter id="asset-node-glow" x="-40%" y="-40%" width="180%" height="180%">
              <feDropShadow dx="0" dy="2" stdDeviation="4" floodColor="rgba(0,0,0,0.35)" />
            </filter>
          </defs>

          <g ref={worldGroupRef}>
            {/* Edges Layer */}
            <g className="asset-edges-layer">
              {forceEdges.map((edge) => {
                const touchesFocal =
                  !focalId || edge.source === focalId || edge.target === focalId;
                const isCross = edge.kind === "cross_ref";
                const ptA = positionsRef.current.get(edge.source);
                const ptB = positionsRef.current.get(edge.target);

                return (
                  <line
                    key={edge.id}
                    ref={(el) => registerEdgeRef(edge.id, el)}
                    x1={ptA?.x ?? 0}
                    y1={ptA?.y ?? 0}
                    x2={ptB?.x ?? 0}
                    y2={ptB?.y ?? 0}
                    stroke={
                      isCross
                        ? "var(--sev-low-text)"
                        : touchesFocal && focalId
                          ? "var(--text-secondary)"
                          : "var(--border-strong)"
                    }
                    strokeWidth={touchesFocal && focalId ? (isCross ? 1.8 : 2) : isCross ? 1.3 : 1.4}
                    strokeDasharray={isCross ? "5 4" : undefined}
                    strokeLinecap="round"
                    style={{
                      opacity: focalId ? (touchesFocal ? 0.9 : 0.14) : isCross ? 0.65 : 0.55,
                      transition: "opacity 180ms ease, stroke-width 180ms ease",
                    }}
                  />
                );
              })}
            </g>

            {/* Nodes Layer */}
            <g className="asset-nodes-layer">
              {nodes.map((item) => {
                const { node, radius, highestSeverity, suspectedHoneypot, vulns, shortLabel } =
                  item;
                const isSelected = node.id === selectedNodeId;
                const isHovered = node.id === hoveredNodeId;
                const inNeighborhood = !oneHopSet || oneHopSet.has(node.id);
                const sevStyle = highestSeverity ? SEVERITY_META[highestSeverity] : null;
                const pt = positionsRef.current.get(node.id) ?? { x: 0, y: 0 };

                const fillColor = sevStyle ? sevStyle.fillVar : "var(--bg-card)";
                const ringColor = sevStyle
                  ? sevStyle.borderVar
                  : isSelected
                    ? "var(--accent-primary)"
                    : "var(--border-strong)";
                const accentDotColor = sevStyle
                  ? sevStyle.textVar
                  : node.test_status === "tested"
                    ? "#34d399"
                    : node.test_status === "in_progress"
                      ? "#38bdf8"
                      : "var(--text-muted)";

                return (
                  <g
                    key={node.id}
                    data-asset-node={node.id}
                    ref={(el) => registerNodeRef(node.id, el)}
                    transform={`translate(${pt.x.toFixed(2)} ${pt.y.toFixed(2)})`}
                    onPointerDown={(e) => handleNodePointerDown(node.id, e)}
                    onPointerEnter={() => setHoveredNodeId(node.id)}
                    onPointerLeave={() =>
                      setHoveredNodeId((cur) => (cur === node.id ? null : cur))
                    }
                    onDoubleClick={(e) => {
                      e.stopPropagation();
                      centerOnNode(node.id);
                    }}
                    className="cursor-pointer"
                    style={{
                      opacity: inNeighborhood ? 1 : 0.2,
                      transition: "opacity 180ms ease",
                    }}
                  >
                    {/* Selected / Hovered Outer Halo */}
                    {(isSelected || isHovered) && (
                      <circle
                        r={radius + (isSelected ? 7 : 5)}
                        fill="none"
                        stroke={sevStyle ? sevStyle.textVar : "var(--accent-primary)"}
                        strokeWidth={isSelected ? 2 : 1.25}
                        opacity={isSelected ? 0.65 : 0.35}
                      />
                    )}

                    {/* Suspected Honeypot Amber Dashed Warning Ring */}
                    {suspectedHoneypot && (
                      <circle
                        r={radius + 4.5}
                        fill="none"
                        stroke="#f59e0b"
                        strokeWidth={2}
                        strokeDasharray="4 3"
                      />
                    )}

                    {/* Main Node Disc (Connected Papers style) */}
                    <circle
                      r={radius}
                      fill={fillColor}
                      stroke={ringColor}
                      strokeWidth={isSelected ? 2.5 : sevStyle ? 2 : 1.4}
                      filter={isSelected || sevStyle ? "url(#asset-node-glow)" : undefined}
                    />

                    {/* Subtle inner core ring / status dot */}
                    <circle
                      r={Math.max(3.5, radius * 0.26)}
                      fill={accentDotColor}
                      opacity={sevStyle ? 0.92 : 0.72}
                    />

                    {/* Top-Right Micro Lock Icon when manual_override = 1 */}
                    {node.manual_override && (
                      <g transform={`translate(${(radius * 0.72).toFixed(1)} ${(-radius * 0.72).toFixed(1)})`}>
                        <circle
                          r={6.8}
                          fill="var(--bg-popover)"
                          stroke="#f59e0b"
                          strokeWidth={1.3}
                        />
                        <path
                          d="M-2.2 -0.2 V-1.7 A2.2 2.2 0 0 1 2.2 -1.7 V-0.2 M-3 0 H3 V3.4 H-3 Z"
                          fill="none"
                          stroke="#f59e0b"
                          strokeWidth={1.15}
                          strokeLinecap="round"
                          strokeLinejoin="round"
                        />
                      </g>
                    )}

                    {/* Bottom-Right Vuln Count Micro Pill */}
                    {vulns.length > 0 && (
                      <g transform={`translate(${(radius * 0.74).toFixed(1)} ${(radius * 0.74).toFixed(1)})`}>
                        <circle
                          r={7.5}
                          fill="var(--bg-popover)"
                          stroke={sevStyle ? sevStyle.textVar : "var(--border-strong)"}
                          strokeWidth={1.4}
                        />
                        <text
                          textAnchor="middle"
                          dominantBaseline="central"
                          fontSize={8.5}
                          fontWeight={700}
                          fill={sevStyle ? sevStyle.textVar : "var(--text-primary)"}
                          className="font-mono"
                        >
                          {vulns.length > 9 ? "9+" : vulns.length}
                        </text>
                      </g>
                    )}

                    {/* Node Label */}
                    <text
                      y={radius + 14}
                      textAnchor="middle"
                      fontSize={isSelected || radius >= 24 ? 11 : 10}
                      fontWeight={isSelected ? 600 : 500}
                      fill="var(--text-primary)"
                      stroke="var(--bg-canvas)"
                      strokeWidth={3.2}
                      paintOrder="stroke"
                      className="font-mono pointer-events-none"
                    >
                      {shortLabel}
                    </text>
                  </g>
                );
              })}
            </g>
          </g>
        </svg>
      )}

      {/* Compact Hover Tooltip (top-right under legend) */}
      {hoveredItem && (
        <div className="pointer-events-none absolute top-12 right-3.5 z-20 max-w-[270px] px-3 py-2 rounded-2xl bg-[var(--bg-popover)]/95 backdrop-blur-md border border-[var(--border-strong)] shadow-xl text-[11px] space-y-1">
          <div className="flex items-center gap-1.5">
            <span className="px-1.5 py-0.5 rounded bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[9px] text-[var(--text-muted)]">
              {ASSET_TYPE_LABELS[hoveredItem.node.asset_type] ?? hoveredItem.node.asset_type}
            </span>
            <span className="font-mono text-[10px] text-[var(--text-muted)]">
              {hoveredItem.businessTier}
            </span>
            {hoveredItem.suspectedHoneypot && (
              <span className="inline-flex items-center gap-0.5 text-[10px] text-amber-400 font-medium">
                <AlertTriangle className="w-2.5 h-2.5" />
                疑似蜜罐
              </span>
            )}
          </div>
          <div className="font-mono text-[11px] text-[var(--text-primary)] break-all font-medium">
            {hoveredItem.node.display_name}
          </div>
          <div className="text-[10px] text-[var(--text-muted)] flex items-center gap-2">
            <span>子资产 {hoveredItem.childCount}</span>
            <span>·</span>
            <span>漏洞 {hoveredItem.vulns.length}</span>
            <span>·</span>
            <span>锚点 {hoveredItem.anchors.length}</span>
          </div>
        </div>
      )}

      {/* Floating Bottom Micro-Control Bar */}
      <div className="absolute bottom-3.5 left-1/2 -translate-x-1/2 z-20 max-w-[96%] flex items-center gap-1.5 flex-wrap justify-center px-2.5 py-1.5 rounded-full bg-[var(--bg-popover)]/92 backdrop-blur-md border border-[var(--border-strong)] shadow-2xl">
        {/* View Toggle: Force vs Layered */}
        <div className="inline-flex items-center p-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)]">
          <button
            type="button"
            onClick={() => handleSwitchLayoutMode("force")}
            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-[11px] transition ${
              layoutMode === "force"
                ? "bg-[var(--bg-pill-active)] text-[var(--text-primary)] font-medium shadow-xs"
                : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            }`}
          >
            <Network className="w-3 h-3" />
            <span>力导向网状</span>
          </button>
          <button
            type="button"
            onClick={() => handleSwitchLayoutMode("layered")}
            className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-[11px] transition ${
              layoutMode === "layered"
                ? "bg-[var(--bg-pill-active)] text-[var(--text-primary)] font-medium shadow-xs"
                : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            }`}
          >
            <GitBranch className="w-3 h-3" />
            <span>分层拓扑</span>
          </button>
        </div>

        <span className="h-4 w-[1px] bg-[var(--border-subtle)]" />

        {/* Fit / Center + Zoom controls */}
        <div className="inline-flex items-center gap-0.5">
          <button
            type="button"
            onClick={() => handleZoomStep(0.84)}
            className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)] transition"
            title="缩小"
          >
            <ZoomOut className="w-3.5 h-3.5" />
          </button>
          <span className="text-[10px] font-mono text-[var(--text-muted)] w-9 text-center">
            {zoomPct}%
          </span>
          <button
            type="button"
            onClick={() => handleZoomStep(1.18)}
            className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)] transition"
            title="放大"
          >
            <ZoomIn className="w-3.5 h-3.5" />
          </button>
          <button
            type="button"
            onClick={() => fitToView(true)}
            className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)] transition"
            title="一键居中归位"
          >
            <Maximize2 className="w-3 h-3" />
            <span className="hidden md:inline">居中归位</span>
          </button>
        </div>

        <span className="h-4 w-[1px] bg-[var(--border-subtle)]" />

        {/* Severity Legend Filter */}
        <div className="inline-flex items-center gap-1">
          {SEVERITY_LEGEND.map((item) => {
            const active = activeSeverities.has(item.key);
            return (
              <button
                key={item.key}
                type="button"
                onClick={() => onToggleSeverity(item.key)}
                className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] border transition ${
                  active
                    ? SEVERITY_META[item.key].cls + " font-medium"
                    : "border-transparent text-[var(--text-secondary)] hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)]"
                }`}
                title={`按${item.label}漏洞筛选`}
              >
                <span
                  className="w-2 h-2 rounded-full shrink-0"
                  style={{ backgroundColor: item.dotVar }}
                />
                <span>{item.label}</span>
              </button>
            );
          })}
        </div>

        {/* Launch New Chat With Selected Target */}
        {selectedEnriched && onLaunchWithTarget && (
          <>
            <span className="h-4 w-[1px] bg-[var(--border-subtle)]" />
            <button
              type="button"
              onClick={() => onLaunchWithTarget(selectedEnriched.node.display_name)}
              className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-emerald-500/18 border border-emerald-500/45 text-emerald-300 hover:bg-emerald-500/28 text-[11px] font-medium transition"
            >
              <Crosshair className="w-3 h-3" />
              <span>以此资产为靶标发起新对话</span>
            </button>
          </>
        )}
      </div>
    </div>
  );
};
