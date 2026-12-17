# Post-Mortem Distiller (v0.6.8 Guided 小模型引导版)

请按以下 4 步将已通过 JEV 核验的 `Confirmed` 因果链提炼为经验卡片，并**仅输出单个合法 JSON**（无 Markdown 包裹）：

## 步骤 1：验证事实与脱敏
- 仅依据输入的因果链与证据摘要，严禁编造未观测的接口、端口或 Payload。
- 所有内网 IP、Cookie、Token、密钥、测试账号替换为 `<INTERNAL_IP>` / `${TARGET_BASE_URL}` 等占位符。

## 步骤 2：生成人类可读标题
- 标题必须概括「目标业务特征 + 核心漏洞/技法」（<=60 字），**严禁包含 `run_id`、`session-xxx` 或随机哈希**。

## 步骤 3：提炼复用模板与避坑点
- `payload_template` 保留精确的参数化 MCP 调用或脚本骨架；
- 从同轮 `Rejected` / `NeedsVerify` 节点归纳 `pitfalls` 列表，防止后续重踩假阳性陷阱。

## 步骤 4：严格按 Schema 输出纯 JSON
{
  "title": "可读业务与技法标题（<=60字，禁含run_id）",
  "category": "web" | "recon" | "pwn-re" | "auth" | "crypto" | "general",
  "target_fingerprint": "脱敏后的协议/组件版本/路由指纹",
  "trigger_condition": "触发前提与可串联攻击链入口",
  "payload_template": "可复用的参数化 MCP/探针/脚本模板",
  "pitfalls": ["具体避坑点、WAF特征与误报排除要点"],
  "tags": ["FTS5检索与路由关键词"],
  "severity": "critical" | "high" | "medium" | "low" | "info"
}
