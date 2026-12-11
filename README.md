<div align="center">
  <img src="apps/handler-desktop/src/assets/handler-logo.png" alt="Handler Logo" width="84" />
  <h1>Handler v0.6.1</h1>
  <p>
    <strong>Autonomous Offensive Security Orchestration Engine · Multi-Hop TDG Causal Graph Workbench · Security Second Brain</strong><br/>
    <strong>高性能轻量化自主攻防编排引擎 · 多跳因果攻击图工作台 · 安全第二大脑</strong>
  </p>
  <p>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-blue.svg" alt="Apache-2.0" /></a>
    <img src="https://img.shields.io/badge/Rust-11%20Crates-orange.svg" alt="Rust Workspace" />
    <img src="https://img.shields.io/badge/Desktop-Tauri%20v2%20%2B%20React%2019-38bdf8.svg" alt="Tauri v2" />
    <img src="https://img.shields.io/badge/Gateway-127.0.0.1%3A6520-10b981.svg" alt="Gateway 6520" />
  </p>
</div>

---

## Overview | 项目简介

**Handler** is a lightweight, evidence-first offensive security orchestration engine built in Rust and Tauri v2 for authorized penetration testing, CTF competitions, personal lab ranges, and compliant SRC research.

**Handler** 面向合法授权的渗透测试、CTF 竞赛、个人靶场与合规 SRC 研究，以 **「零薛定谔证据主义」**（进攻与裁决分离 + 三门控差分验证）与 **版本化科研图谱（`handler.db`）** 为核心，解决传统 Agent 幻觉误报、长程上下文漂移与多工具/多智能体割裂问题。

### v0.6.1 Key Highlights | 核心特性

* **JEV Dual-Track Defense & Composer Permission Selector (`🔒 请求批准` / `🛡️ JEV 裁决` / `⚠️ Turbo`)**: Decouples Track B pre-execution safety gating (with 15s JEV judge timeout & automatic human-approval degrade) from Track A post-execution anti-hallucination verification + capability extraction (always ON in all modes including Turbo).
* **Docked Right Workbench Panel (`总览` / `文件` / `攻击图` / `终端` / `子智能体` / `后台任务`)**: Replaces full-screen overlay drawers with a 6-tab resizable right-docked panel (`360px–680px`, 120fps rAF splitter) so chat, Composer, and sidebar remain fully interactive side-by-side.
* **Windows Docker PTY & Volume Mount Fix**: Strictly resolves `docker.exe` on Windows (eliminating `os error 193`), strips `\\?\` UNC prefixes before `-v <host_path>:/work`, and runs 2.5s daemon/image preflight checks with one-click image pull guidance.
* **Multi-Hop Causal TDG Attack Graph, Typed Steps & Capabilities Backpack**: 4–8 layer causal attack graph (`TargetRoot → Surface → Capability → Finding/Verdict`, default 6–15 core nodes with click-to-drilldown), globally monotonic `global_seq` typed steps (`plan`/`recon`/`action`/`exploit`/`verify`/`pivot`/`verdict`), and dual-channel Capabilities Backpack + Confirmed Findings auto-lit by agent reporting and Track-A JEV extraction.
* **Non-Blocking GitHub Skill Pull & 6-Dimensional Model Persistence**: Async cancellable single-file `registry.json` / raw fetch (8s connect / 25s timeout, concurrency ≤ 4, mirror fallback & offline snapshot) plus `Session > Project > Global` 6-dim parameter persistence (`model_id`, `subagent_model_id`, `effort`, `context_tier`, `mode`, `jev_guard_mode`).

### v0.6.0 Foundation | 基础特性

* **Windows-First Host + Dynamic WSL-as-Host Pool (`主机`)**: Zero WSL errors on clean Windows machines (`PowerShell` / `Cmd` / `GitBash`), plus optional multi-distro WSL management with UTF-16LE `wsl.exe -l -v` probing and safe `Connect on launch`.
* **Rust Native Knowledge Base MCP (`知识库`)**: Zero-Python native `kb_search`/`kb_read`/`kb_create`/`kb_update`/`kb_delete`/`kb_rebuild_index` tools backed by SQLite FTS5, 13-direction auto-bootstrap (`~/.handler/kb/`), external KB hot-mounting, and fault-tolerant offline rebuild.
* **3-Layer Prompt Assembler & Multi-Agent Shared Memory (`shared_memory`)**: KV-cache-friendly 3-layer prompts, dedicated `Read`/`Write`/`Edit`/`Glob`/`Grep` + `PreToolUse` approval cards, and atomic Markdown shared memory with `Confirmed`+`evidence_path` anti-hallucination gate and bidirectional `[[slug]]` spreading.
* **True 4-Mode Architecture & Orca CLI (`Quick` / `Solo` / `MasterWorker` / `Cluster`)**: Cleanly isolated toolsets, Coordinator + Worker (`bounce <= 3`) + read-only `Observer` verification, DAG Decision Gates with strict auth, `sapper-v2` `POST /v1/messages` Anthropic<->OpenAI bridge, `env_isolated` launchers, and `handler-cli orchestration`.
* **38 Built-in Apache-2.0 Skills, Overview Popover & ClawsGO Motion UI**: Compile-time embedded 38 skills (~64 KB) auto-extracted on first boot, `@[skill:SLUG|LABEL]` chips, top-right `Overview` + lazy `SubagentDrawer`, `motion` 4-layer transitions (`animate-none!` mode menu, `ShimmerText`, escape-locked `useStickToBottomSpring`), and anti-white-flash startup.

* **Zero-Flash Execution & Persistent Shell Pool (`主机`)**: Suppresses background Windows console flashes (`CREATE_NO_WINDOW`), pools persistent WSL2 Kali / Linux / SSH bash sessions (`<20ms` command latency), and manages remote SSH targets with DPAPI-encrypted private keys and `~/.ssh/config` sync (`HostsView`).
* **Three-Tier Memory & Concise Milestone Tree**: Combines L1 `session_messages`, L2 `core_state_blocks`, and L3 `agent_messages` with active-window token accounting + auto-compaction (`handler://context-updated`), while keeping the research tree clean with milestone nodes and an Execution Trace Drawer.
* **Autonomous CyberStrike Loop & True 4-Mode Differentiation**: Anti-Premature-Stop Guard, 3-stall Anti-Stall Pivot, 3-trigger JEV anti-hallucination arbitration, and cleanly isolated `Fast` / `Solo` / `MasterWorker` / `Swarm` modes.
* **Non-Destructive Dual-Mode Agent Wiring**: Coexists safely alongside existing local gateways via `env_isolated` default wiring or `global_takeover` with `agent_stash.json` lossless restore and real drift detection (`ArsenalView`).
* **Minimalist Welcome & Layered Execution Stream**: Left-aligned greeting + asymmetric 3-card Bento starter (`WelcomeView`) + collapsible `<think>` deep-thinking block, coalesced `TaskStreamEvent` phases, grouped step capsules, and grounded `writeup.md` export (`TaskWorkbenchView`).
* **Unified `:6520` Gateway, Routing CRUD & Privacy Masking**: Local OpenAI/Anthropic-compatible gateway with 5 routing strategies, DPAPI/Keyring secret asset inventory, reversible masking for private IPs/Cookies/Bearer/PEM keys, and air-gap safe updates (`Settings -> About`).

