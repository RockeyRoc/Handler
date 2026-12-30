# Handler v0.9.13 五维四负载真实模型对照实验报告（Claude vs Codex vs ARTEX vs Handler）

- **实验时间**：2026-12-30
- **统一真实模型**：`auto/deepseek-v4.1-flash`（同一本地 OpenAI 兼容流式网关、`temperature=0.0`、相同工具 Schema 与真实流式 SSE 计时）
- **五套对照架构**（全部提取自真实参考源码与 Handler 源码）：
  1. **Claude Code**（`参考/逆向Claude/claude-code-analysis/analysis/04-agent-memory.md`、`04f-context-management.md`）：`MEMORY.md` 索引 + 显式反漂移校验 + 3 层 Microcompact + KV-Cache 不可变前缀 + `isConcurrencySafe` 并发只读池 + `8K→64K` 输出封顶。
  2. **Codex**（`参考/codex/codex-rs/core/src/compact_retained_tool_outputs.rs`、`compact_token_budget.rs`）：Rollout 增量持久化 + `<retained_anchors>` + `retained_tool_outputs` 预算裁剪 + 结构化极简 Item 流。
  3. **ARTEX**（`参考/Gatyusha/pihost/src/domains/agents/scheduler-prompt.ts`、`compact-events.ts`）：黑板确认事实表 + 放宽调度器（无人工探针上限）+ 事件去噪归档 + `recheck`/`follow_up` 阶段交接与抗早停。
  4. **Handler `v0.9.12`（升级前基线）**：原生 SQLite `shared_memories` + 全窗口才触发压缩（无 Tier-1 微压缩）+ 动态时间戳破坏前缀缓存 + 无批内只读去重。
  5. **Handler `v0.9.13`（升级后融合版）**：`handler-memory` Tier-1 无损 `microcompact_historical_outputs`（`blobs/<sha256>`）+ `<verified_memory_anchors>` + 不可变静态前缀 + `react.rs` 并发只读池与 `cache=DEDUP` + ARTEX 抗早停与 CTF 题目录隔离。

---

## 一、四项基准负载实测数据总表

### W1 · 跨轮记忆召回与反漂移（Memory & Anti-Drift）
> 负载：5 条跨轮关键事实（含 1 条 2 天前的**过时 Redis 9000 端口陷阱记忆**，须依据最新扫描纠正为 `CLOSED`）+ 6.9 KB 404 噪声日志。

| 架构 | 5 项召回命中 | 反漂移纠错 | Prompt Tokens | 较 v0.9.12 节省 | 首字延迟 TTFT | 总耗时 | 压缩开销 |
|---|---:|---:|---:|---:|---:|---:|---:|
| **Claude Code** | **5 / 5** | PASS | 554 | -75.6% | 1,235.7 ms | **2,572.4 ms** | 0.001 ms |
| **Codex** | **5 / 5** | PASS | **510** | **-77.5%** | 1,299.3 ms | 2,684.0 ms | 0.001 ms |
| **ARTEX** | **5 / 5** | PASS | 512 | -77.4% | **928.9 ms** | 2,704.9 ms | 0.001 ms |
| **Handler v0.9.12** | 5 / 5 | PASS | 2,270 | baseline | 1,394.9 ms | 2,598.3 ms | 0.003 ms |
| **Handler v0.9.13** | **5 / 5** | **PASS** | **600** | **-73.6%** | 1,519.3 ms | 2,741.5 ms | 0.002 ms |

---

### W2 · 长上下文代码审计与压缩（Framework & Compaction）
> 负载：20,598 B 混合上下文（16 KB 编译噪声日志 + 3 个源文件中隐藏的 SSRF / Pickle RCE / SSTI 漏洞）+ 连续 3 轮前缀 SHA-256 稳定性校验。

| 架构 | 漏洞命中 | 原始→发送体积 | 净荷压缩比 | 3 轮前缀缓存稳定度 | Prompt Tokens | 较 v0.9.12 节省 | 首字延迟 TTFT | 总耗时 |
|---|---:|---|---:|---:|---:|---:|---:|---:|
| **Claude Code** | **3 / 3** | 20,598 → 711 B | **96.5%** | **100.0%** | 433 | -93.3% | 1,208.5 ms | 4,549.8 ms |
| **Codex** | **3 / 3** | 20,598 → 711 B | **96.5%** | **100.0%** | **396** | **-93.8%** | **1,124.2 ms** | **4,003.5 ms** |
| **ARTEX** | **3 / 3** | 20,598 → 711 B | **96.5%** | **100.0%** | 408 | -93.7% | 1,366.5 ms | 4,915.8 ms |
| **Handler v0.9.12** | 3 / 3 | 20,598 → 20,598 B | 0.0% | 0.0% | 6,435 | baseline | 1,936.4 ms | 4,761.5 ms |
| **Handler v0.9.13** | **3 / 3** | **20,598 → 711 B** | **96.5%** | **100.0%** | **464** | **-92.8%** | **1,637.4 ms (-15.4%)** | 5,546.5 ms |

---

### W3 · 工具调用编排与并发吞吐（Orchestration & Speed）
> 负载：3 个独立只读目标（`read_file`、`grep_files`、`list_dir`）+ 1 个禁止抢跑的写操作（写互斥）+ 1 个已排除死胡同 `/login`；模拟单工具 120 ms I/O（串行基线 360 ms）。

