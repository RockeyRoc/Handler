---
name: src-cloud-cdn-surface
title: "SRC 云配置、CDN 缓存隔离与 OAuth / CORS 边界审计"
category: src-audit
stages: [surface_discovery, verification]
triggers: [src, cloud, cdn, cors, cache, oauth, sso, bucket, cookie, 云安全, 缓存, 跨域]
summary: "面向 SRC 高价值配置与集成边界的系统审计剧本：核查对象存储访问策略、CDN/反代缓存隔离（Cache-Control/Vary）、CORS 凭证白名单、Cookie 作用域与 OAuth/SSO 回调校验。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.7.3"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-cloud-cdn-surface 审计当前授权项目的 CORS、缓存头、OAuth 回调与云存储配置边界"
---

# SRC 云配置、CDN 缓存与 OAuth / CORS 边界审计 (`src-cloud-cdn-surface`)

## 高价值审计面（零暴力、高命中）
1. **CORS 凭证白名单校验**：核查携带 `Access-Control-Allow-Credentials: true` 的接口是否严格匹配可信 `Origin`（防止反射任意 Origin、子串后缀绕过或允许 `null`），并确认返回 `Vary: Origin`。
2. **CDN 与反代缓存隔离**：核查返回个人数据、会话状态或私有配置的接口是否设置 `Cache-Control: no-store, private`，防范因 `public` 标记或静态后缀路由映射导致的缓存泄露（已集成在 `h.src.diff_identity` 与 `SrcSurfaceEnricher` 自动预警中）。
3. **OAuth 2.0 / SSO 回调完整性**：核查授权流程是否强制校验 `state` 防 CSRF、严格精确比对 `redirect_uri`（主机、路径与协议），以及 `code`/Token 是否严格单次消费与绑定客户端。
4. **Cookie 作用域与属性**：核查会话 Cookie 是否具备 `HttpOnly`、`Secure`、`SameSite`，以及根域 `.example.com` Cookie 是否会被低信任边缘子域影响。
5. **云存储与静态托管边界**：仅对 `scope.md` 授权归属的静态资源域名核查是否存在公开列目录或非预期公开读写权限配置，严禁触碰未授权第三方云桶。
