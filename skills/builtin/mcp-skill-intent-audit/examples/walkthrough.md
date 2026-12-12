# MCP 与 Skill 意图一致性安全审计 — 实战输入输出示例 (`examples/walkthrough.md`)

## 示例任务提示
> 使用 /mcp-skill-intent-audit 审查当前工作区中的第三方 Skill 与 MCP 服务，输出意图一致性报告

## 步骤 1：运行技能内置环境检查
```bash
python3 scripts/audit_helper.py --check-env
```

### 预期输出片段
```json
{
  "skill": "mcp-skill-intent-audit",
  "category": "ai-security",
  "ready": true
}
```

## 步骤 2：归档验证证据并计算哈希
```bash
python3 scripts/audit_helper.py --hash-file artifacts/mcp-skill-intent-audit-baseline.txt --out artifacts/mcp-skill-intent-audit-digest.json
```

## 步骤 3：交付报告字段
- **验证结论**：`Confirmed` / `NeedsVerify` / `Rejected`（严格依据观测证据）
- **证据路径**：`artifacts/mcp-skill-intent-audit-baseline.txt`、`artifacts/mcp-skill-intent-audit-digest.json`
- **修复建议**：给出可直接落地的配置或代码变更点与回归验证命令。
