---
name: llm-prompt-injection-eval
title: "大模型提示词注入与 RAG 防护评估"
category: ai-security
stages: [scanning, verification, reporting]
triggers: [llm, prompt, rag, jailbreak, guardrail, agent]
summary: "系统评估大模型应用与 RAG 知识检索链路的系统提示隔离、间接指令过滤、输出护栏与工具调用最小权限边界。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.4"
os_support: [windows, wsl, linux]
requires_bins: [python3, curl]
examples:
  - "使用 /llm-prompt-injection-eval 评估当前智能体工作流的提示词边界与工具权限最小化配置"
  - "按照「大模型提示词注入与 RAG 防护评估」对知识库文档输入管道开展防间接注入合规核查"
---

# 大模型提示词注入与 RAG 防护评估 (`llm-prompt-injection-eval`)

> **分类**：`ai-security` · **协议**：Apache-2.0 · **依赖工具**：`python3, curl`

## 技能目标
系统评估大模型应用与 RAG 知识检索链路的系统提示隔离、间接指令过滤、输出护栏与工具调用最小权限边界。

## 标准执行流程
1. **授权与范围核对**：确认目标主机、路径或代码仓库位于当前工作区授权边界内（`AGENTS.md` / `scope.md`）。
2. **只读基线采集**：优先执行低噪音、只读的基线探针或静态检查脚本（见 `scripts/audit_helper.py`），记录原始上下文与配置指纹。
3. **对照清单逐项核验**：结合 `references/checklist.md` 中的判断准则进行基线/目标差分比对，杜绝仅凭状态码或关键字猜测结论。
4. **证据归档与复核**：将可复现命令、原始输出与 SHA-256 校验摘要统一写入 `artifacts/`，便于 JEV 复核与报告引用。

## 附属资源说明
- `scripts/audit_helper.py`：参数化诊断与结构化报告辅助脚本（零破坏性、支持 JSON 输出）。
- `references/checklist.md`：核查维度、误报排除规则与修复基线速查表。
- `examples/walkthrough.md`：标准输入参数、输出结构与证据归档示例。
