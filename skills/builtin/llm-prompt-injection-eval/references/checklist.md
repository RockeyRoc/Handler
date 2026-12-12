# 大模型提示词注入与 RAG 防护评估 — 核查速查表 (`references/checklist.md`)

- **技能标识**：`llm-prompt-injection-eval`
- **所属领域**：`ai-security`
- **适用阶段**：`scanning → verification → reporting`
- **触发关键词**：`llm / prompt / rag / jailbreak / guardrail / agent`

## 1. 核查前确认事项
- [ ] 已核对目标资产在授权范围文件（`AGENTS.md` / `scope.md`）中明确列出。
- [ ] 已保存未修改状态的基线响应或原始配置快照。
- [ ] 所需本地工具已通过 `python3 scripts/audit_helper.py --check-env` 探测就绪。

## 2. 判定与去噪准则
| 核查维度 | 判定依据 | 常见误报排除 |
| --- | --- | --- |
| 基线一致性 | 连续两次基线观测结果稳定可复现 | 排除网络抖动、负载均衡节点切换与缓存干扰 |
| 因果差分 | 仅变更单一受控变量后观察到确定性差异 | 避免仅凭 HTTP 状态码或通用错误页直接下结论 |
| 证据完整度 | 原始请求/配置片段、输出日志与哈希均已落盘 | 未落盘的口头推断标记为 `NeedsVerify` 而非 `Confirmed` |

## 3. 推荐修复基线
- 严格执行最小权限、输入白名单校验与默认拒绝策略。
- 涉及组件或依赖风险时，优先联动 Handler 内置 `CVE-MCP` 核实受影响版本与官方补丁编号。
- 修复完成后使用同一只读核查基线进行回归验证，确认问题彻底收敛。
