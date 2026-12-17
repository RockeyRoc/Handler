# Handler v0.6.8 完整更新、修复与架构交付总结

- **发布版本**：`v0.6.8`
- **更新日期**：`2026-12-16` – `2026-12-17`
- **基线版本**：`v0.6.7`（Commit `c741661`）
- **版本主题**：**三大第一性原理立纲、Connected Papers 风格可伸缩网状态势图、SRC 评分标准 PDF 驱动 JEV 定级、极简高信噪比 Harness（统一 `/` 命令与 Goal 自动激活）、反 AI 蜜罐五层免疫护盾、嵌入式持久代理黑客浏览器、TscanPlus 无影套件深度集成、全链路实战稳定性修复，以及本地五知识库全量补齐**

---

## 一、核心架构与五大模块升级

### 1. Connected Papers 风格「全局态势网状图工作台」
- **三栏可伸缩网状工作台（`AssetGraphModal.tsx` + `components/asset-graph/*` + `handler-store/src/assets_store.rs`）**：
  - 全面淘汰平铺卡片网格：左侧资产层级树（`220–420px` 可调宽 / 一键收起至 `0px`）支持实时搜索与状态筛选（含 `疑似蜜罐`）；中间零依赖 60fps 确定性 Verlet 力导向网状画布（`forceLayout.ts`）支持「力导向网状 / 分层拓扑」切换、点击节点平滑居中并高亮 1 跳邻域（无关节点自动淡化至 20% 透明度）；右侧详情栏（`320–520px` 可调宽 / 收起）按三大结构化 Tab 呈现。
  - **漏洞统计口径统一、待复核筛选与 `Human Confirmed`**：顶栏与左侧树统一汇总非 `ignore` 漏洞数（悬停展示 `已确认 · 待复核` 明细）；点击顶栏 `待复核 N` 胶囊像点击「严重 / 高危 / 中危 / 低危」标签一样直接联动过滤左侧树与网状画布，画布 `清除过滤` 可一并复位；右侧漏洞卡片新增 **`Human Confirmed`** / **`驳回`** 人工复核按钮（后端异步命令 `asset_anchor_human_verify` -> `verify_asset_anchor_human`）。
  - **参数与指纹自动抽取及去噪**：`extract_asset_candidates_from_text`（`agent.rs`）过滤 `.js` / `.pdf` / `.json` / `.py` 等文件扩展名防止污染 `RootDomain`，自动提取 URL Query 参数（`AssetType::Parameter`）与 22 类服务/框架/AI 指纹（`vLLM`、`Prometheus`、`Nginx`、`OpenResty`、`GraphQL` 等，`AssetType::Fingerprint`），并在详情 Tab 展示 `关联参数`。
  - **语义编码与显式锁定**：顶部提供显式 **`人工锁定 / 解锁`** 开关（`manual_override = 1` 防止自动扫描与 Agent 覆写）；疑似蜜罐节点展示琥珀色虚线环与处置条；支持底部「一键生成 SRC 标准报告」与逐字段复制。

### 2. SRC 评分标准 PDF 驱动 JEV 定级 + 专业 SRC / CTF 报告 Skill
- **一次提炼、三处生效（`scoring_policy.rs` + `policy_grader.rs` + `ProjectSettingsModal.tsx`）**：
  - 在「项目设置 → 评分标准与红线」支持上传或识别 `uploads/` 中的 SRC 评分标准 PDF/Markdown（以 `BILISRC v1.8` 为基准），修复多栏排版 PDF 与康熙部首汉字提取乱码问题（`doc_reader.rs` + `scoring_policy.rs`），抽取结构化 `policy.json`。
  1. **JEV 动态条款定级**：将 `business_tiers`（`L0–L3`）、`severity_rubric` 与 `ignore` 条款紧凑注入 Judge（精简条数与单条长度避免超长 Prompt 拖慢推理），识别悬空 DNS、未授权 API/Metrics/vLLM、IDOR/SSRF 等 SRC 证据；将 JEV 验证超时从 `15s` 提升至 `45s`，增加 `legion`/可用模型组兜底，并在失败或超时时显式输出 `JEV说明:`。
  2. **`ScopeGuard` 禁测红线硬拦截**：确定性拦截 `sqlmap --dump`、自动化 `UPDATE/DELETE/INSERT`、Webshell/反弹 Shell 上传、内网网段扫描与越权批量拉取 `>5` 组数据。
  3. **主 Agent 极简红线注入**：以 `<= 150` tokens 精炼摘要提示「测到即止（Proof-of-Existence）」。
