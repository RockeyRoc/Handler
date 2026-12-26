---
name: src-business-logic
title: "SRC 业务逻辑、状态机不变量与并发幂等性审查"
category: src-audit
stages: [verification]
triggers: [src, business-logic, workflow, idempotency, state-machine, payment, otp, 业务逻辑, 状态机]
summary: "面向价格/数量服务端重算、多步状态机前置校验、验证码/重置令牌一次性失效与受控并发幂等性的系统化核验剧本，结合四维覆盖前沿与结构化响应对照。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.7.3"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-business-logic 核查授权业务流程中的状态机前置校验与幂等控制"
---

# SRC 业务逻辑与状态机完整性审查 (`src-business-logic`)

## 技能目标
针对授权应用中的核心业务流程（计价/优惠券、账户恢复/绑定、多步审批、限次领取），系统化验证服务端是否严格执行状态机不变量与原子锁约束。

## 标准执行流程
1. **状态机建模与前沿入队**：梳理关键流程的状态转移节点、服务端权威数据源与幂等键设计，将各状态跳转点录入 `src_frontier_record(risk_area="business_logic")`。
2. **客户端可信参数核验**：仅用自有测试账号核查金额、数量、折扣、角色/步骤索引是否完全由服务端重新计算并校验边界值。
3. **一次性与并发幂等校验**：核查验证码/重置凭证是否绑定目标身份且单次消费后立即失效；在符合 `scope.md` 速率红线的前提下，使用自有测试资源验证并发提交时的服务端幂等锁一致性。
4. **前后状态快照取证**：保存操作前/后完整对照快照至 `artifacts/`，调用 `h.src.dedup_and_bind` 校验无猜测措辞后交由 JEV 裁决。
