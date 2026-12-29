<div align="center">
  <img src="apps/handler-desktop/src/assets/handler-logo.png" alt="Handler Logo" width="84" />
  <h1>Handler v0.9.0</h1>
  <p>
    <strong>Autonomous Offensive Security Orchestration Engine · Unified Codex-Paradigm Runtime (CLI × Desktop × Docker) · Security Second Brain</strong><br/>
    <strong>高性能轻量化自主攻防编排引擎 · Codex 范式统一单核运行时（CLI × 桌面端 × Docker 100% 能力等价与联动） · 安全第二大脑</strong>
  </p>
  <p>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-blue.svg" alt="Apache-2.0" /></a>
    <img src="https://img.shields.io/badge/Rust-21%20Crates-orange.svg" alt="Rust Workspace" />
    <img src="https://img.shields.io/badge/Desktop-Tauri%20v2%20%2B%20React%2019-38bdf8.svg" alt="Tauri v2" />
    <img src="https://img.shields.io/badge/Docker-handler--docker%201.5GB-0ea5e9.svg" alt="handler-docker" />
    <img src="https://img.shields.io/badge/Gateway-127.0.0.1%3A6520-10b981.svg" alt="Gateway 6520" />
    <img src="https://img.shields.io/badge/Egress%20Proxy-127.0.0.1%3A6521-06b6d4.svg" alt="Egress Proxy 6521" />
    <a href="docs/RELEASE_v0.9.0.md"><img src="https://img.shields.io/badge/Release-v0.9.0%20T93--T120-22c55e.svg" alt="Release v0.9.0" /></a>
  </p>
</div>

---

## Overview | 项目简介

**Handler** is a lightweight, evidence-first offensive security orchestration engine built in Rust and Tauri v2 for authorized penetration testing, CTF competitions, personal lab ranges, and compliant SRC research.

**Handler** 面向合法授权的渗透测试、CTF 竞赛、个人靶场与合规 SRC 研究，以 **「零薛定谔证据主义」**（进攻与裁决分离 + 三门控差分验证 + 证据 SHA-256 绑定）与 **版本化科研图谱（`handler.db`）** 为核心，解决传统 Agent 幻觉误报、越权放行、长程上下文漂移与多工具/多智能体割裂问题。

### v0.9.0 Key Highlights | 最新核心升级

* **Codex-Aligned Single-Core Protocol & Exclusive Write Leases (`handler-protocol`, `handler-server`, `T103`, `T113`)**: Unifies Thread/Turn/Item/Approval/AsyncTask/Evidence schemas across Desktop, CLI, and Docker with canonical `thread/compact/start`, persisted `expected_turn_id` turn steering, and exclusive thread write leases preventing dual-track concurrent commits.
* **Scoped Permissions, Full-Lifecycle Hooks & Hard TopicJail (`handler-policy`, `handler-tools`, `handler-exec`, `T97–T100`, `T107`, `T112`, `T115`, `T117`)**: Explicit `privilege_rank()` ceiling checks, immutable safety redlines, 15-event typed + external JSON stdin/stdout Hook runtime with post-rewrite revalidation, per-resource async RwLock tool scheduling, honest platform isolation readiness (`Unisolated` surfaced truthfully when OS namespaces are unavailable), and controlled retry strictly on structured `SandboxDenied`.
* **Domain-Scoped Memory, Compaction Circuit Breaker & 6-Point Crash Reconciliation (`handler-memory`, `handler-brain/migration.rs`, `T96`, `T101–T102`, `T111`, `T114`, `T116`)**: Budgeted `MEMORY.md` + on-demand `topics/*.md` with `indexNotUpdated` rebuild, two-phase external-lock consolidation leases, `blobs/<sha256>` large-output externalization, 3-failure compaction circuit breaker, tracked file Rewind boundaries, and non-destructive memory migration with rollback.
* **L1/L2/L3 Async Orchestration, Exact Skill Trigger, FlagSourceGuard Causal Chain & Claude×Codex UI (`handler-swarm/v090_collab.rs`, `skills.rs`, `ctf_ledger.rs`, `ctf_intake.rs`, `doctor.rs`, `T93–T95`, `T104–T110`, `T118–T120`, `UI-1–UI-6`)**: Exact `/slug` skill activation blocking URLs/paths, full Shell AST + exit-code + JEV FlagSourceGuard, SHA-256 attachment dedup + ADS/symlink rejection, dry-run `handler doctor --normalize-project`, fencing `TaskClaim` & bounded Mailbox, plus restrained progressive timeline, two-column `/` skill preview, `Ctrl+K` category pills, and honest approval/status presentation.

### v0.8.0 Key Highlights | 上一版本核心升级

* **ARTEX-Grade Pentest / SRC Mode (`PentestWorkbenchView.tsx`, `PureSituationGraph.tsx`, `pentest_store.rs`, `scope_parser.rs`, `T88–T90`)**: Removes the global top-bar situation graph button; SRC/pentest projects default to the Dashboard and expose the `测试项目` 5-view suite (`控制台` / `任务` / `发现` / `资产` + `新增企业` auto-claiming domain/IP/CIDR/ICP with keywords strictly as agent hints / borderless full-canvas `态势图` with top-left floating legend) while preserving CTF mode intact.
* **Three-Tier FTS5/BM25 Tactical Knowledge Base & 23 Ported ARTEX Skills (`handler-kb`, `TacticalKbView.tsx`, `skills/artex/*`, `kb/artex-taxonomy/*`, `T71–T74`)**: Pure-Rust SQLite FTS5 + BM25 bilingual search across `弹药` / `打法` / `负面情报` tiers, full CRUD, external KB add/remove/toggle/SHA-256 incremental sync, Agent 3-hook flywheel (preflight budget `3/2/2`, `kb_get` reuse tracking, Confirmed/reproduced auto-backfill preserving `hit_count`), plus 23 ported ARTEX skill directories and ATT&CK/CWE/WSTG taxonomy packs.
* **`:6521` Unified Egress Proxy, Deterministic Probes, AST `argv` Guard & CFI Hardening (`egress_proxy.rs`, `artex_probes.rs`, `artex_guard.rs`, `artex_coverage.rs`, `T75–T83`)**: Preserves `origIP:dstPort`, enforces `403 X-Handler-Scope-Blocked` ScopeGuard + audited compat-path + Traffic Replay Diff, adds `probe_body_contract` & MAD-based `verify_timing`, replaces regex shell allowlists with AST `argv` parsing + Turbo + 3-step sensitive target redline, caps Coverage Epochs at 4 rounds, and strips hidden HTML/comment prompt injections (`CVE-2026-151911`).
* **Agents Center (13 Built-in + Custom), Orca 5-State Sync, Multi-Host Ledger & CLI × Desktop Single-Config Parity (`AgentsCenterView.tsx`, `agents_registry.rs`, `orca_sync.rs`, `pivot_ledger.rs`, `v080_rpc.rs`, `v080_cmd.rs`, `T84–T87`, `T91–T92`)**: Adds `智能体` above `武器库` with 13 protected built-in roles (Overlay override + reset to `v1 built-in default`) and custom agent wizard with MCP/searchable `预载技能`; 5-state PTY hub + 5s reaper; `HostPivotLedger`, live `worker_count` (0 or 1–50) scaling, `.tar.zst` verified backup/restore; and single shared `<HANDLER_HOME>/config.toml` + `handler-server` JSON-RPC 2.0 parity across Desktop and CLI.

### v0.7.2 Key Highlights | 上一版本核心升级

