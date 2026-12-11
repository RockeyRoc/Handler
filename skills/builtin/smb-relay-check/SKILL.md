---
name: smb-relay-check
title: "SMB 签名与内网横向配置核查"
category: internal-ad
stages: [recon, post-exploit]
triggers: [smb, ntlm, signing, netbios]
summary: "Check SMB signing requirements, SMBv1 exposure, anonymous null sessions, and LLMNR/NBT-NS posture."
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.0"
os_support: [wsl, linux]
requires_bins: [nmap]
examples:
  - "使用 /smb-relay-check 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/"
  - "按照「SMB 签名与内网横向配置核查」核查当前工作区样本或接口中的关键利用面"
---

# SMB 签名与内网横向配置核查 (`smb-relay-check`)

> **Domain**: `07-Network` · **License**: Apache-2.0 · **Required Tools**: `nmap`

## Objective
Check SMB signing requirements, SMBv1 exposure, anonymous null sessions, and LLMNR/NBT-NS posture.

## Execution Workflow
1. **Preflight & Scope Check**: Confirm target host/path is explicitly inside authorized workspace scope (`AGENTS.md` / `scope.md`).
2. **Baseline Probe**: Run minimal read-only inspection using dedicated tools (`Read`, `Glob`, `Grep`) or safe targeted probes before mutating state.
3. **Differential Verification**: Collect before/after HTTP or stdout deltas confirming exact causal behavior rather than guessing from status codes alone.
4. **Evidence Archival**: Save raw PoC script, command output, and hash under `artifacts/` (`evidence_path`) before writing `Confirmed` findings to Shared Memory or Graph.
