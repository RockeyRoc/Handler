---
name: heap-tcache-check
title: "Glibc 堆管理与 Tcache 审计"
category: binary-re
stages: [exploitation, verification]
triggers: [heap, tcache, uaf, double-free]
summary: "Inspect malloc/free chunk lifecycles, UAF dangling pointers, off-by-null overflows, and libc version mitigations."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [wsl, linux]
requires_bins: [gdb]
examples:
  - "使用 /heap-tcache-check 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「Glibc 堆管理与 Tcache 审计」核查当前工作区样本或接口中的关键利用面"
---

# Glibc 堆管理与 Tcache 审计 (`heap-tcache-check`)

> **Domain**: `05-Binary` · **License**: Apache-2.0 · **Required Tools**: `gdb`

## Objective
Inspect malloc/free chunk lifecycles, UAF dangling pointers, off-by-null overflows, and libc version mitigations.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