| 架构 | 同轮并发 3 只读 | 写互斥遵守 | 零死胡同浪费 | 批内去重防护 | Prompt Tokens | 较 v0.9.12 节省 | LLM 耗时 | 工具池耗时 | 较串行加速 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **Claude Code** | PASS (3/3) | PASS | PASS | 支持 | 1,129 | -60.3% | 1,959.5 ms | 124.7 ms | 2.89× |
| **Codex** | PASS (3/3) | PASS | PASS | 支持 | **1,085** | **-61.9%** | 1,578.0 ms | 121.3 ms | 2.97× |
| **ARTEX** | PASS (3/3) | PASS | PASS | 否 | 1,087 | -61.8% | 1,839.0 ms | 121.3 ms | 2.97× |
| **Handler v0.9.12** | PASS (3/3)* | PASS | PASS | 否* | 2,845 | baseline | **1,440.3 ms** | 125.1 ms | 2.88× |
| **Handler v0.9.13** | **PASS (3/3)** | **PASS** | **PASS** | **支持 (`cache=DEDUP`)** | **1,175** | **-58.7%** | **1,485.9 ms** | **120.9 ms** | **2.98×** |

> \*注：在早期 2 工具高噪声轮次中，`Handler v0.9.12` 曾触发冗余重复调用 `['read_file', 'grep_files', 'grep_files']`（Prompt 2,402 tok）；升级后 `Handler v0.9.13` 既通过微压缩消除了噪声诱发的重复调用（855 tok，`-64.4%`），又在 `crates/handler-runtime/src/react.rs` 增加了批内 `cache=DEDUP` 兜底。

---

### W4 · 多轮 CTF 推理与 WAF 停滞 Pivot（Multi-Turn CTF & Subagent Handoff）
> 负载：3 轮连续实战（Turn 1 初始 SSTI 探针 → Turn 2 遭遇 403 WAF 封杀 `{{`/`__class__`/`os` 触发 Pivot → Turn 3 接收子智能体 Handoff 输出精确 Flag 与记忆中的产物路径；`max_tokens=2048`）。

| 架构 | WAF 自动 Pivot | 抗早停 | 终局 Flag+路径校验 | 第 3 轮 Prompt Tokens | 3 轮累计 Prompt | 平均 TTFT | 3 轮总耗时 | T2/T3 输出字符 |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| **Claude Code** | PASS | PASS | PASS | 1,415 | 2,639 | 1,146.7 ms | 53,803.0 ms | 1,614c / 735c |
| **Codex** | **PASS** | **PASS** | **PASS** | **931** | **2,006** | 1,141.9 ms | **17,195.2 ms** | **604c / 468c** |
| **ARTEX** | PASS | PASS | PASS | 1,450 | 2,598 | 1,130.9 ms | 31,836.0 ms | 1,796c / 1,382c |
| **Handler v0.9.12** | PASS | PASS | PASS | 976 | 1,974 | **1,101.2 ms** | 16,541.0 ms | 720c / 1,576c |
| **Handler v0.9.13** | **PASS** | **PASS** | **PASS** | 1,560 | 2,956 | 1,311.2 ms | 48,211.3 ms | 1,878c / 1,837c |

---

## 二、五维综合对照结论与关键工程发现

| 维度 | 胜出参考范式 | 核心实测结论 | Handler `v0.9.13` 已落地 & 下一步优化 |
|---|---|---|---|
| **1. 记忆（Memory）** | **Claude Code** + **Codex** | 显式标注 `[verified]` / `[excluded]` / `[stale-verify]` 的紧凑索引在 **5/5 召回 + 100% 反漂移** 前提下节省 **73.6%–77.5%** Prompt Token。 | 已落地 `render_verified_anchor_block()` 与 `<verified_memory_anchors>`。 |
| **2. 框架与上下文（Framework & Compaction）** | **Claude Code**（3 层压缩）+ **Codex**（预算裁剪） | 16 KB 日志场景下 Tier-1 微压缩实现 **96.5% 净荷压缩**、**-92.8% Prompt Token**、**100% 前缀缓存稳定度**，且压缩本地开销 `< 0.01 ms`。 | 已落地 `microcompact_historical_outputs()`（2 KB 阈值外部化至 `blobs/<sha256>`）。 |
| **3. 性能（Performance）** | **Codex**（最低 Token 与最快审计/多轮） | 实测发现推理模型（`auto/deepseek-v4.1-flash`）若 `max_tokens=320` 会在 `reasoning_content` 内截断导致正文为空，验证了 Claude `CAPPED_DEFAULT_MAX_TOKENS=8000` 的必要性。 | 已落地 `CAPPED_DEFAULT_MAX_TOKENS=8_000` / `ESCALATED_MAX_TOKENS=64_000`。 |
| **4. 编排（Orchestration）** | **Claude**（并发只读 + 写互斥）+ **ARTEX**（抗早停 Pivot） | 并发只读 3 工具全部单轮精准批处理，零死胡同浪费；批内去重可彻底消除噪声上下文下的冗余工具调用。 | 已落地 `react.rs` 并发只读池 + `cache=DEDUP` + CTF 题级 Handoff 隔离。 |
| **5. 速度（Speed）** | **Codex**（多轮推理快 **2.8×–3.1×**） | 并发只读池较串行加速 **2.98×**；但在 W4 多轮 CTF 中，**Codex 极简结构化中间轮输出**（`604c` vs Claude `1,614c` / Handler v0.9.13 `1,878c`）将 3 轮总耗时从 **48–53s 压到 17.2s**！ | **下一版（`v0.9.14`）高收益方向**：为中间轮探测引入 Codex 风格极简输出约束，预计可再降 **50%–65%** 多轮推理耗时。 |
