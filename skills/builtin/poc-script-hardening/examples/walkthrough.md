# 可复现安全验证脚本规范化构建 — 实战输入输出示例 (`examples/walkthrough.md`)

## 示例任务提示
> 使用 /poc-script-hardening 将当前排查步骤整理为带超时控制与证据输出的可复用 Python 脚本

## 步骤 1：运行技能内置环境检查
```bash
python3 scripts/audit_helper.py --check-env
```

### 预期输出片段
```json
{
  "skill": "poc-script-hardening",
  "category": "general-dev",
  "ready": true
}
```

## 步骤 2：归档验证证据并计算哈希
```bash
python3 scripts/audit_helper.py --hash-file artifacts/poc-script-hardening-baseline.txt --out artifacts/poc-script-hardening-digest.json
```

## 步骤 3：交付报告字段
- **验证结论**：`Confirmed` / `NeedsVerify` / `Rejected`（严格依据观测证据）
- **证据路径**：`artifacts/poc-script-hardening-baseline.txt`、`artifacts/poc-script-hardening-digest.json`
- **修复建议**：给出可直接落地的配置或代码变更点与回归验证命令。
