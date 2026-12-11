---
name: jev-evidence-packager
title: "JEV 证据归档与三段式确定性核验"
category: red-blue
stages: [verification, reporting]
triggers: [jev, evidence, poc, confirmed]
summary: "Package reproduction scripts, raw HTTP/stdout transcripts, and SHA-256 digests under artifacts/ for HardGate+JEV."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: [sha256sum]
examples:
  - "使用 /jev-evidence-packager 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「JEV 证据归档与三段式确定性核验」核查当前工作区样本或接口中的关键利用面"
---

# JEV 证据归档与三段式确定性核验 (`jev-evidence-packager`)

> **Domain**: `11-Methodology` · **License**: Apache-2.0 · **Required Tools**: `sha256sum`

## Objective
Package reproduction scripts, raw HTTP/stdout transcripts, and SHA-256 digests under artifacts/ for HardGate+JEV.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
