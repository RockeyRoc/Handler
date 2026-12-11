---
name: graphql-introspection-audit
title: "GraphQL 内省与深度批处理审计"
category: web-api
stages: [recon, scanning]
triggers: [graphql, introspection, batching]
summary: "Check schema introspection exposure, field-level auth gaps, alias/batching DoS, and mutation IDORs."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: [curl]
examples:
  - "使用 /graphql-introspection-audit 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「GraphQL 内省与深度批处理审计」核查当前工作区样本或接口中的关键利用面"
---

# GraphQL 内省与深度批处理审计 (`graphql-introspection-audit`)

> **Domain**: `03-API` · **License**: Apache-2.0 · **Required Tools**: `curl`

## Objective
Check schema introspection exposure, field-level auth gaps, alias/batching DoS, and mutation IDORs.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
