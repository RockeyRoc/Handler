import React, { useState } from "react";
import { ArrowLeft, ChevronRight, FolderOpen, GitBranch, Server, X } from "lucide-react";
import { pickLocalDirectory, upsertSshHost } from "../api/bridge";

export const GIT_AUDIT_HANDOFF_PROMPT =
  "克隆这个 Git 仓库并通读代码，告诉我项目架构、暴露面清单、潜在安全风险与可验证的审计切入点：";

interface HandoffViewProps {
  onBack: () => void;
  onBindLocalFolderProject: (dirPath: string) => Promise<void>;
  onSshHostSaved: (hostId: string, alias: string) => Promise<void>;
  onInjectGitHandoffPrompt: (prompt: string) => void;
  onStatusToast: (msg: string) => void;
}

export const HandoffView: React.FC<HandoffViewProps> = ({
  onBack,
  onBindLocalFolderProject,
  onSshHostSaved,
  onInjectGitHandoffPrompt,
  onStatusToast,
}) => {
  const [pickingFolder, setPickingFolder] = useState(false);
  const [sshModalOpen, setSshModalOpen] = useState(false);
  const [sshSaving, setSshSaving] = useState(false);
  const [sshAlias, setSshAlias] = useState("");
  const [sshHost, setSshHost] = useState("");
  const [sshPort, setSshPort] = useState("22");
  const [sshUser, setSshUser] = useState("root");
  const [sshPrivateKey, setSshPrivateKey] = useState("");
  const [sshNotes, setSshNotes] = useState("");

  const handlePickLocalFolder = async () => {
    setPickingFolder(true);
    try {
      const picked = await pickLocalDirectory("host_local");
      if (picked && picked.trim()) {
        await onBindLocalFolderProject(picked.trim());
      }
    } catch (err) {
      onStatusToast(`打开本地文件夹失败: ${String(err)}`);
    } finally {
      setPickingFolder(false);
    }
  };

  const handleSaveSsh = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!sshHost.trim()) {
      onStatusToast("请填写远程主机 IP 或域名");
      return;
    }
    setSshSaving(true);
    try {
      const alias = sshAlias.trim() || sshHost.trim();
      const updated = await upsertSshHost({
        alias,
        host: sshHost.trim(),
        port: Math.max(1, Math.min(65535, Number(sshPort) || 22)),
        username: sshUser.trim() || "root",
        private_key: sshPrivateKey.trim() || null,
        sync_ssh_config: true,
        notes: sshNotes.trim(),
      });
      const created =
        updated.find((h) => h.alias === alias || h.host === sshHost.trim()) ??
        updated[updated.length - 1];
      setSshModalOpen(false);
      setSshAlias("");
      setSshHost("");
      setSshPrivateKey("");
      setSshNotes("");
      await onSshHostSaved(created?.id || `ssh_${alias}`, alias);
    } catch (err) {
      onStatusToast(`保存 SSH 远程服务器失败: ${String(err)}`);
    } finally {
      setSshSaving(false);
    }
  };

  return (
    <div className="w-full max-w-3xl mx-auto space-y-5">
      <div className="flex items-center justify-between">
        <button
          type="button"
          onClick={onBack}
          className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition"
        >
          <ArrowLeft className="w-3.5 h-3.5" />
          <span>返回</span>
        </button>
        <div className="text-right">
          <div className="text-sm font-semibold text-[var(--text-primary)]">
            接力既有工程（HANDOFF）
          </div>
          <div className="text-[11px] text-[var(--text-muted)]">
            从本地代码库、远程 SSH 服务器或 Git 仓库无缝接手安全审计与攻防推演
          </div>
        </div>
      </div>

      <div className="space-y-2.5">
        {/* 1. Local Project Folder */}
        <button
          type="button"
          disabled={pickingFolder}
          onClick={() => void handlePickLocalFolder()}
          className="w-full p-4 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-left transition flex items-center justify-between gap-4 disabled:opacity-60"
        >
          <div className="flex items-center gap-3.5 min-w-0">
            <div className="w-10 h-10 rounded-xl bg-emerald-500/12 border border-emerald-500/30 flex items-center justify-center shrink-0">
              <FolderOpen className="w-5 h-5 text-emerald-400" />
            </div>
            <div className="min-w-0">
              <div className="text-[13.5px] font-semibold text-[var(--text-primary)]">
                本地项目文件夹
              </div>
              <div className="text-xs text-[var(--text-secondary)] mt-0.5">
                {pickingFolder
                  ? "正在打开系统文件夹选择器..."
                  : "直接拉起原生文件夹选择框，选中后立即创建并切换到绑定项目，自动继承本地上下文。"}
              </div>
            </div>
          </div>
          <ChevronRight className="w-4 h-4 text-[var(--text-muted)] shrink-0" />
        </button>

        {/* 2. Remote SSH Server */}
        <button
          type="button"
          onClick={() => setSshModalOpen(true)}
          className="w-full p-4 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-left transition flex items-center justify-between gap-4"
        >
          <div className="flex items-center gap-3.5 min-w-0">
            <div className="w-10 h-10 rounded-xl bg-sky-500/12 border border-sky-500/30 flex items-center justify-center shrink-0">
              <Server className="w-5 h-5 text-sky-400" />
            </div>
            <div className="min-w-0">
              <div className="text-[13.5px] font-semibold text-[var(--text-primary)]">
                远程服务器（SSH）
              </div>
              <div className="text-xs text-[var(--text-secondary)] mt-0.5">
                快速添加 SSH 远程执行主机并同步私钥/配置，保存后立即切换为当前执行主机开跑。
              </div>
            </div>
          </div>
          <ChevronRight className="w-4 h-4 text-[var(--text-muted)] shrink-0" />
        </button>

        {/* 3. Git Repository */}
        <button
          type="button"
          onClick={() => onInjectGitHandoffPrompt(GIT_AUDIT_HANDOFF_PROMPT)}
          className="w-full p-4 rounded-2xl bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] hover:border-[var(--border-strong)] text-left transition flex items-center justify-between gap-4"
        >
          <div className="flex items-center gap-3.5 min-w-0">
            <div className="w-10 h-10 rounded-xl bg-indigo-500/12 border border-indigo-500/30 flex items-center justify-center shrink-0">
              <GitBranch className="w-5 h-5 text-indigo-400" />
            </div>
            <div className="min-w-0">
              <div className="text-[13.5px] font-semibold text-[var(--text-primary)]">
                Git 仓库安全审计接力
              </div>
              <div className="text-xs text-[var(--text-secondary)] mt-0.5">
                向底部输入框注入预设安全审计提示词并自动聚焦末尾，直接粘贴仓库 URL 即可开始克隆通读。
              </div>
            </div>
          </div>
          <ChevronRight className="w-4 h-4 text-[var(--text-muted)] shrink-0" />
        </button>
      </div>

      {/* Add SSH Remote Server Modal */}
      {sshModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 backdrop-blur-sm px-4"
          onClick={() => setSshModalOpen(false)}
        >
          <form
            onSubmit={(e) => void handleSaveSsh(e)}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] shadow-2xl p-5 space-y-3.5 animate-popover-in"
          >
            <div className="flex items-center justify-between">
              <div className="text-sm font-semibold text-[var(--text-primary)]">
                添加 SSH 远程服务器
              </div>
              <button
                type="button"
                onClick={() => setSshModalOpen(false)}
                className="p-1 rounded-lg hover:bg-[var(--bg-card)] text-[var(--text-muted)]"
              >
                <X className="w-4 h-4" />
              </button>
            </div>
            <div className="grid grid-cols-2 gap-2.5">
              <label className="space-y-1 text-[11px] text-[var(--text-secondary)]">
                <span>别名 (Alias)</span>
                <input
                  value={sshAlias}
                  onChange={(e) => setSshAlias(e.target.value)}
                  placeholder="如 vps-kali"
                  className="w-full px-3 py-1.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none focus:border-sky-400"
                />
              </label>
              <label className="space-y-1 text-[11px] text-[var(--text-secondary)]">
                <span>主机地址 (IP/域名) *</span>
                <input
                  required
                  value={sshHost}
                  onChange={(e) => setSshHost(e.target.value)}
                  placeholder="192.168.1.10"
                  className="w-full px-3 py-1.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none focus:border-sky-400"
                />
              </label>
              <label className="space-y-1 text-[11px] text-[var(--text-secondary)]">
                <span>用户名</span>
                <input
                  value={sshUser}
                  onChange={(e) => setSshUser(e.target.value)}
                  placeholder="root"
                  className="w-full px-3 py-1.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none focus:border-sky-400"
                />
              </label>
              <label className="space-y-1 text-[11px] text-[var(--text-secondary)]">
                <span>端口</span>
                <input
                  value={sshPort}
                  onChange={(e) => setSshPort(e.target.value)}
                  placeholder="22"
                  className="w-full px-3 py-1.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none focus:border-sky-400"
                />
              </label>
            </div>
            <label className="block space-y-1 text-[11px] text-[var(--text-secondary)]">
              <span>SSH 私钥内容（可选，经 DPAPI 安全加密存储）</span>
              <textarea
                rows={3}
                value={sshPrivateKey}
                onChange={(e) => setSshPrivateKey(e.target.value)}
                placeholder="-----BEGIN OPENSSH PRIVATE KEY-----（留空则复用 ~/.ssh/config）"
                className="w-full px-3 py-1.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs font-mono text-[var(--text-primary)] outline-none focus:border-sky-400"
              />
            </label>
            <label className="block space-y-1 text-[11px] text-[var(--text-secondary)]">
              <span>备注（可选）</span>
              <input
                value={sshNotes}
                onChange={(e) => setSshNotes(e.target.value)}
                placeholder="如 渗透测试跳板机 / 内网靶场"
                className="w-full px-3 py-1.5 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-xs text-[var(--text-primary)] outline-none focus:border-sky-400"
              />
            </label>
            <div className="flex justify-end gap-2 pt-2">
              <button
                type="button"
                onClick={() => setSshModalOpen(false)}
                className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] text-xs text-[var(--text-secondary)]"
              >
                取消
              </button>
              <button
                type="submit"
                disabled={sshSaving}
                className="px-4 py-1.5 rounded-full bg-sky-500 hover:bg-sky-400 text-zinc-950 text-xs font-semibold disabled:opacity-50"
              >
                {sshSaving ? "保存中..." : "保存并切换主机"}
              </button>
            </div>
          </form>
        </div>
      )}
    </div>
  );
};
