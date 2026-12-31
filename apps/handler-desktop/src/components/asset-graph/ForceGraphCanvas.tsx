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
import { UNIFIED_ASSET_META, mapAssetNodeToBucket } from "./assetSync";

interface ForceGraphCanvasProps {
  nodes: EnrichedAssetNode[];
  forceNodes: ForceNodeInput[];
  forceEdges: ForceEdgeInput[];
  selectedNodeId: string | null;
  focusRequestSeq: number;
  focusTargetNodeId: string | null;
  activeSeverities: Set<SeverityFilterKey>;
  filterPendingVerify?: boolean;
  topLeftOverlay?: React.ReactNode;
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

const SEV_COLORS: Record<string, { fill: string; stroke: string; glow: string }> = {
  critical: { fill: "#fb7185", stroke: "#fda4af", glow: "rgba(251,113,133,0.32)" },
  high: { fill: "#fb923c", stroke: "#fdba74", glow: "rgba(251,146,60,0.28)" },
  medium: { fill: "#fbbf24", stroke: "#fde047", glow: "rgba(251,191,36,0.25)" },
  low: { fill: "#38bdf8", stroke: "#7dd3fc", glow: "rgba(56,189,248,0.24)" },
};

const TYPE_COLORS: Record<string, { fill: string; stroke: string }> = {
  root_domain: { fill: UNIFIED_ASSET_META.root_domain.color, stroke: UNIFIED_ASSET_META.root_domain.stroke },
  ip: { fill: UNIFIED_ASSET_META.ip.color, stroke: UNIFIED_ASSET_META.ip.stroke },
  subdomain: { fill: UNIFIED_ASSET_META.subdomain.color, stroke: UNIFIED_ASSET_META.subdomain.stroke },
  site: { fill: UNIFIED_ASSET_META.app.color, stroke: UNIFIED_ASSET_META.app.stroke },
  app: { fill: UNIFIED_ASSET_META.app.color, stroke: UNIFIED_ASSET_META.app.stroke },
  service: { fill: UNIFIED_ASSET_META.service.color, stroke: UNIFIED_ASSET_META.service.stroke },
  endpoint: { fill: UNIFIED_ASSET_META.endpoint.color, stroke: UNIFIED_ASSET_META.endpoint.stroke },
  parameter: { fill: UNIFIED_ASSET_META.endpoint.color, stroke: UNIFIED_ASSET_META.endpoint.stroke },
  fingerprint: { fill: UNIFIED_ASSET_META.app.color, stroke: UNIFIED_ASSET_META.app.stroke },
  credential_ref: { fill: UNIFIED_ASSET_META.company.color, stroke: UNIFIED_ASSET_META.company.stroke },
};

const TEST_STATUS_RING_COLORS: Record<string, string> = {
  tested: "#34d399",
  in_progress: "#f59e0b",
  testing: "#f59e0b",
  untested: "#71717a",
  out_of_scope: "#52525b",
};

function shortLabel(text: string, max = 22): string {
  const clean = text.replace(/^https?:\/\//i, "").replace(/\/$/, "");
  return clean.length <= max ? clean : `${clean.slice(0, max - 1)}…`;
}

/**
 * High-DPI Canvas 2D + Demand-Driven RAF Global Asset Situation Graph.
 * - Zero SVG DOM nodes & zero `<feDropShadow>` software blur overhead
 * - Stops RAF completely when settled (0.0% idle CPU)
 * - Smooth 60fps pan/zoom/drag even with 2,000+ asset nodes
 */
export const ForceGraphCanvas: React.FC<ForceGraphCanvasProps> = ({
  nodes,
  forceNodes,
  forceEdges,
  selectedNodeId,
  focusRequestSeq,
  focusTargetNodeId,
  activeSeverities,
  filterPendingVerify = false,
  topLeftOverlay,
  onToggleSeverity,
  onClearSeverities,
  onSelectNode,
  onLaunchWithTarget,
}) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);

  const [layoutMode, setLayoutMode] = useState<GraphLayoutMode>("force");
  const [hoveredNodeId, setHoveredNodeId] = useState<string | null>(null);
  const [dimUnrelated, setDimUnrelated] = useState<boolean>(true);
  const [zoomPct, setZoomPct] = useState<number>(100);

