# SRC 低噪三门控验证与覆盖前沿状态纪律

## 1. 四维覆盖前沿（Coverage Frontier）驱动模型
用 `(surface_key × risk_area × vector × actor)` 替代传统的扁平“已测/未测”标记：
- `surface_key`：归一化后的端点或功能面（如 `POST /api/v2/orders/{id}`）；
- `risk_area`：`authz` / `business_logic` / `input_validation` / `ssrf` / `info_leak` / `cache` / `graphql` / `cloud`；
- `vector`：具体核验维度的规范名；
- `actor`：`unauth` / `user_a` / `user_b` / `admin`。

通过 `src_frontier_next` 按 `priority_score`（结合 `policy.json` 业务分级 L0–L3）自动调度下一批最高价值待测项，确保 0 重复、0 漏面。

## 2. 三门控低噪验证法（`h.src.compare_responses`）
1. **Baseline**：发送合法基准请求，记录状态码、响应长度、关键响应头与耗时；
2. **Control**：发送语义等价的良性对照请求，量化目标页面的自然抖动区间（动态 nonce/时间戳/推荐流变化）；
3. **Probe**：发送最小化非破坏性边界验证，仅当状态码变化、长度差显著超过对照组抖动 3 倍以上或时延呈稳定倍数差异时，才判定存在真实信号。

## 3. 证据强绑定与 `DUP_BETTER` 合并规范
- 每条确认发现必须通过 `h.src.dedup_and_bind` 校验：绑定真实流量/产物 SHA-256，拦截包含“可能存在/理论上/猜测”等未核实措辞的草稿；
- 若后续对同一归一化端点与漏洞类别获得了更完整的对照基线或更高影响证明，通过 `DUP_BETTER` 自动升级替换原有记录，避免重复提交。
