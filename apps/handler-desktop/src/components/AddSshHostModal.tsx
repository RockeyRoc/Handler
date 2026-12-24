import React, { useState } from "react";
import { CheckCircle2, KeyRound, Lock, RefreshCw, ShieldAlert, Trash2, X } from "lucide-react";
import { testSshHost } from "../api/bridge";
import type { SshAuthMethod, UpsertSshHostRequest } from "../types/handler";

export interface SshHostFormState {
  alias: string;
  username: string;
  host: string;
  port: number;
  auth_method: SshAuthMethod;
  private_key: string;
  password: string;
  remember_password: boolean;
  sync_ssh_config: boolean;
  notes: string;
}

export const DEFAULT_SSH_HOST_FORM: SshHostFormState = {
  alias: "",
  username: "root",
  host: "",
  port: 22,
  auth_method: "agent",
  private_key: "",
  password: "",
  remember_password: true,
  sync_ssh_config: true,
  notes: "",
};

interface AddSshHostModalProps {
  open: boolean;
  editingHostId?: string | null;
  editingHasKey?: boolean;
  editingHasPassword?: boolean;
  saving?: boolean;
  form: SshHostFormState;
  onChange: (updater: (prev: SshHostFormState) => SshHostFormState) => void;
  onClearCredentials?: () => Promise<void> | void;
  onClose: () => void;
  onSubmit: (e: React.FormEvent) => void;
}

/**
 * Shared "添加 / 编辑 SSH 远程服务器" Modal supporting Agent / Private Key / Password auth,
 * encrypted OS keyring persistence, live Test Connection, and Clear Credentials.
 */
