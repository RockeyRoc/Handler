import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import "katex/dist/katex.min.css";
import { AnimatePresence, motion } from "motion/react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import rehypeKatex from "rehype-katex";
import {
  BookOpen,
  Check,
  ChevronDown,
  ChevronRight,
  Columns2,
  Copy,
  Edit3,
  Eye,
  FileCode2,
  FileImage,
  FileText,
  Folder,
  FolderInput,
  FolderOpen,
  Plus,
  RefreshCw,
  RotateCcw,
  Search,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Trash2,
  X,
  ZoomIn,
} from "lucide-react";
import {
  kbCreate,
  kbDelete,
  kbEvolutionApprove,
  kbEvolutionListProposals,
  kbEvolutionReject,
  kbEvolutionRollback,
  kbGetState,
  kbGetTree,
  kbPasteImage,
  kbRead,
  kbRebuildIndex,
  kbSearch,
  kbSetRoot,
  kbUpdate,
  openLocalPath,
  pickLocalDirectory,
} from "../api/bridge";
import type {
  KbEvolutionProposalRecord,
  KbReadResult,
  KbRebuildReport,
  KbSearchHit,
  KbStateDto,
  KbTreeNode,
} from "../types/handler";

interface KnowledgeBaseViewProps {
  gatewayListen?: string;
  onStatusToast: (msg: string) => void;
}

type LeftMode = "tree" | "search" | "evolution";
type EditorViewMode = "read" | "split" | "source";

function buildAssetUrl(
  gatewayListen: string,
  docPath: string,
  rawSrc: string,
): string {
  const clean = rawSrc.trim();
  if (
    clean.startsWith("http://") ||
    clean.startsWith("https://") ||
    clean.startsWith("data:")
  ) {
    return clean;
  }
  const base = gatewayListen.startsWith("http")
    ? gatewayListen.replace(/\/+$/, "")
    : `http://${gatewayListen}`;
  return `${base}/api/kb/asset?doc=${encodeURIComponent(docPath)}&src=${encodeURIComponent(clean)}`;
}

/**
 * Rewrites Obsidian `![[image.png|width]]` embeds into standard Markdown images so
 * react-markdown renders both Markdown and Obsidian local images via `/api/kb/asset`.
 */
function preprocessObsidianMarkdown(raw: string): string {
  return raw.replace(
    /!\[\[([^\]|]+)(?:\|([^\]]*))?\]\]/g,
    (_m, target: string, alt?: string) => {
      const cleanTarget = target.trim();
      const label = (alt && alt.trim()) || cleanTarget;
      return `![${label}](${encodeURI(cleanTarget)})`;
    },
  );
}

