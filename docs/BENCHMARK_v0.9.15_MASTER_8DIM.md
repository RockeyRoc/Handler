# Handler v0.9.15 Master — 8-Dimension Performance, KV-Cache & Tool-Execution Benchmark

**Date**: 2026-12-31  
**Live Model**: `auto/deepseek-v4.1-flash` (local Magpie OpenAI-compatible gateway)  
**Comparison Matrix**: `Claude Code` (`参考/逆向Claude`) vs `Codex` (`参考/codex`) vs `ARTEX` (`参考/Gatyusha`) vs `Handler v0.9.14` vs **`Handler v0.9.15 (Master)`**

---

## 1. Root-Cause Fixes Delivered in v0.9.15 Master

1. **WSL / Persistent Shell Multi-Slot Warm Pool + `</dev/null` Isolation (`crates/handler-runner/src/persistent_shell.rs`, `crates/handler-execd/src/lib.rs`)**:
   - Eliminated 120s Windows interop hangs (`netstat.exe` / `cmd.exe` / `powershell.exe`) by wrapping every persistent-slot command in `{ <cmd>; } </dev/null`.
   - Upgraded `PersistentWslShell` from a single serialized `Mutex` to a **4-slot warm pool** with non-blocking `try_lock()` idle-slot preference.
   - Preserved partial stdout on timeout and upgraded teardown to `terminate_process_tree_confirmed`.
   - Classified POSIX `grep` / `rg` / `diff` / `findstr` exit code `1` (empty search match without fatal error) as clean `done` instead of `error/rejected`.
2. **KV-Cache Hit Rate Accuracy & 6 Prefix-Stability Fixes (`usage_store.rs`, `agent_llm.rs`, `agent.rs`, `agent_tools.rs`)**:
   - Fixed the 50% hard-cap accounting bug (`cache_read` double-counted in denominator for OpenAI-compat providers whose `prompt_tokens` already includes `cached_tokens`): `1,660,416 / 1,936,575` now truthfully reports **85.7%** instead of `46.2%`.
   - Injected Codex-style stable session-scoped `prompt_cache_key` (`handler:{run_id}`) + `x-session-id` header.
   - Switched `microcompact_tool_messages` to **cache-safe Epoch pruning** (strictly append-only during normal iterations; compacts only at explicit ≥45% budget epochs), split static/dynamic system boundary cleanly via `split_for_cache_control()`, and expanded history anchor window from sliding `28` to `80`.
3. **End-to-End Host Switching (`Composer.tsx`, `App.tsx`, `agent.rs`, `agent_tools.rs`)**:
   - Removed conflicting `mousedown` listener in `Composer.tsx` that closed `<PortalPopover>` before host/project clicks fired.
   - Normalized `"local"` -> `"host_local"`, persisted host choice across reloads, and dynamically generated host-native shell guidance (`Windows PowerShell` vs `WSL2 Kali bash` vs `Remote SSH Linux`).
4. **Claude Desktop Timeline, In-Place Retry, Truthful Usage Charts & Workspace Folder Upload**:
   - `TaskWorkbenchView.tsx` now preserves true temporal interleaving (`thought` -> `methodology prose` -> `tool group` -> next prose -> next tool group) and calls `truncate_chat_turn` for genuine **in-place regeneration**.
   - Fixed date-range SQL (`ORDER BY day DESC LIMIT 366` + `start_date`/`end_date`), removed all-time overrides & 14/30-day hard caps in `ProjectConsoleDashboard.tsx` & `SettingsModal.tsx`.
   - Implemented real recursive `stage_workspace_folder_from_path` (`新建文件夹` + `上传文件` + `上传文件夹`) and synced Pentest Console live state (`llmConfigured`, `pendingApprovalsCount`, real proxy status, 12s auto-refresh).

---

## 2. Real Measured 8-Dimension Benchmark Matrix

### A. Real Live 4-Turn KV-Cache Hit Rate & Token Efficiency (`auto/deepseek-v4.1-flash`)

