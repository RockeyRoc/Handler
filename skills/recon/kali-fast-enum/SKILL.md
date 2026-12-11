---
name: kali-fast-enum
category: recon
triggers:
  - initial port scan
  - service enumeration
  - unknown target ip
summary: Fast two-stage TCP port discovery and targeted service fingerprinting using nmap in offline Kali environments.
offline_ready: true
---

# Kali Fast Enumeration SOP

## Objective
Identify open TCP ports and service banners quickly without flooding the target or exceeding the 4KB inline context budget.

## Standard Operating Procedure
1. Run `scripts/fast_scan.sh <target_ip> [output_prefix]` inside the workspace `scratch/` directory.
2. Parse open ports from the generated `.gnmap` file (`grep "Ports:"`) rather than dumping full verbose output.
3. Run targeted `-sV -sC` only against the discovered open port list.
4. Record every confirmed open port and service banner as an `Evidence` node backed by the saved scan log.

## Pitfalls
- Never run `-p- -A` on unknown targets in a single 30s micro-task; split port discovery and service probing into separate micro-tasks.
- Redirect full nmap output to files inside `scratch/` or `artifacts/` to avoid blowing the Tier-1 token budget.
