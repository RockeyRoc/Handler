---
name: src-coverage-orchestrator
title: "SRC 四维覆盖前沿总控编排（Recon → Harvest → Diff → Verify → Report）"
category: src-audit
stages: [surface_discovery, verification, reporting]
triggers: [src, frontier, coverage, orchestrate, workflow, 覆盖前沿, 漏洞挖掘, 系统排查]
summary: "以 SQLite 四维覆盖前沿（surface × risk_area × vector × actor）为状态机中枢，串联被动侦察、JS/源码收割、零请求身份差分、低噪对照验真与合规报告编排，消除盲目重测与覆盖死角。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.7.3"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-coverage-orchestrator 对当前授权 SRC 项目建立四维覆盖前沿并按业务价值分级推进排查"
---

# SRC 四维覆盖前沿总控编排 (`src-coverage-orchestrator`)

## 设计原则（第一性原理）
将确定性扫描、路由解析、响应差分全部下沉至 `code_mode` (`h.src.*`)，把 LLM 推理轮次 100% 保留给高价值逻辑推演、跨接口组合分析与根因定位。

## 5 阶段闭环
1. **边界校验与初始化**：确认 `scope.md` / `policy.json` 已就绪，核对并发上限与禁止路径；检查当前系统提示词中的 `SRC Coverage Frontier` 摘要。
2. **被动侦察与技术栈归因**：调用 `code_mode` 执行 `h.src.passive_recon`，识别 CDN/WAF 层与 404 分层后端栈；同步 `report_asset` 并批量入队 `src_frontier_record`。
3. **双层攻击面收割**：
   - Web 前端站点：执行 `h.src.harvest_js` 递归解析 Chunk/SourceMap；
   - 灰盒开源/SDK/解包源码：执行 `h.src.extract_source_surface` 一键提取路由与未标注鉴权端点；
   - 将所有 `frontier_seed` 按 `policy.json` 业务等级（L0 > L1 > L2 > L3，自动跳过 `Ignore`）写入 `src_coverage_cells`。
4. **前沿驱动的系统化验证**：
   - 每轮通过 `src_frontier_next(limit=8)` 拉取最高优先级待测格子；
   - 鉴权类优先跑 0 网络开销 `h.src.diff_identity`；输入与业务类使用 `h.src.compare_responses` 三门控低噪验证；
   - 每次测完立即调用 `src_frontier_record` 更新状态（`verified_vuln` / `clean` / `blocked_waf` / `degraded_err`），严禁将扫描异常标记为 `clean`。
5. **证据强绑定与报告输出**：调用 `h.src.dedup_and_bind` 校验 `DUP_BETTER` 与零幻觉门禁后，交由 `/src-report-composer` 产出合规报告。
