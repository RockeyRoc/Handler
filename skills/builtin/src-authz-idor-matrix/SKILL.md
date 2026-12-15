---
name: src-authz-idor-matrix
title: "SRC 双账号越权与鉴权矩阵核验"
category: src-audit
stages: [verification]
triggers: [src, idor, bola, bfla, authz, unauthorized, permission, 越权, 未授权]
summary: "构建双账号/多角色 Token 差分重放对照矩阵，系统化核查水平越权（IDOR/BOLA）、垂直越权（BFLA）与未授权访问并生成 JEV 对照证据。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.7"
os_support: [windows, wsl, linux]
requires_bins: [curl]
examples:
  - "使用 /src-authz-idor-matrix 针对当前项目的受控测试账号 A/B 核查目标 API 的对象级权限边界"
---

# SRC 双账号越权与鉴权矩阵核验 (`src-authz-idor-matrix`)

## 技能目标
仅使用授权范围内的自有测试账号（账号 A、账号 B 与未登录基线），系统化验证关键接口的水平、垂直及未授权访问控制一致性，产出双请求对照证据交由 JEV 裁决。

## 标准执行流程
1. **角色基线准备**：建立三组凭证基线（高权限/资源拥有者 A、同级/低权限测试账号 B、匿名无凭证状态）。
2. **矩阵对照核验**：仅对自有测试资源 ID 执行只读或安全对照请求，比较 A / B / 匿名三者的响应状态码、JSON 字段集合与业务数据归属。
3. **误报排除**：区分公开只读字段、缓存响应与真实跨账号敏感对象访问。
4. **JEV 双证据提交**：将脱敏后的 A/B 双请求与响应对照文件落盘 `assets/traffic/` 并计算 SHA-256 交由 JEV 确定性复核。