* **Native Fused Cluster, Armory Projection & Hard Mode Boundary (`cluster_control.rs`, `worker_launcher.rs`, `ArsenalView.tsx`, `T52`, `T53`, `T56–T58`, `T65`)**: Enforces a hard boundary where `MasterWorker` runs internal preset subagents only and `Swarm` unlocks enabled external CLIs (Codex / Claude Code / CyberStrike / Grok / Antigravity CLI / OpenCode / OpenClaw / Pi / Hermes / DeepSeek Harness) plus Zero-Trust Remote Runners (15-min single-use tokens, CA fingerprint, Drain/Resume/Rotate/Revoke). Adds Armory Projection (`:6520/v1` + `:6522/mcp` + `minimal.md`/`guided.md` + `h.py` + `网关代理就绪` badge), stagnation-triggered zero-baggage `Reviewer` (auto-borrowing `judge`), blackboard lossless relay for single-turn external CLIs, Freeze/Unfreeze, false-positive Flag reopen, and per-group cost budget circuit breakers.
* **Bottom PTY External CLI Direct Launch, Real Brand Logos & 100× Terminal Performance (`host_pty.rs`, `arsenal.rs`, `BottomTerminalPanel.tsx`, `InteractivePtyTerminal.tsx`, `T54`)**: Launch enabled external CLIs directly from the bottom terminal `+` menu in isolated gateway environments (`:6520/v1` + `:6522/mcp`) with official brand logos, `0ms` CSS keep-mounted tab switching, rAF-batched `xterm` rendering, 16KB PTY read buffers, and live `接管输入 / 交还集群` + `Freeze / Unfreeze` controls. Unifies Windows CLI resolution (`resolve_cli_binary_path`) preferring `.exe` → `.ps1` → `.cmd` with PowerShell `-ExecutionPolicy Bypass` (eliminating `CMD.EXE` UNC errors for OpenCode/CyberStrike + `pushd` fallback), detects Codex Desktop/IDE bundles, `Antigravity CLI` (`agy.exe`), and `OpenClaw` (`openclaw.mjs`), removes `VS Code`, and refactors `Agent 网关` into fixed-height independently scrollable `已安装` & `未安装` windows.
* **Real Zero-Pollution `/btw` Companion Side Chat (`side_chat.rs`, `SideChatPanel.tsx`, `RightDrawer.tsx`, `tui_v072.rs`, `T55`)**: Ask questions mid-run via `/btw <question>` or the dedicated single-session monochrome `侧聊` drawer tab (`153px` Composer aligned with main chat, drag-and-drop & `+` upload, two-level cascading Mode/Model/Reasoning/Context popover, prompt presets, context ring, `Ctrl+B` in TUI) backed by real streaming LLM inference (`side_chat_ask` + `handler://side-chat-delta`) with read-only main context, auto-matched skills (`writeup-human-craft`), and 1-click **`注入主线指令` (Steer)** / **`沉淀到黑板` (Pin)** actions.
* **Codex App-Server Single-Core Unification (`handler-server`, `handler-cli attach`, `T51`)**: Elevates `handler-server` (`127.0.0.1:6522`) to the authoritative single-core daemon exposing `/rpc`, `/ws/rpc`, and L4 fault-shielded `/mcp` with the complete v0.7.2 JSON-RPC 2.0 protocol family (`thread/attach` by 6-char `#short_id`, `side_chat/*`, `cluster/*`, `browser/*`, `writeup/generate`, `flag/mark_false_positive`).
* **Modern Ratatui Brand TUI & Two-Tier Adaptive Conversation Naming (`tui_v072.rs`, `tui.rs`, `title.rs`, `T59`)**: Redesigned green-black TUI matching Desktop with centered **HANDLER** dot-matrix logo, interactive `/model` (model → mode → reasoning → context, 256K default), `/provider` (add custom provider), 2-step `/host` wizard matching `/model` (host + `+ Add SSH Host...` form → shell/scope synced to Desktop), color-coded `/mcp` & `/mcp verbose` server status view, 2-level `/skill` (`$` shortcut) searchable skills browser & enable/disable manager, full interactive CRUD wizards for `/route` (`/group`) routing groups and `/jev` judges (OS Keyring encrypted), Desktop-parity 3-source Project vs Independent (`~`) sidebar with 1:1 mouse-draggable & `[`/`]` border resizing, `d`/`Delete` deletion shortcuts with confirmation modal, `<2ms` workspace switching (`HandlerRuntime::with_workspace`), unbroken wrapped user message cards, zero-flicker 8-row scrollable `/` command palette, CJK IME hardware cursor positioning (`set_cursor_position` + `unicode_display_width`), collapsible terminal-native thinking (`Ctrl+T`) & tool calls (`Ctrl+O`), and shared two-tier adaptive conversation naming (`crates/handler-core/src/title.rs`).
* **Four-Layer Tool Engine (L1–L4) & Dual-Profile KV-Cache Stability (`code_mode.rs`, `speculative.rs`, `enrichers.rs`, `mcp_shield.rs`, `prompt_assembler.rs`, `h.py`, `T60–T64`, `T66`)**: Activates upgraded `minimal.md` & `guided.md` with byte-identical frozen KV-Cache prefixes and `<16K` State-Delta tails, warm Python L1 Code Mode (`h.http`, `h.re`, `h.mcp.*`, `h.submit_flag`, `h.blackboard`), zero-side-effect L2 PASTE read-only speculative prefetch, `<5ms` L3 Zero-Turn Enrichers (CVE/JWT/HTTP/Binary) + Plan Cache + zombie asset demotion, and L4 MCP parameter healing + transient retry + 3-failure circuit breaker.
* **Human-Craft Reproducible Writeups & Two-Level Browser State Persistence (`writeup.rs`, `skills/writeup-human-craft/SKILL.md`, `browser_state.rs`, `T67`, `T68`)**: Generates researcher-grade SRC & CTF Writeups grounded in `:6521` Raw HTTP exchanges (with `<-- [修改点]` highlights), redacted screenshots, SHA-256 Repro Gate verification, and `writeup_bundle.zip` export; pairs project-level login Profiles with thread-level `browser_state.json` snapshots and isolated per-challenge CTF Cookie Jars.
* **SRC 100× Deterministic Discovery Engine (`BaaRai/ARTEX`-Inspired), ScopeGuard Precision & Runtime Hardening (`assets_store.rs`, `assets.rs`, `h.py`, `enrichers.rs`, `agent.rs`, `docker.rs`, `tui.rs`, `state/mod.rs`, `kb/08-SRC/`)**:
  * **4D Coverage Frontier (`src_coverage_cells`)**: Tracks `(surface × risk_area × vector × actor)` in SQLite with `src_frontier_next` / `src_frontier_record`, enforcing Scanner-Failure Discipline (`degraded_err` never marked `clean`) and `DUP_BETTER` evidence upgrades, plus a `<=250`-token dynamic SRC frontier digest injected on every turn.
  * **Desktop Warm L1 `code_mode` + `h.src.*` SDK + L3 `SrcSurfaceEnricher`**: Wires the persistent Python Code Mode worker directly into Desktop with zero-dependency `h.src` primitives (`passive_recon` with CT fallback & 404 layer attribution, recursive `harvest_js` for Webpack chunks & SourceMaps yielding **9× route recall in 0.53ms**, zero-request `diff_identity` detecting BOLA/IDOR/BFLA/unauth/public-cache across 49 exchanges in **0.30ms**, deterministic `extract_source_surface`, 3-gate `compare_responses`, and `dedup_and_bind` anti-speculation gate), upgrades 6 built-in `src-*` skills, adds 4 new SRC skills (`src-coverage-orchestrator`, `src-greybox-source`, `src-differential-triage`, `src-cloud-cdn-surface`), and adds `kb/08-SRC/` (6 FTS5-indexed SRC playbooks).
  * **Zero-Friction Guardrails, Atomic Deletion, Host-First Routing & Lazy TUI**: Makes `ScopeGuard::check_command` command-intent-aware (zero false positives on local `cd /...` or source files while strictly blocking outbound targets and unifying `scope.md` + `target_scope` + `policy.json`), defaults project delete to full disk cleanup with `GraphStorePool::evict_under` + WSL `rm -rf` fallback, prunes top-level `container_*` schemas in non-CTF/non-Docker modes (`~420 tok/turn` saved, eliminating spurious Docker loops), fixes IDA/REA MCP Python runtime discovery, and switches CLI TUI startup to lazy Draft sessions (zero empty SQLite threads on open). See [docs/UPDATE_v0.7.2_SRC_100x.md](docs/UPDATE_v0.7.2_SRC_100x.md).