export const KnowledgeBaseView: React.FC<KnowledgeBaseViewProps> = ({
  gatewayListen = "127.0.0.1:6520",
  onStatusToast,
}) => {
  const [kbState, setKbState] = useState<KbStateDto | null>(null);
  const [leftMode, setLeftMode] = useState<LeftMode>("tree");
  const [treeNodes, setTreeNodes] = useState<KbTreeNode[]>([]);
  const [expandedDirs, setExpandedDirs] = useState<Record<string, boolean>>({});
  const [loadingDirs, setLoadingDirs] = useState<Record<string, boolean>>({});
  const [loadedDirs, setLoadedDirs] = useState<Record<string, boolean>>({});
  const [loadingTree, setLoadingTree] = useState(false);

  // Search mode state
  const [searchQuery, setSearchQuery] = useState("");
  const [collectionFilter, setCollectionFilter] = useState<string>("");
  const [searchHits, setSearchHits] = useState<KbSearchHit[]>([]);
  const [searching, setSearching] = useState(false);

  // Right pane: 3-state editor
  const [activePath, setActivePath] = useState<string | null>(null);
  const [activeDoc, setActiveDoc] = useState<KbReadResult | null>(null);
  const [viewMode, setViewMode] = useState<EditorViewMode>("read");
  const [editContent, setEditContent] = useState("");
  const [editTagsInput, setEditTagsInput] = useState("");
  const [dirty, setDirty] = useState(false);
  const [savingDoc, setSavingDoc] = useState(false);
  const textareaRef = useRef<HTMLTextAreaElement>(null);

  // Lightbox image preview modal
  const [lightboxSrc, setLightboxSrc] = useState<string | null>(null);

  // Rebuild & Create modal
  const [rebuilding, setRebuilding] = useState(false);
  const [lastRebuild, setLastRebuild] = useState<KbRebuildReport | null>(null);
  const [showCreateModal, setShowCreateModal] = useState(false);
  const [createCategory, setCreateCategory] = useState("01-Web");
  const [createTitle, setCreateTitle] = useState("");
  const [createTags, setCreateTags] = useState("");
  const [createSubpath, setCreateSubpath] = useState("");
  const [createContent, setCreateContent] = useState(
    "# 知识点摘要\n\n- **观察信号**：\n- **适用条件**：\n- **方法要点**：\n",
  );
  const [copiedCodeKey, setCopiedCodeKey] = useState<string | null>(null);

  const spliceTreeChildren = useCallback(
    (nodes: KbTreeNode[], targetPath: string, children: KbTreeNode[]): KbTreeNode[] =>
      nodes.map((n) => {
        if (n.path === targetPath) {
          return {
            ...n,
            children,
            has_children: children.length > 0,
            doc_count: children.reduce(
              (acc, c) => acc + (c.is_dir ? c.doc_count : c.kind === "markdown" ? 1 : 0),
              0,
            ),
          };
        }
        if (n.children.length > 0) {
          return {
            ...n,
            children: spliceTreeChildren(n.children, targetPath, children),
          };
        }
        return n;
      }),
    [],
  );

  const [proposals, setProposals] = useState<KbEvolutionProposalRecord[]>([]);
  const [selectedProposalId, setSelectedProposalId] = useState<string | null>(null);
  const [proposalDraftContent, setProposalDraftContent] = useState("");
  const [proposalEditing, setProposalEditing] = useState(false);
  const [proposalRejectReason, setProposalRejectReason] = useState("");
  const [applyingProposal, setApplyingProposal] = useState(false);

  const loadProposals = useCallback(async () => {
    try {
      const list = await kbEvolutionListProposals(null, 80);
      setProposals(list);
    } catch {
      setProposals([]);
    }
  }, []);

  const loadStateAndTree = useCallback(async () => {
    setLoadingTree(true);
    try {
      const [st, tree] = await Promise.all([kbGetState(), kbGetTree(null, 2)]);
      setKbState(st);
      setTreeNodes(tree);
      setLoadedDirs({});
      // Auto-expand first collection if nothing expanded yet
      setExpandedDirs((prev) => {
        if (Object.keys(prev).length > 0) return prev;
        const firstDir = tree.find((n) => n.is_dir);
        return firstDir ? { [firstDir.path]: true } : {};
      });
    } catch (err) {
      onStatusToast(`加载知识库目录树失败: ${String(err)}`);
    } finally {
      setLoadingTree(false);
    }
  }, [onStatusToast]);

  useEffect(() => {
    void loadStateAndTree();
    void loadProposals();
  }, [loadStateAndTree, loadProposals]);

  const pendingProposalsCount = useMemo(
    () => proposals.filter((p) => p.status === "pending").length,
    [proposals],
  );

  const selectedProposal = useMemo(
    () => proposals.find((p) => p.id === selectedProposalId) ?? null,
    [proposals, selectedProposalId],
  );

  useEffect(() => {
    if (!selectedProposal) return;
    setProposalDraftContent(selectedProposal.proposed_content);
    setProposalEditing(false);
    setProposalRejectReason("");
  }, [selectedProposal]);

  const handleApproveProposal = async (useEdited: boolean) => {
    if (!selectedProposal) return;
    setApplyingProposal(true);
    try {
      const res = await kbEvolutionApprove(
        selectedProposal.id,
        useEdited ? proposalDraftContent : null,
      );
      await Promise.all([loadProposals(), loadStateAndTree()]);
      onStatusToast(`已采纳并写入知识库: ${res.written_rel_path}（FTS5 已增量重索引）`);
    } catch (e) {
      onStatusToast(`写入知识库失败: ${String(e)}`);
    } finally {
      setApplyingProposal(false);
    }
  };

  const handleRejectProposal = async () => {
    if (!selectedProposal) return;
    setApplyingProposal(true);
    try {
      await kbEvolutionReject(
        selectedProposal.id,
        proposalRejectReason.trim() || "人工驳回",
      );
      await loadProposals();
      onStatusToast("已驳回该知识库进化提案");
    } catch (e) {
      onStatusToast(`驳回失败: ${String(e)}`);
    } finally {
      setApplyingProposal(false);
    }
  };

  const handleRollbackProposal = async () => {
    if (!selectedProposal) return;
    setApplyingProposal(true);
    try {
      await kbEvolutionRollback(selectedProposal.id);
      await Promise.all([loadProposals(), loadStateAndTree()]);
      onStatusToast(`已从 .kb_history/ 一键回滚: ${selectedProposal.target_rel_path}`);
    } catch (e) {
      onStatusToast(`回滚失败: ${String(e)}`);
    } finally {
      setApplyingProposal(false);
    }
  };

  useEffect(() => {
    if (leftMode !== "search") return;
    if (!searchQuery.trim()) {
      setSearchHits([]);
      return;
    }
    let cancelled = false;
    const t = window.setTimeout(async () => {
      setSearching(true);
      try {
        const hits = await kbSearch(
          searchQuery.trim(),
          collectionFilter || null,
          null,
          40,
        );
        if (!cancelled) setSearchHits(hits);
      } catch (err) {
        if (!cancelled) onStatusToast(`检索失败: ${String(err)}`);
      } finally {
        if (!cancelled) setSearching(false);
      }
    }, 180);
    return () => {
      cancelled = true;
      window.clearTimeout(t);
    };
  }, [leftMode, searchQuery, collectionFilter, onStatusToast]);

  const topCollections = useMemo(
    () => treeNodes.filter((n) => n.is_dir).map((n) => n.name),
    [treeNodes],
  );

  const openDocument = async (path: string) => {
    setActivePath(path);
    setDirty(false);
    try {
      const doc = await kbRead(path, 0, 100_000);
      setActiveDoc(doc);
      setEditContent(doc.content);
      setEditTagsInput(doc.tags.join(", "));
    } catch (err) {
      onStatusToast(`读取文档失败: ${String(err)}`);
    }
  };

  const handleSaveDoc = useCallback(async () => {
    if (!activePath || savingDoc) return;
    setSavingDoc(true);
    try {
      const parsedTags = editTagsInput
        .split(",")
        .map((t) => t.trim())
        .filter(Boolean);
      await kbUpdate(activePath, editContent, parsedTags);
      const refreshed = await kbRead(activePath, 0, 100_000);
      setActiveDoc(refreshed);
      setDirty(false);
      onStatusToast("已原子保存并增量刷新 FTS5 索引");
    } catch (err) {
      onStatusToast(`保存失败: ${String(err)}`);
    } finally {
      setSavingDoc(false);
    }
  }, [activePath, editContent, editTagsInput, savingDoc, onStatusToast]);

  // Ctrl+S shortcut to save active document
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
        if (activePath && viewMode !== "read") {
          e.preventDefault();
          void handleSaveDoc();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [activePath, viewMode, handleSaveDoc]);

  // Ctrl+V clipboard image paste into sibling assets/
  const handleEditorPaste = async (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    if (!activePath) return;
    const items = Array.from(e.clipboardData.items);
    const imgItem = items.find((it) => it.type.startsWith("image/"));
    if (!imgItem) return;
    const file = imgItem.getAsFile();
    if (!file) return;
    e.preventDefault();
    try {
      const buf = await file.arrayBuffer();
      const bytes = new Uint8Array(buf);
      let bin = "";
      for (let i = 0; i < bytes.length; i += 1) {
        bin += String.fromCharCode(bytes[i]);
      }
      const b64 = btoa(bin);
      const ext = file.type.split("/")[1] || "png";
      const relImgPath = await kbPasteImage(activePath, ext, b64);
      const snippet = `![screenshot](${relImgPath})`;
      const el = textareaRef.current;
      if (el) {
        const start = el.selectionStart;
        const end = el.selectionEnd;
        const next =
          editContent.slice(0, start) + snippet + editContent.slice(end);
        setEditContent(next);
        setDirty(true);
      } else {
        setEditContent((prev) => `${prev}\n${snippet}\n`);
        setDirty(true);
      }
      onStatusToast(`已粘贴图片至 ${relImgPath}`);
    } catch (err) {
      onStatusToast(`粘贴图片失败: ${String(err)}`);
    }
  };

  const handleMountRoot = async () => {
    const chosen = await pickLocalDirectory("host_local", kbState?.active_root);
    if (!chosen) return;
    setRebuilding(true);
    try {
      const rep = await kbSetRoot(chosen);
      setLastRebuild(rep);
      setActivePath(null);
      setActiveDoc(null);
      setExpandedDirs({});
      await loadStateAndTree();
      onStatusToast(`已挂载本地知识库 ${chosen}（索引 ${rep.indexed_entries} 篇）`);
    } catch (err) {
      onStatusToast(`挂载知识库失败: ${String(err)}`);
    } finally {
      setRebuilding(false);
    }
  };

  const handleRebuildIndex = async () => {
    setRebuilding(true);
    try {
      const rep = await kbRebuildIndex(false);
      setLastRebuild(rep);
      await loadStateAndTree();
      onStatusToast(`索引重建完成：${rep.indexed_entries} 篇 (${rep.duration_ms}ms)`);
    } catch (err) {
      onStatusToast(`重建索引失败: ${String(err)}`);
    } finally {
      setRebuilding(false);
    }
  };

  const handleDeleteDoc = async () => {
    if (!activePath) return;
    try {
      await kbDelete(activePath, true);
      setActivePath(null);
      setActiveDoc(null);
      await loadStateAndTree();
      onStatusToast("已移入 .trash/ 并从 FTS5 移除");
    } catch (err) {
      onStatusToast(`删除失败: ${String(err)}`);
    }
  };

  const handleCreateEntry = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!createTitle.trim()) return;
    try {
      const tags = createTags
        .split(",")
        .map((t) => t.trim())
        .filter(Boolean);
      const created = await kbCreate(
        createCategory,
        createTitle.trim(),
        tags,
        createContent,
        createSubpath.trim() || null,
      );
      setShowCreateModal(false);
      setCreateTitle("");
      setCreateSubpath("");
      await loadStateAndTree();
      await openDocument(created.path);
      onStatusToast(`已创建文档 ${created.path}`);
    } catch (err) {
      onStatusToast(`创建失败: ${String(err)}`);
    }
  };

  const toggleDir = async (node: KbTreeNode) => {
    const relPath = node.path;
    const willExpand = !expandedDirs[relPath];
    setExpandedDirs((prev) => ({ ...prev, [relPath]: willExpand }));
    if (
      willExpand &&
      node.children.length === 0 &&
      (node.has_children ?? true) &&
      !loadedDirs[relPath]
    ) {
      setLoadingDirs((prev) => ({ ...prev, [relPath]: true }));
      try {
        const subChildren = await kbGetTree(relPath, 2);
        setTreeNodes((prev) => spliceTreeChildren(prev, relPath, subChildren));
        setLoadedDirs((prev) => ({ ...prev, [relPath]: true }));
      } catch (err) {
        onStatusToast(`展开目录失败: ${String(err)}`);
      } finally {
        setLoadingDirs((prev) => ({ ...prev, [relPath]: false }));
      }
    }
  };

  const renderTree = (nodes: KbTreeNode[], depth = 0): React.ReactNode =>
    nodes.map((node) => {
      if (node.is_dir) {
        const expanded = Boolean(expandedDirs[node.path]);
        const isLoadingDir = Boolean(loadingDirs[node.path]);
        return (
          <div key={node.path}>
            <button
              type="button"
              onClick={() => void toggleDir(node)}
              style={{ paddingLeft: `${8 + depth * 12}px` }}
              className="w-full flex items-center justify-between gap-1.5 pr-2.5 py-1.5 rounded-full text-xs text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition text-left"
            >
              <span className="flex items-center gap-1.5 min-w-0 truncate">
                {expanded ? (
                  <ChevronDown className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                ) : (
                  <ChevronRight className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
                )}
                {expanded ? (
                  <FolderOpen className="w-3.5 h-3.5 text-amber-400 shrink-0" />
                ) : (
                  <Folder className="w-3.5 h-3.5 text-amber-400/80 shrink-0" />
                )}
                <span className="truncate font-medium">{node.name}</span>
              </span>
              {isLoadingDir ? (
                <span className="text-[10px] font-mono text-sky-400 shrink-0">...</span>
              ) : (
                node.doc_count > 0 && (
                  <span className="text-[10px] font-mono text-[var(--text-muted)] shrink-0">
                    {node.doc_count}
                  </span>
                )
              )}
            </button>
            <AnimatePresence initial={false}>
              {expanded && node.children.length > 0 && (
                <motion.div
                  initial={{ opacity: 0, height: 0 }}
                  animate={{ opacity: 1, height: "auto" }}
                  exit={{ opacity: 0, height: 0 }}
                  transition={{ duration: 0.15, ease: "easeOut" }}
                  className="overflow-hidden border-l border-white/[0.05] ml-3"
                >
                  {renderTree(node.children, depth + 1)}
                </motion.div>
              )}
            </AnimatePresence>
          </div>
        );
      }

      const active = activePath === node.path;
      const isImage = node.kind === "image";
      const isAttachment = node.kind === "attachment";
      return (
        <button
          key={node.path}
          type="button"
          onClick={() => {
            if (isImage) {
              setLightboxSrc(buildAssetUrl(gatewayListen, "", node.path));
            } else if (isAttachment && kbState?.active_root) {
              const sep = kbState.active_root.includes("\\") ? "\\" : "/";
              const full = `${kbState.active_root.replace(/[\\/]+$/, "")}${sep}${node.path.replace(/\//g, sep)}`;
              void openLocalPath(full).catch((e) =>
                onStatusToast(`打开附件失败: ${String(e)}`),
              );
            } else {
              void openDocument(node.path);
            }
          }}
          style={{ paddingLeft: `${22 + depth * 12}px` }}
          className={`w-full flex items-center gap-1.5 pr-2.5 py-1.5 rounded-full text-xs transition text-left ${
            active
              ? "bg-[var(--bg-card)] text-[var(--text-primary)] border border-[var(--border-strong)]"
              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]/60"
          }`}
        >
          {isImage ? (
            <FileImage className="w-3.5 h-3.5 text-emerald-300 shrink-0" />
          ) : node.kind === "code" ? (
            <FileCode2 className="w-3.5 h-3.5 text-indigo-300 shrink-0" />
          ) : (
            <FileText className="w-3.5 h-3.5 text-sky-400 shrink-0" />
          )}
          <span className="truncate">{node.name}</span>
        </button>
      );
    });

  const renderedMarkdown = useMemo(() => {
    const raw = viewMode === "read" ? activeDoc?.content || "" : editContent;
    const lowerPath = (activePath || "").toLowerCase();
    const isMarkdown =
      !lowerPath || lowerPath.endsWith(".md") || lowerPath.endsWith(".markdown");
    if (!isMarkdown) {
      const ext = lowerPath.includes(".")
        ? lowerPath.slice(lowerPath.lastIndexOf(".") + 1)
        : "text";
      return `\`\`\`${ext}\n${raw}\n\`\`\``;
    }
    return preprocessObsidianMarkdown(raw);
  }, [viewMode, activeDoc?.content, editContent, activePath]);

  const renderMarkdownPreview = () => (
    <div className="prose prose-invert max-w-none text-[13px] leading-relaxed space-y-3 text-[var(--text-primary)]/90">
      <ReactMarkdown
        remarkPlugins={[remarkGfm, remarkMath]}
        rehypePlugins={[rehypeKatex]}
        components={{
          img: ({ src = "", alt = "" }) => {
            const url = buildAssetUrl(gatewayListen, activePath || "", src);
            return (
              <span className="block my-3 group relative">
                <img
                  src={url}
                  alt={alt}
                  loading="lazy"
                  onClick={() => setLightboxSrc(url)}
                  className="max-w-full rounded-xl border border-[var(--border-subtle)] cursor-zoom-in hover:border-[var(--border-strong)] transition shadow-md"
                />
                <span className="absolute top-2 right-2 opacity-0 group-hover:opacity-100 p-1.5 rounded-full bg-black/60 text-zinc-200 pointer-events-none transition">
                  <ZoomIn className="w-3.5 h-3.5" />
                </span>
              </span>
            );
          },
          code: ({ className, children, ...props }) => {
            const text = String(children).replace(/\n$/, "");
            const isBlock = Boolean(className) || text.includes("\n");
            if (!isBlock) {
              return (
                <code
                  className="px-1.5 py-0.5 rounded-md bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-[11px] text-sky-300"
                  {...props}
                >
                  {children}
                </code>
              );
            }
            const lang = className?.replace("language-", "") || "text";
            const key = `${lang}:${text.slice(0, 24)}`;
            return (
              <div className="rounded-xl overflow-hidden border border-[var(--border-subtle)] bg-[#111113] my-2.5">
                <div className="px-3 py-1.5 border-b border-white/10 flex items-center justify-between text-[10px] font-mono text-zinc-400">
                  <span className="uppercase">{lang}</span>
                  <button
                    type="button"
                    onClick={() => {
                      void navigator.clipboard.writeText(text);
                      setCopiedCodeKey(key);
                      setTimeout(() => setCopiedCodeKey(null), 1200);
                    }}
                    className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-white/5 hover:bg-white/10 text-zinc-300 transition"
                  >
                    {copiedCodeKey === key ? (
                      <Check className="w-3 h-3 text-emerald-400" />
                    ) : (
                      <Copy className="w-3 h-3" />
                    )}
                    <span>{copiedCodeKey === key ? "已复制" : "复制"}</span>
                  </button>
                </div>
                <pre className="p-3 overflow-x-auto text-xs font-mono text-zinc-200 leading-relaxed">
                  <code>{text}</code>
                </pre>
              </div>
            );
          },
          table: ({ children }) => (
            <div className="overflow-x-auto my-3 rounded-xl border border-[var(--border-subtle)]">
              <table className="w-full text-xs border-collapse">{children}</table>
            </div>
          ),
          th: ({ children }) => (
            <th className="px-3 py-2 text-left bg-[var(--bg-card)] border-b border-[var(--border-subtle)] font-semibold text-[var(--text-primary)]">
              {children}
            </th>
          ),
          td: ({ children }) => (
            <td className="px-3 py-2 border-b border-white/[0.05] text-[var(--text-secondary)]">
              {children}
            </td>
          ),
          h1: ({ children }) => (
            <h1 className="text-xl font-bold text-[var(--text-primary)] pt-2 pb-1 border-b border-[var(--border-subtle)]">
              {children}
            </h1>
          ),
          h2: ({ children }) => (
            <h2 className="text-base font-semibold text-[var(--text-primary)] pt-3">
              {children}
            </h2>
          ),
          h3: ({ children }) => (
            <h3 className="text-sm font-semibold text-sky-300 pt-2">{children}</h3>
          ),
          blockquote: ({ children }) => (
            <blockquote className="pl-3.5 border-l-2 border-sky-400/60 text-[var(--text-secondary)] italic my-2">
              {children}
            </blockquote>
          ),
          a: ({ href, children }) => (
            <a
              href={href}
              target="_blank"
              rel="noreferrer"
              className="text-sky-400 hover:underline"
            >
              {children}
            </a>
          ),
        }}
      >
        {renderedMarkdown}
      </ReactMarkdown>
    </div>
  );

  return (
    <div className="flex-1 flex h-full min-h-0 overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* Left Sidebar: Dual Mode (Folder Tree / FTS5 Search) */}
      <aside className="w-[290px] shrink-0 border-r border-[var(--border-subtle)] bg-[var(--bg-rail)] flex flex-col min-h-0">
        <div className="p-3.5 border-b border-[var(--border-subtle)] space-y-2.5 shrink-0">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-sm font-semibold min-w-0">
              <BookOpen className="w-4 h-4 text-sky-400 shrink-0" />
              <span className="truncate">本地知识库</span>
              <span className="px-2 py-0.5 rounded-full bg-[var(--bg-card)] text-[10px] font-mono text-[var(--text-muted)]">
                {kbState?.total_entries ?? 0}
              </span>
            </div>
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={() => void handleMountRoot()}
                className="p-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                title="挂载本地知识库目录（如 E:\知识库）"
              >
                <FolderInput className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={() => void handleRebuildIndex()}
                disabled={rebuilding}
                className="p-1.5 rounded-full hover:bg-[var(--bg-card)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                title="重建 FTS5 全文索引"
              >
                <RefreshCw
                  className={`w-3.5 h-3.5 ${rebuilding ? "animate-spin" : ""}`}
                />
              </button>
              <button
                type="button"
                onClick={() => setShowCreateModal(true)}
                className="p-1.5 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] text-[var(--text-primary)] transition"
                title="新建文档"
              >
                <Plus className="w-3.5 h-3.5" />
              </button>
            </div>
          </div>

          {kbState?.active_root && (
            <button
              type="button"
              onClick={() =>
                void openLocalPath(kbState.active_root).catch((e) =>
                  onStatusToast(`打开目录失败: ${String(e)}`),
                )
              }
              className="w-full text-left px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10px] font-mono text-[var(--text-muted)] hover:text-[var(--text-primary)] truncate transition"
              title={`点击打开: ${kbState.active_root}`}
            >
              {kbState.active_root}
            </button>
          )}

          {/* 3-Mode Switcher Capsule (Folder Tree / FTS5 Search / Pending KB Evolution Diff) */}
          <div className="grid grid-cols-3 gap-1 p-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px]">
            <button
              type="button"
              onClick={() => setLeftMode("tree")}
              className={`py-1 rounded-full font-medium transition ${
                leftMode === "tree"
                  ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
            >
              目录树
            </button>
            <button
              type="button"
              onClick={() => setLeftMode("search")}
              className={`py-1 rounded-full font-medium transition ${
                leftMode === "search"
                  ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
            >
              FTS5
            </button>
            <button
              type="button"
              onClick={() => {
                setLeftMode("evolution");
                void loadProposals();
              }}
              className={`py-1 rounded-full font-medium transition inline-flex items-center justify-center gap-1 ${
                leftMode === "evolution"
                  ? "bg-[var(--bg-card)] text-[var(--text-primary)]"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              }`}
            >
              <span>进化</span>
              {pendingProposalsCount > 0 && (
                <span className="px-1.5 py-0.2 rounded-full bg-amber-500/25 text-amber-300 text-[9px] font-mono">
                  {pendingProposalsCount}
                </span>
              )}
            </button>
          </div>
        </div>

        {/* Left Content: Tree / Search / Pending Evolution Proposals */}
        {leftMode === "tree" ? (
          <div className="flex-1 overflow-y-auto p-2 space-y-0.5">
            {loadingTree ? (
              <div className="p-4 text-center text-xs text-[var(--text-muted)]">
                加载目录树中...
              </div>
            ) : treeNodes.length === 0 ? (
              <div className="p-4 text-center text-xs text-[var(--text-muted)]">
                目录为空，点击右上角挂载目录或新建笔记。
              </div>
            ) : (
              renderTree(treeNodes, 0)
            )}
          </div>
        ) : leftMode === "evolution" ? (
          <div className="flex-1 overflow-y-auto p-2 space-y-1.5">
            {proposals.length === 0 ? (
              <div className="p-4 text-center text-xs text-[var(--text-muted)] space-y-1">
                <Sparkles className="w-5 h-5 mx-auto opacity-40" />
                <p>暂无待审知识库进化提案</p>
                <p className="text-[10px]">
                  当任务产出 JEV Confirmed 高惊奇度突破并完成脱敏后，将自动进入此处审阅 Diff。
                </p>
              </div>
            ) : (
              proposals.map((p) => {
                const isSel = p.id === selectedProposalId;
                return (
                  <button
                    key={p.id}
                    type="button"
                    onClick={() => setSelectedProposalId(p.id)}
                    className={`w-full text-left p-2.5 rounded-xl border transition space-y-1 ${
                      isSel
                        ? "bg-[var(--bg-card)] border-[var(--border-strong)]"
                        : "bg-[var(--bg-canvas)]/50 border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                    }`}
                  >
                    <div className="flex items-center justify-between gap-1 text-[10px]">
                      <span className="px-1.5 py-0.5 rounded bg-sky-500/15 text-sky-300 font-mono truncate">
                        {p.target_dir}
                      </span>
                      <span
                        className={`px-1.5 py-0.5 rounded-full font-mono ${
                          p.status === "pending"
                            ? "bg-amber-500/20 text-amber-300"
                            : p.status === "approved"
                              ? "bg-emerald-500/20 text-emerald-300"
                              : p.status === "rolled_back"
                                ? "bg-zinc-500/20 text-zinc-300"
                                : "bg-rose-500/20 text-rose-300"
                        }`}
                      >
                        {p.status}
                      </span>
                    </div>
                    <div className="text-xs font-medium text-[var(--text-primary)] line-clamp-1">
                      {p.title}
                    </div>
                    <div className="flex items-center justify-between text-[10px] font-mono text-[var(--text-muted)]">
                      <span>S={p.surprise_score.toFixed(2)}</span>
                      <span>{p.sanitization_passed ? "脱敏通过" : "待人工复核"}</span>
                    </div>
                  </button>
                );
              })
            )}
          </div>
        ) : (
          <div className="flex-1 min-h-0 flex flex-col p-2.5 space-y-2.5">
            <div className="relative">
              <Search className="w-3.5 h-3.5 text-[var(--text-muted)] absolute left-3 top-1/2 -translate-y-1/2" />
              <input
                autoFocus
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                placeholder="全文检索（支持安全同义词）..."
                className="w-full pl-8 pr-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
              />
            </div>

            {topCollections.length > 0 && (
              <div className="flex flex-wrap gap-1">
                <button
                  type="button"
                  onClick={() => setCollectionFilter("")}
                  className={`px-2.5 py-0.5 rounded-full text-[10px] border transition ${
                    collectionFilter === ""
                      ? "bg-[var(--bg-card)] border-[var(--border-strong)] text-[var(--text-primary)]"
                      : "border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  全部库
                </button>
                {topCollections.map((col) => (
                  <button
                    key={col}
                    type="button"
                    onClick={() => setCollectionFilter(col)}
                    className={`px-2.5 py-0.5 rounded-full text-[10px] border truncate max-w-[130px] transition ${
                      collectionFilter === col
                        ? "bg-[var(--bg-card)] border-[var(--border-strong)] text-[var(--text-primary)]"
                        : "border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    {col}
                  </button>
                ))}
              </div>
            )}

            <div className="flex-1 overflow-y-auto space-y-1.5">
              {searching && (
                <div className="py-4 text-center text-xs text-[var(--text-muted)]">
                  检索中...
                </div>
              )}
              {!searching && searchQuery.trim() && searchHits.length === 0 && (
                <div className="py-6 text-center text-xs text-[var(--text-muted)]">
                  未命中匹配文档
                </div>
              )}
              {searchHits.map((hit) => {
                const topCol = hit.path.split("/")[0] || hit.category;
                return (
                  <button
                    key={hit.id}
                    type="button"
                    onClick={() => void openDocument(hit.path)}
                    className={`w-full text-left p-2.5 rounded-2xl border transition space-y-1 ${
                      activePath === hit.path
                        ? "bg-[var(--bg-card)] border-[var(--border-strong)]"
                        : "bg-[var(--bg-canvas)]/70 border-[var(--border-subtle)] hover:bg-[var(--bg-card)]"
                    }`}
                  >
                    <div className="flex items-center justify-between gap-1.5">
                      <span className="text-xs font-medium text-[var(--text-primary)] truncate">
                        {hit.title}
                      </span>
                      <span className="px-2 py-0.5 rounded-full bg-[var(--bg-popover)] text-[9px] text-sky-300 shrink-0 max-w-[90px] truncate">
                        {topCol}
                      </span>
                    </div>
                    <div className="text-[10px] font-mono text-[var(--text-muted)] truncate">
                      {hit.path}
                    </div>
                    {hit.snippet && (
                      <div className="text-[11px] text-[var(--text-secondary)] line-clamp-2">
                        {hit.snippet}
                      </div>
                    )}
                  </button>
                );
              })}
            </div>
          </div>
        )}
      </aside>

      {/* Right Pane: Evolution Diff Review OR 3-State Markdown Editor */}
      <div className="flex-1 min-w-0 flex flex-col overflow-hidden">
        {leftMode === "evolution" && selectedProposal ? (
          <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
            <div className="px-5 py-3 border-b border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-2 bg-[var(--bg-rail)]/35">
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <h1 className="text-sm font-semibold text-[var(--text-primary)] truncate">
                    {selectedProposal.title}
                  </h1>
                  <span className="px-2 py-0.5 rounded-full bg-sky-500/15 text-sky-300 text-[10px] font-mono">
                    {selectedProposal.operation}
                  </span>
                  <span className="px-2 py-0.5 rounded-full bg-[var(--bg-card)] text-[10px] font-mono text-[var(--text-secondary)]">
                    Surprise {selectedProposal.surprise_score.toFixed(2)}
                  </span>
                </div>
                <div className="text-[11px] font-mono text-[var(--text-muted)] truncate">
                  目标: {selectedProposal.target_rel_path}
                  {selectedProposal.evidence_sha256
                    ? ` · SHA-256: ${selectedProposal.evidence_sha256.slice(0, 16)}...`
                    : ""}
                </div>
              </div>
              <div className="flex items-center gap-2 shrink-0">
                {selectedProposal.sanitization_passed ? (
                  <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-emerald-300 text-[11px]">
                    <ShieldCheck className="w-3.5 h-3.5" />
                    <span>脱敏门禁通过</span>
                  </span>
                ) : (
                  <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-rose-500/15 border border-rose-500/40 text-rose-300 text-[11px]">
                    <ShieldAlert className="w-3.5 h-3.5" />
                    <span>存在敏感残留，需微调复核</span>
                  </span>
                )}
              </div>
            </div>

            <div className="flex-1 overflow-y-auto p-5 space-y-4 text-xs">
              {!selectedProposal.sanitization_passed && (
                <div className="p-3 rounded-xl bg-rose-500/12 border border-rose-500/40 text-rose-200 space-y-1">
                  <div className="font-semibold">KbSanitizer 脱敏阻断告警：</div>
                  {(() => {
                    try {
                      const warns: string[] = JSON.parse(selectedProposal.sanitization_warnings_json);
                      return warns.map((w, i) => <div key={i}>• {w}</div>);
                    } catch {
                      return <div>{selectedProposal.sanitization_warnings_json}</div>;
                    }
                  })()}
                </div>
              )}

              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <span className="font-semibold text-[var(--text-primary)]">Unified Diff 审阅</span>
                  <button
                    type="button"
                    onClick={() => setProposalEditing((v) => !v)}
                    className="px-2.5 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                  >
                    {proposalEditing ? "切回 Diff 视图" : "在线微调内容"}
                  </button>
                </div>
                {proposalEditing ? (
                  <textarea
                    rows={16}
                    value={proposalDraftContent}
                    onChange={(e) => setProposalDraftContent(e.target.value)}
                    className="w-full p-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-strong)] font-mono text-xs text-[var(--text-primary)] outline-none"
                  />
                ) : (
                  <pre className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-[11px] leading-relaxed overflow-auto whitespace-pre-wrap">
                    {selectedProposal.unified_diff.split("\n").map((line, idx) => (
                      <div
                        key={idx}
                        className={
                          line.startsWith("+") && !line.startsWith("+++")
                            ? "text-emerald-300 bg-emerald-500/10 px-1"
                            : line.startsWith("-") && !line.startsWith("---")
                              ? "text-rose-300 bg-rose-500/10 px-1"
                              : line.startsWith("@@")
                                ? "text-sky-300"
                                : "text-[var(--text-secondary)]"
                        }
                      >
                        {line}
                      </div>
                    ))}
                  </pre>
                )}
              </div>

              {selectedProposal.status === "pending" && (
                <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-3">
                  <div className="flex flex-wrap items-center gap-2">
                    <button
                      type="button"
                      disabled={applyingProposal || (!proposalEditing && !selectedProposal.sanitization_passed)}
                      onClick={() => void handleApproveProposal(proposalEditing)}
                      className="inline-flex items-center gap-1.5 px-4 py-2 rounded-full bg-emerald-500 text-zinc-950 font-semibold disabled:opacity-40"
                    >
                      <Check className="w-3.5 h-3.5" />
                      <span>{proposalEditing ? "微调后写入知识库" : "采纳并写入知识库"}</span>
                    </button>
                    <input
                      value={proposalRejectReason}
                      onChange={(e) => setProposalRejectReason(e.target.value)}
                      placeholder="驳回原因（可选，用于后续去重过滤）"
                      className="flex-1 min-w-[200px] px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
                    />
                    <button
                      type="button"
                      disabled={applyingProposal}
                      onClick={() => void handleRejectProposal()}
                      className="px-3.5 py-1.5 rounded-full border border-rose-500/40 text-rose-300 hover:bg-rose-500/15"
                    >
                      驳回
                    </button>
                  </div>
                </div>
              )}

              {selectedProposal.status === "approved" && selectedProposal.history_backup_path && (
                <div className="flex items-center justify-between p-3.5 rounded-2xl bg-emerald-500/10 border border-emerald-500/35">
                  <span className="text-emerald-200">
                    该提案已写入知识库并留存历史快照，支持随时一键回滚。
                  </span>
                  <button
                    type="button"
                    disabled={applyingProposal}
                    onClick={() => void handleRollbackProposal()}
                    className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-strong)] text-[var(--text-primary)] hover:bg-[var(--bg-popover)]"
                  >
                    <RotateCcw className="w-3.5 h-3.5" />
                    <span>一键回滚</span>
                  </button>
                </div>
              )}
            </div>
          </div>
        ) : activeDoc && activePath ? (
          <>
            {/* Document Header Toolbar */}
            <div className="px-5 py-3 border-b border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-2 shrink-0 bg-[var(--bg-rail)]/35">
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <h1 className="text-sm font-semibold text-[var(--text-primary)] truncate">
                    {activeDoc.title}
                  </h1>
                  {dirty && (
                    <span className="px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 text-[10px]">
                      未保存
                    </span>
                  )}
                </div>
                <div className="text-[11px] font-mono text-[var(--text-muted)] truncate">
                  {activePath}
                </div>
              </div>

              <div className="flex flex-wrap items-center gap-2 shrink-0">
                {/* 3-State Mode Pill */}
                <div className="inline-flex items-center gap-0.5 p-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px]">
                  <button
                    type="button"
                    onClick={() => setViewMode("read")}
                    className={`inline-flex items-center gap-1 px-3 py-1 rounded-full transition ${
                      viewMode === "read"
                        ? "bg-[var(--bg-popover)] text-[var(--text-primary)] font-medium"
                        : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    <Eye className="w-3 h-3" />
                    <span>阅读</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => setViewMode("split")}
                    className={`inline-flex items-center gap-1 px-3 py-1 rounded-full transition ${
                      viewMode === "split"
                        ? "bg-[var(--bg-popover)] text-[var(--text-primary)] font-medium"
                        : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    <Columns2 className="w-3 h-3" />
                    <span>分屏</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => setViewMode("source")}
                    className={`inline-flex items-center gap-1 px-3 py-1 rounded-full transition ${
                      viewMode === "source"
                        ? "bg-[var(--bg-popover)] text-[var(--text-primary)] font-medium"
                        : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    }`}
                  >
                    <Edit3 className="w-3 h-3" />
                    <span>源码</span>
                  </button>
                </div>

                {viewMode !== "read" && (
                  <button
                    type="button"
                    disabled={savingDoc}
                    onClick={() => void handleSaveDoc()}
                    className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium hover:opacity-90 disabled:opacity-50 transition"
                    title="Ctrl+S 原子保存并更新 FTS5 索引"
                  >
                    <Check className="w-3.5 h-3.5" />
                    <span>{savingDoc ? "保存中..." : "保存 (Ctrl+S)"}</span>
                  </button>
                )}

                <button
                  type="button"
                  onClick={() => void handleDeleteDoc()}
                  className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-rose-300 hover:bg-rose-500/15 transition"
                  title="软删除至 .trash/"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            {/* Tags strip when editing */}
            {viewMode !== "read" && (
              <div className="px-5 py-2 border-b border-[var(--border-subtle)] flex items-center gap-2 text-xs bg-[var(--bg-canvas)] shrink-0">
                <span className="text-[11px] text-[var(--text-muted)] shrink-0">
                  标签 (逗号分隔):
                </span>
                <input
                  value={editTagsInput}
                  onChange={(e) => {
                    setEditTagsInput(e.target.value);
                    setDirty(true);
                  }}
                  className="flex-1 px-3 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
                />
                <span className="text-[10px] text-[var(--text-muted)] shrink-0">
                  支持 Ctrl+V 粘贴截图自动落盘至 assets/
                </span>
              </div>
            )}

            {/* Body: Read / Split / Source */}
            <div className="flex-1 min-h-0 flex overflow-hidden">
              {(viewMode === "source" || viewMode === "split") && (
                <div
                  className={`${
                    viewMode === "split"
                      ? "w-1/2 border-r border-[var(--border-subtle)]"
                      : "w-full"
                  } h-full flex flex-col bg-[#111113]`}
                >
                  <textarea
                    ref={textareaRef}
                    value={editContent}
                    onChange={(e) => {
                      setEditContent(e.target.value);
                      setDirty(true);
                    }}
                    onPaste={(e) => void handleEditorPaste(e)}
                    spellCheck={false}
                    className="flex-1 w-full p-5 bg-transparent text-xs font-mono text-zinc-200 leading-relaxed outline-none resize-none"
                  />
                </div>
              )}

              {(viewMode === "read" || viewMode === "split") && (
                <div
                  className={`${
                    viewMode === "split" ? "w-1/2" : "w-full"
                  } h-full overflow-y-auto px-7 py-6`}
                >
                  <div className="max-w-4xl mx-auto">{renderMarkdownPreview()}</div>
                </div>
              )}
            </div>
          </>
        ) : (
          <div className="flex-1 flex flex-col items-center justify-center p-8 text-center space-y-3 text-xs text-[var(--text-muted)]">
            <BookOpen className="w-8 h-8 text-sky-400/70" />
            <div className="text-sm font-semibold text-[var(--text-primary)]">
              离线多库安全知识库
            </div>
            <p className="max-w-md leading-relaxed">
              完整保留本地磁盘目录层级（如 `E:\知识库` 下的全部顶层合集），自动通过 `.kbignore` 过滤脚本与隐藏目录，原生渲染 Markdown 表格、KaTeX 公式与本地相对图片（支持点击放大与 Ctrl+V 粘贴截图）。
            </p>
            {lastRebuild && (
              <div className="px-3 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-[11px]">
                最近索引：{lastRebuild.indexed_entries} 篇 · {lastRebuild.duration_ms}ms
              </div>
            )}
          </div>
        )}
      </div>

      {/* Image Lightbox Modal */}
      <AnimatePresence>
        {lightboxSrc && (
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            onClick={() => setLightboxSrc(null)}
            className="fixed inset-0 z-50 bg-black/85 flex items-center justify-center p-6 cursor-zoom-out"
          >
            <img
              src={lightboxSrc}
              alt="preview"
              className="max-w-[92vw] max-h-[90vh] rounded-2xl shadow-2xl border border-white/15"
            />
          </motion.div>
        )}
      </AnimatePresence>

      {/* Create Entry Modal */}
      <AnimatePresence>
        {showCreateModal && (
          <div className="fixed inset-0 z-50 bg-black/65 flex items-center justify-center p-4">
            <motion.form
              initial={{ opacity: 0, scale: 0.93, y: 10 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.95 }}
              transition={{ type: "spring", stiffness: 380, damping: 25 }}
              onSubmit={(e) => void handleCreateEntry(e)}
              className="w-full max-w-xl rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-5 space-y-3"
            >
              <div className="flex items-center justify-between">
                <h3 className="text-sm font-semibold text-[var(--text-primary)]">
                  新建知识库文档
                </h3>
                <button
                  type="button"
                  onClick={() => setShowCreateModal(false)}
                  className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>
              <div className="grid grid-cols-2 gap-2.5">
                <input
                  value={createCategory}
                  onChange={(e) => setCreateCategory(e.target.value)}
                  placeholder="顶层目录 / 分类 (如 01-Web)"
                  className="px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
                />
                <input
                  value={createSubpath}
                  onChange={(e) => setCreateSubpath(e.target.value)}
                  placeholder="子目录 (可选)"
                  className="px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
                />
              </div>
              <input
                value={createTitle}
                onChange={(e) => setCreateTitle(e.target.value)}
                placeholder="文档标题"
                className="w-full px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
              />
              <input
                value={createTags}
                onChange={(e) => setCreateTags(e.target.value)}
                placeholder="标签 (逗号分隔，如 sqli, bypass)"
                className="w-full px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none"
              />
              <textarea
                rows={8}
                value={createContent}
                onChange={(e) => setCreateContent(e.target.value)}
                className="w-full p-3.5 rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-primary)] outline-none"
              />
              <div className="flex justify-end gap-2">
                <button
                  type="button"
                  onClick={() => setShowCreateModal(false)}
                  className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] text-xs text-[var(--text-secondary)]"
                >
                  取消
                </button>
                <button
                  type="submit"
                  className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium"
                >
                  创建文档
                </button>
              </div>
            </motion.form>
          </div>
        )}
      </AnimatePresence>
    </div>
  );
};
