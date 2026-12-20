import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { motion } from "motion/react";
import { EditorState, type Extension } from "@codemirror/state";
import {
  EditorView,
  drawSelection,
  highlightActiveLine,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { highlightSelectionMatches, openSearchPanel, searchKeymap } from "@codemirror/search";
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
import remarkMath from "remark-math";
import rehypeKatex from "rehype-katex";
import {
  Check,
  Code2,
  Copy,
  Download,
  Eye,
  FileArchive,
  FileCode2,
  FileImage,
  FileJson,
  FileText,
  Loader2,
  RotateCw,
  Save,
  Search,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import {
  readWorkspaceFile,
  readWorkspaceFileBinary,
  writeWorkspaceFile,
} from "../api/bridge";

interface WorkspaceFileEditorPaneProps {
  workspacePath: string;
  relPath: string;
  tabs?: string[];
  onSelectTab?: (relPath: string) => void;
  onCloseTab?: (relPath: string) => void;
  variant?: "pane" | "card";
  className?: string;
  onClose: () => void;
  onSaved?: () => void;
  onStatusToast: (msg: string) => void;
}

type FilePreviewKind = "markdown" | "image" | "pdf" | "docx" | "binary" | "text";

function classifyFileKind(path: string): FilePreviewKind {
  const low = path.toLowerCase();
  if (/\.(md|markdown|mdx)$/.test(low)) return "markdown";
  if (/\.(png|jpe?g|gif|webp|svg|bmp|ico|avif)$/.test(low)) return "image";
  if (/\.pdf$/.test(low)) return "pdf";
  if (/\.docx$/.test(low)) return "docx";
  if (
    /\.(exe|dll|so|dylib|elf|bin|o|obj|a|lib|class|pyc|wasm|zip|tar|gz|bz2|xz|7z|rar|apk|ipa|jar|db|sqlite|sqlite3|pcap|pcapng|mp4|mp3|wav|avi|mov|ttf|otf|woff|woff2|eot|doc|xls|xlsx|ppt|pptx)$/.test(
      low,
    )
  ) {
    return "binary";
  }
  return "text";
}

function languageExtensionForPath(path: string): Extension[] {
  const low = path.toLowerCase();
  if (low.endsWith(".ts") || low.endsWith(".tsx")) {
    return [javascript({ typescript: true, jsx: low.endsWith(".tsx") })];
  }
  if (low.endsWith(".js") || low.endsWith(".jsx") || low.endsWith(".mjs") || low.endsWith(".cjs")) {
    return [javascript({ jsx: low.endsWith(".jsx") })];
  }
  if (low.endsWith(".py")) return [python()];
  if (low.endsWith(".rs")) return [rust()];
  if (low.endsWith(".json")) return [json()];
  if (low.endsWith(".md") || low.endsWith(".markdown")) return [markdown()];
  if (low.endsWith(".html") || low.endsWith(".htm") || low.endsWith(".xml")) return [html()];
  if (low.endsWith(".css")) return [css()];
  if (low.endsWith(".sql")) return [sql()];
  return [];
}

function tabIconForFile(name: string): React.ReactNode {
  const kind = classifyFileKind(name);
  const low = name.toLowerCase();
  if (kind === "image") {
    return <FileImage className="w-3.5 h-3.5 text-emerald-400/80 shrink-0" />;
  }
  if (kind === "pdf") {
    return <FileText className="w-3.5 h-3.5 text-rose-400/85 shrink-0" />;
  }
  if (kind === "docx") {
    return <FileText className="w-3.5 h-3.5 text-[var(--text-secondary)] shrink-0" />;
  }
  if (kind === "markdown") {
    return <FileText className="w-3.5 h-3.5 text-violet-300/85 shrink-0" />;
  }
  if (kind === "binary") {
    return <FileArchive className="w-3.5 h-3.5 text-amber-400/80 shrink-0" />;
  }
  if (/\.(json|yaml|yml|toml)$/.test(low)) {
    return <FileJson className="w-3.5 h-3.5 text-amber-300/85 shrink-0" />;
  }
  if (/\.(txt|log|csv|tsv)$/.test(low)) {
    return <FileText className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />;
  }
  return <FileCode2 className="w-3.5 h-3.5 text-[var(--text-secondary)] shrink-0" />;
}

function base64ToUint8Array(b64: string): Uint8Array {
  const bin = atob(b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) {
    bytes[i] = bin.charCodeAt(i);
  }
  return bytes;
}

function formatByteSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function detectBinaryMagic(bytes: Uint8Array): string {
  if (bytes.length >= 4 && bytes[0] === 0x7f && bytes[1] === 0x45 && bytes[2] === 0x4c && bytes[3] === 0x46) {
    return bytes[4] === 2 ? "ELF 64-bit 可执行文件" : "ELF 32-bit 可执行文件";
  }
  if (bytes.length >= 2 && bytes[0] === 0x4d && bytes[1] === 0x5a) {
    return "PE / Windows 可执行文件 (MZ)";
  }
  if (bytes.length >= 4 && bytes[0] === 0x50 && bytes[1] === 0x4b && bytes[2] === 0x03 && bytes[3] === 0x04) {
    return "ZIP / OOXML 归档包";
  }
  if (bytes.length >= 4 && bytes[0] === 0x25 && bytes[1] === 0x50 && bytes[2] === 0x44 && bytes[3] === 0x46) {
    return "PDF 文档";
  }
  if (bytes.length >= 16) {
    const head = String.fromCharCode(...bytes.slice(0, 15));
    if (head === "SQLite format 3") return "SQLite 3 数据库";
  }
  return "二进制文件";
}

function buildHexRows(bytes: Uint8Array, limit = 1024): Array<{ offset: string; hex: string; ascii: string }> {
  const n = Math.min(bytes.length, limit);
  const rows: Array<{ offset: string; hex: string; ascii: string }> = [];
  for (let off = 0; off < n; off += 16) {
    const slice = bytes.slice(off, Math.min(off + 16, n));
    const hexParts: string[] = [];
    let ascii = "";
    for (let i = 0; i < 16; i += 1) {
      if (i < slice.length) {
        const b = slice[i];
        hexParts.push(b.toString(16).padStart(2, "0"));
        ascii += b >= 32 && b <= 126 ? String.fromCharCode(b) : ".";
      } else {
        hexParts.push("  ");
        ascii += " ";
      }
    }
    rows.push({
      offset: off.toString(16).padStart(8, "0"),
      hex: `${hexParts.slice(0, 8).join(" ")}  ${hexParts.slice(8).join(" ")}`,
      ascii,
    });
  }
  return rows;
}

function countVisibleChars(text: string): number {
  return text.replace(/\s+/g, "").length;
}

function sanitizeDocxHtml(rawHtml: string): string {
  // Strip any script/iframe/object/on* handlers defensively while keeping clean semantic document HTML
  return rawHtml
    .replace(/<script[\s\S]*?<\/script>/gi, "")
    .replace(/<(iframe|object|embed|form)[\s\S]*?<\/\1>/gi, "")
    .replace(/\son[a-z]+\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)/gi, "");
}

export const WorkspaceFileEditorPane: React.FC<WorkspaceFileEditorPaneProps> = React.memo(
  ({
    workspacePath,
    relPath,
    tabs,
    onSelectTab,
    onCloseTab,
    variant = "pane",
    className = "",
    onClose,
    onSaved,
    onStatusToast,
  }) => {
    const fileKind = useMemo(() => classifyFileKind(relPath), [relPath]);
    const fileName = useMemo(
      () => relPath.replace(/\\/g, "/").split("/").pop() || relPath,
      [relPath],
    );
    const effectiveTabs = useMemo(() => {
      const list = tabs && tabs.length > 0 ? tabs : [relPath];
      return list.includes(relPath) ? list : [...list, relPath];
    }, [tabs, relPath]);

    const [content, setContent] = useState("");
    const [savedContent, setSavedContent] = useState("");
    const [loading, setLoading] = useState(true);
    const [saving, setSaving] = useState(false);
    const [copied, setCopied] = useState(false);
    const [errorMsg, setErrorMsg] = useState<string | null>(null);

    // Markdown defaults to crisp Figure-1 rendered preview; user can toggle to CodeMirror 6 edit
    const [mdMode, setMdMode] = useState<"preview" | "edit">("preview");
    const [searchOpen, setSearchOpen] = useState(false);
    const [searchQuery, setSearchQuery] = useState("");

    // Binary / Media preview state
    const [binaryBytes, setBinaryBytes] = useState<Uint8Array | null>(null);
    const [binaryMime, setBinaryMime] = useState("application/octet-stream");
    const [binaryTotalBytes, setBinaryTotalBytes] = useState(0);
    const [binaryTruncated, setBinaryTruncated] = useState(false);
    const [imageDataUrl, setImageDataUrl] = useState<string | null>(null);
    const [imageMeta, setImageMeta] = useState<{ w: number; h: number } | null>(null);
    const [imageZoom, setImageZoom] = useState(1);
    const [imageRotation, setImageRotation] = useState(0);
    const [pdfBlobUrl, setPdfBlobUrl] = useState<string | null>(null);
    const [docxHtml, setDocxHtml] = useState<string>("");
    const [docxPlainText, setDocxPlainText] = useState<string>("");
    const [docxWarnings, setDocxWarnings] = useState<string[]>([]);

    const editorHostRef = useRef<HTMLDivElement>(null);
    const viewRef = useRef<EditorView | null>(null);
    const contentRef = useRef(content);
    contentRef.current = content;

    const isEditableText = fileKind === "text" || fileKind === "markdown";
    const dirty = isEditableText && content !== savedContent;

    // Reset mode & media transforms when switching file tab
    useEffect(() => {
      setMdMode("preview");
      setSearchOpen(false);
      setSearchQuery("");
      setImageZoom(1);
      setImageRotation(0);
      setImageMeta(null);
    }, [relPath]);

    // Load file contents (text vs binary/image/pdf/docx)
    useEffect(() => {
      let cancelled = false;
      let createdBlobUrl: string | null = null;
      setLoading(true);
      setErrorMsg(null);
      setBinaryBytes(null);
      setImageDataUrl(null);
      setPdfBlobUrl(null);
      setDocxHtml("");
      setDocxPlainText("");
      setDocxWarnings([]);

      const run = async () => {
        if (fileKind === "text" || fileKind === "markdown") {
          const dto = await readWorkspaceFile(workspacePath, relPath, 1024 * 1024);
          if (cancelled) return;
          const text = dto.exists ? dto.content : "";
          setContent(text);
          setSavedContent(text);
          setBinaryTotalBytes(dto.total_bytes || text.length);
          return;
        }

        const capBytes = fileKind === "binary" ? 8 * 1024 : 24 * 1024 * 1024;
        const binDto = await readWorkspaceFileBinary(workspacePath, relPath, capBytes);
        if (cancelled) return;
        if (!binDto.exists || !binDto.base64) {
          throw new Error("文件不存在或为空");
        }
        const bytes = base64ToUint8Array(binDto.base64);
        setBinaryBytes(bytes);
        setBinaryMime(binDto.mime_type || "application/octet-stream");
        setBinaryTotalBytes(binDto.total_bytes || bytes.length);
        setBinaryTruncated(Boolean(binDto.truncated));

        if (fileKind === "image") {
          setImageDataUrl(`data:${binDto.mime_type || "image/png"};base64,${binDto.base64}`);
        } else if (fileKind === "pdf") {
          const blob = new Blob([bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer], {
            type: "application/pdf",
          });
          createdBlobUrl = URL.createObjectURL(blob);
          setPdfBlobUrl(createdBlobUrl);
        } else if (fileKind === "docx") {
          const arrayBuffer = bytes.buffer.slice(
            bytes.byteOffset,
            bytes.byteOffset + bytes.byteLength,
          ) as ArrayBuffer;
          const mammothMod = await import("mammoth");
          const mammoth = (mammothMod as unknown as { default?: typeof mammothMod }).default ?? mammothMod;
          const [htmlRes, textRes] = await Promise.all([
            mammoth.convertToHtml({ arrayBuffer }),
            mammoth.extractRawText({ arrayBuffer }),
          ]);
          if (cancelled) return;
          setDocxHtml(sanitizeDocxHtml(htmlRes.value || ""));
          setDocxPlainText(textRes.value || "");
          setDocxWarnings(
            (htmlRes.messages || [])
              .filter((m) => m.type === "warning")
              .map((m) => m.message)
              .slice(0, 3),
          );
        }
      };

      void run()
        .catch((err) => {
          if (!cancelled) setErrorMsg(String(err));
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });

      return () => {
        cancelled = true;
        if (createdBlobUrl) {
          URL.revokeObjectURL(createdBlobUrl);
        }
      };
    }, [workspacePath, relPath, fileKind]);

    const handleSave = useCallback(async () => {
      if (!isEditableText || saving || !workspacePath || !relPath) return;
      setSaving(true);
      try {
        await writeWorkspaceFile(workspacePath, relPath, contentRef.current);
        setSavedContent(contentRef.current);
        onSaved?.();
        onStatusToast(`已保存 ${relPath}`);
      } catch (err) {
        onStatusToast(`保存文件失败: ${String(err)}`);
      } finally {
        setSaving(false);
      }
    }, [isEditableText, saving, workspacePath, relPath, onSaved, onStatusToast]);

    // Mount CodeMirror 6 when editing text/code or markdown source (ZERO blue focus outline!)
    const showCodeMirror =
      !loading &&
      !errorMsg &&
      (fileKind === "text" || (fileKind === "markdown" && mdMode === "edit"));

    useEffect(() => {
      if (!showCodeMirror) {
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

      const neutralTheme = EditorView.theme({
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
          lineHeight: "1.65",
        },
        ".cm-content": {
          paddingTop: "12px",
          paddingBottom: "48px",
          caretColor: "var(--text-primary)",
        },
        ".cm-gutters": {
          backgroundColor: "transparent",
          borderRight: "1px solid var(--border-subtle)",
          color: "var(--text-muted)",
        },
        ".cm-activeLine": {
          backgroundColor: "rgba(255, 255, 255, 0.03)",
        },
        ".cm-activeLineGutter": {
          backgroundColor: "transparent",
          color: "var(--text-secondary)",
        },
        ".cm-selectionBackground, ::selection": {
          backgroundColor: "rgba(255, 255, 255, 0.14) !important",
        },
        ".cm-panels": {
          backgroundColor: "var(--bg-card)",
          color: "var(--text-primary)",
          borderTop: "1px solid var(--border-subtle)",
          borderBottom: "1px solid var(--border-subtle)",
        },
        ".cm-search input, .cm-search button": {
          borderRadius: "8px",
          border: "1px solid var(--border-subtle)",
          backgroundColor: "var(--bg-canvas)",
          color: "var(--text-primary)",
          outline: "none",
        },
      });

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
        neutralTheme,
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
    }, [showCodeMirror, relPath, handleSave]);

    const handleCopy = async () => {
      try {
        const textToCopy =
          fileKind === "docx"
            ? docxPlainText
            : isEditableText
              ? content
              : relPath;
        await navigator.clipboard.writeText(textToCopy);
        setCopied(true);
        setTimeout(() => setCopied(false), 1400);
      } catch {
        // ignore clipboard failure
      }
    };

    const handleDownload = () => {
      let blob: Blob;
      if (binaryBytes && !isEditableText) {
        blob = new Blob(
          [binaryBytes.buffer.slice(binaryBytes.byteOffset, binaryBytes.byteOffset + binaryBytes.byteLength) as ArrayBuffer],
          { type: binaryMime },
        );
      } else {
        blob = new Blob([content], { type: "text/plain;charset=utf-8" });
      }
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = fileName;
      a.click();
      URL.revokeObjectURL(url);
    };

    const handleToggleSearch = () => {
      if (showCodeMirror && viewRef.current) {
        openSearchPanel(viewRef.current);
        return;
      }
      setSearchOpen((v) => !v);
    };

    const hexRows = useMemo(
      () => (fileKind === "binary" && binaryBytes ? buildHexRows(binaryBytes, 1024) : []),
      [fileKind, binaryBytes],
    );
    const binaryMagic = useMemo(
      () => (fileKind === "binary" && binaryBytes ? detectBinaryMagic(binaryBytes) : ""),
      [fileKind, binaryBytes],
    );

    const searchMatchCount = useMemo(() => {
      const q = searchQuery.trim().toLowerCase();
      if (!q) return 0;
      const hay = (fileKind === "docx" ? docxPlainText : content).toLowerCase();
      if (!hay) return 0;
      let count = 0;
      let idx = 0;
      while ((idx = hay.indexOf(q, idx)) !== -1) {
        count += 1;
        idx += q.length;
      }
      return count;
    }, [searchQuery, fileKind, docxPlainText, content]);

    const footerMetaText = useMemo(() => {
      if (fileKind === "markdown") return `${countVisibleChars(content)} 字`;
      if (fileKind === "text") {
        const lines = content ? content.split("\n").length : 0;
        return `${lines} 行 · ${countVisibleChars(content)} 字`;
      }
      if (fileKind === "image") {
        const dims = imageMeta ? `${imageMeta.w} × ${imageMeta.h} · ` : "";
        return `${dims}${formatByteSize(binaryTotalBytes)}`;
      }
      if (fileKind === "pdf") {
        return `PDF · ${formatByteSize(binaryTotalBytes)}`;
      }
      if (fileKind === "docx") {
        return `${countVisibleChars(docxPlainText)} 字 · DOCX`;
      }
      return `${binaryMagic} · ${formatByteSize(binaryTotalBytes)}`;
    }, [fileKind, content, imageMeta, binaryTotalBytes, docxPlainText, binaryMagic]);

    const isCard = variant === "card";

    return (
      <motion.section
        key="workspace-file-editor-pane"
        initial={
          isCard
            ? { opacity: 0, x: 14, scale: 0.99 }
            : { opacity: 0, x: 18, width: 0 }
        }
        animate={
          isCard
            ? { opacity: 1, x: 0, scale: 1 }
            : { opacity: 1, x: 0, width: "46%" }
        }
        exit={
          isCard
            ? { opacity: 0, x: 12, scale: 0.99 }
            : { opacity: 0, x: 18, width: 0 }
        }
        transition={
          isCard
            ? { duration: 0.16, ease: [0.22, 1, 0.36, 1] }
            : { type: "spring", stiffness: 360, damping: 28, mass: 0.88 }
        }
        className={`${
          isCard
            ? "h-full flex-[1.2] min-w-[320px] max-w-[640px] rounded-2xl border border-[var(--border-subtle)] bg-[var(--bg-card)] flex flex-col overflow-hidden relative shadow-xl"
            : "h-full min-w-[320px] max-w-[700px] shrink-0 border-l border-[var(--border-subtle)] bg-[var(--bg-card)] flex flex-col overflow-hidden relative"
        } ${className}`}
      >
        {/* Figure-1 ClawsGO Multi-Tab Header (Strictly neutral — ZERO blue lines) */}
        <div className="px-3 py-2 border-b border-[var(--border-subtle)] bg-[var(--bg-rail)]/45 flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-1 overflow-x-auto no-scrollbar min-w-0 flex-1">
            {effectiveTabs.map((tabPath) => {
              const tabName = tabPath.replace(/\\/g, "/").split("/").pop() || tabPath;
              const isActive = tabPath === relPath;
              return (
                <div
                  key={tabPath}
                  onClick={() => onSelectTab?.(tabPath)}
                  title={tabPath}
                  className={`group inline-flex items-center gap-1.5 pl-2.5 pr-2 py-1 rounded-lg text-[11.5px] font-mono cursor-pointer transition shrink-0 select-none ${
                    isActive
                      ? "bg-[var(--bg-canvas)] text-[var(--text-primary)] font-medium border border-[var(--border-subtle)]"
                      : "text-[var(--text-muted)] hover:text-[var(--text-secondary)] hover:bg-[var(--bg-canvas)]/50 border border-transparent"
                  }`}
                >
                  {tabIconForFile(tabName)}
                  <span className="max-w-[132px] truncate">{tabName}</span>
                  {isActive && dirty && (
                    <span
                      className="w-1.5 h-1.5 rounded-full bg-amber-400 shrink-0"
                      title="有未保存更改"
                    />
                  )}
                  {effectiveTabs.length > 1 && onCloseTab && (
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        onCloseTab(tabPath);
                      }}
                      className="p-0.5 rounded text-[var(--text-muted)] opacity-60 group-hover:opacity-100 hover:text-[var(--text-primary)] hover:bg-white/[0.06] transition focus:outline-none"
                      title="关闭标签"
                    >
                      <X className="w-3 h-3" />
                    </button>
                  )}
                </div>
              );
            })}
          </div>

          <div className="flex items-center gap-0.5 shrink-0 pl-2">
            <button
              type="button"
              onClick={() => void handleCopy()}
              className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-canvas)]/70 transition focus:outline-none"
              title="复制内容"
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
              className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-canvas)]/70 transition focus:outline-none"
              title="导出/下载文件"
            >
              <Download className="w-3.5 h-3.5" />
            </button>
            <button
              type="button"
              onClick={onClose}
              className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-canvas)]/70 transition focus:outline-none"
              title="关闭预览"
            >
              <X className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>

        {/* Sub-toolbar for document actions (Search / Markdown Preview↔Edit / Image Zoom) */}
        {!loading && !errorMsg && (fileKind === "markdown" || fileKind === "text" || fileKind === "docx" || fileKind === "image") && (
          <div className="px-3.5 py-1.5 flex items-center justify-between gap-2 bg-[var(--bg-card)] shrink-0">
            <div className="flex items-center gap-2 min-w-0 flex-1">
              {searchOpen && !showCodeMirror ? (
                <div className="flex items-center gap-1.5 px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] w-full max-w-[260px]">
                  <Search className="w-3 h-3 text-[var(--text-muted)] shrink-0" />
                  <input
                    type="text"
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    placeholder="在文档中查找..."
                    autoFocus
                    className="bg-transparent flex-1 min-w-0 text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
                  />
                  {searchQuery.trim() && (
                    <span className="text-[10px] font-mono text-[var(--text-muted)] shrink-0">
                      {searchMatchCount} 处
                    </span>
                  )}
                  <button
                    type="button"
                    onClick={() => {
                      setSearchOpen(false);
                      setSearchQuery("");
                    }}
                    className="text-[var(--text-muted)] hover:text-[var(--text-primary)] focus:outline-none"
                  >
                    <X className="w-3 h-3" />
                  </button>
                </div>
              ) : (
                <span className="text-[11px] font-mono text-[var(--text-muted)] truncate" title={relPath}>
                  {relPath}
                </span>
              )}
            </div>

            <div className="flex items-center gap-1 shrink-0">
              {fileKind === "image" ? (
                <>
                  <button
                    type="button"
                    onClick={() => setImageZoom((z) => Math.max(0.25, Number((z - 0.25).toFixed(2))))}
                    className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-canvas)]/70 transition focus:outline-none"
                    title="缩小"
                  >
                    <ZoomOut className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setImageZoom(1);
                      setImageRotation(0);
                    }}
                    className="px-2 py-0.5 rounded-md text-[11px] font-mono text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-canvas)]/70 transition focus:outline-none"
                    title="重置缩放"
                  >
                    {Math.round(imageZoom * 100)}%
                  </button>
                  <button
                    type="button"
                    onClick={() => setImageZoom((z) => Math.min(4, Number((z + 0.25).toFixed(2))))}
                    className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-canvas)]/70 transition focus:outline-none"
                    title="放大"
                  >
                    <ZoomIn className="w-3.5 h-3.5" />
                  </button>
                  <button
                    type="button"
                    onClick={() => setImageRotation((r) => (r + 90) % 360)}
                    className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-canvas)]/70 transition focus:outline-none"
                    title="旋转 90°"
                  >
                    <RotateCw className="w-3.5 h-3.5" />
                  </button>
                </>
              ) : (
                <>
                  <button
                    type="button"
                    onClick={handleToggleSearch}
                    className={`p-1.5 rounded-lg transition focus:outline-none ${
                      searchOpen
                        ? "bg-[var(--bg-canvas)] text-[var(--text-primary)]"
                        : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-canvas)]/70"
                    }`}
                    title="在文件中搜索 (Ctrl+F)"
                  >
                    <Search className="w-3.5 h-3.5" />
                  </button>
                  {fileKind === "markdown" && (
                    <button
                      type="button"
                      onClick={() => setMdMode((m) => (m === "preview" ? "edit" : "preview"))}
                      className="p-1.5 rounded-lg text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-canvas)]/70 transition focus:outline-none"
                      title={mdMode === "preview" ? "切换源码编辑" : "切换渲染预览"}
                    >
                      {mdMode === "preview" ? (
                        <Code2 className="w-3.5 h-3.5" />
                      ) : (
                        <Eye className="w-3.5 h-3.5" />
                      )}
                    </button>
                  )}
                </>
              )}
            </div>
          </div>
        )}

        {/* Main Preview / Editor Surface */}
        <div className="flex-1 min-h-0 flex flex-col overflow-hidden relative bg-[var(--bg-card)]">
          {loading ? (
            <div className="flex-1 flex items-center justify-center gap-2 text-xs text-[var(--text-muted)]">
              <Loader2 className="w-4 h-4 animate-spin" />
              <span>正在加载 {fileName}...</span>
            </div>
          ) : errorMsg ? (
            <div className="flex-1 p-6 text-xs text-rose-300 font-mono whitespace-pre-wrap overflow-auto">
              无法打开文件：{errorMsg}
            </div>
          ) : fileKind === "image" && imageDataUrl ? (
            <div className="flex-1 overflow-auto p-6 flex items-center justify-center bg-[radial-gradient(rgba(255,255,255,0.05)_1px,transparent_1px)] [background-size:16px_16px]">
              <img
                src={imageDataUrl}
                alt={fileName}
                onLoad={(e) => {
                  const img = e.currentTarget;
                  if (img.naturalWidth > 0) {
                    setImageMeta({ w: img.naturalWidth, h: img.naturalHeight });
                  }
                }}
                style={{
                  transform: `scale(${imageZoom}) rotate(${imageRotation}deg)`,
                  transformOrigin: "center center",
                }}
                className="max-w-full max-h-full object-contain rounded-lg shadow-lg transition-transform duration-150 select-none"
              />
            </div>
          ) : fileKind === "pdf" && pdfBlobUrl ? (
            <div className="flex-1 min-h-0 w-full bg-[#1a1a1d]">
              <iframe
                src={`${pdfBlobUrl}#toolbar=1&navpanes=0`}
                title={fileName}
                className="w-full h-full border-0 block"
              />
            </div>
          ) : fileKind === "docx" ? (
            <div className="flex-1 overflow-y-auto px-6 pt-3 pb-14">
              {docxWarnings.length > 0 && (
                <div className="mb-3 px-3 py-1.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)]">
                  DOCX 格式提示：{docxWarnings[0]}
                </div>
              )}
              <div
                className="docx-preview-body text-[13px] leading-relaxed text-[var(--text-primary)] space-y-3 [&_h1]:text-xl [&_h1]:font-bold [&_h1]:mb-3 [&_h2]:text-base [&_h2]:font-semibold [&_h2]:mt-5 [&_h2]:mb-2 [&_h3]:text-sm [&_h3]:font-semibold [&_h3]:mt-4 [&_p]:text-[var(--text-secondary)] [&_strong]:text-[var(--text-primary)] [&_ul]:list-disc [&_ul]:pl-5 [&_ol]:list-decimal [&_ol]:pl-5 [&_li]:my-1 [&_img]:max-w-full [&_img]:rounded-lg [&_img]:my-3 [&_table]:w-full [&_table]:border-collapse [&_table]:my-4 [&_table]:rounded-xl [&_table]:overflow-hidden [&_table]:border [&_table]:border-[var(--border-subtle)] [&_th]:text-left [&_th]:px-3 [&_th]:py-2.5 [&_th]:bg-[var(--bg-canvas)] [&_th]:text-[12px] [&_th]:font-semibold [&_th]:text-[var(--text-primary)] [&_th]:border-b [&_th]:border-[var(--border-subtle)] [&_td]:px-3 [&_td]:py-2.5 [&_td]:text-[12px] [&_td]:text-[var(--text-secondary)] [&_td]:border-b [&_td]:border-[var(--border-subtle)]/70 [&_tr:last-child_td]:border-b-0"
                dangerouslySetInnerHTML={{
                  __html: docxHtml || "<p>（空 DOCX 文档）</p>",
                }}
              />
            </div>
          ) : fileKind === "binary" ? (
            <div className="flex-1 overflow-auto px-5 pt-3 pb-14 space-y-3">
              <div className="p-3.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between gap-3 text-xs">
                <div className="space-y-0.5 min-w-0">
                  <div className="font-medium text-[var(--text-primary)] truncate">{binaryMagic}</div>
                  <div className="text-[11px] font-mono text-[var(--text-muted)]">
                    大小 {formatByteSize(binaryTotalBytes)}
                    {binaryTruncated ? " · 仅展示前 1024 字节十六进制头" : ""}
                  </div>
                </div>
                <button
                  type="button"
                  onClick={handleDownload}
                  className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-primary)] transition shrink-0 focus:outline-none"
                >
                  <Download className="w-3.5 h-3.5" />
                  <span>导出原文件</span>
                </button>
              </div>
              <div className="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)]/70 p-3 font-mono text-[11px] leading-[1.6] overflow-x-auto">
                {hexRows.map((r) => (
                  <div key={r.offset} className="flex gap-4 whitespace-pre">
                    <span className="text-[var(--text-muted)] select-none">{r.offset}</span>
                    <span className="text-[var(--text-secondary)]">{r.hex}</span>
                    <span className="text-[var(--text-muted)]">{r.ascii}</span>
                  </div>
                ))}
              </div>
            </div>
          ) : fileKind === "markdown" && mdMode === "preview" ? (
            <div className="flex-1 overflow-y-auto px-6 pt-2 pb-14">
              <article className="text-[13px] leading-relaxed text-[var(--text-primary)] space-y-3.5">
                <ReactMarkdown
                  remarkPlugins={[remarkGfm, remarkMath]}
                  rehypePlugins={[rehypeKatex]}
                  components={{
                    h1: ({ children }) => (
                      <h1 className="text-[20px] font-bold tracking-tight text-[var(--text-primary)] pt-1 pb-2">
                        {children}
                      </h1>
                    ),
                    h2: ({ children }) => (
                      <h2 className="text-[16px] font-semibold tracking-tight text-[var(--text-primary)] pt-3 pb-1 border-b border-[var(--border-subtle)]/70">
                        {children}
                      </h2>
                    ),
                    h3: ({ children }) => (
                      <h3 className="text-[14px] font-semibold text-[var(--text-primary)] pt-2">
                        {children}
                      </h3>
                    ),
                    p: ({ children }) => (
                      <p className="text-[13px] leading-[1.7] text-[var(--text-secondary)]">
                        {children}
                      </p>
                    ),
                    ul: ({ children }) => (
                      <ul className="list-disc pl-5 space-y-1 text-[var(--text-secondary)]">
                        {children}
                      </ul>
                    ),
                    ol: ({ children }) => (
                      <ol className="list-decimal pl-5 space-y-1 text-[var(--text-secondary)]">
                        {children}
                      </ol>
                    ),
                    blockquote: ({ children }) => (
                      <blockquote className="pl-3.5 border-l-2 border-[var(--border-strong)] text-[var(--text-muted)] italic">
                        {children}
                      </blockquote>
                    ),
                    table: ({ children }) => (
                      <div className="my-3 rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-canvas)]/55 overflow-x-auto">
                        <table className="w-full border-collapse text-left text-[12px]">
                          {children}
                        </table>
                      </div>
                    ),
                    thead: ({ children }) => (
                      <thead className="bg-[var(--bg-canvas)]/90 border-b border-[var(--border-subtle)]">
                        {children}
                      </thead>
                    ),
                    th: ({ children }) => (
                      <th className="px-3.5 py-2.5 font-semibold text-[var(--text-primary)] align-top">
                        {children}
                      </th>
                    ),
                    td: ({ children }) => (
                      <td className="px-3.5 py-3 text-[var(--text-secondary)] border-t border-[var(--border-subtle)]/65 align-top leading-relaxed">
                        {children}
                      </td>
                    ),
                    pre: ({ children }) => (
                      <pre className="p-3.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] overflow-x-auto text-[12px] font-mono text-[var(--text-primary)]">
                        {children}
                      </pre>
                    ),
                    code: ({ className: codeCls, children }) =>
                      codeCls ? (
                        <code className={codeCls}>{children}</code>
                      ) : (
                        <code className="px-1.5 py-0.5 rounded bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11.5px] text-[var(--text-primary)]">
                          {children}
                        </code>
                      ),
                  }}
                >
                  {content || "_（空文档）_"}
                </ReactMarkdown>
              </article>
            </div>
          ) : (
            <div ref={editorHostRef} className="flex-1 min-h-0 w-full overflow-hidden" />
          )}

          {/* Bottom-Left Subtle Metadata / Word Count Pill (matching Figure 1 `483 字`) */}
          {!loading && !errorMsg && (
            <div className="pointer-events-none absolute bottom-3 left-3.5 z-10">
              <span className="inline-flex items-center px-2.5 py-1 rounded-full bg-[var(--bg-canvas)]/90 border border-[var(--border-subtle)] text-[10.5px] font-mono text-[var(--text-muted)] shadow-sm">
                {footerMetaText}
              </span>
            </div>
          )}

          {/* Bottom-Right Floating Save Pill (only when editing text/markdown) */}
          {!loading && !errorMsg && isEditableText && (fileKind === "text" || mdMode === "edit") && (
            <div className="absolute bottom-3 right-3.5 z-10">
              {dirty ? (
                <button
                  type="button"
                  disabled={saving}
                  onClick={() => void handleSave()}
                  className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[11px] font-medium shadow-lg hover:opacity-90 disabled:opacity-50 transition focus:outline-none"
                  title="Ctrl+S 原子保存"
                >
                  {saving ? (
                    <Loader2 className="w-3 h-3 animate-spin" />
                  ) : (
                    <Save className="w-3 h-3" />
                  )}
                  <span>{saving ? "保存中..." : "保存更改"}</span>
                </button>
              ) : (
                <span className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[var(--bg-canvas)]/90 border border-[var(--border-subtle)] text-[10.5px] text-[var(--text-muted)] shadow-sm">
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

WorkspaceFileEditorPane.displayName = "WorkspaceFileEditorPane";
