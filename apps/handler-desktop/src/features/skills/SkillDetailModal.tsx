import React, { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  Download,
  FileCode2,
  FileText,
  Folder,
  FolderOpen,
  Info,
  Loader2,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Terminal,
  Trash2,
  Wand2,
  X,
} from "lucide-react";
import {
  skillsAuditOne,
  skillsGetDetail,
  skillsInstall,
  skillsReadFile,
  skillsSetEnabled,
  skillsUninstall,
} from "../../api/bridge";
import type {
  SkillDetailDto,
  SkillFileContentDto,
  SkillFileNodeDto,
  SkillListItemDto,
} from "../../types/handler";
import { CapsuleSwitch } from "../../components/CapsuleSwitch";
import { SKILL_CATEGORY_LABEL_MAP, sourceBadgeLabel } from "./constants";

interface SkillDetailModalProps {
  slug: string | null;
  onClose: () => void;
  onInjectSkill: (promptText: string) => void;
  onTriggerOpt: (slug: string) => void;
  onChanged: () => void;
  onStatusToast: (msg: string) => void;
}

export const SkillDetailModal: React.FC<SkillDetailModalProps> = ({
  slug,
  onClose,
  onInjectSkill,
  onTriggerOpt,
  onChanged,
  onStatusToast,
}) => {
  const [detail, setDetail] = useState<SkillDetailDto | null>(null);
  const [loading, setLoading] = useState(false);
  const [activeView, setActiveView] = useState<"overview" | string>("overview");
  const [fileContent, setFileContent] = useState<SkillFileContentDto | null>(null);
  const [loadingFile, setLoadingFile] = useState(false);
  const [expandedDirs, setExpandedDirs] = useState<Record<string, boolean>>({});
  const [copiedCode, setCopiedCode] = useState(false);
  const [busyAction, setBusyAction] = useState(false);
  const [confirmUninstall, setConfirmUninstall] = useState(false);
  const [auditing, setAuditing] = useState(false);

  const loadDetail = (targetSlug: string) => {
    setLoading(true);
    setActiveView("overview");
    setFileContent(null);
    setConfirmUninstall(false);
    void skillsGetDetail(targetSlug)
      .then((res) => {
        setDetail(res);
        // Auto-expand scripts/references/examples top directories for immediate visibility
        const nextExpanded: Record<string, boolean> = {};
        for (const n of res.file_tree) {
          if (n.is_dir) nextExpanded[n.rel_path] = true;
        }
        setExpandedDirs(nextExpanded);
      })
      .catch((err) => {
        onStatusToast(`加载技能详情失败: ${String(err)}`);
      })
      .finally(() => setLoading(false));
  };

  useEffect(() => {
    if (!slug) {
      setDetail(null);
      setActiveView("overview");
      setFileContent(null);
      setConfirmUninstall(false);
      return;
    }
    loadDetail(slug);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [slug]);

  useEffect(() => {
    if (!slug) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [slug, onClose]);

  const handleSelectFile = async (relPath: string) => {
    if (!slug) return;
    setActiveView(relPath);
    setLoadingFile(true);
    try {
      const content = await skillsReadFile(slug, relPath);
      setFileContent(content);
    } catch (err) {
      onStatusToast(`读取文件失败: ${String(err)}`);
    } finally {
      setLoadingFile(false);
    }
  };

  const handleToggleEnabled = async (item: SkillListItemDto) => {
    if (!item.installed) return;
    setBusyAction(true);
    try {
      const updated = await skillsSetEnabled(item.slug, !item.enabled);
      setDetail((prev) => (prev ? { ...prev, item: updated } : prev));
      onChanged();
      onStatusToast(
        updated.enabled
          ? `已启用技能 /${updated.slug}`
          : `已停用技能 /${updated.slug}（对全队任务隐藏）`,
      );
    } catch (err) {
      onStatusToast(`更新技能状态失败: ${String(err)}`);
    } finally {
      setBusyAction(false);
    }
  };

  const handleReinstall = async (item: SkillListItemDto) => {
    setBusyAction(true);
    try {
      await skillsInstall(item.slug);
      loadDetail(item.slug);
      onChanged();
      onStatusToast(`已重新安装完整技能包 /${item.slug}`);
    } catch (err) {
      onStatusToast(`安装失败: ${String(err)}`);
    } finally {
      setBusyAction(false);
    }
  };

  const handleUninstall = async (item: SkillListItemDto) => {
    if (!confirmUninstall) {
      setConfirmUninstall(true);
      return;
    }
    setBusyAction(true);
    try {
      await skillsUninstall(item.slug);
      onChanged();
      onStatusToast(
        item.source === "builtin"
          ? `已卸载精选技能 /${item.slug}（重启不复活，可随时在商店重装）`
          : `已彻底卸载技能 /${item.slug}`,
      );
      onClose();
    } catch (err) {
      onStatusToast(`卸载失败: ${String(err)}`);
    } finally {
      setBusyAction(false);
      setConfirmUninstall(false);
    }
  };

  const handleRunAudit = async (item: SkillListItemDto) => {
    setAuditing(true);
    try {
      const res = await skillsAuditOne(item.slug);
      setDetail((prev) =>
        prev
          ? {
              ...prev,
              item: {
                ...prev.item,
                audit_status: res.status,
                audit_summary: res.summary,
              },
            }
          : prev,
      );
      onChanged();
      onStatusToast(`安全体检完成: ${res.summary}`);
    } catch (err) {
      onStatusToast(`安全体检失败: ${String(err)}`);
    } finally {
      setAuditing(false);
    }
  };

  const handleCopySource = async () => {
    if (!fileContent?.content) return;
    try {
      await navigator.clipboard.writeText(fileContent.content);
      setCopiedCode(true);
      setTimeout(() => setCopiedCode(false), 1400);
    } catch {
      // ignore
    }
  };

  const renderTree = (nodes: SkillFileNodeDto[], depth = 0): React.ReactNode =>
    nodes.map((node) => {
      const expanded = Boolean(expandedDirs[node.rel_path]);
      const active = activeView === node.rel_path;
      if (node.is_dir) {
        return (
          <div key={node.rel_path}>
            <button
              type="button"
              onClick={() =>
                setExpandedDirs((prev) => ({
                  ...prev,
                  [node.rel_path]: !prev[node.rel_path],
                }))
              }
              style={{ paddingLeft: `${10 + depth * 12}px` }}
              className="w-full flex items-center gap-1.5 pr-2 py-1.5 rounded-full text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition text-left"
            >
              {expanded ? (
                <ChevronDown className="w-3 h-3 shrink-0" />
              ) : (
                <ChevronRight className="w-3 h-3 shrink-0" />
              )}
              {expanded ? (
                <FolderOpen className="w-3.5 h-3.5 text-amber-400 shrink-0" />
              ) : (
                <Folder className="w-3.5 h-3.5 text-amber-400/80 shrink-0" />
              )}
              <span className="truncate">{node.name}</span>
            </button>
            <AnimatePresence initial={false}>
              {expanded && node.children.length > 0 && (
                <motion.div
                  initial={{ opacity: 0, height: 0 }}
                  animate={{ opacity: 1, height: "auto" }}
                  exit={{ opacity: 0, height: 0 }}
                  transition={{ duration: 0.15, ease: "easeOut" }}
                  className="overflow-hidden"
                >
                  {renderTree(node.children, depth + 1)}
                </motion.div>
              )}
            </AnimatePresence>
          </div>
        );
      }

      const isSkillMd = node.name.toUpperCase() === "SKILL.MD";
      return (
        <button
          key={node.rel_path}
          type="button"
          onClick={() => void handleSelectFile(node.rel_path)}
          style={{ paddingLeft: `${22 + depth * 12}px` }}
          className={`w-full flex items-center gap-2 pr-2 py-1.5 rounded-full text-xs font-mono transition text-left ${
            active
              ? "bg-[var(--bg-card)] text-[var(--text-primary)] border border-[var(--border-strong)]"
              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]/60"
          }`}
        >
          {isSkillMd ? (
            <FileText className="w-3.5 h-3.5 text-amber-300 shrink-0" />
          ) : (
            <FileCode2 className="w-3.5 h-3.5 text-sky-400 shrink-0" />
          )}
          <span className="truncate">{node.name}</span>
        </button>
      );
    });

  const auditStatus = detail?.item.audit_status || "unchecked";

  return (
    <AnimatePresence>
      {slug && (
        <motion.div
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.15 }}
          onClick={onClose}
          className="fixed inset-0 z-50 bg-black/65 backdrop-blur-[2px] flex items-center justify-center p-4"
        >
          <motion.div
            initial={{ opacity: 0, scale: 0.93, y: 12 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.95, y: 8 }}
            transition={{
              delay: 0.025,
              type: "spring",
              stiffness: 380,
              damping: 25,
              mass: 0.85,
            }}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-[880px] max-h-[82vh] rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl flex flex-col overflow-hidden"
          >
            {/* Header */}
            <div className="px-6 py-4 border-b border-[var(--border-subtle)] flex items-start justify-between gap-4 shrink-0">
              <div className="min-w-0 space-y-1">
                <div className="flex items-center gap-2 flex-wrap">
                  <h2 className="text-base font-semibold text-[var(--text-primary)] truncate">
                    {detail?.item.title || slug}
                  </h2>
                  {detail && (
                    <span className="px-2.5 py-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[10px] font-medium text-[var(--text-secondary)]">
                      {sourceBadgeLabel(detail.item.source)}
                    </span>
                  )}
                  {detail && (
                    <span className="px-2.5 py-0.5 rounded-full bg-sky-500/12 border border-sky-500/30 text-[10px] text-sky-300">
                      {SKILL_CATEGORY_LABEL_MAP[detail.item.category] || detail.item.category}
                    </span>
                  )}
                  {detail && (
                    <span
                      className={`inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-[10px] border ${
                        auditStatus === "fail"
                          ? "bg-rose-500/15 border-rose-500/35 text-rose-300"
                          : auditStatus === "warn"
                            ? "bg-amber-500/15 border-amber-500/35 text-amber-300"
                            : "bg-emerald-500/12 border-emerald-500/30 text-emerald-300"
                      }`}
                    >
                      {auditStatus === "fail" || auditStatus === "warn" ? (
                        <ShieldAlert className="w-3 h-3" />
                      ) : (
                        <ShieldCheck className="w-3 h-3" />
                      )}
                      <span>
                        {auditStatus === "fail"
                          ? "安全体检：高危告警"
                          : auditStatus === "warn"
                            ? "安全体检：存在提示"
                            : "安全体检：通过"}
                      </span>
                    </span>
                  )}
                </div>
                <p className="text-xs text-[var(--text-secondary)] line-clamp-2">
                  {detail?.item.summary || "正在读取技能元数据与目录结构..."}
                </p>
              </div>
              <button
                type="button"
                onClick={onClose}
                className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition shrink-0"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            {/* Two-Column Body */}
            <div className="flex-1 min-h-0 flex overflow-hidden">
              {/* Left File Tree Rail */}
              <aside className="w-[218px] shrink-0 border-r border-[var(--border-subtle)] bg-[var(--bg-canvas)]/60 overflow-y-auto p-2.5 space-y-1">
                <button
                  type="button"
                  onClick={() => setActiveView("overview")}
                  className={`w-full flex items-center gap-2 px-3 py-1.5 rounded-full text-xs font-medium transition ${
                    activeView === "overview"
                      ? "bg-[var(--bg-card)] text-[var(--text-primary)] border border-[var(--border-strong)]"
                      : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)]/60"
                  }`}
                >
                  <Info className="w-3.5 h-3.5 shrink-0" />
                  <span>简介</span>
                </button>
                <div className="my-1.5 border-t border-[var(--border-subtle)]" />
                {loading ? (
                  <div className="px-3 py-4 text-[11px] text-[var(--text-muted)] flex items-center gap-2">
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    <span>加载目录...</span>
                  </div>
                ) : detail?.item.installed ? (
                  renderTree(detail?.file_tree ?? [], 0)
                ) : (
                  <div className="px-3 py-3 text-[11px] text-[var(--text-muted)] leading-relaxed">
                    当前技能未安装到本地，点击右下角「重新安装」即可部署完整目录包。
                  </div>
                )}
              </aside>

              {/* Right Content Area */}
              <div className="flex-1 min-w-0 overflow-y-auto p-5">
                {loading || !detail ? (
                  <div className="h-full flex items-center justify-center text-xs text-[var(--text-muted)] gap-2">
                    <Loader2 className="w-4 h-4 animate-spin" />
                    <span>加载技能详情中...</span>
                  </div>
                ) : activeView === "overview" ? (
                  <div className="space-y-5 text-xs">
                    {/* Detailed Description */}
                    <p className="text-[13px] leading-relaxed text-[var(--text-primary)]/90 whitespace-pre-wrap">
                      {detail.item.summary}
                    </p>

                    {/* Pre-Install Static Security Audit Card */}
                    <div
                      className={`p-3.5 rounded-xl border flex items-start justify-between gap-3 ${
                        auditStatus === "fail"
                          ? "bg-rose-500/10 border-rose-500/35 text-rose-200"
                          : auditStatus === "warn"
                            ? "bg-amber-500/10 border-amber-500/35 text-amber-200"
                            : "bg-emerald-500/8 border-emerald-500/25 text-emerald-200"
                      }`}
                    >
                      <div className="space-y-1 min-w-0">
                        <div className="font-medium flex items-center gap-1.5">
                          {auditStatus === "fail" || auditStatus === "warn" ? (
                            <ShieldAlert className="w-3.5 h-3.5 shrink-0" />
                          ) : (
                            <ShieldCheck className="w-3.5 h-3.5 shrink-0" />
                          )}
                          <span>静态安全体检结果</span>
                        </div>
                        <div className="text-[11px] opacity-90 leading-relaxed">
                          {detail.item.audit_summary ||
                            "未发现未声明的敏感目录访问、可疑外联或混淆命令执行。"}
                        </div>
                      </div>
                      {detail.item.installed && (
                        <button
                          type="button"
                          disabled={auditing}
                          onClick={() => void handleRunAudit(detail.item)}
                          className="px-2.5 py-1 rounded-full bg-black/25 hover:bg-black/40 border border-white/15 text-[10px] shrink-0 transition"
                        >
                          {auditing ? "体检中..." : "重新体检"}
                        </button>
                      )}
                    </div>

                    {/* Metadata Grid */}
                    <div className="grid grid-cols-2 gap-x-8 gap-y-3 py-3.5 border-y border-[var(--border-subtle)]">
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-[var(--text-muted)]">作者</span>
                        <span className="text-[var(--text-primary)] font-medium truncate">
                          {detail.item.author}
                        </span>
                      </div>
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-[var(--text-muted)]">协议</span>
                        <span className="text-[var(--text-primary)] font-mono">
                          {detail.item.license}
                        </span>
                      </div>
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-[var(--text-muted)]">版本</span>
                        <span className="text-[var(--text-primary)] font-mono">
                          {detail.item.version}
                        </span>
                      </div>
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-[var(--text-muted)]">手动唤起</span>
                        <span className="px-2.5 py-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] font-mono text-[11px] text-sky-300">
                          /{detail.item.slug}
                        </span>
                      </div>
                    </div>

                    {/* Runtime Environment & Dependency Tool Probes */}
                    <div className="space-y-2">
                      <div className="text-[11px] font-medium text-[var(--text-muted)]">
                        运行环境与依赖工具探测
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5">
                        {detail.item.os_support.map((os) => (
                          <span
                            key={os}
                            className="px-2.5 py-0.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] font-mono text-[var(--text-secondary)]"
                          >
                            {os}
                          </span>
                        ))}
                        {detail.item.requires_bins.map((bin) => {
                          const missing = detail.item.missing_bins.includes(bin);
                          return (
                            <span
                              key={bin}
                              className={`inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full text-[11px] font-mono border ${
                                missing
                                  ? "bg-amber-500/12 border-amber-500/35 text-amber-300"
                                  : "bg-emerald-500/12 border-emerald-500/35 text-emerald-300"
                              }`}
                            >
                              <Terminal className="w-3 h-3" />
                              <span>{bin}</span>
                              <span>{missing ? "缺失" : "就绪"}</span>
                            </span>
                          );
                        })}
                        {detail.item.offline_ready && (
                          <span className="px-2.5 py-0.5 rounded-full bg-emerald-500/10 border border-emerald-500/30 text-[11px] text-emerald-300">
                            离线单兵就绪
                          </span>
                        )}
                      </div>
                    </div>

                    {/* Clickable Example Task Bubbles */}
                    {detail.item.examples.length > 0 && (
                      <div className="space-y-2">
                        <div className="text-[11px] font-medium text-[var(--text-muted)]">
                          示例任务（点击一键填充至对话输入框）
                        </div>
                        <div className="flex flex-col items-end gap-2">
                          {detail.item.examples.map((ex, i) => (
                            <button
                              key={i}
                              type="button"
                              onClick={() => {
                                onInjectSkill(
                                  `@[skill:${detail.item.slug}|${detail.item.title}] ${ex}`,
                                );
                                onClose();
                              }}
                              className="max-w-[92%] text-left px-4 py-2.5 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-xs text-[var(--text-primary)] leading-relaxed transition"
                            >
                              {ex}
                            </button>
                          ))}
                        </div>
                      </div>
                    )}
                  </div>
                ) : (
                  /* File Source Preview */
                  <div className="space-y-3 h-full flex flex-col">
                    <div className="flex flex-wrap items-center justify-between gap-2 pb-2.5 border-b border-[var(--border-subtle)]">
                      <span className="text-xs font-mono text-[var(--text-primary)]">
                        {activeView}
                        {fileContent && (
                          <span className="ml-2 text-[10px] text-[var(--text-muted)]">
                            {fileContent.size_bytes} B
                          </span>
                        )}
                      </span>
                      <div className="flex items-center gap-1.5">
                        {activeView.toUpperCase().endsWith("SKILL.MD") && (
                          <button
                            type="button"
                            onClick={() => {
                              onTriggerOpt(detail.item.slug);
                              onClose();
                            }}
                            className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/35 text-[11px] text-amber-200 transition"
                          >
                            <Wand2 className="w-3 h-3" />
                            <span>SkillOpt 优化此技能</span>
                          </button>
                        )}
                        <button
                          type="button"
                          onClick={() => void handleCopySource()}
                          className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)] transition"
                        >
                          {copiedCode ? (
                            <Check className="w-3 h-3 text-emerald-400" />
                          ) : (
                            <Copy className="w-3 h-3" />
                          )}
                          <span>{copiedCode ? "已复制" : "复制源码"}</span>
                        </button>
                      </div>
                    </div>
                    {loadingFile ? (
                      <div className="py-10 text-center text-xs text-[var(--text-muted)]">
                        加载文件内容中...
                      </div>
                    ) : (
                      <pre className="flex-1 overflow-auto p-3.5 rounded-xl bg-[#111113] border border-[var(--border-subtle)] font-mono text-[11px] leading-relaxed text-zinc-200 whitespace-pre-wrap">
                        {fileContent?.content || ""}
                      </pre>
                    )}
                  </div>
                )}
              </div>
            </div>

            {/* Footer (Figure 3 Spec: Left 启用 Capsule Switch + Right 卸载 & 注入) */}
            <div className="px-6 py-3.5 border-t border-[var(--border-subtle)] bg-[var(--bg-canvas)]/70 flex flex-wrap items-center justify-between gap-3 shrink-0">
              {detail?.item.installed ? (
                <div className="flex items-center gap-2.5">
                  <CapsuleSwitch
                    checked={detail.item.enabled}
                    disabled={busyAction}
                    onChange={() => void handleToggleEnabled(detail.item)}
                    ariaLabel="启用技能开关"
                  />
                  <div className="leading-tight">
                    <div className="text-xs font-medium text-[var(--text-primary)]">
                      {detail.item.enabled ? "已启用" : "已停用"}
                    </div>
                    <div className="text-[10px] text-[var(--text-muted)]">
                      停用后对全队任务隐藏
                    </div>
                  </div>
                </div>
              ) : (
                <span className="text-[11px] text-[var(--text-muted)]">
                  当前未安装，安装后即可在对话与子智能体中调用
                </span>
              )}

              {detail && (
                <div className="flex items-center gap-2 shrink-0">
                  {detail.item.installed ? (
                    <>
                      <button
                        type="button"
                        disabled={busyAction}
                        onClick={() => void handleUninstall(detail.item)}
                        className={`inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full border text-xs transition disabled:opacity-50 ${
                          confirmUninstall
                            ? "bg-rose-500/20 border-rose-500/50 text-rose-200 font-medium"
                            : "bg-[var(--bg-card)] hover:bg-rose-500/15 border-[var(--border-subtle)] hover:border-rose-500/35 text-[var(--text-secondary)] hover:text-rose-300"
                        }`}
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                        <span>{confirmUninstall ? "确认卸载？" : "卸载"}</span>
                      </button>

                      {detail.item.enabled && (
                        <button
                          type="button"
                          onClick={() => {
                            onInjectSkill(
                              `@[skill:${detail.item.slug}|${detail.item.title}] `,
                            );
                            onClose();
                          }}
                          className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium hover:opacity-90 transition"
                        >
                          <Sparkles className="w-3.5 h-3.5" />
                          <span>注入到当前会话</span>
                        </button>
                      )}
                    </>
                  ) : (
                    <button
                      type="button"
                      disabled={busyAction}
                      onClick={() => void handleReinstall(detail.item)}
                      className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium hover:opacity-90 disabled:opacity-50 transition"
                    >
                      <Download className="w-3.5 h-3.5" />
                      <span>{busyAction ? "安装中..." : "重新安装"}</span>
                    </button>
                  )}
                </div>
              )}
            </div>
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>
  );
};
