import React, { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { Check, Cookie, ShieldCheck, Upload, X } from "lucide-react";
import { hackerBrowserImportCookiesRaw } from "../api/bridge";
import type { BrowserImportResultDto } from "../types/handler";

interface BrowserImportModalProps {
  open: boolean;
  currentUrl?: string;
  onClose: () => void;
  onImported?: (result: BrowserImportResultDto) => void;
  onStatusToast: (msg: string) => void;
}

export const BrowserImportModal: React.FC<BrowserImportModalProps> = ({
  open,
  currentUrl,
  onClose,
  onImported,
  onStatusToast,
}) => {
  const [rawCookiesText, setRawCookiesText] = useState("");
  const [importingRaw, setImportingRaw] = useState(false);
  const [importedCount, setImportedCount] = useState<number | null>(null);

  useEffect(() => {
    if (open) {
      setImportedCount(null);
    }
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;

  const handleImportRaw = async () => {
    if (!rawCookiesText.trim()) {
      onStatusToast("请粘贴 JSON、Netscape cookies.txt 或 Cookie 请求头");
      return;
    }
    setImportingRaw(true);
    try {
      const count = await hackerBrowserImportCookiesRaw(rawCookiesText, currentUrl);
      setImportedCount(count);
      onStatusToast(`已写入 ${count} 条 Cookie 至内置 Chromium 隔离会话`);
      onImported?.({
        ok: true,
        imported_history: 0,
        imported_bookmarks: 0,
        imported_cookies: count,
        imported_extensions: 0,
        imported_passwords: 0,
        warnings: [],
        message: `已成功导入 ${count} 条 Cookie`,
      });
      setRawCookiesText("");
    } catch (e) {
      onStatusToast(`Cookie 导入失败: ${String(e)}`);
    } finally {
      setImportingRaw(false);
    }
  };

  return createPortal(
    <div
      className="fixed inset-0 z-[120] bg-black/65 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={onClose}
    >
      <div
        className="w-full max-w-[500px] rounded-2xl bg-[#1c1d20] border border-white/10 shadow-2xl overflow-hidden text-[var(--text-primary)]"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="px-5 pt-5 pb-3 flex items-start justify-between gap-3">
          <div>
            <h3 className="text-[16px] font-semibold text-white flex items-center gap-2">
              <Cookie className="w-4 h-4 text-emerald-400" />
              导入 Cookie 与登录态
            </h3>
            <p className="text-xs text-neutral-400 mt-0.5">
              支持 Cookie-Editor JSON、Netscape cookies.txt 文件或原始 Cookie 请求头
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="w-7 h-7 rounded-full hover:bg-white/10 flex items-center justify-center text-neutral-400 hover:text-white transition"
            title="关闭"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="px-5 pb-5 space-y-3.5">
          <div className="rounded-xl bg-[#16171a] border border-white/8 p-3 flex items-start gap-2.5 text-[11px] text-neutral-400 leading-relaxed">
            <ShieldCheck className="w-4 h-4 text-emerald-400 shrink-0 mt-0.5" />
            <span>
              隐私合规模式：Handler 仅接受你主动选择的 Cookie 文件或粘贴内容，绝不主动读取本机 Chrome / Edge 等外部浏览器的受保护数据库。导入的 Cookie 仅保存在当前 Handler 隔离 Profile 中。
            </span>
          </div>

          <div className="space-y-2">
            <textarea
              value={rawCookiesText}
              onChange={(e) => setRawCookiesText(e.target.value)}
              rows={6}
              placeholder='粘贴 Cookie-Editor 导出的 JSON 数组、Netscape cookies.txt 或 "SESSION=xxx; token=yyy"...'
              className="w-full rounded-xl bg-[#111214] border border-white/10 p-3 text-[11px] font-mono text-neutral-200 outline-none focus:border-emerald-500/60"
            />
            <div className="flex items-center justify-between gap-2">
              <label className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-white/8 hover:bg-white/14 text-neutral-200 text-xs cursor-pointer transition">
                <Upload className="w-3.5 h-3.5 text-emerald-400" />
                <span>选择 .json / .txt 文件</span>
                <input
                  type="file"
                  accept=".json,.txt"
                  className="hidden"
                  onChange={(e) => {
                    const file = e.target.files?.[0];
                    if (!file) return;
                    void file.text().then((txt) => setRawCookiesText(txt));
                  }}
                />
              </label>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  onClick={onClose}
                  className="px-4 py-1.5 rounded-full bg-white/8 hover:bg-white/14 text-xs text-neutral-200 transition"
                >
                  关闭
                </button>
                <button
                  type="button"
                  disabled={importingRaw || !rawCookiesText.trim()}
                  onClick={() => void handleImportRaw()}
                  className="px-4 py-1.5 rounded-full bg-emerald-500 hover:bg-emerald-400 text-neutral-950 font-medium text-xs transition disabled:opacity-40"
                >
                  {importingRaw ? "写入中..." : "写入内置浏览器"}
                </button>
              </div>
            </div>
          </div>

          {importedCount !== null && (
            <div className="rounded-xl bg-emerald-500/10 border border-emerald-500/30 p-3 flex items-center gap-2 text-xs text-emerald-300">
              <Check className="w-4 h-4 shrink-0" />
              <span>已成功写入 {importedCount} 条 Cookie，刷新或访问目标站点即刻生效。</span>
            </div>
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
};
