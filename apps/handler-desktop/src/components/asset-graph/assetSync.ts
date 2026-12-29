import type {
  AssetGraphViewDto,
  AssetNodeRecord,
  RunRecord,
} from "../../types/handler";
import type {
  PentestAssetDto,
  PentestFindingDto,
  PentestTaskDto,
} from "../../api/v080Rpc";
import { buildEnrichedGraph } from "./graphHelpers";

export type UnifiedAssetBucket =
  | "company"
  | "root_domain"
  | "ip"
  | "subdomain"
  | "app"
  | "service"
  | "endpoint";

/** Unified 7-type palette shared 1:1 across 态势图, 资产, 发现, and 总览 */
export const UNIFIED_ASSET_META: Record<
  UnifiedAssetBucket,
  { label: string; color: string; stroke: string; pillCls: string }
> = {
  company: {
    label: "企业",
    color: "#f59e0b",
    stroke: "#fcd34d",
    pillCls: "bg-amber-500/15 text-amber-300 border-amber-500/35",
  },
  root_domain: {
    label: "根域名",
    color: "#38bdf8",
    stroke: "#7dd3fc",
    pillCls: "bg-sky-500/15 text-sky-300 border-sky-500/35",
  },
  ip: {
    label: "IP",
    color: "#a78bfa",
    stroke: "#c4b5fd",
    pillCls: "bg-violet-500/15 text-violet-300 border-violet-500/35",
  },
  subdomain: {
    label: "子域名",
    color: "#34d399",
    stroke: "#6ee7b7",
    pillCls: "bg-emerald-500/15 text-emerald-300 border-emerald-500/35",
  },
  app: {
    label: "应用",
    color: "#fb7185",
    stroke: "#fda4af",
    pillCls: "bg-rose-500/15 text-rose-300 border-rose-500/35",
  },
  service: {
    label: "服务",
    color: "#2dd4bf",
    stroke: "#5eead4",
    pillCls: "bg-teal-500/15 text-teal-300 border-teal-500/35",
  },
  endpoint: {
    label: "接口",
    color: "#facc15",
    stroke: "#fde047",
    pillCls: "bg-yellow-500/15 text-yellow-300 border-yellow-500/35",
  },
};

export const UNIFIED_ASSET_ORDER: UnifiedAssetBucket[] = [
  "company",
  "root_domain",
  "ip",
  "subdomain",
  "app",
  "service",
  "endpoint",
];

/** Unified 3-state test coverage ring palette matching Image 4 */
export const UNIFIED_STATUS_RINGS: Array<{
  key: "tested" | "in_progress" | "untested";
  label: string;
  color: string;
}> = [
  { key: "tested", label: "已测试", color: "#34d399" },
  { key: "in_progress", label: "测试中", color: "#f59e0b" },
  { key: "untested", label: "未测试", color: "#71717a" },
];

const IPV4_RE = /^(?:\d{1,3}\.){3}\d{1,3}(?::\d+)?$/;
const IPV6_RE = /^\[?[0-9a-fA-F:]+\]?(?::\d+)?$/;

