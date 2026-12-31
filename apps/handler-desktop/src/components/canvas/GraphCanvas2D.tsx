import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Download, LocateFixed, Maximize2, Minimize2, ZoomIn, ZoomOut } from "lucide-react";

export interface GraphCanvasNode {
  id: string;
  label: string;
  subtitle?: string;
  category: string;
  severity?: "critical" | "high" | "medium" | "low" | "info" | "confirmed" | "verify" | "stale";
  lockedBy?: string | null;
  x?: number;
  y?: number;
  radius?: number;
}

export interface GraphCanvasEdge {
  id: string;
  source: string;
  target: string;
  label?: string;
}

interface PositionedNode extends GraphCanvasNode {
  x: number;
  y: number;
  r: number;
}

interface Bounds {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Lightweight Quadtree spatial index for O(log N) hit-testing at 2,000+ nodes / 60fps. */
export class Quadtree {
  private readonly capacity = 8;
  private readonly maxDepth = 10;
  private items: PositionedNode[] = [];
  private children: [Quadtree, Quadtree, Quadtree, Quadtree] | null = null;

  constructor(
    private readonly bounds: Bounds,
    private readonly depth = 0,
  ) {}

  private contains(node: PositionedNode): boolean {
    return (
      node.x >= this.bounds.x &&
      node.x <= this.bounds.x + this.bounds.w &&
      node.y >= this.bounds.y &&
      node.y <= this.bounds.y + this.bounds.h
    );
  }

  private intersects(rx: number, ry: number, rw: number, rh: number): boolean {
    return !(
      rx > this.bounds.x + this.bounds.w ||
      rx + rw < this.bounds.x ||
      ry > this.bounds.y + this.bounds.h ||
      ry + rh < this.bounds.y
    );
  }

  private subdivide(): void {
    const { x, y, w, h } = this.bounds;
    const hw = w / 2;
    const hh = h / 2;
    const d = this.depth + 1;
    this.children = [
      new Quadtree({ x, y, w: hw, h: hh }, d),
      new Quadtree({ x: x + hw, y, w: hw, h: hh }, d),
      new Quadtree({ x, y: y + hh, w: hw, h: hh }, d),
      new Quadtree({ x: x + hw, y: y + hh, w: hw, h: hh }, d),
    ];
    for (const item of this.items) {
      for (const child of this.children) {
        if (child.insert(item)) break;
      }
    }
    this.items = [];
  }

  insert(node: PositionedNode): boolean {
    if (!this.contains(node)) return false;
    if (!this.children) {
      if (this.items.length < this.capacity || this.depth >= this.maxDepth) {
        this.items.push(node);
        return true;
      }
      this.subdivide();
    }
    if (this.children) {
      for (const child of this.children) {
        if (child.insert(node)) return true;
      }
    }
    return false;
  }

  queryPoint(wx: number, wy: number, pad = 22): PositionedNode | null {
    const rx = wx - pad;
    const ry = wy - pad;
    const rw = pad * 2;
    const rh = pad * 2;
    const candidates: PositionedNode[] = [];
    this.collectInRect(rx, ry, rw, rh, candidates);

    let best: PositionedNode | null = null;
    let bestDistSq = Infinity;
    for (const n of candidates) {
      const dx = n.x - wx;
      const dy = n.y - wy;
      const d2 = dx * dx + dy * dy;
      const hitR = n.r + 6;
      if (d2 <= hitR * hitR && d2 < bestDistSq) {
        bestDistSq = d2;
        best = n;
      }
    }
    return best;
  }