  // Refs read directly inside the Canvas render loop (zero React re-renders per frame)
  const viewportRef = useRef<{ w: number; h: number }>({ w: 800, h: 600 });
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

  const dragRef = useRef<{
    kind: "pan" | "node";
    nodeId?: string;
    startClientX: number;
    startClientY: number;
    startTx: number;
    startTy: number;
    moved: boolean;
  } | null>(null);

  const rafIdRef = useRef<number>(0);
  const dirtyRef = useRef<boolean>(true);
  const lastZoomReportRef = useRef<number>(0);

  const enrichedById = useMemo(() => {
    const m = new Map<string, EnrichedAssetNode>();
    for (const e of nodes) m.set(e.node.id, e);
    return m;
  }, [nodes]);

  const selectedEnriched = selectedNodeId ? enrichedById.get(selectedNodeId) ?? null : null;
  const focalId = hoveredNodeId ?? (dimUnrelated ? selectedNodeId : null);
  const oneHopSet = useMemo(() => {
    if (!focalId) return null;
    return computeOneHopNeighborhood(focalId, forceEdges);
  }, [focalId, forceEdges]);

  // Keep latest render-state values in refs so the demand-driven painter stays stable
  const renderStateRef = useRef({
    nodes,
    forceEdges,
    enrichedById,
    selectedNodeId,
    hoveredNodeId,
    oneHopSet,
  });
  renderStateRef.current = {
    nodes,
    forceEdges,
    enrichedById,
    selectedNodeId,
    hoveredNodeId,
    oneHopSet,
  };

  // Pure Canvas 2D painter (single pass, zero DOM mutations)
  const paintCanvas = useCallback(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const { w, h } = viewportRef.current;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const targetW = Math.max(1, Math.round(w * dpr));
    const targetH = Math.max(1, Math.round(h * dpr));
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }

    const isLight =
      typeof document !== "undefined" &&
      document.documentElement.classList.contains("light");

