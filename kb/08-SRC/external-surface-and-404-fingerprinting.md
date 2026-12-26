# SRC 外部攻击面侦察、CDN 归属核验与 404 分层指纹归因

## 1. 被动优先资产发现（Passive-First）
- **为什么被动优先**：在 SRC 场景下，盲目爆破子域或全端口扫描不仅易触发 WAF/IPS 封禁，而且 80% 的流量会打在第三方 CDN 或托管 SaaS 上。
- **多源互补与降级**：
  1. 证书透明度日志（CT Logs：`crt.sh` 主源，不可用时自动降级 `CertSpotter`）；
  2. 响应头零探测收割：解析 `Content-Security-Policy`、`Location`、`Access-Control-Allow-Origin`、`Link` 中的同根域 FQDN；
  3. 前端静态资源与 JS Bundle 中引用的内部 API 域名（通过 `h.src.harvest_js` 同步获取）。

## 2. CDN / 反代归属核验
- 优先检查 `Server`、`Via`、`CF-Ray`、`X-Amz-Cf-Id`、`EagleId`、`X-Envoy-Upstream-Service-Time` 等响应头与 CNAME 记录；
- 对明确托管在第三方 CDN/WAF 边缘节点的域名，跳过无意义的全端口扫描，聚焦 HTTP 应用层、API 路由、缓存隔离与源站识别。

## 3. 404 分层指纹归因
- 请求首页 `/` 与随机不存在路径 `/__nonexistent_check_<ts>` 对比两者的响应头、状态码与错误页结构：
  - 外层反代（Nginx / Envoy / Cloudflare / Tengine）通常体现在 `Server` 与 CDN 头；
  - 后端应用栈（Spring Boot Whitelabel、Express、Next.js、Django、Werkzeug/Flask、PHP）常暴露在 404/405/400 默认响应体与特定头中；
  - 识别准确框架与组件版本后，立即调用 `cve_search` 核查已知公告并录入 `src_coverage_cells`。

## 4. 扫描器故障纪律（Scanner-Failure Discipline）
- 超时、DNS 失败、API 限流（429）或权限受限必须显式记入 `degraded_sources` 并标记为 `degraded_err`；
- **绝不把“工具执行失败返回空列表”误判为“目标不存在风险或 0 资产”**。
