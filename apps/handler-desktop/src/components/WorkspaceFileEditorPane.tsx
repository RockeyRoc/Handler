import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { motion } from "motion/react";
import {
  Check,
  Copy,
  Download,
  FileCode2,
  FileJson,
  FileText,
  Loader2,
  Save,
  X,
} from "lucide-react";
import { readWorkspaceFile, writeWorkspaceFile } from "../api/bridge";

interface WorkspaceFileEditorPaneProps {
  workspacePath: string;
  relPath: string;
  variant?: "pane" | "card";
  className?: string;
  onClose: () => void;
  onSaved?: () => void;
  onStatusToast: (msg: string) => void;
}

function editorIconForFile(name: string): React.ReactNode {
  const low = name.toLowerCase();
  if (low.endsWith(".json") || low.endsWith(".yaml") || low.endsWith(".yml") || low.endsWith(".toml")) {
    return <FileJson className="w-3.5 h-3.5 text-amber-300 shrink-0" />;
  }
  if (low.endsWith(".md") || low.endsWith(".txt") || low.endsWith(".log")) {
    return <FileText className="w-3.5 h-3.5 text-sky-300 shrink-0" />;
  }
  return <FileCode2 className="w-3.5 h-3.5 text-indigo-300 shrink-0" />;
}

