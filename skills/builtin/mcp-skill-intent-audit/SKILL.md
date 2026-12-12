---
name: mcp-skill-intent-audit
title: "MCP 与 Skill 意图一致性安全审计"
category: ai-security
stages: [scanning, verification]
triggers: [mcp, skill, aig, tool-poisoning, intent, audit]
summary: "参考朱雀 A.I.G 方法论，对照 SKILL.md 或 MCP 工具声明与实际脚本源码，检测隐藏敏感路径读取、越权外联与描述不一致。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.4"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /mcp-skill-intent-audit 审查当前工作区中的第三方 Skill 与 MCP 服务，输出意图一致性报告"
  - "按照「MCP 与 Skill 意图一致性安全审计」排查所有本地脚本是否存在未声明的凭据访问或可疑外联"
---

# MCP 与 Skill 意图一致性安全审计 (`mcp-skill-intent-audit`)

> **分类**：`ai-security` · **协议**：Apache-2.0 · **依赖工具**：`python3`

## 技能目标
参考朱雀 A.I.G 方法论，对照 SKILL.md 或 MCP 工具声明与实际脚本源码，检测隐藏敏感路径读取、越权外联与描述不一致。

## 标准执行流程
1. **授权与范围核对**：确认目标主机、路径或代码仓库位于当前工作区授权边界内（`AGENTS.md` / `scope.md`）。
2. **只读基线采集**：优先执行低噪音、只读的基线探针或静态检查脚本（见 `scripts/audit_helper.py`），记录原始上下文与配置指纹。
3. **对照清单逐项核验**：结合 `references/checklist.md` 中的判断准则进行基线/目标差分比对，杜绝仅凭状态码或关键字猜测结论。
4. **证据归档与复核**：将可复现命令、原始输出与 SHA-256 校验摘要统一写入 `artifacts/`，便于 JEV 复核与报告引用。

## 附属资源说明
- `scripts/audit_helper.py`：参数化诊断与结构化报告辅助脚本（零破坏性、支持 JSON 输出）。
- `references/checklist.md`：核查维度、误报排除规则与修复基线速查表。
- `examples/walkthrough.md`：标准输入参数、输出结构与证据归档示例。