  private collectInRect(
    rx: number,
    ry: number,
    rw: number,
    rh: number,
    out: PositionedNode[],
  ): void {
    if (!this.intersects(rx, ry, rw, rh)) return;
    if (!this.children) {
      for (const item of this.items) {
        if (item.x >= rx && item.x <= rx + rw && item.y >= ry && item.y <= ry + rh) {
          out.push(item);
        }
      }
      return;
    }
    for (const child of this.children) {
      child.collectInRect(rx, ry, rw, rh, out);
    }
  }
}

/** Deterministic layered + radial layout that scales smoothly to 2,000+ nodes in <12ms. */
function computeLayout(
  nodes: GraphCanvasNode[],
  edges: GraphCanvasEdge[],
  mode: "motivation" | "situation",
): PositionedNode[] {
  if (nodes.length === 0) return [];
  const inDegree = new Map<string, number>();
  const childrenMap = new Map<string, string[]>();
  for (const n of nodes) {
    inDegree.set(n.id, 0);
    childrenMap.set(n.id, []);
  }
  for (const e of edges) {
    if (inDegree.has(e.target) && childrenMap.has(e.source)) {
      inDegree.set(e.target, (inDegree.get(e.target) ?? 0) + 1);
      childrenMap.get(e.source)!.push(e.target);
    }
  }

  // BFS depth layers for Motivation DAG; concentric rings for Situation Asset Graph
  const depthMap = new Map<string, number>();
  const queue: string[] = [];
  for (const n of nodes) {
    if ((inDegree.get(n.id) ?? 0) === 0) {
      depthMap.set(n.id, 0);
      queue.push(n.id);
    }
  }
  if (queue.length === 0 && nodes.length > 0) {
    depthMap.set(nodes[0].id, 0);
    queue.push(nodes[0].id);
  }
  let head = 0;
  while (head < queue.length) {
    const cur = queue[head++];
    const d = depthMap.get(cur) ?? 0;
    for (const nxt of childrenMap.get(cur) ?? []) {
      if (!depthMap.has(nxt)) {
        depthMap.set(nxt, d + 1);
        queue.push(nxt);
      }
    }
  }
  for (const n of nodes) {
    if (!depthMap.has(n.id)) depthMap.set(n.id, 1);
  }

  const layers = new Map<number, GraphCanvasNode[]>();
  for (const n of nodes) {
    const d = depthMap.get(n.id) ?? 0;
    const arr = layers.get(d) ?? [];
    arr.push(n);
    layers.set(d, arr);
  }

  const positioned: PositionedNode[] = [];
  if (mode === "motivation") {
    const sortedDepths = Array.from(layers.keys()).sort((a, b) => a - b);
    for (const d of sortedDepths) {
      const list = layers.get(d) ?? [];
      const spacingX = Math.max(150, Math.min(220, 1400 / Math.max(1, list.length)));
      const startX = -((list.length - 1) * spacingX) / 2;
      list.forEach((n, idx) => {
        positioned.push({
          ...n,
          x: n.x ?? startX + idx * spacingX,
          y: n.y ?? d * 130,
          r: n.radius ?? (n.category === "group" ? 20 : 14),
        });
      });
    }
  } else {
    // Concentric radial spiral layout for Global Asset Situation Graph (handles 2000+ cleanly)
    const sortedDepths = Array.from(layers.keys()).sort((a, b) => a - b);
    for (const d of sortedDepths) {
      const list = layers.get(d) ?? [];
      const ringRadius = d === 0 ? 0 : 120 + d * 135 + Math.sqrt(list.length) * 28;
      list.forEach((n, idx) => {
        const angle = (idx / Math.max(1, list.length)) * Math.PI * 2 + d * 0.45;
        const rJitter = list.length > 24 ? (idx % 3) * 28 : 0;
        positioned.push({
          ...n,
          x: n.x ?? Math.cos(angle) * (ringRadius + rJitter),
          y: n.y ?? Math.sin(angle) * (ringRadius + rJitter),
          r: n.radius ?? (n.severity === "critical" || n.severity === "high" ? 15 : 11),
        });
      });
    }
  }

  return positioned;
}

function colorForNode(node: PositionedNode): string {
  switch (node.severity) {
    case "critical":
      return "#f43f5e";
    case "high":
      return "#fb923c";
    case "medium":
      return "#fbbf24";
    case "low":
      return "#38bdf8";
    case "confirmed":
      return "#10b981";
    case "verify":
      return "#f59e0b";
    case "stale":
      return "#64748b";
    default:
      break;
  }
  switch (node.category.toLowerCase()) {
    case "domain":
    case "entity":
      return "#38bdf8";
    case "site":
    case "analysis":
      return "#a78bfa";
    case "endpoint":
    case "capability":
      return "#34d399";
    case "finding":
      return "#f43f5e";
    case "group":
      return "#818cf8";
    default:
      return "#94a3b8";
  }
}

export interface GraphCanvas2DProps {
  mode: "motivation" | "situation";
  title?: string;
  nodes: GraphCanvasNode[];
  edges: GraphCanvasEdge[];
  selectedNodeId?: string | null;
  onSelectNode?: (node: GraphCanvasNode | null) => void;
  onExportPng?: (dataUrl: string) => void;
  className?: string;
}

export const GraphCanvas2D: React.FC<GraphCanvas2DProps> = ({
  mode,
  title,
  nodes,
  edges,
  selectedNodeId,
  onSelectNode,
  onExportPng,
  className = "",
}) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [hoveredNode, setHoveredNode] = useState<PositionedNode | null>(null);
  const [zoomDisplay, setZoomDisplay] = useState(100);
  const [showMinimap, setShowMinimap] = useState(true);

