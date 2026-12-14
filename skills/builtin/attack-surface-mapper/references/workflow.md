# Spring Boot / Actuator 与暴露面深度审计 — 标准工作流 (`attack-surface-mapper`)

## 适用技术栈
- spring-boot, spring, actuator, java, nginx, tomcat

## 推荐 MCP 工具
- kali-mcp, cve_search_latest, osint_recon, kb_search

## 分步核验流程
1. **范围与权限确认**：核对当前工作区授权边界与 `PermissionCeiling`（上限 `jev_auto`）。
2. **基线采集**：使用对应一级 MCP 工具或 `scripts/probe_check.py` 获取确定性基线响应。
3. **差分核验**：对照 `assets/patterns.json` 与 `assets/payloads.json` 执行低噪音对照验证，避免触发目标 502/503 过载。
4. **双坐标取证**：将原始输出保存至 `artifacts/`，调用 `scripts/verify_evidence.py` 锁定 SHA-256 与原文摘录后提交 JEV 独立裁决。
