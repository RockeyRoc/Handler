import React, { useEffect, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  Check,
  Copy,
  Download,
  Edit3,
  ExternalLink,
  FileText,
  FolderOpen,
  Lock,
  Pencil,
  RefreshCw,
  Save,
  Shield,
  Trash2,
  X,
} from "lucide-react";
import {
  checkForUpdates,
  downloadReleaseUpdate,
  getAboutInfo,
  openExternalUrl,
  openLocalPath,
  pickLocalDirectory,
  readAboutFile,
  saveAboutFile,
  updateAboutPaths,
  updateUpdaterSettings,
} from "../api/bridge";
import type {
  AboutInfoDto,
  UpdateCheckResultDto,
  UpdateDownloadProgressEvent,
  UpdaterSettingsDto,
} from "../types/handler";
import { HandlerLogo } from "./BrandIcons";
import { CapsuleSelect } from "./CapsuleSelect";
import { CapsuleSwitch } from "./CapsuleSwitch";

interface AboutViewProps {
  egressLocked: boolean;
  downloadProgress: UpdateDownloadProgressEvent | null;
  onStatusToast: (msg: string) => void;
}

const APACHE_LICENSE_SUMMARY = `Apache License
Version 2.0, January 2004
http://www.apache.org/licenses/

TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

1. Definitions.
"License" shall mean the terms and conditions for use, reproduction, and distribution as defined by Sections 1 through 9 of this document.

2. Grant of Copyright License.
Subject to the terms and conditions of this License, each Contributor hereby grants to You a perpetual, worldwide, non-exclusive, no-charge, royalty-free, irrevocable copyright license to reproduce, prepare Derivative Works of, publicly display, publicly perform, sublicense, and distribute the Work and such Derivative Works in Source or Object form.

3. Grant of Patent License.
4. Redistribution.
7. Disclaimer of Warranty.
8. Limitation of Liability.

Note: Optional AGPL-3.0 external skill packs (such as CyberStrike) are never compiled into Handler's Apache-2.0 source tree; users may synchronize them at runtime into ~/.handler/skills/.`;

