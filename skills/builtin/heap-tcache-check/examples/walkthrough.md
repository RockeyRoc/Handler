# Glibc 堆管理与 Tcache 审计 — 实战输入输出示例 (`examples/walkthrough.md`)

## 示例任务提示
> 使用 /heap-tcache-check 对当前目标执行基线与差分验证，并将原始证据归档到 artifacts/

## 步骤 1：运行技能内置环境检查
```bash
python3 scripts/audit_helper.py --check-env
```

### 预期输出片段
```json
{
  "skill": "heap-tcache-check",
  "category": "binary-re",
  "ready": true
}
```

## 步骤 2：归档验证证据并计算哈希
```bash
python3 scripts/audit_helper.py --hash-file artifacts/heap-tcache-check-baseline.txt --out artifacts/heap-tcache-check-digest.json
```

## 步骤 3：交付报告字段
- **验证结论**：`Confirmed` / `NeedsVerify` / `Rejected`（严格依据观测证据）
- **证据路径**：`artifacts/heap-tcache-check-baseline.txt`、`artifacts/heap-tcache-check-digest.json`
- **修复建议**：给出可直接落地的配置或代码变更点与回归验证命令。
