import React from "react";
import {
  FileText,
  Folder,
  Lightbulb,
  Link2,
  Pin,
  Shield,
  Trash2,
  User,
} from "lucide-react";
import type { MemoryKind, SharedMemoryRecord } from "../types/handler";

export const MEMORY_KIND_META: Record<
  string,
  { label: string; iconKey: "folder" | "link" | "shield" | "file" | "bulb" | "user" }
> = {
  project: { label: "项目事实", iconKey: "folder" },
  reference: { label: "参考资料", iconKey: "link" },
  global_asset: { label: "全局资产", iconKey: "shield" },
  session_report: { label: "会话战报", iconKey: "file" },
  lesson_learned: { label: "攻防教训", iconKey: "bulb" },
  user: { label: "用户偏好", iconKey: "user" },
  feedback: { label: "反馈约定", iconKey: "user" },
  finding: { label: "验证发现", iconKey: "shield" },
};

export const MEMORY_KIND_OPTIONS: { value: MemoryKind; label: string }[] = [
  { value: "project", label: "项目事实" },
  { value: "reference", label: "参考资料" },
  { value: "global_asset", label: "全局资产" },
  { value: "session_report", label: "会话战报" },
  { value: "lesson_learned", label: "攻防教训" },
  { value: "user", label: "用户偏好" },
  { value: "feedback", label: "反馈约定" },
  { value: "finding", label: "验证发现" },
];

export function renderMemoryKindIcon(kind: string, className = "w-4 h-4"): React.ReactNode {
  const iconKey = MEMORY_KIND_META[kind]?.iconKey ?? "file";
  const cls = `${className} shrink-0 stroke-[1.7]`;
  switch (iconKey) {
    case "folder":
      return <Folder className={cls} />;
    case "link":
      return <Link2 className={cls} />;
    case "shield":
      return <Shield className={cls} />;
    case "bulb":
      return <Lightbulb className={cls} />;
    case "user":
      return <User className={cls} />;
    default:
      return <FileText className={cls} />;
  }
}

