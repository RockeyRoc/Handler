import React, { useCallback, useEffect, useMemo, useState } from "react";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import rehypeKatex from "rehype-katex";
import "katex/dist/katex.min.css";
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Columns2,
  Copy,
  Database,
  Download,
  Edit3,
  Eye,
  FolderInput,
  FolderPlus,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  Search,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Trash2,
  Upload,
  X,
  ZoomIn,
} from "lucide-react";
import {
  kbEvolutionApprove,
  kbEvolutionListProposals,
  kbEvolutionReject,
  kbEvolutionRollback,
  kbGetState,
  kbSetRoot,
  pickLocalDirectory,
} from "../api/bridge";
import type { ExternalKbSourceDto, KbEntryDto, KbStatsDto } from "../api/v080Rpc";
import { v080Rpc } from "../api/v080Rpc";
import type { KbEvolutionProposalRecord } from "../types/handler";
import { CapsuleSelect } from "./CapsuleSelect";

const KB_CATEGORIES = [
  "web-injection",
  "auth-idor",
  "ssrf-cloud",
  "deserialization",
  "upload-xxe",
  "ssti-rce",
  "api-graphql",
  "js-frontend",
  "source-audit",
  "network-pivot",
  "ad-kerberos",
  "k8s-container",
  "mobile-client",
  "binary-reverse",
];

const ENTRY_TYPES = [
  ["exp", "EXP"],
  ["poc", "POC"],
  ["script", "脚本"],
  ["methodology", "方法论"],
  ["bypass", "绕过"],
  ["negative_intel", "负面情报"],
] as const;

const EXT_KIND_OPTIONS = [
  { value: "obsidian", label: "Obsidian Vault" },
  { value: "local_dir", label: "本地 Markdown 目录" },
  { value: "git_repo", label: "Git 仓库目录" },
  { value: "mcp_source", label: "MCP 知识源" },
];

type LeftMode = "entries" | "external" | "evolution";
type RightViewMode = "read" | "split" | "edit";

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

function buildKbAssetUrl(
  gatewayListen: string,
  docPath: string,
  rawSrc: string,
  rootHint?: string,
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
  const params = new URLSearchParams({
    doc: docPath,
    src: clean,
  });
  if (rootHint && rootHint.trim()) {
    params.set("root", rootHint.trim());
  }
  return `${base}/api/kb/asset?${params.toString()}`;
}

