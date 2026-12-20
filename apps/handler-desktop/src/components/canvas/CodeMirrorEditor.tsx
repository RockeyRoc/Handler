import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { EditorState, type Extension } from "@codemirror/state";
import {
  EditorView,
  highlightActiveLine,
  keymap,
  lineNumbers,
  drawSelection,
} from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { searchKeymap, highlightSelectionMatches } from "@codemirror/search";
import { defaultHighlightStyle, syntaxHighlighting } from "@codemirror/language";
import { oneDark } from "@codemirror/theme-one-dark";
import { javascript } from "@codemirror/lang-javascript";
import { python } from "@codemirror/lang-python";
import { rust } from "@codemirror/lang-rust";
import { json } from "@codemirror/lang-json";
import { markdown } from "@codemirror/lang-markdown";
import { html } from "@codemirror/lang-html";
import { css } from "@codemirror/lang-css";
import { sql } from "@codemirror/lang-sql";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import {
  Check,
  Columns,
  Copy,
  Download,
  Eye,
  FileCode2,
  GitCompare,
  Loader2,
  Save,
} from "lucide-react";
import { readWorkspaceFile, writeWorkspaceFile } from "../../api/bridge";

interface CodeMirrorEditorProps {
  workspacePath: string;
  relPath: string;
  diffOriginal?: string | null;
  readOnly?: boolean;
  onSaved?: () => void;
  onStatusToast: (msg: string) => void;
}

function languageExtensionForPath(path: string): Extension[] {
  const lower = path.toLowerCase();
  if (lower.endsWith(".ts") || lower.endsWith(".tsx")) {
    return [javascript({ typescript: true, jsx: lower.endsWith(".tsx") })];
  }
  if (lower.endsWith(".js") || lower.endsWith(".jsx") || lower.endsWith(".mjs")) {
    return [javascript({ jsx: lower.endsWith(".jsx") })];
  }
  if (lower.endsWith(".py")) return [python()];
  if (lower.endsWith(".rs")) return [rust()];
  if (lower.endsWith(".json")) return [json()];
  if (lower.endsWith(".md") || lower.endsWith(".markdown")) return [markdown()];
  if (lower.endsWith(".html") || lower.endsWith(".htm")) return [html()];
  if (lower.endsWith(".css")) return [css()];
  if (lower.endsWith(".sql")) return [sql()];
  return [];
}

function computeUnifiedDiffLines(original: string, modified: string): Array<{ kind: "ctx" | "add" | "del"; text: string }> {
  const a = original.split("\n");
  const b = modified.split("\n");
  const out: Array<{ kind: "ctx" | "add" | "del"; text: string }> = [];
  const maxLen = Math.max(a.length, b.length);
  for (let i = 0; i < maxLen; i++) {
    const la = a[i];
    const lb = b[i];
    if (la === lb) {
      if (la !== undefined) out.push({ kind: "ctx", text: la });
    } else {
      if (la !== undefined) out.push({ kind: "del", text: la });
      if (lb !== undefined) out.push({ kind: "add", text: lb });
    }
  }
  return out;
}

