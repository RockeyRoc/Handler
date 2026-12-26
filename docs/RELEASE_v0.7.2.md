# Handler v0.7.2 完整变更与功能总结

* **发布日期**：`2026-12-26`
* **版本标签**：`v0.7.2`
* **许可证**：`Apache-2.0`
* **本地部署路径**：`C:\Users\roc\AppData\Local\Handler`（含 `Handler.exe` 桌面端、`handler-cli.exe` CLI、`handler-server.exe` 及 `icons\icon.ico`，桌面快捷方式 `Handler.lnk` 指向 `Handler.exe`）
* **验证结果**：`T51–T68`（18/18 PASS）+ `T01–T50` 回归套件 + `npx tsc --noEmit && vite build` + Tauri `cargo check` / Release 编译部署全部通过

---

## 一、v0.7.2 核心架构底座

### 1. 原生融合集群（Native Fused Cluster）、武器库投射与严格模式边界
- **严格执行模式边界（`ModeExecutorPolicy`）**：
  - `MasterWorker` 模式严格限定仅调度内部预设子智能体（拒绝外部 CLI 与远程 Runner）。
  - `Swarm` 模式开放内部子智能体 + 已启用的外部 CLI（Codex / Claude Code / CyberStrike / Grok / Antigravity CLI / OpenCode / OpenClaw / Pi / Hermes / DeepSeek Harness）+ 零信任远程 Runner。
- **武器库投射与统一网关注入（`crates/handler-gateway/src/worker_launcher.rs`、`ArsenalView.tsx`）**：
  - 自动向外部 CLI 投射本地网关 `:6520/v1`、L4 容错防护 MCP 总线 `:6522/mcp`、`minimal.md`/`guided.md` 规范提示词及 `scripts/lib/h.py`。
  - 支持配置角色亲和（`Commander` / `Soldier` / `Reviewer`）、并发上限、绑定主机及「网关代理就绪」状态标识。
- **停滞零包袱审阅官与黑板接力（`crates/handler-swarm/src/cluster_control.rs`）**：
  - 连续多步无新证据时自动触发零历史包袱 `Reviewer`（借调 `judge` 组或显式 `Reviewer` 成员）介入破局。
  - 为单轮 CLI（Codex / Grok 等）提供压缩黑板接力，跨轮保留高价值发现。
- **集群控制面与零信任远程 Runner**：
  - 支持非破坏性 `Freeze / Unfreeze`、误报 Flag 重开（保留黑板证据）、按组成本预算熔断。
  - 远程 Runner（SSH / WSL / Execd / Docker）支持 15 分钟一次性注册令牌、CA 指纹校验、`Drain` / `Resume` / 密钥轮换 / 不可逆 `Revoke`。

### 2. 单核权威 App-Server（`127.0.0.1:6522`）
- `handler-server` 在 `127.0.0.1:6522` 统一提供 `/rpc`、`/ws/rpc` 与 L4 防护 `/mcp` 端点，实现完整的 v0.7.2 JSON-RPC 2.0 协议（`thread/attach` 6 位 `#short_id`、`side_chat/*`、`cluster/*`、`browser/*`、`writeup/generate`、`flag/mark_false_positive`）。
- CLI 新增 `handler attach <short_id>` 无缝接管会话。

### 3. 四层第一性原理工具引擎（L1–L4）与双 Profile KV-Cache 稳定性
- **双 Profile 升级（`prompts/profiles/minimal.md`、`prompts/profiles/guided.md`、`prompt_assembler.rs`）**：
  - 实现字节级一致的冻结前缀（`assemble_kv_stable_prompt`）与 `<16K` 压缩状态增量尾部注入，最大化 KV-Cache 命中率。
- **L1 程序化代码执行模式（`crates/handler-runtime/src/code_mode.rs`、`scripts/lib/h.py`）**：
  - 常驻温热 Python Worker 预载 `h` SDK（`h.http`、`h.re`、`h.mcp.*`、`h.submit_flag`、`h.blackboard`），将 20+ 轮顺序探测压缩为 1 轮执行，显著降低 Token 消耗。
