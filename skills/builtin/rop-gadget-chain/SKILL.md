---
name: rop-gadget-chain
title: "ROP 利用链与栈对齐构造"
category: binary-re
stages: [exploitation, verification]
triggers: [rop, ret2libc, syscall, gadget]
summary: "Trace stack frame offsets, 16-byte RSP alignment on x86_64 movaps, and clean ret2libc / SROP chains."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [wsl, linux]
requires_bins: [python3, objdump]
examples:
  - "使用 /rop-gadget-chain 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「ROP 利用链与栈对齐构造」核查当前工作区样本或接口中的关键利用面"
---

# ROP 利用链与栈对齐构造 (`rop-gadget-chain`)

> **Domain**: `05-Binary` · **License**: Apache-2.0 · **Required Tools**: `python3, objdump`

## Objective
Trace stack frame offsets, 16-byte RSP alignment on x86_64 movaps, and clean ret2libc / SROP chains.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
