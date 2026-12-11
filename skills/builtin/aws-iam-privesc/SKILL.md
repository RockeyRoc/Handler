---
name: aws-iam-privesc
title: "云 IAM 最小权限与策略审计"
category: cloud-native
stages: [recon, privesc]
triggers: [iam, s3, sts, assumerole]
summary: "Inspect wildcard Action/Resource IAM policies, PassRole abuse paths, and public bucket/snapshot exposure."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: [aws]
examples:
  - "使用 /aws-iam-privesc 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「云 IAM 最小权限与策略审计」核查当前工作区样本或接口中的关键利用面"
---

# 云 IAM 最小权限与策略审计 (`aws-iam-privesc`)

> **Domain**: `04-Cloud` · **License**: Apache-2.0 · **Required Tools**: `aws`

## Objective
Inspect wildcard Action/Resource IAM policies, PassRole abuse paths, and public bucket/snapshot exposure.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
