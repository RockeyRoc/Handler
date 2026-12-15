---
name: src-business-logic
title: "SRC 业务逻辑与状态机完整性审查"
category: src-audit
stages: [verification]
triggers: [src, business-logic, workflow, idempotency, state-machine, payment, otp, 业务逻辑]
summary: "面向支付金额服务端重算、并发幂等性、一次性验证码失效、密码重置流程与多步工作流状态机的系统化完整性核验剧本。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.7"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-business-logic 核查当前订单与账户重置工作流的服务端状态机校验完整性"
---

# SRC 业务逻辑与状态机完整性审查 (`src-business-logic`)

## 技能目标
针对授权应用中的关键业务状态机（订单计价、优惠券/余额并发幂等、验证码一次性校验、账户恢复步骤），系统化验证服务端是否严格执行不变量检查。

## 标准执行流程
1. **状态机建模**：梳理多步业务流程的前置状态、服务端校验点与幂等键设计。
2. **数值与边界核查**：确认金额、数量、折扣由服务端权威数据源重算，而非信任客户端传入数值。
3. **一次性与幂等性验证**：使用自有测试账号核查验证码单次有效、重置凭证绑定目标身份以及并发提交下的原子锁行为。
4. **证据留存与复核**：保存完整对照请求/响应与状态前后快照至 `assets/traffic/` 并交由 JEV 裁决。
