---
name: grounded-report-writer
title: "零幻觉渗透测试与复现报告撰写"
category: meta-orchestration
stages: [reporting, verification]
triggers: [writeup, report, cvss, remediation]
summary: "Produce factual Chinese/English Writeups citing strictly observed commands, artifact paths, and actionable fixes."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: []
examples:
  - "使用 /grounded-report-writer 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「零幻觉渗透测试与复现报告撰写」核查当前工作区样本或接口中的关键利用面"
---

# 零幻觉渗透测试与复现报告撰写 (`grounded-report-writer`)

> **Domain**: `13-Writeups` · **License**: Apache-2.0 · **Required Tools**: `none`

## Objective
Produce factual Chinese/English Writeups citing strictly observed commands, artifact paths, and actionable fixes.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