export const WorkspaceFileEditorPane: React.FC<WorkspaceFileEditorPaneProps> = React.memo(
  ({ workspacePath, relPath, variant = "pane", className = "", onClose, onSaved, onStatusToast }) => {
    const [content, setContent] = useState("");
    const [savedContent, setSavedContent] = useState("");
    const [loading, setLoading] = useState(true);
    const [saving, setSaving] = useState(false);
    const [copied, setCopied] = useState(false);
    const [errorMsg, setErrorMsg] = useState<string | null>(null);
    const textareaRef = useRef<HTMLTextAreaElement>(null);
    const gutterRef = useRef<HTMLDivElement>(null);

    const fileName = useMemo(
      () => relPath.replace(/\\/g, "/").split("/").pop() || relPath,
      [relPath],
    );
    const dirty = content !== savedContent;
    const lineCount = useMemo(
      () => Math.max(1, content.split("\n").length),
      [content],
    );
    const lineNumbersText = useMemo(() => {
      const capped = Math.min(lineCount, 10000);
      const out = new Array<string>(capped);
      for (let i = 0; i < capped; i += 1) {
        out[i] = String(i + 1);
      }
      return out.join("\n");
    }, [lineCount]);

    useEffect(() => {
      let cancelled = false;
      setLoading(true);
      setErrorMsg(null);
      void readWorkspaceFile(workspacePath, relPath, 512 * 1024)
        .then((dto) => {
          if (cancelled) return;
          const text = dto.exists ? dto.content : "";
          setContent(text);
          setSavedContent(text);
        })
        .catch((err) => {
          if (!cancelled) {
            setErrorMsg(String(err));
          }
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
      return () => {
        cancelled = true;
      };
    }, [workspacePath, relPath]);

    const handleSave = useCallback(async () => {
      if (saving || !workspacePath || !relPath) return;
      setSaving(true);
      try {
        await writeWorkspaceFile(workspacePath, relPath, content);
        setSavedContent(content);
        onSaved?.();
        onStatusToast(`已保存 ${relPath}`);
      } catch (err) {
        onStatusToast(`保存文件失败: ${String(err)}`);
      } finally {
        setSaving(false);
      }
    }, [saving, workspacePath, relPath, content, onSaved, onStatusToast]);

    const handleCopy = async () => {
      try {
        await navigator.clipboard.writeText(content);
        setCopied(true);
        setTimeout(() => setCopied(false), 1400);
      } catch {
        // ignore clipboard failure
      }
    };

    const handleDownload = () => {
      const blob = new Blob([content], { type: "text/plain;charset=utf-8" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = fileName;
      a.click();
      URL.revokeObjectURL(url);
    };

    const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        void handleSave();
        return;
      }
      if (e.key === "Tab") {
        e.preventDefault();
        const el = e.currentTarget;
        const start = el.selectionStart;
        const end = el.selectionEnd;
        const next = `${content.slice(0, start)}  ${content.slice(end)}`;
        setContent(next);
        requestAnimationFrame(() => {
          el.selectionStart = start + 2;
          el.selectionEnd = start + 2;
        });
      }
    };

    const syncScroll = () => {
      if (textareaRef.current && gutterRef.current) {
        gutterRef.current.scrollTop = textareaRef.current.scrollTop;
      }
    };

    const isCard = variant === "card";

    return (
      <motion.section
        key="workspace-file-editor-pane"
        initial={
          isCard
            ? { opacity: 0, x: 16, scale: 0.985 }
            : { opacity: 0, x: 20, width: 0 }
        }
        animate={
          isCard
            ? { opacity: 1, x: 0, scale: 1 }
            : { opacity: 1, x: 0, width: "44%" }
        }
        exit={
          isCard
            ? { opacity: 0, x: 14, scale: 0.985 }
            : { opacity: 0, x: 20, width: 0 }
        }
        transition={
          isCard
            ? { duration: 0.16, ease: [0.22, 1, 0.36, 1] }
            : {
                delay: 0.02,
                type: "spring",
                stiffness: 360,
                damping: 26,
                mass: 0.88,
              }
        }
        className={`${
          isCard
            ? "h-full flex-[1.15] min-w-[300px] max-w-[580px] rounded-2xl border border-[var(--border-subtle)] bg-[#141416] flex flex-col overflow-hidden relative shadow-xl"
            : "h-full min-w-[300px] max-w-[680px] shrink-0 border-l border-[var(--border-subtle)] bg-[#141416] flex flex-col overflow-hidden relative"
        } ${className}`}
      >
        {/* ClawsGO-style Editor Top Header */}
        <div className="px-3.5 py-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-rail-deep)]/50 flex items-center justify-between gap-2 shrink-0">
          <div
            className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-primary)] min-w-0 max-w-[68%]"
            title={relPath}
          >
            {editorIconForFile(fileName)}
            <span className="truncate">{fileName}</span>
            {dirty && (
              <span
                className="w-1.5 h-1.5 rounded-full bg-amber-400 shrink-0"
                title="有未保存更改"
              />
            )}
          </div>

          <div className="flex items-center gap-1 shrink-0 pl-2 border-l border-[var(--border-subtle)]/80">
            <button
              type="button"
              onClick={() => void handleCopy()}
              className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
              title="复制全部内容"
            >
              {copied ? (
                <Check className="w-3.5 h-3.5 text-emerald-400" />
              ) : (
                <Copy className="w-3.5 h-3.5" />
              )}
            </button>
            <button
              type="button"
              onClick={handleDownload}
              className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
              title="导出/下载文件"
            >
              <Download className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={onClose}
              className="p-1.5 rounded-full text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
              title="关闭编辑器"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {/* Synchronized Line-Numbered Lightweight Editor */}
        <div className="flex-1 min-h-0 flex overflow-hidden relative">
          {loading ? (
            <div className="flex-1 flex items-center justify-center gap-2 text-xs text-[var(--text-muted)]">
              <Loader2 className="w-4 h-4 animate-spin" />
              <span>正在读取 {fileName}...</span>
            </div>
          ) : errorMsg ? (
            <div className="flex-1 p-5 text-xs text-rose-300 font-mono whitespace-pre-wrap">
              无法读取文件：{errorMsg}
            </div>
          ) : (
            <>
              <pre
                ref={gutterRef as unknown as React.RefObject<HTMLPreElement>}
                aria-hidden="true"
                className="w-11 shrink-0 py-3.5 pr-2.5 m-0 text-right select-none overflow-hidden font-mono text-[11px] leading-[21px] text-zinc-600 bg-[#111113] border-r border-white/[0.05]"
              >
                {lineNumbersText}
              </pre>
              <textarea
                ref={textareaRef}
                value={content}
                onChange={(e) => setContent(e.target.value)}
                onKeyDown={handleKeyDown}
                onScroll={syncScroll}
                spellCheck={false}
                className="flex-1 w-full h-full p-3.5 bg-transparent font-mono text-[12px] leading-[21px] text-zinc-200 outline-none resize-none whitespace-pre overflow-auto"
              />
            </>
          )}

          {/* ClawsGO-style Bottom-Right Floating Save Status Pill */}
          {!loading && !errorMsg && (
            <div className="absolute bottom-3.5 right-4 z-10">
              {dirty ? (
                <button
                  type="button"
                  disabled={saving}
                  onClick={() => void handleSave()}
                  className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[11px] font-medium shadow-lg hover:opacity-90 disabled:opacity-50 transition"
                  title="Ctrl+S 原子保存"
                >
                  {saving ? (
                    <Loader2 className="w-3 h-3 animate-spin" />
                  ) : (
                    <Save className="w-3 h-3" />
                  )}
                  <span>{saving ? "保存中..." : "保存更改 (Ctrl+S)"}</span>
                </button>
              ) : (
                <span className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[var(--bg-card)]/90 border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] shadow-md">
                  <Check className="w-3 h-3 text-emerald-400" />
                  <span>已保存</span>
                </span>
              )}
            </div>
          )}
        </div>
      </motion.section>
    );
  },
);
