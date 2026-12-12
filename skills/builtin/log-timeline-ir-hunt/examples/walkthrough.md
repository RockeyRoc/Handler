# 入侵日志时间线重建与持久化溯源 — 实战输入输出示例 (`examples/walkthrough.md`)

## 示例任务提示
> 使用 /log-timeline-ir-hunt 汇总工作区日志文件，生成按时间排序的异常事件时间线

## 步骤 1：运行技能内置环境检查
```bash
python3 scripts/audit_helper.py --check-env
```

### 预期输出片段
```json
{
  "skill": "log-timeline-ir-hunt",
  "category": "forensics-ir",
  "ready": true
}
```

## 步骤 2：归档验证证据并计算哈希
```bash
python3 scripts/audit_helper.py --hash-file artifacts/log-timeline-ir-hunt-baseline.txt --out artifacts/log-timeline-ir-hunt-digest.json
```

## 步骤 3：交付报告字段
- **验证结论**：`Confirmed` / `NeedsVerify` / `Rejected`（严格依据观测证据）
- **证据路径**：`artifacts/log-timeline-ir-hunt-baseline.txt`、`artifacts/log-timeline-ir-hunt-digest.json`
- **修复建议**：给出可直接落地的配置或代码变更点与回归验证命令。
