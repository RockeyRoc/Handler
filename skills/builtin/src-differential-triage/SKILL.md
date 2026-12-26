---
name: src-differential-triage
title: "SRC 低噪三门控输入验证与差分核验"
category: src-audit
stages: [verification]
triggers: [src, validation, differential, baseline, three-gate, low-noise, waf, 输入校验, 差分核验]
summary: "遵循 SRC 低并发与非破坏性红线，采用“基线响应 × 良性对照 × 目标校验”三门控结构化差分（`h.src.compare_responses`），高效甄别服务端输入校验与解析边界缺陷并杜绝误报。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.7.3"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-differential-triage 对高优覆盖前沿接口执行低噪三门控结构化差分核验"
---

# SRC 低噪三门控差分核验 (`src-differential-triage`)

## 合规与精度原则
1. **严格遵守 `scope.md` 速率与非破坏性红线**：默认低并发（≤2）、绝不执行破坏性写操作、删改数据或高噪声暴力扫描。
2. **三门控对照纪律**：任何输入处理异常都必须经过三组对照：
   - **Baseline**：正常合法参数请求；
   - **Benign Control**：语法等价的无害变异请求（用于测量自然响应长度波动与网络抖动）；
   - **Target Check**：最小化、非破坏性边界验证请求。
3. **确定性差分**：在 `code_mode` 中通过 `h.src.compare_responses(baseline, control, probe)` 自动计算状态码偏移、归一化长度差（需显著大于对照组抖动 3 倍以上）与响应时延比值，杜绝把 WAF 拦截页、动态时间戳或随机广告位误报为缺陷。
4. **失败纪律与回写**：遇到 429/403 WAF 阻断立即退避并调用 `src_frontier_record(..., status="blocked_waf")`；超时或网络异常记为 `degraded_err`；仅在获得稳定可复现对照证据并落盘 `artifacts/` 后标记 `verified_vuln`。
