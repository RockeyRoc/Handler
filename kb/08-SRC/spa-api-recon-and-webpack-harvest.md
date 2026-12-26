# SRC 前端 SPA / Webpack / SourceMap 双层 API 路由收割方法论

## 1. 为什么传统目录扫描在现代 SPA 上失效
现代前端应用（React / Vue / Next.js / Vite）将业务路由与接口定义打包在主 bundle 和按需加载的异步 chunk（`chunk-*.js`、`pages/*.js`）中；传统字典目录扫描几乎无法命中 `/api/v2/internal/export_billing` 这类语义化业务路径。

## 2. Layer 1：确定性静态深挖（`h.src.harvest_js`）
- **入口与异步 Chunk 递归**：解析首页 `<script src>`，提取 Webpack/Vite chunk 映射表并低并发拉取所有同源业务 chunk（默认上限 40 个，跳过纯第三方库）。
- **SourceMap 还原**：检索 `//# sourceMappingURL=`，若授权站点公开了 `.js.map`，直接解析 `sourcesContent` 还原原始 TypeScript/Vue 组件代码与注释。
- **结构化提取清单**：
  - 相对与绝对 API 路径（`axios`/`fetch`/`baseURL` 模板拼接）；
  - Query 与 JSON Body 关键字段（尤其是权限、租户、财务、导出相关字段）；
  - 前端权限判断标记（`isAdmin`、`roles`、`permission`、`authGuard`）——前端可见但后端可能漏校验的高优目标！

## 3. Layer 2：只读浏览器运行时补充
- 对高度动态计算路由的 SPA，结合 Handler 内置 Hacker Browser（`:6521` 抓包代理）按正常业务路径浏览页面，自动将真实 XHR / Fetch / GraphQL 请求沉淀至 `.handler/handler.db` 的 `traffic_evidence` 表。
- 所有提取结果归一化（数字 ID → `{id}`，UUID → `{uuid}`）后，批量导入 `src_frontier_record` 并按业务价值分级排序。
