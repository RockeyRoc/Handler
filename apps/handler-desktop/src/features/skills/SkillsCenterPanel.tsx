import React, { useCallback, useEffect, useState } from "react";
import {
  CheckCircle2,
  Link2,
  Plus,
  Search,
  Sparkles,
  Star,
  Wand2,
  WifiOff,
} from "lucide-react";
import { skillsInstall, skillsList } from "../../api/bridge";
import type {
  SkillLibraryState,
  SkillListItemDto,
  SkillListResponseDto,
} from "../../types/handler";
import { CapsuleSelect } from "../../components/CapsuleSelect";
import {
  PTES_STAGE_OPTIONS,
  SKILL_CATEGORIES,
  SKILL_CATEGORY_LABEL_MAP,
  SKILL_ENV_OPTIONS,
  sourceBadgeLabel,
} from "./constants";
import { SkillDetailModal } from "./SkillDetailModal";

interface SkillsCenterPanelProps {
  workspacePath: string;
  selectedRunId: string | null;
  libState: SkillLibraryState;
  stagedOptCount: number;
  onToggleRouter: () => void;
  onOpenOptModal: () => void;
  onOpenAddSkillModal: () => void;
  onTriggerOpt: (slug: string) => void;
  onInsertPrompt: (text: string) => void;
  onStatusToast: (msg: string) => void;
}

type QuickViewScope = "all" | "featured" | "installed";

