---
name: src-js-webpack-hunt
title: "SRC 前端 JS / Webpack 路由与配置审计"
category: src-audit
stages: [surface_discovery, verification]
triggers: [js, webpack, sourcemap, chunk, frontend, route, api, spa]
summary: "结合浏览器渲染与静态分析提取前端 JS、Webpack Chunk 与 SourceMap 中的隐藏 API 路由、敏感参数与硬编码配置，并回灌项目资产母图。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.7"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-js-webpack-hunt 分析已采集的前端 JS 与 SourceMap 资产并提取 API 端点"
---

# SRC 前端 JS / Webpack 路由与配置审计 (`src-js-webpack-hunt`)

## 技能目标
对授权目标的前端打包资源（JS Bundle、Webpack Chunk、SourceMap）执行静态路由与配置审查，识别未文档化接口与敏感参数，并同步至项目资产母图 `endpoint` / `parameter` 节点。

## 标准执行流程
1. **资源清单收集**：核对 `scope.md` 后，通过 `playwright-mcp` 或只读抓包历史收集目标站点的前端 JS 资源清单。
2. **静态端点提取**：调用 `scripts/audit_helper.py` 提取相对 API 路径（`/api/...`、`/v1/...`）、GraphQL 端点及查询参数名称。
3. **敏感配置审查**：核查是否存在误打包的调试开关、测试环境地址或未脱敏的客户端密钥引用，避免外泄。
4. **母图回灌与复核**：将规范化后的 `endpoint` 与 `parameter` 写入 `asset_nodes`，原始证据归档至 `runs/<run_id>/`。