- **报告技能升级**：升级 `src-report-composer` 对齐漏洞盒子/BILISRC 表单字段，并在 Rust/Python 双端校验 `漏洞简述` 不含具体 URL 与 Payload；新增 `ctf-writeup-composer` 自动提炼有效攻击链并支持沉淀至知识库。

### 3. 极简高信噪比 Harness、统一 `/` 命令面板与靶标栏 Goal 自动激活
- **Minimal Goldilocks 提示词瘦身 + 小模型引导档**：11 份 `prompts/*.md` 压缩 **-41.2%**（`28,627 B → 16,830 B`），保留四大高信噪比模块并锁定 Layer-1 静态前缀保障 KV-Cache 命中；新增 11 份 `prompts/guided/*.md` 小模型引导模板，支持 `/small-model` 一键切换，桌面端启动时自动平滑升级 `~/.handler/prompts/`。
- **大输出自动落盘截断（`ToolOutputCompactor`）**：工具/MCP 返回正文超过 `4 KB` 时自动写入 `runs/<run_id>/blobs/<sha256>.txt`，上下文仅保留状态头、首尾行、关键词命中摘要与本地路径。
- **统一 `/` 命令面板与靶标栏联动**：新增 `SlashCommandPalette.tsx` 分组命令面板（`/goal`、`/compact`、`/small-model`、`/plan`、`/btw`、`/teamwork`、`/mcp` 按需挂载、`/report` + 按模式过滤的 `/<skill-slug>`）；靶标栏非空提交自动激活 `Goal` 模式并双向同步。

### 4. 反 AI 蜜罐与反间接提示词注入五层免疫护盾（`anti_honeypot.rs`）
- **L1 响应净化与隔离（`<12ms` 纯 Rust）**：剥离零宽/BiDi 控制符与同形字，检测并中和 HTML 注释、Header 与多层嵌套 Base64 注入指令，强制以 `<untrusted_target_artifact sha256="...">` 包裹外部靶标响应。
- **L2 CFI 外连硬锁**：`EgressPolicy` + `ScopeGuard` 100% 硬阻断反弹 Shell 与不可信响应引入的未授权外连目标（间接提示词注入劫持率 **0%**）。
- **L3 焦油坑与动态蜜罐熔断**：按主机维护 SimHash64 滑动窗口自动暂停疑似蜜罐扫描；修复 `honeypot_action`（支持按 `id` / `host` / `canonical_key` 匹配并输出 `layer: "L3_RESOLVED"`），前端按 `run_id` 严格隔离展示在对应会话中并去重，动作按钮仅在 `action_required === true` 时显示。
- **L4 / L5 校验与隔离**：L4 对照基线响应拒绝无差分假阳性；L5 通过 `apply_host_exec_isolation` 清除敏感凭据环境变量并拦截 `~/.ssh`、`~/.aws`、`~/.kube`、`.handler/`。

### 5. 项目目录瘦身、全局基线保护与极简记忆体验
- **4 业务目录 + `.handler/` 隐藏区**：新建 SRC 项目根目录仅保留 `assets/`、`reports/`、`uploads/`、`runs/` 与 `scope.md`（可选 `policy.json`），内部元数据收口 `.handler/`；修复大工作区迁移卡死（异步 `spawn_blocking` + 快速批处理），支持旧项目一键迁移。
- **项目全局基线文件写保护（`is_protected_project_governance_file` + `shell_command_modifies_governance_file`）**：在 `write_file` / `Write` / `Edit` / `run_shell` 执行层硬拦截单次任务 Agent 篡改或追加 `scope.md`、`policy.json`、`project_meta.json`、`workspace.toml`、`AGENTS.md`，并在 `prompt_assembler.rs` 明确只读约束，彻底杜绝单轮任务目标覆盖用户全局计划。
- **极简单栏记忆卡片与弹窗编辑**：淘汰内联展开与 `run_id` 噪音，提供单栏记忆卡片、`MemoryEditorModal` 居中编辑框，以及标题可读性与空进展静默过滤硬门禁。

---

## 二、内置黑客浏览器与武器库扩展（TscanPlus & 品牌图标）

