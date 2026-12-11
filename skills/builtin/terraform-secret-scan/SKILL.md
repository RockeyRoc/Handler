---
name: terraform-secret-scan
title: "IaC 配置与密钥泄露静态扫描"
category: cloud-native
stages: [scanning, verification]
triggers: [terraform, helm, secret, iac]
summary: "Scan Terraform, Helm, and Kubernetes manifests for hardcoded tokens, permissive 0.0.0.0/0 SGs, and unencrypted buckets."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [windows, wsl, linux]
requires_bins: [rg]
examples:
  - "使用 /terraform-secret-scan 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「IaC 配置与密钥泄露静态扫描」核查当前工作区样本或接口中的关键利用面"
---

# IaC 配置与密钥泄露静态扫描 (`terraform-secret-scan`)

> **Domain**: `04-Cloud` · **License**: Apache-2.0 · **Required Tools**: `rg`

## Objective
Scan Terraform, Helm, and Kubernetes manifests for hardcoded tokens, permissive 0.0.0.0/0 SGs, and unencrypted buckets.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
