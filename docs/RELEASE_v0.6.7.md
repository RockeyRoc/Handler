# Handler v0.6.7 完整更新与架构交付总结

- **发布版本**：`v0.6.7`
- **发布日期**：`2026-12-15`
- **基线版本**：`v0.6.6`（Commit `ffb4128`）
- **版本主题**：**SRC 实战模式、项目级全局资产态势母图、双层记忆与知识库自进化闭环、Composer 附件拖拽及纯正 Apache-2.0 仓库治理**

---

## 一、核心架构与能力升级

### 1. Composer 附件展示行与三入口统一上传
- **零负担附件展示行**：在 `Composer.tsx` 顶部「主机 / 工作区 / 外连锁 / 靶标」工具栏正上方新增独立、紧凑的附件展示行（无附件时折叠为 `0px`，有附件时最多 2 行内部滚动）。
- **三入口统一收口**：支持 Tauri 原生 `tauri://drag-drop`（直接传递本地路径零拷贝）+ Web 拖拽遮罩、左下角 `+` 多选文件选择器与 `Ctrl+V` 剪贴板截图/文件粘贴（自动命名 `paste_YYYYMMDD_HHMMSS.png`）。
- **SHA-256 去重落盘与摘要注入**：统一落盘至 `<workspace>/uploads/`，同哈希复用不重复存储；自动经 `doc_reader.rs` 提取页数、字符数与首段预览；发送时向本轮消息注入紧凑 `<attached_files>` XML，并在 `chat_messages.attachments_json` 持久化渲染可点击附件徽章。

### 2. 项目模式（`src` / `pentest` / `ctf` / `audit`）与确定性 Scope Guard
- **双入口模式切换**：在「新建项目」弹窗（名称与源文件夹之间）和「项目设置 → 基本信息」（标题与所在主机之间）全面支持 4 种项目模式，持久化至 `workspace.toml` 与 `project_meta.json`。
- **SRC 强护栏与目录规范化**：选中 `SRC 漏洞挖掘 (src)` 自动初始化 `scope.md` 授权边界、`assets/traffic/`、`runs/`、`memory/sessions/`、`reports/`、`uploads/`，向后兼容 `v0.6.6` 旧目录结构；`ScopeGuard` 对越界域名与黑名单路径实现 100% 确定性拦截。
- **模式感知 `SkillRouter`**：`src` 模式下自动提权 `src-*` 与 Web/API 技能并静默屏蔽 `ctf-*`；`ctf` 与 `audit` 模式分别倾斜对应技能族。

### 3. 项目级「全局态势图（资产母图）」与工作台
- **双图谱 + 锚点分离架构**：`handler.db` 增量迁移新增 `asset_nodes`、`asset_anchors`、`traffic_evidence` 表，将跨对话共享的目标资产与单对话探索动机图解耦关联。
- **右侧栏摘要卡片**：落位于项目首页右侧栏「文件」与「记忆」卡片之间，实时展示经 JEV 核验的 `严重 / 高危 / 中危 / 低危`（及待复核）漏洞计数、6 类资产总数与测试覆盖率进度条。
- **3 栏全屏工作台（`AssetGraphModal.tsx`）**：
  - 左栏：资产层级树（`根域名 → 子域名 → 站点/服务 → 接口 → 参数`）、状态筛选、手动新增与 `scope.txt` / `httpx` JSONL / Burp XML / HAR 1.2 批量归并导入。
  - 中栏：交互式资产与漏洞关系画布，支持一键以选中资产为靶标发起新对话。
  - 右栏：支持人工修改并设置 `manual_override = 1` 锁定防覆写、HTTP Request/Response 双栏流量时间线与子对话动机图双向跳转。
- **零薛定谔防污染门禁**：`Raw` 原始线索严禁进入母图；仅 JEV 裁决为 `Confirmed` / `Verify` 的漏洞可晋升至 `asset_anchors` 与严重度计数。

