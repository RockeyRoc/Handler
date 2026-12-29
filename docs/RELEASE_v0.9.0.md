# Handler v0.9.0 完整变更、架构融合与界面升级总结

* **发布日期**：`2026-12-29`
* **版本标签**：`v0.9.0`
* **许可证**：`Apache-2.0`（详见 [docs/V090_LICENSE_PROVENANCE.md](V090_LICENSE_PROVENANCE.md)）
* **本地部署路径**：`<LOCALAPPDATA>/Handler`（含 `Handler.exe` 桌面端、`handler-cli.exe` CLI、`handler-server.exe`、`skills/`、`kb/`、`prompts/`、`weapons/`）
* **验证状态**：`handler-core --lib`（21/21 PASS）· `handler-bench` `T93–T120` 7 组回归套件（25/25 PASS）· 21 个 Rust Crate 全量编译 PASS · 前端 `tsc --noEmit && vite build`（2,800 模块，0 错误）PASS · 浏览器 1440×900 视觉与交互实测 PASS · `scripts/hygiene_check.py`（1,228 文件，0 违规）PASS

---

## 一、核心目标：将 Codex 单核隔离、Claude 异步语义与 Handler 攻防工作台接入同一条可审计执行链

Handler v0.9.0 在完整保留 v0.8.x 既有攻防能力（`:6521` ScopeGuard、ARTEX 渗透/SRC 5 视图与纯净态势图、CTF 7 分类看板、三档 FTS5/BM25 知识库、JEV 独立裁决、13+ 自定义智能体中心、内置浏览器与底部 PTY 终端）的基础上，新增 5 个核心 Rust Crate（总计 21 Crates）并完成桌面端全量界面重构与代码巡检修复。

```text
User / Desktop / CLI / Docker
        │
        ▼
[handler-protocol]  单一权威协议源（Thread / Turn / Item / Approval / AsyncTask / Evidence）
        │           + 独占写租约（防双轨并发写）+ 规范 thread/compact/start + 持久化 steer
        ▼
[handler-policy]    显式 privilege_rank() 权限天花板 + 不可提升安全红线 + Deny > Ask > Allow
        │           + 15 类全生命周期 Hooks（强类型 Rust + 外部 JSON stdin/stdout）+ 改写后重验
        ▼
[handler-tools]     HandlerTool 统一契约 + 按资源 RwLock（只读并行 / 写串行）+ attempt_id 追踪
        │           + Skill / MCP / Plugin 渐进式目录与隔离审计
        ▼
[handler-exec]      版本化 ExecutionPlan + TopicJailExecutor 零执行预检
        │           + 诚实平台隔离探测（Unisolated 如实上报）+ 仅结构化 SandboxDenied 受控重试
        │           + 外部 CLI 托管网关边界与越界硬阻断
        ▼
[handler-core/JEV]  FlagSourceGuard 完整因果链（Shell AST / exit_code == 0 / 格式串 / 跨题防污染）
        │           + 独立 JEV 裁决（子代理禁止自宣 Confirmed）
        ▼
[handler-memory]    分域 TopicMemory（200 行 / 25 KiB 预算 + indexNotUpdated 重建）
                    + 外部锁/租约两阶段归并 + blobs/<sha256> 外置 + 3 次压缩熔断 + 6 点崩溃对账
```

---

## 二、后端架构与核心模块（M1–M8 / T93–T120）

### Phase 0 / M3.1 / M8：止血、精确路由与工作区治理（`handler-core`, `handler-brain`, `handler-cli`）
- **精确 `/slug` Skill 触发与防污染路由（`crates/handler-core/src/skills.rs`、`apps/handler-desktop/src-tauri/src/agent.rs`，T93 / T108）**：
  - 实现 `extract_slash_skill_tokens()` 与 `plan_skill_router_injection()`，严格仅匹配完整 `/slug` 命令，彻底屏蔽 URL（如 `https://example.com/a`）与文件路径（如 `/etc/passwd`、`<USER_HOME>/demo/a`）的误触发。
  - 区分首轮与回合中注入角色，保护 LLM KV-Cache 前缀稳定。
  - 深度巡检修复 `agent.rs` 两处隐患：① CTF 模式下若当前题域尚无 `attachments/`，不再回退扫描整个工作区根目录（消除跨题特征泄漏）；② 修复 `newly_activated_cards` 初始化，杜绝已激活技能在后续回合被重复注入。
