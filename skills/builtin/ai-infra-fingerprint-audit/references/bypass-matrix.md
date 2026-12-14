# AI 基础设施（Ollama/vLLM/Dify/ComfyUI）安全审计 — 误报排除与边界对照矩阵 (`ai-infra-fingerprint-audit`)

| 观察现象 | 常见误报来源 | 确定性排除方法 |
| --- | --- | --- |
| 单一 500/502 报错 | 靶机过载或上游网关限流 | 检查 TargetBackpressure 状态并做正常请求对照 |
| 通用 403/拦截页 | WAF / CDN 默认阻断 | 比对正常参数与边界参数的响应长度与状态码差分 |
| 仅版本横幅泄露 | 被动指纹信息 | 降级为 Info 线索，结合 `cve_search_latest` 查实受影响版本 |
