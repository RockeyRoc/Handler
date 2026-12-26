---
name: src-scope-recon
title: "SRC 授权范围核验、被动资产发现与 404 分层指纹归因"
category: src-audit
stages: [surface_discovery]
triggers: [src, scope, recon, subdomain, asset, 404, fingerprint, cdn, 资产收集, 信息收集]
summary: "以 scope.md 与 policy.json 为单一授权边界，通过 code_mode (`h.src.passive_recon`) 执行被动优先资产发现（CT 日志降级 + 响应头 FQDN 抽取）、CDN/反代识别、404 分层技术栈归因与扫描器故障纪律，并自动写入全局资产母图与四维覆盖前沿。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.7.3"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-scope-recon 对当前授权项目执行被动资产发现、404 分层归因并初始化覆盖前沿"
---

# SRC 授权范围与被动优先侦察 (`src-scope-recon`)

## 核心原则（ARTEX External Surface 方法论）
1. **授权边界先行**：所有外发请求必须严格命中 `scope.md`、`workspace.toml` `target_scope` 与 `policy.json` 聚合后的 In-Scope 规则，严禁触碰 Out-of-Scope 域名与禁止路径。
2. **被动优先、低噪温和**：优先调用 `code_mode` 中的 `h.src.passive_recon(domain)`（CT 日志 `crt.sh` + CertSpotter 自动降级 + 响应头 `CSP`/`Location`/`ACAO`/`Link` 零探测 FQDN 收割），避免无意义的高并发扫目录。
3. **CDN / 反代归属核验**：先识别 Cloudflare / Akamai / 阿里云 / 腾讯云 CDN 与反代层，跳过第三方托管节点的无效端口扫描，把精力集中在真实业务源站与核心 API 域名。
4. **404 分层指纹归因**：通过首页与随机不存在路径的对照响应（`layer_404_attribution`），区分外层反代（Nginx/Envoy/CDN）与后端业务栈（Spring/Express/Next.js/Django/Go/PHP），精准联动 `cve_search`。
5. **扫描器故障纪律（Scanner-Failure Discipline）**：若任一来源超时、被限流或报错，必须检查 `degraded_sources` 并调用 `src_frontier_record(..., status="degraded_err")`，**绝不把扫描失败误判为“0 个资产/安全”**。

## 标准执行流（1–2 轮完成）
1. 在 `code_mode` 中执行 `res = h.src.passive_recon("<authorized_domain>", scope_domains=[...])`，打印子域总数、CDN 标记、404 栈归因与 `degraded_sources`。
2. 调用 `report_asset` 批量上报核实后的子域、站点与技术栈指纹至项目母图。
3. 结合 `policy.json` 的 `business_tiers`（L0/L1/L2/L3），调用 `src_frontier_record` 将高价值业务站点批量入队四维覆盖前沿（跳过 `Ignore` 规则）。
