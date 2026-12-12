---
name: secure-diff-code-review
title: "补丁差异审查与回归安全验证"
category: general-dev
stages: [scanning, verification, reporting]
triggers: [diff, git, review, patch, regression]
summary: "聚焦 Git 变更差异，逐项核查输入校验、权限边界、错误处理与依赖变更，生成可直接落地的代码审查意见。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.4"
os_support: [windows, wsl, linux]
requires_bins: [git, python3]
examples:
  - "使用 /secure-diff-code-review 审查当前仓库最近提交的安全影响与回归风险"
  - "按照「补丁差异审查与回归安全验证」核查本次修复补丁是否完整覆盖所有入口路径"
---

# 补丁差异审查与回归安全验证 (`secure-diff-code-review`)

> **分类**：`general-dev` · **协议**：Apache-2.0 · **依赖工具**：`git, python3`

## 技能目标
聚焦 Git 变更差异，逐项核查输入校验、权限边界、错误处理与依赖变更，生成可直接落地的代码审查意见。

## 标准执行流程
1. **授权与范围核对**：确认目标主机、路径或代码仓库位于当前工作区授权边界内（`AGENTS.md` / `scope.md`）。
2. **只读基线采集**：优先执行低噪音、只读的基线探针或静态检查脚本（见 `scripts/audit_helper.py`），记录原始上下文与配置指纹。
3. **对照清单逐项核验**：结合 `references/checklist.md` 中的判断准则进行基线/目标差分比对，杜绝仅凭状态码或关键字猜测结论。
4. **证据归档与复核**：将可复现命令、原始输出与 SHA-256 校验摘要统一写入 `artifacts/`，便于 JEV 复核与报告引用。

## 附属资源说明
- `scripts/audit_helper.py`：参数化诊断与结构化报告辅助脚本（零破坏性、支持 JSON 输出）。
- `references/checklist.md`：核查维度、误报排除规则与修复基线速查表。
- `examples/walkthrough.md`：标准输入参数、输出结构与证据归档示例。
