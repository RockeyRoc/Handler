# Handler v0.8.0 迭代优化与问题修复总结

* **整理日期**：`2026-12-27`
* **适用版本**：`Handler v0.8.0`（SQLite Schema `v69`）
* **部署位置**：`<LOCALAPPDATA>/Handler`（Desktop + CLI + Server 同步更新）
* **验证状态**：`handler-store` 回归测试 PASS · 前端 `tsc --noEmit && vite build` PASS · Tauri Release 构建部署 PASS · `scripts/hygiene_check.py` 全仓 0 违规 PASS

---

## 一、项目首页、工作台与双模式导航重构

### 1. 项目首页与顶部操作栏统一
- **恢复原有项目首页布局**：在 [ProjectOverview.tsx](../apps/handler-desktop/src/components/ProjectOverview.tsx) 保留原有核心入口与文件区，将任务区域升级嵌入控制台总览面板 [ProjectConsoleDashboard.tsx](../apps/handler-desktop/src/components/pentest/ProjectConsoleDashboard.tsx)。
- **顶部操作栏收口**：在 [TitleBar.tsx](../apps/handler-desktop/src/components/TitleBar.tsx) 统一放置侧边栏折叠开关与全局搜索按钮，并统一左侧折叠展开按键的全局视觉样式。
- **侧边任务列表精简**：在 [Sidebar.tsx](../apps/handler-desktop/src/components/Sidebar.tsx) 中，「项目任务」与「独立任务」默认最多展示 6 条，超出部分支持一键展开/收起；项目任务 `...` 菜单在「删除」上方新增「归档 / 取消归档」，并与工作台任务视图实时同步。

### 2. SRC / 安全评估模式工作台融合
- **可折叠「测试项目」导航**：仅保留 **任务 / 发现 / 资产 / 态势图** 四个子视图，移除冗余的「新建任务」按钮，补全「全部状态」「全部分类」「并发设置」「分类管理」完整交互（[PentestWorkbenchView.tsx](../apps/handler-desktop/src/components/pentest/PentestWorkbenchView.tsx)）。
- **全局态势图合并与数据对齐**：
  - 将原首页全局态势图正式合并至「测试项目 → 态势图」，复用 [AssetGraphModal.tsx](../apps/handler-desktop/src/components/AssetGraphModal.tsx) 与 [assetSync.ts](../apps/handler-desktop/src/components/asset-graph/assetSync.ts)。
  - 态势图默认折叠左右两侧边栏、保留左上角悬浮图例，节点与状态配色在 **发现 / 资产 / 态势图** 三处完全统一，并实时同步真实 `runs` 与 `asset_graph.db` 资产数据。

### 3. CTF 模式专项适配与看板重塑
- **移除首页旧看板**：从项目首页移除旧版 `比赛进度看板` 卡片，避免与赛题工作台重复。
- **可折叠「竞赛项目」工作台**：按 CTF 竞赛语义将漏洞风险维度切换为赛题分类（`Web` / `Pwn` / `Reverse` / `Crypto` / `Misc` / `AI` / `其他`），子视图精简为 **任务 / 发现 / 看板**。
- **交互式节点赛题看板**：新增 [CtfSituationBoard.tsx](../apps/handler-desktop/src/components/pentest/CtfSituationBoard.tsx)，每道赛题以独立节点呈现，保留节点详情与状态信息。
- **人工赛题分类同步**：支持通过胶囊下拉框对题目进行人工改类，并自动同步至控制台、发现与看板视图。
- **恢复单对话动机攻击图**：找回每个对话（含 CTF 与 SRC 模式）的动机攻击图展示与实时刷新逻辑（[TaskWorkbenchView.tsx](../apps/handler-desktop/src/components/TaskWorkbenchView.tsx)）。

---

## 二、智能体中心、子智能体同步与外部 Agent 控制

### 1. 智能体界面修复与 Logo 体系
- **修复渲染崩溃**：排查并修复点击智能体/子智能体界面时触发的 TDZ 异常（`Cannot access 'H' before initialization`），将图标逻辑拆分至独立模块 [AgentRoleLogo.tsx](../apps/handler-desktop/src/components/agents/AgentRoleLogo.tsx)。
- **专属视觉标识**：为所有内置智能体与自定义智能体配备独立风格化 Logo，并在 [AgentsCenterView.tsx](../apps/handler-desktop/src/components/AgentsCenterView.tsx)、[Composer.tsx](../apps/handler-desktop/src/components/Composer.tsx) 与子智能体抽屉保持一致展示。

### 2. 智能体与武器库 100% 同步及提示词注入
- **配置与能力同源**：统一 [AgentsCenterView.tsx](../apps/handler-desktop/src/components/AgentsCenterView.tsx)、[Composer.tsx](../apps/handler-desktop/src/components/Composer.tsx)、[agents_registry.rs](../crates/handler-core/src/agents_registry.rs)、[agent_modes.rs](../apps/handler-desktop/src-tauri/src/agent_modes.rs) 与 [async_lanes.rs](../apps/handler-desktop/src-tauri/src/async_lanes.rs) 的注册表数据源（15 个内置 + 自定义智能体），按角色合理分配默认工具、技能与 MCP。
- **动态注入子智能体系统提示词**：运行时从武器库实时拉取已启用的内置工具、CLI 武器、Skills 与 MCP 服务清单并注入每个子智能体的 System Prompt，确保主/子智能体能力定义一致且可直接正常调用。

