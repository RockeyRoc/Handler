import React, { useEffect, useState } from "react";
import {
  ArrowLeft,
  ArrowRight,
  ChevronRight,
  Download,
  ExternalLink,
  Search,
  Trash2,
} from "lucide-react";
import {
  hackerBrowserClearDownloads,
  hackerBrowserDeleteDownloadItem,
  hackerBrowserListDownloads,
  openLocalPath,
} from "../api/bridge";
import type { BrowserDownloadEntryDto } from "../types/handler";

interface BrowserDownloadsViewProps {
  onBack: () => void;
  onStatusToast: (msg: string) => void;
}

/**
 * Full-page Downloads History Manager modeled after Codex/Chromium Figure 4:
 * Breadcrumb (← → 浏览器 > 下载历史记录), search pill, "全部历史记录" + "清除全部", empty state.
 */
export const BrowserDownloadsView: React.FC<BrowserDownloadsViewProps> = ({
  onBack,
  onStatusToast,
}) => {
  const [items, setItems] = useState<BrowserDownloadEntryDto[]>([]);
  const [query, setQuery] = useState("");
  const [loading, setLoading] = useState(true);

  const load = async () => {
    setLoading(true);
    try {
      const list = await hackerBrowserListDownloads(200);
      setItems(list);
    } catch {
      setItems([]);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void load();
  }, []);

  const filtered = query.trim()
    ? items.filter(
        (d) =>
          d.filename.toLowerCase().includes(query.toLowerCase()) ||
          d.url.toLowerCase().includes(query.toLowerCase()) ||
          d.path.toLowerCase().includes(query.toLowerCase()),
      )
    : items;

  const handleClearAll = async () => {
    await hackerBrowserClearDownloads();
    setItems([]);
    onStatusToast("已清除全部下载历史记录");
  };

  const handleDelete = async (id: string) => {
    const next = await hackerBrowserDeleteDownloadItem(id);
    setItems(next);
  };

  return (
    <div className="h-full w-full flex flex-col bg-[#141517] text-[var(--text-primary)] overflow-y-auto">
      {/* Top Breadcrumb Bar (Figure 4) */}
      <div className="px-5 py-3 flex items-center gap-2 text-xs text-neutral-400 shrink-0">
        <button
          type="button"
          onClick={onBack}
          className="w-7 h-7 rounded-full hover:bg-white/10 flex items-center justify-center text-neutral-300 hover:text-white transition"
          title="返回浏览器"
        >
          <ArrowLeft className="w-4 h-4" />
        </button>
        <button
          type="button"
          disabled
          className="w-7 h-7 rounded-full flex items-center justify-center text-neutral-600 cursor-default"
        >
          <ArrowRight className="w-4 h-4" />
        </button>
        <button
          type="button"
          onClick={onBack}
          className="hover:text-white transition"
        >
          浏览器
        </button>
        <ChevronRight className="w-3.5 h-3.5 text-neutral-600" />
        <span className="text-white font-medium">下载历史记录</span>
      </div>

      {/* Centered Content Container (Figure 4 exact spacing) */}
      <div className="w-full max-w-3xl mx-auto px-6 pt-4 pb-12 space-y-6 flex-1 flex flex-col">
        <h2 className="text-2xl font-semibold text-white tracking-tight">下载历史记录</h2>

        {/* Full-width Search Bar */}
        <div className="flex items-center gap-2.5 h-10 px-4 rounded-full bg-[#1d1e22] border border-white/10 focus-within:border-white/25 transition">
          <Search className="w-4 h-4 text-neutral-500 shrink-0" />
          <input
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="搜索下载历史记录"
            className="flex-1 bg-transparent text-xs text-white placeholder:text-neutral-500 outline-none"
          />
        </div>

        {/* Section Header + Clear All */}
        <div className="space-y-3 flex-1 flex flex-col">
          <div className="flex items-center justify-between pb-2.5 border-b border-white/[0.08]">
            <span className="text-xs font-semibold text-neutral-200">全部历史记录</span>
            <button
              type="button"
              disabled={items.length === 0}
              onClick={() => void handleClearAll()}
              className="px-3.5 py-1 rounded-full bg-white/[0.08] hover:bg-white/[0.14] text-xs text-neutral-200 disabled:opacity-40 transition"
            >
              清除全部
            </button>
          </div>

          {loading ? (
            <div className="flex-1 flex items-center justify-center py-16 text-xs text-neutral-500">
              正在加载下载记录...
            </div>
          ) : filtered.length === 0 ? (
            <div className="flex-1 flex flex-col items-center justify-center py-16 text-center space-y-2">
              <Download className="w-7 h-7 text-neutral-500 mb-1" />
              <div className="text-sm font-semibold text-white">暂无下载内容</div>
              <div className="text-xs text-neutral-500">
                从内置浏览器下载的文件将显示在此处
              </div>
            </div>
          ) : (
            <div className="space-y-2">
              {filtered.map((item) => (
                <div
                  key={item.id}
                  className="p-3.5 rounded-2xl bg-[#1b1c20] border border-white/[0.07] hover:border-white/[0.14] flex items-center justify-between gap-3 transition"
                >
                  <div className="min-w-0 flex-1 space-y-0.5">
                    <div className="flex items-center gap-2">
                      <span className="text-xs font-semibold text-white truncate">
                        {item.filename}
                      </span>
                      <span
                        className={`px-2 py-0.5 rounded-full text-[10px] font-mono ${
                          item.status === "completed"
                            ? "bg-emerald-500/15 text-emerald-300"
                            : item.status === "failed"
                              ? "bg-rose-500/15 text-rose-300"
                              : "bg-sky-500/15 text-sky-300"
                        }`}
                      >
                        {item.status === "completed"
                          ? "已完成"
                          : item.status === "failed"
                            ? "失败"
                            : "下载中"}
                      </span>
                    </div>
                    <div className="text-[11px] font-mono text-neutral-500 truncate">
                      {item.path}
                    </div>
                    <div className="text-[10px] text-neutral-600 truncate">
                      {item.url}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <button
                      type="button"
                      onClick={() =>
                        void openLocalPath(item.path).catch((e) =>
                          onStatusToast(`打开文件失败: ${String(e)}`),
                        )
                      }
                      className="px-3 py-1 rounded-full bg-white/[0.08] hover:bg-white/[0.16] text-xs text-neutral-200 flex items-center gap-1 transition"
                    >
                      <ExternalLink className="w-3 h-3" />
                      打开
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleDelete(item.id)}
                      className="p-1.5 rounded-full hover:bg-rose-500/15 text-neutral-500 hover:text-rose-300 transition"
                      title="删除记录"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
