import React, { useEffect, useRef, useState } from "react";
import { Terminal as XTerm } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { AlertTriangle, Download, Loader2, RefreshCw, Trash2 } from "lucide-react";
import {
  closeHostPtySession,
  dockerOpenPty,
  dockerPullSlotImage,
  openScopedPtySession,
  resizeHostPty,
  subscribeHostPtyExit,
  subscribeHostPtyOutput,
  writeHostPty,
} from "../api/bridge";

export interface InteractivePtyTerminalProps {
  sessionKey: string;
  mode: "workspace" | "docker";
  hostId?: string;
  cwd?: string;
  dockerContainerId?: string | null;
  dockerSlotOrImage?: string | null;
  dockerWorkdirRel?: string | null;
  dockerShell?: string | null;
  title?: string;
  hideHeader?: boolean;
  bgColor?: string;
  onStatusToast?: (msg: string) => void;
}

function decodeBase64ToBytes(b64: string): Uint8Array {
  if (!b64) return new Uint8Array();
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i += 1) {
    out[i] = bin.charCodeAt(i);
  }
  return out;
}

/**
 * Strips automatic xterm.js terminal query replies (DA1 `\x1b[?1;2c`, DA2 `\x1b[>0;...c`,
 * DSR cursor reports `\x1b[1;1R`, OSC color reports `\x1b]10;...`) so ConPTY/WSL shells
 * never echo garbage `1;2c1;2c` into the prompt.
 */
