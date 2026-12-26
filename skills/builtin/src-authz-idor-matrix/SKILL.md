---
name: src-authz-idor-matrix
title: "SRC 零请求流量身份差分与多角色越权审计矩阵"
category: src-audit
stages: [verification]
triggers: [src, idor, bola, bfla, authz, unauthorized, permission, diff, 越权, 未授权, 鉴权]
summary: "借鉴 ARTEX `diff_identity`，直接对 :6521 抓包数据库或受控多角色响应执行 0 额外网络请求的结构化递归差分，秒级定位未授权访问、对象级越权（BOLA/IDOR）、功能级越权（BFLA）与缓存私密数据泄露。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.7.3"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-authz-idor-matrix 对已采集的账号 A / 账号 B / 匿名基线流量运行 h.src.diff_identity 权限差分"
---

# SRC 多角色身份差分与越权矩阵 (`src-authz-idor-matrix`)

## 技能目标（ARTEX `identity-diff` 范式）
仅使用授权范围内的自有测试账号（`user_a`、`user_b`、`unauth`），以**最小网络请求、零手工肉眼比对**的方式，系统化核验对象级（BOLA/IDOR）与功能级（BFLA）访问控制边界。

## 标准执行流程
1. **零请求离线差分（首选，耗时 <10ms）**：
   - 在 `code_mode` 中直接对本工作区代理抓包库或结构化对照记录执行：
     `res = h.src.diff_identity(".handler/handler.db", role_a="user_a", role_b="user_b", unauth="unauth")`
   - 自动将路径中的数字/UUID/Hex ID 归一化为 `{id}`/`{uuid}`，对同模板端点执行递归 JSON 键值与敏感字段差分，输出：
     - `unauth_access`（匿名返回 200 且同构或含敏感字段）
     - `bola_idor_candidate`（跨测试账号返回相同租户/个人对象字段）
     - `bfla_role_bypass`（低权限角色对写/管理接口未被拒绝）
     - `web_cache_private_data`（含敏感字段响应标记 `Cache-Control: public`）
2. **受控双账号补采与复核**：
   - 对覆盖前沿（`src_frontier_next(risk_area="authz")`）中尚无双角色样本的高优接口，使用 `h.http.sess` 分别以自有测试账号 A / B / 匿名发起单次安全对照请求，并通过 `save_as` 落盘 `artifacts/`。
3. **误报排除与前沿回写**：
   - 剔除公开只读内容、公共字典与静态缓存接口；
   - 调用 `src_frontier_record` 回写 `verified_vuln` 或 `clean` 状态，并绑定脱敏后的双向证据 SHA-256 交由 JEV 裁决。
