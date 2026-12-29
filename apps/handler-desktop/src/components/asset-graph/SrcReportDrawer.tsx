import React, { useState } from "react";
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Copy,
  FileText,
  ShieldCheck,
  X,
} from "lucide-react";
import type { GeneratedSrcReportDto, VulnSeverity } from "../../types/handler";
import { SEVERITY_META } from "./graphHelpers";

interface SrcReportDrawerProps {
  report: GeneratedSrcReportDto | null;
  onClose: () => void;
  onCopied: (label: string) => void;
}

export const SrcReportDrawer: React.FC<SrcReportDrawerProps> = ({
  report,
  onClose,
  onCopied,
}) => {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [viewMode, setViewMode] = useState<"fields" | "markdown">("fields");

  if (!report) return null;

  const copyValue = async (key: string, label: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      onCopied(label);
      setTimeout(() => {
        setCopiedKey((cur) => (cur === key ? null : cur));
      }, 1600);
    } catch {
      onCopied("复制失败，请手动选中复制");
    }
  };

  const { fields } = report;
  const sevMeta =
    SEVERITY_META[(fields.severity as VulnSeverity) || "medium"] ?? SEVERITY_META.medium;

  const formRows: Array<{
    key: string;
    label: string;
    value: string;
    mono?: boolean;
    multiline?: boolean;
    badge?: React.ReactNode;
    hint?: string;
  }> = [
    {
      key: "program_name",
      label: "项目名称",
      value: fields.program_name,
    },
    {
      key: "vuln_title",
      label: "漏洞标题（厂商-功能点-漏洞类型）",
      value: fields.vuln_title,
    },
    {
      key: "vuln_domain",
      label: "漏洞域名",
      value: fields.vuln_domain,
      mono: true,
    },
    {
      key: "vuln_category",
      label: "漏洞类型（二级分类）",
      value: `${fields.vuln_category_l1} / ${fields.vuln_category_l2}`,
    },
    {
      key: "severity",
      label: "漏洞等级与评分条款依据",
      value: `${sevMeta.label} · ${fields.policy_clause_basis}`,
      badge: (
        <span className={`px-2 py-0.5 rounded-full border text-[10px] font-medium ${sevMeta.cls}`}>
          {sevMeta.label}
        </span>
      ),
    },
    {
      key: "summary",
      label: "漏洞简述（严禁 URL / Payload）",
      value: fields.summary,
      multiline: true,
      badge: report.summary_validation_passed ? (
        <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-emerald-500/15 text-emerald-300 border border-emerald-500/35 text-[10px]">
          <ShieldCheck className="w-3 h-3" />
          <span>无 URL/Payload 合规通过</span>
        </span>
      ) : (
        <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 border border-amber-500/40 text-[10px]">
          <AlertTriangle className="w-3 h-3" />
          <span>需人工核查简述</span>
        </span>
      ),
    },
    {
      key: "repro_steps",
      label: "复现步骤（导航路径 + 脱敏 HTTP 包 + SHA-256）",
      value: fields.repro_steps_markdown,
      mono: true,
      multiline: true,
    },
    {
      key: "remediation",
      label: "修复建议（根因定位 + 修复代码）",
      value: fields.remediation,
      multiline: true,
    },
  ];

  return (
    <div
      className="fixed top-9 inset-x-0 bottom-0 z-[60] flex items-center justify-end bg-black/55 backdrop-blur-xs"
      onClick={onClose}
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="h-full w-full max-w-[640px] bg-[var(--bg-popover)] border-l border-[var(--border-strong)] shadow-2xl flex flex-col overflow-hidden animate-modal-in"
      >
        {/* Header */}
        <div className="px-5 py-3.5 border-b border-[var(--border-subtle)] flex items-center justify-between gap-3 shrink-0">
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <FileText className="w-4 h-4 text-emerald-400 shrink-0" />
              <h3 className="text-sm font-semibold text-[var(--text-primary)] truncate">
                SRC 标准漏洞报告（漏洞盒子 / BILISRC 表单对齐）
              </h3>
            </div>
            <p className="text-[11px] font-mono text-[var(--text-muted)] truncate mt-0.5">
              已保存至: {report.report_path}
            </p>
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            <div className="inline-flex items-center p-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px]">
              <button
                type="button"
                onClick={() => setViewMode("fields")}
                className={`px-2.5 py-1 rounded-full transition ${
                  viewMode === "fields"
                    ? "bg-[var(--bg-pill-active)] text-[var(--text-primary)] font-medium"
                    : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                逐项复制
              </button>
              <button
                type="button"
                onClick={() => setViewMode("markdown")}
                className={`px-2.5 py-1 rounded-full transition ${
                  viewMode === "markdown"
                    ? "bg-[var(--bg-pill-active)] text-[var(--text-primary)] font-medium"
                    : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                }`}
              >
                完整 Markdown
              </button>
            </div>
            <button
              type="button"
              onClick={onClose}
              className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-pill-hover)]"
              aria-label="关闭报告抽屉"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        </div>

        {/* Summary validation warnings if any */}
        {!report.summary_validation_passed && report.summary_validation_warnings.length > 0 && (
          <div className="mx-5 mt-3 p-3 rounded-2xl bg-amber-500/12 border border-amber-500/40 text-xs text-amber-300 space-y-1">
            <div className="font-semibold flex items-center gap-1.5">
              <AlertTriangle className="w-3.5 h-3.5" />
              <span>漏洞简述合规提醒</span>
            </div>
            {report.summary_validation_warnings.map((w, idx) => (
              <div key={idx} className="text-[11px]">
                · {w}
              </div>
            ))}
          </div>
        )}

        {/* Body */}
        <div className="flex-1 overflow-y-auto p-5 space-y-3">
          {viewMode === "fields" ? (
            formRows.map((row) => {
              const isCopied = copiedKey === row.key;
              return (
                <div
                  key={row.key}
                  className="p-3.5 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 min-w-0 flex-wrap">
                      <span className="text-[11px] font-semibold text-[var(--text-secondary)]">
                        {row.label}
                      </span>
                      {row.badge}
                    </div>
                    <button
                      type="button"
                      onClick={() => void copyValue(row.key, row.label, row.value)}
                      className={`inline-flex items-center gap-1 px-2.5 py-1 rounded-full border text-[10px] shrink-0 transition ${
                        isCopied
                          ? "bg-emerald-500/15 border-emerald-500/40 text-emerald-300"
                          : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                      }`}
                    >
                      {isCopied ? (
                        <>
                          <Check className="w-3 h-3" />
                          <span>已复制</span>
                        </>
                      ) : (
                        <>
                          <Copy className="w-3 h-3" />
                          <span>一键复制</span>
                        </>
                      )}
                    </button>
                  </div>
                  {row.multiline ? (
                    <pre
                      className={`p-2.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)] whitespace-pre-wrap break-words max-h-60 overflow-y-auto leading-relaxed ${
                        row.mono ? "font-mono" : "font-sans"
                      }`}
                    >
                      {row.value}
                    </pre>
                  ) : (
                    <div
                      className={`px-3 py-1.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] break-all ${
                        row.mono ? "font-mono" : ""
                      }`}
                    >
                      {row.value}
                    </div>
                  )}
                </div>
              );
            })
          ) : (
            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <span className="text-xs font-medium text-[var(--text-secondary)]">
                  完整 SRC 标准报告（Markdown）
                </span>
                <button
                  type="button"
                  onClick={() => void copyValue("full_md", "完整 Markdown 报告", report.markdown)}
                  className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-semibold"
                >
                  {copiedKey === "full_md" ? (
                    <>
                      <CheckCircle2 className="w-3.5 h-3.5" />
                      <span>已复制全文</span>
                    </>
                  ) : (
                    <>
                      <Copy className="w-3.5 h-3.5" />
                      <span>复制全文</span>
                    </>
                  )}
                </button>
              </div>
              <pre className="p-4 rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11px] text-[var(--text-primary)] whitespace-pre-wrap break-words leading-relaxed">
                {report.markdown}
              </pre>
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="px-5 py-3 border-t border-[var(--border-subtle)] flex items-center justify-between gap-2 shrink-0 bg-[var(--bg-card)]/60">
          <span className="text-[11px] text-[var(--text-muted)]">
            支持逐字段一键复制粘贴至漏洞盒子 / BILISRC 等平台表单
          </span>
          <button
            type="button"
            onClick={() => void copyValue("footer_full", "完整 Markdown 报告", report.markdown)}
            className="inline-flex items-center gap-1.5 px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-semibold"
          >
            {copiedKey === "footer_full" ? (
              <>
                <Check className="w-3.5 h-3.5" />
                <span>已复制全文</span>
              </>
            ) : (
              <>
                <Copy className="w-3.5 h-3.5" />
                <span>复制完整报告</span>
              </>
            )}
          </button>
        </div>
      </div>
    </div>
  );
};
