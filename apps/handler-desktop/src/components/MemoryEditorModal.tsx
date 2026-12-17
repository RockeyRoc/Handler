import React, { useEffect, useState } from "react";
import { Pin, Save, X } from "lucide-react";
import type { MemoryKind, MemoryScope } from "../types/handler";
import { CapsuleSelect } from "./CapsuleSelect";
import { MEMORY_KIND_OPTIONS } from "./MemoryListView";

export interface MemoryEditorDraft {
  slug?: string;
  scope: MemoryScope;
  title: string;
  kind: MemoryKind;
  description: string;
  content: string;
  pinned: boolean;
}

interface MemoryEditorModalProps {
  open: boolean;
  initialDraft: MemoryEditorDraft | null;
  saving?: boolean;
  onClose: () => void;
  onSave: (draft: MemoryEditorDraft) => Promise<void> | void;
}

export const MemoryEditorModal: React.FC<MemoryEditorModalProps> = ({
  open,
  initialDraft,
  saving = false,
  onClose,
  onSave,
}) => {
  const [title, setTitle] = useState("");
  const [kind, setKind] = useState<MemoryKind>("project");
  const [scope, setScope] = useState<MemoryScope>("project");
  const [description, setDescription] = useState("");
  const [content, setContent] = useState("");
  const [pinned, setPinned] = useState(false);
  const [slug, setSlug] = useState<string | undefined>(undefined);

  useEffect(() => {
    if (!open || !initialDraft) return;
    setSlug(initialDraft.slug);
    setScope(initialDraft.scope || "project");
    setTitle(initialDraft.title || "");
    setKind(initialDraft.kind || "project");
    setDescription(initialDraft.description || "");
    setContent(initialDraft.content || "");
    setPinned(Boolean(initialDraft.pinned));
  }, [open, initialDraft]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [open, onClose]);

  if (!open || !initialDraft) return null;

  const canSave = title.trim().length > 0 && !saving;

  const handleSubmit = async () => {
    if (!canSave) return;
    await onSave({
      slug,
      scope,
      title: title.trim(),
      kind,
      description: description.trim(),
      content,
      pinned,
    });
  };

  return (
    <div
      className="fixed inset-0 z-[70] bg-black/65 backdrop-blur-sm flex items-center justify-center p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={slug ? "编辑记忆" : "新建记忆"}
        className="w-full max-w-xl rounded-3xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden flex flex-col animate-modal-in"
      >
        {/* Modal Header: Title + Top-right Pin Switch + Close */}
        <div className="px-6 pt-5 pb-3 flex items-center justify-between gap-3">
          <h3 className="text-sm font-semibold text-[var(--text-primary)] tracking-tight">
            {slug ? "编辑记忆" : "新建记忆"}
          </h3>

          <div className="flex items-center gap-2.5">
            <button
              type="button"
              role="switch"
              aria-checked={pinned}
              onClick={() => setPinned((v) => !v)}
              className="inline-flex items-center gap-2 px-2.5 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
              title="置顶后该记忆不会因衰减策略被淡出"
            >
              <Pin className="w-3 h-3 stroke-[1.8]" />
              <span>置顶</span>
              <span
                className={`w-7 h-4 rounded-full p-0.5 flex items-center transition-colors ${
                  pinned
                    ? "bg-[var(--accent-primary)] justify-end"
                    : "bg-[var(--bg-canvas)] border border-[var(--border-strong)] justify-start"
                }`}
              >
                <span
                  className={`w-3 h-3 rounded-full transition-colors ${
                    pinned ? "bg-[var(--accent-fg)]" : "bg-[var(--text-muted)]"
                  }`}
                />
              </span>
            </button>

            <button
              type="button"
              onClick={onClose}
              className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
              aria-label="关闭"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Top Hint Banner */}
        <div className="px-6 pb-3">
          <div className="px-3.5 py-2 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11.5px] text-[var(--text-secondary)]">
            记忆会带进这个项目后续的每次任务，改动自下个任务起生效
          </div>
        </div>

        {/* 4 Structured Fields: 标题, 类型, 描述, 内容 */}
        <div className="px-6 pb-5 space-y-3.5 text-xs overflow-y-auto max-h-[68vh]">
          <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
            <div className="sm:col-span-2 space-y-1.5">
              <label className="block text-[11.5px] font-medium text-[var(--text-secondary)]">
                标题
              </label>
              <input
                autoFocus
                value={title}
                onChange={(e) => setTitle(e.target.value)}
                placeholder="如：B站SRC · 翻译站点接口越权排查"
                className="w-full px-3.5 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-xs text-[var(--text-primary)] outline-none"
              />
            </div>

            <div className="space-y-1.5">
              <label className="block text-[11.5px] font-medium text-[var(--text-secondary)]">
                类型
              </label>
              <CapsuleSelect
                value={kind}
                onChange={(v) => setKind(v as MemoryKind)}
                options={MEMORY_KIND_OPTIONS}
                className="w-full"
              />
            </div>
          </div>

          <div className="space-y-1.5">
            <div className="flex items-center justify-between">
              <label className="block text-[11.5px] font-medium text-[var(--text-secondary)]">
                描述
              </label>
              <span
                className={`text-[10px] font-mono ${
                  description.length > 40
                    ? "text-amber-400"
                    : "text-[var(--text-muted)]"
                }`}
              >
                {description.length}/40
              </span>
            </div>
            <input
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder="一句话概括这条记忆的核心要点（建议 40 字以内）"
              className="w-full px-3.5 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] text-xs text-[var(--text-primary)] outline-none"
            />
          </div>

          <div className="space-y-1.5">
            <label className="block text-[11.5px] font-medium text-[var(--text-secondary)]">
              内容
            </label>
            <textarea
              rows={8}
              value={content}
              onChange={(e) => setContent(e.target.value)}
              placeholder={
                "**核心结论:** ...\n\n**关键发现与证据:** ...\n\n**How to apply:** ..."
              }
              className="w-full p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-xs text-[var(--text-primary)] leading-relaxed outline-none resize-y min-h-[160px]"
            />
          </div>
        </div>

        {/* Bottom Capsule Buttons: 取消 / 保存 */}
        <div className="px-6 py-4 border-t border-[var(--border-subtle)] flex items-center justify-end gap-2.5 bg-[var(--bg-popover)]">
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-2 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
          >
            取消
          </button>
          <button
            type="button"
            disabled={!canSave}
            onClick={() => void handleSubmit()}
            className="inline-flex items-center gap-1.5 px-5 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-semibold hover:opacity-90 disabled:opacity-45 transition"
          >
            <Save className="w-3.5 h-3.5" />
            <span>{saving ? "保存中..." : "保存"}</span>
          </button>
        </div>
      </div>
    </div>
  );
};
