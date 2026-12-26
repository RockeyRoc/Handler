# SRC 零请求身份差分与多角色越权（BOLA / IDOR / BFLA）核验手册

## 1. 核心思想：把“逐条手工 curl”升级为“零请求代理流量差分”
在 SRC 实战中，越权类漏洞（水平越权 BOLA/IDOR、垂直越权 BFLA、未授权访问）占比最高且危害最直接。通过将受控测试账号（`user_a`、`user_b`、`unauth`）浏览业务产生的 `:6521` 抓包流量沉淀到本地数据库，再用 `h.src.diff_identity` 做毫秒级结构化差分，可在 **0 额外网络请求** 下筛出高置信度候选接口。

## 2. 路由归一化与递归 JSON 差分
- **路径归一化**：将 `/api/orders/10086` 与 `/api/orders/10087` 统一归并为 `GET /api/orders/{id}`，避免不同 ID 无法对齐比较。
- **四类核心检出规则**：
  1. **Unauth Equivalence**：匿名请求返回 `200` 且响应 JSON 与登录态高度一致或包含敏感字段（`email`/`phone`/`token`/`balance` 等）；
  2. **Cross-Tenant BOLA/IDOR**：`user_b` 请求属于 `user_a` 的测试资源 URL 时返回 `200` 且包含 `user_a` 专属对象字段；
  3. **Write-Method BFLA**：低权限账号调用 `POST/PUT/PATCH/DELETE` 管理或状态变更接口未被返回 `401/403`；
  4. **Private Data + Public Cache**：含用户敏感字段的响应同时携带 `Cache-Control: public`，存在共享缓存泄露风险。

## 3. 严格误报排除清单
- 公开只读字典、匿名公共商品/文章详情、仅返回通用成功码 `{"code":0,"msg":"ok"}` 且无数据变更的接口应标记为 `clean`；
- 仅使用自有测试账号与自有测试数据验证，**严禁触碰或拉取真实用户隐私数据**；
- 最终报告必须附带脱敏后的 A/B 双角色完整请求响应快照及 SHA-256 校验值。
