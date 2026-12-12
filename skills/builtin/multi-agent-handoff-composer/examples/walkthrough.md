# 跨专家子智能体交接包与证据收敛 — 实战输入输出示例 (`examples/walkthrough.md`)

## 示例任务提示
> 使用 /multi-agent-handoff-composer 汇总本轮各子智能体结论，生成精炼交接检查点与下一步建议

## 步骤 1：运行技能内置环境检查
```bash
python3 scripts/audit_helper.py --check-env
```

### 预期输出片段
```json
{
  "skill": "multi-agent-handoff-composer",
  "category": "meta-orchestration",
  "ready": true
}
```

## 步骤 2：归档验证证据并计算哈希
```bash
python3 scripts/audit_helper.py --hash-file artifacts/multi-agent-handoff-composer-baseline.txt --out artifacts/multi-agent-handoff-composer-digest.json
```

## 步骤 3：交付报告字段
- **验证结论**：`Confirmed` / `NeedsVerify` / `Rejected`（严格依据观测证据）
- **证据路径**：`artifacts/multi-agent-handoff-composer-baseline.txt`、`artifacts/multi-agent-handoff-composer-digest.json`
- **修复建议**：给出可直接落地的配置或代码变更点与回归验证命令。