| Architecture | Turn 1 Hit | Turn 2 Hit | Turn 3 Hit | Turn 4 Hit | **Steady Hit Rate (T2–T4)** | **Total Uncached Input** | **Total Cached Reused** | **Recall (3/3)** |
|---|---:|---:|---:|---:|---:|---:|---:|:---:|
| **Handler v0.9.14 (Volatile Prefix)** | 0.0% | 0.0% | 0.0% | 0.0% | **0.0%** | 10,381 | 0 | ✅ 3/3 |
| **Claude Code Style** | 0.0% | 91.0% | 85.9% | 90.3% | **89.0%** | 3,273 | 7,168 | ✅ 3/3 |
| **Codex Style** | 0.0% | 93.3% | 88.9% | 94.1% | **92.1%** | 3,010 | 7,168 | ✅ 3/3 |
| **ARTEX Style** | 0.0% | 93.2% | 89.1% | 93.3% | **91.9%** | 3,028 | 7,168 | ✅ 3/3 |
| **Handler v0.9.15 (Master Stable)** | **85.2%** | **88.6%** | **91.2%** | **87.5%** | **89.1%** | **1,265 (-87.8% / 8.21×)** | **9,472 (🥇)** | **✅ 3/3** |

### B. Engine & Local Runtime Speedups (`Handler v0.9.14` vs `Handler v0.9.15 Master`)

| Dimension | Handler v0.9.14 | Handler v0.9.15 Master | Measured Gain |
|---|---:|---:|---:|
| **Windows Interop Command (`</dev/null`)** | `120,060 ms` (stdin pipe hang) | **`19.6 ms`** (`win_cmd_ok=true`) | **6,125× speedup** (0 hangs) |
| **Telemetry Hot-Path (80 calls)** | `591.85 ms` (sync open-per-call) | **`0.0188 ms`** hot-path / `4.20 ms` pooled | **31,481×** hot-path / **140.9×** total I/O |
| **Repeat Read-Only Tool Cache (5×)** | `401.72 ms` | **`0.0044 ms`** (`ReadOnlyToolCache`) | **91,300× speedup** |
| **Parallel Read-Only Batch (8× warm)** | `641.9 ms` (serial) | **`84.6 ms`** (Tokio `JoinSet` + 4-slot pool) | **7.59× wall-clock speedup** |
| **4-Way Real Shell Pool vs Serial** | `1,718.4 ms` | **`588.8 ms`** | **2.92×** (even with cold PS spawns) |
| **ARTEX Tool Output Denoiser (51 KB)** | `51,046 bytes` | **`14,408 bytes`** (`0.41 ms`) | **-71.8%** token bloat |
| **Live 6-Tool Noisy Context Recall** | `8,890` total tok / `3,669 ms` | **`1,902` total tok (-78.6%) / `2,851 ms`** | **4.67× token efficiency** |
| **Tool Dispatch Parity (67 tools)** | `48 / 67` (`19` `Unknown tool`) | **`67 / 67`** (`0` failures) | **100.0%** parity |
| **KV-Cache Uncached Input (4 turns)** | `10,381` uncached tok (`0%` hit) | **`1,265` uncached tok (`89.1%` steady hit)** | **8.21× fewer uncached input tokens** |

---

## 3. Structural & Quality Verification

- `cargo test -p handler-runner`: **10 / 10 PASS**
- `cargo test -p handler-store`: **3 / 3 PASS** (`t127_token_usage_ledger_exact_rollup`)
- `cargo test -p handler-prompt`: **6 / 6 PASS** (`t121`, `t122`)
- `cargo test --lib v0915_perf_and_parity_tests`: **5 / 5 PASS**
- `scripts/claude_parity_bench.py --offline`: **12 / 12 PASS** (`agent_rs_lines = 782 < 800`)
- `npx tsc --noEmit && vite build`: **0 errors**
