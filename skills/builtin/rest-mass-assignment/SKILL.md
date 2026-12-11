---
name: rest-mass-assignment
title: "REST 批量赋值与参数污染"
category: web-api
stages: [scanning, exploitation]
triggers: [mass-assignment, hpp, openapi, rest]
summary: "Compare OpenAPI schemas against extra JSON fields like role/isAdmin/tenantId during PATCH/PUT."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: [curl]
examples:
  - "使用 /rest-mass-assignment 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「REST 批量赋值与参数污染」核查当前工作区样本或接口中的关键利用面"
---

# REST 批量赋值与参数污染 (`rest-mass-assignment`)

> **Domain**: `03-API` · **License**: Apache-2.0 · **Required Tools**: `curl`

## Objective
Compare OpenAPI schemas against extra JSON fields like role/isAdmin/tenantId during PATCH/PUT.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
