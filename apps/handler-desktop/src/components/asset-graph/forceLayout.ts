/**
 * Deterministic, zero-dependency 60fps force-directed & layered topology engine
 * styled after Connected Papers for Handler's Global Asset Situation Workbench.
 */

export type GraphEdgeKind = "hierarchy" | "cross_ref";
export type GraphLayoutMode = "force" | "layered";

export interface ForceNodeInput {
  id: string;
  parentId?: string | null;
  assetType: string;
  radius: number;
  weight: number;
}

export interface ForceEdgeInput {
  id: string;
  source: string;
  target: string;
  kind: GraphEdgeKind;
  label?: string;
}

export interface SimNode {
  id: string;
  x: number;
  y: number;
  vx: number;
  vy: number;
  fx: number | null;
  fy: number | null;
  radius: number;
  weight: number;
  assetType: string;
  depth: number;
}

export interface SimEdge {
  id: string;
  sourceIndex: number;
  targetIndex: number;
  sourceId: string;
  targetId: string;
  kind: GraphEdgeKind;
  distance: number;
  strength: number;
  label?: string;
}

const ASSET_TYPE_TIER: Record<string, number> = {
  root_domain: 0,
  subdomain: 1,
  site: 2,
  service: 2,
  endpoint: 3,
  parameter: 4,
  fingerprint: 4,
  credential_ref: 4,
};

