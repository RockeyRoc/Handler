import type {
  AssetAnchorRecord,
  AssetNodeRecord,
  AssetReproStep,
  AssetTestStatus,
  AssetType,
  BusinessTier,
  CrossAssetEdge,
  GeneratedSrcReportDto,
  HttpSnapshotRecord,
  TrafficEvidenceRecord,
  VulnSeverity,
} from "../../types/handler";
import type { ForceEdgeInput, ForceNodeInput } from "./forceLayout";

export type ExtendedStatusFilter = AssetTestStatus | "all";
export type SeverityFilterKey = "critical" | "high" | "medium" | "low";

export const ASSET_TYPE_LABELS: Record<AssetType, string> = {
  root_domain: "根域名",
  subdomain: "子域名",
  site: "站点",
  service: "服务",
  endpoint: "接口",
  parameter: "参数",
  fingerprint: "指纹",
  credential_ref: "凭证引用",
};

export const BUSINESS_TIER_META: Record<
  BusinessTier,
  { code: BusinessTier; label: string; short: string; desc: string; cls: string }
> = {
  L0: {
    code: "L0",
    label: "L0 核心",
    short: "L0",
    desc: "核心业务 / 支付 / 登录授权 / 主站关键链路",
    cls: "bg-[var(--sev-critical-bg)] text-[var(--sev-critical-text)] border-[var(--sev-critical-border)]",
  },
  L1: {
    code: "L1",
    label: "L1 重要",
    short: "L1",
    desc: "重要业务 / 用户信息 / 后台管理 / 核心子业务",
    cls: "bg-[var(--sev-high-bg)] text-[var(--sev-high-text)] border-[var(--sev-high-border)]",
  },
  L2: {
    code: "L2",
    label: "L2 一般",
    short: "L2",
    desc: "一般业务 / 专栏 / 运维平台 / 内部工具 / 小程序",
    cls: "bg-[var(--sev-medium-bg)] text-[var(--sev-medium-text)] border-[var(--sev-medium-border)]",
  },
  L3: {
    code: "L3",
    label: "L3 其他",
    short: "L3",
    desc: "测试环境 / 边缘站点 / 客服 / 待下线系统",
    cls: "bg-[var(--bg-pill-hover)] text-[var(--text-secondary)] border-[var(--border-subtle)]",
  },
};

export const TEST_STATUS_META: Record<AssetTestStatus, { label: string; cls: string }> = {
  untested: {
    label: "未测",
    cls: "bg-[var(--bg-pill-hover)] text-[var(--text-secondary)] border-[var(--border-subtle)]",
  },
  in_progress: {
    label: "进行中",
    cls: "bg-[var(--sev-low-bg)] text-[var(--sev-low-text)] border-[var(--sev-low-border)]",
  },
  tested: {
    label: "已测",
    cls: "bg-emerald-500/15 text-emerald-300 border-emerald-500/35",
  },
  out_of_scope: {
    label: "越界",
    cls: "bg-[var(--sev-critical-bg)] text-[var(--sev-critical-text)] border-[var(--sev-critical-border)]",
  },
  suspected_honeypot: {
    label: "疑似蜜罐",
    cls: "bg-amber-500/15 text-amber-300 border-amber-500/40",
  },
};

export const SEVERITY_ORDER: Record<VulnSeverity, number> = {
  critical: 5,
  high: 4,
  medium: 3,
  low: 2,
  info: 1,
  ignore: 0,
};

export const SEVERITY_META: Record<
  VulnSeverity,
  {
    label: string;
    cls: string;
    fillVar: string;
    borderVar: string;
    textVar: string;
  }
