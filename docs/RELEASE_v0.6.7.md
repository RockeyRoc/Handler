# Handler v0.6.7 完整更新与架构交付总结

- **发布版本**：`v0.6.7`
- **发布日期**：`2026-12-16`
- **基线版本**：`v0.6.6`（Commit `ffb4128`）
- **版本主题**：**SRC 实战模式、项目级全局资产态势母图、双层记忆与自进化闭环、多对话高稳架构、MCP 协议与提示词全链路升级、ClawsGO 级深浅双主题 UI 与纯正 Apache-2.0 治理**

---

## 一、核心架构与业务能力升级

### 1. Composer 附件展示行、三入口统一上传与原生多模态 Vision
- **零负担附件展示行**：在 `Composer.tsx` 顶部工具栏正上方新增独立紧凑的附件展示行（无附件时折叠为 `0px`，有附件时支持内部滚动与单条移出）。
- **三入口统一收口**：支持 Tauri 原生 `tauri://drag-drop`、Web 拖拽遮罩、左下角 `+` 多选文件选择器与 `Ctrl+V` 剪贴板粘贴（自动命名 `paste_YYYYMMDD_HHMMSS.png`），统一以 SHA-256 去重落盘至 `<workspace>/uploads/` 并经 `doc_reader.rs` 提取摘要注入 `<attached_files>` XML。
- **原生多模态识图与分级渲染**：为图片附件自动构造 OpenAI 兼容 `image_url`（非视觉模型自动透明降级纯文本），消息气泡上方独立展示圆角缩略图与点击全屏灯箱预览；非图片文件以蓝色可点击链接展示并支持直达工作区编辑器。

### 2. 项目模式（`src` / `pentest` / `ctf` / `audit`）、确定性 `ScopeGuard` 与精准 `SkillRouter`
- **双入口模式切换**：新建项目弹窗与项目设置均支持 4 类实战模式，持久化至 `workspace.toml` 与 `project_meta.json`；SRC 模式自动初始化 `scope.md` 与规范目录，向后兼容旧工作区。
- **确定性边界与防噪音技能路由**：`ScopeGuard` 100% 确定性拦截越界域名与黑名单路径；`SkillRouter` 升级为模式感知 + 样板文件黑名单 + 词边界匹配与意图得分门控，彻底消除无关对话误触发技能占用上下文的问题，并修复 Windows `\\?\` 路径映射至 WSL。

### 3. 项目级「全局态势图（资产母图）」与对话实时联动
- **双图谱 + 锚点分离架构**：`handler.db` 新增 `asset_nodes`、`asset_anchors`、`traffic_evidence` 表，通过 `AssetNormalizer` 归一化去重与 `manual_override = 1` 人工锁定防覆写，严禁未核验 `Raw` 线索污染母图。
- **右侧栏卡片 + 3 栏全屏工作台（`AssetGraphModal.tsx`）**：支持 `scope.txt` / `httpx` JSONL / Burp XML / HAR 1.2 批量归并导入、资产层级树筛选、交互式拓扑画布、HTTP Request/Response 双栏流量时间线与子对话动机图双向跳转。
- **对话内实时回写**：新增 `report_asset` 工具，开局目标/附件、`report_asset`、`report_capability` 与 `report_finding` 全部自动同步至全局资产母图并实时推送 `handler://asset-graph-updated` 刷新界面。

### 4. 双层项目记忆与证据驱动自进化引擎
- **双层项目记忆与每会话强制战报**：扩展 `session_report`、`global_asset`、`lesson_learned` 记忆类型，双向镜像至 `memory/global_assets.md` 与 `memory/sessions/<run_id>.md`（开局摘要封顶 `<= 1200 tokens`）；每轮对话无论正常结束、取消或异常中断均自动落盘带明确类型与范围的会话记忆。
- **四阶段自进化闭环**（`evolution.rs`、`kb_evolution.rs`、`KnowledgeBaseView.tsx`）：确定性 `SurpriseScore` 门控与相似度去重、ReasoningBank 正反双轨蒸馏、`KbSanitizer` 零泄露脱敏门禁、Unified Diff 审阅微调与 `.kb_history/` 一键回滚 + SQLite FTS5 即时增量重索引，以及 `evolution_telemetry` 桥接 `skillopt`。

### 5. 18 项精选网安 MCP、6 项工业级 SRC Skills 与纯正 Apache-2.0 治理
- **MCP 发现库（12 → 18 项）**：新增 `burp-mcp`、`caido-mcp`、`pd-recon-mcp`、`cyberspace-map-mcp`、`github-mcp`、`hexstrike-mcp` 并全部配备官方真实图标。
- **内置 Skills（48 → 54 项）**：新增 6 项 SRC 实战多资产技能（`src-scope-recon`、`src-js-webpack-hunt`、`src-authz-idor-matrix`、`src-business-logic`、`src-api-graphql-audit`、`src-report-composer`）。
- **纯正 Apache-2.0 治理**：全仓 `LICENSE`、`NOTICE`、12 个 Rust Crates 与桌面端工程元数据全面对齐 `Apache-2.0`，`.gitignore` 屏蔽本地设计草稿。