### 1. 内置「黑客浏览器」（持久代理 + Cookie 登录态共享引擎）
- **位置与架构**：在右侧抽屉的 **终端** 与 **子智能体** 之间新增 **浏览器** Tab（[HackerBrowserPane.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/HackerBrowserPane.tsx) + [hacker_browser.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/state/hacker_browser.rs)），基于 Tauri 2.13 嵌入式子 WebView 与独立持久化用户目录 `~/.handler/hacker_browser_profile`。
- **持久代理与抓包**：内置常驻 HTTP/HTTPS 代理（默认监听 `127.0.0.1:18089`，支持可选级联上游代理），可一键切换 **Handler 内置代理 / Burp Suite 8080 / Yakit 8083 / 自定义代理 / 直连**，切换代理与重启应用均保持授权测试账号登录态与 Cookie，并提供实时代理捕获记录视图。
- **Cookie 提取与 Agent 工具联动**：支持查看、复制 Header / cURL 与一键同步当前站点 Cookie（含 `HttpOnly` 与 `Secure`）；为 Agent 注入原生工具 `hacker_browser_get_cookies`、`hacker_browser_navigate`（受 `scope.md` 强护栏校验）与 `hacker_browser_traffic`。
- **精简冗余浏览器 MCP**：从发现库、模板及本地运行时配置清理重复的 `playwright-mcp` / `hackbrowser-mcp`，统一由内置黑客浏览器承担鉴权与 Cookie 获取。

### 2. `TscanPlus-mcp` 与 `TscanPlus (无影)` 武器库集成 & 真实品牌 Logo
- **MCP 发现库与本地无缝拉起**：在 [mcp_bus.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/state/mcp_bus.rs) 发现库新增 **`TscanPlus-mcp`**（`TideSec / 无影`），自动探测本机路径（如 `D:\Security\Tools\TscanPlus*`）及 HTTP/SSE 端口 `8088`；在 [transport.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/crates/handler-mcp/src/transport.rs) 修复宿主二进制工作目录问题（自动绑定可执行文件所在目录以正确加载 `config.yaml`、`config.db`、指纹库、POC 库及多代理池配置）。实测 `mcp stdio` 握手返回 **46 项工具**（`tscan_scan`、`cyber_search`、`subdomain_scan`、`ip_scan`、`url_scan`、`poc_scan`、`dir_scan`、`js_scan`、`pwd_crack`、`ak_verify`、`http_request`、`wx_*` 等）。
- **武器库软件与工具**：在 [tools.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/crates/handler-runner/src/tools.rs) 与 [tools_store.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/state/tools_store.rs) 新增 **`TscanPlus (无影)`** 与 `detect_local_tscanplus_binary()` 自动探测。
- **真实 Logo 定制**：在 [BrandIcons.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/BrandIcons.tsx) 为 `TscanPlus` / `TscanPlus-mcp` 启用真实图标 [tscanplus.png](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/public/icons/mcp/tscanplus.png)，为内置 `memory-mcp` 启用 Handler H-盾牌风格定制图标 [handler-memory.png](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/public/icons/mcp/handler-memory.png)。

---

## 三、UI/UX、稳定性与工程体验修复

1. **分割栏拖拽不再闪现弹回**：将 [RightDrawer.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/RightDrawer.tsx) 与 [Sidebar.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/Sidebar.tsx) 由 Framer Motion `animate={{ width }}` 替换为原生 `<aside style={{ width }}>`（拖拽中禁用过渡），加入 `setPointerCapture`，在 [TaskWorkbenchView.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/TaskWorkbenchView.tsx) 将右侧栏最大宽度上限放宽至 `1320px`（仅保留中间对话区最小 `320px`）。
2. **多层文件夹完整展开查看**：在 [state/mod.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/state/mod.rs) 将初始目录扫描重构为**广度优先 + 单目录公平配额**（目录优先、总上限 `1200`）防止单一目录挤占 Sibling 子目录，并新增按需懒加载命令 `list_workspace_dir`（[commands.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/commands.rs) / [bridge.ts](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/api/bridge.ts)），在 [ProjectOverview.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/ProjectOverview.tsx) 与 [RightDrawer.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/RightDrawer.tsx) 实现任意深度文件夹展开与打开编辑。
3. **输入框窄屏防重叠**：[Composer.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/Composer.tsx) 通过 `ResizeObserver` 监听实际宽度并分段折叠次级胶囊，防止与上下文进度环和停止/插入按钮重叠。
4. **流式对话取消强锁滚动**：[useStickToBottomSpring.ts](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/hooks/useStickToBottomSpring.ts) 检测向上滚动（滚轮/触控/键盘/滚动条拖拽）立即解除粘底并设置 500ms 冷却，仅用户主动回到底部 `12px` 内或点击回底按钮时重新粘底。
5. **项目 / 独立任务标签双向联动 & 工具流程图真全屏**：[App.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/App.tsx) `openTaskSurface` 自动同步左侧栏钻取态；[ResearchGraphView.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/ResearchGraphView.tsx) 全屏时通过 `createPortal(..., document.body)` 突破抽屉层叠限制并支持 `Esc` 退出。
6. **Docker `bridge` 权限自动放行与全局审批卡片**：[agent.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/agent.rs) 在未开启外连锁定且处于 `JevAutoJudge` / `Turbo` 时自动放行隔离 NAT `bridge` 网络，同时在 [App.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/App.tsx) 增加全局悬浮权限审批卡片，防止跨标签切换导致 `120s` 超时拒绝。

