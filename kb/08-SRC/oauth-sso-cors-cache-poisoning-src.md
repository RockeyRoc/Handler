# SRC 集成与配置边界核查：OAuth / SSO、CORS 与 Web 缓存隔离

## 1. CORS 策略审计要点
- **高危组合**：`Access-Control-Allow-Credentials: true` 同时将请求头中的不可信 `Origin` 原样回显到 `Access-Control-Allow-Origin`，或使用宽松正则（如仅校验 `startsWith` / `endsWith` 导致子串域名绕过）。
- **缓存一致性**：动态返回 `Access-Control-Allow-Origin` 时必须附带 `Vary: Origin`，否则 CDN 缓存可能将某源的跨域响应错误分发给其他请求。

## 2. Web 缓存隔离与 Cache-Control 审查
- 任何依赖 `Cookie` / `Authorization` 返回用户私有信息的接口，必须声明 `Cache-Control: no-store, private`；
- 重点检查动态业务路由拼接静态扩展名路径时，边缘 CDN 是否错误地按静态资源规则缓存了动态响应体；
- `SrcSurfaceEnricher` 与 `h.src.diff_identity` 会在观察到 `Cache-Control: public` 与敏感字段共现时自动发出 `[AUTO-HINT][SRC]` 提示。

## 3. OAuth 2.0 / SSO 回调安全检查表
- `redirect_uri` 必须采用**严格精确白名单比对**（校验 scheme、host、port 与完整 path，拒绝开放重定向跳板与路径穿越归一化差异）；
- 授权请求必须校验一次性 `state` 参数并与当前用户会话强绑定；
- `authorization_code` 必须短时效、单次消费，并校验 `client_id` 归属。