- **L2 PASTE 只读推测执行（`crates/handler-runtime/src/speculative.rs`）**：
  - 零副作用纯只读工具预取并写入 `ReadOnlyToolCache`（30s TTL、`<1ms` 命中），100% 拒绝写/删/POST/利用类工具。
- **L3 零轮次确定性增强器（`crates/handler-runtime/src/enrichers.rs`）**：
  - `<5ms` 确定性 `BannerCveEnricher`、`HttpArtifactEnricher`（JWT 自动解码与框架指纹提示）、`BinaryQuickTriageEnricher`，结合 `AgenticPlanCache` 与冷资产降级追踪（`AssetHitTracker`）。
- **L4 协议感知 MCP 容错盾（`crates/handler-runtime/src/mcp_shield.rs`）**：
  - 参数别名自愈、字符串到整数自动类型修正、结构化错误改写、瞬态重试与连续 3 次失败熔断器。

### 4. 人工质感可复现 Writeup 与两级浏览器状态持久化
- **`writeup-human-craft` 技能与引擎（`skills/writeup-human-craft/SKILL.md`、`crates/handler-core/src/writeup.rs`）**：
  - 基于 `:6521` 原始 HTTP 流量生成研究者级 SRC & CTF Writeup，自动标注 `<-- [修改点]`、自动脱敏 Cookie / Bearer / 手机号 / 证件号、过滤临时噪点、执行 SHA-256 复现门禁并支持导出 `writeup_bundle.zip`。
- **两级浏览器状态（`crates/handler-core/src/browser_state.rs`）**：
  - 项目级登录态（`.handler/browser_profile/`）与线程级快照（`browser_state.json`）分离，CTF 模式下严格隔离每题独立 Cookie Jar。

---

## 二、Desktop 侧边伴随聊天（`/btw` SideChatPanel）深度打磨

- **零污染单会话侧聊设计（`apps/handler-desktop/src/components/SideChatPanel.tsx`、`RightDrawer.tsx`）**：
  - 右侧抽屉新增 `侧聊` 标签页，主输入框输入 `/btw <问题>` 直接分流至侧聊，不阻塞、不打断、不污染主线历史与 KV-Cache。
  - 精简为**单一纯净侧聊会话**（移除多余的 `+` 多支线标签切换），去除绿色边框线，整体采用与主对话一致的黑/灰配色，底部输入框高度与主对话严格对齐（`153px`）。
- **与主对话一致的底部操作栏与二级级联配置**：
  - 保留 `+` 上传文件、拖拽上传文件、二级级联配置弹窗（**模式**默认单体 + **模型** + **推理强度** + **上下文**）、提示词选择、上下文占用圆环统计、发送执行按钮。
- **真实流式侧聊后端（`apps/handler-desktop/src-tauri/src/commands.rs`、`state/mod.rs`、`crates/handler-runtime/src/side_chat.rs`）**：
  - 接入真实流式 LLM 推理（`side_chat_ask` + `handler://side-chat-delta`），彻底替换早期的占位回显。
  - 只读挂载当前主对话上下文、工作区交付物与黑板摘要，并根据问题意图自动匹配并注入本地技能（如 `writeup-human-craft` 写 WP）。
  - 每条侧聊回复支持一键 **`注入主线指令`（Steer）** 与 **`沉淀到黑板`（Pin）**。

---

## 三、Handler CLI TUI v0.7.2 全面重构与 100× 流畅度提升

