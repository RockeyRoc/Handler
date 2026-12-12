---
name: multi-agent-handoff-composer
title: "跨专家子智能体交接包与证据收敛"
category: meta-orchestration
stages: [verification, reporting]
triggers: [handoff, checkpoint, multi-agent, summary, meta]
summary: "将多路子智能体产出的零散发现提炼为结构化能力检查点、已排除死路清单与可审计证据索引，降低上下文噪音。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.4"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /multi-agent-handoff-composer 汇总本轮各子智能体结论，生成精炼交接检查点与下一步建议"
  - "按照「跨专家子智能体交接包与证据收敛」整理当前会话的已确认证据路径与排除项"
---

# 跨专家子智能体交接包与证据收敛 (`multi-agent-handoff-composer`)

> **分类**：`meta-orchestration` · **协议**：Apache-2.0 · **依赖工具**：`python3`

## 技能目标
将多路子智能体产出的零散发现提炼为结构化能力检查点、已排除死路清单与可审计证据索引，降低上下文噪音。

## 标准执行流程
1. **授权与范围核对**：确认目标主机、路径或代码仓库位于当前工作区授权边界内（`AGENTS.md` / `scope.md`）。
2. **只读基线采集**：优先执行低噪音、只读的基线探针或静态检查脚本（见 `scripts/audit_helper.py`），记录原始上下文与配置指纹。
3. **对照清单逐项核验**：结合 `references/checklist.md` 中的判断准则进行基线/目标差分比对，杜绝仅凭状态码或关键字猜测结论。
4. **证据归档与复核**：将可复现命令、原始输出与 SHA-256 校验摘要统一写入 `artifacts/`，便于 JEV 复核与报告引用。

## 附属资源说明
- `scripts/audit_helper.py`：参数化诊断与结构化报告辅助脚本（零破坏性、支持 JSON 输出）。
- `references/checklist.md`：核查维度、误报排除规则与修复基线速查表。
- `examples/walkthrough.md`：标准输入参数、输出结构与证据归档示例。
