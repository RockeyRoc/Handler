---
name: websocket-origin-hijack
title: "WebSocket CSWSH 跨站劫持审计"
category: web-api
stages: [scanning, exploitation]
triggers: [websocket, ws, origin, cswsh]
summary: "Verify WebSocket handshake Origin enforcement, per-message authz, and JSON schema validation."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /websocket-origin-hijack 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「WebSocket CSWSH 跨站劫持审计」核查当前工作区样本或接口中的关键利用面"
---

# WebSocket CSWSH 跨站劫持审计 (`websocket-origin-hijack`)

> **Domain**: `03-API` · **License**: Apache-2.0 · **Required Tools**: `python3`

## Objective
Verify WebSocket handshake Origin enforcement, per-message authz, and JSON schema validation.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