export const AboutView: React.FC<AboutViewProps> = ({
  egressLocked,
  downloadProgress,
  onStatusToast,
}) => {
  const [info, setInfo] = useState<AboutInfoDto | null>(null);
  const [updater, setUpdater] = useState<UpdaterSettingsDto>({
    auto_check: true,
    check_interval_minutes: 360,
    channel: "stable",
    auto_download: false,
    mirror_prefix: "",
  });
  const [checking, setChecking] = useState(false);
  const [downloading, setDownloading] = useState(false);
  const [checkResult, setCheckResult] = useState<UpdateCheckResultDto | null>(null);
  const [changelogOpen, setChangelogOpen] = useState(false);
  const [licenseOpen, setLicenseOpen] = useState(false);
  const [copiedField, setCopiedField] = useState<string | null>(null);

  // Edit config/log file modal + edit path modal
  const [editingFile, setEditingFile] = useState<{
    kind: "config" | "log";
    label: string;
    path: string;
    content: string;
  } | null>(null);
  const [savingFile, setSavingFile] = useState(false);
  const [editingPathRow, setEditingPathRow] = useState<{
    field: "config_dir" | "config_path" | "log_file_path";
    label: string;
    value: string;
  } | null>(null);

  const handleOpenFileEditor = async (kind: "config" | "log", label: string) => {
    try {
      const [filePath, content] = await readAboutFile(kind);
      setEditingFile({ kind, label, path: filePath, content });
    } catch (e) {
      onStatusToast(`读取 ${label} 失败: ${String(e)}`);
    }
  };

  const handleSaveEditedFile = async () => {
    if (!editingFile) return;
    setSavingFile(true);
    try {
      const savedPath = await saveAboutFile(editingFile.kind, editingFile.content);
      setEditingFile(null);
      onStatusToast(`已保存并热加载 ${savedPath}`);
    } catch (e) {
      onStatusToast(`保存失败: ${String(e)}`);
    } finally {
      setSavingFile(false);
    }
  };

  const handleSavePathOverride = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editingPathRow || !editingPathRow.value.trim()) return;
    try {
      const updated = await updateAboutPaths({
        configDir:
          editingPathRow.field === "config_dir" ? editingPathRow.value.trim() : null,
        configPath:
          editingPathRow.field === "config_path" ? editingPathRow.value.trim() : null,
        logFilePath:
          editingPathRow.field === "log_file_path" ? editingPathRow.value.trim() : null,
      });
      setInfo(updated);
      setEditingPathRow(null);
      onStatusToast(`已更新${editingPathRow.label}路径`);
    } catch (err) {
      onStatusToast(`修改路径失败: ${String(err)}`);
    }
  };

  useEffect(() => {
    void getAboutInfo()
      .then((res) => {
        setInfo(res);
        setUpdater(res.updater_settings);
      })
      .catch((e) => onStatusToast(`读取关于信息失败: ${String(e)}`));
  }, [onStatusToast]);

  const handleSaveUpdater = async (next: UpdaterSettingsDto) => {
    setUpdater(next);
    try {
      const saved = await updateUpdaterSettings(next);
      setUpdater(saved);
      onStatusToast("更新策略已保存");
    } catch (e) {
      onStatusToast(`保存更新设置失败: ${String(e)}`);
    }
  };

  const handleCheckUpdates = async () => {
    if (egressLocked) {
      setCheckResult({
        status: "skipped_offline",
        skipped_offline: true,
        current_version: info?.version ?? "0.9.0",
        latest_version: null,
        release_notes: null,
        download_url: null,
        asset_name: null,
        html_url: null,
        message: "断网锁已开启，已静默跳过在线版本检查（零网络请求）。",
      });
      return;
    }
    setChecking(true);
    try {
      const res = await checkForUpdates();
      setCheckResult(res);
      if (res.status === "update_available") {
        onStatusToast(`发现新版本 ${res.latest_version}`);
        if (updater.auto_download && res.download_url && res.asset_name && res.latest_version) {
          void handleDownload(res.download_url, res.asset_name, res.latest_version);
        }
      } else if (!res.skipped_offline && res.status === "up_to_date") {
        onStatusToast(res.message);
      }
    } catch (e) {
      onStatusToast(`检查更新失败: ${String(e)}`);
    } finally {
      setChecking(false);
    }
  };

  const handleDownload = async (url: string, assetName: string, version: string) => {
    setDownloading(true);
    try {
      const savedPath = await downloadReleaseUpdate(url, assetName, version);
      onStatusToast(`更新包已下载至 ${savedPath}`);
    } catch (e) {
      onStatusToast(`下载更新失败: ${String(e)}`);
    } finally {
      setDownloading(false);
    }
  };

  const copyText = async (label: string, value: string) => {
    try {
      await navigator.clipboard.writeText(value);
      setCopiedField(label);
      onStatusToast(`已复制 ${label}`);
      window.setTimeout(() => setCopiedField(null), 1800);
    } catch (e) {
      onStatusToast(`复制失败: ${String(e)}`);
    }
  };

  return (
    <div className="space-y-4 text-xs">
      <h2 className="text-lg font-semibold text-[var(--text-primary)]">
        关于 Handler 与版本更新
      </h2>

      {/* Version & Release Card */}
      <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-3">
            <HandlerLogo size={36} />
            <div>
              <div className="flex items-center gap-2">
                <span className="text-base font-semibold text-[var(--text-primary)]">
                  Handler
                </span>
                <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11px] text-emerald-300">
                  v{info?.version ?? "0.9.16"}
                </span>
                <span className="px-2 py-0.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[10px] text-[var(--text-secondary)]">
                  {info?.license ?? "Apache-2.0"}
                </span>
              </div>
              <div className="text-[11px] text-[var(--text-secondary)] mt-0.5">
                自主攻防编排引擎 · 版本化科研图谱工作台 · 安全第二大脑
              </div>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => setChangelogOpen(true)}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)] transition"
            >
              <FileText className="w-3.5 h-3.5" />
              <span>更新内容</span>
            </button>
            <button
              type="button"
              onClick={() =>
                void openExternalUrl(
                  info?.releases_url ?? "https://github.com/RockeyRoc/Handler/releases",
                )
              }
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)] transition"
            >
              <ExternalLink className="w-3.5 h-3.5" />
              <span>GitHub 发布页</span>
            </button>
            <button
              type="button"
              disabled={checking}
              onClick={() => void handleCheckUpdates()}
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium disabled:opacity-45 transition"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${checking ? "animate-spin" : ""}`} />
              <span>{checking ? "检查中..." : "检查更新"}</span>
            </button>
          </div>
        </div>

        {egressLocked && (
          <div className="flex items-center gap-2 px-3 py-2 rounded-xl bg-emerald-500/10 border border-emerald-500/30 text-[11px] text-emerald-300">
            <Lock className="w-3.5 h-3.5 shrink-0" />
            <span>
              当前已开启「断网锁」：自动检查更新将静默跳过，绝不发起外连或弹出网络报错。
            </span>
          </div>
        )}

        {checkResult && (
          <div
            className={`p-3 rounded-xl border space-y-2 ${
              checkResult.status === "update_available"
                ? "bg-sky-500/10 border-sky-500/35 text-sky-200"
                : checkResult.skipped_offline
                  ? "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-secondary)]"
                  : checkResult.status === "error"
                    ? "bg-amber-500/10 border-amber-500/35 text-amber-200"
                    : "bg-emerald-500/10 border-emerald-500/35 text-emerald-300"
            }`}
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="font-medium">{checkResult.message}</span>
              {checkResult.status === "update_available" &&
                checkResult.download_url &&
                checkResult.asset_name && (
                  <button
                    type="button"
                    disabled={downloading}
                    onClick={() =>
                      void handleDownload(
                        checkResult.download_url!,
                        checkResult.asset_name!,
                        checkResult.latest_version ?? "latest",
                      )
                    }
                    className="inline-flex items-center gap-1.5 px-3 py-1 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[11px] font-medium"
                  >
                    <Download className="w-3 h-3" />
                    <span>{downloading ? "下载中..." : "立即下载更新"}</span>
                  </button>
                )}
            </div>
            {checkResult.release_notes && (
              <div className="text-[11px] opacity-85 whitespace-pre-wrap">
                {checkResult.release_notes}
              </div>
            )}
          </div>
        )}

        {downloadProgress && downloadProgress.status === "downloading" && (
          <div className="p-3 rounded-xl bg-[var(--bg-canvas)] border border-sky-500/35 space-y-1.5">
            <div className="flex items-center justify-between text-[11px] font-mono text-sky-300">
              <span>正在下载 v{downloadProgress.version}...</span>
              <span>{downloadProgress.percent}%</span>
            </div>
            <div className="h-1.5 rounded-full bg-[var(--bg-card)] overflow-hidden">
              <div
                className="h-full bg-sky-400 rounded-full transition-all"
                style={{ width: `${downloadProgress.percent}%` }}
              />
            </div>
          </div>
        )}

        {/* Updater Policy Grid */}
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1 border-t border-[var(--border-subtle)]">
          <div className="flex items-center justify-between px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)]">
            <span className="text-[var(--text-primary)]">自动检查更新</span>
            <CapsuleSwitch
              checked={updater.auto_check}
              onChange={() =>
                void handleSaveUpdater({ ...updater, auto_check: !updater.auto_check })
              }
              ariaLabel="自动检查更新"
            />
          </div>

          <div className="flex items-center justify-between px-3.5 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)]">
            <span className="text-[var(--text-primary)]">自动下载更新包</span>
            <CapsuleSwitch
              checked={updater.auto_download}
              onChange={() =>
                void handleSaveUpdater({
                  ...updater,
                  auto_download: !updater.auto_download,
                })
              }
              ariaLabel="自动下载更新包"
            />
          </div>

          <div className="space-y-1">
            <span className="text-[11px] text-[var(--text-secondary)] block">
              检查间隔
            </span>
            <CapsuleSelect
              value={String(updater.check_interval_minutes)}
              onChange={(val) =>
                void handleSaveUpdater({
                  ...updater,
                  check_interval_minutes: Number(val) || 360,
                })
              }
              options={[
                { value: "30", label: "每 30 分钟" },
                { value: "60", label: "每 1 小时" },
                { value: "360", label: "每 6 小时" },
                { value: "1440", label: "每 24 小时" },
              ]}
              className="w-full bg-[var(--bg-canvas)]"
            />
          </div>

          <div className="space-y-1">
            <span className="text-[11px] text-[var(--text-secondary)] block">
              更新渠道
            </span>
            <CapsuleSelect
              value={updater.channel}
              onChange={(val) =>
                void handleSaveUpdater({
                  ...updater,
                  channel: val === "prerelease" ? "prerelease" : "stable",
                })
              }
              options={[
                { value: "stable", label: "稳定版 (Stable)" },
                { value: "prerelease", label: "尝鲜版 (Prerelease)" },
              ]}
              className="w-full bg-[var(--bg-canvas)]"
            />
          </div>

          <div className="sm:col-span-2 space-y-1">
            <span className="text-[11px] text-[var(--text-secondary)] block">
              自定义下载镜像前缀（可选，留空直连 GitHub Releases）
            </span>
            <div className="flex gap-2">
              <input
                value={updater.mirror_prefix}
                onChange={(e) =>
                  setUpdater({ ...updater, mirror_prefix: e.target.value })
                }
                placeholder="例如 https://ghfast.top/"
                className="flex-1 px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none"
              />
              <button
                type="button"
                onClick={() => void handleSaveUpdater(updater)}
                className="px-4 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[var(--text-primary)]"
              >
                保存镜像源
              </button>
            </div>
          </div>
        </div>
      </div>

      {/* Environment & Diagnostics */}
      <div className="p-4 rounded-2xl bg-[var(--bg-card)] border border-[var(--border-subtle)] space-y-2.5">
        <div className="font-semibold text-[var(--text-primary)] flex items-center gap-1.5">
          <Shield className="w-4 h-4 text-sky-400" /> 环境路径、本地网关与开源许可
        </div>

        {[
          {
            label: "配置目录",
            value: info?.config_dir ?? "~/.handler",
            canOpen: true,
            pathField: "config_dir" as const,
            editKind: null as "config" | "log" | null,
          },
          {
            label: "主配置文件",
            value: info?.config_path ?? "handler.toml",
            canOpen: true,
            pathField: "config_path" as const,
            editKind: "config" as const,
          },
          {
            label: "运行日志文件",
            value: info?.log_file_path ?? "%LOCALAPPDATA%\\Handler\\logs\\app.log",
            canOpen: true,
            pathField: "log_file_path" as const,
            editKind: "log" as const,
          },
          {
            label: "本地网关地址",
            value: info?.gateway_url ?? "http://127.0.0.1:6520",
            canOpen: false,
            pathField: null,
            editKind: null as "config" | "log" | null,
          },
        ].map((row) => (
          <div
            key={row.label}
            className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)]"
          >
            <div className="min-w-0 flex-1">
              <div className="text-[11px] text-[var(--text-muted)]">{row.label}</div>
              <div className="font-mono text-[11px] text-[var(--text-primary)] truncate">
                {row.value}
              </div>
            </div>
            <div className="flex flex-wrap items-center gap-1.5 shrink-0">
              {row.editKind && (
                <button
                  type="button"
                  onClick={() => void handleOpenFileEditor(row.editKind!, row.label)}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-sky-300 hover:text-sky-200 transition"
                >
                  <Edit3 className="w-3 h-3" />
                  <span>编辑</span>
                </button>
              )}
              {row.pathField && (
                <button
                  type="button"
                  onClick={async () => {
                    if (row.pathField === "config_dir") {
                      const picked = await pickLocalDirectory("host_local", row.value);
                      if (picked) {
                        const updated = await updateAboutPaths({ configDir: picked });
                        setInfo(updated);
                        onStatusToast(`已更新配置目录为 ${picked}`);
                      }
                    } else {
                      setEditingPathRow({
                        field: row.pathField!,
                        label: row.label,
                        value: row.value,
                      });
                    }
                  }}
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
                >
                  <Pencil className="w-3 h-3" />
                  <span>修改路径</span>
                </button>
              )}
              <button
                type="button"
                onClick={() => void copyText(row.label, row.value)}
                className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              >
                {copiedField === row.label ? (
                  <Check className="w-3 h-3 text-emerald-400" />
                ) : (
                  <Copy className="w-3 h-3" />
                )}
                <span>复制</span>
              </button>
              {row.canOpen && (
                <button
                  type="button"
                  onClick={() =>
                    void openLocalPath(row.value).catch((e) =>
                      onStatusToast(`打开路径失败: ${String(e)}`),
                    )
                  }
                  className="inline-flex items-center gap-1 px-2.5 py-1 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                >
                  <FolderOpen className="w-3 h-3" />
                  <span>打开</span>
                </button>
              )}
            </div>
          </div>
        ))}

        <div className="flex flex-wrap items-center gap-2 pt-1">
          <button
            type="button"
            onClick={() => setLicenseOpen(true)}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)]"
          >
            <FileText className="w-3.5 h-3.5" />
            <span>查看开源许可 (Apache-2.0)</span>
          </button>
          <button
            type="button"
            onClick={() =>
              void openExternalUrl(
                info?.repo_url ?? "https://github.com/RockeyRoc/Handler",
              )
            }
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)]"
          >
            <ExternalLink className="w-3.5 h-3.5" />
            <span>GitHub 仓库</span>
          </button>
          <button
            type="button"
            onClick={() =>
              void openExternalUrl(
                info?.issues_url ?? "https://github.com/RockeyRoc/Handler/issues",
              )
            }
            className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-primary)]"
          >
            <ExternalLink className="w-3.5 h-3.5" />
            <span>反馈问题 (Issues)</span>
          </button>
        </div>
      </div>

      {/* Inline Config / Log File Editor Modal */}
      <AnimatePresence>
        {editingFile && (
          <div className="fixed inset-0 z-50 bg-black/65 flex items-center justify-center p-4">
            <motion.div
              initial={{ opacity: 0, scale: 0.93, y: 10 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.95 }}
              transition={{ type: "spring", stiffness: 380, damping: 25 }}
              className="w-full max-w-3xl h-[76vh] rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl flex flex-col overflow-hidden"
            >
              <div className="px-4 py-3 border-b border-[var(--border-subtle)] flex items-center justify-between gap-2">
                <div className="min-w-0">
                  <div className="text-xs font-semibold text-[var(--text-primary)]">
                    编辑 {editingFile.label}
                  </div>
                  <div className="text-[10px] font-mono text-[var(--text-muted)] truncate">
                    {editingFile.path}
                  </div>
                </div>
                <div className="flex items-center gap-1.5 shrink-0">
                  {editingFile.kind === "log" && (
                    <button
                      type="button"
                      onClick={() =>
                        setEditingFile({ ...editingFile, content: "" })
                      }
                      className="inline-flex items-center gap-1 px-3 py-1 rounded-full bg-rose-500/15 text-rose-300 text-[11px]"
                    >
                      <Trash2 className="w-3 h-3" />
                      <span>清空内容</span>
                    </button>
                  )}
                  <button
                    type="button"
                    disabled={savingFile}
                    onClick={() => void handleSaveEditedFile()}
                    className="inline-flex items-center gap-1 px-3.5 py-1 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[11px] font-medium disabled:opacity-50"
                  >
                    <Save className="w-3 h-3" />
                    <span>{savingFile ? "保存中..." : "保存并应用"}</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => setEditingFile(null)}
                    className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  >
                    <X className="w-4 h-4" />
                  </button>
                </div>
              </div>
              <textarea
                value={editingFile.content}
                onChange={(e) =>
                  setEditingFile({ ...editingFile, content: e.target.value })
                }
                spellCheck={false}
                className="flex-1 w-full p-4 bg-[#111113] text-xs font-mono text-zinc-200 leading-relaxed outline-none resize-none"
              />
            </motion.div>
          </div>
        )}
      </AnimatePresence>

      {/* Edit Path Modal */}
      <AnimatePresence>
        {editingPathRow && (
          <div className="fixed inset-0 z-50 bg-black/65 flex items-center justify-center p-4">
            <motion.form
              initial={{ opacity: 0, scale: 0.93, y: 10 }}
              animate={{ opacity: 1, scale: 1, y: 0 }}
              exit={{ opacity: 0, scale: 0.95 }}
              transition={{ type: "spring", stiffness: 380, damping: 25 }}
              onSubmit={(e) => void handleSavePathOverride(e)}
              className="w-full max-w-lg rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-5 space-y-3"
            >
              <div className="flex items-center justify-between">
                <span className="text-xs font-semibold text-[var(--text-primary)]">
                  修改{editingPathRow.label}路径
                </span>
                <button
                  type="button"
                  onClick={() => setEditingPathRow(null)}
                  className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                >
                  <X className="w-4 h-4" />
                </button>
              </div>
              <input
                autoFocus
                value={editingPathRow.value}
                onChange={(e) =>
                  setEditingPathRow({ ...editingPathRow, value: e.target.value })
                }
                className="w-full px-4 py-2 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
              />
              <div className="flex justify-end gap-2">
                <button
                  type="button"
                  onClick={() => setEditingPathRow(null)}
                  className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] text-xs text-[var(--text-secondary)]"
                >
                  取消
                </button>
                <button
                  type="submit"
                  className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-xs font-medium"
                >
                  保存路径
                </button>
              </div>
            </motion.form>
          </div>
        )}
      </AnimatePresence>

      {/* Changelog Modal */}
      {changelogOpen && (
        <div className="fixed inset-0 z-50 bg-black/65 flex items-center justify-center p-4">
          <div className="w-full max-w-xl rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden flex flex-col max-h-[80vh]">
            <div className="px-4 py-3 border-b border-[var(--border-subtle)] flex items-center justify-between">
              <span className="font-semibold text-sm text-[var(--text-primary)]">
                Handler 更新日志 (Changelog)
              </span>
              <button
                type="button"
                onClick={() => setChangelogOpen(false)}
                className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <pre className="p-4 overflow-y-auto text-xs font-mono text-[var(--text-secondary)] whitespace-pre-wrap leading-relaxed">
              {info?.changelog_markdown ?? ""}
            </pre>
          </div>
        </div>
      )}

      {/* Apache-2.0 License Modal */}
      {licenseOpen && (
        <div className="fixed inset-0 z-50 bg-black/65 flex items-center justify-center p-4">
          <div className="w-full max-w-xl rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl overflow-hidden flex flex-col max-h-[80vh]">
            <div className="px-4 py-3 border-b border-[var(--border-subtle)] flex items-center justify-between">
              <span className="font-semibold text-sm text-[var(--text-primary)]">
                Apache License 2.0
              </span>
              <button
                type="button"
                onClick={() => setLicenseOpen(false)}
                className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <pre className="p-4 overflow-y-auto text-xs font-mono text-[var(--text-secondary)] whitespace-pre-wrap leading-relaxed">
              {APACHE_LICENSE_SUMMARY}
            </pre>
          </div>
        </div>
      )}
    </div>
  );
};
