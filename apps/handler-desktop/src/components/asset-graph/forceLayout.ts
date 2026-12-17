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

    this.alpha = preservePositions && prevMap.size > 0 ? 0.45 : 1.0;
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

  warmup(ticks = 90): void {
    for (let i = 0; i < ticks; i++) {
      this.tick();
      if (!this.isActive()) break;
    }
  }

  /**
   * Advances simulation by one deterministic physics tick.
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

    // 1. Many-body electrostatic repulsion (softened Coulomb)
    const chargeBase = this.chargeStrength;
    for (let i = 0; i < n; i++) {
      const a = nodes[i];
      const massA = 1 + (a.radius - 14) * 0.045;
      for (let j = i + 1; j < n; j++) {
        const b = nodes[j];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let distSq = dx * dx + dy * dy;
        if (distSq < 1) {
          // Deterministic micro-separation to avoid NaN overlap
          const angle = ((i * 7 + j * 13) % 360) * (Math.PI / 180);
          dx = Math.cos(angle) * 1.5;
          dy = Math.sin(angle) * 1.5;
          distSq = 2.25;
        }
        // Cut off very distant repulsion for large graphs to keep clusters cohesive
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

      // Weight bias: heavier hubs move less than leaf nodes
      const totalR = a.radius + b.radius;
      const biasA = b.radius / totalR;
      const biasB = a.radius / totalR;

      a.vx += ox * biasA;
      a.vy += oy * biasA;
      b.vx -= ox * biasB;
      b.vy -= oy * biasB;
    }

    // 3. Gentle center gravity + radial depth pull
    const centerK = this.centerStrength * alpha;
    for (let i = 0; i < n; i++) {
      const node = nodes[i];
      node.vx += -node.x * centerK;
      node.vy += -node.y * centerK;
    }

    // 4. Velocity integration with damping
    const damping = 1 - this.velocityDecay;
    for (let i = 0; i < n; i++) {
      const node = nodes[i];
      if (node.fx !== null && node.fy !== null) {
        node.x = node.fx;
        node.y = node.fy;
        node.vx = 0;
        node.vy = 0;
      } else {
        node.vx *= damping;
        node.vy *= damping;
        // Clamp extreme velocities for numerical stability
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

    // 5. Iterative collision avoidance (2 relaxation passes)
    const pad = this.collisionPadding;
    for (let pass = 0; pass < 2; pass++) {
      for (let i = 0; i < n; i++) {
        const a = nodes[i];
        for (let j = i + 1; j < n; j++) {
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