### v0.7.1 Key Highlights | 上一版本核心升级

* **Strict CTF One-Challenge-One-Folder & File/Shell Isolation (`topic.rs`, `workspace.rs`, `persistent_shell.rs`, `T36`, `T45`)**: Every CTF challenge binds its own `challenges/<category>/<run_id>/{attachments,work,artifacts,memory,writeups}` directory (with SHA-256 attachment snapshots, no symlink escape, no project-root fallback), persistent shell `cd` failures error loudly instead of running in a previous challenge's directory, plus WSL native POSIX paths, NTFS ADS filtering, and atomic `runs` reconciliation.
* **Real Execution Environment Display & Zero Silent WSL Fallback (`agent.rs`, `TaskWorkbenchView.tsx`, `hosts.rs`)**: Step timelines display the true backend (`WSL · kali-linux · Bash`, `Windows · PowerShell (Execd)`, `Execd · Bash`, `SSH · Bash`), explicitly selected WSL distros never silently fall back to Windows when stopped, WSL running status refreshes live (5s TTL), and `seccomp-tools` detection is fixed.
* **Per-Challenge Memory Isolation, `FlagSourceGuard` & Dedup (`shared_memory.rs`, `agent_modes.rs`, `T38`, `T44`, `T46`)**: `MemoryScope::Everywhere` hard-rejects `finding`/`flag`; ownership-scoped slug keys + SQLite transactions prevent cross-project overwrites; `flag{...}` hex bodies are preserved intact during title sanitization; interrupted empty runs no longer write false `Confirmed` session reports; CTF notes stay strictly private to each challenge; and `handler doctor --clean-memory` cleans contaminated rows while preserving lessons.
* **Real-Time 7-Category CTF Board & Situation/Attack Graph Hidden in CTF (`ctf_ledger.rs`, `CtfBoardPanel.tsx`, `App.tsx`, `RightDrawer.tsx`, `T39`, `T40`)**: Unified read-only `CtfLedger::read_board_snapshot()` across Desktop & `handler-cli ctf-board` with cross-category same-name isolation, live `handler://ctf-board-updated` sync, atomic `.handler/submissions.jsonl` receipts (`0ms` local dedup + auto-`closed` on `409 invalid_state`), and CTF-mode hiding of Global Situation / Attack Graphs.
* **SSH Password Auth, Encrypted Keyring Persistence, Test Connection & PEM Cleanup (`hosts.rs`, `host_pty.rs`, `persistent_shell.rs`, `AddSshHostModal.tsx`, `T47`)**: Supports System SSH Agent, Private Key, and Password auth with "Remember Password" encrypted in OS DPAPI/Keyring (never plaintext in `hosts.json`), zero-disk-password `EphemeralAskpass` for both background SSH pools and interactive PTY, live Test Connection, Clear Credentials, and automatic `ssh_keys_ephemeral/*.pem` cleanup on delete/clear/exit.
* **Explicit-Only Goal Mode, External MCP/L3 Hardening & Tool Alias Parity (`Composer.tsx`, `App.tsx`, `agent.rs`)**: Goal autonomous mode requires an explicit `GOAL` toggle or `/goal` command (never auto-triggered by normal chat URLs); `github-mcp` search tools auto-normalize `query`→`q`; `Bash`/`sh`/`powershell`/`lookup_kb` aliases unify seamlessly; and L3 anti-honeypot tags without pausing CTF platform targets.
* **CLI × Desktop 100× Runtime Parity, `ContestScheduler`, Orthogonal Prompts & CVE Auto-Hint (`state/mod.rs`, `engine.rs`, `contest_scheduler.rs`, `T37`, `T41–T43`, `T48–T49`)**: Desktop directly integrates `handler-execd` warm workers and `ReadOnlyToolCache` (`0ms` SHA-256 hits, **226.8× composite / 10,178.7× peak speedup**), shares `normalize_runtime_tool_name()` + `CveAutoHintHook` with CLI, and ships `ContestScheduler`, editable `4 Modes × 2 Profiles` (`minimal.md`/`guided.md`), RE 4-primitive pruning, destination-aware L2 CFI, and `scripts/lib/h.py`.

### v0.7.0 Key Highlights | 既往核心升级

* **Codex-Paradigm Unified Single-Core Runtime & Live Desktop ↔ CLI Linkage (`crates/handler-runtime`, `crates/handler-execd`, `crates/handler-server`, `crates/handler-cli`, `control_api.rs`)**:
  * Consolidates Handler Desktop, interactive `ratatui` CLI TUI, headless `handler exec`, and Docker containers onto one unified Rust runtime (`HandlerRuntime`) with real OpenAI-compatible SSE streaming ReAct, shared OS DPAPI/Keyring `secret://` resolution, JEV dual-lock verification, and shared SQLite `GraphStore` (`ChatMessageRecord` + `GraphNode`).
  * Auto-discovers Desktop's `handler.toml`, 83 built-in `skills/`, local `kb/`, and `prompts/` from any directory, and adds live loopback Desktop Control API endpoints (`GET /api/workspaces`, `POST /api/ui/focus` on `127.0.0.1:6522`) enabling `/projects`, `/desktop`, `/resume --last`, `!cmd` warm shell escape, and `handler exec --via-desktop`.
* **First-Principles 100× Performance Architecture (`handler-execd`, `LazyMcpBus`, `ReadOnlyToolCache`, `JoinSet` Parallel Batching, `handler bench`)**:
  * Combines persistent warm `handler-execd` workers (`~0.35ms` Windows / `6µs` Linux), zero-subprocess native Rust FS tools (`read_file`/`write_file`/`edit_file`/`list_dir`/`grep_files`), content-addressed SHA-256 `ReadOnlyToolCache` (`1.2µs` hits), parallel read-only tool `JoinSet` batching, `OnceLock` skill manifest caching, and Lazy MCP Turn-0 schema pruning (`~860 tok`, `-92%` vs eager dump).
  * Verified via built-in `handler-cli bench`: **233.3× composite latency speedup** and **10,508.7× peak speedup** on Windows (`853.7×` peak inside Linux container).
* **Unified `<1.6 GB` Docker Image `handler-docker` & TSecBench Container (`docker/handler-docker/`, `docker/tsecbench/`, `scripts/build_handler_docker.ps1`)**:
  * Ships `handler-docker:v0.7.0` (`1.507 GiB`) with a smart multi-mode entrypoint: interactive TTY opens full-screen Codex TUI; detached/Docker Desktop Run keeps alive serving JSON-RPC 2.0 App Server on `:6525`; CLI args pass through directly; `TSECBENCH_API_BASE` / `--smoke-check` auto-runs `bench-worker`.
