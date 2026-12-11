import React, { useEffect, useState } from "react";
import { Activity, Check, Loader2, X } from "lucide-react";
import { probeMcpServer, upsertMcpServer } from "../api/bridge";
import type { McpProbeResultDto, McpServerConfig } from "../types/handler";
import { CapsuleSelect } from "./CapsuleSelect";

export type McpTransportMode = "stdio" | "streamable_http" | "sse";

interface AddMcpServerModalProps {
  open: boolean;
  initialServer?: McpServerConfig | null;
  onClose: () => void;
  onSaved: (server: McpServerConfig) => Promise<void> | void;
  onStatusToast?: (msg: string) => void;
}

const TRANSPORT_OPTIONS: {
  value: McpTransportMode;
  label: string;
  hint: string;
}[] = [
  {
    value: "stdio",
    label: "stdio（本地命令）",
    hint: "在主机上以进程运行，适合 npx / uvx 一行命令的服务器",
  },
  {
    value: "streamable_http",
    label: "Streamable HTTP（远程）",
    hint: "连接远程 Streamable HTTP 端点",
  },
  {
    value: "sse",
    label: "SSE（远程）",
    hint: "连接远程 SSE 端点",
  },
];

function splitCommandLine(input: string): { command: string; args: string[] } {
  const tokens: string[] = [];
  let cur = "";
  let quote: '"' | "'" | null = null;
  for (let i = 0; i < input.length; i++) {
    const ch = input[i];
    if (quote) {
      if (ch === quote) {
        quote = null;
      } else {
        cur += ch;
      }
    } else if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (/\s/.test(ch)) {
      if (cur.length > 0) {
        tokens.push(cur);
        cur = "";
      }
    } else {
      cur += ch;
    }
  }
  if (cur.length > 0) tokens.push(cur);
  return {
    command: tokens[0] ?? "",
    args: tokens.slice(1),
  };
}

function parseKeyValueLines(raw: string, sep: "=" | ":"): Record<string, string> {
  const out: Record<string, string> = {};
  for (const line of raw.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    const idx = trimmed.indexOf(sep);
    if (idx <= 0) continue;
    const k = trimmed.slice(0, idx).trim();
    const v = trimmed.slice(idx + 1).trim();
    if (k) out[k] = v;
  }
  return out;
}

function formatKeyValueLines(
  map: Record<string, string> | undefined,
  sep: "=" | ":",
): string {
  if (!map) return "";
  return Object.entries(map)
    .map(([k, v]) => (sep === ":" ? `${k}: ${v}` : `${k}=${v}`))
    .join("\n");
}

function normalizeTransport(t?: string): McpTransportMode {
  if (t === "sse") return "sse";
  if (t === "streamable_http" || t === "http") return "streamable_http";
  return "stdio";
}