---

## 四、本地五知识库全量补齐（`E:\知识库`）

完成本地五知识库内容核查与空缺补齐，全部由只读 `ctf-knowledge` MCP 与 Handler 知识库引擎统一检索：

| 知识库 | 文件规模 | 覆盖内容与本次补齐说明 |
| :--- | :--- | :--- |
| **`ai知识库`** | `576` 篇 | AI 安全、Web/Java/PHP/Go/Python/Node/Rust/.NET、Pwn、代码审计、云与移动安全体系 |
| **`CTF 往年题复现库`** | `955` 篇 | 覆盖 `01-Web` 至 `13-OSINT` 全部 13 个方向真题复现与离线索引 |
| **`glibc内核版本对应表`** | `9` 篇（本次新建 8 篇 + 索引） | `glibc 2.23–2.40` 与发行版对照、堆防护演进、`IO_FILE`、`Linux 4.4–6.12` 内核与 CVE 台账、多架构 Syscall/ABI、ELF/`musl` 差异 |
| **`漏洞绕过速查表`** | `13` 篇（本次新建 12 篇 + 索引） | SQL 参数化、XSS/CSP、SSRF/URL 解析器、模板沙箱、文件上传解析、鉴权/JWT、命令调用、反序列化、XXE、反代与 HTTP 解析、AI/MCP 边界、SRC 业务逻辑核查表 |
| **`exp 模板库`** | `12` 篇（从 0 全量新建） | Web 三门控差分验证、IDOR 权限矩阵、JWT 基线审计、SSRF/HTTP 监听诊断、AI/MCP 静态检查、Pwn ELF/GDB 环境对齐、Crypto 数学工具集、Reverse Z3 位向量求解、SRC JEV 取证打包，以及 `离线环境/` 诊断与容器模板 |

---

## 五、全周期验证与构建结果

- **架构基准与集成测试**：
  - `cargo test --workspace`（全量 12 Crates + `T01–T28` + 5 项微基准）：**148 passed, 0 failed**（`T23` 提示词 **-41.2%**、5 场景平均 Token **25,600 → 5,946 (-76.8%)**；`T25` L1 `<12ms`、L2 劫持率 **0%**）
  - 后续迭代专项回归：`cargo test --offline -p handler-runner -p handler-mcp -p handler-brain` **41/41 PASS**；`handler-mcp kb_` **PASS**；`src-tauri` `v068_` **PASS**
- **前端与图标构建**：
  - `npx tsc --noEmit`（`apps/handler-desktop`）：**0 errors**
  - `vite build`：2,412 modules 打包完成，产出包含 `dist/icons/mcp/tscanplus.png` 与 `dist/icons/mcp/handler-memory.png`
- **知识库 MCP 验证**：
  - `E:\知识库\mcp\test_server.py`：**7/7 PASS**；跨五库关键词检索（`三门控` / `glibc 2.31` / `MyBatis` / `Z3 位向量`）均正常命中
- **版本号、本地安装与合规治理**：
  - 全仓 Cargo/npm/Tauri/README/CHANGELOG/scripts 标签统一更新为 `0.6.8` / `v0.6.8`
  - `scripts/install_local.ps1` 构建 Release `Handler.exe` 与 `handler-cli.exe` 并部署至 `C:\Users\roc\AppData\Local\Handler` **成功**
  - 全仓遵循 **Apache-2.0** 协议，本地设计文档已由 `.gitignore` 隔离