function filterTerminalAutoResponses(chunk: string): string {
  if (!chunk) return "";
  return chunk
    .replace(/\x1b\[\?[0-9;]*c/g, "")
    .replace(/\x1b\[>[0-9;]*c/g, "")
    .replace(/\x1b\[\d+;\d+R/g, "")
    .replace(/\x1b\]1[012];[^\x07\x1b]*(?:\x07|\x1b\\)/g, "");
}

/**
 * Strips terminal capability query sequences (`ESC[c`, `ESC[0c`, `ESC[>c`, `ESC[6n`)
 * from replayed scrollback so xterm does not synthesize new `1;2c` replies on tab switches.
 */
function stripReplayQueries(bytes: Uint8Array): Uint8Array {
  if (bytes.length === 0) return bytes;
  const decoded = new TextDecoder("utf-8", { fatal: false }).decode(bytes);
  const cleaned = decoded
    .replace(/\x1b\[[?>]?0?c/g, "")
    .replace(/\x1b\[[56]n/g, "")
    .replace(/\x1b\]1[012];\?(?:\x07|\x1b\\)/g, "");
  return new TextEncoder().encode(cleaned);
}

export const InteractivePtyTerminal: React.FC<InteractivePtyTerminalProps> = React.memo(({
  sessionKey,
  mode,
  hostId = "host_local",
  cwd,
  dockerContainerId,
  dockerSlotOrImage,
  dockerWorkdirRel,
  dockerShell,
  title,
  hideHeader = false,
  bgColor = "#111113",
  onStatusToast,
}) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const termRef = useRef<XTerm | null>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const [shellLabel, setShellLabel] = useState<string>(title || "正在连接终端...");
  const [connecting, setConnecting] = useState(false);
  const [exited, setExited] = useState(false);
  const [restartNonce, setRestartNonce] = useState(0);
  const [dockerGuide, setDockerGuide] = useState<{
    kind: "offline" | "missing_image";
    imageRef?: string;
    message: string;
  } | null>(null);
  const [pullingImage, setPullingImage] = useState(false);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const term = new XTerm({
      cursorBlink: true,
      fontSize: 12,
      lineHeight: 1.35,
      fontFamily:
        "'JetBrains Mono', 'Cascadia Code', Consolas, 'Courier New', monospace",
      theme: {
        background: bgColor,
        foreground: "#e4e4e7",
        cursor: "#38bdf8",
        selectionBackground: "rgba(56, 189, 248, 0.25)",
        black: "#18181b",
        red: "#f87171",
        green: "#4ade80",
        yellow: "#facc15",
        blue: "#60a5fa",
        magenta: "#c084fc",
        cyan: "#22d3ee",
        white: "#e4e4e7",
      },
      scrollback: 1500,
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(el);
    try {
      fit.fit();
    } catch {
      // ignore initial layout race
    }
    termRef.current = term;
    fitRef.current = fit;

    let disposed = false;
    let unlistenOut: (() => void) | null = null;
    let unlistenExit: (() => void) | null = null;
    // Coalesce burst PTY output chunks per animation frame (60fps smooth under heavy CLI output)
    let pendingChunks: Uint8Array[] = [];
    let writeRafId = 0;
    const flushPendingWrites = () => {
      writeRafId = 0;
      if (disposed || pendingChunks.length === 0) {
        pendingChunks = [];
        return;
      }
      if (pendingChunks.length === 1) {
        term.write(pendingChunks[0]);
      } else {
        let total = 0;
        for (const c of pendingChunks) total += c.length;
        const merged = new Uint8Array(total);
        let offset = 0;
        for (const c of pendingChunks) {
          merged.set(c, offset);
          offset += c.length;
        }
        term.write(merged);
      }
      pendingChunks = [];
    };

    const dataSub = term.onData((chunk) => {
      const filtered = filterTerminalAutoResponses(chunk);
      if (!filtered) return;
      void writeHostPty(sessionKey, filtered).catch(() => {});
    });

    const connect = async () => {
      setConnecting(true);
      setExited(false);
      setDockerGuide(null);
      try {
        const uo = await subscribeHostPtyOutput((ev) => {
          if (disposed || ev.host_id !== sessionKey) return;
          const bytes = decodeBase64ToBytes(ev.data_b64);
          if (bytes.length > 0) {
            pendingChunks.push(bytes);
            if (!writeRafId) {
              writeRafId = window.requestAnimationFrame(flushPendingWrites);
            }
          }
        });
        if (disposed) uo();
        else unlistenOut = uo;
        const ue = await subscribeHostPtyExit((ev) => {
          if (disposed || ev.host_id !== sessionKey) return;
          setExited(true);
          term.writeln(`\r\n\x1b[33m[${ev.message}]\x1b[0m`);
        });
        if (disposed) ue();
        else unlistenExit = ue;

        const cols = Math.max(40, term.cols || 100);
        const rows = Math.max(12, term.rows || 28);
        const res =
          mode === "docker"
            ? await dockerOpenPty({
                sessionKey,
                containerId: dockerContainerId,
                slotOrImage: dockerSlotOrImage,
                workdirRel: dockerWorkdirRel,
                shell: dockerShell,
                cols,
                rows,
              })
            : await openScopedPtySession(
                sessionKey,
                hostId || "host_local",
                cwd || null,
                cols,
                rows,
              );
        if (disposed) return;
        setShellLabel(res.shell_label);
        if (res.scrollback_b64) {
          term.write(stripReplayQueries(decodeBase64ToBytes(res.scrollback_b64)));
        }
        term.focus();
      } catch (err) {
        if (!disposed) {
          const msg = String(err);
          setShellLabel("终端连接失败");
          setExited(true);
          if (mode === "docker" && msg.includes("DOCKER_IMAGE_MISSING:")) {
            const m = msg.match(/DOCKER_IMAGE_MISSING:([^:]+):([\s\S]*)/);
            setDockerGuide({
              kind: "missing_image",
              imageRef: m?.[1]?.trim(),
              message: m?.[2]?.trim() || msg,
            });
          } else if (mode === "docker" && msg.includes("DOCKER_DAEMON_OFFLINE:")) {
            setDockerGuide({
              kind: "offline",
              message: msg.replace(/.*DOCKER_DAEMON_OFFLINE:\s*/, ""),
            });
          } else {
            term.writeln(`\x1b[31m无法启动终端会话: ${msg}\x1b[0m`);
          }
          onStatusToast?.(`启动交互终端失败: ${msg}`);
        }
      } finally {
        if (!disposed) setConnecting(false);
      }
    };

    void connect();

    let resizeRafId = 0;
    let lastSentCols = 0;
    let lastSentRows = 0;
    const ro = new ResizeObserver(() => {
      if (disposed || resizeRafId) return;
      resizeRafId = window.requestAnimationFrame(() => {
        resizeRafId = 0;
        if (disposed || el.clientWidth === 0 || el.clientHeight === 0) return;
        try {
          fit.fit();
          if (
            term.cols >= 40 &&
            term.rows >= 12 &&
            (term.cols !== lastSentCols || term.rows !== lastSentRows)
          ) {
            lastSentCols = term.cols;
            lastSentRows = term.rows;
            void resizeHostPty(sessionKey, term.cols, term.rows).catch(() => {});
          }
        } catch {
          // ignore hidden container resize
        }
      });
    });
    ro.observe(el);

    return () => {
      disposed = true;
      if (writeRafId) window.cancelAnimationFrame(writeRafId);
      if (resizeRafId) window.cancelAnimationFrame(resizeRafId);
      pendingChunks = [];
      ro.disconnect();
      dataSub.dispose();
      unlistenOut?.();
      unlistenExit?.();
      term.dispose();
      termRef.current = null;
      fitRef.current = null;
    };
  }, [
    sessionKey,
    mode,
    hostId,
    cwd,
    dockerContainerId,
    dockerSlotOrImage,
    dockerWorkdirRel,
    dockerShell,
    restartNonce,
    onStatusToast,
  ]);

  const handleRestart = async () => {
    try {
      await closeHostPtySession(sessionKey);
    } catch {
      // ignore
    }
    setRestartNonce((n) => n + 1);
  };

  const handlePullMissingImage = async () => {
    if (!dockerGuide?.imageRef) return;
    setPullingImage(true);
    try {
      await dockerPullSlotImage(dockerGuide.imageRef);
      onStatusToast?.(`已拉取镜像 ${dockerGuide.imageRef}，正在重连容器终端...`);
      setDockerGuide(null);
      setRestartNonce((n) => n + 1);
    } catch (e) {
      onStatusToast?.(`拉取镜像失败: ${String(e)}`);
    } finally {
      setPullingImage(false);
    }
  };

  return (
    <div
      style={{ backgroundColor: bgColor }}
      className="h-full w-full flex flex-col min-h-0 relative"
    >
      {!hideHeader && (
        <div className="px-3 py-1.5 border-b border-white/10 flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            <span
              className={`w-2 h-2 rounded-full shrink-0 ${
                connecting
                  ? "bg-amber-400 animate-pulse"
                  : exited
                    ? "bg-rose-400"
                    : "bg-emerald-400"
              }`}
            />
            <span className="text-[11px] font-mono text-zinc-200 truncate">
              {shellLabel}
            </span>
            {cwd && mode === "workspace" && (
              <span
                className="text-[10px] font-mono text-zinc-500 truncate hidden sm:inline"
                title={cwd}
              >
                {cwd}
              </span>
            )}
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => termRef.current?.clear()}
              className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-white/5 hover:bg-white/10 text-[10px] text-zinc-300 transition"
              title="清屏"
            >
              <Trash2 className="w-3 h-3" />
              <span>清屏</span>
            </button>
            <button
              type="button"
              onClick={() => void handleRestart()}
              className="inline-flex items-center gap-1 px-2.5 py-0.5 rounded-full bg-white/5 hover:bg-white/10 text-[10px] text-zinc-300 transition"
              title="重启终端"
            >
              <RefreshCw className="w-3 h-3" />
              <span>重启</span>
            </button>
          </div>
        </div>
      )}
      <div
        ref={containerRef}
        onClick={() => termRef.current?.focus()}
        className={`flex-1 min-h-0 w-full ${hideHeader ? "px-3 py-1" : "px-2 py-1.5"} overflow-hidden`}
      />
      {dockerGuide && (
        <div className="absolute inset-x-0 bottom-0 top-9 bg-[#111113]/95 backdrop-blur-sm flex items-center justify-center p-6 z-20">
          <div className="max-w-md w-full rounded-2xl bg-[var(--bg-card)] border border-amber-500/35 p-5 space-y-3.5 text-xs shadow-2xl">
            <div className="flex items-center gap-2.5 text-amber-300 font-semibold text-sm">
              <AlertTriangle className="w-4 h-4 shrink-0" />
              <span>
                {dockerGuide.kind === "missing_image"
                  ? "容器镜像尚未拉取"
                  : "Docker 引擎未就绪"}
              </span>
            </div>
            <p className="text-[var(--text-secondary)] leading-relaxed">
              {dockerGuide.message}
            </p>
            <div className="flex flex-wrap items-center gap-2 pt-1">
              {dockerGuide.kind === "missing_image" && dockerGuide.imageRef && (
                <button
                  type="button"
                  disabled={pullingImage}
                  onClick={() => void handlePullMissingImage()}
                  className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--accent-primary)] text-[var(--accent-fg)] font-medium hover:opacity-90 disabled:opacity-50 transition"
                >
                  {pullingImage ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  ) : (
                    <Download className="w-3.5 h-3.5" />
                  )}
                  <span>
                    {pullingImage
                      ? `正在拉取 ${dockerGuide.imageRef}...`
                      : `一键拉取 ${dockerGuide.imageRef}`}
                  </span>
                </button>
              )}
              <button
                type="button"
                onClick={() => void handleRestart()}
                className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-full bg-[var(--bg-canvas)] border border-[var(--border-subtle)] text-[var(--text-primary)] hover:border-[var(--border-strong)] transition"
              >
                <RefreshCw className="w-3.5 h-3.5" />
                <span>重新检测并启动终端</span>
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
});

InteractivePtyTerminal.displayName = "InteractivePtyTerminal";
