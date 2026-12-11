---
name: elf-got-plt-triage
title: "ELF 保护机制与 GOT/PLT 分诊"
category: binary-re
stages: [recon, exploitation]
triggers: [elf, pie, canary, nx, got]
summary: "Inspect NX/Canary/PIE/RELRO protections, imported libc symbols, and format string or overflow sinks."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [wsl, linux]
requires_bins: [readelf, checksec]
examples:
  - "使用 /elf-got-plt-triage 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「ELF 保护机制与 GOT/PLT 分诊」核查当前工作区样本或接口中的关键利用面"
---

# ELF 保护机制与 GOT/PLT 分诊 (`elf-got-plt-triage`)

> **Domain**: `05-Binary` · **License**: Apache-2.0 · **Required Tools**: `readelf, checksec`

## Objective
Inspect NX/Canary/PIE/RELRO protections, imported libc symbols, and format string or overflow sinks.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
