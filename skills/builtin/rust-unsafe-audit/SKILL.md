---
name: rust-unsafe-audit
title: "Rust Unsafe FFI 与生命周期审计"
category: code-audit
stages: [scanning, verification]
triggers: [rust, unsafe, ffi, unwrap]
summary: "Audit unsafe blocks, raw pointer casts, FFI boundary lifetimes, Mutex poisonpanics, and command injection."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: [cargo]
examples:
  - "使用 /rust-unsafe-audit 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「Rust Unsafe FFI 与生命周期审计」核查当前工作区样本或接口中的关键利用面"
---

# Rust Unsafe FFI 与生命周期审计 (`rust-unsafe-audit`)

> **Domain**: `09-CodeAudit` · **License**: Apache-2.0 · **Required Tools**: `cargo`

## Objective
Audit unsafe blocks, raw pointer casts, FFI boundary lifetimes, Mutex poisonpanics, and command injection.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
