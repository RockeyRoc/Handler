---
name: kerberoast-spn-audit
title: "Kerberos SPN 与 AS-REP 审计"
category: internal-ad
stages: [post-exploit, privesc]
triggers: [kerberos, spn, asrep, ad]
summary: "Audit user accounts with servicePrincipalName set, weak RC4 encryption types, and DONT_REQ_PREAUTH flags."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [wsl, linux]
requires_bins: [ldapsearch]
examples:
  - "使用 /kerberoast-spn-audit 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「Kerberos SPN 与 AS-REP 审计」核查当前工作区样本或接口中的关键利用面"
---

# Kerberos SPN 与 AS-REP 审计 (`kerberoast-spn-audit`)

> **Domain**: `08-ActiveDirectory` · **License**: Apache-2.0 · **Required Tools**: `ldapsearch`

## Objective
Audit user accounts with servicePrincipalName set, weak RC4 encryption types, and DONT_REQ_PREAUTH flags.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