export const SkillsCenterPanel: React.FC<SkillsCenterPanelProps> = ({
  libState,
  stagedOptCount,
  onToggleRouter,
  onOpenOptModal,
  onOpenAddSkillModal,
  onTriggerOpt,
  onInsertPrompt,
  onStatusToast,
}) => {
  const [scope, setScope] = useState<QuickViewScope>("all");
  const [category, setCategory] = useState<string>("all");
  const [stage, setStage] = useState<string>("all");
  const [envFilter, setEnvFilter] = useState<string>("all");
  const [offlineOnly, setOfflineOnly] = useState<boolean>(false);
  const [query, setQuery] = useState<string>("");
  const [data, setData] = useState<SkillListResponseDto | null>(null);
  const [loading, setLoading] = useState(false);
  const [detailSlug, setDetailSlug] = useState<string | null>(null);

  const reload = useCallback(async () => {
    setLoading(true);
    try {
      const res = await skillsList({
        query: query.trim() || null,
        category: category === "all" ? null : category,
        stage: stage === "all" ? null : stage,
        envFilter: envFilter === "all" ? null : envFilter,
        installedOnly: scope === "installed",
        featuredOnly: scope === "featured",
        offlineOnly,
      });
      setData(res);
    } catch (err) {
      onStatusToast(`加载技能列表失败: ${String(err)}`);
    } finally {
      setLoading(false);
    }
  }, [query, category, stage, envFilter, scope, offlineOnly, onStatusToast]);

  useEffect(() => {
    const t = window.setTimeout(() => {
      void reload();
    }, 100);
    return () => window.clearTimeout(t);
  }, [reload]);

  const domainCategories = SKILL_CATEGORIES.filter((c) => c.group === "domain");
  const scenarioCategories = SKILL_CATEGORIES.filter((c) => c.group === "scenario");

  const handleCardQuickAction = async (
    e: React.MouseEvent,
    item: SkillListItemDto,
  ) => {
    e.stopPropagation();
    if (!item.installed) {
      try {
        await skillsInstall(item.slug);
        await reload();
        onStatusToast(`已安装技能 /${item.slug}`);
      } catch (err) {
        onStatusToast(`安装失败: ${String(err)}`);
      }
      return;
    }
    onInsertPrompt(`@[skill:${item.slug}|${item.title}] `);
  };

  return (
    <div className="flex flex-col md:flex-row gap-5 items-start">
      {/* Left Navigation Sidebar (No Numeric Prefixes, Crisp 16px Monochrome Icons, Fixed Order) */}
      <aside className="w-full md:w-[228px] shrink-0 space-y-4 text-xs">
        {/* Top Quick Tabs */}
        <div className="space-y-1">
          <button
            type="button"
            onClick={() => {
              setScope("all");
              setCategory("all");
            }}
            className={`w-full flex items-center justify-between px-3.5 py-2 rounded-full transition ${
              scope === "all" && category === "all"
                ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium border border-[var(--border-subtle)]"
                : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/60 hover:text-[var(--text-primary)]"
            }`}
          >
            <span className="inline-flex items-center gap-2.5">
              <Sparkles className="w-4 h-4 shrink-0" />
              <span>全部技能</span>
            </span>
            <span className="text-[11px] font-mono text-[var(--text-muted)]">
              {data?.total_unique ?? 0}
            </span>
          </button>

          <button
            type="button"
            onClick={() => {
              setScope("featured");
              setCategory("all");
            }}
            className={`w-full flex items-center justify-between px-3.5 py-2 rounded-full transition ${
              scope === "featured" && category === "all"
                ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium border border-[var(--border-subtle)]"
                : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/60 hover:text-[var(--text-primary)]"
            }`}
          >
            <span className="inline-flex items-center gap-2.5">
              <Star className="w-4 h-4 shrink-0" />
              <span>Handler 精选</span>
            </span>
            <span className="text-[11px] font-mono text-[var(--text-muted)]">
              {data?.featured_count ?? 0}
            </span>
          </button>

          <button
            type="button"
            onClick={() => {
              setScope("installed");
              setCategory("all");
            }}
            className={`w-full flex items-center justify-between px-3.5 py-2 rounded-full transition ${
              scope === "installed" && category === "all"
                ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium border border-[var(--border-subtle)]"
                : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/60 hover:text-[var(--text-primary)]"
            }`}
          >
            <span className="inline-flex items-center gap-2.5">
              <CheckCircle2 className="w-4 h-4 shrink-0" />
              <span>已安装</span>
            </span>
            <span className="text-[11px] font-mono text-[var(--text-muted)]">
              {data?.installed_count ?? 0}
            </span>
          </button>
        </div>

        {/* Group 1: 安全技术领域 */}
        <div className="space-y-1">
          <div className="px-3 pb-1 text-[11px] font-medium text-[var(--text-muted)]">
            安全技术领域
          </div>
          {domainCategories.map((cat) => {
            const active = category === cat.id;
            const count = data?.category_counts[cat.id] ?? 0;
            return (
              <button
                key={cat.id}
                type="button"
                onClick={() => {
                  setScope("all");
                  setCategory(cat.id);
                }}
                className={`w-full flex items-center justify-between px-3.5 py-1.5 rounded-full transition ${
                  active
                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium border border-[var(--border-subtle)]"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/60 hover:text-[var(--text-primary)]"
                }`}
              >
                <span className="inline-flex items-center gap-2.5 min-w-0 truncate">
                  <span className={active ? "text-[var(--text-primary)]" : "text-[var(--text-muted)]"}>
                    {cat.icon}
                  </span>
                  <span className="truncate">{cat.label}</span>
                </span>
                <span className="text-[11px] font-mono text-[var(--text-muted)] shrink-0">
                  {count}
                </span>
              </button>
            );
          })}
        </div>

        {/* Group 2: 实战场景与通用 */}
        <div className="space-y-1">
          <div className="px-3 pb-1 text-[11px] font-medium text-[var(--text-muted)]">
            实战场景与通用
          </div>
          {scenarioCategories.map((cat) => {
            const active = category === cat.id;
            const count = data?.category_counts[cat.id] ?? 0;
            return (
              <button
                key={cat.id}
                type="button"
                onClick={() => {
                  setScope("all");
                  setCategory(cat.id);
                }}
                className={`w-full flex items-center justify-between px-3.5 py-1.5 rounded-full transition ${
                  active
                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium border border-[var(--border-subtle)]"
                    : "text-[var(--text-secondary)] hover:bg-[var(--bg-card)]/60 hover:text-[var(--text-primary)]"
                }`}
              >
                <span className="inline-flex items-center gap-2.5 min-w-0 truncate">
                  <span className={active ? "text-[var(--text-primary)]" : "text-[var(--text-muted)]"}>
                    {cat.icon}
                  </span>
                  <span className="truncate">{cat.label}</span>
                </span>
                <span className="text-[11px] font-mono text-[var(--text-muted)] shrink-0">
                  {count}
                </span>
              </button>
            );
          })}
        </div>
      </aside>

      {/* Right Main Area: Search + Orthogonal Capsule Filters + 3-Col Card Grid */}
      <div className="flex-1 min-w-0 space-y-4">
        {/* Top Row: Search + SkillOpt + Add Skill */}
        <div className="flex flex-wrap items-center gap-2">
          <div className="flex-1 min-w-[240px] relative">
            <Search className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-3.5 top-1/2 -translate-y-1/2" />
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="搜索技能名称、CVE、漏洞类型、工具..."
              className="w-full pl-9 pr-4 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none focus:border-[var(--border-strong)] transition"
            />
          </div>

          <button
            type="button"
            onClick={onOpenOptModal}
            className="inline-flex items-center gap-1.5 px-3.5 py-2 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] transition"
          >
            <Wand2 className="w-3.5 h-3.5 text-amber-300" />
            <span>SkillOpt ({stagedOptCount})</span>
          </button>

          <button
            type="button"
            onClick={onOpenAddSkillModal}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium hover:opacity-90 transition"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>添加技能</span>
          </button>
        </div>

        {/* Second Row: Orthogonal Filters (All Capsule Pills) */}
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex flex-wrap items-center gap-2">
            <CapsuleSelect
              size="xs"
              value={stage}
              onChange={setStage}
              options={PTES_STAGE_OPTIONS}
              placeholder="环节"
            />
            <CapsuleSelect
              size="xs"
              value={envFilter}
              onChange={setEnvFilter}
              options={SKILL_ENV_OPTIONS}
              placeholder="环境"
            />
            <button
              type="button"
              onClick={() => setOfflineOnly((v) => !v)}
              className={`inline-flex items-center gap-1.5 px-3 py-1 rounded-full text-[11px] border transition ${
                offlineOnly
                  ? "bg-emerald-500/15 border-emerald-500/35 text-emerald-300"
                  : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
            >
              <WifiOff className="w-3 h-3" />
              <span>离线单兵就绪</span>
            </button>
            <span className="text-[11px] text-[var(--text-muted)] pl-1">
              {loading ? "加载中..." : `${data?.items.length ?? 0} 项匹配`}
            </span>
          </div>

          <button
            type="button"
            onClick={onToggleRouter}
            className={`inline-flex items-center gap-1.5 px-3 py-1 rounded-full text-[11px] border transition ${
              libState.router_enabled
                ? "bg-emerald-500/12 border-emerald-500/35 text-emerald-300"
                : "bg-[var(--bg-card)] border-[var(--border-subtle)] text-[var(--text-secondary)]"
            }`}
            title="开启后通过路由元技能按需加载，不撑爆上下文"
          >
            <Link2 className="w-3 h-3" />
            <span>路由元技能: {libState.router_enabled ? "ON" : "OFF"}</span>
          </button>
        </div>

        {/* 3-Column Deduplicated Skill Card Grid */}
        <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3">
          {(data?.items ?? []).map((item) => (
            <div
              key={item.slug}
              onClick={() => setDetailSlug(item.slug)}
              className="group rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] p-4 flex flex-col justify-between gap-3 cursor-pointer transition min-h-[144px]"
            >
              <div className="space-y-1.5">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
                      {item.title}
                    </div>
                    <div className="text-[10px] font-mono text-[var(--text-muted)] truncate">
                      /{item.slug}
                    </div>
                  </div>
                  <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] text-[var(--text-secondary)] shrink-0">
                    {sourceBadgeLabel(item.source)}
                  </span>
                </div>
                <p className="text-xs text-[var(--text-secondary)] line-clamp-2 leading-relaxed">
                  {item.summary}
                </p>
              </div>

              <div className="flex items-center justify-between gap-2 pt-1">
                <div className="flex items-center gap-1.5 min-w-0 truncate">
                  <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] text-[10px] text-[var(--text-muted)] truncate">
                    {SKILL_CATEGORY_LABEL_MAP[item.category] || item.category}
                  </span>
                  {item.missing_bins.length > 0 && (
                    <span
                      className="px-1.5 py-0.5 rounded-full bg-amber-500/12 text-amber-300 text-[10px] font-mono shrink-0"
                      title={`缺失依赖工具: ${item.missing_bins.join(", ")}`}
                    >
                      缺 {item.missing_bins.length}
                    </span>
                  )}
                </div>

                <div className="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      setDetailSlug(item.slug);
                    }}
                    className="px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] hover:bg-[var(--bg-popover)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                  >
                    查看
                  </button>
                  <button
                    type="button"
                    onClick={(e) => void handleCardQuickAction(e, item)}
                    className="px-2.5 py-1 rounded-full bg-[var(--bg-popover)] hover:bg-[var(--accent-primary)] hover:text-[var(--accent-fg)] border border-[var(--border-strong)] text-[11px] font-medium text-[var(--text-primary)] transition"
                  >
                    {item.installed ? "注入" : "安装"}
                  </button>
                </div>
              </div>
            </div>
          ))}
        </div>

        {!loading && (data?.items.length ?? 0) === 0 && (
          <div className="py-16 text-center rounded-2xl border border-dashed border-[var(--border-subtle)] text-xs text-[var(--text-muted)]">
            当前筛选条件下暂无匹配技能，试试清空关键词或切换环节/环境过滤。
          </div>
        )}
      </div>

      {/* Centered Skill Detail Modal (matching Screenshot 5) */}
      <SkillDetailModal
        slug={detailSlug}
        onClose={() => setDetailSlug(null)}
        onInjectSkill={onInsertPrompt}
        onTriggerOpt={onTriggerOpt}
        onChanged={() => void reload()}
        onStatusToast={onStatusToast}
      />
    </div>
  );
};
