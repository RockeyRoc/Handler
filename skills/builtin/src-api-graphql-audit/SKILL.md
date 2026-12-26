---
name: src-api-graphql-audit
title: "SRC OpenAPI / Swagger / GraphQL 规范与数据暴露审计"
category: src-audit
stages: [surface_discovery, verification]
triggers: [src, openapi, swagger, graphql, introspection, mass-assignment, api-audit, 接口审计]
summary: "面向 REST OpenAPI/Swagger 与 GraphQL Schema 的自动化端点导入、字段最小化暴露核验、对象绑定白名单（Mass Assignment）与批处理/深度限制审计，联动四维覆盖前沿。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.7.3"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-api-graphql-audit 解析 OpenAPI/GraphQL Schema 并批量生成覆盖前沿"
---

# SRC OpenAPI / GraphQL 接口规范审计 (`src-api-graphql-audit`)

## 技能目标
针对授权目标的 REST OpenAPI/Swagger 文档与 GraphQL Schema，用 `code_mode` 一次性完成全量端点导入、敏感字段过度暴露审查、DTO 白名单绑定与权限一致性核验。

## 标准执行流程
1. **Schema 批量解析与前沿播种**：
   - 在 `code_mode` 中读取 `uploads/` 中的 OpenAPI JSON/YAML 或授权接口文档，批量提取 `(method, path, params, auth_scheme)`，写入 `report_asset` 并批量灌入 `src_frontier_record`。
2. **响应最小化与对象绑定核验**：
   - 检查响应模型是否返回内部角色、租户标识、审计元数据或敏感个人信息；
   - 仅使用自有测试账号核查写接口是否严格实施 DTO 字段白名单（拒绝未声明的权限/状态字段）。
3. **GraphQL 配置审计**：
   - 核查生产环境 Introspection 暴露策略、查询深度/复杂度限制以及嵌套 Resolver 的字段级鉴权一致性。
4. **证据留存与去重**：调用 `h.src.dedup_and_bind` 绑定响应证据哈希后提交 JEV 核验。