> = {
  critical: {
    label: "严重",
    cls: "bg-[var(--sev-critical-bg)] text-[var(--sev-critical-text)] border-[var(--sev-critical-border)]",
    fillVar: "var(--sev-critical-bg)",
    borderVar: "var(--sev-critical-border)",
    textVar: "var(--sev-critical-text)",
  },
  high: {
    label: "高危",
    cls: "bg-[var(--sev-high-bg)] text-[var(--sev-high-text)] border-[var(--sev-high-border)]",
    fillVar: "var(--sev-high-bg)",
    borderVar: "var(--sev-high-border)",
    textVar: "var(--sev-high-text)",
  },
  medium: {
    label: "中危",
    cls: "bg-[var(--sev-medium-bg)] text-[var(--sev-medium-text)] border-[var(--sev-medium-border)]",
    fillVar: "var(--sev-medium-bg)",
    borderVar: "var(--sev-medium-border)",
    textVar: "var(--sev-medium-text)",
  },
  low: {
    label: "低危",
    cls: "bg-[var(--sev-low-bg)] text-[var(--sev-low-text)] border-[var(--sev-low-border)]",
    fillVar: "var(--sev-low-bg)",
    borderVar: "var(--sev-low-border)",
    textVar: "var(--sev-low-text)",
  },
  info: {
    label: "信息",
    cls: "bg-[var(--bg-pill-hover)] text-[var(--text-secondary)] border-[var(--border-subtle)]",
    fillVar: "var(--bg-card)",
    borderVar: "var(--border-strong)",
    textVar: "var(--text-secondary)",
  },
  ignore: {
    label: "忽略",
    cls: "bg-[var(--bg-pill-hover)] text-[var(--text-muted)] border-[var(--border-subtle)]",
    fillVar: "var(--bg-card)",
    borderVar: "var(--border-subtle)",
    textVar: "var(--text-muted)",
  },
};

export interface ParsedNodeMetadata {
  raw: Record<string, unknown>;
  fingerprints: string[];
  params: string[];
  notes: string;
  businessTier: BusinessTier;
  suspectedHoneypot: boolean;
  honeypotReason: string;
  crossRefTargets: string[];
}

export interface NormalizedVulnFinding {
  anchor: AssetAnchorRecord;
  title: string;
  severity: VulnSeverity;
  verdictLabel: string;
  verdictSummary?: string;
  policyClauseMatched?: string;
  navigationPath?: string;
  reproSteps: AssetReproStep[];
  httpSnapshots: HttpSnapshotRecord[];
  evidenceSha256?: string;
}

export interface EnrichedAssetNode {
  node: AssetNodeRecord;
  meta: ParsedNodeMetadata;
  businessTier: BusinessTier;
  suspectedHoneypot: boolean;
  honeypotReason: string;
  anchors: AssetAnchorRecord[];
  vulns: NormalizedVulnFinding[];
  traffic: TrafficEvidenceRecord[];
  inlineSnapshots: HttpSnapshotRecord[];
  highestSeverity: VulnSeverity | null;
  childCount: number;
  radius: number;
  weight: number;
  shortLabel: string;
}

export function normalizeBusinessTier(raw?: unknown): BusinessTier {
  if (typeof raw === "string") {
    const up = raw.trim().toUpperCase();
    if (up.startsWith("L0")) return "L0";
    if (up.startsWith("L1")) return "L1";
    if (up.startsWith("L2")) return "L2";
    if (up.startsWith("L3")) return "L3";
  }
  return "L2";
}