- **FlagSourceGuard 完整因果链（`crates/handler-core/src/ctf_ledger.rs`、`agent.rs`，T94）**：
  - 新增 `FlagSourceGuard::scan_tool_output_with_context()` 与 `FlagCandidateInput`，在进入 JEV 之前严格校验工具 `exit_code == 0`、非超时、Shell AST 路径黑名单、格式串/占位符过滤、跨题域阻断与 staged 附件过滤；保留原始输出但不放行非法候选进入 Confirmed 或长期记忆。
- **CTF 多信号分类、附件去重与工作区整理（`crates/handler-core/src/ctf_intake.rs`、`doctor.rs`、`crates/handler-cli/src/doctor.rs`，T95 / T110）**：
  - 支持基于题干、文件名与二进制特征的多信号 CTF 分类，以及基于 SHA-256 的附件去重，硬拒绝 NTFS ADS（`:$DATA`）与符号链接越界逃逸。
  - 新增 `handler doctor --normalize-project [--apply]`，默认 dry-run 生成变更清单并支持可验证回滚。
- **非破坏性记忆迁移与双读一致（`crates/handler-brain/src/migration.rs`，T96）**：
  - 提供旧记忆盘点、dry-run 映射、`brain.db` 强制人工复核门禁、幂等迁移、中断回滚及 Desktop/CLI 逻辑单源双读适配器。

### M1：权威单核协议与状态机（`crates/handler-protocol/`、`crates/handler-server/src/lib.rs`，T103 / T113）
- 新增 `handler-protocol` 统一定义 `Thread`、`Turn`、`ThreadItemPayload`、`ApprovalEnvelope`、`AsyncTask`、`EvidenceRef` 权威 Schema。
- 规范上下文压缩方法 `thread/compact/start`（保留兼容别名映射），实现带 `expected_turn_id` 的持久化 turn steering、会话分叉边界（明确区分会话分叉与工作区隔离），以及独占线程写租约防止 Desktop/CLI/Docker 双轨并发写冲突。

### M2：执行隔离、TopicJail 与外部 CLI 边界（`crates/handler-exec/`，T99 / T106 / T107）
- 新增 `handler-exec`（`lib.rs`、`external_cli.rs`），定义版本化 `ExecutionPlan` 与 `TopicJailExecutor` 零执行预检。
- 实现诚实平台隔离探测器 `probe_platform_isolation()`：宿主机无可用 OS 命名空间或沙箱后端时明确返回 `IsolationLevel::Unisolated`，绝不将路径检查伪装为系统级硬沙箱。
- 严格限定仅结构化 `SandboxDenied` 可进入受控降级/审批重试；业务非零退出、Hook 拒绝、参数错误或超时绝不触发提权。
- 外部 CLI（Codex / Claude Code / CyberStrike 等）纳入托管边界，统一走 `:6520` / `:6521` 网关并硬阻断越界调用。

### M3 & M4：统一工具契约、作用域权限矩阵与全生命周期 Hooks（`crates/handler-tools/`、`crates/handler-policy/`，T97–T98 / T100 / T112 / T115 / T117）
- **`handler-tools`**：统一 `HandlerTool` 契约，按规范化资源引入异步 `RwLock` 调度器（只读工具并行、写操作串行），记录每次执行的 `attempt_id` 与结构化失败回执，并提供 Skill / MCP / Plugin 渐进目录与扩展隔离审计。
- **`handler-policy`**：
  - 显式 `privilege_rank()` 权限天花板与不可提升安全红线，按 `Deny > Ask > Allow` 作用域规则裁决，无审批通道时对高危操作直接拒绝。
  - 实现 15 类全生命周期 Hook 运行时（强类型 Rust Hook + 外部 JSON stdin/stdout 回调），提供 `registered → started → responded → applied` 证据链；PreToolUse 改写参数后自动作废旧审批并重走完整策略校验；覆盖超时、取消与审批竞态保护。

