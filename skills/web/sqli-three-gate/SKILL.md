---
name: sqli-three-gate
category: web
triggers:
  - sql injection
  - sqli
  - database error
  - query parameter
summary: Deterministic three-gate SQL injection verification comparing baseline, boolean/time attack, and structural HTTP response diffs.
offline_ready: true
required_mcp_tools:
  - kali_tools:http_three_gate_diff
---

# Three-Gate SQL Injection Verification SOP

## Objective
Eliminate false-positive SQLi claims by enforcing deterministic baseline-vs-attack response comparison before escalating to JEV arbitration.

## Standard Operating Procedure
1. **Gate 1 (Baseline)**: Send a clean request with a benign parameter value and record status code, body byte length, and response timing.
2. **Gate 2 (Contrast Probes)**: Send paired boolean true/false payloads (`' AND '1'='1` vs `' AND '1'='2`) or numeric arithmetic (`1+0` vs `1+1`).
3. **Gate 3 (Differential Proof)**: Verify consistent structural divergence between true and false probes while matching baseline on the true probe, or verify deterministic time delay (`SLEEP(3)` vs `SLEEP(0)`).
4. Save raw request/response diff evidence to `artifacts/<run_id>/` before submitting to `HardGate` or `OfflineLocalJudge`.

## Pitfalls
- A single HTTP 500 on `' ` is NOT sufficient for `Confirmed`; WAF blocks and type-cast exceptions frequently return 500 without SQL execution.
- Always compare against a fresh baseline when dynamic CSRF tokens or timestamps are present.