export function safeParseMetadata(metadataJson?: string | null): ParsedNodeMetadata {
  let raw: Record<string, unknown> = {};
  if (metadataJson && metadataJson.trim()) {
    try {
      const parsed = JSON.parse(metadataJson);
      if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
        raw = parsed as Record<string, unknown>;
      }
    } catch {
      raw = { notes: metadataJson };
    }
  }

  const fpSet = new Set<string>();
  const pushFp = (val: unknown) => {
    if (typeof val === "string") {
      val
        .split(/[,;]+/)
        .map((s) => s.trim())
        .filter(Boolean)
        .forEach((s) => fpSet.add(s));
    } else if (Array.isArray(val)) {
      val.forEach((item) => {
        if (typeof item === "string" && item.trim()) fpSet.add(item.trim());
      });
    }
  };
  pushFp(raw.fingerprints);
  pushFp(raw.fingerprint);
  pushFp(raw.tech);
  pushFp(raw.tags);
  pushFp(raw.server);
  pushFp(raw.framework);

  const notes =
    typeof raw.notes === "string"
      ? raw.notes
      : typeof raw.note === "string"
        ? raw.note
        : typeof raw.remark === "string"
          ? raw.remark
          : "";

  const businessTier = normalizeBusinessTier(raw.business_tier ?? raw.businessTier ?? raw.tier);
  const suspectedHoneypot = Boolean(
    raw.suspected_honeypot ?? raw.suspectedHoneypot ?? raw.honeypot ?? false,
  );
  const honeypotReason =
    typeof raw.honeypot_reason === "string"
      ? raw.honeypot_reason
      : typeof raw.honeypotReason === "string"
        ? raw.honeypotReason
        : "";

  const crossRefTargets: string[] = [];
  const rawRefs = raw.cross_refs ?? raw.references ?? raw.leaked_refs ?? raw.cross_asset_refs;
  if (Array.isArray(rawRefs)) {
    for (const r of rawRefs) {
      if (typeof r === "string" && r.trim()) crossRefTargets.push(r.trim());
    }
  }

  const paramSet = new Set<string>();
  const pushParam = (val: unknown) => {
    if (typeof val === "string") {
      val
        .split(/[,;&]+/)
        .map((s) => s.trim())
        .filter(Boolean)
        .forEach((s) => paramSet.add(s));
    } else if (Array.isArray(val)) {
      val.forEach((item) => {
        if (typeof item === "string" && item.trim()) paramSet.add(item.trim());
      });
    }
  };
  pushParam(raw.params);
  pushParam(raw.parameters);
  pushParam(raw.query_params);

  return {
    raw,
    fingerprints: Array.from(fpSet),
    params: Array.from(paramSet),
    notes,
    businessTier,
    suspectedHoneypot,
    honeypotReason,
    crossRefTargets,
  };
}

export function buildUpdatedMetadataJson(
  existingJson: string,
  patch: {
    fingerprints?: string[];
    notes?: string;
    businessTier?: BusinessTier;
    suspectedHoneypot?: boolean;
  },
): string {
  const parsed = safeParseMetadata(existingJson);
  const next: Record<string, unknown> = { ...parsed.raw };
  if (patch.fingerprints !== undefined) {
    next.fingerprints = patch.fingerprints;
  }
  if (patch.notes !== undefined) {
    next.notes = patch.notes;
  }
  if (patch.businessTier !== undefined) {
    next.business_tier = patch.businessTier;
  }
  if (patch.suspectedHoneypot !== undefined) {
    next.suspected_honeypot = patch.suspectedHoneypot;
  }
  return JSON.stringify(next, null, 2);
}

export function shortenAssetLabel(displayName: string, assetType: AssetType): string {
  const trimmed = displayName.trim();
  if (!trimmed) return "(unnamed)";
  try {
    if (trimmed.startsWith("http://") || trimmed.startsWith("https://")) {
      const u = new URL(trimmed);
      if (assetType === "endpoint") {
        const p = u.pathname + (u.search ? u.search.slice(0, 14) : "");
        return p.length > 26 ? `${p.slice(0, 24)}…` : p || u.hostname;
      }
      const host = u.hostname + (u.port ? `:${u.port}` : "");
      return host.length > 24 ? `${host.slice(0, 22)}…` : host;
    }
  } catch {
    // fallback below
  }
  if (trimmed.length <= 24) return trimmed;
  if (trimmed.startsWith("/")) {
    const parts = trimmed.split("/").filter(Boolean);
    if (parts.length > 2) {
      const tail = `/${parts.slice(-2).join("/")}`;
      return tail.length > 24 ? `…${tail.slice(-22)}` : `…${tail}`;
    }
  }
  return `${trimmed.slice(0, 22)}…`;
}

