import React from "react";
import { X } from "lucide-react";

export interface SshHostFormState {
  alias: string;
  username: string;
  host: string;
  port: number;
  private_key: string;
  sync_ssh_config: boolean;
  notes: string;
}

export const DEFAULT_SSH_HOST_FORM: SshHostFormState = {
  alias: "",
  username: "root",
  host: "",
  port: 22,
  private_key: "",
  sync_ssh_config: true,
  notes: "",
};

interface AddSshHostModalProps {
  open: boolean;
  editingHostId?: string | null;
  editingHasKey?: boolean;
  saving?: boolean;
  form: SshHostFormState;
  onChange: (updater: (prev: SshHostFormState) => SshHostFormState) => void;
  onClose: () => void;
  onSubmit: (e: React.FormEvent) => void;
}

/**
 * Shared "添加 / 编辑 SSH 远程服务器" Modal used identically by both HostsView and HandoffView.
 */
export const AddSshHostModal: React.FC<AddSshHostModalProps> = ({
  open,
  editingHostId = null,
  editingHasKey = false,
  saving = false,
  form,
  onChange,
  onClose,
  onSubmit,
}) => {
  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 bg-black/65 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={onClose}
    >
      <form
        onSubmit={onSubmit}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-lg rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-6 space-y-4 shadow-2xl text-xs animate-modal-in"
      >
        <div className="flex items-center justify-between">
          <div>
            <h2 className="text-base font-semibold text-[var(--text-primary)]">
              {editingHostId ? "编辑 SSH 远程主机" : "添加 SSH 远程服务器"}
            </h2>
            <p className="text-[11px] text-[var(--text-muted)] mt-0.5">
              私钥通过 Windows DPAPI 加密后写入本地保险库，绝不以明文或仓库文件形式提交。
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="p-1 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)]"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="grid grid-cols-2 gap-3">
          <div className="space-y-1">
            <label className="text-[11px] text-[var(--text-secondary)]">
              别名 (Alias)
            </label>
            <input
              required
              value={form.alias}
              onChange={(e) =>
                onChange((f) => ({ ...f, alias: e.target.value }))
              }
              placeholder="例如：kali-vps-hk"
              className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
            />
          </div>
          <div className="space-y-1">
            <label className="text-[11px] text-[var(--text-secondary)]">
              用户名 (Username)
            </label>
            <input
              required
              value={form.username}
              onChange={(e) =>
                onChange((f) => ({ ...f, username: e.target.value }))
              }
              placeholder="root / kali"
              className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
            />
          </div>
          <div className="space-y-1">
            <label className="text-[11px] text-[var(--text-secondary)]">
              主机地址 (Host / IP)
            </label>
            <input
              required
              value={form.host}
              onChange={(e) =>
                onChange((f) => ({ ...f, host: e.target.value }))
              }
              placeholder="192.168.10.25"
              className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
            />
          </div>
          <div className="space-y-1">
            <label className="text-[11px] text-[var(--text-secondary)]">
              SSH 端口
            </label>
            <input
              type="number"
              min={1}
              max={65535}
              value={form.port}
              onChange={(e) =>
                onChange((f) => ({
                  ...f,
                  port: Number(e.target.value) || 22,
                }))
              }
              className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
            />
          </div>
        </div>

        <div className="space-y-1">
          <label className="text-[11px] text-[var(--text-secondary)]">
            SSH 私钥（可选 · DPAPI 加密存储）
          </label>
          <textarea
            rows={4}
            value={form.private_key}
            onChange={(e) =>
              onChange((f) => ({ ...f, private_key: e.target.value }))
            }
            placeholder={
              editingHasKey
                ? "已存有加密私钥；如需替换请粘贴新私钥，留空则保持不变"
                : "-----BEGIN OPENSSH PRIVATE KEY----- ..."
            }
            className="w-full p-3 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[11px] text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
          />
        </div>

        <div className="space-y-1">
          <label className="text-[11px] text-[var(--text-secondary)]">
            Planner 备注（注入系统提示词中的可用环境说明）
          </label>
          <textarea
            rows={2}
            value={form.notes}
            onChange={(e) =>
              onChange((f) => ({ ...f, notes: e.target.value }))
            }
            placeholder="例如：内网跳板机，预装 httpx/nuclei/ffuf，仅用于授权资产扫描"
            className="w-full p-3 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
          />
        </div>

        <label className="inline-flex items-center gap-2 text-[11px] text-[var(--text-secondary)]">
          <input
            type="checkbox"
            checked={form.sync_ssh_config}
            onChange={(e) =>
              onChange((f) => ({ ...f, sync_ssh_config: e.target.checked }))
            }
          />
          <span>同步写入 ~/.ssh/config（托管区块，删除主机时自动清理）</span>
        </label>

        <div className="flex justify-end gap-2 pt-2">
          <button
            type="button"
            onClick={onClose}
            className="px-4 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-primary)] hover:bg-[var(--bg-card-hover)] transition"
          >
            取消
          </button>
          <button
            type="submit"
            disabled={saving}
            className="px-4 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium disabled:opacity-50 transition"
          >
            {saving ? "保存中..." : "保存主机"}
          </button>
        </div>
      </form>
    </div>
  );
};
