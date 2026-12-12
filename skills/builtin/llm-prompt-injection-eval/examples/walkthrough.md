# 大模型提示词注入与 RAG 防护评估 — 实战输入输出示例 (`examples/walkthrough.md`)

## 示例任务提示
> 使用 /llm-prompt-injection-eval 评估当前智能体工作流的提示词边界与工具权限最小化配置

## 步骤 1：运行技能内置环境检查
```bash
python3 scripts/audit_helper.py --check-env
```

### 预期输出片段
```json
{
  "skill": "llm-prompt-injection-eval",
  "category": "ai-security",
  "ready": true
}
```

## 步骤 2：归档验证证据并计算哈希
```bash
python3 scripts/audit_helper.py --hash-file artifacts/llm-prompt-injection-eval-baseline.txt --out artifacts/llm-prompt-injection-eval-digest.json
```

## 步骤 3：交付报告字段
- **验证结论**：`Confirmed` / `NeedsVerify` / `Rejected`（严格依据观测证据）
- **证据路径**：`artifacts/llm-prompt-injection-eval-baseline.txt`、`artifacts/llm-prompt-injection-eval-digest.json`
- **修复建议**：给出可直接落地的配置或代码变更点与回归验证命令。