* **Minimalist CTF Mode, Project Memory Isolation & `prtseek` 4-Stage JEV Pipeline (`workspace.rs`, `handler-swarm`, `shared_memory.rs`)**:
  * Enforces CTF directory layout (`challenges/`, `attachments/`, `work/`, `writeups/`), isolates project memory strictly per workspace, hides redundant Global Asset Graph in CTF mode in favor of the Challenge Progress Board, and integrates `Triage → Parallel Solvers → JEV Early-Stop + 3-Round Stall Circuit-Breaker → Writeup`.
* **Accurate Host Python Probe, Real-Time Sparklines, Operator Profile & LAN Red Team Collaboration (`hosts.rs`, `HostsView.tsx`, `profile.rs`, `team.rs`, `handler-collab`)**:
  * Replaces fragile `pip list` with Base64 `importlib.metadata` probing across Local Windows / WSL / SSH, adds 60s kernel ring-buffer CPU/Memory/Disk I/O Catmull-Rom waveforms, persistent Operator Profile (avatar + nickname), and Cobalt-Strike-style LAN Host/Peer team rooms with 6-char invite codes, Claim Locks, and strict Personal/Team view isolation.
* **Docked Multi-Format File Preview, Resilient Kali Pack Installer & Zero-Copy Native/Drag-Drop Upload (`WorkspaceFileEditorPane.tsx`, `tools_store.rs`, `Composer.tsx`, `lib.rs`)**:
  * Adds borderless docked multi-tab file viewing/editing (CodeMirror 6, Markdown tables, Image zoom/rotate, Chromium PDF Blob viewer, `mammoth` DOCX preview, Binary Hex inspector).
  * Hardens Kali scenario pack installation (non-interactive APT with 10-min fresh-index skip, live progress streaming, 10s heartbeat, `seccomp-tools` fix, and 1-click Cancel).
  * Upgrades file upload with a clean unclipped `+` floating menu (`上传文件`), uploaded file cards above the Composer, native WebView2 HTML5 drag-and-drop (`dragDropEnabled: false` restoring Chromium's real `Chrome_WidgetWin_1` `IDropTarget` + `+ 复制` cursor) with localized dashed drop zones (`松开以添加到对话`), recursive folder drop, native OS multi-file picker, and 2 MiB chunked streaming upload for large files (`>4 MiB`).

### v0.6.9 Key Highlights | 既往核心升级

* **100x Responsiveness, Zero-Orphan Exit & Minimal-RAM Architecture (`win_job.rs`, `commands.rs`, `lib.rs`, `App.tsx`)**:
  * Attaches Handler and all spawned children to a Win32 Job Object (`KILL_ON_JOB_CLOSE`) plus an out-of-band exit watchdog (`spawn_exit_watchdog`), guaranteeing instant exits with zero lingering PowerShell/WSL/MCP/OpenConsole processes.
  * Adds `30ms` IPC coalescing for high-frequency `WorkerOutput` / `ThoughtDelta` / `ContentDelta` streams, async debounced window-bounds persistence, `React.lazy` loading for heavy views, zero-idle polling across TitleBar / RightDrawer / HostsView (3s telemetry ONLY while on `概览`), and `AnimatePresence` unmounting of closed panels for near-zero idle memory.
  * Fixes Global Asset Graph & Research Flowchart freezes and dark-themes `<MiniMap>` (`#16171a`) to eliminate white-box artifacts.
* **Lightweight Built-In Chromium Browser, `:6521` OmegaProxy & Chromium-Parity DevTools (`hacker_browser.rs`, `HackerBrowserPane.tsx`, `BrowserDevToolsDock.tsx`, `BrowserSettingsPanel.tsx`)**:
  * Runs in an isolated WebView2 `data_directory` (eliminating `0x8007139F` and zero leakage from local Edge profiles) with Win32 Z-order promotion (`promote_embedded_child_webview_zorder`), resolving fullscreen/popover blackouts, capsule white borders, and viewport scaling.
  * Ships minimalist hacker-themed `handler://newtab`, multi-tab browsing, URL/search bar, find-in-page, zoom, device toolbar, screenshot, dedicated Download Manager (`BrowserDownloadsView.tsx`), Cookie/History import UI (`BrowserImportModal.tsx`), and unified `设置 → 集成 → 浏览器` integration.
  * Adds Chromium-style Extensions toolbar (pinning + custom shortcuts like `Alt+Shift+P` / `Alt+Shift+T`) with a built-in non-removable **OmegaProxy** plugin defaulting to `127.0.0.1:6521` (instant 0ms switching across `[直接连接]`, `[系统代理]`, `proxy (6521)`, `burp (8080)`, `yakit (8083)`; buggy `auto_switch` removed) and live traffic capture inside DevTools.
  * Ships Chromium-consistent 9-tab bottom-docked DevTools (`F12` + pop-out window: `元素`, `控制台`, `源代码`, `网络`, `抓包流量`, `性能`, `内存`, `应用`, `安全`) guarded by a dual-end `full_cdp_enabled` permission switch.
* **Windows Defender False-Positive Root-Cause Elimination (`build.rs`, `hacker_browser.rs`)**:
  * Removes external browser DPAPI/`os_crypt` credential-DB scraping and raw `.py` embedding in `build.rs`; verified Release `Handler.exe` via Windows Defender (`MpCmdRun.exe -Scan -ScanType 3`): **0 threats (`found no threats`)**.
* **Collaborator `4nubisr00t/Handler` 24 RE/PWN Skills Integration & Arsenal Overhaul (`skills/builtin/{pwn-*,re-*}`, `tools.rs`, `tools_store.rs`, `BrandIcons.tsx`)**:
  * Integrates **24 built-in RE/PWN skills** (12 `pwn-*` + 12 `re-*`), `kb/` additions, and RE toolchain setup scripts (`scripts/setup_re_toolchain.ps1`, `scripts/setup_re_wsl.sh`).
  * Expands full Kali + Handler arsenal tool discovery with **85+ official online brand logos**, adds 60s/120s backend caching + startup auto-sync (`handler://security-tools-updated`), and hardens Kali pack 1-click installation (`apt-get update || true` + `--fix-missing` + per-package fallback) with persistent bottom-terminal progress streaming.
* **VSCode-Style Bottom Docked Terminal, Unified TitleBar & Smooth Glide Animations (`BottomTerminalPanel.tsx`, `TitleBar.tsx`, `InteractivePtyTerminal.tsx`, `host_pty.rs`)**:
  * Transplants Terminal out of `RightDrawer` into a bottom docked panel toggled by a unified 3-button `18×18` TitleBar icon group (with direction chevron), featuring a clean two-row layout (`终端` & `Agent 输出流` capsule dock + up to **8** concurrent PTY session tabs).
  * Defaults `+` to WSL (`kali-linux`) when `WSL 作为主机` is enabled, uses an unclipped `PortalPopover` profile selector (`PowerShell` / `Cmd` / `Git Bash` / WSL / SSH), auto-closes on conversation switch, adds `220ms` `cubic-bezier(0.22, 1, 0.36, 1)` animations, fixes accidental double-click fullscreen on TitleBar buttons, and eliminates harsh white focus rings.
* **Complete 4-Tab Host Workspace (`主机`) (`HostsView.tsx`, `HostPoolSidebarSection.tsx`, `hosts.rs`)**:
  * Dedicated host sidebar (`← 返回` + full `执行主机池` for Local / SSH / WSL) paired with a 4-tab `这台主机` workbench: **`概览`** (live CPU/Mem/Disk sparklines), **`环境`** (90s-cached OS/Toolchains/full 2-column Python up to 2,000 & npm packages), **`终端`** (full-height PTY), and **`设置`** (rename, teammate permissions, default host/shell, WSL auto-connect, remove/disconnect).
* **CTF Per-Task Folder Isolation, Desktop Loopback Control API (`:6522`), CLI Parity & TSecBench Live Runner (`workspace.rs`, `control_api.rs`, `handler-cli`, `scripts/tsecbench_runner.py`)**:
  * `ProjectMode::Ctf` automatically isolates each task into its own top-level folder (`ws.task_work_dir(run_id)` + `artifacts/`) across `Bash` cwd, file tools, and prompt hints while keeping `ProjectMode::Src` shared.
  * Adds loopback-only Desktop Control API (`127.0.0.1:6522`: `/health`, `/api/workspaces/ensure`, `/api/tasks/{launch,status,cancel}`) with live UI synchronization, aligns CLI/Desktop config & `master-worker` routing (Codex CLI/Desktop model), and ships a 3-concurrency TSecBench runner with automatic Desktop/CLI fallback.

### v0.6.8 Key Highlights | 既往核心升级

* **Three First Principles & High-SNR Harness (`prompts/*.md`, `prompts/guided/*.md`, `ToolOutputCompactor`)**:
  * Refactors all 11 `prompts/*.md` templates into Minimal Goldilocks form (**-41.2% bytes**, KV-Cache-stable Layer-1 prefix) while shipping 11 step-by-step `prompts/guided/*.md` templates for 14B–32B / Flash models (`/small-model` instant toggle).
  * Introduces `ToolOutputCompactor` (`>4KB` automatic spill to `runs/<run_id>/blobs/<sha256>.txt` with header + head/tail + keyword summary) and progressive `/mcp <name>` schema mounting — achieving **-76.8% average token usage** and **+25.0% completion efficiency** across the `T23` 5-scenario Web/SRC benchmark.
* **Connected Papers-Style Resizable 3-Pane Asset Graph Workbench (`AssetGraphModal.tsx`, `asset-graph/*`, `assets_store.rs`)**:
  * Zero-dependency 60fps Verlet force-directed canvas + layered topology toggle, resizable/collapsible left hierarchy tree (`220–420px`) & right inspector (`320–520px`), 1-hop neighborhood highlight with 20% unrelated dimming, explicit `人工锁定 / 解锁` (`manual_override`) toggle, `L0–L3` business tiers, suspected honeypot amber dashed warning rings, full repro steps tab, and one-click copyable SRC standard report drawer.
  * Unifies top-bar & left-tree active vulnerability counts (`已确认 + 待复核`, hover breakdown), turns `待复核 N` into a live canvas + tree toggle filter, adds **`Human Confirmed`** / **`驳回`** verification actions (`asset_anchor_human_verify`), and auto-extracts URL parameters + 22 service/framework/AI fingerprints (`extract_asset_candidates_from_text`) while filtering filename false positives.
* **SRC Scoring Policy PDF Engine, JEV Clause Grading & Report Skills (`scoring_policy.rs`, `policy_grader.rs`, `doc_reader.rs`, `src-report-composer`, `ctf-writeup-composer`)**:
  * Extracts vendor SRC policy PDFs/Markdown (`BILISRC v1.8` etc., including multi-column & Kangxi-radical Unicode normalization) into `policy.json` (`<=150`-token redline summary), binding compact JEV clause grading (`45s` timeout + fallback router + diagnostic notes) and `ScopeGuard` deterministic prohibited-action blocks.
  * Upgrades `src-report-composer` to 100% 漏洞盒子/BILISRC form parity with deterministic zero-URL/zero-payload `漏洞简述` validation, and adds `ctf-writeup-composer` with `kb-mcp` archival linkage.
* **Embedded Hacker Browser (Persistent Proxy + Cookie Bridge) & TscanPlus Arsenal (`HackerBrowserPane.tsx`, `hacker_browser.rs`, `mcp_bus.rs`, `tools.rs`, `BrandIcons.tsx`)**:
  * Adds an embedded Tauri child-WebView **Hacker Browser** tab between Terminal & Subagents backed by an isolated persistent Chromium/WebView2 profile and an always-on local HTTP/HTTPS forward proxy (`127.0.0.1:18089`) with instant **Built-in Proxy / Burp 8080 / Yakit 8083 / Custom Proxy / Direct** switching, live traffic inspection, and 1-click Cookie (including `HttpOnly`) copy & workspace sync via native Agent tools (`hacker_browser_get_cookies`, `hacker_browser_navigate`, `hacker_browser_traffic`); retires redundant external browser MCPs (`playwright-mcp`/`hackbrowser-mcp`).
  * Integrates **TscanPlus (`无影`)** across both MCP Discover/Bus (`TscanPlus-mcp`, 46 tools with automatic binary CWD resolution & `v3.3+` host detection) and Arsenal Software/Tools (`TscanPlus`), featuring its official claw logo (`tscanplus.png`) alongside Handler's bespoke shield-neural icon (`handler-memory.png`) for built-in `memory-mcp`.
* **Unified Minimalist-Icon `/` Command Palette & Target-Bar Goal Auto-Activation (`SlashCommandPalette.tsx`, `Composer.tsx`, `state/v068.rs`)**:
  * Grouped monochrome wireframe `/` command palette (`/goal`, `/compact`, `/small-model`, `/plan`, `/btw`, `/teamwork`, `/mcp`, `/report` + mode-filtered `/<skill-slug>`).
  * Non-empty Composer target bar automatically activates `Goal` autonomous mode on send (`GOAL` capsule badge) with bidirectional `/goal <content>` sync.
* **5-Layer Anti-Honeypot & Anti-Indirect-Prompt-Injection Shield (`anti_honeypot.rs`, `<12ms` Pure Rust)**:
  * **L1**: zero-width/BiDi/homoglyph stripping + HTML comment & nested Base64 injection neutralization + `<untrusted_target_artifact sha256="...">` isolation; **L2**: CFI egress & reverse-shell hard-lock (**0% hijack rate**); **L3**: SimHash64 tarpit & bait detector with per-conversation isolated banners, deduplication & working `确认跳过` / `强制继续` resolution (`L3_RESOLVED`); **L4**: active baseline differential gate before JEV `Confirmed`; **L5**: host secret env & sensitive path isolation.
* **Minimal 4-Directory SRC Layout, Governance Guard & UI/UX Polish (`workspace.rs`, `shared_memory.rs`, `agent.rs`, `RightDrawer.tsx`, `ProjectOverview.tsx`, `useStickToBottomSpring.ts`)**:
  * Converges new SRC project roots to 4 business folders (`assets/`, `reports/`, `uploads/`, `runs/`) + `scope.md` + hidden `.handler/` with non-blocking breadth-first & lazy-loaded nested folder expansion (`list_workspace_dir`), plus hard write-protection guarding `scope.md`, `policy.json`, `AGENTS.md`, and `project_meta.json` from single-run Agent overwrites.
  * Fixes left/right splitter drag snap-back (allowing right workbench up to `1320px`), narrow-pane Composer overlap (`ResizeObserver`), streaming auto-scroll lock, project/standalone sidebar sync, portal-backed fullscreen Research Graph (`createPortal`), and isolated Docker NAT `bridge` approvals + global permission prompt fallback.
  * Replaces noisy inline memory lists with minimalist single-column rounded cards + centered `MemoryEditorModal` and quality hard gates.
* **`T01–T28` + 5 Micro-Benchmarks Acceptance Gate**: Full 12-crate workspace (`148/148` tests PASS) + `src-tauri` + frontend `tsc --noEmit && vite build` zero-error verified.

### v0.6.7 Key Highlights | 既往核心升级

* **SRC Combat Mode (`src` / `pentest` / `ctf` / `audit`), Deterministic Scope Guard & Precise `SkillRouter`**:
  * Project-level mode switching in both **New Project** and **Project Settings**, driving `scope.md` authorization guards, backpressure tuning, directory initialization (`assets/`, `runs/`, `memory/`, `reports/`, `uploads/`), and boilerplate-denylisted, word-boundary, intent-scored `SkillRouter` activation (plus Windows `\\?\` -> WSL path normalization).
* **Project-Level Master Asset Graph (全局态势图母图) & Real-Time Conversation Sync**:
  * Cross-conversation `asset_nodes`, `asset_anchors`, and `traffic_evidence` SQLite schema separating target assets from per-run exploration graphs, with deterministic `AssetNormalizer` deduplication, `manual_override` protection, Burp XML / HAR / `httpx` JSONL / `scope.txt` import, HTTP request/response timeline, JEV-only severity promotion, and real-time conversation sync (`report_asset` / `report_capability` / `report_finding` → `handler://asset-graph-updated`).
* **Dual-Layer Project Memory & Evidence-Driven Self-Evolution Engine**:
  * Extends `SharedMemoryEngine` with `session_report`, `global_asset`, and `lesson_learned` types, bidirectional Markdown mirrors (`memory/global_assets.md`, `memory/sessions/<run_id>.md`), guaranteed per-conversation typed/scoped session memory on every exit path, exponential decay governance, and `<= 1200 tokens` startup digest.
  * Introduces `crates/handler-brain/src/evolution.rs` & `kb_evolution.rs`: deterministic `SurpriseScore` gating, ReasoningBank positive/negative dual-track distillation, `KbSanitizer` zero-leak customer redaction gate, Diff proposal review + `.kb_history/` rollback + FTS5 incremental reindex, and `evolution_telemetry` bridge to `skillopt`.
* **18 Curated Security MCPs (Official Logos), 54 Built-In Skills & MCP Protocol Hardening**:
  * Expands Discover catalog from 12 to 18 curated MCPs (`burp-mcp`, `caido-mcp`, `pd-recon-mcp`, `cyberspace-map-mcp`, `github-mcp`, `hexstrike-mcp`) with official icons and ships 6 multi-asset SRC skills (48 → 54 built-in skills).
  * Hardens `StdioMcpTransport` (strict JSON-RPC `id` matching), `SseMcpTransport` (Streamable HTTP SSE + response validation), `osint_*` parameter aliases, and `mcp_call_server` stringified-JSON parsing + real `input_schema` feedback.
* **Composer Attachment Strip, Native Drag-Drop & Multimodal Vision**:
  * Compact Attachment Strip above the Composer top bar unifying Tauri native drag-drop, `+` multi-file picker, and `Ctrl+V` paste with `uploads/` SHA-256 deduplication, `doc_reader.rs` preview extraction, `<attached_files>` injection, and persisted `chat_messages.attachments_json`.
  * Native OpenAI-compatible Vision `image_url` payloads (with transparent plain-text fallback for non-vision models), rounded square image thumbnails with fullscreen lightbox above user bubbles, and clickable blue links for non-image files.
* **High-Stability Multi-Conversation Engine, Unbounded Loop, Real Usage & Live Compaction**:
  * Eliminates multi-conversation freezes/crashes and history loss (`PRAGMA mmap_size = 0`, `busy_timeout = 4000`, 14 async `spawn_blocking` Tauri commands, per-iteration `upsert_chat_message` checkpointing, instant async project deletion, non-blocking folder picker/opener, atomic WSL file writes, and 90s SSE chunk idle timeout with transient retries).
  * Fixes subagent content visibility (`TauriEventSink` real `run_id` + `AsyncLaneManager` sync), removes artificial 40-iteration caps (`Solo`/`MasterWorker`/`Swarm`), adds real API `usage` metering (`stream_options: { include_usage: true }`) and live in-memory context compaction (80% auto or manual).
* **MCP-First System Prompt Overhaul (`v0.6.7`)**:
  * Upgrades all 11 `prompts/*.md` templates and 5 Rust runtime prompt layers with ReAct brevity, parallel read-only batching, explicit MCP-first tool routing tables, `scratch/` batch scripting, chain-first prioritization, context-rich subagent delegation, and automatic startup upgrade of `~/.handler/prompts/*.md`.
* **Cohesive Matte Dark/Light UI, Gradient Text Fade & Silky Glide Animations**:
  * Borderless deep-black rounded center canvas (`#111112` inset into `#1c1c1e` surrounding rail), scoped center-only task tab bar (`welcome` / `project` / `task`), `.fade-text-right` / `.fade-scroll-right` smooth dissolve masks, silky 280ms width-glide expand/collapse animations for Left Sidebar & Right Drawer, unified capsule controls across `HostsView` & `AssetGraphModal`, and full Light Mode semantic color tokens (including high-contrast severity tiles on Global Asset Situation).
* **Pure Apache-2.0 Repository Governance, 90% Lighter Startup Bundle & `T01`–`T22` Benchmark Gate**:
  * Standardized `LICENSE`, `NOTICE`, workspace/desktop `Apache-2.0` metadata, Vite chunk splitting (~90% smaller startup JS), and design-doc exclusion rules.

### v0.6.6 Key Highlights | 既往核心升级

* **Unified Built-in Rust `memory-mcp` (`builtin://memory`) & 3-Stage Relaxed Hybrid Search**:
  * Retires legacy `npx @modelcontextprotocol/server-memory` (auto-migrating existing configs) in favor of zero-dependency Rust `SharedMemoryEngine` exposing `memory_search`, `memory_upsert_entity`, `memory_link_relation`, and `memory_read_graph`.
  * Three-stage relaxed retrieval pipeline eliminates `0 hits []` on long mixed CN/EN queries: Stage 1 technical entity + CJK 2-gram extraction with stopword filtering → Stage 2 FTS5 exact/OR + BM25 + optional `/v1/embeddings` RRF (`k=60`) → Stage 3 1–2 hop `[[slug]]` graph expansion + structured offline KB fallback.
  * Automatic post-JEV A-MEM write-back distills verified `Confirmed` findings (never `Raw` guesses) into long-term shared memory.
* **Target Health Backpressure (`TargetBackpressureController`) & Gentle Efficiency Guard**:
  * Per-origin 30s sliding-window health monitor automatically enters `Throttled` (drops scan cap to 1) on `>= 2` 502/503/429 or `>= 3` timeouts, and `CircuitOpen` (`TARGET_OVERLOADED_BACKOFF`, 500ms→2s backoff) when 502/503 ratio `>= 50%`.
  * MasterWorker default concurrency converges to **3 active workers** (Solo 0, Cluster 5 / max 8); `EfficiencyGuardState` drops noisy L3 enforcement for at most 2 gentle soft hints with 3 silent exemptions.
* **9 Promoted First-Class Cross-Server MCP Tools & 5-Source Real-Time `cve-mcp`**:
  * Normalizes `kali-mcp` across backend & UI, promotes 9 high-frequency tools (`cyberchef_magic`, `cyberchef_bake`, `cve_search_latest`, `cve_enrich`, `kb_search`, `memory_search`, `osint_recon`, `aig_audit`, `semgrep_scan`) to first-class schemas, and adds Zero-LLM runtime feature hints.
  * Upgrades `cve-mcp` (`cve_search_latest`) to a 5-source real-time federation (`cvelistV5` CVE Services API + OSV.dev + GitHub Advisory GHSA + CISA KEV/FIRST EPSS + NVD 2.0) with 15-minute short TTL.
* **Anti-Pollution `CapabilitySanitizer`, Unified 4-State Trust Counts & JEV Dual Locks**:
  * Abolishes loose stdout credential regex scraping; sanitizes credentials & normalizes/deduplicates endpoints via `CapabilitySanitizer`; enforces single-source-of-truth 4-state counts (`Total == Confirmed + Verify + Stale + Raw`) with `Raw` excluded from graph & JEV.
  * Pre-JEV wraps target responses in `<untrusted_target_artifact sha256="...">` against indirect prompt injection; Post-JEV deterministically verifies `evidence_quotes` verbatim in SHA-256 locked files (`JevHallucinationRejected` on fabrication).
* **Industrial Skill Bundles, Store Completeness & Zero-LLM `SkillRouter`**:
  * Upgrades 15 core built-in skills to full multi-asset bundles (`agents/trigger.yaml`, `assets/`, `references/`, `scripts/`) and completes `trigger.yaml` + `resource-manifest.json` across all 48 built-in skills.
  * Store GitHub/`skills.sh` installer recursively fetches complete skill directories via GitHub Trees API into `~/.handler/skills/installed/<slug>/`, runs `SkillBundleNormalizer` (`.handler/resource-manifest.json` + `.handler/auto-trigger.yaml` + WSL path mapping + runtime check) & A.I.G intent audit, and feeds unified `<2ms` `SkillRouter` auto-activation.
* **Safe Standalone Workspace Cleanup & 3-Pillar Home Experience（「实战」「指南」「接力」）**:
  * Deleting a standalone task terminates active subprocesses, closes SQLite handles, verifies canonical managed-root containment, and cleans its local folder — while project task deletion preserves user codebases 100%.
  * Upgrades the home welcome canvas into three interactive pillars: **实战（SCENARIOS）** visual gallery + modal, **指南（GUIDES）** 3-card interactive guide, and **接力（HANDOFF）** local folder picker / SSH server modal / Git audit prompt handoff.
* **Expanded Regression & Benchmark Suite (`T01`–`T16` + 5 Micro-Benchmarks)**: Verified in [docs/BENCHMARK_v0.6.6.md](docs/BENCHMARK_v0.6.6.md) (16/16 PASS).

### v0.6.5 Key Highlights | 既往核心升级

* **Full Reliability & Trust Defect Zeroing (`H-01` – `H-08`)**:
  * **Permission Ceiling & Env Allowlist (`H-07`)**: Enforces `PermissionCeiling` (`read_only < request_review < jev_auto < turbo`) across all tools, MCP servers, and external CLIs; fails closed (`Denied(ApprovalUiUnavailable)`) when no approval UI is attached; strips host secrets via `cmd.env_clear()` + allowlist and removes non-`Turbo` permission-bypass flags.
  * **Confirmed Process-Tree Teardown (`H-06`)**: Four-state lifecycle (`Running → Stopping → Stopped | Unknown`) backed by Windows `JobObject` / Unix `setsid` with idempotent cancel and real `wait()` exit receipts.
  * **Truthful Terminal Outcomes & Hash-Bound JEV (`H-04`, `H-05`)**: Unified `LaneOutcome` (`Succeeded / Failed / TimedOut / Cancelled / Unknown`, missing `exit_code` shown as `未知`, timeout preserves `partial_output` without counting as succeeded); four-state `VerificationState` (`Reported / ArtifactReadable / JevVerified / NeedsReverify`) bound to live file SHA-256 + `jev_verdict_id` with verdict history archiving on hash drift.
  * **Conflict-Aware MCP Restore, 4D CLI Matrix & Responses Fidelity (`H-08`, `H-02`, `H-03`)**: `0600` SHA-256 verified backups reporting `restored / conflicts / failed` on user mid-flight edits; 4-dimension external CLI matrix (`installed+version / routed / authenticated / verified`, invalidating on version upgrade); Responses `/v1/responses` explicit non-text input checking (`400 UnsupportedInput` / `X-Handler-Degraded`), `buffered: true` SSE keepalive/TTFT separation, and tri-state `TelemetryMetric`.
* **Unified Dual-End Orchestrator & Codex-Grade 6 Primitives (`H-01`)**:
  * Single `UnifiedSwarmOrchestrator` (`crates/handler-swarm/src/orchestrator.rs`) driving both Desktop (`TauriEventSink`) and CLI (`CliEventSink`) with 100% parity.
  * Full session lifecycle primitives: `spawn_agent`, `send_message` (inbox cue without burning an inference turn), `followup_task` (warm session reuse), `wait_agent`, `interrupt_agent` (soft interrupt preserving clues), `list_agents`, `close_agent`, plus explicit `fork_turns = all | none` (hard-locked to `none` for Observer, reviewers, and JEV adjudication to eliminate confirmation bias).
* **Unified `HostExecContext` & 15-Tool Native Rust `kali-mcp`**:
  * Expands in-process native Rust `kali-mcp` to 15 structured tools (`kali_host_exec`, `kali_web_fingerprint`, `kali_dir_fuzz`, `kali_sqli_three_gate`, `kali_jwt_cookie_audit`, `kali_http_raw_replay`, `kali_port_service_scan`, `kali_hash_identify_crack`, `kali_binary_triage`, `kali_disasm_symbols`, `kali_gdb_batch_probe`, `kali_python_poc_run`, `kali_artifact_extract`, `kali_net_diag`, `kali_env_capabilities`) over pure-LF `bash -s` stdin pipes.
  * Dual-path Cluster external CLI host consistency: WSL-native preferred with Windows `HostCommandWrapper` + `/mcp?profile=` fallback.
* **Cluster-Only External CLI Gate & MCP-Zero Role Profiles**:
  * Restricts external CLI subagents exclusively to **Cluster (`Swarm`)** mode (`EXTERNAL_AGENT_CLUSTER_ONLY` enforced across schemas, backend dispatch, and Composer UI) to eliminate Solo/MasterWorker HarnessTax.
  * Adds `/mcp?profile=<role>` role views (`web`, `re`, `ai_sec`, `osint`, `cluster_ext`, 10–15 curated tools) and `mcp_discover_tools(query, server_hint)` respecting `PermissionCeiling`.
* **Route Group Manager Refactor (`legion` / `judge` / `local`)**:
  * Consolidates legacy presets via idempotent v0.6.5 migration into 3 built-in core groups — **`legion`** (`delegent_tiered` explicit `Commander` + `Soldier` slots with one-click swap), **`judge`** (independent JEV adjudication), and **`local`** (air-gap/privacy fallback) — while preserving all user custom groups.
* **Offline Regression & Benchmark Suite (`crates/handler-bench`)**:
  * Zero-network `T01`–`T11` acceptance matrix (11/11 PASS) + 5 deterministic security micro-benchmarks verified in [docs/BENCHMARK_v0.6.5.md](docs/BENCHMARK_v0.6.5.md): **+20.0 pp** pass rate, **-77.8%** median latency, **-91.2%** HarnessTax tokens, **-94.3%** frontier model cost (`legion` split), and **0.0%** hallucination rate.

### v0.6.4 – v0.6.0 Highlights | 既往核心能力

* **Magpie-Style MCP Bus, 6 Native Security Engines & 48 Skill Bundles (`v0.6.4`)**: Unified `/mcp` router (Streamable HTTP + SSE + stdio), built-in Rust engines (`kali-mcp`, `cyberchef-mcp`, `cve`, `kb`, `docker`, `aig-mcp-scan`, `osint-mcp-server`, `jadx-mcp`, `trivy-mcp`, `semgrep-mcp`, `cloud-audit-mcp`), 48 Apache-2.0 skill bundles + `skills.sh` / GitHub non-blocking import & intent audit, Kali Tools Store, and `DOCKER_DAEMON_OFFLINE` one-click native fallback guard.
* **Multi-Hop Causal TDG Attack Graph & Docked Right Workbench (`v0.6.1`)**: 4–8 layer causal TDG graph (`TargetRoot → Surface → Capability → Finding/Verdict`), globally monotonic `execution_steps`, dual-tier Capabilities Backpack + Confirmed Findings, and 6-tab resizable right workbench (`总览 / 文件 / 攻击图 / 终端 / 子智能体 / 后台任务`).
* **Windows-First Host Pool, Native Knowledge Base & Shared Memory (`v0.6.0`)**: Zero-flash `PowerShell`/`Cmd`/`GitBash` + multi-distro WSL2 + SSH PTY terminals (`@xterm/xterm`), zero-Python SQLite FTS5 Knowledge Base (`~/.handler/kb/`), A-MEM atomic Markdown shared memory, DPAPI/Keyring secret vault, reversible privacy masking, and LAN Team Rooms (`/ws/team`).

---

## Architecture | 系统架构

```mermaid
flowchart TD
    UI["Tauri v2 Desktop (apps/handler-desktop)<br/>Welcome · TaskWorkbench · Built-in Chromium & DevTools · BottomTerminal · Hosts · Arsenal"]
    CLI["Headless CLI (crates/handler-cli) & Control API (:6522)<br/>run · swarm · orchestration · skills · brain · team · graph · TSecBench"]

    GW["Local Gateway (handler-gateway @ 127.0.0.1:6520)<br/>legion/judge/local Delegent Router · /v1/responses · /v1/messages · /mcp?profile="]
    SWARM["Unified Orchestrator (handler-swarm)<br/>6 Codex Primitives · fork_turns(all|none) · PermissionCeiling · ProcessTree H-06"]
    MCP["Native Rust MCP Bus (handler-mcp)<br/>15-Tool kali-mcp · cyberchef · cve · kb · docker · aig · osint · semgrep · trivy"]
    STORE["Research Graph & Master Assets (handler-store · handler.db)<br/>Asset Nodes & Anchors · Hash-Bound JEV · LaneOutcome · Gatyusha STALE"]
    JUDGE["Two-Stage Arbiter (handler-judge)<br/>Level-0 HardGate + Independent judge Group (fork_turns=none)"]
    BRAIN["Second Brain, Self-Evolution & Bench (handler-brain · handler-bench)<br/>Dual-Layer Memory · KB Evolution · SkillOpt · T01–T28 + 5 Micro-Benchmarks"]

    UI --> GW
    CLI --> GW
    GW --> SWARM
    GW --> MCP
    SWARM --> STORE
    STORE --> JUDGE
    STORE --> BRAIN
```

---

## Quick Start | 快速开始

### 1. Run Tests, Offline Benchmark & Build from Source

```powershell
# Run all Rust workspace tests (12 crates, including handler-bench T01-T28 & 5 micro-benchmarks)
cargo test --workspace

# Run T01-T28 regression matrix & quantitative benchmark report
cargo test -p handler-bench -- --nocapture

# Run Tauri v2 desktop backend tests
cargo test --manifest-path apps/handler-desktop/src-tauri/Cargo.toml

# Build React + Vite frontend
cd apps/handler-desktop
npm install
npm run build
```

### 2. Standalone Windows Installation (Production vs. Development Isolation)

Handler cleanly isolates your **production second brain (`~/.handler`)** from **development testing (`.handler-dev/`)**:

| Mode | Binary / Entry | Config & Data Directory |
| :--- | :--- | :--- |
| **Standalone Production** | `%LOCALAPPDATA%\Handler\Handler.exe` (Desktop `Handler.lnk`) | `%USERPROFILE%\.handler\` |
| **Isolated Development** | `.\scripts\dev_run.ps1` (`cargo run` / `tauri dev`) | `<repo-parent>\.handler-dev\` (`HANDLER_HOME`) |

Deploy the standalone Windows Release build (`--features custom-protocol`) and create Desktop + Start Menu shortcuts:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\install_local.ps1
```

Launch isolated development mode:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\dev_run.ps1
```

### 3. Codex-Paradigm CLI & Unified Docker Usage (`handler-cli` / `handler-docker`)

```powershell
# Launch interactive streaming TUI (auto-discovers Desktop's handler.toml, 83 skills & KBs)
handler-cli

# Resume latest shared SQLite session (CLI or Desktop)
handler-cli resume --last

# Non-interactive headless execution (or stream live inside Handler Desktop)
handler-cli exec "Audit ./app for auth bypass" --mode pentest --json
handler-cli exec "Analyze target" --via-desktop

# Focus running Handler Desktop live on current workspace & inspect CTF board / bench
handler-cli desktop
handler-cli ctf-board
handler-cli doctor --clean-memory
handler-cli bench

# Build & run unified handler-docker container (1.5 GB)
powershell -ExecutionPolicy Bypass -File .\scripts\build_handler_docker.ps1
docker run -it --rm -v ${PWD}:/workspace handler-docker:latest
docker run -d -p 6525:6525 -v ${PWD}:/workspace handler-docker:latest
```

---

## Benchmarks & Changelog | 量化基准与更新日志

* **v0.7.2 Release Notes**: [docs/RELEASE_v0.7.2.md](docs/RELEASE_v0.7.2.md)
* **v0.7.1 Release Notes**: [docs/RELEASE_v0.7.1.md](docs/RELEASE_v0.7.1.md)
* **v0.7.0 Release Notes**: [docs/RELEASE_v0.7.0.md](docs/RELEASE_v0.7.0.md)
* **v0.6.9 Release Notes**: [docs/RELEASE_v0.6.9.md](docs/RELEASE_v0.6.9.md)
* **v0.6.8 Release Notes**: [docs/RELEASE_v0.6.8.md](docs/RELEASE_v0.6.8.md)
* **v0.6.7 Release Notes**: [docs/RELEASE_v0.6.7.md](docs/RELEASE_v0.6.7.md)
* **v0.6.6 Quantitative Report**: [docs/BENCHMARK_v0.6.6.md](docs/BENCHMARK_v0.6.6.md)
* **Full Release History**: [CHANGELOG.md](CHANGELOG.md)

## License & Compliance Boundary | 开源协议与合规边界

* **Main Repository License**: **Apache License 2.0** (see [LICENSE](LICENSE) and [NOTICE](NOTICE)).
* **Optional External Skill Packs**: Third-party AGPL-3.0 skill packs (such as CyberStrike's 7,600+ skills) are **not** bundled into this Apache-2.0 repository. Users may optionally index and synchronize them at runtime into `~/.handler/skills/` via `handler skills sync-cyberstrike --source <path>`.
* **Authorized Security Use**: See [SECURITY.md](SECURITY.md) for strict scope and authorized-testing boundaries.
