---
name: src-report-composer
title: "SRC 标准漏洞报告编排（流量证据强绑定 + DUP_BETTER + 零幻觉门禁）"
category: src-audit
stages: [reporting, verification]
triggers: [src, report, writeup, butian, bilisrc, vulbox, hackerone, poc, 漏洞报告, 提交报告, 漏洞盒子]
summary: "从资产母图、四维覆盖前沿、:6521 流量证据快照与 policy.json 自动生成 100% 对齐漏洞盒子/BILISRC 表单的标准报告，强制执行 DUP_BETTER 去重升级与零幻觉话术门禁。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.7.3"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-report-composer 基于已验证的流量证据与 policy.json 生成合规 SRC 报告"
---

# SRC 标准漏洞报告编排 (`src-report-composer`)

## 技能目标（ARTEX `finding-evidence` + 漏洞盒子/BILISRC 表单对齐）
严守「零幻觉、强证据」原则：每一条写入报告的发现必须通过 `h.src.dedup_and_bind` 门禁（具备真实流量/产物 SHA-256、无“可能存在/理论上”等未核实措辞，并完成 `DUP_BETTER` 合并去重）。

## 表单字段 100% 映射规范
1. **项目名称**：读取 `<project_root>/policy.json` 的 `program_name`（缺省取项目名）。
2. **漏洞标题**：强制 `厂商-功能点-漏洞类型` 三段式，禁止拼接 `run_id` 或随机哈希。
3. **漏洞域名**：归一化准确子域名（不含协议头与路径）。
4. **漏洞类型**：严格映射到标准二级分类（Web漏洞 / 移动客户端 / 智能硬件 / PC客户端 / 其他）。
5. **漏洞等级 + 条款依据**：结合 `policy.json`（`business_tiers` + `severity_rubric`）与 JEV 裁决给出最终等级与命中条款；命中 `ignore` 条款立即阻断生成。
6. **漏洞简述（硬规则）**：仅概述成因与业务影响，**严禁出现任何 URL、域名、路径或具体测试 Payload**，且严禁出现未核实猜测话术。
7. **复现步骤**：编号输出功能导航路径、脱敏后的完整 HTTP 请求/响应快照（Cookie / Authorization / 手机号 / Token 脱敏）及证据 SHA-256。
8. **修复建议**：给出代码根因定位与可直接落地的修复示例。

## 标准执行流程
1. 仅筛选 `src_coverage_cells` 为 `verified_vuln` 且 `asset_anchors` 具备有效 `evidence_sha256` 的条目。
2. 在 `code_mode` 中调用 `h.src.dedup_and_bind(finding, existing)` 执行反幻觉与 `DUP_BETTER` 校验。
3. 落盘 `<project_root>/reports/<slug>_src_report.md`（附分字段一键复制块）。
