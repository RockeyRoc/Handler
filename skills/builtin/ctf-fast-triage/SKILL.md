---
name: ctf-fast-triage
title: "CTF 题目 5 分钟快速定性与分流"
category: ctf
stages: [recon, exploitation]
triggers: [ctf, flag, triage, decode]
summary: "Run rapid file/strings/checksec/source triage in first 5 minutes and pivot systematically if dead-end reached."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: [file, python3]
examples:
  - "使用 /ctf-fast-triage 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「CTF 题目 5 分钟快速定性与分流」核查当前工作区样本或接口中的关键利用面"
  - "挂载本题附件到 Docker 容器工作台（pwn/forensics/sage 槽位），先跑快速分诊再制定解题路径"
---

# CTF 题目 5 分钟快速定性与分流 (`ctf-fast-triage`)

> **Domain**: `12-CTF` · **License**: Apache-2.0 · **Required Tools**: `file, python3`

## Objective
Run rapid file/strings/checksec/source triage in first 5 minutes and pivot systematically if dead-end reached.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.

## Docker 容器工作台护栏
- 二进制/取证/密码学重工具优先使用内置 `docker:container_run` 或 `docker:container_session_start`（`pwn` / `forensics` / `iot` / `sage` / `java` / `deno` 槽位）。
- 所有题目附件自动桥接至 `CTF_WORK_ROOT/<workspace_slug>/`，在容器内挂载为 `/work`，默认 `--network none` 断网沙箱隔离。
- 必须传参数数组 `cmd: [...]`，禁止拼接 shell 字符串；若需联网访问远端靶机须经 Decision Gate 人工放行。
