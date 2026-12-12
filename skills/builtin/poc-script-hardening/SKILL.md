---
name: poc-script-hardening
title: "可复现安全验证脚本规范化构建"
category: general-dev
stages: [verification, reporting]
triggers: [script, cli, python, repro, automation]
summary: "将零散排查命令封装为参数化、带超时与日志落盘的独立验证脚本，支持幂等复测与结构化 JSON 输出。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.4"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /poc-script-hardening 将当前排查步骤整理为带超时控制与证据输出的可复用 Python 脚本"
  - "结合「可复现安全验证脚本规范化构建」为本次验证流程补充 CLI 参数解析与摘要哈希计算"
---

# 可复现安全验证脚本规范化构建 (`poc-script-hardening`)

> **分类**：`general-dev` · **协议**：Apache-2.0 · **依赖工具**：`python3`

## 技能目标
将零散排查命令封装为参数化、带超时与日志落盘的独立验证脚本，支持幂等复测与结构化 JSON 输出。

## 标准执行流程
1. **授权与范围核对**：确认目标主机、路径或代码仓库位于当前工作区授权边界内（`AGENTS.md` / `scope.md`）。
2. **只读基线采集**：优先执行低噪音、只读的基线探针或静态检查脚本（见 `scripts/audit_helper.py`），记录原始上下文与配置指纹。
3. **对照清单逐项核验**：结合 `references/checklist.md` 中的判断准则进行基线/目标差分比对，杜绝仅凭状态码或关键字猜测结论。
4. **证据归档与复核**：将可复现命令、原始输出与 SHA-256 校验摘要统一写入 `artifacts/`，便于 JEV 复核与报告引用。

## 附属资源说明
- `scripts/audit_helper.py`：参数化诊断与结构化报告辅助脚本（零破坏性、支持 JSON 输出）。
- `references/checklist.md`：核查维度、误报排除规则与修复基线速查表。
- `examples/walkthrough.md`：标准输入参数、输出结构与证据归档示例。