- **视觉与交互体验全面对齐 Desktop 与 Codex CLI（`crates/handler-cli/src/tui_v072.rs`、`tui.rs`、`main.rs`）**：
  - 采用与 Desktop 一致的**绿黑极客主题色**，欢迎页居中展示 Handler 点阵 Logo 与一行核心健康状态胶囊。
  - **多级交互式配置菜单**：
    - `/model`：依次串联选择 **模型 → 模式 → 推理强度 → 上下文**（上下文按 `16K / 32K / 128K / 256K / 512K / 1M` 排序，默认 `256K`）。
    - `/provider`：内置交互式**添加模型供应商**表单（支持名称、协议、Base URL、API Key、默认模型）。
    - `/host`：升级为与 `/model` 完全一致的**两步交互式主机向导**（Step 1 选择本机 / WSL / SSH / `+ Add SSH Host...` 表单，Step 2 选择本机终端或生效范围：当前会话 / 当前项目默认 / 全局默认，双向同步写入 `workspace.toml` / `handler.toml` / `hosts.json`），当前主机常驻底部状态栏。
    - `/mcp`（含 `/mcp verbose`）：按 Codex 风格彩色分层展示所有内置/已配置 MCP 服务状态（绿 `connected` / 红 `failed` / 灰 `disabled` + 工具数），`/mcp verbose` 展开列出工具详情，`/mcp <关键词>` 支持检索工具 Schema。
    - `/skill`（及空输入框快捷键 **`$`**）：两级技能管理菜单（Step 1 `Skills / Choose an action`：`List skills` 与 `Enable/Disable Skills` → Step 2 实时可搜索技能浏览器，支持实时过滤、一键插入 `/<skill>`、以及 `[✓]/[ ]` 启停持久化；已移除重复的 `/skills` 别名）。
    - `/route`（别名 `/group`）与 `/jev` 完整交互式 CRUD 向导：支持路由组（查看/切换使用/新增/编辑/删除，保护内置 `legion`/`judge`/`local`）与 JEV 裁判链（一键开关 Online JEV、查看/启停/新增/编辑/删除裁判节点，API Key 自动写入系统 Keyring），所有配置实时同步写入 `handler.toml` 与 Desktop 共用。
- **仿 Codex CLI 侧边栏、Desktop 100% 项目同步、安全删除与左右拉伸**：
  - 明确区分**独立对话（`~`）**与**项目分组**，离线扫描对齐 Desktop 三源发现（`workspace_root` + `default_work_dir` 含 WSL 路径 + `workspace_registry.json` + `hidden`/`sort_order`），确保 Desktop 开关状态下项目与独立任务列表均 100% 一致。
  - 支持左右方向键与鼠标点击切换项目与任务（`HandlerRuntime::with_workspace` `<2ms` 瞬切）；侧边栏新增 **`d` / `Delete`** 删除快捷键（带居中二次确认框：删除任务清理 SQLite 及空独立目录；移除项目同步隐藏并注销且 100% 保留本地源码）。
  - 支持**鼠标直接按住拖拽侧边栏右侧竖线**（1:1 光标差值追踪，零偏移、`8ms`/125Hz 丝滑响应，拖动时竖线琥珀色高亮）及键盘 **`[` / `]`** 实时调节侧边栏宽度（18–64 列）。
- **修复信息分层、`/` 闪屏、卡死与中文输入法（CJK IME）定位问题**：
  - **修复多段用户长提示词断层与右缘截断**：新增 `wrap_to_display_width` Unicode 软换行与每行非空白左侧标尺 `▎` + 全宽灰底填充，整条多段用户输入渲染为一块连续无断层的消息卡片。
  - **消除输入 `/` 时的命令面板闪现**：将命令面板严格限制为最多 8 行带滚动条，移除全屏 `Clear` 改为实色缓冲覆写，输入空格进入参数态自动收起。
  - 根除事件循环阻塞导致的 CLI 卡死问题，实现流畅流式渲染；引入 `set_cursor_position` + `unicode_display_width` 精确同步终端硬件光标位置，修复输入中文时输入法候选框错位。
- **终端原生可折叠思考过程与工具调用展示**：
  - 折叠态显示紧凑的 `▸ 已工作 (思考 N 步 · 工具 M 步)`，按 `Ctrl+O` 或点击即可展开/收起。
  - 展开后按终端原生风格分层展示：`~ Thinking (...) ▾/▸`（`Ctrl+T` 或点击展开/收起完整推理正文）、`⚙ tool_name [args] ▾/▸`、`$ command ▾/▸` 及缩进输出详情。