  const positioned = useMemo(() => computeLayout(nodes, edges, mode), [nodes, edges, mode]);

  // Mutable simulation/camera state for zero-React-rerender 60fps interaction
  const posNodesRef = useRef<PositionedNode[]>([]);
  const nodeMapRef = useRef<Map<string, PositionedNode>>(new Map());
  const adjacencyRef = useRef<Map<string, Set<string>>>(new Map());
  const quadtreeRef = useRef<Quadtree | null>(null);
  const cameraRef = useRef({ x: 0, y: 0, scale: 1 });
  const dragRef = useRef<{
    kind: "pan" | "node";
    node?: PositionedNode;
    startX: number;
    startY: number;
    camX: number;
    camY: number;
  } | null>(null);
  const hoverIdRef = useRef<string | null>(null);
  const selectedIdRef = useRef<string | null>(selectedNodeId ?? null);
  const dirtyRef = useRef(true);
  const rafRef = useRef<number | null>(null);

  selectedIdRef.current = selectedNodeId ?? null;

  const rebuildQuadtree = useCallback(() => {
    const list = posNodesRef.current;
    if (list.length === 0) {
      quadtreeRef.current = null;
      return;
    }
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    for (const n of list) {
      if (n.x < minX) minX = n.x;
      if (n.y < minY) minY = n.y;
      if (n.x > maxX) maxX = n.x;
      if (n.y > maxY) maxY = n.y;
    }
    const qt = new Quadtree({
      x: minX - 100,
      y: minY - 100,
      w: Math.max(200, maxX - minX + 200),
      h: Math.max(200, maxY - minY + 200),
    });
    for (const n of list) qt.insert(n);
    quadtreeRef.current = qt;
  }, []);

  const markDirty = useCallback(() => {
    dirtyRef.current = true;
  }, []);

  const fitView = useCallback(() => {
    const el = containerRef.current;
    const list = posNodesRef.current;
    if (!el || list.length === 0) {
      cameraRef.current = { x: 0, y: 0, scale: 1 };
      setZoomDisplay(100);
      markDirty();
      return;
    }
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    for (const n of list) {
      if (n.x < minX) minX = n.x;
      if (n.y < minY) minY = n.y;
      if (n.x > maxX) maxX = n.x;
      if (n.y > maxY) maxY = n.y;
    }
    const bw = Math.max(120, maxX - minX + 160);
    const bh = Math.max(120, maxY - minY + 160);
    const rect = el.getBoundingClientRect();
    const scale = Math.max(0.15, Math.min(1.6, Math.min(rect.width / bw, rect.height / bh) * 0.9));
    const cx = (minX + maxX) / 2;
    const cy = (minY + maxY) / 2;
    cameraRef.current = {
      x: rect.width / 2 - cx * scale,
      y: rect.height / 2 - cy * scale,
      scale,
    };
    setZoomDisplay(Math.round(scale * 100));
    markDirty();
  }, [markDirty]);