### M5 & M7：分域记忆、两阶段归并、压缩熔断与崩溃恢复（`crates/handler-memory/`，T101–T102 / T111 / T114 / T116）
- **`scoped_store.rs`**：实现分域 `TopicMemory`（`MEMORY.md` 200 行 / 25 KiB 预算 + 按需 `topics/*.md`），索引更新失败时诚实标记 `indexNotUpdated` 并支持确定性重建；引入外部锁与提取租约执行两阶段长期记忆归并，防止跨角色/跨题泄漏。
- **`compaction.rs` / `rewind.rs` / `crash_journal.rs`**：支持大输出外置 `blobs/<sha256>` 指针化、保护关键锚点与 3 次连续压缩失败熔断；支持仅对已跟踪文件的 Rewind 回退并明确报告未跟踪与外部副作用边界；落地 6 点崩溃对账日志防重复外发。

### M6：L1/L2/L3 异步编排与证据链（`crates/handler-swarm/src/v090_collab.rs`，T104–T105 / T118–T120）
- 实现异步子智能体完整状态机（首个 `result:success` 回执不提前取消异步监听，取消与超时沿父子调用链严格传播）。
- 引入 Fencing `TaskClaim`、有界幂等 Mailbox、Lane 隔离与审计合并，强制子智能体禁止自宣 `Confirmed`（必须经独立证据链与 JEV 复核）。

---

## 三、桌面端 UI 暖炭编辑风格重做（100% 保留 Handler 全功能）

参考现代化桌面端编排交互，在 **100% 保留 Handler 既有安全功能**（CTF 7 分类看板、Pentest/SRC 5 视图工作台与全局态势图、子智能体抽屉、内置浏览器、底部 PTY 终端、武器库/Skills/MCP/Docker/Agent 网关、知识库、主机池与团队房间）的基础上，完成前端视觉与交互重塑：

| 模块 | 核心改动文件 | 亮点说明 |
| --- | --- | --- |
| **暖炭色板与排版系统** | `apps/handler-desktop/src/index.css` | 统一暖炭暗色变量（`#191918` 全铺无缝主画布、`#1f1f1d` 左侧栏、`#262624` 输入框/卡片、`#282826` 浮层/模态框、`#2c2c29` 用户气泡、`#d97757` 激活发送键、`#3b82f6` `/` 技能选中高亮），新增 `.font-editorial-serif` 衬线标题与 `.kbd-cap` 键帽样式，同时保持明暗主题自适应 |
| **全铺外壳、顶栏与侧栏** | `App.tsx`、`TitleBar.tsx`、`Sidebar.tsx` | 移除主画布浮动圆角缝隙，改为全铺 `#191918` 画布 + 1px 极细分割线；顶栏精简为 `Handler v0.9.0` 静谧导航；侧栏对齐 `+ 新任务`、直连 `搜索` 与 `主机 / 智能体 / 武器库 / 知识库` 并去除冗余噪声徽章 |
| **欢迎页与输入框** | `WelcomeView.tsx`、`Composer.tsx` | 居中展示 **Handler 官方 Logo（`HandlerLogo`）** 与衬线问候语；暖炭圆角输入框 + 激活态珊瑚色发送键 + 单行静谧快捷入口（实战场景 / 使用指南 / 会话接力），完整保留主机、工作区、断网锁、GOAL、模型胶囊与权限模式切换 |
| **双栏 `/` 技能面板与 `Ctrl+K` 搜索** | `SlashCommandPalette.tsx`、`GlobalSearchModal.tsx` | 左侧浮动命令/技能列表（蓝底白字高亮）+ 右侧独立详情浮卡（展示描述、标签与 `URL / 路径不触发` 说明）；居中 `#282826` 全局搜索模态框支持 `全部 / 会话 / 产物 / 项目 / 技能` 5 类过滤胶囊与底部键帽栏 |
| **对话编排流与右侧抽屉** | `TaskWorkbenchView.tsx`、`RightDrawer.tsx`、`ScopedApprovalModal.tsx`、`ProgressiveToolTimeline.tsx` | 740px 居中对话流、无外框极细竖线思考折叠区、工作区相对路径展示、长上下文一键压缩提示；正式接入 `ScopedApprovalModal` 诚实展示作用域与隔离等级；右侧抽屉新增 `Outputs · 交付物` 大写扩展名标签与 `Used in this session` 汇总区，并保留全部 7 个功能标签与 JEV 4 态核验 |
| **项目总览与武器库** | `ProjectOverview.tsx`、`ArsenalView.tsx`、`SubagentDrawer.tsx` | 项目总览采用衬线标题 + 嵌入式输入框 + 右侧极简分割线元信息列（人格与指令 / 文件 / 记忆 / 能力与扩展）；武器库采用衬线 `武器库与插件` 标题 + 单行 5 分段标签栏；子智能体抽屉支持 `等待审批 / 运行中 / 已结束` 分组 |