### 3. 外部 Agent CLI 与 MCP 服务修复
- **外部 CLI 控制修复**：修复 `codex`、`opencode`、`cyberstrike`、`openclaw` CLI 启动失败问题，参考 `muteki` 控制模式优化外部 Agent 进程生命周期与 PTY 交互（[host_pty.rs](../apps/handler-desktop/src-tauri/src/host_pty.rs)、[state/arsenal.rs](../apps/handler-desktop/src-tauri/src/state/arsenal.rs)）。
- **MCP 故障修复**（[state/mcp_bus.rs](../apps/handler-desktop/src-tauri/src/state/mcp_bus.rs)）：
  - `github-mcp`：补全 `GITHUB_PERSONAL_ACCESS_TOKEN` 环境变量及 `gh auth token` 自动回退，消除匿名 API 限流（403 rate limit）。
  - `tscanplus-mcp`：修正启动工作目录（CWD），确保正确读取同目录 `config.yaml` 测绘引擎配置。

---

## 三、执行环境策略：直连宿主机 Bash + 保留 Docker 与 MCP

- **彻底移除 L1 Python 沙盒（`code_mode`）**：
  - 在 [agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)、[agent_modes.rs](../apps/handler-desktop/src-tauri/src/agent_modes.rs) 与 [react.rs](../crates/handler-runtime/src/react.rs) 中不再向模型暴露 `code_mode` 沙盒工具；历史或兜底调用直接路由至当前宿主机的 `run_shell`。
  - 在 WSL Kali 项目中，所有常规命令、扫描工具与 Python 脚本均直接通过 WSL Kali 原生 `bash`（`run_shell` / `start_background_task`）执行。
- **保留 Docker 容器与 `docker` MCP 协作能力**：
  - 在 [agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)、[agent_modes.rs](../apps/handler-desktop/src-tauri/src/agent_modes.rs)、[agents_registry.rs](../crates/handler-core/src/agents_registry.rs)、[AgentsCenterView.tsx](../apps/handler-desktop/src/components/AgentsCenterView.tsx) 与 [state/docker.rs](../apps/handler-desktop/src-tauri/src/state/docker.rs) 中完整保留 `container_run`、`container_session_start`、`container_session_exec`、`container_session_stop` 工具与 `docker` MCP 服务，按需调用 `java8` / `sage` / `pwn` / `forensics` 等隔离工具槽位。

---

## 四、知识库、向量检索与武器库技能进化

### 1. 知识库结构补全与外部库接入
- **双栏预览与编辑保留**：优化 [TacticalKbView.tsx](../apps/handler-desktop/src/components/TacticalKbView.tsx)，保留右侧边栏预览与在线编辑能力以及原有进化理论与演化提案机制。
- **内置知识库扩容**：补全 `kb/04-Cloud-K8s/`、`kb/05-AD-Internal/`、`kb/06-AI-Security/`、`kb/09-API-GraphQL/` 等目录并同步种子加载逻辑（[seed.rs](../crates/handler-kb/src/seed.rs)）。
- **外部知识库自动挂载**：在 [v080_rpc.rs](../crates/handler-server/src/v080_rpc.rs) 启动时自动桥接 `<HANDLER_HOME>/kb_config.json` 中配置的本地外部知识库，并通过 SHA-256 增量同步维护索引。

### 2. 图片预览恢复与向量混合检索
- **恢复 Markdown / Obsidian 图片预览**：在 [lib.rs](../crates/handler-server/src/lib.rs) 与 [store.rs](../crates/handler-kb/src/store.rs) 修复 `/api/kb/asset` 多根目录资源解析、URL 解码及相对路径 `asset_target` 回填，前端支持标准 Markdown 图片与 Obsidian `![[image.png]]` 语法内联预览及点击放大（Lightbox）。
- **接入向量混合检索（RRF）**：在 [shared_memory.rs](../crates/handler-brain/src/shared_memory.rs)、[state/settings.rs](../apps/handler-desktop/src-tauri/src/state/settings.rs) 与 `kb/search` 路由中贯通 `/v1/embeddings` 向量化、测试连接/重建索引与 BM25 + 向量 RRF 融合排序。

### 3. 武器库技能分类与 SkillOpt 对话沉淀
- **全量内置技能分类**：在 [ArsenalView.tsx](../apps/handler-desktop/src/components/ArsenalView.tsx) 与 [constants.tsx](../apps/handler-desktop/src/features/skills/constants.tsx) 完成武器库所有内置技能的分门别类整理。
- **对话关键步骤提炼 Skill**：扩展 [skill_opt.rs](../crates/handler-brain/src/skill_opt.rs) 与前端触发入口，支持将单次对话中的关键研究过程与验证步骤自动提炼为标准可复用 Skill。

---

