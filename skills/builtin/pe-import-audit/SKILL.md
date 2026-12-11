---
name: pe-import-audit
title: "Windows PE 导入表与签名审查"
category: binary-re
stages: [recon, scanning]
triggers: [pe, dll, aslr, imports]
summary: "Triage Windows PE sections, ASLR/DEP/CFG flags, unsafe CRT APIs, and DLL side-loading search paths."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: [objdump]
examples:
  - "使用 /pe-import-audit 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「Windows PE 导入表与签名审查」核查当前工作区样本或接口中的关键利用面"
---

# Windows PE 导入表与签名审查 (`pe-import-audit`)

> **Domain**: `05-Binary` · **License**: Apache-2.0 · **Required Tools**: `objdump`

## Objective
Triage Windows PE sections, ASLR/DEP/CFG flags, unsafe CRT APIs, and DLL side-loading search paths.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
