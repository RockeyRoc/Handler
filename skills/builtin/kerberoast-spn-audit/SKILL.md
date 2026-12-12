---
name: kerberoast-spn-audit
title: "Kerberos SPN 与 AS-REP 审计"
category: internal-ad
stages: [post-exploit, privesc]
triggers: [kerberos, spn, asrep, ad]
summary: "审计域内账号 SPN 配置、Kerberos 加密类型（AES 强制）及预认证策略合规性。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.4"
os_support: [wsl, linux]
requires_bins: [ldapsearch]
examples:
  - "使用 /kerberoast-spn-audit 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「Kerberos SPN 与 AS-REP 审计」核查当前工作区样本或接口中的关键利用面"
---

# Kerberos SPN 与 AS-REP 审计 (`kerberoast-spn-audit`)

> **分类**：`internal-ad` · **协议**：Apache-2.0 · **依赖工具**：`ldapsearch`

## 技能目标
审计域内账号 SPN 配置、Kerberos 加密类型（AES 强制）及预认证策略合规性。

## 标准执行流程
1. **授权与范围核对**：确认目标主机、路径或代码仓库位于当前工作区授权边界内（`AGENTS.md` / `scope.md`）。
2. **只读基线采集**：优先执行低噪音、只读的基线探针或静态检查脚本（见 `scripts/audit_helper.py`），记录原始上下文与配置指纹。
3. **对照清单逐项核验**：结合 `references/checklist.md` 中的判断准则进行基线/目标差分比对，杜绝仅凭状态码或关键字猜测结论。
4. **证据归档与复核**：将可复现命令、原始输出与 SHA-256 校验摘要统一写入 `artifacts/`，便于 JEV 复核与报告引用。

## 附属资源说明
- `scripts/audit_helper.py`：参数化诊断与结构化报告辅助脚本（零破坏性、支持 JSON 输出）。
- `references/checklist.md`：核查维度、误报排除规则与修复基线速查表。
- `examples/walkthrough.md`：标准输入参数、输出结构与证据归档示例。
