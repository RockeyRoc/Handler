---
name: src-js-webpack-hunt
title: "SRC 双层 SPA / Webpack / SourceMap 路由与参数收割"
category: src-audit
stages: [surface_discovery, verification]
triggers: [js, webpack, sourcemap, chunk, frontend, route, api, spa, 前端, 接口收集]
summary: "通过 code_mode (`h.src.harvest_js`) 递归解析入口脚本、Webpack/Vite 异步 Chunk 与 SourceMap，提取规范化 API 路由、参数与鉴权线索，并结合内置浏览器抓包记录一键灌入四维覆盖前沿。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.7.3"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-js-webpack-hunt 递归收割授权站点的 JS Chunk 与 SourceMap 接口并初始化覆盖前沿"
---

# SRC 双层 SPA / Webpack 路由收割 (`src-js-webpack-hunt`)

## 技能目标（ARTEX `api-recon` 范式）
用 1 轮确定性 `code_mode` 取代 30 轮手工 `curl`/`grep`，全面盘点现代 SPA（React / Vue / Next.js / Vite）打包产物中的 API 路由、参数键名、角色判断标记与 SourceMap 线索。

## 双层执行流程
1. **Layer 1 — 确定性静态深挖（`code_mode`）**：
   - 调用 `res = h.src.harvest_js("https://<in-scope-host>/", max_chunks=40)`（或传入本地下载目录 / 解包目录）。
   - 自动递归抓取 `<script>` 标签、Webpack/Vite 异步 chunk 清单与 `.js.map` SourceMap `sourcesContent`，提取 `routes`、`normalized_routes`、`parameters`、`auth_hints` 与 `frontier_seed`。
2. **Layer 2 — 浏览器运行时补充（只读导航）**：
   - 对高度动态加载的 SPA，使用内置 `hacker_browser_navigate` + `hacker_browser_traffic`（走 `:6521` 代理）浏览授权功能模块，捕获异步加载的 XHR/Fetch/GraphQL 请求并自动落盘至 `traffic_evidence`。
3. **资产母图与前沿闭环**：
   - 使用 `report_asset` 批量写入 `endpoint` / `parameter`；
   - 将 `res["frontier_seed"]` 直接传给 `src_frontier_record(cells=...)`，按业务敏感度（`admin`/`pay`/`oauth`/`export`/`upload` 优先）排序后进入权限与业务验证阶段。
4. **敏感配置审查**：仅核查客户端公开打包中是否误暴露测试环境域名、调试开关或未脱敏密钥引用，输出中必须脱敏。
