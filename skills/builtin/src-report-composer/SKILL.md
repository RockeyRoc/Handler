---
name: src-report-composer
title: "SRC 合规漏洞报告与证据链编排"
category: src-audit
stages: [reporting, verification]
triggers: [src, report, writeup, butian, hackerone, poc, 漏洞报告, 提交报告]
summary: "基于项目资产母图锚点与 JEV Confirmed 证据链（含 SHA-256 摘要、脱敏请求/响应与修复建议），一键生成符合补天/漏洞盒子/HackerOne/企业 SRC 规范的 Markdown 报告至 reports/。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.7"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-report-composer 基于当前项目已通过 JEV 核验的发现生成合规 SRC 提交报告至 reports/"
---

# SRC 合规漏洞报告与证据链编排 (`src-report-composer`)

## 技能目标
严守「零薛定谔证据主义」，仅选取已通过 JEV 确定性核验（`Confirmed`）的母图锚点与 SHA-256 锁定证据，输出结构清晰、可直接提交补天、漏洞盒子、HackerOne 或企业 SRC 的合规 Markdown 报告。

## 标准执行流程
1. **核验过滤**：从 `asset_anchors` 读取 `relation = vuln_confirmed` 且具备有效 `evidence_sha256` 的条目，排除未核验 `Raw` 线索。
2. **证据脱敏**：对请求/响应中的真实 Cookie、`Authorization`、手机号与测试账号敏感字段执行脱敏标注。
3. **模板渲染**：调用 `scripts/audit_helper.py` 生成包含漏洞标题、危害评级、影响资产、最小复现步骤、SHA-256 证据索引与代码级修复建议的标准报告。
4. **报告落盘**：写入 `<project_root>/reports/<slug>_src_report.md` 并关联更新 `memory/sessions/<run_id>.md`。