---

## 四、Desktop + CLI 双层自适应对话命名

- 新增共享命名引擎 [title.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/crates/handler-core/src/title.rs)：
  - **第一层（`<1ms` 规则即时提炼）**：自动剥离口语前缀、URL 噪点与指令标签，瞬间生成高信噪比短标题。
  - **第二层（异步轻量模型润色）**：后台基于首轮内容进一步精炼语义化标题，Desktop 与 CLI 同步生效。

---

## 五、Desktop UI 精致化与 100× 渲染性能优化

- **全局胶囊化与文案去噪（`ArsenalView.tsx`、`TeamManageModal.tsx`）**：
  - 全量将旧下拉框与表单控件升级为胶囊组件（`CapsuleSelect` / `CapsuleSwitch` / `rounded-full`），消除原生 `<select>` 割裂感。
  - 清理界面上暴露的内部工程代号（移除 `(Sapper-v2)`、`(Armory Projection · v0.7.2)` 等字样）。
- **底部终端面板体验与性能升级（`BottomTerminalPanel.tsx`、`InteractivePtyTerminal.tsx`、`host_pty.rs`）**：
  - 终端标签栏与 `+` 下拉菜单中所有外部 CLI 均展示**真实官方品牌 Logo**（`<AgentBrandIcon>`），并支持实时 `接管输入 / 交还集群` 与 `Freeze / Unfreeze`。
  - **0ms 瞬切终端标签**：多终端会话采用 CSS 显隐保活挂载，切换标签零重载、零闪烁。
  - **高吞吐终端渲染优化**：`InteractivePtyTerminal` 引入 `requestAnimationFrame` 批量合帧写入、`ResizeObserver` 防抖与 `React.memo` 隔离重渲染；后端 PTY 读取缓冲由 4KB 提升至 `16KB`，大幅降低高频输出时的 IPC 开销。

---

## 六、外部 CLI Agent 检测修复、终端启动加固与固定双窗格网关布局

### 1. 修复终端启动外部 CLI 的三大报错
- **修复 `OpenCode` 与 `CyberStrike` 的 `CMD.EXE UNC paths are not supported` 报错**：
  - 根因：Windows 原先优先匹配 `.cmd` 包装脚本，在 WSL UNC 工作目录（`\\wsl.localhost\...`）下执行 `.cmd` 会拉起 `CMD.EXE` 触发 UNC 报错并退回 `C:\Windows`。
  - 修复：在 [arsenal.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/state/arsenal.rs) 将 Windows 可执行扩展名优先级改为 `.exe` → `.ps1` → `.cmd` → `.bat`，若命中的 `.cmd` 存在同目录 `.ps1`（如 `opencode.ps1`、`cyberstrike.ps1`）则自动升级为 `.ps1`；在 [host_pty.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/host_pty.rs) 统一通过 `powershell.exe -NoLogo -NoExit -ExecutionPolicy Bypass` 原生执行，彻底绕过 `CMD.EXE`；对确无 `.ps1` 的纯 `.cmd` 在 UNC 目录下自动走 `pushd` 映射临时盘符兜底。
- **修复 `Codex CLI` 终端提示未找到 `codex`**：
  - 根因：`host_pty.rs` 未复用武器库的打包二进制探测逻辑。
  - 修复：[host_pty.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/host_pty.rs) 改为直接调用 [arsenal.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/state/arsenal.rs) 的单一解析入口 `resolve_cli_binary_path`，并新增自动探测原生 Codex Desktop 路径 `%LOCALAPPDATA%\OpenAI\Codex\bin\*\codex.exe` 以及 VS Code / Cursor / Antigravity 扩展内置 `codex.exe`。