### 4. 双层项目记忆与证据驱动自进化引擎
- **双层项目记忆扩展**：在 `SharedMemoryEngine` 与项目记忆编辑器中新增 3 类实战记忆：`会话战报 (session_report)`、`全局资产 (global_asset)`、`攻防教训 (lesson_learned)`，双向镜像至 `memory/global_assets.md` 与 `memory/sessions/<run_id>.md`；新对话开局摘要严格封顶 `<= 1200 tokens`，保护 KV-Cache。
- **四阶段自进化引擎**（`crates/handler-brain/src/evolution.rs`、`kb_evolution.rs`）：
  1. **确定性惊奇度门控（`SurpriseScore`）**：综合 JEV 确认、WAF 拦截后绕过突破、KB 新颖度与漏洞等级打分；未核验 `Raw` 严禁进入全局知识库，高相似度条目（`>= 0.85`）自动去重。
  2. **ReasoningBank 正反双轨蒸馏**：同时提炼正向利用链与负向 WAF/误报避坑教训。
  3. **`KbSanitizer` 零泄露脱敏门禁 + Diff 提案与回滚**：自动替换为 `{{TARGET_HOST}}`、`{{AUTH_TOKEN}}`、`{{SESSION_COOKIE}}`、`{{INTERNAL_IP}}`、`{{CLOUD_SECRET}}` 并执行高熵扫描阻断；在 `KnowledgeBaseView.tsx` 提供 Unified Diff 审阅、在线微调、采纳写入、`.kb_history/` 一键回滚与 SQLite FTS5 即时增量重索引。
  4. **记忆衰减与 `skillopt` 遥测桥接**：引入类型差异化指数衰减与 `evolution_telemetry` 共享遥测表，与既有 `skillopt` 正交协同。

### 5. 18 项精选网安 MCP 发现库与 6 项 SRC 专属工业级 Skills
- **MCP 精选发现库（12 → 18 项）**：新增 `burp-mcp`、`caido-mcp`、`pd-recon-mcp`、`cyberspace-map-mcp`、`github-mcp`、`hexstrike-mcp`，均内置本地端口/运行时前置体检。
- **6 项 SRC 工业级多资产技能（48 → 54 项）**：新增 `src-scope-recon`、`src-js-webpack-hunt`、`src-authz-idor-matrix`、`src-business-logic`、`src-api-graphql-audit`、`src-report-composer`，统一遵循 `agents/trigger.yaml` + `assets/` + `references/` + `scripts/` 规范。

### 6. 纯正 Apache-2.0 仓库治理
- 全面对齐根 `LICENSE`（Apache License 2.0 完整条款 1–9 与 Appendix）、新增标准 `NOTICE`（`Copyright 2025-2026 RockeyRoc`），并统一全仓 12 个 Rust Crates、`handler-desktop/Cargo.toml`、`package.json` 与 `tauri.conf.json` 的 `Apache-2.0` 元数据。
- `.gitignore` 增量忽略 `DESIGN_*.md`、`docs/design/`、`BENCHMARK_draft_*.md` 等本地设计草稿，确保公开仓库零内部设计稿泄漏。

---

## 二、回归验收与构建验证

| 验证项 | 结果 | 说明 |
| :--- | :--- | :--- |
| `cargo test --workspace`（12 Crates 全量） | **PASS** | 全部单元测试、集成测试与 `handler-judge` 全绿 |
| `handler-bench` `T01–T16` + 5 项微基准 | **PASS (16/16 + 5/5)** | 既有可靠性、JEV 双锁、背压与安全清理基线零回归 |
| `handler-bench` `T17–T22`（v0.6.7 新增） | **PASS (6/6)** | 覆盖附件去重/注入、Scope Guard、母图去重/覆写、双层记忆/Token 封顶、自进化脱敏/Diff/回滚与 Apache-2.0 合规门禁 |
| `apps/handler-desktop` (`tsc --noEmit && vite build`) | **PASS** | TypeScript 严格校验与 Vite 生产打包零错误通过 |
| `apps/handler-desktop/src-tauri` 后端编译 | **PASS** | 全部新增 16 项 Tauri Commands 编译与类型校验通过 |