    ctx.save();
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);

    const { tx, ty, scale } = cameraRef.current;
    ctx.translate(tx, ty);
    ctx.scale(scale, scale);

    const {
      nodes: curNodes,
      forceEdges: curEdges,
      selectedNodeId: selId,
      hoveredNodeId: hovId,
      oneHopSet: hopSet,
    } = renderStateRef.current;
    const pos = positionsRef.current;

    // Viewport world bounds for fast frustum culling
    const padWorld = 80 / Math.max(scale, 0.2);
    const viewMinX = -tx / scale - padWorld;
    const viewMaxX = (w - tx) / scale + padWorld;
    const viewMinY = -ty / scale - padWorld;
    const viewMaxY = (h - ty) / scale + padWorld;

    // 1. Draw Edges
    ctx.lineCap = "round";
    for (let i = 0; i < curEdges.length; i++) {
      const e = curEdges[i];
      const a = pos.get(e.source);
      const b = pos.get(e.target);
      if (!a || !b) continue;
      if (
        (a.x < viewMinX && b.x < viewMinX) ||
        (a.x > viewMaxX && b.x > viewMaxX) ||
        (a.y < viewMinY && b.y < viewMinY) ||
        (a.y > viewMaxY && b.y > viewMaxY)
      ) {
        continue;
      }

      const highlighted =
        !hopSet || (hopSet.has(e.source) && hopSet.has(e.target));
      ctx.globalAlpha = highlighted ? (e.kind === "cross_ref" ? 0.68 : 0.42) : 0.08;
      ctx.strokeStyle =
        e.kind === "cross_ref"
          ? "#38bdf8"
          : isLight
            ? "#64748b"
            : "#94a3b8";
      ctx.lineWidth = (highlighted ? 1.35 : 0.85) / Math.max(scale, 0.6);
      if (e.kind === "cross_ref") {
        ctx.setLineDash([4 / scale, 3 / scale]);
      } else {
        ctx.setLineDash([]);
      }
      ctx.beginPath();
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.stroke();
    }
    ctx.setLineDash([]);

    // 2. Draw Nodes
    const showLabelsThreshold = curNodes.length > 300 ? 0.72 : 0.45;
    const labelColor = isLight ? "#0f172a" : "#e2e8f0";
    const subLabelColor = isLight ? "#475569" : "#94a3b8";

    for (let i = 0; i < curNodes.length; i++) {
      const item = curNodes[i];
      const id = item.node.id;
      const pt = pos.get(id);
      if (!pt) continue;
      if (pt.x < viewMinX || pt.x > viewMaxX || pt.y < viewMinY || pt.y > viewMaxY) {
        continue;
      }

      const r = item.radius;
      const isSelected = id === selId;
      const isHovered = id === hovId;
      const inFocus = !hopSet || hopSet.has(id);

      const sevPalette = item.highestSeverity ? SEV_COLORS[item.highestSeverity] : null;
      const unifiedBucket = mapAssetNodeToBucket(item.node);
      const typePalette =
        (unifiedBucket ? TYPE_COLORS[unifiedBucket] : null) ??
        TYPE_COLORS[item.node.asset_type] ??
        TYPE_COLORS.site;
      const statusRing =
        TEST_STATUS_RING_COLORS[item.node.test_status] ?? TEST_STATUS_RING_COLORS.untested;
      const fill = typePalette.fill;
      const stroke = isSelected
        ? "#ffffff"
        : sevPalette
          ? sevPalette.stroke
          : statusRing;

      ctx.globalAlpha = inFocus ? 1 : 0.2;

      // Lightweight halo ring (zero expensive Gaussian blur filter!)
      if (sevPalette || isSelected || isHovered) {
        ctx.beginPath();
        ctx.arc(pt.x, pt.y, r + (isSelected ? 7 : 5.5), 0, Math.PI * 2);
        ctx.fillStyle = sevPalette
          ? sevPalette.glow
          : isSelected
            ? "rgba(255,255,255,0.2)"
            : "rgba(148,163,184,0.18)";
        ctx.fill();
      }

      // Suspected honeypot amber dashed outer ring
      if (item.suspectedHoneypot) {
        ctx.save();
        ctx.beginPath();
        ctx.setLineDash([4, 3]);
        ctx.arc(pt.x, pt.y, r + 5.5, 0, Math.PI * 2);
        ctx.strokeStyle = "#f59e0b";
        ctx.lineWidth = 1.8;
        ctx.stroke();
        ctx.restore();
      }

      // Main node circle (fill = unified asset type color; stroke = test status ring)
      ctx.beginPath();
      ctx.arc(pt.x, pt.y, r, 0, Math.PI * 2);
      ctx.fillStyle = fill;
      ctx.fill();
      ctx.lineWidth = isSelected ? 2.8 : isHovered ? 2.4 : 2.1;
      ctx.strokeStyle = stroke;
      ctx.stroke();

      // Vulnerability count badge in aligned severity color
      if (item.vulns.length > 0) {
        const badgeR = Math.max(5.5, Math.min(8, r * 0.55));
        const bx = pt.x + r * 0.78;
        const by = pt.y - r * 0.78;
        ctx.beginPath();
        ctx.arc(bx, by, badgeR, 0, Math.PI * 2);
        ctx.fillStyle = sevPalette ? sevPalette.fill : "#fb7185";
        ctx.fill();
        ctx.strokeStyle = isLight ? "#ffffff" : "#090c11";
        ctx.lineWidth = 1.2;
        ctx.stroke();
        ctx.fillStyle = "#ffffff";
        ctx.font = `700 ${Math.max(8, Math.round(badgeR * 1.15))}px ui-monospace, SFMono-Regular, Menlo, monospace`;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText(String(item.vulns.length), bx, by + 0.5);
      }

      // Manual override lock dot (top-right amber pip)
      if (item.node.manual_override) {
        ctx.beginPath();
        ctx.arc(pt.x + r * 0.72, pt.y - r * 0.72, 3.6, 0, Math.PI * 2);
        ctx.fillStyle = "#fbbf24";
        ctx.fill();
        ctx.strokeStyle = isLight ? "#ffffff" : "#090c11";
        ctx.lineWidth = 1;
        ctx.stroke();
      }

      // Node label (drawn when zoomed in, selected, hovered, or high-tier hub)
      const shouldDrawLabel =
        isSelected ||
        isHovered ||
        scale >= showLabelsThreshold ||
        item.node.asset_type === "root_domain" ||
        item.vulns.length > 0;
      if (shouldDrawLabel) {
        const fontSize = Math.max(9.5, Math.min(12.5, 11 / Math.sqrt(Math.max(scale, 0.5))));
        ctx.font = `${isSelected || isHovered ? "600" : "500"} ${fontSize.toFixed(1)}px ui-monospace, SFMono-Regular, Menlo, monospace`;
        ctx.textAlign = "center";
        ctx.textBaseline = "top";
        ctx.fillStyle = isSelected || isHovered ? labelColor : subLabelColor;
        ctx.fillText(shortLabel(item.node.display_name, isSelected ? 34 : 22), pt.x, pt.y + r + 5);
      }
    }

    ctx.restore();
  }, []);

  // Demand-driven RAF scheduler: runs ONLY when physics, animation, or dirty paint is active!
  const requestDraw = useCallback(() => {
    dirtyRef.current = true;
    if (rafIdRef.current !== 0) return;

    const step = (now: number) => {
      rafIdRef.current = 0;
      let keepGoing = false;

      // 1. Camera interpolation
      const camAnim = cameraAnimRef.current;
      if (camAnim) {
        const rawT = Math.min(1, (now - camAnim.startTime) / camAnim.duration);
        const t = 1 - Math.pow(1 - rawT, 3);
        cameraRef.current = {
          tx: camAnim.start.tx + (camAnim.target.tx - camAnim.start.tx) * t,
          ty: camAnim.start.ty + (camAnim.target.ty - camAnim.start.ty) * t,
          scale: camAnim.start.scale + (camAnim.target.scale - camAnim.start.scale) * t,
        };
        dirtyRef.current = true;
        if (rawT >= 1) {
          cameraAnimRef.current = null;
          setZoomPct(Math.round(cameraRef.current.scale * 100));
        } else {
          keepGoing = true;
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
        dirtyRef.current = true;
        if (rawT >= 1) {
          layoutTweenRef.current = null;
        } else {
          keepGoing = true;
        }
      } else if (layoutModeRef.current === "force") {
        const sim = simRef.current;
        if (sim.isActive()) {
          sim.tick();
          for (let i = 0; i < sim.nodes.length; i++) {
            const n = sim.nodes[i];
            positionsRef.current.set(n.id, { x: n.x, y: n.y });
          }
          dirtyRef.current = true;
          if (sim.isActive()) {
            keepGoing = true;
          }
        }
      }

      if (dirtyRef.current) {
        dirtyRef.current = false;
        paintCanvas();
      }

      if (now - lastZoomReportRef.current > 140) {
        const pct = Math.round(cameraRef.current.scale * 100);
        setZoomPct((prev) => (prev === pct ? prev : pct));
        lastZoomReportRef.current = now;
      }

      if (keepGoing) {
        rafIdRef.current = requestAnimationFrame(step);
      }
    };

    rafIdRef.current = requestAnimationFrame(step);
  }, [paintCanvas]);

  useEffect(() => {
    return () => {
      if (rafIdRef.current) {
        cancelAnimationFrame(rafIdRef.current);
        rafIdRef.current = 0;
      }
    };
  }, []);

  const animateCameraTo = useCallback(
    (target: CameraState, duration = 320) => {
      cameraAnimRef.current = {
        start: { ...cameraRef.current },
        target,
        startTime: performance.now(),
        duration,
      };
      requestDraw();
    },
    [requestDraw],
  );

  const fitToView = useCallback(
    (animate = true) => {
      const box = containerRef.current?.getBoundingClientRect();
      const w = box?.width || viewportRef.current.w || 800;
      const h = box?.height || viewportRef.current.h || 600;
      const pos = positionsRef.current;

      if (pos.size === 0) {
        const next = { tx: w / 2, ty: h / 2, scale: 1 };
        if (animate) animateCameraTo(next, 260);
        else {
          cameraRef.current = next;
          setZoomPct(100);
          requestDraw();
        }
        return;
      }

      let minX = Infinity;
      let maxX = -Infinity;
      let minY = Infinity;
      let maxY = -Infinity;
      pos.forEach((pt, id) => {
        const r = (renderStateRef.current.enrichedById.get(id)?.radius ?? 18) + 34;
        if (pt.x - r < minX) minX = pt.x - r;
        if (pt.x + r > maxX) maxX = pt.x + r;
        if (pt.y - r < minY) minY = pt.y - r;
        if (pt.y + r > maxY) maxY = pt.y + r;
      });

      const gw = Math.max(120, maxX - minX);
      const gh = Math.max(120, maxY - minY);
      const scale = Math.min(
        1.45,
        Math.max(0.24, Math.min((w - 72) / gw, (h - 92) / gh)),
      );
      const cx = (minX + maxX) / 2;
      const cy = (minY + maxY) / 2;
      const target: CameraState = {
        tx: w / 2 - cx * scale,
        ty: h / 2 - cy * scale - 14,
        scale,
      };
      if (animate) {
        animateCameraTo(target, 320);
      } else {
        cameraRef.current = target;
        setZoomPct(Math.round(scale * 100));
        requestDraw();
      }
    },
    [animateCameraTo, requestDraw],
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
        320,
      );
    },
    [animateCameraTo],
  );

  // Track container resize cleanly WITHOUT resetting or reheating physics simulation
  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      const rect = entries[0]?.contentRect;
      if (!rect || rect.width < 10 || rect.height < 10) return;
      const prev = viewportRef.current;
      const dx = (rect.width - prev.w) / 2;
      const dy = (rect.height - prev.h) / 2;
      viewportRef.current = { w: rect.width, h: rect.height };
      if (prev.w > 0 && (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5)) {
        cameraRef.current = {
          ...cameraRef.current,
          tx: cameraRef.current.tx + dx,
          ty: cameraRef.current.ty + dy,
        };
      }
      requestDraw();
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [requestDraw]);

  // Sync simulation graph whenever filtered nodes/edges change (ARTEX/Obsidian zero-jitter placement + persisted pins)
  const hasFittedInitialRef = useRef(false);
  const pinnedCoordsRef = useRef<Map<string, { x: number; y: number }>>(new Map());
  const PIN_STORAGE_KEY = "handler.situationGraph.pins.v1";

  useEffect(() => {
    try {
      const raw = localStorage.getItem(PIN_STORAGE_KEY);
      if (raw) {
        const parsed = JSON.parse(raw) as Record<string, { x: number; y: number }>;
        for (const [k, v] of Object.entries(parsed)) {
          if (v && Number.isFinite(v.x) && Number.isFinite(v.y)) {
            pinnedCoordsRef.current.set(k, v);
          }
        }
      }
    } catch {
      // ignore storage errors
    }
  }, []);

  useEffect(() => {
    const sim = simRef.current;
    const prevCount = sim.nodes.length;
    const prevIds = new Set(sim.nodes.map((n) => n.id));
    const topologyChanged =
      prevCount === 0 ||
      forceNodes.length !== prevCount ||
      forceNodes.some((n) => !prevIds.has(n.id));

    sim.setGraph(forceNodes, forceEdges, prevCount > 0);
    // Restore user-dragged coordinates so reopening or live polling never snaps nodes back
    for (const [id, pt] of pinnedCoordsRef.current.entries()) {
      sim.pinNode(id, pt.x, pt.y);
    }
    if (topologyChanged) {
      // Converge layout smoothly BEFORE initial paint/fit so opening the graph has zero bounce
      sim.warmup(prevCount === 0 ? 120 : 20, prevCount === 0 ? 55 : 16);
      if (prevCount === 0) {
        sim.alpha = 0;
      }
    }

    if (layoutModeRef.current === "layered") {
      positionsRef.current = computeLayeredPositions(forceNodes, forceEdges);
    } else {
      const nextPos = new Map<string, { x: number; y: number }>();
      for (const n of sim.nodes) nextPos.set(n.id, { x: n.x, y: n.y });
      positionsRef.current = nextPos;
    }

    if (!hasFittedInitialRef.current && forceNodes.length > 0) {
      hasFittedInitialRef.current = true;
      fitToView(false);
    } else {
      requestDraw();
    }
  }, [forceNodes, forceEdges, fitToView, requestDraw]);

  // Repaint on visual highlight changes (selection, hover, dim toggle)
  useEffect(() => {
    requestDraw();
  }, [selectedNodeId, hoveredNodeId, dimUnrelated, oneHopSet, requestDraw]);

  // Smooth center when user clicks a node in the left tree
  useEffect(() => {
    if (focusRequestSeq > 0 && focusTargetNodeId) {
      setDimUnrelated(true);
      centerOnNode(focusTargetNodeId);
    }
  }, [focusRequestSeq, focusTargetNodeId, centerOnNode]);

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
          duration: 360,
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
      requestDraw();
      window.setTimeout(() => fitToView(true), 120);
    },
    [forceEdges, forceNodes, fitToView, requestDraw],
  );

  // Hit-test world coordinates against rendered nodes (reverse order = top-most first)
  const hitTestNode = useCallback((clientX: number, clientY: number): string | null => {
    const box = canvasRef.current?.getBoundingClientRect();
    if (!box) return null;
    const cam = cameraRef.current;
    const wx = (clientX - box.left - cam.tx) / cam.scale;
    const wy = (clientY - box.top - cam.ty) / cam.scale;
    const list = renderStateRef.current.nodes;
    const pos = positionsRef.current;
    const hitPad = 4 / Math.max(cam.scale, 0.5);
    for (let i = list.length - 1; i >= 0; i--) {
      const item = list[i];
      const pt = pos.get(item.node.id);
      if (!pt) continue;
      const dx = wx - pt.x;
      const dy = wy - pt.y;
      const r = item.radius + hitPad;
      if (dx * dx + dy * dy <= r * r) {
        return item.node.id;
      }
    }
    return null;
  }, []);

  const handleWheel = useCallback(
    (e: React.WheelEvent<HTMLCanvasElement>) => {
      e.preventDefault();
      cameraAnimRef.current = null;
      const box = canvasRef.current?.getBoundingClientRect();
      if (!box) return;
      const mx = e.clientX - box.left;
      const my = e.clientY - box.top;
      const cam = cameraRef.current;
      const factor = e.deltaY < 0 ? 1.12 : 0.89;
      const nextScale = Math.min(3.2, Math.max(0.2, cam.scale * factor));
      const wx = (mx - cam.tx) / cam.scale;
      const wy = (my - cam.ty) / cam.scale;
      cameraRef.current = {
        tx: mx - wx * nextScale,
        ty: my - wy * nextScale,
        scale: nextScale,
      };
      setZoomPct(Math.round(nextScale * 100));
      requestDraw();
    },
    [requestDraw],
  );

  const handleZoomStep = useCallback(
    (factor: number) => {
      const box = containerRef.current?.getBoundingClientRect();
      const cx = (box?.width || viewportRef.current.w) / 2;
      const cy = (box?.height || viewportRef.current.h) / 2;
      const cam = cameraRef.current;
      const nextScale = Math.min(3.2, Math.max(0.2, cam.scale * factor));
      const wx = (cx - cam.tx) / cam.scale;
      const wy = (cy - cam.ty) / cam.scale;
      animateCameraTo(
        {
          tx: cx - wx * nextScale,
          ty: cy - wy * nextScale,
          scale: nextScale,
        },
        200,
      );
    },
    [animateCameraTo],
  );

  const handlePointerDown = useCallback(
    (e: React.PointerEvent<HTMLCanvasElement>) => {
      if (e.button !== 0) return;
      cameraAnimRef.current = null;
      const hitId = hitTestNode(e.clientX, e.clientY);
      e.currentTarget.setPointerCapture(e.pointerId);
      if (hitId) {
        dragRef.current = {
          kind: "node",
          nodeId: hitId,
          startClientX: e.clientX,
          startClientY: e.clientY,
          startTx: cameraRef.current.tx,
          startTy: cameraRef.current.ty,
          moved: false,
        };
      } else {
        dragRef.current = {
          kind: "pan",
          startClientX: e.clientX,
          startClientY: e.clientY,
          startTx: cameraRef.current.tx,
          startTy: cameraRef.current.ty,
          moved: false,
        };
      }
    },
    [hitTestNode],
  );

  const handlePointerMove = useCallback(
    (e: React.PointerEvent<HTMLCanvasElement>) => {
      const drag = dragRef.current;
      if (!drag) {
        const hit = hitTestNode(e.clientX, e.clientY);
        setHoveredNodeId((prev) => (prev === hit ? prev : hit));
        return;
      }

      const dx = e.clientX - drag.startClientX;
      const dy = e.clientY - drag.startClientY;
      if (!drag.moved && Math.abs(dx) + Math.abs(dy) > 3) {
        drag.moved = true;
      }

      if (drag.kind === "pan") {
        cameraRef.current = {
          ...cameraRef.current,
          tx: drag.startTx + dx,
          ty: drag.startTy + dy,
        };
        requestDraw();
      } else if (drag.kind === "node" && drag.nodeId) {
        const box = canvasRef.current?.getBoundingClientRect();
        if (!box) return;
        const cam = cameraRef.current;
        const wx = (e.clientX - box.left - cam.tx) / cam.scale;
        const wy = (e.clientY - box.top - cam.ty) / cam.scale;
        positionsRef.current.set(drag.nodeId, { x: wx, y: wy });
        if (layoutModeRef.current === "force") {
          // Obsidian-style damped direct drag: pin moved node directly WITHOUT violent whole-graph reheat!
          simRef.current.pinNode(drag.nodeId, wx, wy);
        }
        requestDraw();
      }
    },
    [hitTestNode, requestDraw],
  );

  const handlePointerUp = useCallback(
    (e: React.PointerEvent<HTMLCanvasElement>) => {
      const drag = dragRef.current;
      dragRef.current = null;
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
      if (!drag) return;

      if (drag.kind === "node" && drag.nodeId) {
        if (drag.moved) {
          // Keep dragged node smoothly settled at drop point & persist coordinates (zero snap-back!)
          const settled = positionsRef.current.get(drag.nodeId);
          if (settled) {
            pinnedCoordsRef.current.set(drag.nodeId, settled);
            try {
              const obj: Record<string, { x: number; y: number }> = {};
              for (const [k, v] of pinnedCoordsRef.current.entries()) obj[k] = v;
              localStorage.setItem(PIN_STORAGE_KEY, JSON.stringify(obj));
            } catch {
              // ignore storage quota errors
            }
          }
        } else {
          onSelectNode(drag.nodeId);
          setDimUnrelated(true);
          centerOnNode(drag.nodeId);
        }
      } else if (drag.kind === "pan" && !drag.moved) {
        setDimUnrelated(false);
      }
    },
    [centerOnNode, onSelectNode],
  );

  const handleDoubleClick = useCallback(
    (e: React.MouseEvent<HTMLCanvasElement>) => {
      const hitId = hitTestNode(e.clientX, e.clientY);
      if (hitId && onLaunchWithTarget) {
        const item = renderStateRef.current.enrichedById.get(hitId);
        if (item) onLaunchWithTarget(item.node.display_name);
      }
    },
    [hitTestNode, onLaunchWithTarget],
  );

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

      {/* Top-Left Legend / Status HUD */}
      <div className="pointer-events-none absolute top-3.5 left-3.5 z-10 flex flex-col items-start gap-2">
        {topLeftOverlay ? (
          <div className="pointer-events-auto">{topLeftOverlay}</div>
        ) : (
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
        )}

        <div className="flex items-center gap-1.5 flex-wrap">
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

      {/* Empty State or High-DPI Canvas 2D Graph */}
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
        <canvas
          ref={canvasRef}
          className={`w-full h-full touch-none block ${
            hoveredNodeId ? "cursor-pointer" : "cursor-grab active:cursor-grabbing"
          }`}
          onWheel={handleWheel}
          onPointerDown={handlePointerDown}
          onPointerMove={handlePointerMove}
          onPointerUp={handlePointerUp}
          onPointerCancel={handlePointerUp}
          onPointerLeave={() => setHoveredNodeId(null)}
          onDoubleClick={handleDoubleClick}
        />
      )}

      {/* Compact Hover Tooltip */}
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
