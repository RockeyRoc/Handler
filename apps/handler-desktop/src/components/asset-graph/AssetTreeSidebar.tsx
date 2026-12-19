import React, { useMemo, useState } from "react";
import {
  AlertTriangle,
  ChevronDown,
  ChevronRight,
  Globe,
  Lock,
  Search,
  X,
} from "lucide-react";
import {
  ASSET_TYPE_LABELS,
  BUSINESS_TIER_META,
  SEVERITY_META,
  TEST_STATUS_META,
  type EnrichedAssetNode,
  type ExtendedStatusFilter,
} from "./graphHelpers";

interface AssetTreeSidebarProps {
  nodes: EnrichedAssetNode[];
  totalCount: number;
  selectedNodeId: string | null;
  searchQuery: string;
  onSearchChange: (q: string) => void;
  statusFilter: ExtendedStatusFilter;
  onStatusFilterChange: (s: ExtendedStatusFilter) => void;
  onSelectNode: (nodeId: string, centerOnCanvas: boolean) => void;
  honeypotCount: number;
}

const STATUS_CAPSULES: Array<{ value: ExtendedStatusFilter; label: string }> = [
  { value: "all", label: "全部" },
  { value: "untested", label: "未测" },
  { value: "in_progress", label: "进行中" },
  { value: "tested", label: "已测" },
  { value: "out_of_scope", label: "越界" },
  { value: "suspected_honeypot", label: "疑似蜜罐" },
];

