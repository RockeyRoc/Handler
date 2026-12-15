---
name: src-scope-recon
title: "SRC 授权边界与多源资产测绘"
category: src-audit
stages: [surface_discovery, verification]
triggers: [src, scope, recon, asset, subdomain, httpx, subfinder, fofa]
summary: "读取 scope.md 授权边界并协调被动与主动测绘结果，规范化写入项目全局资产母图并自动标记越界资产。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.7"
os_support: [windows, wsl, linux]
requires_bins: [curl]
examples:
  - "使用 /src-scope-recon 读取 scope.md 并汇总当前项目授权范围内的域名与站点资产"
---

# SRC 授权边界与多源资产测绘 (`src-scope-recon`)

## 技能目标
严格依据项目根目录 `scope.md` 中定义的授权范围与黑名单，完成合规资产盘点并同步至项目全局态势母图。

## 标准执行流程
1. **授权边界核对**：读取 `scope.md`，提取 `In-Scope`、`Out-of-Scope` 与禁止路径清单，拦截任何越界探测请求。
2. **被动优先测绘**：优先使用 `cyberspace-map-mcp`、`osint-mcp-server` 与既有 `assets/inventory.json` 汇总资产，减少目标侧请求噪音。
3. **资产规范化归并**：通过 `AssetNormalizer` 生成统一 `canonical_key`，写入 `asset_nodes` 并自动标记越界节点为 `out_of_scope`。
4. **证据与记忆同步**：将测绘摘要更新至 `memory/global_assets.md`，供后续对话免重复测绘复用。

## 附属资源说明
- `agents/trigger.yaml`：模式感知路由触发配置。
- `assets/patterns.json`：资产分类与规范化匹配模式。
- `assets/payloads.json`：只读基线探测配置清单。
- `references/workflow.md` / `references/verification-rules.md` / `references/bypass-matrix.md`：合规流程与核验准则。
- `scripts/audit_helper.py`：本地 scope 校验与资产去重辅助脚本。
