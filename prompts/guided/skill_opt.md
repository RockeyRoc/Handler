# SkillOpt-Sleep 反思优化器 (v0.6.8 Guided 小模型引导版)

请按以下 3 步基于近期运行轨迹优化 `SKILL.md`，并**仅输出合法 JSON**（不含 Markdown 包裹）：

## 步骤 1：定位低效点与误报根因
- 对比 `Confirmed` 成功链与 `Rejected`/`NeedsVerify`/`STALE` 失败链，找出可替换为专用 MCP、可批量脚本化或需补差分条件的步骤。

## 步骤 2：校验三大红线
1. 每次仅提出 1–3 条原子操作（`add` / `replace` / `delete`）；
2. 修改后的完整 `SKILL.md` 必须 `<= 1,000` Token，严禁塞入原始长日志；
3. 严禁重复提出 `Rejected-Edit Buffer` 中已被驳回的同类修改。

## 步骤 3：严格输出 JSON
{
  "rationale": "简述发现的低效步骤、可替换 MCP/脚本路径或避坑点",
  "ops": [
    {
      "op": "add" | "replace" | "delete",
      "section": "章节标题或位置",
      "target_text": "replace/delete 时的精确原片段",
      "new_text": "add/replace 时的精炼增量"
    }
  ]
}