  // ARTEX-style incremental zero-jitter node merge: preserve manually dragged coordinates across updates!
  const hasFittedRef = useRef(false);
  useEffect(() => {
    const prevById = nodeMapRef.current;
    const prevCount = prevById.size;
    posNodesRef.current = positioned.map((n) => {
      const existing = prevById.get(n.id);
      return existing ? { ...n, x: existing.x, y: existing.y } : { ...n };
    });
    const nm = new Map<string, PositionedNode>();
    for (const n of posNodesRef.current) nm.set(n.id, n);
    nodeMapRef.current = nm;

    const adj = new Map<string, Set<string>>();
    for (const e of edges) {
      if (!adj.has(e.source)) adj.set(e.source, new Set());
      if (!adj.has(e.target)) adj.set(e.target, new Set());
      adj.get(e.source)!.add(e.target);
      adj.get(e.target)!.add(e.source);
    }
    adjacencyRef.current = adj;
    rebuildQuadtree();
    if (!hasFittedRef.current && posNodesRef.current.length > 0) {
      hasFittedRef.current = true;
      fitView();
    } else if (prevCount === 0 && posNodesRef.current.length > 0) {
      fitView();
    } else {
      markDirty();
    }
  }, [positioned, edges, rebuildQuadtree, fitView, markDirty]);

