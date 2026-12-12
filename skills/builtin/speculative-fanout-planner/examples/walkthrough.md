# 多攻击面并发扇出规划与去重编排 — 实战输入输出示例 (`examples/walkthrough.md`)

## 示例任务提示
> 使用 /speculative-fanout-planner 将当前已发现的多个独立接口拆分为 3-4 路互不重叠的并发子任务

## 步骤 1：运行技能内置环境检查
```bash
python3 scripts/audit_helper.py --check-env
```

### 预期输出片段
```json
{
  "skill": "speculative-fanout-planner",
  "category": "meta-orchestration",
  "ready": true
}
```

## 步骤 2：归档验证证据并计算哈希
```bash
python3 scripts/audit_helper.py --hash-file artifacts/speculative-fanout-planner-baseline.txt --out artifacts/speculative-fanout-planner-digest.json
```

## 步骤 3：交付报告字段
- **验证结论**：`Confirmed` / `NeedsVerify` / `Rejected`（严格依据观测证据）
- **证据路径**：`artifacts/speculative-fanout-planner-baseline.txt`、`artifacts/speculative-fanout-planner-digest.json`
- **修复建议**：给出可直接落地的配置或代码变更点与回归验证命令。
