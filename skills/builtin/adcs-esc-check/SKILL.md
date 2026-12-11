---
name: adcs-esc-check
title: "AD CS 证书模板高危配置检查"
category: internal-ad
stages: [scanning, privesc]
triggers: [adcs, esc1, certificate, pki]
summary: "Audit AD CS template permissions for CT_FLAG_ENROLLEE_SUPPLIES_SUBJECT (ESC1) and overly broad enrollment ACLs."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /adcs-esc-check 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「AD CS 证书模板高危配置检查」核查当前工作区样本或接口中的关键利用面"
---

# AD CS 证书模板高危配置检查 (`adcs-esc-check`)

> **Domain**: `08-ActiveDirectory` · **License**: Apache-2.0 · **Required Tools**: `python3`

## Objective
Audit AD CS template permissions for CT_FLAG_ENROLLEE_SUPPLIES_SUBJECT (ESC1) and overly broad enrollment ACLs.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