export function extractVulnFindings(
  node: AssetNodeRecord,
  anchors: AssetAnchorRecord[],
  traffic: TrafficEvidenceRecord[],
): NormalizedVulnFinding[] {
  const vulnAnchors = anchors.filter(
    (a) =>
      (a.relation === "vuln_confirmed" || a.relation === "vuln_verify") &&
      a.severity !== "ignore",
  );
  if (vulnAnchors.length === 0) return [];

  return vulnAnchors.map((anchor) => {
    const sev: VulnSeverity = anchor.severity ?? "info";
    const clause = anchor.policy_clause_matched || node.policy_clause_matched || undefined;
    const rawSteps =
      anchor.repro_steps && anchor.repro_steps.length > 0
        ? anchor.repro_steps
        : node.repro_steps && node.repro_steps.length > 0
          ? node.repro_steps
          : [];

    const snapshots =
      anchor.http_snapshots && anchor.http_snapshots.length > 0
        ? anchor.http_snapshots
        : node.http_snapshots && node.http_snapshots.length > 0
          ? node.http_snapshots
          : [];

    let steps: AssetReproStep[] = rawSteps;
    if (steps.length === 0) {
      const matchedTraffic =
        traffic.find((t) => anchor.evidence_sha256 && t.sha256 === anchor.evidence_sha256) ??
        traffic[0];
      const matchedSnap =
        snapshots.find((s) => anchor.evidence_sha256 && s.sha256 === anchor.evidence_sha256) ??
        snapshots[0];
      steps = [
        {
          step_number: 1,
          title: "定位授权资产与功能入口",
          navigation_path: node.display_name,
          action: `进入资产节点 ${node.display_name}（规范键: ${node.canonical_key}），确认目标业务接口位于授权范围。`,
        },
        {
          step_number: 2,
          title: "构造最小验证请求并捕获流量证据",
          action: matchedTraffic
            ? `向 ${matchedTraffic.method} ${matchedTraffic.url} 发送最小无害 Proof-of-Existence 验证请求（HTTP ${matchedTraffic.status_code ?? "-"}）。`
            : `在会话 ${anchor.run_id} 动机图节点 ${anchor.graph_node_id} 中执行最小验证探测。`,
          http_request: matchedSnap?.request_raw ?? null,
          http_response: matchedSnap?.response_raw ?? null,
          evidence_sha256: anchor.evidence_sha256 ?? matchedSnap?.sha256 ?? matchedTraffic?.sha256 ?? null,
        },
        {
          step_number: 3,
          title: "核验 JEV 裁决与证据指纹",
          action:
            anchor.verdict_summary ||
            (anchor.relation === "vuln_confirmed"
              ? "JEV 已完成确定性差分校验并晋升为 Confirmed 漏洞。"
              : "当前处于待复核 (NeedsVerify) 状态，建议结合对照流量进一步确认。"),
          evidence_sha256: anchor.evidence_sha256 ?? null,
        },
      ];
    }

    const navPath = steps.find((s) => s.navigation_path)?.navigation_path ?? undefined;

    return {
      anchor,
      title:
        anchor.vuln_title ||
        (anchor.relation === "vuln_confirmed" ? "已确认漏洞" : "待验证发现"),
      severity: sev,
      verdictLabel:
        anchor.relation === "vuln_confirmed"
          ? anchor.manual_override
            ? "Human Confirmed"
            : "JEV Confirmed"
          : "待人工复核",
      verdictSummary: anchor.verdict_summary ?? undefined,
      policyClauseMatched: clause,
      navigationPath: navPath,
      reproSteps: steps,
      httpSnapshots: snapshots,
      evidenceSha256: anchor.evidence_sha256 ?? undefined,
    };
  });
}

