---
name: weak-prng-seed-audit
title: "弱伪随机数与可预测令牌审计"
category: crypto-web3
stages: [scanning, exploitation]
triggers: [prng, random, uuid, token]
summary: "Detect Math.random/time-seeded MT19937 or UUIDv1 tokens used in password reset, OTP, or session flows."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /weak-prng-seed-audit 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「弱伪随机数与可预测令牌审计」核查当前工作区样本或接口中的关键利用面"
---

# 弱伪随机数与可预测令牌审计 (`weak-prng-seed-audit`)

> **Domain**: `10-Crypto` · **License**: Apache-2.0 · **Required Tools**: `python3`

## Objective
Detect Math.random/time-seeded MT19937 or UUIDv1 tokens used in password reset, OTP, or session flows.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