### 2. 修复 `Antigravity CLI` 与 `OpenClaw` 识别不到 + 删除 `VS Code`
- **Antigravity CLI (`agy`)**：新增探测 `%LOCALAPPDATA%\magpie-agy-cli\agy.exe`、`%LOCALAPPDATA%\Antigravity`、`%APPDATA%\Antigravity\bin` 等路径，并在 [BrandIcons.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/BrandIcons.tsx) 补充 `agy` 品牌图标映射。
- **OpenClaw (`openclaw`)**：新增扫描 PATH / 全局 npm 目录下的 `node_modules\openclaw\openclaw.mjs` 与 `dist\index.js`（命中本机 `D:\npm-global\node_modules\openclaw\openclaw.mjs`）以及解析 `~/.openclaw/gateway.cmd` 入口；同时在 [host_pty.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/host_pty.rs) 与 [arsenal.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/state/arsenal.rs) 支持通过 `node <entry.mjs>` 直接启动；在 [agent_wiring.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/agent_wiring.rs) 优先定位 `~/.openclaw/openclaw.json`。
- **移除 `VS Code` 选项**：已从 [arsenal.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/state/arsenal.rs)、[ArsenalView.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/ArsenalView.tsx) 与 [bridge.ts](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/api/bridge.ts) 中移除。

### 3. `Agent 网关` 固定高度双滚动窗口布局
- 参考演示视频优化 [ArsenalView.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/ArsenalView.tsx) 的 `Agent 网关` 标签页：
  - 上方「**已安装**」与下方「**未安装**」均改为**固定高度、独立内部滚动**的圆角卡片窗口（`已安装` 固定 `310px`、`未安装` 固定 `220px`），两个窗口同屏齐整展示、各自流畅滚动。
  - 优化单行紧凑排版，并在右上角提供一键**刷新检测**胶囊按钮。

### 4. Windows 本地桌面快捷方式与可执行文件分离修复
- 根除 Windows NTFS 大小写不敏感导致 `handler.exe` 覆盖桌面端 `Handler.exe` 的问题：桌面端固定部署为 `C:\Users\roc\AppData\Local\Handler\Handler.exe`，CLI 独立部署为 `handler-cli.exe`。
- 重建桌面与开始菜单 `Handler.lnk` 指向桌面端 `Handler.exe` 与官方 `icons\icon.ico,0`，并通过 `SHChangeNotify` 即时刷新 Windows 桌面图标缓存。

---

## 七、v0.7.2 补充加固：IDA/REA MCP 修复、工程根治与 SRC 100× 确定性引擎

