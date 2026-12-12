# 内存镜像与进程证据快速取证 — 实战输入输出示例 (`examples/walkthrough.md`)

## 示例任务提示
> 使用 /memory-artifact-triage 对当前取证样本梳理异常进程树与网络连接时间线

## 步骤 1：运行技能内置环境检查
```bash
python3 scripts/audit_helper.py --check-env
```

### 预期输出片段
```json
{
  "skill": "memory-artifact-triage",
  "category": "forensics-ir",
  "ready": true
}
```

## 步骤 2：归档验证证据并计算哈希
```bash
python3 scripts/audit_helper.py --hash-file artifacts/memory-artifact-triage-baseline.txt --out artifacts/memory-artifact-triage-digest.json
```

## 步骤 3：交付报告字段
- **验证结论**：`Confirmed` / `NeedsVerify` / `Rejected`（严格依据观测证据）
- **证据路径**：`artifacts/memory-artifact-triage-baseline.txt`、`artifacts/memory-artifact-triage-digest.json`
- **修复建议**：给出可直接落地的配置或代码变更点与回归验证命令。