export const CodeMirrorEditor: React.FC<CodeMirrorEditorProps> = ({
  workspacePath,
  relPath,
  diffOriginal = null,
  readOnly = false,
  onSaved,
  onStatusToast,
}) => {
  const [content, setContent] = useState("");
  const [savedContent, setSavedContent] = useState("");
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [copied, setCopied] = useState(false);
  const [viewMode, setViewMode] = useState<"edit" | "preview" | "split" | "diff">(
    diffOriginal != null ? "diff" : "edit",
  );

  const editorHostRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const contentRef = useRef(content);
  contentRef.current = content;

  const lowerPath = relPath.toLowerCase();
  const isMarkdown = lowerPath.endsWith(".md") || lowerPath.endsWith(".markdown");
  const isImage = /\.(png|jpe?g|gif|webp|svg|bmp)$/i.test(lowerPath);
  const isPdf = lowerPath.endsWith(".pdf");
  const isHttpSnapshot = lowerPath.endsWith(".http") || lowerPath.includes("/traffic/");
  const isDirty = content !== savedContent;

  const handleSave = useCallback(async () => {
    if (readOnly || saving || isImage || isPdf) return;
    setSaving(true);
    try {
      await writeWorkspaceFile(workspacePath, relPath, contentRef.current);
      setSavedContent(contentRef.current);
      onSaved?.();
      onStatusToast(`已原子保存 ${relPath}`);
    } catch (err) {
      onStatusToast(`保存失败: ${String(err)}`);
    } finally {
      setSaving(false);
    }
  }, [workspacePath, relPath, readOnly, saving, isImage, isPdf, onSaved, onStatusToast]);

  // Load workspace file on mount or path change
  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    void readWorkspaceFile(workspacePath, relPath, 1024 * 1024)
      .then((res) => {
        if (cancelled) return;
        const txt = res.content ?? "";
        setContent(txt);
        setSavedContent(txt);
      })
      .catch((err) => {
        if (cancelled) return;
        onStatusToast(`读取文件失败: ${String(err)}`);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [workspacePath, relPath, onStatusToast]);

  // Mount / destroy CodeMirror 6 instance cleanly (zero memory leak on tab close)
  useEffect(() => {
    if (loading || isImage || isPdf || viewMode === "preview" || viewMode === "diff") {
      viewRef.current?.destroy();
      viewRef.current = null;
      return;
    }
    const host = editorHostRef.current;
    if (!host) return;

    const isDark =
      document.documentElement.classList.contains("dark") ||
      document.documentElement.getAttribute("data-theme") !== "light";

    const saveKeyBinding = keymap.of([
      {
        key: "Mod-s",
        run: () => {
          void handleSave();
          return true;
        },
      },
    ]);

    const extensions: Extension[] = [
      lineNumbers(),
      highlightActiveLine(),
      drawSelection(),
      history(),
      highlightSelectionMatches(),
      syntaxHighlighting(defaultHighlightStyle, { fallback: true }),
      ...languageExtensionForPath(relPath),
      keymap.of([...defaultKeymap, ...historyKeymap, ...searchKeymap, indentWithTab]),
      saveKeyBinding,
      EditorView.lineWrapping,
      EditorState.readOnly.of(readOnly),
      EditorView.theme({
        "&": {
          height: "100%",
          fontSize: "12.5px",
          fontFamily: "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace",
          backgroundColor: "transparent",
          outline: "none",
        },
        "&.cm-focused": {
          outline: "none !important",
        },
        ".cm-scroller": {
          overflow: "auto",
          lineHeight: "1.6",
        },
        ".cm-gutters": {
          backgroundColor: "transparent",
          borderRight: "1px solid var(--border-subtle)",
          color: "var(--text-muted)",
        },
      }),
      EditorView.updateListener.of((u) => {
        if (u.docChanged) {
          setContent(u.state.doc.toString());
        }
      }),
    ];
    if (isDark) extensions.push(oneDark);

    const state = EditorState.create({
      doc: contentRef.current,
      extensions,
    });
    const view = new EditorView({ state, parent: host });
    viewRef.current = view;

    return () => {
      view.destroy();
      viewRef.current = null;
    };
  }, [loading, relPath, readOnly, viewMode, isImage, isPdf, handleSave]);

  const diffLines = useMemo(
    () => (diffOriginal != null ? computeUnifiedDiffLines(diffOriginal, content) : []),
    [diffOriginal, content],
  );

  const lineCount = useMemo(() => (content ? content.split("\n").length : 0), [content]);

  const handleCopy = () => {
    void navigator.clipboard?.writeText(content).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1200);
    });
  };

  const handleDownload = () => {
    const blob = new Blob([content], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = relPath.split("/").pop() || "file.txt";
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <div className="flex flex-col h-full w-full bg-[var(--bg-canvas)]">
      {/* Compact Editor Toolbar */}
      <div className="px-3.5 py-2 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2 bg-[var(--bg-card)]/60">
        <div className="flex items-center gap-2 min-w-0">
          <FileCode2 className="w-3.5 h-3.5 text-[var(--text-secondary)] shrink-0" />
          <span className="text-xs font-mono font-medium text-[var(--text-primary)] truncate" title={relPath}>
            {relPath}
          </span>
          {isDirty && (
            <span className="w-2 h-2 rounded-full bg-amber-400 shrink-0" title="未保存更改" />
          )}
          <span className="text-[10.5px] font-mono text-[var(--text-muted)] shrink-0">
            {lineCount} 行 · CodeMirror 6
          </span>
        </div>

        <div className="flex items-center gap-1.5 shrink-0">
          {isMarkdown && (
            <div className="p-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center gap-0.5 text-[10.5px]">
              <button
                type="button"
                onClick={() => setViewMode("edit")}
                className={`px-2 py-0.5 rounded-full transition ${
                  viewMode === "edit"
                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium"
                    : "text-[var(--text-muted)]"
                }`}
              >
                源码
              </button>
              <button
                type="button"
                onClick={() => setViewMode("split")}
                className={`px-2 py-0.5 rounded-full inline-flex items-center gap-1 transition ${
                  viewMode === "split"
                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium"
                    : "text-[var(--text-muted)]"
                }`}
              >
                <Columns className="w-3 h-3" />
                <span>双栏</span>
              </button>
              <button
                type="button"
                onClick={() => setViewMode("preview")}
                className={`px-2 py-0.5 rounded-full inline-flex items-center gap-1 transition ${
                  viewMode === "preview"
                    ? "bg-[var(--bg-card)] text-[var(--text-primary)] font-medium"
                    : "text-[var(--text-muted)]"
                }`}
              >
                <Eye className="w-3 h-3" />
                <span>渲染</span>
              </button>
            </div>
          )}

          {diffOriginal != null && (
            <button
              type="button"
              onClick={() => setViewMode((m) => (m === "diff" ? "edit" : "diff"))}
              className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-full text-[11px] border transition ${
                viewMode === "diff"
                  ? "bg-amber-500/15 border-amber-500/40 text-amber-300"
                  : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-secondary)]"
              }`}
            >
              <GitCompare className="w-3 h-3" />
              <span>Diff</span>
            </button>
          )}

          <button
            type="button"
            onClick={handleCopy}
            className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
            title="复制全文"
          >
            {copied ? <Check className="w-3.5 h-3.5 text-emerald-400" /> : <Copy className="w-3.5 h-3.5" />}
          </button>
          <button
            type="button"
            onClick={handleDownload}
            className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
            title="下载文件"
          >
            <Download className="w-3.5 h-3.5" />
          </button>
          {!readOnly && !isImage && !isPdf && (
            <button
              type="button"
              disabled={!isDirty || saving}
              onClick={() => void handleSave()}
              className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[11px] font-medium hover:opacity-90 disabled:opacity-40 transition"
              title="保存 (Ctrl+S)"
            >
              {saving ? <Loader2 className="w-3 h-3 animate-spin" /> : <Save className="w-3 h-3" />}
              <span>保存</span>
            </button>
          )}
        </div>
      </div>

      {/* Body */}
      <div className="flex-1 min-h-0 overflow-hidden flex">
        {loading ? (
          <div className="flex-1 flex items-center justify-center gap-2 text-xs text-[var(--text-muted)]">
            <Loader2 className="w-4 h-4 animate-spin" />
            <span>正在加载文件...</span>
          </div>
        ) : isImage ? (
          <div className="flex-1 overflow-auto p-6 flex items-center justify-center">
            <div className="text-center space-y-2">
              <div className="text-xs text-[var(--text-muted)]">只读图片预览 · {relPath}</div>
              <div className="p-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-secondary)]">
                图片资产已安全锚定于工作区
              </div>
            </div>
          </div>
        ) : isPdf ? (
          <div className="flex-1 overflow-auto p-6 flex items-center justify-center text-xs text-[var(--text-muted)]">
            PDF 只读预览模式 · {relPath}
          </div>
        ) : viewMode === "diff" && diffOriginal != null ? (
          <div className="flex-1 overflow-auto p-3 font-mono text-xs space-y-0.5">
            {diffLines.map((ln, idx) => (
              <div
                key={idx}
                className={`px-2 py-0.5 rounded whitespace-pre-wrap ${
                  ln.kind === "add"
                    ? "bg-emerald-500/15 text-emerald-300"
                    : ln.kind === "del"
                      ? "bg-rose-500/15 text-rose-300"
                      : "text-[var(--text-secondary)]"
                }`}
              >
                <span className="inline-block w-4 select-none opacity-70">
                  {ln.kind === "add" ? "+" : ln.kind === "del" ? "-" : " "}
                </span>
                {ln.text}
              </div>
            ))}
          </div>
        ) : viewMode === "preview" && isMarkdown ? (
          <div className="flex-1 overflow-y-auto p-6 prose prose-sm dark:prose-invert max-w-none">
            <ReactMarkdown remarkPlugins={[remarkGfm]}>{content}</ReactMarkdown>
          </div>
        ) : isHttpSnapshot && readOnly ? (
          <pre className="flex-1 overflow-auto p-4 text-xs font-mono text-[var(--text-primary)] whitespace-pre-wrap">
            {content}
          </pre>
        ) : (
          <>
            <div ref={editorHostRef} className="flex-1 min-w-0 h-full overflow-hidden" />
            {viewMode === "split" && isMarkdown && (
              <div className="w-1/2 border-l border-[var(--border-subtle)] overflow-y-auto p-5 prose prose-sm dark:prose-invert max-w-none">
                <ReactMarkdown remarkPlugins={[remarkGfm]}>{content}</ReactMarkdown>
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
};
