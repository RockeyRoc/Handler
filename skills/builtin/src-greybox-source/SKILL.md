---
name: src-greybox-source
title: "SRC 灰盒源码 / SourceMap / SDK 确定性攻击面与 Sink 提取"
category: src-audit
stages: [surface_discovery, verification]
triggers: [src, greybox, source, sdk, sourcemap, routes, sink, 灰盒, 源码审计, 代码路由]
summary: "借鉴 ARTEX `greybox-source`，通过 `code_mode` (`h.src.extract_source_surface`) 在 1 秒内从公开源码、还原的 SourceMap、小程序或 SDK 目录提取全部路由定义、鉴权中间件标注缺失点及高风险代码 Sink，直接播种四维覆盖前沿。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.7.3"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-greybox-source 对 uploads/ 中的源码或还原后的前端代码执行确定性路由与 Sink 提取"
---

# SRC 灰盒源码攻击面提取 (`src-greybox-source`)

## 适用场景
当授权 SRC 目标提供了公开前端 SourceMap、开源组件代码、客户端 SDK、小程序解包代码或授权白盒/灰盒源码时，**禁止用 30 轮手工 `Grep` 盲翻文件**。

## 标准执行流（1 轮完成盘点）
1. **1 秒确定性提取（`code_mode`）**：
   - 执行 `res = h.src.extract_source_surface("<source_dir>")`；
   - 自动扫描 `.py/.js/.ts/.tsx/.jsx/.vue/.java/.kt/.go/.php/.rb`（跳过 `node_modules/.git/dist/target`），输出：
     - `routes`（路由路径 + 文件行号 + 是否检测到鉴权注解/中间件）
     - `unannotated_auth_routes`（未见鉴权装饰器的优先核查接口）
     - `sinks`（SQL 拼接、外发 HTTP 客户端、文件路径操作、反序列化、模板渲染等待审代码位置）
     - `frontier_seed`（可直接写入 `src_coverage_cells` 的高优队列）
2. **回灌覆盖前沿**：调用 `src_frontier_record(cells=res["frontier_seed"])`，将 `unannotated_auth_routes` 置于最高优先级（`priority_score = 0.9`）。
3. **定点阅读验证**：仅对提取出的关键文件与行号调用 `Read` 复核上下文控制流与真实过滤逻辑，确认后结合受控测试验证并归档证据。
