---
name: ssrf-cloud-metadata
title: "SSRF 与云元数据探测"
category: web-api
stages: [exploitation, verification]
triggers: [ssrf, 169.254.169.254, gopher, redirect]
summary: "Validate SSRF via DNS/HTTP callback differential and check IMDSv1/IPv6/redirect allowlists."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: [curl]
examples:
  - "使用 /ssrf-cloud-metadata 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「SSRF 与云元数据探测」核查当前工作区样本或接口中的关键利用面"
---

# SSRF 与云元数据探测 (`ssrf-cloud-metadata`)

> **Domain**: `01-Web` · **License**: Apache-2.0 · **Required Tools**: `curl`

## Objective
Validate SSRF via DNS/HTTP callback differential and check IMDSv1/IPv6/redirect allowlists.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