  // Render loop — strictly dirty-flagged requestAnimationFrame (0% idle CPU)
  useEffect(() => {
    let active = true;

    const draw = () => {
      if (!active) return;
      rafRef.current = window.requestAnimationFrame(draw);
      if (!dirtyRef.current) return;
      dirtyRef.current = false;

      const canvas = canvasRef.current;
      const container = containerRef.current;
      if (!canvas || !container) return;

      const rect = container.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return;

      const dpr = Math.min(2, window.devicePixelRatio || 1);
      const targetW = Math.round(rect.width * dpr);
      const targetH = Math.round(rect.height * dpr);
      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }

      const ctx = canvas.getContext("2d");
      if (!ctx) return;

      // Read live CSS theme variables so dark & light modes stay 100% native
      const styles = getComputedStyle(document.documentElement);
      const bgCanvas = styles.getPropertyValue("--bg-canvas").trim() || "#0f1117";
      const textPrimary = styles.getPropertyValue("--text-primary").trim() || "#f4f4f5";
      const textMuted = styles.getPropertyValue("--text-muted").trim() || "#9ca3af";
      const borderSubtle = styles.getPropertyValue("--border-subtle").trim() || "rgba(255,255,255,0.1)";

      ctx.save();
      ctx.scale(dpr, dpr);
      ctx.fillStyle = bgCanvas;
      ctx.fillRect(0, 0, rect.width, rect.height);

      const cam = cameraRef.current;
      const focusId = hoverIdRef.current || selectedIdRef.current;
      const focusNeighbors = focusId ? adjacencyRef.current.get(focusId) : null;
      const list = posNodesRef.current;
      const nodeMap = nodeMapRef.current;

      // Subtle dot grid in world space
      const gridStep = 40 * cam.scale;
      if (gridStep >= 14) {
        ctx.fillStyle = borderSubtle;
        const offX = ((cam.x % gridStep) + gridStep) % gridStep;
        const offY = ((cam.y % gridStep) + gridStep) % gridStep;
        for (let gx = offX; gx < rect.width; gx += gridStep) {
          for (let gy = offY; gy < rect.height; gy += gridStep) {
            ctx.fillRect(gx, gy, 1.2, 1.2);
          }
        }
      }

      ctx.save();
      ctx.translate(cam.x, cam.y);
      ctx.scale(cam.scale, cam.scale);

      // Viewport culling bounds in world coordinates
      const viewMinX = -cam.x / cam.scale - 60;
      const viewMinY = -cam.y / cam.scale - 60;
      const viewMaxX = (rect.width - cam.x) / cam.scale + 60;
      const viewMaxY = (rect.height - cam.y) / cam.scale + 60;

      // 1. Draw Edges
      for (const e of edges) {
        const s = nodeMap.get(e.source);
        const t = nodeMap.get(e.target);
        if (!s || !t) continue;
        if (
          Math.max(s.x, t.x) < viewMinX ||
          Math.min(s.x, t.x) > viewMaxX ||
          Math.max(s.y, t.y) < viewMinY ||
          Math.min(s.y, t.y) > viewMaxY
        ) {
          continue;
        }
        const isHighlighted = !focusId || e.source === focusId || e.target === focusId;
        ctx.beginPath();
        ctx.moveTo(s.x, s.y);
        ctx.lineTo(t.x, t.y);
        ctx.strokeStyle = isHighlighted ? "#38bdf8" : textMuted;
        ctx.globalAlpha = focusId ? (isHighlighted ? 0.85 : 0.12) : 0.32;
        ctx.lineWidth = isHighlighted && focusId ? 1.8 / cam.scale : 1.0 / cam.scale;
        ctx.stroke();

        // Draw edge label when zoomed in & highlighted
        if (e.label && cam.scale > 0.65 && (isHighlighted || edges.length < 120)) {
          const mx = (s.x + t.x) / 2;
          const my = (s.y + t.y) / 2;
          ctx.fillStyle = textMuted;
          ctx.globalAlpha = isHighlighted ? 0.85 : 0.35;
          ctx.font = `${Math.max(8, 10 / Math.sqrt(cam.scale))}px ui-monospace, monospace`;
          ctx.textAlign = "center";
          ctx.fillText(e.label, mx, my - 3);
        }
      }

      // 2. Draw Nodes
      const drawLabels = cam.scale > 0.42 || list.length <= 120;
      for (const n of list) {
        if (n.x < viewMinX || n.x > viewMaxX || n.y < viewMinY || n.y > viewMaxY) continue;
        const isFocus = n.id === focusId;
        const isNeighbor = Boolean(focusNeighbors?.has(n.id));
        const dimmed = Boolean(focusId && !isFocus && !isNeighbor);
        const color = colorForNode(n);

        ctx.globalAlpha = dimmed ? 0.2 : 1.0;

        // Halo for focus / critical / locked nodes
        if (isFocus || n.severity === "critical" || n.lockedBy) {
          ctx.beginPath();
          ctx.arc(n.x, n.y, n.r + (isFocus ? 7 : 4), 0, Math.PI * 2);
          ctx.fillStyle = n.lockedBy ? "#f59e0b" : color;
          ctx.globalAlpha = dimmed ? 0.08 : 0.22;
          ctx.fill();
          ctx.globalAlpha = dimmed ? 0.2 : 1.0;
        }

        ctx.beginPath();
        ctx.arc(n.x, n.y, n.r, 0, Math.PI * 2);
        ctx.fillStyle = color;
        ctx.fill();
        ctx.lineWidth = (isFocus ? 2.5 : 1.3) / cam.scale;
        ctx.strokeStyle = isFocus ? textPrimary : bgCanvas;
        ctx.stroke();

        // Node label
        if (drawLabels || isFocus || isNeighbor) {
          ctx.fillStyle = textPrimary;
          ctx.font = `${isFocus ? "600 " : ""}${Math.max(9, 11 / Math.sqrt(cam.scale))}px system-ui, sans-serif`;
          ctx.textAlign = "center";
          ctx.textBaseline = "top";
          const shortLabel = n.label.length > 26 ? `${n.label.slice(0, 24)}…` : n.label;
          ctx.fillText(shortLabel, n.x, n.y + n.r + 4);
        }
      }

      ctx.restore();
      ctx.globalAlpha = 1;

      // 3. Built-in Canvas Minimap Overlay (still 0 extra DOM nodes!)
      if (showMinimap && list.length > 0 && rect.width > 320 && rect.height > 240) {
        const mw = 128;
        const mh = 86;
        const mx = rect.width - mw - 12;
        const my = rect.height - mh - 12;
        ctx.fillStyle = "rgba(15, 17, 23, 0.72)";
        ctx.strokeStyle = borderSubtle;
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.roundRect(mx, my, mw, mh, 10);
        ctx.fill();
        ctx.stroke();

        let minX = Infinity;
        let minY = Infinity;
        let maxX = -Infinity;
        let maxY = -Infinity;
        for (const n of list) {
          if (n.x < minX) minX = n.x;
          if (n.y < minY) minY = n.y;
          if (n.x > maxX) maxX = n.x;
          if (n.y > maxY) maxY = n.y;
        }
        const spanX = Math.max(100, maxX - minX + 40);
        const spanY = Math.max(100, maxY - minY + 40);
        const ms = Math.min((mw - 12) / spanX, (mh - 12) / spanY);
        const cx = (minX + maxX) / 2;
        const cy = (minY + maxY) / 2;
        for (const n of list) {
          const px = mx + mw / 2 + (n.x - cx) * ms;
          const py = my + mh / 2 + (n.y - cy) * ms;
          ctx.fillStyle = colorForNode(n);
          ctx.fillRect(px - 1.2, py - 1.2, 2.4, 2.4);
        }
      }

      ctx.restore();
    };

    rafRef.current = window.requestAnimationFrame(draw);
    const onResize = () => markDirty();
    window.addEventListener("resize", onResize);
    return () => {
      active = false;
      if (rafRef.current != null) window.cancelAnimationFrame(rafRef.current);
      window.removeEventListener("resize", onResize);
    };
  }, [edges, showMinimap, markDirty]);

  const screenToWorld = (sx: number, sy: number) => {
    const cam = cameraRef.current;
    return {
      wx: (sx - cam.x) / cam.scale,
      wy: (sy - cam.y) / cam.scale,
    };
  };

  const handleMouseDown = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const { wx, wy } = screenToWorld(sx, sy);
    const hit = quadtreeRef.current?.queryPoint(wx, wy, 26 / cameraRef.current.scale) ?? null;

    if (hit) {
      dragRef.current = {
        kind: "node",
        node: hit,
        startX: sx,
        startY: sy,
        camX: hit.x,
        camY: hit.y,
      };
      onSelectNode?.(hit);
    } else {
      dragRef.current = {
        kind: "pan",
        startX: sx,
        startY: sy,
        camX: cameraRef.current.x,
        camY: cameraRef.current.y,
      };
      onSelectNode?.(null);
    }
    markDirty();
  };

  const handleMouseMove = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;

    if (dragRef.current) {
      const d = dragRef.current;
      if (d.kind === "pan") {
        cameraRef.current.x = d.camX + (sx - d.startX);
        cameraRef.current.y = d.camY + (sy - d.startY);
      } else if (d.kind === "node" && d.node) {
        d.node.x = d.camX + (sx - d.startX) / cameraRef.current.scale;
        d.node.y = d.camY + (sy - d.startY) / cameraRef.current.scale;
      }
      markDirty();
      return;
    }

    const { wx, wy } = screenToWorld(sx, sy);
    const hit = quadtreeRef.current?.queryPoint(wx, wy, 26 / cameraRef.current.scale) ?? null;
    const nextId = hit?.id ?? null;
    if (nextId !== hoverIdRef.current) {
      hoverIdRef.current = nextId;
      setHoveredNode(hit);
      markDirty();
    }
  };

  const handleMouseUp = () => {
    if (dragRef.current?.kind === "node") {
      rebuildQuadtree();
    }
    dragRef.current = null;
  };

  const handleWheel = (e: React.WheelEvent<HTMLCanvasElement>) => {
    e.preventDefault();
    const rect = e.currentTarget.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const cam = cameraRef.current;
    const factor = e.deltaY < 0 ? 1.12 : 0.89;
    const nextScale = Math.max(0.12, Math.min(3.5, cam.scale * factor));
    const ratio = nextScale / cam.scale;
    cam.x = sx - (sx - cam.x) * ratio;
    cam.y = sy - (sy - cam.y) * ratio;
    cam.scale = nextScale;
    setZoomDisplay(Math.round(nextScale * 100));
    markDirty();
  };

  const handleZoomStep = (factor: number) => {
    const el = containerRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const cx = rect.width / 2;
    const cy = rect.height / 2;
    const cam = cameraRef.current;
    const nextScale = Math.max(0.12, Math.min(3.5, cam.scale * factor));
    const ratio = nextScale / cam.scale;
    cam.x = cx - (cx - cam.x) * ratio;
    cam.y = cy - (cy - cam.y) * ratio;
    cam.scale = nextScale;
    setZoomDisplay(Math.round(nextScale * 100));
    markDirty();
  };

  const handleExport = () => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const url = canvas.toDataURL("image/png");
    if (onExportPng) {
      onExportPng(url);
    } else {
      const a = document.createElement("a");
      a.href = url;
      a.download = `handler-${mode}-graph.png`;
      a.click();
    }
  };

  return (
    <div ref={containerRef} className={`relative w-full h-full overflow-hidden ${className}`}>
      {/* Strictly 1 DOM element for the entire graph canvas (2,000+ nodes @ 60fps) */}
      <canvas
        ref={canvasRef}
        onMouseDown={handleMouseDown}
        onMouseMove={handleMouseMove}
        onMouseUp={handleMouseUp}
        onMouseLeave={() => {
          handleMouseUp();
          hoverIdRef.current = null;
          setHoveredNode(null);
          markDirty();
        }}
        onWheel={handleWheel}
        className="w-full h-full block cursor-grab active:cursor-grabbing"
      />

      {/* Top-Left Compact HUD */}
      <div className="pointer-events-none absolute top-3 left-3 flex items-center gap-2">
        <span className="px-2.5 py-1 rounded-full bg-[var(--bg-popover)]/90 border border-[var(--border-subtle)] text-[11px] font-medium text-[var(--text-primary)] backdrop-blur">
          {title || (mode === "motivation" ? "对话动机图 (Canvas 2D)" : "全局态势图 (Canvas 2D)")}
        </span>
        <span className="px-2 py-1 rounded-full bg-[var(--bg-popover)]/85 border border-[var(--border-subtle)] text-[10.5px] font-mono text-[var(--text-muted)]">
          {nodes.length} 节点 · {edges.length} 边
        </span>
      </div>

      {/* Bottom-Left Controls */}
      <div className="absolute bottom-3 left-3 flex items-center gap-1 p-1 rounded-full bg-[var(--bg-popover)]/90 border border-[var(--border-subtle)] shadow-lg backdrop-blur">
        <button
          type="button"
          onClick={() => handleZoomStep(1.2)}
          className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          title="放大"
        >
          <ZoomIn className="w-3.5 h-3.5" />
        </button>
        <span className="px-1.5 text-[10.5px] font-mono text-[var(--text-muted)]">
          {zoomDisplay}%
        </span>
        <button
          type="button"
          onClick={() => handleZoomStep(0.83)}
          className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          title="缩小"
        >
          <ZoomOut className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          onClick={fitView}
          className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          title="自适应居中"
        >
          <LocateFixed className="w-3.5 h-3.5" />
        </button>
        <button
          type="button"
          onClick={() => setShowMinimap((v) => !v)}
          className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
          title="切换小地图"
        >
          {showMinimap ? <Minimize2 className="w-3.5 h-3.5" /> : <Maximize2 className="w-3.5 h-3.5" />}
        </button>
        <button
          type="button"
          onClick={handleExport}
          className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-emerald-400 hover:bg-[var(--bg-card)] transition"
          title="导出高清 PNG 插图"
        >
          <Download className="w-3.5 h-3.5" />
        </button>
      </div>

      {/* Hover Tooltip */}
      {hoveredNode && (
        <div className="pointer-events-none absolute top-3 right-3 max-w-xs p-2.5 rounded-xl bg-[var(--bg-popover)]/95 border border-[var(--border-strong)] shadow-xl text-xs space-y-1 backdrop-blur">
          <div className="font-semibold text-[var(--text-primary)] truncate">{hoveredNode.label}</div>
          <div className="text-[10.5px] font-mono text-[var(--text-muted)]">
            {hoveredNode.category}
            {hoveredNode.severity ? ` · ${hoveredNode.severity}` : ""}
            {hoveredNode.lockedBy ? ` · 锁定: ${hoveredNode.lockedBy}` : ""}
          </div>
          {hoveredNode.subtitle && (
            <div className="text-[11px] text-[var(--text-secondary)] line-clamp-2">
              {hoveredNode.subtitle}
            </div>
          )}
        </div>
      )}
    </div>
  );
};
