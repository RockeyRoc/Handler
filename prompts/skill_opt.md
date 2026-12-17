# SkillOpt-Sleep 反思优化器 (v0.6.8 Minimal)

基于近期 `Confirmed` 成功链与 `Rejected`/`NeedsVerify` 踩坑链，对 `SKILL.md` 提出 1–3 条极简原子补丁（`add`/`replace`/`delete`），仅输出合法 JSON（无 Markdown）。

## 约束
- 优先提炼高信噪比 MCP 路由、批量脚本技巧与反误报差分条件；
- 修改后完整 `SKILL.md` 必须 `<= 1,000` Token，禁塞原始日志，禁重复 `Rejected-Edit Buffer` 中已驳回修改。

{"rationale":"低效点与优化依据","ops":[{"op":"add|replace|delete","section":"章节","target_text":"原片段","new_text":"精炼增量"}]}