---

## 二、高稳定性、协议修复与全量系统提示词升级

### 1. 多对话防崩溃、非阻塞交互与运行时引擎加固
- **多对话防崩与零丢历史**：对 UNC/WSL 路径 SQLite 关闭 `mmap_size` 并配置 `busy_timeout = 4000`，将 14 个高频 Tauri 命令全面异步化（`async fn` + `spawn_blocking`），配合每轮增量 `upsert_chat_message` 断点落盘，彻底解决多对话并发卡死、闪退与历史丢失；同步实现即时删除项目无需重启、异步非阻塞目录选择/打开与首屏 JS 体积缩减 90%。
- **MCP 协议全链路修复**：`StdioMcpTransport` 严格按 JSON-RPC `id` 过滤服务端通知（修复 `playwright-mcp`）；`SseMcpTransport` 严格校验响应体并兼容 Streamable HTTP SSE（修复 `yakit-mcp`）；`osint_*` 兼容多参数别名，`mcp_call_server` 自动解析字符串化 JSON 并返回真实 `input_schema`。
- **子智能体同步、无上限自治循环、真实用量与活体压缩**：修复 `TauriEventSink` 与 `AsyncLaneManager` 桥接解决子智能体内容缺失；移除 `Solo/MasterWorker/Swarm` 人为 40 轮上限；增加 90s SSE 分片空闲超时与瞬态重试及统一收口；接入真实 API `usage` 计量与 80% 自动 / 手动在途无损上下文压缩；引入 `write_file_atomic` 根治跨 WSL/Windows 4096 字节 NUL 文件损坏，并收紧反早退守卫避免误提示。

### 2. 全量系统提示词 v0.6.7 升级（MCP-First 高效编排）
- 参考 CyberStrike 高效率实战方法论升级全部 11 份 `prompts/*.md` 与 5 处 Rust 运行时提示词装配层（保护 Layer-1 KV-Cache 稳定与零幻觉 JEV 护栏），内置清晰的工具/MCP 优先路由表、ReAct 闭环、并行只读合批、`>3` 次试探合并为 `scratch/` Python 批量脚本、`>20s` 扫描后台化、攻击链优先升级与高上下文富简报子智能体委派；启动时 `ensure_embedded_prompts` 自动平滑升级旧版 `~/.handler/prompts/*.md`。

---

## 三、UI 质感、丝滑动效与深浅双主题重塑

- **三栏层次与作用域化标签栏**：中间工作区独立圆角画布（左/右侧栏独立落在轨道上，顶部标签绝不覆盖侧边栏），且多任务标签仅在「新任务」「项目」「任务对话」展示。
- **无边框色阶与 29 处白线根因清零**：全面修复 Tailwind v3 下 CSS 变量边框透明度修饰回退为纯白的问题，深色模式重构为「深黑居中画布 `#111112` × 雾灰外框 `#1c1c1e` × 协调哑光灰对话卡片 `#1e1e21`」，移除生硬顶底分割线。
- **过长文字渐隐与丝滑物理动效**：引入 `.fade-text-right` / `.fade-scroll-right` 渐变隐去遮罩取代生硬 `...`；左右侧栏均改为单节点连续宽度滑轨动效（`280ms cubic-bezier(0.22, 1, 0.36, 1)` + 固定宽度内层防文字重排抖动），同步升级顶部标签与右侧栏胶囊 Dock 弹簧高亮动画及欢迎页 Bento 过渡动画。
- **全站胶囊控件与浅色主题深度校准**：主机池 WSL 操作项、Shell 切换器、PTY 工具栏与全站下拉框全部统一为胶囊形；补齐深色 / 浅色 / 跟随系统三套完整语义变量（含输入框、激活标签、Markdown 正文/代码块、图谱边标签与全局态势图四级严重度卡片高对比配色），彻底消除浅色模式黑块与低对比发白异常。

---

## 四、回归验收与构建验证

| 验证项 | 结果 | 说明 |
| :--- | :--- | :--- |
| `cargo test --workspace`（12 Crates 全量） | **PASS** | 全部单元测试、集成测试与 `handler-judge` 全绿 |
| `handler-bench` `T01–T22` + 5 项微基准 | **PASS (22/22 + 5/5)** | 覆盖原有可靠性/JEV 基线及 v0.6.7 附件、Scope Guard、母图、双层记忆、自进化与 Apache-2.0 门禁 |
| `apps/handler-desktop` (`tsc --noEmit && vite build`) | **PASS** | TypeScript 严格校验与 Vite 生产打包零错误通过 |
| `scripts/install_local.ps1` + `clean_workspace.ps1` | **PASS** | 本地 Release 完整部署至 `AppData\Local\Handler`，工作区瘦身至 **191.46 MB** |
