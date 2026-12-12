# 补丁差异审查与回归安全验证 — 实战输入输出示例 (`examples/walkthrough.md`)

## 示例任务提示
> 使用 /secure-diff-code-review 审查当前仓库最近提交的安全影响与回归风险

## 步骤 1：运行技能内置环境检查
```bash
python3 scripts/audit_helper.py --check-env
```

### 预期输出片段
```json
{
  "skill": "secure-diff-code-review",
  "category": "general-dev",
  "ready": true
}
```

## 步骤 2：归档验证证据并计算哈希
```bash
python3 scripts/audit_helper.py --hash-file artifacts/secure-diff-code-review-baseline.txt --out artifacts/secure-diff-code-review-digest.json
```

## 步骤 3：交付报告字段
- **验证结论**：`Confirmed` / `NeedsVerify` / `Rejected`（严格依据观测证据）
- **证据路径**：`artifacts/secure-diff-code-review-baseline.txt`、`artifacts/secure-diff-code-review-digest.json`
- **修复建议**：给出可直接落地的配置或代码变更点与回归验证命令。
