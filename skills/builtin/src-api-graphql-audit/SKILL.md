---
name: src-api-graphql-audit
title: "SRC OpenAPI / GraphQL 接口规范与数据暴露审计"
category: src-audit
stages: [surface_discovery, verification]
triggers: [src, openapi, swagger, graphql, introspection, mass-assignment, api-audit]
summary: "面向 Swagger/OpenAPI 与 GraphQL Schema 的接口盘点、字段过度暴露检查、白名单绑定（Mass Assignment）与 URL 回调校验审查。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.7"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-api-graphql-audit 解析上传的 OpenAPI/Swagger 规范或 GraphQL Schema 并核查字段最小权限原则"
---

# SRC OpenAPI / GraphQL 接口规范与数据暴露审计 (`src-api-graphql-audit`)

## 技能目标
针对授权目标的 REST OpenAPI/Swagger 定义与 GraphQL Schema，执行接口清单盘点、敏感响应字段最小化审查、对象绑定白名单校验及服务端 URL 校验核查。

## 标准执行流程
1. **Schema 采集与规范化**：读取上传至 `uploads/` 的 OpenAPI JSON/YAML 或授权站点的接口文档，将路径与参数批量导入项目资产母图。
2. **字段与绑定审查**：核查响应模型是否泄露内部字段（如内部 ID、角色标记、审计元数据），确认写接口严格实施 DTO 字段白名单绑定。
3. **GraphQL 配置核查**：确认生产环境 Introspection 权限策略、查询深度限制与字段级 Resolver 鉴权一致性。
4. **证据留存**：将接口对照证据落盘并计算 SHA-256，仅 JEV 核验结果晋升至母图。