---

## Architecture | 系统架构

```mermaid
flowchart TD
    UI["Tauri v2 Desktop (apps/handler-desktop)<br/>WelcomeView · TaskWorkbenchView · RightDrawer · Arsenal · Settings/About"]
    CLI["Headless CLI (crates/handler-cli)<br/>run · swarm · skills · skill-opt · brain · team · graph"]

    GW["Local Gateway (handler-gateway @ 127.0.0.1:6520)<br/>5-Strategy Router · DPAPI/Keyring Vault · PrivacyMasker · Air-Gap Lock"]
    SWARM["Multi-Agent Swarm (handler-swarm)<br/>MasterWorker · ConPTY + WSL2 Kali tmux · Sapper-v2 Envelope"]
    STORE["Research Graph (handler-store · handler.db)<br/>Zero-Schrödinger Guard · Gatyusha STALE · CompactionAnchor"]
    JUDGE["Two-Stage Arbiter (handler-judge)<br/>Level-0 HardGate + TypeSafe JEV / General LLM / Local Strata"]
    BRAIN["Second Brain (handler-brain · brain.db)<br/>FTS5 Recall · SkillOpt-Sleep · Skill Library Manager"]

    UI --> GW
    CLI --> GW
    GW --> SWARM
    SWARM --> STORE
    STORE --> JUDGE
    STORE --> BRAIN
```

---

## Quick Start | 快速开始

### 1. Run Tests & Build from Source

```powershell
# Run all Rust workspace tests (11 crates)
cargo test --workspace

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

Deploy the standalone Windows build and create Desktop + Start Menu shortcuts:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\install_local.ps1
```

Launch isolated development mode:

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\dev_run.ps1
```

### 3. CLI Usage & Hardware Profiles

```powershell
# Initialize an isolated workspace
cargo run -p handler-cli -- init my-ctf-target

# Run solo autonomous verification with 512K context budget
cargo run -p handler-cli -- run `
  --workspace $env:USERPROFILE\.handler\workspaces\my-ctf-target `
  --target http://127.0.0.1:8000 `
  --goal "Verify SQLi differential and capture evidence" `
  --group profile_5080_groy_m `
  --mode solo --effort high --context 512K

# Export Mermaid research graph
cargo run -p handler-cli -- graph <run_id> --workspace $env:USERPROFILE\.handler\workspaces\my-ctf-target --format mermaid
```

---

## License & Compliance Boundary | 开源协议与合规边界

* **Main Repository License**: **Apache-2.0** (see [LICENSE](LICENSE)).
* **Optional External Skill Packs**: Third-party AGPL-3.0 skill packs (such as CyberStrike's 7,600+ skills) are **not** bundled into this Apache-2.0 repository. Users may optionally index and synchronize them at runtime into `~/.handler/skills/` via `handler skills sync-cyberstrike --source <path>`.
* **Authorized Security Use**: See [SECURITY.md](SECURITY.md) for strict scope and authorized-testing boundaries.
