import React, { useState } from "react";
import { ArrowLeft, ChevronRight, FolderOpen, GitBranch, Server } from "lucide-react";
import { pickLocalDirectory, upsertSshHost } from "../api/bridge";
import {
  AddSshHostModal,
  DEFAULT_SSH_HOST_FORM,
  type SshHostFormState,
} from "./AddSshHostModal";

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
  const [sshForm, setSshForm] = useState<SshHostFormState>({
    ...DEFAULT_SSH_HOST_FORM,
  });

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
    if (!sshForm.alias.trim() || !sshForm.username.trim() || !sshForm.host.trim()) {
      onStatusToast("请填写别名、用户名和主机地址");
      return;
    }
    setSshSaving(true);
    try {
      const alias = sshForm.alias.trim();
      const updated = await upsertSshHost({
        alias,
        host: sshForm.host.trim(),
        port: Math.max(1, Math.min(65535, Number(sshForm.port) || 22)),
        username: sshForm.username.trim() || "root",
        auth_method: sshForm.auth_method,
        private_key:
          sshForm.auth_method === "private_key" && sshForm.private_key.trim()
            ? sshForm.private_key
            : null,
        password:
          sshForm.auth_method === "password" && sshForm.password
            ? sshForm.password
            : null,
        remember_password: sshForm.remember_password,
        sync_ssh_config: sshForm.sync_ssh_config,
        notes: sshForm.notes,
      });
      const created =
        updated.find((h) => h.alias === alias && h.kind === "ssh") ??
        updated.find((h) => h.host === sshForm.host.trim() && h.kind === "ssh") ??
        updated[updated.length - 1];
      setSshModalOpen(false);
      setSshForm({ ...DEFAULT_SSH_HOST_FORM });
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
          onClick={() => {
            setSshForm({ ...DEFAULT_SSH_HOST_FORM });
            setSshModalOpen(true);
          }}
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

      {/* Shared Add SSH Remote Server Modal (identical to HostsView) */}
      <AddSshHostModal
        open={sshModalOpen}
        saving={sshSaving}
        form={sshForm}
        onChange={setSshForm}
        onClose={() => setSshModalOpen(false)}
        onSubmit={(e) => void handleSaveSsh(e)}
      />
    </div>
  );
};