export function buildEnrichedGraph(
  nodes: AssetNodeRecord[],
  anchors: AssetAnchorRecord[],
  traffic: TrafficEvidenceRecord[],
  explicitCrossEdges?: CrossAssetEdge[],
): {
  enrichedNodes: EnrichedAssetNode[];
  enrichedById: Map<string, EnrichedAssetNode>;
  forceNodes: ForceNodeInput[];
  forceEdges: ForceEdgeInput[];
} {
  const anchorsByAsset = new Map<string, AssetAnchorRecord[]>();
  for (const a of anchors) {
    const list = anchorsByAsset.get(a.asset_id) ?? [];
    list.push(a);
    anchorsByAsset.set(a.asset_id, list);
  }

  const trafficByAsset = new Map<string, TrafficEvidenceRecord[]>();
  for (const t of traffic) {
    if (!t.asset_id) continue;
    const list = trafficByAsset.get(t.asset_id) ?? [];
    list.push(t);
    trafficByAsset.set(t.asset_id, list);
  }

  const childCountByParent = new Map<string, number>();
  const nodeIdSet = new Set(nodes.map((n) => n.id));
  for (const n of nodes) {
    if (n.parent_id && nodeIdSet.has(n.parent_id)) {
      childCountByParent.set(n.parent_id, (childCountByParent.get(n.parent_id) ?? 0) + 1);
    }
  }

  const enrichedNodes: EnrichedAssetNode[] = nodes.map((node) => {
    const meta = safeParseMetadata(node.metadata_json);
    const businessTier = normalizeBusinessTier(node.business_tier ?? meta.businessTier);
    const suspectedHoneypot = Boolean(
      node.suspected_honeypot ||
        node.test_status === "suspected_honeypot" ||
        meta.suspectedHoneypot,
    );
    const honeypotReason = node.honeypot_reason || meta.honeypotReason || "";

    const nodeAnchors = anchorsByAsset.get(node.id) ?? [];
    const nodeTraffic = trafficByAsset.get(node.id) ?? [];
    const vulns = extractVulnFindings(node, nodeAnchors, nodeTraffic);

    // Collect inline snapshots deduplicated by id
    const snapMap = new Map<string, HttpSnapshotRecord>();
    for (const s of node.http_snapshots ?? []) snapMap.set(s.id, s);
    for (const a of nodeAnchors) {
      for (const s of a.http_snapshots ?? []) snapMap.set(s.id, s);
    }

    let highestSeverity: VulnSeverity | null = null;
    let bestScore = -1;
    for (const v of vulns) {
      if (v.severity === "ignore") continue;
      const sc = SEVERITY_ORDER[v.severity] ?? 0;
      if (sc > bestScore) {
        bestScore = sc;
        highestSeverity = v.severity;
      }
    }

    const childCount = childCountByParent.get(node.id) ?? 0;
    const anchorDensity =
      nodeAnchors.length + vulns.length * 2 + Math.min(nodeTraffic.length + snapMap.size, 6) * 0.4;
    const typeBonus =
      node.asset_type === "root_domain"
        ? 5
        : node.asset_type === "subdomain" || node.asset_type === "site"
          ? 2.5
          : 0;
    const weight = childCount * 1.4 + anchorDensity + typeBonus;
    // Connected Papers proportional radius (14px..32px)
    const radius = Math.min(32, Math.max(14, Math.round(14 + Math.sqrt(weight + 0.5) * 4.2)));

    return {
      node,
      meta,
      businessTier,
      suspectedHoneypot,
      honeypotReason,
      anchors: nodeAnchors,
      vulns,
      traffic: nodeTraffic,
      inlineSnapshots: Array.from(snapMap.values()),
      highestSeverity,
      childCount,
      radius,
      weight,
      shortLabel: shortenAssetLabel(node.display_name, node.asset_type),
    };
  });

  const enrichedById = new Map<string, EnrichedAssetNode>();
  for (const e of enrichedNodes) enrichedById.set(e.node.id, e);

  const forceNodes: ForceNodeInput[] = enrichedNodes.map((e) => ({
    id: e.node.id,
    parentId: e.node.parent_id,
    assetType: e.node.asset_type,
    radius: e.radius,
    weight: e.weight,
  }));

  const forceEdges: ForceEdgeInput[] = [];
  const edgeDedup = new Set<string>();

  const addEdge = (
    id: string,
    source: string,
    target: string,
    kind: "hierarchy" | "cross_ref",
    label?: string,
  ) => {
    if (!nodeIdSet.has(source) || !nodeIdSet.has(target) || source === target) return;
    const key =
      kind === "hierarchy"
        ? `h:${source}->${target}`
        : `c:${[source, target].sort().join("--")}`;
    if (edgeDedup.has(key)) return;
    edgeDedup.add(key);
    forceEdges.push({ id, source, target, kind, label });
  };

  // 1. Solid hierarchy edges from parent_id
  for (const e of enrichedNodes) {
    if (e.node.parent_id && nodeIdSet.has(e.node.parent_id)) {
      addEdge(`hier_${e.node.parent_id}_${e.node.id}`, e.node.parent_id, e.node.id, "hierarchy");
    }
  }

  // 2. Explicit cross-asset edges from backend DTO (CrossAssetEdge)
  if (Array.isArray(explicitCrossEdges)) {
    explicitCrossEdges.forEach((ce, idx) => {
      addEdge(
        ce.id || `cross_dto_${idx}`,
        ce.from_asset_id,
        ce.to_asset_id,
        "cross_ref",
        ce.label || ce.relation || "跨资产引用",
      );
    });
  }

  // 3. Cross-asset references from metadata_json (`cross_refs` / `references`)
  const idByKey = new Map<string, string>();
  for (const e of enrichedNodes) {
    idByKey.set(e.node.canonical_key.toLowerCase(), e.node.id);
    idByKey.set(e.node.display_name.toLowerCase(), e.node.id);
  }
  for (const e of enrichedNodes) {
    e.meta.crossRefTargets.forEach((targetRef, idx) => {
      const targetId =
        idByKey.get(targetRef.toLowerCase()) ?? (nodeIdSet.has(targetRef) ? targetRef : undefined);
      if (targetId && targetId !== e.node.id) {
        addEdge(`cross_meta_${e.node.id}_${idx}`, e.node.id, targetId, "cross_ref", "引用/泄露");
      }
    });
  }

  // 4. Cross-asset co-occurrence edges via shared run_id across distinct branches
  const assetsByRun = new Map<string, string[]>();
  for (const a of anchors) {
    if (!a.run_id || !nodeIdSet.has(a.asset_id)) continue;
    const list = assetsByRun.get(a.run_id) ?? [];
    if (!list.includes(a.asset_id)) list.push(a.asset_id);
    assetsByRun.set(a.run_id, list);
  }
  assetsByRun.forEach((assetIds, runId) => {
    if (assetIds.length < 2 || assetIds.length > 6) return;
    for (let i = 0; i < assetIds.length - 1; i++) {
      const a = enrichedById.get(assetIds[i]);
      const b = enrichedById.get(assetIds[i + 1]);
      if (!a || !b) continue;
      if (a.node.parent_id === b.node.id || b.node.parent_id === a.node.id) continue;
      addEdge(`cross_run_${runId}_${i}`, a.node.id, b.node.id, "cross_ref", "同会话关联");
    }
  });

  return { enrichedNodes, enrichedById, forceNodes, forceEdges };
}

