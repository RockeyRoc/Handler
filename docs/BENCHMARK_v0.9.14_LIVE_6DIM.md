# Handler v0.9.14 六维真实模型对照实验报告（含工具调度与 Codex 极简中间轮提速验证）

- **实验时间**：2026-12-30
- **统一真实模型**：`auto/deepseek-v4.1-flash`（同一本地 OpenAI 兼容流式网关、`temperature=0.0`、真实流式 SSE 计时）
- **新增核心维度**：在 `v0.9.13` 五维（记忆 / 框架与压缩 / 性能 / 编排 / 速度）基础上新增 **第 6 维：工具调度（Tool Dispatch）**，直接复现并验收图 4 生产故障（无靶标会话下调用 `list_agents`、`mcp_discover_tools` 被误拒 `POLICY_DENIED: invalid_tool_or_resource`）。

---

## 一、W5 · 工具调度回归验证（Tool Dispatch — 图 4 根治验收）

> 负载：无靶标（`target=""`）会话下，要求智能体并行查询当前运行子智能体列表（`list_agents({})`）与已连接 IDA/逆向 MCP 工具（`mcp_discover_tools({"query": ...})`）。

| 版本 / 架构 | 并发调用工具 | `list_agents` 策略放行 | `mcp_discover_tools` 策略放行 | 规范化资源键 | Prompt Tokens | 总耗时 |
|---|---|---:|---:|---|---:|---:|
| **Handler v0.9.13（修复前）** | `['list_agents', 'mcp_discover_tools']` | **DENY (`exit=126`)** | **DENY (`exit=126`)** | `""`（空串误判） | 603 | — |
| **Handler v0.9.14（修复后）** | `['list_agents', 'mcp_discover_tools']` | **ALLOW (`0` 误拒)** | **ALLOW (`0` 误拒)** | `tool:list_agents@workspace` / `IDA reverse engineering...` | **603** | **2,372.7 ms** |

---

## 二、W4 · Codex 风格极简中间轮约束前后实测对比（速度与冗余控制）

> 落地位置：`crates/handler-prompt/src/layers.rs`（`SECTION_COMMUNICATION_STYLE` 中新增 Codex 极简中间轮协议，保持 `t122` 10 轮静态前缀 SHA-256 100% 不变）。

| 架构 | WAF Pivot | 终局 Flag+路径 | T2 中间轮输出长度 | T3 终局输出长度 | T3 Prompt Tokens | 较 v0.9.13 变化 |
|---|---:|---:|---:|---:|---:|---|
| **Claude Code** | PASS | PASS | 1,614 chars | 735 chars | 1,415 | — |
| **Codex** | PASS | PASS | **604 chars** | **468 chars** | **931** | 最紧凑基线 |
| **ARTEX** | PASS | PASS | 1,796 chars | 1,382 chars | 1,450 | — |
| **Handler v0.9.13（优化前）** | PASS | PASS | 1,878 chars | 1,837 chars | 1,560 | baseline |
| **Handler v0.9.14（优化后）** | **PASS** | **PASS** | **733 chars (-61.0%)** | **943 chars (-48.7%)** | **943 (-39.6%)** | **逼近 Codex 紧致度** |

---

## 三、六维融合升级落地清单

1. **工具调度（Tool Dispatch）**：修复 `agent.rs` 空资源键与 `handler-policy/src/permissions.rs` 对只读自省动作的误拒；零 `POLICY_DENIED`。
2. **记忆与跨项目迁移（Memory & Transfer）**：`handler-store` 废除 `ATTACH DATABASE + SELECT *`，重构为显式列名结构化迁移，100% 兼容 Windows NTFS 与 WSL2 UNC（`\\wsl.localhost\...`）路径。
3. **框架与压缩（Framework & Compaction）**：延续 `v0.9.13` Tier-1 `microcompact_historical_outputs`（96.5% 净荷压缩、-92.8% 审计 Prompt Tokens、100% 前缀缓存稳定度）并叠加 Codex 极简中间轮协议（T2 输出 -61.0%、T3 Prompt -39.6%）。
4. **编排（Orchestration）**：并发只读池（2.98× 加速）+ `cache=DEDUP` + Antigravity 排队/即时插入消息队列 + Codex `/goal` 目标模式。
5. **网络与工具生态（Proxy & Tools）**：参考 ARTEX 实现真实全局代理与代理池（TCP/SOCKS5/Echo URL 出口 IP 实测）+ 双端（Windows Host / WSL Kali）安全工具探测与 MCP 自愈。