export const AssetTreeSidebar: React.FC<AssetTreeSidebarProps> = ({
  nodes,
  totalCount,
  selectedNodeId,
  searchQuery,
  onSearchChange,
  statusFilter,
  onStatusFilterChange,
  onSelectNode,
  honeypotCount,
}) => {
  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});

  const childrenMap = useMemo(() => {
    const map = new Map<string, EnrichedAssetNode[]>();
    const ids = new Set(nodes.map((e) => e.node.id));
    for (const item of nodes) {
      const parentKey =
        item.node.parent_id && ids.has(item.node.parent_id) ? item.node.parent_id : "__root__";
      const arr = map.get(parentKey) ?? [];
      arr.push(item);
      map.set(parentKey, arr);
    }
    // Sort siblings: vulns desc, then type weight, then display_name
    map.forEach((arr) => {
      arr.sort(
        (a, b) =>
          b.vulns.length - a.vulns.length ||
          b.weight - a.weight ||
          a.node.display_name.localeCompare(b.node.display_name),
      );
    });
    return map;
  }, [nodes]);

  const renderTree = (
    parentKey: string,
    depth: number,
    visited: Set<string> = new Set(),
  ): React.ReactNode => {
    if (depth > 16) return null;
    const items = childrenMap.get(parentKey) ?? [];
    return items.map((item) => {
      const { node, vulns, highestSeverity, suspectedHoneypot, businessTier } = item;
      if (visited.has(node.id)) return null;
      const nextVisited = new Set(visited);
      nextVisited.add(node.id);
      const kids = childrenMap.get(node.id) ?? [];
      const expanded = expandedIds[node.id] ?? depth < 2;
      const selected = node.id === selectedNodeId;
      const sevBadge = highestSeverity ? SEVERITY_META[highestSeverity] : null;
      const stMeta = TEST_STATUS_META[node.test_status] ?? TEST_STATUS_META.untested;

      return (
        <div key={node.id}>
          <div
            onClick={() => onSelectNode(node.id, true)}
            style={{ paddingLeft: `${Math.min(depth, 5) * 12 + 6}px` }}
            className={`group flex items-center gap-1.5 py-1.5 pr-2 rounded-xl cursor-pointer text-[11px] transition-colors select-none ${
              selected
                ? "bg-[var(--bg-pill-selected)] text-[var(--text-primary)] font-medium ring-1 ring-[var(--ring-card-focus)]"
                : "text-[var(--text-secondary)] hover:bg-[var(--bg-pill-hover)] hover:text-[var(--text-primary)]"
            }`}
          >
            {kids.length > 0 ? (
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  setExpandedIds((prev) => ({ ...prev, [node.id]: !expanded }));
                }}
                className="p-0.5 rounded hover:bg-[var(--bg-pill-hover)] text-[var(--text-muted)] shrink-0"
                aria-label={expanded ? "折叠子节点" : "展开子节点"}
              >
                {expanded ? (
                  <ChevronDown className="w-3 h-3" />
                ) : (
                  <ChevronRight className="w-3 h-3" />
                )}
              </button>
            ) : (
              <span className="w-4 shrink-0 flex items-center justify-center">
                <span
                  className="w-1.5 h-1.5 rounded-full"
                  style={{
                    backgroundColor: suspectedHoneypot
                      ? "#f59e0b"
                      : sevBadge
                        ? sevBadge.textVar
                        : "var(--text-muted)",
                    opacity: sevBadge || suspectedHoneypot ? 0.95 : 0.45,
                  }}
                />
              </span>
            )}

            <span className="px-1.5 py-0.5 rounded-md bg-[var(--bg-canvas)]/80 border border-[var(--border-subtle)] text-[9px] text-[var(--text-muted)] shrink-0">
              {ASSET_TYPE_LABELS[node.asset_type] ?? node.asset_type}
            </span>

            <span
              className="flex-1 min-w-0 font-mono text-[11px] fade-text-right"
              title={node.display_name}
            >
              {node.display_name}
            </span>

            <div className="flex items-center gap-1 shrink-0">
              {(businessTier === "L0" || businessTier === "L1") && (
                <span
                  className={`px-1 py-0.2 rounded text-[9px] font-mono border ${BUSINESS_TIER_META[businessTier].cls}`}
                  title={BUSINESS_TIER_META[businessTier].desc}
                >
                  {businessTier}
                </span>
              )}

              {node.manual_override && (
                <span
                  className="inline-flex items-center justify-center w-4 h-4 rounded-full bg-amber-500/15 text-amber-400 border border-amber-500/35"
                  title="人工锁定 (manual_override = 1)"
                >
                  <Lock className="w-2.5 h-2.5" />
                </span>
              )}

              {suspectedHoneypot && (
                <span
                  className="inline-flex items-center justify-center w-4 h-4 rounded-full bg-amber-500/20 text-amber-400 border border-amber-500/50"
                  title={item.honeypotReason || "疑似 AI 蜜罐 / 焦油坑"}
                >
                  <AlertTriangle className="w-2.5 h-2.5" />
                </span>
              )}

              {vulns.length > 0 ? (
                <span
                  className={`px-1.5 py-0.5 rounded-full border text-[9px] font-mono font-medium ${
                    sevBadge ? sevBadge.cls : SEVERITY_META.info.cls
                  }`}
                >
                  {vulns.length} 洞
                </span>
              ) : (
                <span
                  className={`px-1.5 py-0.5 rounded-full border text-[9px] opacity-80 ${stMeta.cls}`}
                >
                  {stMeta.label}
                </span>
              )}
            </div>
          </div>
          {kids.length > 0 && expanded && renderTree(node.id, depth + 1, nextVisited)}
        </div>
      );
    });
  };

  return (
    <div className="h-full flex flex-col min-h-0 bg-[var(--bg-rail)]/65">
      {/* Search + Capsule Filters */}
      <div className="p-3 border-b border-[var(--border-subtle)] space-y-2.5 shrink-0">
        <div className="relative flex items-center">
          <Search className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-3 pointer-events-none" />
          <input
            value={searchQuery}
            onChange={(e) => onSearchChange(e.target.value)}
            placeholder="搜索域名 / 路径 / 指纹 / 漏洞..."
            className="w-full pl-8 pr-7 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] transition outline-none"
          />
          {searchQuery && (
            <button
              type="button"
              onClick={() => onSearchChange("")}
              className="absolute right-2.5 p-0.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              aria-label="清空搜索"
            >
              <X className="w-3 h-3" />
            </button>
          )}
        </div>

        <div className="flex items-center gap-1 flex-wrap text-[10px]">
          {STATUS_CAPSULES.map((cap) => {
            const active = statusFilter === cap.value;
            const isHoneypot = cap.value === "suspected_honeypot";
            return (
              <button
                key={cap.value}
                type="button"
                onClick={() => onStatusFilterChange(cap.value)}
                className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full border transition ${
                  active
                    ? isHoneypot
                      ? "bg-amber-500/20 border-amber-500/60 text-amber-300 font-medium"
                      : "bg-[var(--bg-pill-selected)] border-[var(--border-strong)] text-[var(--text-primary)] font-medium"
                    : "border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-secondary)] hover:border-[var(--border-strong)]"
                }`}
              >
                {isHoneypot && <AlertTriangle className="w-2.5 h-2.5 text-amber-400" />}
                <span>{cap.label}</span>
                {isHoneypot && honeypotCount > 0 && (
                  <span className="font-mono text-[9px] text-amber-400">{honeypotCount}</span>
                )}
              </button>
            );
          })}
        </div>

        <div className="flex items-center justify-between text-[10px] text-[var(--text-muted)] px-0.5">
          <span>层级资产树</span>
          <span className="font-mono">
            {nodes.length} / {totalCount}
          </span>
        </div>
      </div>

      {/* Hierarchy Tree Body */}
      <div className="flex-1 overflow-y-auto p-2 space-y-0.5">
        {nodes.length === 0 ? (
          <div className="py-12 px-4 text-center text-xs text-[var(--text-muted)] space-y-2">
            <Globe className="w-7 h-7 mx-auto opacity-35" />
            <p className="font-medium text-[var(--text-secondary)]">
              {totalCount === 0 ? "暂无资产节点" : "无匹配资产"}
            </p>
            <p className="text-[11px] leading-relaxed">
              {totalCount === 0
                ? "点击上方「+ 新增资产」或「批量导入」快速构建项目资产母图"
                : "尝试清空搜索词或切换上方状态筛选胶囊"}
            </p>
          </div>
        ) : (
          renderTree("__root__", 0)
        )}
      </div>
    </div>
  );
};
