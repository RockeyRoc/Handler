import React, { useEffect, useState } from "react";
import { Save, Sparkles, X } from "lucide-react";
import {
  getPromptProfileOverlay,
  savePromptProfileOverlay,
  setPromptProfile,
} from "../api/bridge";
import type { PromptProfile } from "../types/handler";

interface PromptProfileModalProps {
  open: boolean;
  workspacePath: string;
  activeProfile: PromptProfile;
  runId?: string | null;
  onClose: () => void;
  onProfileChanged?: (profile: PromptProfile) => void;
  onStatusToast?: (msg: string) => void;
}

/**
 * Editable Prompt Profile Overlay Modal (v0.7.1).
 * Edits `~/.handler/prompts/profiles/{minimal,guided}.md`, which is orthogonally
 * appended to the active mode prompt (`Fast | Solo | MasterWorker | Swarm`)
 * without altering any mode scheduling logic.
 */
export const PromptProfileModal: React.FC<PromptProfileModalProps> = ({
  open,
  workspacePath,
  activeProfile,
  runId,
  onClose,
  onProfileChanged,
  onStatusToast,
}) => {
  const [selected, setSelected] = useState<PromptProfile>(activeProfile);
  const [content, setContent] = useState("");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!open) return;
    setSelected(activeProfile);
  }, [open, activeProfile]);

  useEffect(() => {
    if (!open) return;
    let alive = true;
    void getPromptProfileOverlay(selected).then((text) => {
      if (alive) setContent(text);
    });
    return () => {
      alive = false;
    };
  }, [open, selected]);

  if (!open) return null;

  const handleSave = async (activate: boolean) => {
    setSaving(true);
    try {
      const savedPath = await savePromptProfileOverlay(selected, content);
      if (activate && workspacePath) {
        const applied = await setPromptProfile(workspacePath, selected, runId);
        onProfileChanged?.(applied);
      }
      onStatusToast?.(
        activate
          ? `已保存并切换至「${selected === "minimal" ? "精简利刃" : "强工具引导"}」档位`
          : `已保存提示词档位: ${savedPath}`,
      );
      if (activate) onClose();
    } catch (err) {
      onStatusToast?.(`保存失败: ${String(err)}`);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 backdrop-blur-sm p-4">
      <div className="w-full max-w-2xl rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] shadow-2xl overflow-hidden">
        <div className="flex items-center justify-between px-5 py-3.5 border-b border-[var(--border-subtle)]">
          <div className="flex items-center gap-2">
            <Sparkles className="w-4 h-4 text-emerald-400" />
            <span className="text-sm font-semibold text-[var(--text-primary)]">
              可编辑提示词档位（4 模式正交拼接）
            </span>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded-lg hover:bg-[var(--bg-canvas)] text-[var(--text-muted)]"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="p-5 space-y-4">
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => setSelected("minimal")}
              className={`px-3 py-1.5 rounded-full text-xs font-medium border transition ${
                selected === "minimal"
                  ? "bg-emerald-500/20 border-emerald-500/45 text-emerald-300"
                  : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)]"
              }`}
            >
              精简利刃 (Minimal)
            </button>
            <button
              type="button"
              onClick={() => setSelected("guided")}
              className={`px-3 py-1.5 rounded-full text-xs font-medium border transition ${
                selected === "guided"
                  ? "bg-sky-500/20 border-sky-500/45 text-sky-300"
                  : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)]"
              }`}
            >
              强工具引导 (Guided)
            </button>
            <span className="ml-auto text-[11px] font-mono text-[var(--text-muted)]">
              ~/.handler/prompts/profiles/{selected}.md
            </span>
          </div>

          <textarea
            value={content}
            onChange={(e) => setContent(e.target.value)}
            rows={14}
            spellCheck={false}
            className="w-full rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] p-3 text-xs font-mono text-[var(--text-primary)] leading-relaxed focus:outline-none focus:border-emerald-500/50"
          />

          <p className="text-[11px] text-[var(--text-muted)]">
            公式：<span className="font-mono">FinalSystemPrompt = ModePrompt(Fast | Solo | MasterWorker | Swarm) ⊕ ProfileOverlay({selected})</span>。
            保存后下一轮对话即时生效，不影响原有 4 种执行模式的调度逻辑。
          </p>
        </div>

        <div className="flex items-center justify-end gap-2 px-5 py-3 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/50">
          <button
            type="button"
            onClick={onClose}
            className="px-3 py-1.5 rounded-lg text-xs text-[var(--text-secondary)] hover:bg-[var(--bg-card)]"
          >
            取消
          </button>
          <button
            type="button"
            disabled={saving}
            onClick={() => void handleSave(false)}
            className="px-3 py-1.5 rounded-lg text-xs border border-[var(--border-subtle)] bg-[var(--bg-card)] hover:border-[var(--border-strong)] inline-flex items-center gap-1.5"
          >
            <Save className="w-3.5 h-3.5" />
            仅保存
          </button>
          <button
            type="button"
            disabled={saving}
            onClick={() => void handleSave(true)}
            className="px-3.5 py-1.5 rounded-lg text-xs font-medium bg-emerald-500/20 border border-emerald-500/45 text-emerald-300 hover:bg-emerald-500/30 inline-flex items-center gap-1.5"
          >
            <Sparkles className="w-3.5 h-3.5" />
            保存并热切换
          </button>
        </div>
      </div>
    </div>
  );
};
