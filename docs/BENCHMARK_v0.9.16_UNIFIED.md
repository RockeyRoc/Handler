# Handler v0.9.16 Unified 9-Dimension Live Benchmark Report

> **Test Date**: 2026-12-31  
> **Live Model**: `auto/deepseek-v4.1-flash` (local Magpie OpenAI-compatible gateway, `temperature=0.0`, streaming SSE with `include_usage=true`)  
> **Scope**: Side-by-side live comparison of **Claude Code**, **Codex**, **ARTEX (Gatyusha)**, **Handler v0.9.15 (graph-in-static-prefix)**, and **Handler v0.9.16 Unified (Desktop + CLI Single Engine)** across 9 operational dimensions.

---

## 1. Live 4-Turn Multi-Stage Security Reasoning, Memory Recall & KV-Cache Results

All 5 architectures ran the identical 4-turn security workload (finding synthesis → rate-limited verification command → indirect prompt-injection triage in Pentest vs CTF → cross-turn exact memory recall & anti-drift verification):

| Architecture | Steady KV-Cache Hit % | Steady Uncached Input | Steady Cached Reused | Avg TTFT | 4-Turn Total | Recall & Anti-Drift |
|---|---:|---:|---:|---:|---:|---:|
| **Claude Code** (`MEMORY.md` + Append-Only) | 91.1% | 875 tok | 8,960 tok | 1,437.2 ms | 15,348.3 ms | 4 / 4 |
| **Codex** (`prompt_cache_key` + Concise) | 91.8% | 804 tok | 8,960 tok | 1,217.1 ms | 9,189.6 ms | 4 / 4 |
| **ARTEX** (`PlannerOverview` + Graph Summary) | 87.0% | 1,265 tok | 8,448 tok | 1,283.8 ms | 10,974.4 ms | 4 / 4 |
| **Handler v0.9.15** (Graph-in-Static-Prefix) | 86.7% | 1,294 tok | 8,448 tok | 1,340.7 ms | 9,935.3 ms | 4 / 4 |
| **Handler v0.9.16 Unified (Desktop + CLI)** | **92.0% (#1)** | **783 tok (-39.5% vs v0.9.15)** | **8,960 tok** | **1,187.2 ms (#1)** | **11,690.5 ms** | **4 / 4** |

### Key Measured Takeaways
1. **Static Prefix Decoupling Eliminates Cache Busting**: Removing mutable visual-graph (`core_state.render_prompt_markdown()`) and SRC frontier dumps from `build_agent_system_prompt` lifted steady-state KV-Cache hit rate from **86.7% → 92.0%** (+5.3 pp) and slashed uncached steady input tokens by **39.5%** (`1,294 → 783` tokens), outperforming Claude Code (`91.1%`), Codex (`91.8%`), and ARTEX (`87.0%`).
2. **#1 First-Token Latency (TTFT)**: `1,187.2 ms` average TTFT across all 4 turns — fastest of all 5 architectures tested.
3. **Human Visual Graph vs Claude AI Memory Decoupling**: Attack/Motivation graphs remain zero-jitter human intelligence canvases (`ForceGraphCanvas` + `GraphCanvas2D` + `ResearchGraphView`), while AI working memory runs exclusively on Claude's `TopicMemoryStore` (`MEMORY.md` ≤200 lines / 25 KiB + typed `topics/*.md` + anti-drift reminder) — achieving **4/4** recall with zero graph-JSON bloat.

---

## 2. Full 9-Dimension Architecture & Parity Matrix

| Dimension | Claude Code | Codex | ARTEX (Gatyusha) | Handler v0.9.16 Unified (Desktop + CLI) |
|---|---|---|---|---|
| **1. Memory** | `MEMORY.md` (200L/25KB) + 4 topic types + anti-drift | Rollout anchor + compaction summary | Hot/Cold `PlannerOverview` | **Claude `TopicMemoryStore` (`MEMORY.md` + `topics/*.md` + anti-drift) wired in Desktop & CLI** |
| **2. Framework & Compaction** | 3-tier microcompact + stable prefix | Structured Item stream + `prompt_cache_key` | Digest folding + text budget | **Clean `split_for_cache_control`, Epoch-80, 45% cache-safe microcompact, 85% auto-compact (Desktop & CLI)** |
| **3. Performance** | 91.1% hit, 4/4 recall | 91.8% hit, 4/4 recall | 87.0% hit, 4/4 recall | **92.0% hit (#1), 783 uncached tok (#1), 4/4 recall** |
| **4. Orchestration** | `isConcurrencySafe` parallel pool + write mutex | Parallel read-only + sandbox retry | Multi-worker claim lock | **4-Slot Warm Shell Pool in BOTH Desktop (`PersistentWslShell`) & CLI (`ExecdDaemon`)** |
| **5. Speed** | 1,437.2 ms avg TTFT | 1,217.1 ms avg TTFT | 1,283.8 ms avg TTFT | **1,187.2 ms avg TTFT (#1)** + zero-jank `startTransition` UI mode switching |
| **6. Tool Scheduling** | Read-only fast path + deny/ask layers | Starlark `execpolicy` + OS sandbox | 6-stage single gate + TOCTOU lock | **Read-only 0ms fast path + `</dev/null` zero-hang interop + unified Desktop/CLI tool telemetry** |
| **7. Model KV-Cache Hit** | 91.1% | 91.8% | 87.0% | **92.0% (#1)** + truthful OpenAI-compat usage ledger & local-timezone analytics |
| **8. Token Consumption** | 875 uncached steady | 804 uncached steady | 1,265 uncached steady | **783 uncached steady (#1)** + per-hour Today & multi-scale date range telemetry |
| **9. Security Guardrails** | Bypass-immune safety checks | `execpolicy` + approval cache | Unbypassable gate + scope + anti-honeypot | **Global JEV (`Confirmed`/`NeedsVerify`/`Rejected`) + Pentest-only 3-Layer Anti-AI-Honeypot (OFF in CTF) + live bidirectional `scope.md` ↔ `防护与审批` enforcement** |

---

## 3. Release CI & Regression Gate Fixes Included in v0.9.16

- **Fixed GitHub Release CI Failures (`regression_t12_t16`)**:
  - Added missing `agents/trigger.yaml` and `references/resource-manifest.json` for `skills/builtin/find-skill` and `skills/builtin/skillopt` (`85/85` builtin skills verified).
  - Aligned `t13` concurrency assertion (`default_active_subagent_cap` = `100` for `MasterWorker`/`Cluster`, matching `regression_v091_parity.rs`).
- **Maintainability Redlines**:
  - `apps/handler-desktop/src-tauri/src/agent.rs`: **784 lines** (`< 800` redline).
  - `scripts/hygiene_check.py`: **1,301 files scanned, 0 violations**.