export function formatRelativeTimeZh(updatedAt?: number | string | null): string {
  if (updatedAt == null) return "刚刚";
  let tsMs: number;
  if (typeof updatedAt === "number") {
    tsMs = updatedAt > 1e12 ? updatedAt : updatedAt * 1000;
  } else {
    const parsed = Date.parse(updatedAt);
    tsMs = Number.isNaN(parsed) ? Date.now() : parsed;
  }
  const diffSec = Math.max(0, Math.floor((Date.now() - tsMs) / 1000));
  if (diffSec < 60) return "刚刚";
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin} 分钟前`;
  const diffHour = Math.floor(diffMin / 60);
  if (diffHour < 24) return `${diffHour} 小时前`;
  const diffDay = Math.floor(diffHour / 24);
  if (diffDay < 30) return `${diffDay} 天前`;
  const diffMonth = Math.floor(diffDay / 30);
  if (diffMonth < 12) return `${diffMonth} 个月前`;
  const diffYear = Math.floor(diffMonth / 12);
  return `${diffYear} 年前`;
}

export function sanitizeMemoryTitle(title: string, kind: string): string {
  const cleaned = (title || "")
    .replace(/\b(session|run)[-_][a-z0-9]{4,}[-_a-z0-9]*/gi, "")
    .replace(/\[\[[^\]]+\]\]/g, "")
    .replace(/\s{2,}/g, " ")
    .replace(/^[\s·\-_:：]+|[\s·\-_:：]+$/g, "")
    .trim();
  if (cleaned) return cleaned;
  return MEMORY_KIND_META[kind]?.label ?? "项目记忆";
}

export function extractMemoryDescription(
  record: SharedMemoryRecord & { description?: string | null; summary?: string | null },
): string {
  const raw = (record.description || record.summary || "").trim();
  if (raw) {
    return raw
      .replace(/\[\[([^\]]+)\]\]/g, "$1")
      .replace(/\b(session|run)[-_][a-z0-9]{4,}[-_a-z0-9]*/gi, "")
      .replace(/\s+/g, " ")
      .trim();
  }
  if (record.gate_note && !record.gate_note.includes("session-")) {
    return record.gate_note.trim();
  }
  if (record.tags && record.tags.length > 0) {
    const cleanTags = record.tags
      .filter((t) => !/^(session|run)[-_]/i.test(t))
      .slice(0, 4);
    if (cleanTags.length > 0) {
      return cleanTags.join(" · ");
    }
  }
  const kindLabel = MEMORY_KIND_META[record.kind]?.label ?? "记忆";
  return `点击查看或编辑这条${kindLabel}的完整内容`;
}

interface MemoryListViewProps {
  memories: Array<
    SharedMemoryRecord & { description?: string | null; summary?: string | null }
  >;
  compact?: boolean;
  emptyText?: string;
  onSelect: (record: SharedMemoryRecord) => void;
  onDelete?: (slug: string) => Promise<void> | void;
}

export const MemoryListView: React.FC<MemoryListViewProps> = ({
  memories,
  compact = false,
  emptyText = "当前项目尚无记忆条目，点击右上角「新建记忆」添加。",
  onSelect,
  onDelete,
}) => {
  if (memories.length === 0) {
    return (
      <div className="py-10 text-center text-xs text-[var(--text-muted)]">
        {emptyText}
      </div>
    );
  }

  return (
    <div className={compact ? "space-y-1.5" : "space-y-2"}>
      {memories.map((m) => {
        const kindMeta = MEMORY_KIND_META[m.kind] ?? {
          label: m.kind,
          iconKey: "file" as const,
        };
        const displayTitle = sanitizeMemoryTitle(m.title, m.kind);
        const description = extractMemoryDescription(m);
        const relTime = formatRelativeTimeZh(m.updated_at);

        return (
          <div
            key={m.slug}
            role="button"
            tabIndex={0}
            onClick={() => onSelect(m)}
            onKeyDown={(e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                onSelect(m);
              }
            }}
            className={`group w-full rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-card-hover)] flex items-center justify-between gap-3 transition-colors cursor-pointer ${
              compact ? "px-3 py-2.5" : "px-4 py-3"
            }`}
          >
            {/* Left: Semantic monochrome wireframe icon + Title + Type Pill + Single-line Fading Description */}
            <div className="flex items-start gap-3 min-w-0 flex-1">
              <div
                className={`rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-center text-[var(--text-secondary)] group-hover:text-[var(--text-primary)] shrink-0 transition-colors ${
                  compact ? "w-7 h-7 mt-0.5" : "w-8 h-8 mt-0.5"
                }`}
              >
                {renderMemoryKindIcon(m.kind, compact ? "w-3.5 h-3.5" : "w-4 h-4")}
              </div>

              <div className="min-w-0 flex-1 space-y-1">
                <div className="flex items-center gap-2 min-w-0">
                  <span
                    className={`font-medium text-[var(--text-primary)] truncate ${
                      compact ? "text-[12px]" : "text-[13px]"
                    }`}
                    title={displayTitle}
                  >
                    {displayTitle}
                  </span>
                  <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] text-[var(--text-secondary)] shrink-0">
                    {kindMeta.label}
                  </span>
                  {m.pinned && (
                    <span
                      className="inline-flex items-center text-[var(--text-muted)] shrink-0"
                      title="已置顶（免衰减）"
                    >
                      <Pin className="w-3 h-3 stroke-[1.8]" />
                    </span>
                  )}
                </div>

                <div
                  className={`text-[var(--text-muted)] fade-text-right pr-3 ${
                    compact ? "text-[11px]" : "text-[11.5px]"
                  }`}
                >
                  {description}
                </div>
              </div>
            </div>

            {/* Right: Relative Time + Trash Delete Icon */}
            <div className="flex items-center gap-2 shrink-0">
              <span className="text-[11px] text-[var(--text-muted)] whitespace-nowrap tabular-nums">
                {relTime}
              </span>
              {onDelete && (
                <button
                  type="button"
                  onClick={(e) => {
                    e.stopPropagation();
                    void onDelete(m.slug);
                  }}
                  className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-rose-400 hover:bg-rose-500/10 transition"
                  title="删除记忆"
                  aria-label="删除记忆"
                >
                  <Trash2 className="w-3.5 h-3.5 stroke-[1.75]" />
                </button>
              )}
            </div>
          </div>
        );
      })}
    </div>
  );
};