> 详细说明、代码证据与基准数据见 [UPDATE_v0.7.2_SRC_100x.md](file:///mnt/e/Projects/GitHub/Handler/Handler/docs/UPDATE_v0.7.2_SRC_100x.md)。

1. **IDA (`re-mcp`) & REA (`rea-mcp`) MCP 修复**：恢复 `E:\Projects\GitHub\rea\runtime\ida-python` 缺失的 22 个 Python 3.11 运行时文件，修正过期 `REA` 路径配置并在 `mcp_bus.rs` 增加原生探测路径。
2. **SRC ScopeGuard 精准化 & 原子项目删除**：
   - `ScopeGuard::check_command` 升级为命令意图感知拆段，彻底消除 `cd /...` 与本地文件误杀，并自动合并 `scope.md`、`workspace.toml` `target_scope` 与 `policy.json` 授权范围。
   - 删除项目默认勾选清理磁盘目录，删除前先经 `GraphStorePool::evict_under()` 释放工作区与 Windows 侧 WSL 映射库 `~/.handler/db_cache/<hash>/` 的 SQLite WAL 句柄，调用 `SharedMemoryEngine::purge_project()` 清理项目级记忆（保留全局 `everywhere` 记忆），同步删除 `db_cache/<hash>/` 与 WSL 文件夹（并在新建全新工作区时双保险清理同名孤儿缓存，彻底根治删除同名项目后重建旧任务/旧态势图/旧记忆“复活”的问题；同时已清理历史残留 `bsrc` / `2`）。
3. **彻底消除 `container_run` 误调**：在 `SRC / Pentest / Audit` 非 Docker 主机模式下从顶层 Tool Schema 剪枝 `container_*`（每轮直省 ~420 tokens），重写 Host-First 提示词并增加断网 Web 探测快返重定向护栏。
4. **TUI 懒会话创建（Lazy Draft Session）**：启动、新建任务与无参 `/new` 均进入内存 Draft 态（0 SQLite 写入），首条消息提交时再懒创建并即时生成自适应标题。
5. **借鉴 `BaaRai/ARTEX` 的 SRC 100× 确定性引擎（0 额外资源）**：
   - 新增 SQLite 四维覆盖前沿（`src_coverage_cells`）与 `src_frontier_next` / `src_frontier_record` 工具，支持 `DUP_BETTER` 证据升级与 Scanner-Failure Discipline；
   - Desktop 正式接入温热 `code_mode` 工具并在 `scripts/lib/h.py` 新增 `h.src` 确定性引擎（`passive_recon` / `harvest_js` / `diff_identity` / `extract_source_surface` / `compare_responses` / `dedup_and_bind`）与 L3 `SrcSurfaceEnricher`；
   - 升级 6 个内置 `src-*` Skill、新增 4 个高杠杆 SRC Skill（`src-coverage-orchestrator` / `src-greybox-source` / `src-differential-triage` / `src-cloud-cdn-surface`）并补全 `kb/08-SRC/` 6 篇专项知识库；
   - 离线基准 `scripts/bench_src_100x.py` 与 Rust 单元测试全部通过（JS 路由召回 9× / 0.53ms、零请求身份差分 49 条流量全类检出 / 0.30ms）。

---

## 八、主要涉及文件索引

| 模块 | 关键文件 |
| --- | --- |
| 核心引擎 / ScopeGuard / 命名 / 浏览器 / Writeup | `crates/handler-core/src/{assets.rs, config.rs, title.rs, browser_state.rs, writeup.rs, workspace.rs}` |
| 存储层 / SQLite 覆盖前沿 / 连接池驱逐 | `crates/handler-store/src/{schema.rs, store.rs, assets_store.rs, lib.rs}` |
| 运行时 L1–L4 / SRC Enricher / 侧聊引擎 | `crates/handler-runtime/src/{code_mode.rs, speculative.rs, enrichers.rs, mcp_shield.rs, side_chat.rs, prompt_assembler.rs, engine.rs, react.rs}` |
| 集群控制与网关投射 | `crates/handler-swarm/src/{cluster_control.rs, ctf_pipeline.rs}`、`crates/handler-gateway/src/{router.rs, worker_launcher.rs}` |
| 单核 App-Server 与 CLI TUI（懒会话） | `crates/handler-server/src/{lib.rs, main.rs}`、`crates/handler-cli/src/{tui_v072.rs, tui.rs, main.rs, assets.rs}` |
| Desktop Rust 后端（Code Mode / 前沿 / 原子删除 / Docker 纠偏） | `apps/handler-desktop/src-tauri/src/{host_pty.rs, agent_wiring.rs, commands.rs, agent.rs, agent_modes.rs, state/arsenal.rs, state/docker.rs, state/mcp_bus.rs, state/mod.rs}` |
| Desktop 前端（侧聊 / 网关 / 终端 / 侧边栏） | `apps/handler-desktop/src/components/{Sidebar.tsx, SideChatPanel.tsx, ArsenalView.tsx, BottomTerminalPanel.tsx, InteractivePtyTerminal.tsx, BrandIcons.tsx, RightDrawer.tsx, TeamManageModal.tsx}` |
| SRC 技能、知识库与确定性 SDK | `skills/builtin/src-*`、`kb/08-SRC/*`、`skills/writeup-human-craft/SKILL.md`、`prompts/profiles/{minimal.md, guided.md}`、`scripts/lib/h.py` |
| 回归测试与离线基准 | `crates/handler-bench/tests/regression_t51_t68.rs`、`scripts/bench_src_100x.py` |
