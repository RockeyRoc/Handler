import React, { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Copy,
  Database,
  Download,
  FolderPlus,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  Search,
  Trash2,
  Upload,
} from "lucide-react";
import type { ExternalKbSourceDto, KbEntryDto, KbStatsDto } from "../api/v080Rpc";
import { v080Rpc } from "../api/v080Rpc";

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

export const TacticalKbView: React.FC<{ onStatusToast?: (msg: string) => void }> = ({
  onStatusToast,
}) => {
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
  const [limit, setLimit] = useState(100);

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
  const [extWeight, setExtWeight] = useState(1.0);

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
        limit,
      }),
      v080Rpc<ExternalKbSourceDto[]>("kb/ext/list", {}),
    ]);
    setStats(st);
    setEntries(list);
    setExtSources(exts);
  }, [query, category, entryType, tier, sourceId, onlyVerified, matchBody, limit]);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  const grouped = useMemo(
    () => ({
      ammo: entries.filter((e) => e.tier === "ammo"),
      playbook: entries.filter((e) => e.tier === "playbook"),
      negative: entries.filter((e) => e.tier === "negative"),
    }),
    [entries],
  );

  const openEntry = (e: KbEntryDto) => {
    setCreating(false);
    setSelected(e);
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
    setSelected(null);
    setCreating(true);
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
    openEntry(saved);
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
    openEntry(cloned);
    await loadAll();
  };

  const handleAddExt = async () => {
    if (!extName.trim() || !extLocation.trim()) return;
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

  const resetFilters = () => {
    setQuery("");
    setCategory("all");
    setEntryType("all");
    setTier("all");
    setSourceId("all");
    setOnlyVerified(false);
    setMatchBody(true);
  };

  return (
    <div className="flex-1 h-full flex flex-col overflow-hidden bg-[var(--bg-canvas)]">
      {/* Top Toolbar */}
      <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] flex flex-wrap items-center justify-between gap-3">
        <div>
          <div className="flex items-center gap-2.5">
            <h1 className="text-base font-semibold text-[var(--text-primary)]">知识库</h1>
            <div className="flex items-center gap-1.5 text-[11px] font-mono">
              <span className="px-2 py-0.5 rounded-full bg-[var(--bg-card)] text-[var(--text-secondary)]">
                总 {stats.total}
              </span>
              <span className="px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300">
                已验证 {stats.verified}
              </span>
              <span className="px-2 py-0.5 rounded-full bg-sky-500/15 text-sky-300">
                累计复用 {stats.total_hits}
              </span>
              <span className="px-2 py-0.5 rounded-full bg-rose-500/15 text-rose-300">
                负面 {stats.negative}
              </span>
            </div>
          </div>
          <p className="text-[11px] text-[var(--text-muted)] mt-0.5">
            跨靶标实战知识库 · Agent 开局自动预查 / 命中即用 / 取用记复用（纯 Rust SQLite FTS5 + BM25）
          </p>
        </div>

        <div className="flex items-center gap-2 text-xs">
          <button
            type="button"
            onClick={() => void handleExport()}
            className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] hover:bg-[var(--bg-pill-hover)]"
          >
            <Download className="w-3.5 h-3.5" />
            导出
          </button>
          <button
            type="button"
            onClick={() => void handleImport()}
            className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] hover:bg-[var(--bg-pill-hover)]"
          >
            <Upload className="w-3.5 h-3.5" />
            导入
          </button>
          <button
            type="button"
            onClick={() => {
              setSelected(null);
              setCreating(false);
              setShowExtForm((v) => !v);
            }}
            className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] hover:bg-[var(--bg-pill-hover)]"
          >
            <Database className="w-3.5 h-3.5 text-sky-400" />
            外部知识库 ({extSources.length})
          </button>
          <button
            type="button"
            onClick={startCreate}
            className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-emerald-500 text-black font-semibold hover:bg-emerald-400"
          >
            <Plus className="w-3.5 h-3.5" />
            新建条目
          </button>
        </div>
      </div>

      {/* Master-Detail Two Columns */}
      <div className="flex-1 flex min-h-0 overflow-hidden">
        {/* Left Column: Filters + 3-Tier List */}
        <div className="w-[430px] max-w-[46%] border-r border-[var(--border-subtle)] flex flex-col min-h-0">
          <div className="p-3 border-b border-[var(--border-subtle)] space-y-2 text-xs">
            <div className="flex gap-1.5">
              <div className="relative flex-1">
                <Search className="w-3.5 h-3.5 absolute left-2.5 top-2 text-[var(--text-muted)]" />
                <input
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  onKeyDown={(e) => e.key === "Enter" && void loadAll()}
                  placeholder="检索：产品 / CVE / 关键词，回车"
                  className="w-full pl-8 pr-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-xs"
                />
              </div>
              <button
                type="button"
                onClick={() => void loadAll()}
                className="px-3 py-1.5 rounded-lg bg-[var(--bg-card)] hover:bg-[var(--bg-pill-hover)]"
              >
                搜索
              </button>
            </div>

            <div className="grid grid-cols-2 gap-1.5">
              <select
                value={category}
                onChange={(e) => setCategory(e.target.value)}
                className="px-2 py-1 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px]"
              >
                <option value="all">全部归类 (14)</option>
                {KB_CATEGORIES.map((c) => (
                  <option key={c} value={c}>
                    {c}
                  </option>
                ))}
              </select>
              <select
                value={entryType}
                onChange={(e) => setEntryType(e.target.value)}
                className="px-2 py-1 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px]"
              >
                <option value="all">全部类型</option>
                {ENTRY_TYPES.map(([k, lbl]) => (
                  <option key={k} value={k}>
                    {lbl}
                  </option>
                ))}
              </select>
              <select
                value={tier}
                onChange={(e) => setTier(e.target.value)}
                className="px-2 py-1 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px]"
              >
                <option value="all">全部分档</option>
                <option value="ammo">弹药</option>
                <option value="playbook">打法</option>
                <option value="negative">负面情报</option>
              </select>
              <select
                value={sourceId}
                onChange={(e) => setSourceId(e.target.value)}
                className="px-2 py-1 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px]"
              >
                <option value="all">全部来源</option>
                <option value="builtin">内置库</option>
                {extSources.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.name}
                  </option>
                ))}
              </select>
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
                <select
                  value={limit}
                  onChange={(e) => setLimit(Number(e.target.value))}
                  className="bg-transparent text-[11px]"
                >
                  <option value={50}>50 条</option>
                  <option value={100}>100 条</option>
                  <option value={200}>200 条</option>
                </select>
                <button type="button" onClick={resetFilters} className="hover:underline text-[var(--text-muted)]">
                  重置
                </button>
              </div>
            </div>
          </div>

          {/* Three-Tier Grouped List */}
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
                  <div className="px-2.5 py-2 rounded-lg bg-[var(--bg-card)]/40 text-[11px] text-[var(--text-muted)]">
                    暂无匹配条目
                  </div>
                ) : (
                  sec.items.map((item) => (
                    <button
                      key={item.code}
                      type="button"
                      onClick={() => openEntry(item)}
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
                        <span className="font-mono px-1.5 py-0.5 rounded bg-[var(--bg-canvas)] text-[var(--text-muted)]">
                          {item.code}
                        </span>
                        <span className="px-1.5 py-0.5 rounded bg-[var(--bg-canvas)] text-[var(--text-secondary)]">
                          {item.category}
                        </span>
                        {item.verified && (
                          <span className="text-emerald-400">已验证</span>
                        )}
                        {item.tier === "negative" && (
                          <span className="text-rose-400">负面</span>
                        )}
                        {item.product && (
                          <span className="text-[var(--text-muted)]">{item.product}</span>
                        )}
                      </div>
                    </button>
                  ))
                )}
              </div>
            ))}
          </div>
        </div>

        {/* Right Column: Overview + External KB OR Detail CRUD Editor */}
        <div className="flex-1 overflow-y-auto p-6">
          {!selected && !creating ? (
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

              <div className="grid grid-cols-2 gap-3 text-xs">
                <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-1.5">
                  <div className="font-semibold flex items-center gap-1.5 text-emerald-400">
                    <CheckCircle2 className="w-4 h-4" />
                    Agent 三重自动钩子
                  </div>
                  <p className="text-[var(--text-secondary)] leading-relaxed">
                    ① 开局强制预查：严格预算 <code>弹药 &lt;= 3 / 打法 &lt;= 2 / 负面 &lt;= 2</code>；
                    ② 结果分档注入 Prompt；③ Agent 调 <code>kb_get(code)</code> 自动记复用，UI 只读翻看不加。
                  </p>
                </div>
                <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-1.5">
                  <div className="font-semibold flex items-center gap-1.5 text-amber-400">
                    <AlertTriangle className="w-4 h-4" />
                    确认发现自动回填规则
                  </div>
                  <p className="text-[var(--text-secondary)] leading-relaxed">
                    漏洞置为 <code>Confirmed</code> 或复测返回 <code>reproduced</code> 时，按三件套强校验自动回填弹药库，走{" "}
                    <code>ON CONFLICT(code) DO UPDATE</code> 且保留原有 <code>hit_count</code>。
                  </p>
                </div>
              </div>

              {/* External KB Sources Management */}
              <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-3">
                <div className="flex items-center justify-between">
                  <div>
                    <div className="text-xs font-semibold">外部知识库源（本地目录 / Obsidian / Git / MCP）</div>
                    <div className="text-[11px] text-[var(--text-muted)]">
                      基于 SHA-256 增量索引，停用或移除外部源后条目立即从检索结果清除
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => setShowExtForm((v) => !v)}
                    className="inline-flex items-center gap-1 px-2.5 py-1 rounded-lg bg-emerald-500/15 text-emerald-300 text-xs hover:bg-emerald-500/25"
                  >
                    <FolderPlus className="w-3.5 h-3.5" />
                    添加外部知识库
                  </button>
                </div>

                {showExtForm && (
                  <div className="p-3 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] grid grid-cols-2 gap-2 text-xs">
                    <input
                      value={extName}
                      onChange={(e) => setExtName(e.target.value)}
                      placeholder="知识库名称（如 Obsidian 安全笔记）"
                      className="px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)]"
                    />
                    <select
                      value={extKind}
                      onChange={(e) => setExtKind(e.target.value as ExternalKbSourceDto["kind"])}
                      className="px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)]"
                    >
                      <option value="obsidian">Obsidian Vault</option>
                      <option value="local_dir">本地 Markdown 目录</option>
                      <option value="git_repo">Git 仓库目录</option>
                      <option value="mcp_source">MCP 知识源</option>
                    </select>
                    <input
                      value={extLocation}
                      onChange={(e) => setExtLocation(e.target.value)}
                      placeholder="目录路径或 MCP 源标识"
                      className="col-span-2 px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono"
                    />
                    <div className="flex items-center gap-2">
                      <span className="text-[var(--text-muted)]">BM25 权重</span>
                      <input
                        type="number"
                        step={0.1}
                        min={0.1}
                        max={5}
                        value={extWeight}
                        onChange={(e) => setExtWeight(Number(e.target.value) || 1.0)}
                        className="w-20 px-2 py-1 rounded bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono"
                      />
                    </div>
                    <div className="flex justify-end gap-2">
                      <button
                        type="button"
                        onClick={() => setShowExtForm(false)}
                        className="px-2.5 py-1 rounded-lg bg-[var(--bg-card)]"
                      >
                        取消
                      </button>
                      <button
                        type="button"
                        onClick={() => void handleAddExt()}
                        className="px-3 py-1 rounded-lg bg-emerald-500 text-black font-semibold"
                      >
                        添加并索引
                      </button>
                    </div>
                  </div>
                )}

                <div className="space-y-2">
                  {extSources.length === 0 ? (
                    <div className="text-xs text-[var(--text-muted)] py-2">
                      尚未挂载外部知识库源。点击右上角「添加外部知识库」即可接入 Obsidian 或本地笔记目录。
                    </div>
                  ) : (
                    extSources.map((src) => (
                      <div
                        key={src.id}
                        className="p-3 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] flex items-center justify-between gap-3 text-xs"
                      >
                        <div className="min-w-0">
                          <div className="flex items-center gap-2">
                            <span className="font-semibold truncate">{src.name}</span>
                            <span className="font-mono text-[10px] px-1.5 py-0.5 rounded bg-[var(--bg-card)]">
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
                            className={`px-2 py-1 rounded-lg text-[11px] ${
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
                            className="p-1.5 rounded-lg bg-[var(--bg-card)] hover:bg-[var(--bg-pill-hover)]"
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
                            className="p-1.5 rounded-lg bg-rose-500/15 text-rose-300 hover:bg-rose-500/25"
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
          ) : (
            /* Detail / Create CRUD Form */
            <div className="max-w-3xl space-y-4 text-xs">
              <div className="flex items-center justify-between">
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      setSelected(null);
                      setCreating(false);
                    }}
                    className="px-2.5 py-1 rounded-lg bg-[var(--bg-card)] text-[11px]"
                  >
                    <RotateCcw className="w-3 h-3 inline mr-1" />
                    返回概览
                  </button>
                  <h2 className="text-sm font-semibold">
                    {creating ? "新建实战知识条目" : `编辑条目 · ${selected?.code}`}
                  </h2>
                  {selected?.read_only && (
                    <span className="text-[10px] px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300">
                      外部只读源
                    </span>
                  )}
                </div>
                <div className="flex items-center gap-2">
                  {selected?.read_only ? (
                    <button
                      type="button"
                      onClick={() => void cloneSelected()}
                      className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-sky-500 text-black font-semibold"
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
                          className="inline-flex items-center gap-1 px-3 py-1.5 rounded-lg bg-rose-500/15 text-rose-300 hover:bg-rose-500/25"
                        >
                          <Trash2 className="w-3.5 h-3.5" />
                          删除条目
                        </button>
                      )}
                      <button
                        type="button"
                        onClick={() => void saveDraft()}
                        className="inline-flex items-center gap-1 px-3.5 py-1.5 rounded-lg bg-emerald-500 text-black font-semibold hover:bg-emerald-400"
                      >
                        <Save className="w-3.5 h-3.5" />
                        保存
                      </button>
                    </>
                  )}
                </div>
              </div>

              <div className="grid grid-cols-3 gap-3">
                <label className="col-span-2 space-y-1">
                  <span className="text-[var(--text-muted)]">标题</span>
                  <input
                    disabled={Boolean(selected?.read_only)}
                    value={draft.title}
                    onChange={(e) => setDraft({ ...draft, title: e.target.value })}
                    className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)]"
                  />
                </label>
                <label className="space-y-1">
                  <span className="text-[var(--text-muted)]">唯一标识 code</span>
                  <input
                    disabled={Boolean(selected)}
                    value={draft.code}
                    onChange={(e) => setDraft({ ...draft, code: e.target.value })}
                    placeholder="留空自动生成"
                    className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono"
                  />
                </label>
              </div>

              <div className="grid grid-cols-4 gap-2.5">
                <label className="space-y-1">
                  <span className="text-[var(--text-muted)]">三档归属</span>
                  <select
                    disabled={Boolean(selected?.read_only)}
                    value={draft.tier}
                    onChange={(e) => setDraft({ ...draft, tier: e.target.value as typeof draft.tier })}
                    className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)]"
                  >
                    <option value="ammo">弹药</option>
                    <option value="playbook">打法</option>
                    <option value="negative">负面情报</option>
                  </select>
                </label>
                <label className="space-y-1">
                  <span className="text-[var(--text-muted)]">归类</span>
                  <select
                    disabled={Boolean(selected?.read_only)}
                    value={draft.category}
                    onChange={(e) => setDraft({ ...draft, category: e.target.value })}
                    className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)]"
                  >
                    {KB_CATEGORIES.map((c) => (
                      <option key={c} value={c}>
                        {c}
                      </option>
                    ))}
                  </select>
                </label>
                <label className="space-y-1">
                  <span className="text-[var(--text-muted)]">类型</span>
                  <select
                    disabled={Boolean(selected?.read_only)}
                    value={draft.entry_type}
                    onChange={(e) =>
                      setDraft({ ...draft, entry_type: e.target.value as KbEntryDto["entry_type"] })
                    }
                    className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)]"
                  >
                    {ENTRY_TYPES.map(([k, lbl]) => (
                      <option key={k} value={k}>
                        {lbl}
                      </option>
                    ))}
                  </select>
                </label>
                <label className="space-y-1">
                  <span className="text-[var(--text-muted)]">CWE / CVE</span>
                  <input
                    disabled={Boolean(selected?.read_only)}
                    value={draft.cwe_cve}
                    onChange={(e) => setDraft({ ...draft, cwe_cve: e.target.value })}
                    className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono"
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
                    className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)]"
                  />
                </label>
                <label className="col-span-2 space-y-1">
                  <span className="text-[var(--text-muted)]">标签（逗号分隔）</span>
                  <input
                    disabled={Boolean(selected?.read_only)}
                    value={draft.tags}
                    onChange={(e) => setDraft({ ...draft, tags: e.target.value })}
                    className="w-full px-2.5 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)]"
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
                  className="w-full px-3 py-1.5 rounded-lg bg-[var(--bg-card)] border border-[var(--border-subtle)]"
                />
              </label>

              <label className="block space-y-1">
                <span className="text-[var(--text-muted)]">正文（Markdown）</span>
                <textarea
                  rows={12}
                  disabled={Boolean(selected?.read_only)}
                  value={draft.body}
                  onChange={(e) => setDraft({ ...draft, body: e.target.value })}
                  className="w-full p-3 rounded-xl bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono leading-relaxed"
                />
              </label>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