## 五、全局 UI 规范、并发上限与细节修复

- **文案合规清理**：全面清理前端界面中的外部旧称与敏感词，统一为 Handler 自身术语体系。
- **全仓胶囊下拉框**：将全仓原生 `<select>` 控件统一替换为胶囊风格选择器 `CapsuleSelect`。
- **顶栏永不被遮挡**：审计并调整所有侧边抽屉与弹窗定位（统一 `top-9` 起始偏移），避免覆盖主窗口顶部标题栏与操作按钮。
- **表格与按钮防变形**：为发现/资产/任务表格中的标签、风险等级与操作按钮补全 `whitespace-nowrap`、`inline-flex` 与 `shrink-0`，彻底解决窄屏下文字竖排挤压与胶囊变形问题。
- **并发配置上限提升**：在 [SettingsView.tsx](../apps/handler-desktop/src/components/SettingsView.tsx)、[PentestWorkbenchView.tsx](../apps/handler-desktop/src/components/pentest/PentestWorkbenchView.tsx) 与 [pivot_ledger.rs](../crates/handler-core/src/pivot_ledger.rs) 中将最大并发数提升至 `100`，默认值统一设为 `16`。

---

## 六、已删任务复活修复与全局同步删除（Schema v69）

### 1. 根因定位
- 点击项目加载任务列表时，`list_runs()` 会调用 `reconcile_runs_from_audit_jsonl()` 扫描 `.handler/runs/audit.jsonl` 回补缺失行。
- 此前 `delete_run()` 仅删除了 SQLite `runs` 行，既未剔除 `audit.jsonl` 中的对应日志，也无墓碑记录，且未级联清理 `lane_outcomes`、全局 `orchestration.db`、`subagent_parts/*.json`、`challenges/<cat>/<run_id>`、`.handler/topics/<run_id>.category`、`ctf_ledger.json` 与 Docker staging 镜像，导致已删任务每次点击项目都会以原始 `run_id` 复活并残留关联信息。

### 2. 全链路全局同步删除实现
- **SQLite 墓碑表与全表级联**（[schema.rs](../crates/handler-store/src/schema.rs)、[store.rs](../crates/handler-store/src/store.rs)）：
  - Schema 升级至 `v69`，新增 `deleted_runs (run_id, deleted_at)` 墓碑表；`reconcile_runs_from_audit_jsonl()` 自动跳过已删除的 `run_id`。
  - `delete_run()` 在单事务内级联删除 20+ 张关联表并写入墓碑；新增 `purge_orchestration_for_session()` 同步清理全局 `orchestration.db` 并返回对应 `dispatch_id`。
  - [pentest_store.rs](../crates/handler-store/src/pentest_store.rs) 新增 `delete_task_and_findings()`；[ctf_ledger.rs](../crates/handler-core/src/ctf_ledger.rs) 新增 `CtfLedger::remove_run_records()`。
- **Desktop 与 CLI 一致清理**（[state/mod.rs](../apps/handler-desktop/src-tauri/src/state/mod.rs)、[assets.rs](../crates/handler-cli/src/assets.rs)）：
  - 删除任务时同步取消活跃/后台进程、原子剔除 `audit.jsonl` 匹配行、删除 `.handler/runs/<id>`、`runs/<id>`、`.handler/topics/<id>.*`、`challenges/<cat>/<id>`、`ctf_ledger.json` / `submissions.jsonl` 记录、`orchestration.db` + `subagent_parts/<dispatch_id>.json`、`PentestStore` 任务与发现以及 `CTF_WORK_ROOT/ws_*` Docker 镜像目录中的对应文件。
- **前端状态与缓存实时联动**（[App.tsx](../apps/handler-desktop/src/App.tsx)、[PentestWorkbenchView.tsx](../apps/handler-desktop/src/components/pentest/PentestWorkbenchView.tsx)）：
  - 删除任务后同步清理打开标签页、归档/分类/星标/CTF 分类覆盖等 `localStorage` 键、子智能体与后台任务状态，并实时刷新工作区文件树、总览、任务、发现、资产、态势图与 CTF 看板。
- **历史残留已清理**：同步清除了项目中已删除但此前反复复活的僵尸任务残留文件、审计行、数据库记录与子智能体分片文件，并写入墓碑。

---

## 七、验证与部署记录

| 验证项 | 命令 / 目标 | 结果 |
| --- | --- | --- |
| 任务删除防复活与全表级联回归测试 | `cargo test -p handler-store deleted_run_tombstone_prevents_audit_jsonl_resurrection_and_cascades_all_tables`（[store_tests.rs](../crates/handler-store/tests/store_tests.rs)） | PASS |
| 全仓卫生门禁（零本地路径/主机名/密钥） | `python3 scripts/hygiene_check.py` | PASS（0 违规） |
| 后端 CLI & Server Release 构建 | `cargo build --release -p handler-cli -p handler-server` | PASS |
| 前端类型检查与生产构建 | `tsc --noEmit && vite build` | PASS |
| 桌面端 Tauri Release 构建与本地安装 | `scripts/install_local.ps1` → `<LOCALAPPDATA>/Handler` | PASS |