export const AddMcpServerModal: React.FC<AddMcpServerModalProps> = ({
  open,
  initialServer = null,
  onClose,
  onSaved,
  onStatusToast,
}) => {
  const [name, setName] = useState("");
  const [transport, setTransport] = useState<McpTransportMode>("stdio");
  const [commandLine, setCommandLine] = useState("");
  const [endpointUrl, setEndpointUrl] = useState("");
  const [envText, setEnvText] = useState("");
  const [headersText, setHeadersText] = useState("");
  const [offlineSafe, setOfflineSafe] = useState(true);
  const [probing, setProbing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [probeResult, setProbeResult] = useState<McpProbeResultDto | null>(null);

  useEffect(() => {
    if (!open) return;
    setProbeResult(null);
    if (initialServer) {
      const mode = normalizeTransport(initialServer.transport);
      setName(initialServer.name || "");
      setTransport(mode);
      const cmdParts = [
        initialServer.command || "",
        ...(initialServer.args || []),
      ].filter(Boolean);
      setCommandLine(cmdParts.join(" "));
      setEndpointUrl(initialServer.url || "");
      setEnvText(formatKeyValueLines(initialServer.env, "="));
      setHeadersText(formatKeyValueLines(initialServer.headers, ":"));
      setOfflineSafe(initialServer.offline_safe);
    } else {
      setName("");
      setTransport("stdio");
      setCommandLine("");
      setEndpointUrl("");
      setEnvText("");
      setHeadersText("");
      setOfflineSafe(true);
    }
  }, [open, initialServer]);

  if (!open) return null;

  const isEditing = Boolean(initialServer?.name);
  const validName = /^[a-zA-Z0-9_-]+$/.test(name.trim());
  const canSubmit =
    validName &&
    (transport === "stdio"
      ? commandLine.trim().length > 0
      : endpointUrl.trim().length > 0);

  const buildPayload = (): McpServerConfig => {
    if (transport === "stdio") {
      const { command, args } = splitCommandLine(commandLine.trim());
      return {
        name: name.trim(),
        transport: "stdio",
        command,
        args,
        url: null,
        env: parseKeyValueLines(envText, "="),
        headers: {},
        offline_safe: offlineSafe,
      };
    }
    return {
      name: name.trim(),
      transport,
      command: null,
      args: [],
      url: endpointUrl.trim(),
      env: {},
      headers: parseKeyValueLines(headersText, ":"),
      offline_safe: offlineSafe,
    };
  };

  const handleTestConnection = async () => {
    if (!canSubmit || probing) return;
    setProbing(true);
    setProbeResult(null);
    try {
      const res = await probeMcpServer(buildPayload());
      setProbeResult(res);
    } catch (e) {
      setProbeResult({
        server_name: name.trim(),
        transport,
        reachable: false,
        latency_ms: 0,
        tools: [],
        error: String(e),
      });
    } finally {
      setProbing(false);
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!canSubmit || saving) return;
    setSaving(true);
    try {
      const payload = buildPayload();
      await upsertMcpServer(payload);
      await onSaved(payload);
      onStatusToast?.(`已${isEditing ? "更新" : "添加"} MCP 服务器「${payload.name}」并热重载`);
      onClose();
    } catch (err) {
      onStatusToast?.(`保存 MCP 失败: ${String(err)}`);
    } finally {
      setSaving(false);
    }
  };

  const currentHint =
    TRANSPORT_OPTIONS.find((o) => o.value === transport)?.hint ?? "";

  return (
    <div
      className="fixed inset-0 z-50 bg-black/65 backdrop-blur-sm flex items-center justify-center p-4"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <form
        onSubmit={(e) => void handleSubmit(e)}
        className="w-full max-w-[500px] rounded-3xl bg-[var(--bg-popover)] border border-[var(--border-strong)] p-6 space-y-4 text-xs shadow-2xl animate-popover-in"
      >
        {/* Header */}
        <div className="space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-[15px] font-semibold text-[var(--text-primary)] tracking-tight">
              {isEditing ? "编辑 MCP 服务器" : "添加 MCP 服务器"}
            </h3>
            <button
              type="button"
              onClick={onClose}
              className="p-1.5 rounded-full text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-card)] transition"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
          <p className="text-[12px] leading-relaxed text-[var(--text-secondary)]">
            对这台主机上的每个任务生效。命令行服务器在主机上以进程运行，密钥写在配置里。每台服务器的工具描述都占用对话上下文，只连接需要的服务器。
          </p>
        </div>

        {/* 名称 */}
        <div className="space-y-1.5">
          <label className="block text-[12px] font-semibold text-[var(--text-primary)]">
            名称
          </label>
          <input
            autoFocus
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="如 zotero"
            className="w-full px-4 py-2.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none transition"
          />
          <p className="text-[11px] text-[var(--text-muted)]">
            作为工具前缀出现在对话里，只能用字母、数字、连字符和下划线
          </p>
        </div>

        {/* 连接方式 (3 modes, all capsule options) */}
        <div className="space-y-1.5">
          <label className="block text-[12px] font-semibold text-[var(--text-primary)]">
            连接方式
          </label>
          <CapsuleSelect
            value={transport}
            onChange={(val) => {
              const next = val as McpTransportMode;
              setTransport(next);
              setProbeResult(null);
              setOfflineSafe(next === "stdio");
            }}
            options={TRANSPORT_OPTIONS.map((o) => ({
              value: o.value,
              label: o.label,
            }))}
            className="w-full"
          />
          <p className="text-[11px] text-[var(--text-muted)]">{currentHint}</p>
        </div>

        {/* Mode-specific fields */}
        {transport === "stdio" ? (
          <>
            <div className="space-y-1.5">
              <label className="block text-[12px] font-semibold text-[var(--text-primary)]">
                启动命令
              </label>
              <input
                value={commandLine}
                onChange={(e) => setCommandLine(e.target.value)}
                placeholder="uvx zotero-mcp"
                className="w-full px-4 py-2.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none transition"
              />
            </div>

            <div className="space-y-1.5">
              <label className="block text-[12px] font-semibold text-[var(--text-primary)]">
                环境变量（可选）
              </label>
              <textarea
                rows={3}
                value={envText}
                onChange={(e) => setEnvText(e.target.value)}
                placeholder={"ZOTERO_API_KEY=xxx\n每行一条，仅注入该服务器进程"}
                spellCheck={false}
                className="w-full px-4 py-3 rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none resize-none transition leading-relaxed"
              />
            </div>
          </>
        ) : (
          <>
            <div className="space-y-1.5">
              <label className="block text-[12px] font-semibold text-[var(--text-primary)]">
                端点 URL
              </label>
              <input
                value={endpointUrl}
                onChange={(e) => setEndpointUrl(e.target.value)}
                placeholder={
                  transport === "sse"
                    ? "https://example.com/sse"
                    : "https://example.com/mcp"
                }
                className="w-full px-4 py-2.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none transition"
              />
            </div>

            <div className="space-y-1.5">
              <label className="block text-[12px] font-semibold text-[var(--text-primary)]">
                请求头（可选）
              </label>
              <textarea
                rows={3}
                value={headersText}
                onChange={(e) => setHeadersText(e.target.value)}
                placeholder={"Authorization: Bearer xxx\n每行一条"}
                spellCheck={false}
                className="w-full px-4 py-3 rounded-2xl bg-[var(--bg-canvas)] border border-[var(--border-subtle)] focus:border-[var(--border-strong)] font-mono text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-muted)] outline-none resize-none transition leading-relaxed"
              />
            </div>
          </>
        )}

        {/* Offline capsule option */}
        <div className="flex items-center justify-between pt-0.5">
          <button
            type="button"
            onClick={() => setOfflineSafe((v) => !v)}
            className={`inline-flex items-center gap-1.5 px-3 py-1 rounded-full border text-[11px] transition ${
              offlineSafe
                ? "bg-emerald-500/12 border-emerald-500/35 text-emerald-300"
                : "bg-[var(--bg-canvas)] border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            }`}
          >
            {offlineSafe && <Check className="w-3 h-3" />}
            <span>离线单兵模式允许加载</span>
          </button>
          <span className="text-[10px] font-mono text-[var(--text-muted)]">
            {transport === "stdio"
              ? "local-process"
              : transport === "sse"
                ? "remote-sse"
                : "remote-http"}
          </span>
        </div>

        {/* Live probe result */}
        {probeResult && (
          <div
            className={`px-3.5 py-2.5 rounded-2xl border font-mono text-[11px] leading-relaxed ${
              probeResult.reachable
                ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-200"
                : "bg-rose-500/10 border-rose-500/30 text-rose-200"
            }`}
          >
            {probeResult.reachable
              ? `已连通 · 发现 ${probeResult.tools.length} 个工具 (${probeResult.latency_ms}ms)`
              : `连接失败: ${probeResult.error || "端点不可达"}`}
          </div>
        )}

        {/* Footer: 测试连接 (left) + 取消 / 添加 (right), all capsules */}
        <div className="flex items-center justify-between pt-2">
          <button
            type="button"
            disabled={!canSubmit || probing}
            onClick={() => void handleTestConnection()}
            className="inline-flex items-center gap-1.5 px-4 py-2 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] disabled:opacity-45 transition"
          >
            {probing ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Activity className="w-3.5 h-3.5" />
            )}
            <span>{probing ? "测试中..." : "测试连接"}</span>
          </button>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="px-4 py-2 rounded-full bg-[var(--bg-card)] hover:bg-[var(--bg-card-hover)] border border-[var(--border-subtle)] text-[12px] text-[var(--text-primary)] transition"
            >
              取消
            </button>
            <button
              type="submit"
              disabled={!canSubmit || saving}
              className="px-5 py-2 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-45 transition"
            >
              {saving ? "保存中..." : isEditing ? "保存" : "添加"}
            </button>
          </div>
        </div>
      </form>
    </div>
  );
};
