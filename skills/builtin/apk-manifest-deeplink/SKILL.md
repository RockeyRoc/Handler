---
name: apk-manifest-deeplink
title: "Android Manifest 组件与 DeepLink 审计"
category: mobile-iot
stages: [recon, scanning]
triggers: [android, apk, exported, deeplink]
summary: "Review AndroidManifest exported activities/providers/receivers, allowBackup, and cleartextTrafficPermitted."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: [adb]
examples:
  - "使用 /apk-manifest-deeplink 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「Android Manifest 组件与 DeepLink 审计」核查当前工作区样本或接口中的关键利用面"
---

# Android Manifest 组件与 DeepLink 审计 (`apk-manifest-deeplink`)

> **Domain**: `06-Mobile` · **License**: Apache-2.0 · **Required Tools**: `adb`

## Objective
Review AndroidManifest exported activities/providers/receivers, allowBackup, and cleartextTrafficPermitted.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