export function validateSrcSummaryText(summary: string): { clean: boolean; warnings: string[] } {
  const warnings: string[] = [];
  if (/https?:\/\/[^\s]+/i.test(summary)) {
    warnings.push("漏洞简述包含 URL 链接，建议移除以符合 SRC 保密与表单规范");
  }
  if (
    /(union\s+select|<script|javascript:|alert\(|onerror=|;\s*cat\s+|curl\s+-|sqlmap)/i.test(
      summary,
    )
  ) {
    warnings.push("漏洞简述包含疑似利用 Payload，建议仅保留业务影响概述");
  }
  return { clean: warnings.length === 0, warnings };
}

export function buildFallbackSrcReport(
  workspaceName: string,
  enriched: EnrichedAssetNode,
  finding?: NormalizedVulnFinding | null,
): GeneratedSrcReportDto {
  const targetFinding = finding ?? enriched.vulns[0] ?? null;
  const sev: VulnSeverity = targetFinding?.severity ?? "medium";
  const sevMeta = SEVERITY_META[sev] ?? SEVERITY_META.medium;
  const domainMatch = enriched.node.display_name.match(/([a-z0-9-]+(?:\.[a-z0-9-]+)+)/i);
  const vulnDomain = domainMatch ? domainMatch[1] : enriched.node.canonical_key;
  const rawTitle = targetFinding?.title || "安全隐患";
  const vulnTitle = rawTitle.includes("-")
    ? rawTitle
    : `${workspaceName}-${enriched.shortLabel}-${rawTitle}`;

  const summary = `在 ${BUSINESS_TIER_META[enriched.businessTier].label} 业务模块的相关功能接口中存在「${rawTitle}」安全隐患，攻击者在满足前提条件下可能对业务数据完整性或访问控制边界造成影响，建议尽快修复校验逻辑。`;
  const check = validateSrcSummaryText(summary);

  const stepsMd = (targetFinding?.reproSteps ?? [])
    .map((s) => {
      const parts = [`${s.step_number}. **${s.title}**`];
      if (s.navigation_path) parts.push(`   - 功能导航路径：\`${s.navigation_path}\``);
      if (s.action) parts.push(`   - 操作说明：${s.action}`);
      if (s.http_request) parts.push(`   - 脱敏请求包：\n\`\`\`http\n${s.http_request}\n\`\`\``);
      if (s.http_response) parts.push(`   - 脱敏响应包：\n\`\`\`http\n${s.http_response}\n\`\`\``);
      if (s.evidence_sha256) parts.push(`   - 证据 SHA-256：\`${s.evidence_sha256}\``);
      return parts.join("\n");
    })
    .join("\n\n");

  const policyBasis = targetFinding?.policyClauseMatched
    ? `业务等级 ${BUSINESS_TIER_META[enriched.businessTier].label} · 命中条款：${targetFinding.policyClauseMatched}`
    : `业务等级 ${BUSINESS_TIER_META[enriched.businessTier].label}（默认评分标准）`;

  const remediation = `1. **根因定位**：服务端在关键输入/权限边界未做严格的服务端鉴权与白名单校验。\n2. **修复建议**：在服务端统一校验当前登录态归属与参数合法性，遵循最小权限原则并补充自动化回归测试。`;

  const markdown = [
    `# ${vulnTitle}`,
    "",
    `- **项目名称**：${workspaceName}`,
    `- **漏洞标题**：${vulnTitle}`,
    `- **漏洞域名**：${vulnDomain}`,
    `- **漏洞类型**：Web漏洞 / 越权与逻辑漏洞`,
    `- **漏洞等级**：${sevMeta.label}（${policyBasis}）`,
    "",
    "## 漏洞简述",
    summary,
    "",
    "## 复现步骤",
    stepsMd || "1. 见关联会话动机图与 HTTP 流量快照。",
    "",
    "## 修复建议",
    remediation,
  ].join("\n");

  return {
    report_path: `reports/src_${enriched.node.id.slice(0, 8)}.md`,
    fields: {
      program_name: workspaceName,
      vuln_title: vulnTitle,
      vuln_domain: vulnDomain,
      vuln_category_l1: "Web漏洞",
      vuln_category_l2: "越权与逻辑漏洞",
      severity: sev,
      policy_clause_basis: policyBasis,
      summary,
      repro_steps_markdown: stepsMd || "1. 见关联会话动机图与 HTTP 流量快照。",
      remediation,
    },
    markdown,
    summary_validation_passed: check.clean,
    summary_validation_warnings: check.warnings,
  };
}