export const AddSshHostModal: React.FC<AddSshHostModalProps> = ({
  open,
  editingHostId = null,
  editingHasKey = false,
  editingHasPassword = false,
  saving = false,
  form,
  onChange,
  onClearCredentials,
  onClose,
  onSubmit,
}) => {
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<{
    ok: boolean;
    message: string;
    remote_info?: string | null;
  } | null>(null);

  if (!open) return null;

  const handleTestConnection = async () => {
    if (!form.host.trim() || !form.username.trim()) {
      setTestResult({ ok: false, message: "请先填写主机地址与用户名" });
      return;
    }
    setTesting(true);
    setTestResult(null);
    try {
      const payload: UpsertSshHostRequest = {
        id: editingHostId ?? null,
        alias: form.alias.trim() || "test-host",
        username: form.username.trim(),
        host: form.host.trim(),
        port: Number(form.port) || 22,
        auth_method: form.auth_method,
        private_key:
          form.auth_method === "private_key" && form.private_key.trim()
            ? form.private_key
            : null,
        password:
          form.auth_method === "password" && form.password
            ? form.password
            : null,
        remember_password: form.remember_password,
        sync_ssh_config: form.sync_ssh_config,
        notes: form.notes,
      };
      const res = await testSshHost(payload);
      setTestResult(res);
    } catch (err) {
      setTestResult({ ok: false, message: `测试连接异常: ${String(err)}` });
    } finally {
      setTesting(false);
    }
  };

  const authModes: { id: SshAuthMethod; label: string; desc: string }[] = [
    { id: "agent", label: "系统 SSH Agent", desc: "使用本机默认密钥/Agent" },
    { id: "private_key", label: "私钥认证", desc: "DPAPI/钥匙串加密存私钥" },
    { id: "password", label: "密码认证", desc: "系统凭据库加密存密码" },
  ];

  return (
    <div
      className="fixed inset-0 z-50 bg-black/65 backdrop-blur-sm flex items-center justify-center p-4"
      onClick={onClose}
    >
      <form
        onSubmit={onSubmit}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-lg rounded-2xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-6 space-y-4 shadow-2xl text-xs animate-modal-in max-h-[90vh] overflow-y-auto"
      >
        <div className="flex items-center justify-between">
          <div>
            <h2 className="text-base font-semibold text-[var(--text-primary)]">
              {editingHostId ? "编辑 SSH 远程主机" : "添加 SSH 远程服务器"}
            </h2>
            <p className="text-[11px] text-[var(--text-muted)] mt-0.5">
              私钥与密码均通过系统加密凭据库（DPAPI / Keyring）加密保存，绝不明文落盘到 hosts.json。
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

        {/* Auth Method Selector */}
        <div className="space-y-1.5">
          <label className="text-[11px] text-[var(--text-secondary)]">
            认证方式
          </label>
          <div className="grid grid-cols-3 gap-2">
            {authModes.map((m) => {
              const active = form.auth_method === m.id;
              return (
                <button
                  key={m.id}
                  type="button"
                  onClick={() => {
                    setTestResult(null);
                    onChange((f) => ({ ...f, auth_method: m.id }));
                  }}
                  className={`px-2.5 py-2 rounded-xl border text-left transition ${
                    active
                      ? "bg-emerald-500/12 border-emerald-500/40 text-emerald-300"
                      : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                  }`}
                >
                  <div className="font-medium text-[11px]">{m.label}</div>
                  <div className="text-[10px] opacity-75 mt-0.5 truncate">{m.desc}</div>
                </button>
              );
            })}
          </div>
        </div>

        {form.auth_method === "private_key" && (
          <div className="space-y-1">
            <label className="text-[11px] text-[var(--text-secondary)] flex items-center gap-1">
              <KeyRound className="w-3 h-3" />
              <span>SSH 私钥（DPAPI / Keyring 加密存储）</span>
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
        )}

        {form.auth_method === "password" && (
          <div className="space-y-2">
            <div className="space-y-1">
              <label className="text-[11px] text-[var(--text-secondary)] flex items-center gap-1">
                <Lock className="w-3 h-3" />
                <span>SSH 登录密码</span>
              </label>
              <input
                type="password"
                autoComplete="new-password"
                value={form.password}
                onChange={(e) =>
                  onChange((f) => ({ ...f, password: e.target.value }))
                }
                placeholder={
                  editingHasPassword
                    ? "已加密保存密码；如需修改请重新输入，留空则沿用已保存密码"
                    : "输入远程服务器 SSH 登录密码"
                }
                className="w-full px-3.5 py-2 rounded-xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] font-mono text-[var(--text-primary)] outline-none focus:border-[var(--border-strong)]"
              />
            </div>
            <label className="inline-flex items-center gap-2 text-[11px] text-[var(--text-secondary)]">
              <input
                type="checkbox"
                checked={form.remember_password}
                onChange={(e) =>
                  onChange((f) => ({ ...f, remember_password: e.target.checked }))
                }
              />
              <span>记住密码（写入系统加密凭据库，后台命令与交互终端自动免重复输入）</span>
            </label>
          </div>
        )}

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

        {testResult && (
          <div
            className={`px-3 py-2 rounded-xl border text-[11px] flex items-start gap-2 ${
              testResult.ok
                ? "bg-emerald-500/10 border-emerald-500/35 text-emerald-300"
                : "bg-rose-500/10 border-rose-500/35 text-rose-300"
            }`}
          >
            {testResult.ok ? (
              <CheckCircle2 className="w-3.5 h-3.5 shrink-0 mt-0.5" />
            ) : (
              <ShieldAlert className="w-3.5 h-3.5 shrink-0 mt-0.5" />
            )}
            <div className="min-w-0">
              <div>{testResult.message}</div>
              {testResult.remote_info && (
                <div className="font-mono text-[10px] opacity-80 mt-0.5 truncate">
                  {testResult.remote_info}
                </div>
              )}
            </div>
          </div>
        )}

        <div className="flex items-center justify-between gap-2 pt-2">
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={testing}
              onClick={() => void handleTestConnection()}
              className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-full bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-primary)] hover:border-sky-400/50 hover:text-sky-300 disabled:opacity-50 transition"
            >
              <RefreshCw className={`w-3 h-3 ${testing ? "animate-spin" : ""}`} />
              <span>{testing ? "测试中..." : "测试连接"}</span>
            </button>
            {editingHostId && (editingHasKey || editingHasPassword) && onClearCredentials && (
              <button
                type="button"
                onClick={() => void onClearCredentials()}
                className="inline-flex items-center gap-1 px-3 py-1.5 rounded-full bg-rose-500/10 border border-rose-500/30 text-rose-300 hover:bg-rose-500/20 transition"
                title="删除系统凭据库中已保存的私钥和密码，并清理临时密钥文件"
              >
                <Trash2 className="w-3 h-3" />
                <span>清除凭据</span>
              </button>
            )}
          </div>
          <div className="flex items-center gap-2">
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
        </div>
      </form>
    </div>
  );
};