export function isIpHostString(raw: string): boolean {
  const cleaned = raw
    .trim()
    .replace(/^https?:\/\//i, "")
    .split("/")[0]
    .trim();
  if (!cleaned) return false;
  if (IPV4_RE.test(cleaned)) return true;
  if (cleaned.includes(":") && cleaned.split(":").length > 2 && IPV6_RE.test(cleaned)) {
    return true;
  }
  return false;
}

/** Map an AssetGraph node to one of the 7 unified buckets (or null for sub-metadata nodes). */
export function mapAssetNodeToBucket(node: AssetNodeRecord): UnifiedAssetBucket | null {
  switch (node.asset_type) {
    case "root_domain":
      return isIpHostString(node.display_name) || isIpHostString(node.canonical_key)
        ? "ip"
        : "root_domain";
    case "subdomain":
      return isIpHostString(node.display_name) || isIpHostString(node.canonical_key)
        ? "ip"
        : "subdomain";
    case "site":
      return "app";
    case "service":
      return "service";
    case "endpoint":
      return "endpoint";
    case "parameter":
      return "endpoint";
    case "fingerprint":
      return "app";
    case "credential_ref":
      return "service";
    default:
      return null;
  }
}

/** Map an AssetGraph node to its primary 资产 tab bucket (excluding parameter/fingerprint/credential_ref duplication). */
export function mapAssetNodeToPrimaryTab(node: AssetNodeRecord): UnifiedAssetBucket | null {
  switch (node.asset_type) {
    case "root_domain":
      return isIpHostString(node.display_name) || isIpHostString(node.canonical_key)
        ? "ip"
        : "root_domain";
    case "subdomain":
      return isIpHostString(node.display_name) || isIpHostString(node.canonical_key)
        ? "ip"
        : "subdomain";
    case "site":
      return "app";
    case "service":
      return "service";
    case "endpoint":
      return "endpoint";
    default:
      return null;
  }
}

export function normalizeTestStatusForTable(
  status: string,
): "tested" | "testing" | "untested" {
  if (status === "tested") return "tested";
  if (status === "in_progress" || status === "testing") return "testing";
  return "untested";
}

export function extractSyncedFromAssetGraph(
  view: AssetGraphViewDto | null,
  projectId: string,
): {
  assets: PentestAssetDto[];
  findings: PentestFindingDto[];
  typeCounts: Record<UnifiedAssetBucket, number>;
  inScopeCount: number;
  testedCount: number;
  severityCounts: { critical: number; high: number; medium: number; low: number };
} {
  const typeCounts: Record<UnifiedAssetBucket, number> = {
    company: 0,
    root_domain: 0,
    ip: 0,
    subdomain: 0,
    app: 0,
    service: 0,
    endpoint: 0,
  };
  const severityCounts = { critical: 0, high: 0, medium: 0, low: 0 };

  if (!view) {
    return {
      assets: [],
      findings: [],
      typeCounts,
      inScopeCount: 0,
      testedCount: 0,
      severityCounts,
    };
  }

  const enriched = buildEnrichedGraph(
    view.nodes ?? [],
    view.anchors ?? [],
    view.traffic ?? [],
    view.cross_asset_edges,
  );

  const assets: PentestAssetDto[] = [];
  const findings: PentestFindingDto[] = [];

  for (const item of enriched.enrichedNodes) {
    const activeVulns = item.vulns.filter((v) => v.severity !== "ignore");
    const bucket = mapAssetNodeToPrimaryTab(item.node);
    if (bucket) {
      typeCounts[bucket] += 1;
      assets.push({
        id: item.node.id,
        project_id: projectId,
        company_id: null,
        asset_type: bucket,
        name: item.node.display_name,
        value: item.node.canonical_key || item.node.display_name,
        parent_id: item.node.parent_id ?? null,
        in_scope: item.node.test_status !== "out_of_scope",
        test_status: normalizeTestStatusForTable(item.node.test_status),
        tech: item.meta.fingerprints ?? [],
        finding_count: activeVulns.length,
        updated_at: item.node.updated_at || item.node.created_at || "",
      });
    }

    for (const v of activeVulns) {
      const sev = v.severity;
      if (sev === "critical" || sev === "high" || sev === "medium" || sev === "low") {
        severityCounts[sev] += 1;
      }
      const isConfirmed = v.anchor.relation === "vuln_confirmed";
      findings.push({
        id: `ag_anchor::${v.anchor.id}`,
        project_id: projectId,
        task_id: v.anchor.run_id || "-",
        asset_id: item.node.id,
        asset_label: item.node.display_name,
        title: v.title || `${item.node.display_name} 安全发现`,
        severity: sev,
        status: isConfirmed ? "confirmed" : "open",
        category: v.policyClauseMatched || item.node.asset_type,
        cwe_cve: v.anchor.relation,
        summary: v.verdictSummary || item.meta.notes || v.title || "",
        evidence: [v.evidenceSha256, v.navigationPath].filter((x): x is string => Boolean(x)),
        retest_verdict: isConfirmed ? "verified" : "needs_review",
        traffic_count: item.traffic.length,
        created_at: v.anchor.created_at || item.node.created_at || "",
        updated_at: v.anchor.created_at || item.node.updated_at || "",
      });
    }
  }

  const inScopeCount =
    view.summary?.total_in_scope ??
    view.nodes.filter((n) => n.test_status !== "out_of_scope").length;
  const testedCount =
    view.summary?.tested_in_scope ??
    view.nodes.filter((n) => n.test_status === "tested").length;

  return {
    assets,
    findings,
    typeCounts,
    inScopeCount,
    testedCount,
    severityCounts,
  };
}

export function normalizeRunStatusForTask(status: string): string {
  const s = (status || "").toLowerCase();
  if (s === "running" || s === "active") return "running";
  if (s === "completed" || s === "done" || s === "succeeded") return "completed";
  if (s === "failed" || s === "error") return "failed";
  if (s === "paused" || s === "stopped") return "paused";
  if (s === "queued" || s === "pending") return "queued";
  if (s === "timed_out" || s === "timeout") return "timed_out";
  return "created";
}

export function mergeRunsWithPentestTasks(
  runs: RunRecord[],
  rpcTasks: PentestTaskDto[],
  findings: PentestFindingDto[],
  projectId: string,
  archivedRunIds: Set<string>,
  runCategories: Record<string, string>,
  runStars: Record<string, boolean>,
): PentestTaskDto[] {
  const findingCountsByTask = new Map<
    string,
    { critical: number; high: number; medium: number; low: number }
  >();
  for (const f of findings) {
    if (!f.task_id || f.task_id === "-") continue;
    const cur = findingCountsByTask.get(f.task_id) ?? {
      critical: 0,
      high: 0,
      medium: 0,
      low: 0,
    };
    if (f.severity === "critical") cur.critical += 1;
    else if (f.severity === "high") cur.high += 1;
    else if (f.severity === "medium") cur.medium += 1;
    else if (f.severity === "low") cur.low += 1;
    findingCountsByTask.set(f.task_id, cur);
  }

  const rpcById = new Map<string, PentestTaskDto>();
  for (const t of rpcTasks) {
    rpcById.set(t.id, t);
  }

  const merged: PentestTaskDto[] = [];
  const seen = new Set<string>();

  for (const run of runs) {
    seen.add(run.id);
    const existing = rpcById.get(run.id);
    const normStatus = normalizeRunStatusForTask(run.status);
    const fCounts = findingCountsByTask.get(run.id) ?? existing?.finding_counts ?? {};
    const title = (run.title && run.title.trim()) || run.goal || run.target || run.id;
    merged.push({
      id: run.id,
      project_id: projectId,
      name: existing?.name || title,
      description: existing?.description || run.goal || "",
      target: existing?.target || run.target || "-",
      category: runCategories[run.id] ?? existing?.category ?? "uncategorized",
      status: normStatus,
      starred:
        run.id in runStars
          ? Boolean(runStars[run.id])
          : Boolean(existing?.starred || run.pinned),
      archived: archivedRunIds.has(run.id) || Boolean(existing?.archived),
      progress_done:
        existing?.progress_done ?? (normStatus === "completed" ? 1 : 0),
      progress_total: existing?.progress_total ?? 1,
      finding_counts: fCounts,
      token_usage: existing?.token_usage ?? 0,
      cache_hit_pct: existing?.cache_hit_pct ?? 0,
      updated_at: run.created_at || existing?.updated_at || "",
    });
  }

  for (const t of rpcTasks) {
    if (seen.has(t.id)) continue;
    merged.push({
      ...t,
      archived: archivedRunIds.has(t.id) || t.archived,
      category: runCategories[t.id] ?? t.category ?? "uncategorized",
      starred: t.id in runStars ? Boolean(runStars[t.id]) : t.starred,
    });
  }

  return merged;
}