---

## 四、自动化验收矩阵与诚实边界声明

### 1. 已通过验收项

| 套件 / 命令 | 覆盖范围 | 结果 |
| --- | --- | --- |
| `cargo test -p handler-core --lib --offline` | 核心单元回归 | **PASS (21/21)** |
| `cargo test -p handler-bench --test regression_t93_t96 --offline` | T93, T94, T95, T96 | **PASS (4/4)** |
| `cargo test -p handler-bench --test regression_t97_t98 --offline` | T97, T98, T112, T115 | **PASS (3/3)** |
| `cargo test -p handler-bench --test regression_t99_t100 --offline` | T99, T100, T107, T117 | **PASS (3/3)** |
| `cargo test -p handler-bench --test regression_t101_t102 --offline` | T101, T102, T111, T113, T114, T116 | **PASS (5/5)** |
| `cargo test -p handler-bench --test regression_t103 --offline` | T103（单核等价与独占租约） | **PASS (1/1)** |
| `cargo test -p handler-bench --test regression_t104_t110 --offline` | T104–T110（异步回流、Lane、外部 CLI、Skill、A/B、Doctor） | **PASS (6/6)** |
| `cargo test -p handler-bench --test regression_t118_t120 --offline` | T118, T119, T120（证据链、许可清单、全链路 E2E） | **PASS (3/3)** |
| `cargo build --workspace --offline` | 21 个 Rust Crate 全量构建 | **PASS (21/21)** |
| `tsc --noEmit` + `vite build` | 前端 TypeScript 与生产构建（2,800 模块） | **PASS (0 errors)** |
| Live Browser UI Verification (`1440×900`) | 欢迎页 Handler Logo、`/` 浮动面板与 URL/路径负对照、`Ctrl+K` 搜索、项目总览与武器库 | **PASS (0 console errors)** |
| `python3 scripts/hygiene_check.py` | 全仓零本地路径/主机名/凭据门禁 | **PASS (1,228 files, 0 violations)** |

### 2. 宿主环境边界说明（诚实标注 `not_run`）
- **Linux `bwrap` 命名空间硬隔离实测 / Windows AppContainer / macOS Seatbelt 运行矩阵（T99 原生 OS 沙箱分支）**：受限于无嵌套 user namespace 的容器环境，当前环境已通过 `probe_platform_isolation()` 诚实返回 `Unisolated` 并在硬隔离模式下拒绝静默降级；需在开启 user namespace 的宿主机或原生 Windows/macOS 上补充实测。
- **Windows 原生 Tauri 安装包构建（`.\scripts\install_local.ps1`）**：前端 `dist/` 与 Rust 工作区代码均已更新就绪，Windows `.exe` 最终内嵌构建需在本地 Windows PowerShell 中执行：
  ```powershell
  .\scripts\install_local.ps1
  ```
