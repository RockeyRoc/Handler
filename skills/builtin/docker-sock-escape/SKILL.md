---
name: docker-sock-escape
title: "容器逃逸与 Docker Socket 检查"
category: cloud-native
stages: [privesc, post-exploit]
triggers: [docker, container, capabilities, cgroup]
summary: "Detect mounted docker.sock, dangerous Linux capabilities (CAP_SYS_ADMIN), and shared PID/net namespaces."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [wsl, linux]
requires_bins: [docker]
examples:
  - "使用 /docker-sock-escape 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「容器逃逸与 Docker Socket 检查」核查当前工作区样本或接口中的关键利用面"
---

# 容器逃逸与 Docker Socket 检查 (`docker-sock-escape`)

> **Domain**: `04-Cloud` · **License**: Apache-2.0 · **Required Tools**: `docker`

## Objective
Detect mounted docker.sock, dangerous Linux capabilities (CAP_SYS_ADMIN), and shared PID/net namespaces.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