export const TacticalKbView: React.FC<{
  gatewayListen?: string;
  onStatusToast?: (msg: string) => void;
}> = ({
  gatewayListen = "127.0.0.1:6520",
  onStatusToast,
}) => {
  const [leftMode, setLeftMode] = useState<LeftMode>("entries");
  const [rightMode, setRightMode] = useState<RightViewMode>("read");
  const [lightboxSrc, setLightboxSrc] = useState<string | null>(null);
  const [stats, setStats] = useState<KbStatsDto>({
    total: 0,
    verified: 0,
    total_hits: 0,
    negative: 0,
    ammo: 0,
    playbook: 0,
  });
  const [entries, setEntries] = useState<KbEntryDto[]>([]);
  const [extSources, setExtSources] = useState<ExternalKbSourceDto[]>([]);
  const [mountedLegacyRoot, setMountedLegacyRoot] = useState<string>("");
  const [selected, setSelected] = useState<KbEntryDto | null>(null);
  const [creating, setCreating] = useState(false);

  // Filters
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState("all");
  const [entryType, setEntryType] = useState("all");
  const [tier, setTier] = useState("all");
  const [sourceId, setSourceId] = useState("all");
  const [onlyVerified, setOnlyVerified] = useState(false);
  const [matchBody, setMatchBody] = useState(true);
  const [limit, setLimit] = useState("100");

  // Draft form (edit/create)
  const [draft, setDraft] = useState({
    code: "",
    title: "",
    tier: "playbook" as "ammo" | "playbook" | "negative",
    category: "web-injection",
    entry_type: "methodology" as KbEntryDto["entry_type"],
    product: "",
    cwe_cve: "",
    tags: "",
    summary: "",
    body: "",
    verified: false,
    verified_note: "",
    engagement: "",
    asset_target: "",
  });

  // External KB add form
  const [showExtForm, setShowExtForm] = useState(false);
  const [extName, setExtName] = useState("");
  const [extKind, setExtKind] = useState<ExternalKbSourceDto["kind"]>("obsidian");
  const [extLocation, setExtLocation] = useState("");
  const [extWeight, setExtWeight] = useState(1.2);

  // Evolution Theory state (preserved from previous KB self-evolution system)
  const [proposals, setProposals] = useState<KbEvolutionProposalRecord[]>([]);
  const [selectedProposalId, setSelectedProposalId] = useState<string | null>(null);
  const [proposalEditing, setProposalEditing] = useState(false);
  const [proposalDraftContent, setProposalDraftContent] = useState("");
  const [proposalRejectReason, setProposalRejectReason] = useState("");
  const [applyingProposal, setApplyingProposal] = useState(false);

  const selectedProposal = useMemo(
    () => proposals.find((p) => p.id === selectedProposalId) ?? proposals[0] ?? null,
    [proposals, selectedProposalId],
  );

  const pendingProposalsCount = useMemo(
    () => proposals.filter((p) => p.status === "pending").length,
    [proposals],
  );

  const loadProposals = useCallback(async () => {
    try {
      const list = await kbEvolutionListProposals(undefined, 80);
      setProposals(list);
      if (list.length > 0 && !selectedProposalId) {
        setSelectedProposalId(list[0].id);
      }
    } catch {
      // ignore in preview mode
    }
  }, [selectedProposalId]);

  const loadAll = useCallback(async () => {
    const [st, list, exts] = await Promise.all([
      v080Rpc<KbStatsDto>("kb/stats", {}),
      v080Rpc<KbEntryDto[]>("kb/search", {
        query: query.trim() || undefined,
        category: category === "all" ? undefined : category,
        entry_type: entryType === "all" ? undefined : entryType,
        tier: tier === "all" ? undefined : tier,
        source_id: sourceId === "all" ? undefined : sourceId,
        only_verified: onlyVerified,
        match_body: matchBody,
        limit: Number(limit) || 100,
      }),
      v080Rpc<ExternalKbSourceDto[]>("kb/ext/list", {}),
    ]);
    setStats(st);
    setEntries(list);
    setExtSources(exts);
    try {
      const kbState = await kbGetState();
      if (kbState?.active_root) {
        setMountedLegacyRoot(kbState.active_root);
      }
    } catch {
      // ignore
    }
  }, [query, category, entryType, tier, sourceId, onlyVerified, matchBody, limit]);

  useEffect(() => {
    void loadAll();
    void loadProposals();
  }, [loadAll, loadProposals]);

  useEffect(() => {
    if (selectedProposal) {
      setProposalDraftContent(selectedProposal.proposed_content || "");
      setProposalEditing(false);
    }
  }, [selectedProposal?.id]); // eslint-disable-line react-hooks/exhaustive-deps

  const grouped = useMemo(
    () => ({
      ammo: entries.filter((e) => e.tier === "ammo"),
      playbook: entries.filter((e) => e.tier === "playbook"),
      negative: entries.filter((e) => e.tier === "negative"),
    }),
    [entries],
  );

  const openEntry = (e: KbEntryDto, mode: RightViewMode = "read") => {
    setCreating(false);
    setSelected(e);
    setRightMode(mode);
    setDraft({
      code: e.code,
      title: e.title,
      tier: e.tier,
      category: e.category,
      entry_type: e.entry_type,
      product: e.product,
      cwe_cve: e.cwe_cve,
      tags: e.tags.join(", "),
      summary: e.summary,
      body: e.body,
      verified: e.verified,
      verified_note: e.verified_note,
      engagement: e.engagement,
      asset_target: e.asset_target,
    });
  };

  const startCreate = () => {
    setLeftMode("entries");
    setSelected(null);
    setCreating(true);
    setRightMode("edit");
    setDraft({
      code: "",
      title: "",
      tier: "ammo",
      category: "web-injection",
      entry_type: "poc",
      product: "",
      cwe_cve: "",
      tags: "",
      summary: "",
      body: "",
      verified: true,
      verified_note: "",
      engagement: "",
      asset_target: "",
    });
  };

  const saveDraft = async () => {
    if (!draft.title.trim()) {
      onStatusToast?.("请填写条目标题");
      return;
    }
    const saved = await v080Rpc<KbEntryDto>("kb/upsert", {
      code: draft.code.trim() || null,
      title: draft.title.trim(),
      tier: draft.tier,
      category: draft.category,
      entry_type: draft.entry_type,
      product: draft.product,
      cwe_cve: draft.cwe_cve,
      tags: draft.tags
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean),
      summary: draft.summary,
      body: draft.body,
      verified: draft.verified,
      verified_note: draft.verified_note,
      engagement: draft.engagement,
      asset_target: draft.asset_target,
    });
    onStatusToast?.(`已保存知识条目 ${saved.code}`);
    setCreating(false);
    openEntry(saved, "read");
    await loadAll();
  };

  const removeSelected = async () => {
    if (!selected) return;
    await v080Rpc("kb/delete", { code: selected.code });
    onStatusToast?.(`已删除条目 ${selected.code}`);
    setSelected(null);
    await loadAll();
  };

  const cloneSelected = async () => {
    if (!selected) return;
    const cloned = await v080Rpc<KbEntryDto>("kb/clone", { code: selected.code });
    onStatusToast?.(`已克隆到本地内置库: ${cloned.code}`);
    openEntry(cloned, "edit");
    await loadAll();
  };

  const handlePickExternalDir = async () => {
    const picked = await pickLocalDirectory("host_local", extLocation || mountedLegacyRoot || undefined);
    if (picked) {
      setExtLocation(picked);
      if (!extName.trim()) {
        const seg = picked.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || "本地外部知识库";
        setExtName(seg);
      }
      setShowExtForm(true);
    }
  };

  const handleQuickMountExternal = async () => {
    const picked = await pickLocalDirectory("host_local", mountedLegacyRoot || undefined);
    if (!picked) return;
    const seg = picked.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || "本地外部知识库";
    try {
      await kbSetRoot(picked);
    } catch {
      // ignore if legacy engine unavailable
    }
    await v080Rpc("kb/ext/add", {
      name: seg,
      kind: "local_dir",
      location: picked,
      bm25_weight: 1.2,
    });
    setMountedLegacyRoot(picked);
    onStatusToast?.(`已接入外部知识库「${seg}」并完成 FTS5 增量索引`);
    await loadAll();
  };

  const handleAddExt = async () => {
    if (!extName.trim() || !extLocation.trim()) return;
    try {
      await kbSetRoot(extLocation.trim());
    } catch {
      // ignore
    }
    await v080Rpc("kb/ext/add", {
      name: extName.trim(),
      kind: extKind,
      location: extLocation.trim(),
      bm25_weight: extWeight,
    });
    setExtName("");
    setExtLocation("");
    setShowExtForm(false);
    onStatusToast?.("已添加并索引外部知识库");
    await loadAll();
  };

  const handleExport = async () => {
    const res = await v080Rpc<{ json: string }>("kb/export", {});
    const blob = new Blob([res.json], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "handler-kb-export.json";
    a.click();
    URL.revokeObjectURL(url);
    onStatusToast?.("已导出内置知识库 JSON");
  };

  const handleImport = async () => {
    const raw = window.prompt("粘贴要导入的知识条目 JSON 数组：");
    if (!raw) return;
    const res = await v080Rpc<{ imported: number }>("kb/import", { json: raw });
    onStatusToast?.(`已导入 ${res.imported} 条知识条目`);
    await loadAll();
  };

  const handleApproveProposal = async (useEdited: boolean) => {
    if (!selectedProposal) return;
    setApplyingProposal(true);
    try {
      const res = await kbEvolutionApprove(
        selectedProposal.id,
        useEdited ? proposalDraftContent : undefined,
      );
      onStatusToast?.(`知识库进化提案已采纳写入：${res.written_rel_path}`);
      await loadProposals();
      await loadAll();
    } catch (e) {
      onStatusToast?.(`采纳提案失败: ${String(e)}`);
    } finally {
      setApplyingProposal(false);
    }
  };

  const handleRejectProposal = async () => {
    if (!selectedProposal) return;
    setApplyingProposal(true);
    try {
      await kbEvolutionReject(selectedProposal.id, proposalRejectReason.trim() || "人工驳回");
      setProposalRejectReason("");
      onStatusToast?.("已驳回该知识库进化提案");
      await loadProposals();
    } catch (e) {
      onStatusToast?.(`驳回失败: ${String(e)}`);
    } finally {
      setApplyingProposal(false);
    }
  };

  const handleRollbackProposal = async () => {
    if (!selectedProposal) return;
    setApplyingProposal(true);
    try {
      await kbEvolutionRollback(selectedProposal.id);
      onStatusToast?.("已一键回滚该进化提案的历史快照");
      await loadProposals();
      await loadAll();
    } catch (e) {
      onStatusToast?.(`回滚失败: ${String(e)}`);
    } finally {
      setApplyingProposal(false);
    }
  };

  const resetFilters = () => {
    setQuery("");
    setCategory("all");
    setEntryType("all");
    setTier("all");
    setSourceId("all");
    setOnlyVerified(false);
    setMatchBody(true);
  };

  const categoryOptions = useMemo(
    () => [{ value: "all", label: "全部归类 (14)" }, ...KB_CATEGORIES.map((c) => ({ value: c, label: c }))],
    [],
  );
  const typeOptions = useMemo(
    () => [{ value: "all", label: "全部类型" }, ...ENTRY_TYPES.map(([k, lbl]) => ({ value: k, label: lbl }))],
    [],
  );
  const tierOptions = [
    { value: "all", label: "全部分档" },
    { value: "ammo", label: "弹药" },
    { value: "playbook", label: "打法" },
    { value: "negative", label: "负面情报" },
  ];
  const sourceOptions = useMemo(
    () => [
      { value: "all", label: "全部来源" },
      { value: "builtin", label: "内置库" },
      ...extSources.map((s) => ({ value: s.id, label: s.name })),
    ],
    [extSources],
  );
  const limitOptions = [
    { value: "50", label: "50 条" },
    { value: "100", label: "100 条" },
    { value: "200", label: "200 条" },
    { value: "500", label: "500 条" },
  ];

  const activeDocRelPath = useMemo(() => {
    if (!selected) return "";
    return selected.asset_target || "";
  }, [selected]);

  const activeSourceRoot = useMemo(() => {
    if (!selected) return mountedLegacyRoot;
    const ext = extSources.find((s) => s.id === selected.source_id);
    return ext?.location || mountedLegacyRoot;
  }, [selected, extSources, mountedLegacyRoot]);

  const renderMarkdownPreview = (md: string) => (
    <div className="prose prose-invert prose-sm max-w-none space-y-3 text-[13px] leading-relaxed text-[var(--text-primary)]">
      <ReactMarkdown
        remarkPlugins={[remarkGfm, remarkMath]}
        rehypePlugins={[rehypeKatex]}
        components={{
          img: ({ src = "", alt = "" }) => {
            const url = buildKbAssetUrl(gatewayListen, activeDocRelPath, src, activeSourceRoot);
            return (
              <span className="block my-3 group relative">
                <img
                  src={url}
                  alt={alt || src}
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
          h1: ({ children }) => (
            <h1 className="text-lg font-semibold text-[var(--text-primary)] border-b border-[var(--border-subtle)] pb-2">
              {children}
            </h1>
          ),
          h2: ({ children }) => (
            <h2 className="text-base font-semibold text-[var(--text-primary)] pt-3">{children}</h2>
          ),
          h3: ({ children }) => (
            <h3 className="text-sm font-semibold text-sky-300 pt-2">{children}</h3>
          ),
          code: ({ className, children, ...props }) => {
            const isBlock = Boolean(className);
            return isBlock ? (
              <code
                className="block p-3.5 rounded-xl bg-[#0d0d0f] border border-[var(--border-subtle)] font-mono text-[11.5px] overflow-x-auto text-emerald-300"
                {...props}
              >
                {children}
              </code>
            ) : (
              <code
                className="px-1.5 py-0.5 rounded bg-[var(--bg-card)] font-mono text-[11.5px] text-sky-300"
                {...props}
              >
                {children}
              </code>
            );
          },
          blockquote: ({ children }) => (
            <blockquote className="pl-3.5 border-l-2 border-sky-400/60 text-[var(--text-secondary)] italic my-2">
              {children}
            </blockquote>
          ),
          table: ({ children }) => (
            <div className="overflow-x-auto rounded-xl border border-[var(--border-subtle)] my-2">
              <table className="w-full text-left border-collapse text-xs">{children}</table>
            </div>
          ),
          th: ({ children }) => (
            <th className="px-3 py-2 bg-[var(--bg-card)] border-b border-[var(--border-subtle)] font-semibold">
              {children}
            </th>
          ),
          td: ({ children }) => (
            <td className="px-3 py-2 border-b border-[var(--border-subtle)]/50">{children}</td>
          ),
        }}
      >
        {preprocessObsidianMarkdown(md || "_暂无正文内容_")}
      </ReactMarkdown>
    </div>
  );

  return (
    <div className="flex-1 h-full flex flex-col overflow-hidden bg-[var(--bg-canvas)]">
      {/* Top Toolbar */}
      <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-3">
        <div>
          <div className="flex items-center gap-2.5 flex-wrap">
            <h1 className="text-base font-semibold text-[var(--text-primary)]">知识库</h1>
            <div className="flex items-center gap-1.5 text-[11px] font-mono">
              <span className="px-2.5 py-0.5 rounded-full bg-[var(--bg-card)] text-[var(--text-secondary)]">
                总 {stats.total}
              </span>
              <span className="px-2.5 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300">
                已验证 {stats.verified}
              </span>
              <span className="px-2.5 py-0.5 rounded-full bg-sky-500/15 text-sky-300">
                累计复用 {stats.total_hits}
              </span>
              <span className="px-2.5 py-0.5 rounded-full bg-rose-500/15 text-rose-300">
                负面 {stats.negative}
              </span>
            </div>
          </div>
          <p className="text-[11px] text-[var(--text-muted)] mt-0.5">
            跨靶标实战知识库 · 内置精选 + 外部本地库挂载 + 惊奇度自进化（纯 Rust SQLite FTS5 + BM25）
          </p>
        </div>

        <div className="flex items-center gap-2 text-xs flex-wrap">
          <button
            type="button"
            onClick={() => void handleQuickMountExternal()}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] transition"
            title="选择本地磁盘知识库目录并自动建立 FTS5 索引"
          >
            <FolderInput className="w-3.5 h-3.5 text-sky-400" />
            <span>挂载本地库</span>
          </button>
          <button
            type="button"
            onClick={() => void handleExport()}
            className="inline-flex items-center gap-1 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
          >
            <Download className="w-3.5 h-3.5" />
            <span>导出</span>
          </button>
          <button
            type="button"
            onClick={() => void handleImport()}
            className="inline-flex items-center gap-1 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
          >
            <Upload className="w-3.5 h-3.5" />
            <span>导入</span>
          </button>
          <button
            type="button"
            onClick={startCreate}
            className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-full bg-emerald-500 text-black font-semibold hover:bg-emerald-400"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>新建条目</span>
          </button>
        </div>
      </div>

      {/* Master-Detail Two Columns */}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        {/* Left Column */}
        <div className="w-[410px] max-w-[44%] border-r border-[var(--border-subtle)] flex flex-col min-h-0">
          {/* 3-Mode Switcher Capsule: 知识库 | 外部库 | 进化 */}
          <div className="px-3 pt-3 pb-2 border-b border-[var(--border-subtle)] space-y-2.5 text-xs">
            <div className="grid grid-cols-3 gap-1 p-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px]">
              <button
                type="button"
                onClick={() => setLeftMode("entries")}
                className={`py-1 rounded-full font-medium transition ${
                  leftMode === "entries"
                    ? "bg-[var(--bg-popover)] text-[var(--text-primary)]"
                    : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                三档知识库
              </button>
              <button
                type="button"
                onClick={() => {
                  setLeftMode("external");
                  setSelected(null);
                  setCreating(false);
                }}
                className={`py-1 rounded-full font-medium transition inline-flex items-center justify-center gap-1 ${
                  leftMode === "external"
                    ? "bg-[var(--bg-popover)] text-[var(--text-primary)]"
                    : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                <span>外部库</span>
                <span className="font-mono text-[10px] opacity-80">({extSources.length})</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  setLeftMode("evolution");
                  void loadProposals();
                }}
                className={`py-1 rounded-full font-medium transition inline-flex items-center justify-center gap-1 ${
                  leftMode === "evolution"
                    ? "bg-[var(--bg-popover)] text-[var(--text-primary)]"
                    : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                <Sparkles className="w-3 h-3" />
                <span>进化</span>
                {pendingProposalsCount > 0 && (
                  <span className="px-1.5 rounded-full bg-amber-500/25 text-amber-300 text-[9px] font-mono">
                    {pendingProposalsCount}
                  </span>
                )}
              </button>
            </div>

            {leftMode === "entries" && (
              <>
                <div className="flex gap-1.5">
                  <div className="relative flex-1">
                    <Search className="w-3.5 h-3.5 absolute left-3 top-1/2 -translate-y-1/2 text-[var(--text-muted)]" />
                    <input
                      value={query}
                      onChange={(e) => setQuery(e.target.value)}
                      onKeyDown={(e) => e.key === "Enter" && void loadAll()}
                      placeholder="检索：产品 / CVE / 关键词，回车"
                      className="w-full pl-8 pr-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs outline-none focus:border-[var(--border-strong)]"
                    />
                  </div>
                  <button
                    type="button"
                    onClick={() => void loadAll()}
                    className="px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                  >
                    搜索
                  </button>
                </div>

                <div className="grid grid-cols-2 gap-1.5">
                  <CapsuleSelect
                    size="xs"
                    value={category}
                    onChange={setCategory}
                    options={categoryOptions}
                    className="w-full"
                  />
                  <CapsuleSelect
                    size="xs"
                    value={entryType}
                    onChange={setEntryType}
                    options={typeOptions}
                    className="w-full"
                  />
                  <CapsuleSelect
                    size="xs"
                    value={tier}
                    onChange={setTier}
                    options={tierOptions}
                    className="w-full"
                  />
                  <CapsuleSelect
                    size="xs"
                    value={sourceId}
                    onChange={setSourceId}
                    options={sourceOptions}
                    className="w-full"
                  />
                </div>

                <div className="flex items-center justify-between text-[11px] text-[var(--text-secondary)]">
                  <div className="flex items-center gap-3">
                    <label className="inline-flex items-center gap-1 cursor-pointer">
                      <input
                        type="checkbox"
                        checked={onlyVerified}
                        onChange={(e) => setOnlyVerified(e.target.checked)}
                      />
                      只看已验证
                    </label>
                    <label className="inline-flex items-center gap-1 cursor-pointer">
                      <input
                        type="checkbox"
                        checked={matchBody}
                        onChange={(e) => setMatchBody(e.target.checked)}
                      />
                      匹配正文
                    </label>
                  </div>
                  <div className="flex items-center gap-2">
                    <CapsuleSelect
                      size="xs"
                      value={limit}
                      onChange={setLimit}
                      options={limitOptions}
                      className="w-[82px]"
                    />
                    <button
                      type="button"
                      onClick={resetFilters}
                      className="hover:underline text-[var(--text-muted)]"
                    >
                      重置
                    </button>
                  </div>
                </div>
              </>
            )}
          </div>

          {/* Left Body by Mode */}
          {leftMode === "entries" && (
            <div className="flex-1 overflow-y-auto p-3 space-y-4">
              {[
                { key: "ammo", title: "弹药（已验证，可直接取用）", items: grouped.ammo, tone: "text-emerald-400" },
                { key: "playbook", title: "打法（判断参考）", items: grouped.playbook, tone: "text-sky-400" },
                { key: "negative", title: "负面情报（已证否别再走）", items: grouped.negative, tone: "text-rose-400" },
              ].map((sec) => (
                <div key={sec.key} className="space-y-1.5">
                  <div className={`text-[11px] font-semibold flex items-center justify-between px-1 ${sec.tone}`}>
                    <span>{sec.title}</span>
                    <span className="font-mono">{sec.items.length}</span>
                  </div>
                  {sec.items.length === 0 ? (
                    <div className="px-3 py-2 rounded-xl bg-[var(--bg-card)]/40 text-[11px] text-[var(--text-muted)]">
                      暂无匹配条目
                    </div>
                  ) : (
                    sec.items.map((item) => (
                      <button
                        key={item.code}
                        type="button"
                        onClick={() => openEntry(item, "read")}
                        className={`w-full text-left p-2.5 rounded-xl border transition space-y-1 ${
                          selected?.code === item.code
                            ? "bg-[var(--bg-pill-selected)] border-emerald-500/40"
                            : "bg-[var(--bg-card)] border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                        }`}
                      >
                        <div className="flex items-start justify-between gap-2">
                          <div className="text-xs font-medium text-[var(--text-primary)] line-clamp-1">
                            {item.title}
                          </div>
                          <span className="text-[10px] font-mono text-[var(--text-muted)] shrink-0">
                            复用 {item.hit_count}
                          </span>
                        </div>
                        <div className="flex flex-wrap items-center gap-1.5 text-[10px]">
                          <span className="font-mono px-2 py-0.2 rounded-full bg-[var(--bg-canvas)] text-[var(--text-muted)]">
                            {item.code}
                          </span>
                          <span className="px-2 py-0.2 rounded-full bg-[var(--bg-canvas)] text-[var(--text-secondary)]">
                            {item.category}
                          </span>
                          {item.verified && <span className="text-emerald-400">已验证</span>}
                          {item.source_id !== "builtin" && (
                            <span className="px-2 py-0.2 rounded-full bg-sky-500/15 text-sky-300">
                              {item.source_name}
                            </span>
                          )}
                        </div>
                      </button>
                    ))
                  )}
                </div>
              ))}
            </div>
          )}

          {leftMode === "external" && (
            <div className="flex-1 overflow-y-auto p-3 space-y-2.5 text-xs">
              <div className="p-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2">
                <div className="font-semibold text-[var(--text-primary)]">接入本地磁盘 / Obsidian 外部库</div>
                <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
                  支持直接挂载本地 Markdown 知识库目录，增量 SHA-256 索引，所有文档自动进入 FTS5 检索与三档视图。
                </p>
                {mountedLegacyRoot && (
                  <div className="px-2.5 py-1.5 rounded-xl bg-[var(--bg-canvas)] font-mono text-[10px] text-sky-300 truncate">
                    当前挂载根: {mountedLegacyRoot}
                  </div>
                )}
                <button
                  type="button"
                  onClick={() => void handleQuickMountExternal()}
                  className="w-full py-1.5 rounded-full bg-emerald-500 text-black font-semibold hover:bg-emerald-400 transition"
                >
                  选择本地知识库目录并挂载
                </button>
              </div>

              {extSources.map((src) => (
                <div
                  key={src.id}
                  className="p-3 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-1.5"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-semibold truncate">{src.name}</span>
                    <span className="font-mono text-[10px] text-emerald-400 shrink-0">
                      {src.entry_count} 条
                    </span>
                  </div>
                  <div className="font-mono text-[10px] text-[var(--text-muted)] truncate">
                    {src.location}
                  </div>
                  <div className="flex items-center gap-1.5 pt-1">
                    <button
                      type="button"
                      onClick={() => {
                        setSourceId(src.id);
                        setLeftMode("entries");
                      }}
                      className="px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10.5px]"
                    >
                      查看条目
                    </button>
                    <button
                      type="button"
                      onClick={async () => {
                        await v080Rpc("kb/ext/sync", { source_id: src.id });
                        onStatusToast?.(`已重索引: ${src.name}`);
                        await loadAll();
                      }}
                      className="px-2.5 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[10.5px]"
                    >
                      同步
                    </button>
                    <button
                      type="button"
                      onClick={async () => {
                        await v080Rpc("kb/ext/remove", { source_id: src.id });
                        onStatusToast?.(`已移除外部库: ${src.name}`);
                        await loadAll();
                      }}
                      className="ml-auto p-1 rounded-full text-rose-400 hover:bg-rose-500/15"
                      title="移除"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}

          {leftMode === "evolution" && (
            <div className="flex-1 overflow-y-auto p-3 space-y-2 text-xs">
              {proposals.length === 0 ? (
                <div className="p-5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-center text-[var(--text-muted)] space-y-2">
                  <Sparkles className="w-5 h-5 mx-auto opacity-50 text-sky-400" />
                  <div className="font-medium text-[var(--text-primary)]">知识库惊奇度自进化</div>
                  <p className="text-[11px] leading-relaxed">
                    当任务产出 JEV Confirmed 高惊奇度发现并完成 KbSanitizer 脱敏校验后，进化提案将自动进入此处审阅 Diff、在线微调并支持一键回滚。
                  </p>
                </div>
              ) : (
                proposals.map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    onClick={() => setSelectedProposalId(p.id)}
                    className={`w-full text-left p-3 rounded-2xl border transition space-y-1 ${
                      selectedProposal?.id === p.id
                        ? "bg-[var(--bg-pill-selected)] border-[var(--border-strong)]"
                        : "bg-[var(--bg-card)] border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                    }`}
                  >
                    <div className="flex items-center justify-between gap-1 text-[10px]">
                      <span className="px-2 py-0.2 rounded-full bg-sky-500/15 text-sky-300 font-mono truncate">
                        {p.target_dir}
                      </span>
                      <span className="px-2 py-0.2 rounded-full font-mono bg-[var(--bg-canvas)] text-[var(--text-secondary)]">
                        {p.status}
                      </span>
                    </div>
                    <div className="font-medium text-[var(--text-primary)] line-clamp-1">{p.title}</div>
                    <div className="flex items-center justify-between text-[10px] font-mono text-[var(--text-muted)]">
                      <span>Surprise S={p.surprise_score.toFixed(2)}</span>
                      <span>{p.sanitization_passed ? "脱敏通过" : "待复核"}</span>
                    </div>
                  </button>
                ))
              )}
            </div>
          )}
        </div>

        {/* Right Column: Evolution Diff Review OR Preview/Split/Edit OR Overview */}
        <div className="flex-1 min-w-0 flex flex-col overflow-hidden">
          {leftMode === "evolution" ? (
            selectedProposal ? (
              <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
                <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-2">
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <h2 className="text-sm font-semibold truncate">{selectedProposal.title}</h2>
                      <span className="px-2.5 py-0.5 rounded-full bg-sky-500/15 text-sky-300 text-[10px] font-mono">
                        {selectedProposal.operation}
                      </span>
                      <span className="px-2.5 py-0.5 rounded-full bg-[var(--bg-card)] text-[10px] font-mono">
                        Surprise {selectedProposal.surprise_score.toFixed(2)}
                      </span>
                    </div>
                    <div className="text-[11px] font-mono text-[var(--text-muted)] truncate">
                      目标: {selectedProposal.target_rel_path}
                    </div>
                  </div>
                  {selectedProposal.sanitization_passed ? (
                    <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-emerald-500/15 border border-emerald-500/35 text-emerald-300 text-[11px]">
                      <ShieldCheck className="w-3.5 h-3.5" />
                      脱敏门禁通过
                    </span>
                  ) : (
                    <span className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-rose-500/15 border border-rose-500/40 text-rose-300 text-[11px]">
                      <ShieldAlert className="w-3.5 h-3.5" />
                      待人工复核
                    </span>
                  )}
                </div>

                <div className="flex-1 overflow-y-auto p-5 space-y-4 text-xs">
                  <div className="flex items-center justify-between">
                    <span className="font-semibold">Unified Diff 审阅</span>
                    <button
                      type="button"
                      onClick={() => setProposalEditing((v) => !v)}
                      className="px-3 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px]"
                    >
                      {proposalEditing ? "切回 Diff 视图" : "在线微调内容"}
                    </button>
                  </div>
                  {proposalEditing ? (
                    <textarea
                      rows={16}
                      value={proposalDraftContent}
                      onChange={(e) => setProposalDraftContent(e.target.value)}
                      className="w-full p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-strong)] font-mono text-xs outline-none"
                    />
                  ) : (
                    <pre className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-[11px] leading-relaxed overflow-auto whitespace-pre-wrap">
                      {selectedProposal.unified_diff}
                    </pre>
                  )}

                  {selectedProposal.status === "pending" && (
                    <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] flex flex-wrap items-center gap-2">
                      <button
                        type="button"
                        disabled={applyingProposal}
                        onClick={() => void handleApproveProposal(proposalEditing)}
                        className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-emerald-500 text-black font-semibold disabled:opacity-40"
                      >
                        <Check className="w-3.5 h-3.5" />
                        <span>{proposalEditing ? "微调后写入知识库" : "采纳并写入知识库"}</span>
                      </button>
                      <input
                        value={proposalRejectReason}
                        onChange={(e) => setProposalRejectReason(e.target.value)}
                        placeholder="驳回原因（可选）"
                        className="flex-1 min-w-[180px] px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs outline-none"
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
                  )}

                  {selectedProposal.status === "approved" && selectedProposal.history_backup_path && (
                    <div className="flex items-center justify-between p-3.5 rounded-2xl bg-emerald-500/10 border border-emerald-500/35">
                      <span className="text-emerald-200">该提案已写入知识库并留存快照，可随时回滚。</span>
                      <button
                        type="button"
                        disabled={applyingProposal}
                        onClick={() => void handleRollbackProposal()}
                        className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-strong)]"
                      >
                        <RotateCcw className="w-3.5 h-3.5" />
                        一键回滚
                      </button>
                    </div>
                  )}
                </div>
              </div>
            ) : (
              <div className="flex-1 overflow-y-auto p-6">
                <div className="max-w-2xl p-6 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-3 text-xs">
                  <div className="flex items-center gap-2 text-sm font-semibold text-sky-300">
                    <Sparkles className="w-4 h-4" />
                    <span>知识库自进化理论（Surprise-Gated Evolution）</span>
                  </div>
                  <p className="text-[var(--text-secondary)] leading-relaxed">
                    Handler 保留完整的惊奇度评估（Surprise Score）与 KbSanitizer 双门禁进化闭环：每次任务产出高信息增益的已验证发现时，系统自动提炼为 Unified Diff 进化提案，经人工审阅与一键回滚保护后沉淀到长期知识库。
                  </p>
                </div>
              </div>
            )
          ) : !selected && !creating ? (
            /* Overview + External KB Management */
            <div className="flex-1 overflow-y-auto p-6">
              <div className="max-w-3xl space-y-5">
                <div className="grid grid-cols-4 gap-3">
                  {[
                    ["条目总数", stats.total, "text-[var(--text-primary)]"],
                    ["已验证", stats.verified, "text-emerald-400"],
                    ["累计复用次数", stats.total_hits, "text-sky-400"],
                    ["负面情报", stats.negative, "text-rose-400"],
                  ].map(([lbl, val, cls]) => (
                    <div
                      key={String(lbl)}
                      className="p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)]"
                    >
                      <div className="text-[11px] text-[var(--text-muted)]">{lbl}</div>
                      <div className={`text-xl font-bold font-mono mt-1 ${cls}`}>{val}</div>
                    </div>
                  ))}
                </div>

                <div className="grid grid-cols-1 md:grid-cols-2 gap-3 text-xs">
                  <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-1.5">
                    <div className="font-semibold flex items-center gap-1.5 text-emerald-400">
                      <CheckCircle2 className="w-4 h-4" />
                      Agent 三重自动钩子
                    </div>
                    <p className="text-[var(--text-secondary)] leading-relaxed">
                      ① 开局强制预查：严格预算 <code>弹药 &lt;= 3 / 打法 &lt;= 2 / 负面 &lt;= 2</code>；
                      ② 结果分档注入 Prompt；③ Agent 调 <code>kb_get(code)</code> 自动记复用，UI 翻看不加。
                    </p>
                  </div>
                  <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-1.5">
                    <div className="font-semibold flex items-center gap-1.5 text-amber-400">
                      <AlertTriangle className="w-4 h-4" />
                      确认发现自动回填 &amp; 进化闭环
                    </div>
                    <p className="text-[var(--text-secondary)] leading-relaxed">
                      漏洞置为 <code>Confirmed</code> 或复测返回 <code>reproduced</code> 时，自动按三件套校验回填弹药库并保留 <code>hit_count</code>，高惊奇度发现同步进入「进化」审阅队列。
                    </p>
                  </div>
                </div>

                {/* External KB Sources Management */}
                <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-3">
                  <div className="flex items-center justify-between gap-2">
                    <div>
                      <div className="text-xs font-semibold flex items-center gap-1.5">
                        <Database className="w-3.5 h-3.5 text-sky-400" />
                        <span>外部知识库源（本地目录 / Obsidian / Git / MCP）</span>
                      </div>
                      <div className="text-[11px] text-[var(--text-muted)]">
                        基于 SHA-256 增量索引，支持直接接入本地磁盘知识库，停用或移除后条目立即清除
                      </div>
                    </div>
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => void handlePickExternalDir()}
                        className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs"
                      >
                        <FolderInput className="w-3.5 h-3.5 text-sky-400" />
                        选择目录
                      </button>
                      <button
                        type="button"
                        onClick={() => setShowExtForm((v) => !v)}
                        className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-emerald-500/15 text-emerald-300 text-xs hover:bg-emerald-500/25"
                      >
                        <FolderPlus className="w-3.5 h-3.5" />
                        手动添加
                      </button>
                    </div>
                  </div>

                  {showExtForm && (
                    <div className="p-3.5 rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] grid grid-cols-2 gap-2.5 text-xs">
                      <input
                        value={extName}
                        onChange={(e) => setExtName(e.target.value)}
                        placeholder="知识库名称（如 Obsidian 笔记库）"
                        className="px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] outline-none"
                      />
                      <CapsuleSelect
                        size="sm"
                        value={extKind}
                        onChange={(v) => setExtKind(v as ExternalKbSourceDto["kind"])}
                        options={EXT_KIND_OPTIONS}
                        className="w-full"
                      />
                      <div className="col-span-2 flex items-center gap-1.5">
                        <input
                          value={extLocation}
                          onChange={(e) => setExtLocation(e.target.value)}
                          placeholder="本地目录路径或 MCP 源标识"
                          className="flex-1 px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono outline-none"
                        />
                        <button
                          type="button"
                          onClick={() => void handlePickExternalDir()}
                          className="px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)]"
                        >
                          浏览
                        </button>
                      </div>
                      <div className="flex items-center gap-2">
                        <span className="text-[var(--text-muted)]">BM25 权重</span>
                        <input
                          type="number"
                          step={0.1}
                          min={0.1}
                          max={5}
                          value={extWeight}
                          onChange={(e) => setExtWeight(Number(e.target.value) || 1.0)}
                          className="w-20 px-3 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono"
                        />
                      </div>
                      <div className="flex justify-end gap-2">
                        <button
                          type="button"
                          onClick={() => setShowExtForm(false)}
                          className="px-3 py-1 rounded-full bg-[var(--bg-card)]"
                        >
                          取消
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleAddExt()}
                          className="px-3.5 py-1 rounded-full bg-emerald-500 text-black font-semibold"
                        >
                          添加并索引
                        </button>
                      </div>
                    </div>
                  )}

                  <div className="space-y-2">
                    {extSources.length === 0 ? (
                      <div className="text-xs text-[var(--text-muted)] py-2">
                        尚未挂载外部知识库源。点击「选择目录」即可一键接入本地磁盘或 Obsidian 笔记库。
                      </div>
                    ) : (
                      extSources.map((src) => (
                        <div
                          key={src.id}
                          className="p-3 rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between gap-3 text-xs"
                        >
                          <div className="min-w-0">
                            <div className="flex items-center gap-2">
                              <span className="font-semibold truncate">{src.name}</span>
                              <span className="font-mono text-[10px] px-2 py-0.5 rounded-full bg-[var(--bg-card)]">
                                {src.kind}
                              </span>
                              <span className="font-mono text-[10px] text-emerald-400">
                                {src.entry_count} 条 · w={src.bm25_weight}
                              </span>
                            </div>
                            <div className="font-mono text-[10px] text-[var(--text-muted)] truncate mt-0.5">
                              {src.location}
                            </div>
                          </div>
                          <div className="flex items-center gap-1.5 shrink-0">
                            <button
                              type="button"
                              onClick={async () => {
                                await v080Rpc("kb/ext/toggle", {
                                  source_id: src.id,
                                  enabled: !src.enabled,
                                });
                                await loadAll();
                              }}
                              className={`px-2.5 py-1 rounded-full text-[11px] ${
                                src.enabled
                                  ? "bg-emerald-500/15 text-emerald-300"
                                  : "bg-zinc-500/20 text-zinc-400"
                              }`}
                            >
                              {src.enabled ? "已启用" : "已停用"}
                            </button>
                            <button
                              type="button"
                              onClick={async () => {
                                await v080Rpc("kb/ext/sync", { source_id: src.id });
                                onStatusToast?.(`已完成增量重索引: ${src.name}`);
                                await loadAll();
                              }}
                              className="p-1.5 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-pill-hover)]"
                              title="立即重索引"
                            >
                              <RefreshCw className="w-3.5 h-3.5" />
                            </button>
                            <button
                              type="button"
                              onClick={async () => {
                                await v080Rpc("kb/ext/remove", { source_id: src.id });
                                onStatusToast?.(`已移除外部知识库: ${src.name}`);
                                await loadAll();
                              }}
                              className="p-1.5 rounded-full bg-rose-500/15 text-rose-300 hover:bg-rose-500/25"
                              title="移除外部知识库"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                            </button>
                          </div>
                        </div>
                      ))
                    )}
                  </div>
                </div>
              </div>
            </div>
          ) : (
            /* Right Detail Pane: Preview (阅读) | Split (分屏) | Edit (编辑) */
            <div className="flex-1 min-h-0 flex flex-col overflow-hidden text-xs">
              {/* Top Document Bar */}
              <div className="px-5 py-3 border-b border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-2 bg-[var(--bg-rail)]/35 shrink-0">
                <div className="flex items-center gap-2 min-w-0">
                  <button
                    type="button"
                    onClick={() => {
                      setSelected(null);
                      setCreating(false);
                    }}
                    className="px-3 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] shrink-0"
                  >
                    <RotateCcw className="w-3 h-3 inline mr-1" />
                    概览
                  </button>
                  <h2 className="text-sm font-semibold truncate">
                    {creating ? "新建实战知识条目" : draft.title || selected?.code}
                  </h2>
                  {selected?.read_only && (
                    <span className="text-[10px] px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 shrink-0">
                      外部只读源
                    </span>
                  )}
                </div>

                <div className="flex items-center gap-2 shrink-0">
                  {/* 3-State Preview / Split / Edit Capsule Switcher */}
                  <div className="inline-flex items-center gap-0.5 p-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px]">
                    <button
                      type="button"
                      onClick={() => setRightMode("read")}
                      className={`inline-flex items-center gap-1 px-3 py-1 rounded-full transition ${
                        rightMode === "read"
                          ? "bg-[var(--bg-popover)] text-[var(--text-primary)] font-medium"
                          : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <Eye className="w-3 h-3" />
                      <span>预览</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setRightMode("split")}
                      className={`inline-flex items-center gap-1 px-3 py-1 rounded-full transition ${
                        rightMode === "split"
                          ? "bg-[var(--bg-popover)] text-[var(--text-primary)] font-medium"
                          : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <Columns2 className="w-3 h-3" />
                      <span>分屏</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => setRightMode("edit")}
                      className={`inline-flex items-center gap-1 px-3 py-1 rounded-full transition ${
                        rightMode === "edit"
                          ? "bg-[var(--bg-popover)] text-[var(--text-primary)] font-medium"
                          : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      <Edit3 className="w-3 h-3" />
                      <span>编辑</span>
                    </button>
                  </div>

                  {selected?.read_only ? (
                    <button
                      type="button"
                      onClick={() => void cloneSelected()}
                      className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-full bg-sky-500 text-black font-semibold"
                    >
                      <Copy className="w-3.5 h-3.5" />
                      克隆到内置库编辑
                    </button>
                  ) : (
                    <>
                      {selected && (
                        <button
                          type="button"
                          onClick={() => void removeSelected()}
                          className="p-1.5 rounded-full bg-rose-500/15 text-rose-300 hover:bg-rose-500/25"
                          title="删除条目"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                        </button>
                      )}
                      {rightMode !== "read" && (
                        <button
                          type="button"
                          onClick={() => void saveDraft()}
                          className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-full bg-emerald-500 text-black font-semibold hover:bg-emerald-400"
                        >
                          <Save className="w-3.5 h-3.5" />
                          保存
                        </button>
                      )}
                    </>
                  )}
                </div>
              </div>

              {/* Body Area: Read Preview / Split / Edit Form */}
              {rightMode === "read" ? (
                <div className="flex-1 overflow-y-auto p-6 space-y-5">
                  <div className="max-w-3xl space-y-4">
                    <div className="flex flex-wrap items-center gap-2 text-[11px]">
                      <span className="font-mono px-2.5 py-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-secondary)]">
                        {draft.code || selected?.code}
                      </span>
                      <span className="px-2.5 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300">
                        {draft.tier === "ammo" ? "弹药" : draft.tier === "negative" ? "负面情报" : "打法"}
                      </span>
                      <span className="px-2.5 py-0.5 rounded-full bg-[var(--bg-card)] text-[var(--text-secondary)]">
                        {draft.category}
                      </span>
                      {draft.cwe_cve && (
                        <span className="font-mono px-2.5 py-0.5 rounded-full bg-sky-500/15 text-sky-300">
                          {draft.cwe_cve}
                        </span>
                      )}
                      {selected && (
                        <span className="ml-auto font-mono text-[10.5px] text-[var(--text-muted)]">
                          Agent 复用 {selected.hit_count} 次
                        </span>
                      )}
                    </div>
                    {draft.summary && (
                      <div className="p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-secondary)] leading-relaxed">
                        {draft.summary}
                      </div>
                    )}
                    <div className="p-5 rounded-2xl bg-[var(--bg-card)]/60 border border-[var(--border-subtle)]">
                      {renderMarkdownPreview(draft.body)}
                    </div>
                  </div>
                </div>
              ) : rightMode === "split" ? (
                <div className="flex-1 min-h-0 grid grid-cols-2 divide-x divide-[var(--border-subtle)]">
                  <div className="p-4 flex flex-col min-h-0 gap-2">
                    <input
                      disabled={Boolean(selected?.read_only)}
                      value={draft.title}
                      onChange={(e) => setDraft({ ...draft, title: e.target.value })}
                      placeholder="标题"
                      className="px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] font-semibold outline-none"
                    />
                    <textarea
                      disabled={Boolean(selected?.read_only)}
                      value={draft.body}
                      onChange={(e) => setDraft({ ...draft, body: e.target.value })}
                      className="flex-1 w-full p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-xs leading-relaxed outline-none resize-none"
                    />
                  </div>
                  <div className="p-5 overflow-y-auto">{renderMarkdownPreview(draft.body)}</div>
                </div>
              ) : (
                <div className="flex-1 overflow-y-auto p-6">
                  <div className="max-w-3xl space-y-4">
                    <div className="grid grid-cols-3 gap-3">
                      <label className="col-span-2 space-y-1">
                        <span className="text-[var(--text-muted)]">标题</span>
                        <input
                          disabled={Boolean(selected?.read_only)}
                          value={draft.title}
                          onChange={(e) => setDraft({ ...draft, title: e.target.value })}
                          className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] outline-none"
                        />
                      </label>
                      <label className="space-y-1">
                        <span className="text-[var(--text-muted)]">唯一标识 code</span>
                        <input
                          disabled={Boolean(selected)}
                          value={draft.code}
                          onChange={(e) => setDraft({ ...draft, code: e.target.value })}
                          placeholder="留空自动生成"
                          className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono outline-none"
                        />
                      </label>
                    </div>

                    <div className="grid grid-cols-4 gap-2.5">
                      <div className="space-y-1">
                        <span className="text-[var(--text-muted)] block">三档归属</span>
                        <CapsuleSelect
                          disabled={Boolean(selected?.read_only)}
                          value={draft.tier}
                          onChange={(v) => setDraft({ ...draft, tier: v as typeof draft.tier })}
                          options={tierOptions.filter((o) => o.value !== "all")}
                          className="w-full"
                        />
                      </div>
                      <div className="space-y-1">
                        <span className="text-[var(--text-muted)] block">归类</span>
                        <CapsuleSelect
                          disabled={Boolean(selected?.read_only)}
                          value={draft.category}
                          onChange={(v) => setDraft({ ...draft, category: v })}
                          options={KB_CATEGORIES.map((c) => ({ value: c, label: c }))}
                          className="w-full"
                        />
                      </div>
                      <div className="space-y-1">
                        <span className="text-[var(--text-muted)] block">类型</span>
                        <CapsuleSelect
                          disabled={Boolean(selected?.read_only)}
                          value={draft.entry_type}
                          onChange={(v) =>
                            setDraft({ ...draft, entry_type: v as KbEntryDto["entry_type"] })
                          }
                          options={ENTRY_TYPES.map(([k, lbl]) => ({ value: k, label: lbl }))}
                          className="w-full"
                        />
                      </div>
                      <label className="space-y-1">
                        <span className="text-[var(--text-muted)]">CWE / CVE</span>
                        <input
                          disabled={Boolean(selected?.read_only)}
                          value={draft.cwe_cve}
                          onChange={(e) => setDraft({ ...draft, cwe_cve: e.target.value })}
                          className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono outline-none"
                        />
                      </label>
                    </div>

                    <div className="grid grid-cols-3 gap-2.5">
                      <label className="space-y-1">
                        <span className="text-[var(--text-muted)]">产品 / 技术栈</span>
                        <input
                          disabled={Boolean(selected?.read_only)}
                          value={draft.product}
                          onChange={(e) => setDraft({ ...draft, product: e.target.value })}
                          className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] outline-none"
                        />
                      </label>
                      <label className="col-span-2 space-y-1">
                        <span className="text-[var(--text-muted)]">标签（逗号分隔）</span>
                        <input
                          disabled={Boolean(selected?.read_only)}
                          value={draft.tags}
                          onChange={(e) => setDraft({ ...draft, tags: e.target.value })}
                          className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] outline-none"
                        />
                      </label>
                    </div>

                    <div className="flex items-center gap-4">
                      <label className="inline-flex items-center gap-1.5 cursor-pointer">
                        <input
                          type="checkbox"
                          disabled={Boolean(selected?.read_only)}
                          checked={draft.verified}
                          onChange={(e) => setDraft({ ...draft, verified: e.target.checked })}
                        />
                        <span>已验证（Verified）</span>
                      </label>
                      {selected && (
                        <span className="font-mono text-[11px] text-[var(--text-muted)]">
                          Agent 复用 {selected.hit_count} 次 · 轨迹:{" "}
                          {selected.used_on.length > 0 ? selected.used_on.join(", ") : "暂无"}
                        </span>
                      )}
                    </div>

                    <label className="block space-y-1">
                      <span className="text-[var(--text-muted)]">摘要</span>
                      <input
                        disabled={Boolean(selected?.read_only)}
                        value={draft.summary}
                        onChange={(e) => setDraft({ ...draft, summary: e.target.value })}
                        className="w-full px-3.5 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] outline-none"
                      />
                    </label>

                    <label className="block space-y-1">
                      <span className="text-[var(--text-muted)]">正文（Markdown）</span>
                      <textarea
                        rows={14}
                        disabled={Boolean(selected?.read_only)}
                        value={draft.body}
                        onChange={(e) => setDraft({ ...draft, body: e.target.value })}
                        className="w-full p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono leading-relaxed outline-none"
                      />
                    </label>
                  </div>
                </div>
              )}
            </div>
          )}
        </div>
      </div>

      {/* Image Lightbox Modal */}
      {lightboxSrc && (
        <div
          className="fixed top-9 inset-x-0 bottom-0 z-50 bg-black/80 backdrop-blur-sm flex items-center justify-center p-6"
          onClick={() => setLightboxSrc(null)}
        >
          <button
            type="button"
            onClick={() => setLightboxSrc(null)}
            className="absolute top-4 right-4 p-2 rounded-full bg-black/60 border border-white/20 text-white hover:bg-black/80"
          >
            <X className="w-5 h-5" />
          </button>
          <img
            src={lightboxSrc}
            alt="预览大图"
            onClick={(e) => e.stopPropagation()}
            className="max-w-[92vw] max-h-[85vh] rounded-xl border border-white/15 shadow-2xl object-contain"
          />
        </div>
      )}
    </div>
  );
};