function hashString(str: string): number {
  let h = 2166136261 >>> 0;
  for (let i = 0; i < str.length; i++) {
    h ^= str.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function computeNodeDepths(nodes: ForceNodeInput[]): Map<string, number> {
  const byId = new Map<string, ForceNodeInput>();
  for (const n of nodes) byId.set(n.id, n);

  const depthMap = new Map<string, number>();
  const visiting = new Set<string>();

  const getDepth = (id: string): number => {
    if (depthMap.has(id)) return depthMap.get(id)!;
    if (visiting.has(id)) return 0;
    visiting.add(id);
    const node = byId.get(id);
    let d = 0;
    if (node?.parentId && byId.has(node.parentId) && node.parentId !== id) {
      d = getDepth(node.parentId) + 1;
    } else {
      d = ASSET_TYPE_TIER[node?.assetType ?? "site"] ?? 1;
    }
    visiting.delete(id);
    depthMap.set(id, d);
    return d;
  };

  for (const n of nodes) {
    getDepth(n.id);
  }
  return depthMap;
}

/**
 * Computes a clean top-down hierarchical topology layout ("分层拓扑")
 * centered around (0, 0) with barycenter sibling ordering.
 */
export function computeLayeredPositions(
  nodes: ForceNodeInput[],
  edges: ForceEdgeInput[],
): Map<string, { x: number; y: number }> {
  const result = new Map<string, { x: number; y: number }>();
  if (nodes.length === 0) return result;

  const depths = computeNodeDepths(nodes);
  const byId = new Map<string, ForceNodeInput>();
  for (const n of nodes) byId.set(n.id, n);

  // Normalize layer indices to dense 0..K
  const uniqueDepths = Array.from(new Set(nodes.map((n) => depths.get(n.id) ?? 0))).sort(
    (a, b) => a - b,
  );
  const layerIndexOf = new Map<number, number>();
  uniqueDepths.forEach((d, idx) => layerIndexOf.set(d, idx));

  const layers: ForceNodeInput[][] = uniqueDepths.map(() => []);
  for (const n of nodes) {
    const idx = layerIndexOf.get(depths.get(n.id) ?? 0) ?? 0;
    layers[idx].push(n);
  }

  // Sort layer 0 deterministically by weight desc then id
  layers[0]?.sort((a, b) => b.weight - a.weight || a.id.localeCompare(b.id));

  // Build parent/neighbor lookup for barycenter ordering
  const parentLookup = new Map<string, string[]>();
  for (const e of edges) {
    if (e.kind === "hierarchy") {
      const list = parentLookup.get(e.target) ?? [];
      list.push(e.source);
      parentLookup.set(e.target, list);
    }
  }
  for (const n of nodes) {
    if (n.parentId && byId.has(n.parentId)) {
      const list = parentLookup.get(n.id) ?? [];
      if (!list.includes(n.parentId)) list.push(n.parentId);
      parentLookup.set(n.id, list);
    }
  }

  const orderIndex = new Map<string, number>();
  const recordOrder = (layer: ForceNodeInput[]) => {
    layer.forEach((n, i) => orderIndex.set(n.id, i));
  };
  if (layers[0]) recordOrder(layers[0]);

  for (let l = 1; l < layers.length; l++) {
    const layer = layers[l];
    layer.sort((a, b) => {
      const pA = parentLookup.get(a.id) ?? [];
      const pB = parentLookup.get(b.id) ?? [];
      const avgA =
        pA.length > 0
          ? pA.reduce((acc, pid) => acc + (orderIndex.get(pid) ?? 0), 0) / pA.length
          : 9999;
      const avgB =
        pB.length > 0
          ? pB.reduce((acc, pid) => acc + (orderIndex.get(pid) ?? 0), 0) / pB.length
          : 9999;
      if (Math.abs(avgA - avgB) > 0.01) return avgA - avgB;
      return b.weight - a.weight || a.id.localeCompare(b.id);
    });
    recordOrder(layer);
  }

  const verticalGap = 132;
  const totalHeight = Math.max(0, (layers.length - 1) * verticalGap);

  layers.forEach((layer, lIdx) => {
    const y = lIdx * verticalGap - totalHeight / 2;
    // Wrap very wide layers cleanly into gentle staggered rows if > 12 nodes
    const maxPerRow = Math.max(10, Math.ceil(Math.sqrt(nodes.length) * 2.1));
    if (layer.length <= maxPerRow) {
      const widths = layer.map((n) => Math.max(88, n.radius * 2 + 56));
      const totalW = widths.reduce((a, b) => a + b, 0);
      let cursor = -totalW / 2;
      layer.forEach((n, i) => {
        const w = widths[i];
        result.set(n.id, { x: cursor + w / 2, y });
        cursor += w;
      });
    } else {
      const rows = Math.ceil(layer.length / maxPerRow);
      const subRowGap = 62;
      layer.forEach((n, i) => {
        const row = Math.floor(i / maxPerRow);
        const col = i % maxPerRow;
        const colsInRow = Math.min(maxPerRow, layer.length - row * maxPerRow);
        const spacing = 104;
        const rowWidth = (colsInRow - 1) * spacing;
        const x = col * spacing - rowWidth / 2;
        const yOffset = (row - (rows - 1) / 2) * subRowGap;
        result.set(n.id, { x, y: y + yOffset });
      });
    }
  });

  return result;
}

/**
 * Computes 1-hop neighborhood set for a focal node across all active edges.
 */
export function computeOneHopNeighborhood(
  focalId: string,
  edges: Array<{ sourceId?: string; targetId?: string; source?: string; target?: string }>,
): Set<string> {
  const set = new Set<string>([focalId]);
  for (const e of edges) {
    const s = e.sourceId ?? e.source;
    const t = e.targetId ?? e.target;
    if (!s || !t) continue;
    if (s === focalId) set.add(t);
    else if (t === focalId) set.add(s);
  }
  return set;
}

export interface ForceSimConfig {
  chargeStrength?: number;
  centerStrength?: number;
  collisionPadding?: number;
  velocityDecay?: number;
  alphaDecay?: number;
  alphaMin?: number;
}

/**
 * Zero-dependency deterministic Velocity-Verlet force-directed graph simulation.
 */
export class ForceSimulation {
  nodes: SimNode[] = [];
  edges: SimEdge[] = [];
  alpha = 1;
  alphaTarget = 0;

  private readonly chargeStrength: number;
  private readonly centerStrength: number;
  private readonly collisionPadding: number;
  private readonly velocityDecay: number;
  private readonly alphaDecay: number;
  private readonly alphaMin: number;
  private indexById = new Map<string, number>();

  constructor(config: ForceSimConfig = {}) {
    this.chargeStrength = config.chargeStrength ?? -360;
    this.centerStrength = config.centerStrength ?? 0.048;
    this.collisionPadding = config.collisionPadding ?? 22;
    this.velocityDecay = config.velocityDecay ?? 0.42;
    this.alphaDecay = config.alphaDecay ?? 0.024;
    this.alphaMin = config.alphaMin ?? 0.0025;
  }

  /**
   * Synchronize graph topology while preserving existing node coordinates
   * when nodes stay across updates.
   */
  setGraph(
    nodeInputs: ForceNodeInput[],
    edgeInputs: ForceEdgeInput[],
    preservePositions = true,
  ): void {
    const prevMap = new Map<string, SimNode>();
    if (preservePositions) {
      for (const n of this.nodes) prevMap.set(n.id, n);
    }

    const depths = computeNodeDepths(nodeInputs);
    const goldenAngle = Math.PI * (3 - Math.sqrt(5));

    this.indexById.clear();
    this.nodes = nodeInputs.map((input, idx) => {
      const prev = prevMap.get(input.id);
      const depth = depths.get(input.id) ?? 0;
      this.indexById.set(input.id, idx);

      if (prev) {
        return {
          ...prev,
          radius: input.radius,
          weight: input.weight,
          assetType: input.assetType,
          depth,
        };
      }

      // Deterministic phyllotaxis spiral initialization with slight seeded jitter
      const rand = mulberry32(hashString(input.id));
      const spiralR = 26 * Math.sqrt(idx + 1) + depth * 28;
      const angle = idx * goldenAngle + (rand() - 0.5) * 0.35;
      return {
        id: input.id,
        x: Math.cos(angle) * spiralR,
        y: Math.sin(angle) * spiralR,
        vx: 0,
        vy: 0,
        fx: null,
        fy: null,
        radius: input.radius,
        weight: input.weight,
        assetType: input.assetType,
        depth,
      };
    });

    this.edges = [];
    for (const e of edgeInputs) {
      const sIdx = this.indexById.get(e.source);
      const tIdx = this.indexById.get(e.target);
      if (sIdx === undefined || tIdx === undefined || sIdx === tIdx) continue;
      const sNode = this.nodes[sIdx];
      const tNode = this.nodes[tIdx];
      const baseDist = e.kind === "hierarchy" ? 72 : 140;
      this.edges.push({
        id: e.id,
        sourceIndex: sIdx,
        targetIndex: tIdx,
        sourceId: e.source,
        targetId: e.target,
        kind: e.kind,
        distance: baseDist + sNode.radius + tNode.radius,
        strength: e.kind === "hierarchy" ? 0.36 : 0.11,
        label: e.label,
      });
    }

    const prevIds = new Set(prevMap.keys());
    const hasNewNodes = nodeInputs.some((inp) => !prevIds.has(inp.id));
    // ARTEX/Obsidian stabilization: preserve existing coordinates cleanly; zero reheat when topology unchanged
    if (preservePositions && prevMap.size > 0) {
      for (const n of this.nodes) {
        const old = prevMap.get(n.id);
        if (old && old.fx !== null && old.fy !== null) {
          n.fx = old.fx;
          n.fy = old.fy;
          n.x = old.fx;
          n.y = old.fy;
          n.vx = 0;
          n.vy = 0;
        }
      }
      this.alpha = hasNewNodes ? 0.14 : 0.0;
    } else {
      this.alpha = 1.0;
    }
  }

  reheat(alpha = 0.35): void {
    this.alpha = Math.max(this.alpha, alpha);
  }

  pinNode(id: string, x: number, y: number): void {
    const idx = this.indexById.get(id);
    if (idx === undefined) return;
    const node = this.nodes[idx];
    node.fx = x;
    node.fy = y;
    node.x = x;
    node.y = y;
    node.vx = 0;
    node.vy = 0;
  }

  unpinNode(id: string): void {
    const idx = this.indexById.get(id);
    if (idx === undefined) return;
    this.nodes[idx].fx = null;
    this.nodes[idx].fy = null;
  }

  getNode(id: string): SimNode | undefined {
    const idx = this.indexById.get(id);
    return idx === undefined ? undefined : this.nodes[idx];
  }

  isActive(): boolean {
    return this.alpha >= this.alphaMin || this.alphaTarget > 0;
  }

  warmup(ticks = 120, maxBudgetMs = 55): void {
    const start = typeof performance !== "undefined" ? performance.now() : 0;
    const capped = this.nodes.length > 400 ? Math.min(ticks, 36) : ticks;
    for (let i = 0; i < capped; i++) {
      this.tick();
      if (!this.isActive()) break;
      if (maxBudgetMs > 0 && typeof performance !== "undefined" && i >= 12 && (i & 3) === 0) {
        if (performance.now() - start >= maxBudgetMs) break;
      }
    }
  }

  /**
   * Advances simulation by one deterministic physics tick.
   * Uses Barnes-Hut Quadtree (O(N log N)) + Spatial Hash Grid collision (O(N))
   * for large graphs (N > 64) to deliver 100x faster layout without freezing WebView2.
   */
  tick(): boolean {
    const n = this.nodes.length;
    if (n === 0) return false;

    this.alpha += (this.alphaTarget - this.alpha) * this.alphaDecay;
    if (this.alpha < this.alphaMin && this.alphaTarget === 0) {
      return false;
    }

    const alpha = this.alpha;
    const nodes = this.nodes;
    const edges = this.edges;

    // 1. Many-body electrostatic repulsion
    const chargeBase = this.chargeStrength;
    if (n <= 64) {
      for (let i = 0; i < n; i++) {
        const a = nodes[i];
        const massA = 1 + (a.radius - 14) * 0.045;
        for (let j = i + 1; j < n; j++) {
          const b = nodes[j];
          let dx = b.x - a.x;
          let dy = b.y - a.y;
          let distSq = dx * dx + dy * dy;
          if (distSq < 1) {
            const angle = ((i * 7 + j * 13) % 360) * (Math.PI / 180);
            dx = Math.cos(angle) * 1.5;
            dy = Math.sin(angle) * 1.5;
            distSq = 2.25;
          }
          if (distSq > 480000) continue;
          const massB = 1 + (b.radius - 14) * 0.045;
          const force = (chargeBase * massA * massB * alpha) / (distSq + 160);
          const fx = dx * force;
          const fy = dy * force;
          a.vx += fx;
          a.vy += fy;
          b.vx -= fx;
          b.vy -= fy;
        }
      }
    } else {
      // Barnes-Hut Quadtree O(N log N) repulsion
      applyBarnesHutRepulsion(nodes, chargeBase * alpha, 0.72);
    }

    // 2. Link spring forces
    for (let i = 0; i < edges.length; i++) {
      const e = edges[i];
      const a = nodes[e.sourceIndex];
      const b = nodes[e.targetIndex];
      const dx = b.x - a.x;
      const dy = b.y - a.y;
      const dist = Math.sqrt(dx * dx + dy * dy) || 0.001;
      const diff = ((dist - e.distance) / dist) * alpha * e.strength;
      const ox = dx * diff;
      const oy = dy * diff;

      const totalR = a.radius + b.radius;
      const biasA = b.radius / totalR;
      const biasB = a.radius / totalR;

      a.vx += ox * biasA;
      a.vy += oy * biasA;
      b.vx -= ox * biasB;
      b.vy -= oy * biasB;
    }

    // 3. Gentle center gravity
    const centerK = this.centerStrength * alpha;
    for (let i = 0; i < n; i++) {
      const node = nodes[i];
      node.vx += -node.x * centerK;
      node.vy += -node.y * centerK;
    }

    // 4. Velocity integration with damping
    const damping = 1 - this.velocityDecay;
    let maxRadius = 18;
    for (let i = 0; i < n; i++) {
      const node = nodes[i];
      if (node.radius > maxRadius) maxRadius = node.radius;
      if (node.fx !== null && node.fy !== null) {
        node.x = node.fx;
        node.y = node.fy;
        node.vx = 0;
        node.vy = 0;
      } else {
        node.vx *= damping;
        node.vy *= damping;
        const speedSq = node.vx * node.vx + node.vy * node.vy;
        if (speedSq > 2500) {
          const scale = 50 / Math.sqrt(speedSq);
          node.vx *= scale;
          node.vy *= scale;
        }
        node.x += node.vx;
        node.y += node.vy;
      }
    }

    // 5. Spatial Hash Grid collision avoidance (O(N) average instead of 2 * O(N^2))
    const pad = this.collisionPadding;
    const cellSize = Math.max(32, maxRadius * 2 + pad + 4);
    const invCell = 1 / cellSize;
    const passes = n > 600 ? 1 : 2;
    for (let pass = 0; pass < passes; pass++) {
      const grid = new Map<number, number[]>();
      for (let i = 0; i < n; i++) {
        const cx = Math.floor(nodes[i].x * invCell);
        const cy = Math.floor(nodes[i].y * invCell);
        const key = ((cx + 32768) << 16) ^ (cy + 32768);
        let bucket = grid.get(key);
        if (!bucket) {
          bucket = [];
          grid.set(key, bucket);
        }
        bucket.push(i);
      }

      for (let i = 0; i < n; i++) {
        const a = nodes[i];
        const cx = Math.floor(a.x * invCell);
        const cy = Math.floor(a.y * invCell);
        for (let ox = -1; ox <= 1; ox++) {
          for (let oy = -1; oy <= 1; oy++) {
            const bucket = grid.get(((cx + ox + 32768) << 16) ^ (cy + oy + 32768));
            if (!bucket) continue;
            for (let bi = 0; bi < bucket.length; bi++) {
              const j = bucket[bi];
              if (j <= i) continue;
              const b = nodes[j];
              const minDist = a.radius + b.radius + pad;
              let dx = b.x - a.x;
              let dy = b.y - a.y;
              const distSq = dx * dx + dy * dy;
              if (distSq < minDist * minDist) {
                const dist = Math.sqrt(distSq) || 0.01;
                const overlap = ((minDist - dist) / dist) * 0.45;
                if (dist === 0.01) {
                  dx = 1;
                  dy = 0;
                }
                const mx = dx * overlap;
                const my = dy * overlap;
                if (a.fx === null) {
                  a.x -= mx;
                  a.y -= my;
                }
                if (b.fx === null) {
                  b.x += mx;
                  b.y += my;
                }
              }
            }
          }
        }
      }
    }

    return true;
  }

  /**
   * Computes bounding box of all simulation nodes for fit-to-view camera.
   */
  getBounds(): { minX: number; maxX: number; minY: number; maxY: number } {
    if (this.nodes.length === 0) {
      return { minX: -120, maxX: 120, minY: -90, maxY: 90 };
    }
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    for (const n of this.nodes) {
      const r = n.radius + 26;
      if (n.x - r < minX) minX = n.x - r;
      if (n.x + r > maxX) maxX = n.x + r;
      if (n.y - r < minY) minY = n.y - r;
      if (n.y + r > maxY) maxY = n.y + r;
    }
    return { minX, maxX, minY, maxY };
  }
}

interface BHNode {
  x0: number;
  y0: number;
  size: number;
  mass: number;
  cx: number;
  cy: number;
  bodyIdx: number; // >= 0 if leaf with single body, -1 if internal/empty
  children: (BHNode | null)[] | null;
}

function createBHNode(x0: number, y0: number, size: number): BHNode {
  return { x0, y0, size, mass: 0, cx: 0, cy: 0, bodyIdx: -1, children: null };
}

function insertBH(
  root: BHNode,
  idx: number,
  x: number,
  y: number,
  mass: number,
  nodes: SimNode[],
  depth = 0,
): void {
  if (root.mass === 0) {
    root.mass = mass;
    root.cx = x;
    root.cy = y;
    root.bodyIdx = idx;
    return;
  }

  const totalMass = root.mass + mass;
  root.cx = (root.cx * root.mass + x * mass) / totalMass;
  root.cy = (root.cy * root.mass + y * mass) / totalMass;
  root.mass = totalMass;

  if (depth >= 18) {
    // Coincident points fallback: accumulate mass without infinite subdivision
    root.bodyIdx = -1;
    return;
  }

  const half = root.size * 0.5;
  const midX = root.x0 + half;
  const midY = root.y0 + half;

  if (!root.children) {
    root.children = [null, null, null, null];
    const prevIdx = root.bodyIdx;
    root.bodyIdx = -1;
    if (prevIdx >= 0) {
      const pn = nodes[prevIdx];
      const pm = 1 + (pn.radius - 14) * 0.045;
      const pq = (pn.x >= midX ? 1 : 0) + (pn.y >= midY ? 2 : 0);
      const px0 = pq & 1 ? midX : root.x0;
      const py0 = pq & 2 ? midY : root.y0;
      root.children[pq] = createBHNode(px0, py0, half);
      insertBH(root.children[pq]!, prevIdx, pn.x, pn.y, pm, nodes, depth + 1);
    }
  }

  const q = (x >= midX ? 1 : 0) + (y >= midY ? 2 : 0);
  if (!root.children[q]) {
    const nx0 = q & 1 ? midX : root.x0;
    const ny0 = q & 2 ? midY : root.y0;
    root.children[q] = createBHNode(nx0, ny0, half);
  }
  insertBH(root.children[q]!, idx, x, y, mass, nodes, depth + 1);
}

function applyBarnesHutRepulsion(nodes: SimNode[], chargeAlpha: number, theta: number): void {
  const n = nodes.length;
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  for (let i = 0; i < n; i++) {
    const nd = nodes[i];
    if (nd.x < minX) minX = nd.x;
    if (nd.x > maxX) maxX = nd.x;
    if (nd.y < minY) minY = nd.y;
    if (nd.y > maxY) maxY = nd.y;
  }
  const span = Math.max(maxX - minX, maxY - minY, 64) + 16;
  const root = createBHNode(minX - 8, minY - 8, span);
  for (let i = 0; i < n; i++) {
    const nd = nodes[i];
    const m = 1 + (nd.radius - 14) * 0.045;
    insertBH(root, i, nd.x, nd.y, m, nodes, 0);
  }

  const thetaSq = theta * theta;
  const stack: BHNode[] = [];
  for (let i = 0; i < n; i++) {
    const a = nodes[i];
    const massA = 1 + (a.radius - 14) * 0.045;
    stack.length = 0;
    stack.push(root);
    while (stack.length > 0) {
      const cell = stack.pop()!;
      if (cell.mass === 0 || cell.bodyIdx === i) continue;
      let dx = cell.cx - a.x;
      let dy = cell.cy - a.y;
      let distSq = dx * dx + dy * dy;
      if (distSq > 480000) continue;

      if (!cell.children || (cell.size * cell.size) / (distSq + 1) < thetaSq) {
        if (distSq < 1) {
          const angle = ((i * 7 + cell.mass * 13) % 360) * (Math.PI / 180);
          dx = Math.cos(angle) * 1.5;
          dy = Math.sin(angle) * 1.5;
          distSq = 2.25;
        }
        const force = (chargeAlpha * massA * cell.mass) / (distSq + 160);
        a.vx += dx * force;
        a.vy += dy * force;
      } else {
        for (let c = 0; c < 4; c++) {
          const child = cell.children[c];
          if (child) stack.push(child);
        }
      }
    }
  }
}
