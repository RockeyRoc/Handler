# Handler v0.7.0 完整更新、架构交付与修复总结

- **发布版本**：`v0.7.0`
- **更新日期**：`2026-12-19`
- **基线版本**：`v0.6.9`（`RELEASE_v0.6.9.md`）
- **版本主题**：**Codex 范式统一单核运行时（CLI × Desktop × Docker 100% 能力等价与实时联动）、第一性原理 100× 级性能引擎（常驻 `handler-execd` + Lazy MCP Bus + 内容寻址只读缓存 + 并发只读工具批处理）、JEV 驱动的极简 CTF 赛题模式、`<1.6GB` 统一容器 `handler-docker` & TSecBench 托管容器、精准主机环境探测与实时波形图、个人资料与局域网红队协同空间、多格式内置文件预览（Markdown/PDF/DOCX/图片/十六进制）、Kali 套装流式安装防卡死与零拷贝原生/拖拽文件上传**

---

## 一、Codex 范式统一单核运行时与全新 CLI（100% 对等桌面端 + 实时联动）

参考 OpenAI Codex App Server 架构，彻底消除此前 `handler-cli` 与桌面端两套割裂实现，实现 **Desktop Tauri、CLI TUI、无头 `handler exec`、Docker 容器四端同源**：

### 1. 统一单核运行时与双工 JSON-RPC 2.0 App Server
- **独立核心运行时（[crates/handler-runtime](../crates/handler-runtime/src/lib.rs)）**：
  - [engine.rs](../crates/handler-runtime/src/engine.rs) 与 [react.rs](../crates/handler-runtime/src/react.rs)：将桌面端完整推理核心下沉至共享 Crate——包含真流式 OpenAI 兼容 SSE ReAct 循环（支持 `reasoning_content` / `<think>` 思考分离与 `tool_calls` 增量拼接）、与桌面端完全一致的凭证解析链（Windows DPAPI / OS Keyring `secret://`、`env://`、`local-no-key`）、`Minimal / Guided` 双档提示词、`AGENTS.md` & `scope.md` 注入、JEV 双锁硬校验（`verify_evidence`）、发现入图（`record_finding`）与共享 SQLite `GraphStore`（`ChatMessageRecord` + `GraphNode`）。
  - [lazy_mcp.rs](../crates/handler-runtime/src/lazy_mcp.rs)：实现 **Lazy MCP Bus**，12 个内置原生 Rust MCP 服务（75 项工具）全量注册但首轮仅注入 12 个核心原语（约 **860 Tokens**，较全量注入 8,647–10,875 Tokens 降低 **90%–92%**），冷门工具通过 `mcp_search_schema` + `mcp_call` 按需拉取。
  - [tool_cache.rs](../crates/handler-runtime/src/tool_cache.rs)：实现内容寻址幂等只读缓存 `ReadOnlyToolCache`（键为 `SHA-256(tool_name, canonical_args, target_epoch)`），任何写入/变异工具自动递增 Epoch 失效，重复只读探针 `0ms`（`~1.2 µs`）命中。
- **持久化暖执行守护进程（[crates/handler-execd](../crates/handler-execd/src/lib.rs)）**：
  - 消除每次命令冷启 Shell 子进程的开销，常驻池化工作进程实现亚毫秒级派发（Linux 容器内 `6 µs`，Windows 暖派发 `~0.35 ms`），退出时 0 孤儿进程残留。
- **双工 App Server（[crates/handler-server](../crates/handler-server/src/lib.rs)）**：
  - 暴露标准 Codex 生命周期 JSON-RPC 2.0 协议（支持 `--stdio`、`HTTP /rpc`、`WebSocket /ws/rpc`）：`initialize` → `thread/start|resume|list` → `turn/start|interrupt` → `item/started|delta|completed` → `approval/request|respond` → `jev/verdict`。

### 2. Codex 范式 CLI、资产自动发现与桌面端双向实时联动
- **资产零配置自动发现（[assets.rs](../crates/handler-cli/src/assets.rs)）**：
  - 任意目录启动 `handler-cli` 均按桌面端一致优先级自动定位 `handler.toml`（`--config` → `HANDLER_CONFIG_PATH` → `HANDLER_HOME` → `<exe_dir>` → `%LOCALAPPDATA%\Handler\handler.toml` → `~/.handler/handler.toml` → `/opt/handler/handler.toml`），并自动挂载 83 项内建 `skills/`、本地 `kb/` 与 `prompts/`，彻底解决此前 `Skills: 0` 与必须手写 `--config` 的问题。
- **桌面端 Control API 实时联动（[control_api.rs](../apps/handler-desktop/src-tauri/src/control_api.rs)、[bridge.ts](../apps/handler-desktop/src/api/bridge.ts)、[App.tsx](../apps/handler-desktop/src/App.tsx)）**：
  - 在桌面端环回 Control API（`127.0.0.1:6522`）新增 `GET /api/workspaces` 与 `POST /api/ui/focus`，前端监听 `handler://cli-focus-session`；CLI 可实时拉取桌面端项目列表、通过 `--via-desktop` 将任务派发到桌面端实时流式执行，或一键将当前 CLI 会话交接并聚焦至桌面端窗口。
- **收敛的高内聚命令与 60fps 异步非阻塞流式 TUI（[main.rs](../crates/handler-cli/src/main.rs)、[tui.rs](../crates/handler-cli/src/tui.rs)、[exec.rs](../crates/handler-cli/src/exec.rs)、[doctor.rs](../crates/handler-cli/src/doctor.rs)、[bench.rs](../crates/handler-cli/src/bench.rs)）**：
  - 支持 `handler-cli [prompt]`、`-C/--workspace`、`-m/--model`、`resume [--last]`、`exec [--full-auto] [--via-desktop] [--json]`、`desktop [--run-id]`、`doctor`、`bench`、`mcp`、`team`、`bench-worker`、`server`。
  - TUI 后台异步运行 `run_turn` 并实时渲染流式 Token、`[TOOL]` 耗时/缓存命中徽章与 `[JEV]` 裁决；支持 `Esc` / `Ctrl+C` 即时中断、鼠标滚轮与 `PgUp`/`PgDn` 回滚、Windows `KeyEventKind::Press` 防双键输入。
  - 新增 `!命令` 暖 Shell 逃逸（`<2ms` 零 Token 执行）与斜杠命令 `/projects`、`/desktop`、`/resume`、`/new`、`/diff`、`/init`，完整保留 `/model`（含 `/model add`）、`/mode`、`/effort`、`/jev`、`/workspace`、`/status`、`/goal`、`/compact`、`/small-model`、`/mcp`、`/report`、`/clear`、`/quit`。

---

## 二、100× 级性能重构与实测基准（`handler-cli bench`）

采用 6 项核心加速：HTTP/2 Keep-Alive 连接池 + 零子进程原生 Rust 文件工具（`read_file`/`write_file`/`edit_file`/`list_dir`/`grep_files`）+ 常驻暖 `handler-execd` + 内容寻址 `ReadOnlyToolCache` + `JoinSet` 只读工具并发批处理 + `OnceLock` 技能清单缓存与 Lazy MCP Turn-0 裁剪。

### Windows 本机实测（`handler-cli.exe bench --iterations 15`，中性目录 `C:\Windows\Temp`）

| 基准项 | 优化前 (Baseline) | 优化后 (Optimized) | 实测提速 |
| :--- | ---: | ---: | ---: |
| 常驻 `handler-execd` vs 冷启 Shell | 23.33 ms | 0.351 ms | **66.5×** |
| 原生 Rust `read_file` vs Shell 子进程 | 12.61 ms | 0.214 ms | **58.9×** |
| `ReadOnlyToolCache` SHA-256 命中 vs 未缓存探针 | 12.61 ms | 0.001 ms (`1.2 µs`) | **10,508.7×** |
| `JoinSet` 8 路并发原生 Grep vs 8 次串行 Shell | 197.73 ms | 2.748 ms | **72.0×** |
| `OnceLock` 能力清单缓存 vs 冷扫描技能目录 | 83.15 ms | 0.033 ms (`32.8 µs`) | **2,536.5×** |
| Lazy MCP Turn-0 Token 预算 vs 全量注入 | 10,875 tok | 860 tok | **12.6×**（节省 92%） |
| **综合延迟加速比 / 峰值加速比** | — | — | **233.3× / 10,508.7×** |

### Linux Docker 容器内实测（`handler-docker:v0.7.0`，`bench --iterations 15`）
- 原生 Rust `read_file`：**88.9×**（`0.010 ms`）；`ReadOnlyToolCache` 命中：**853.7×**（`1.1 µs`）；`OnceLock` 清单缓存：**268.0×**（`22.9 µs`）；8 路并发 Grep：**34.3×**（`0.316 ms`）；综合延迟提速 **65.6×**、峰值 **853.7×**。

---

## 三、极简 CTF 赛题模式、记忆强隔离与双提示词精进

- **CTF 专属目录规范与空间减法（[workspace.rs](../crates/handler-core/src/workspace.rs)、[ProjectOverview.tsx](../apps/handler-desktop/src/components/ProjectOverview.tsx)、[ProjectSettingsModal.tsx](../apps/handler-desktop/src/components/ProjectSettingsModal.tsx)）**：
  - CTF 项目自动采用专属目录规范 **`challenges / attachments / work / writeups`**（移除误用的 v0.6.8 SRC 目录提示与空 SRC 目录），上传文件自动归档至 `attachments/`。
  - CTF 首页隐藏冗余全局态势图，提供 **「赛题进度看板」**（追踪解题状态与 JEV Flag 核验）。
- **项目级记忆严格隔离（[shared_memory.rs](../crates/handler-brain/src/shared_memory.rs)、[v068.rs](../apps/handler-desktop/src-tauri/src/state/v068.rs)）**：
  - 修复新建 CTF 项目混入其他项目历史记忆的问题，所有项目记忆查询严格绑定当前 `workspace` 作用域。
- **融合 `prtseek` 4 阶段 CTF 流水线与防幻觉熔断（[crates/handler-swarm](../crates/handler-swarm/src/lib.rs)）**：
  - 新增 `CtfChallengeDir` 每题独立目录、`run_triage` 确定性分诊、多假设并行 `Solver` 竞速、**JEV 首个 `Confirmed` 即触发 `Early-Stop`** 取消其余分支，以及连续 3 轮无新增证据的 **停滞熔断器（`StallCircuitBreaker`）**。
- **双档系统提示词同步精进（[prompts/](../prompts/)、`prompts/guided/`）**：
  - 精简版与小模型引导版同步接入 Lazy MCP Bus 协议、重复只读探针不重发、连续 3 轮无进展主动换向及 JEV 确定性证据先行纪律。

---

## 四、统一 Docker 容器 `handler-docker` 与 `<3GB` TSecBench 托管容器

- **新统一镜像 `handler-docker:v0.7.0` / `handler-docker:latest`**（[docker/handler-docker/Dockerfile](../docker/handler-docker/Dockerfile)、[entrypoint.sh](../docker/handler-docker/entrypoint.sh)、[build_handler_docker.ps1](../scripts/build_handler_docker.ps1)）：
  - 多阶段构建（`rust:1-bookworm` 静态编译 + `strip` → `debian:bookworm-slim`），实测体积仅 **1.507 GiB**（Docker 报告 `1.62 GB`），内含完整 Web/网络/PWN/RE/Crypto 工具链、Python 安全 venv、83 项内建 Skills、本地知识库与 12 个原生 Rust MCP。
  - **智能多模式入口**（彻底解决此前 Docker Desktop 点击 Run 秒退的问题）：
    - 交互式 TTY：`docker run -it --rm -v ${PWD}:/workspace handler-docker` → 直接启动 Codex 范式全屏 TUI。
    - 无 TTY / 后台运行：`docker run -d -p 6525:6525 -v ${PWD}:/workspace handler-docker` → 常驻运行 JSON-RPC 2.0 App Server（`:6525`），随时可 `docker exec -it <容器> handler` 接入。
    - 子命令直通：`docker run --rm handler-docker doctor | bench | exec "..."`。
    - 赛事模式：传入 `--smoke-check` 或注入 `TSECBENCH_API_BASE` 自动切入 `bench-worker`。
- **TSecBench 专项托管容器 `handler-tsecbench:v0.7.0`**（[docker/tsecbench/Dockerfile](../docker/tsecbench/Dockerfile)、[build_tsecbench_docker.ps1](../scripts/build_tsecbench_docker.ps1)、[bench_worker.rs](../crates/handler-cli/src/bench_worker.rs)）：
  - 完整保留并通过 `T33` 门禁校验，支持环境变量动态覆写 LLM 网关与 OpenAPI v1 答题闭环。

---

## 五、主机精准探测与实时波形图、个人资料与局域网红队协同

### 1. 主机环境探测与实时波形图（[hosts.rs](../apps/handler-desktop/src-tauri/src/hosts.rs)、[HostsView.tsx](../apps/handler-desktop/src/components/HostsView.tsx)）
- **根治 Python 包无法探测**：改用 Base64 编码脚本在 Local Windows / WSL / SSH 目标主机执行 `importlib.metadata` 标准库探测（自动过滤 Windows Store 空壳 `WindowsApps\python.exe`），精准输出解释器绝对路径与完整包清单。
- **真实 60 秒历史波形图**：后端零子进程环形采样（`RingBuffer<60>`），采用平滑 Catmull-Rom 曲线 + 自适应局部缩放内存波形 + Win32 `NtQuerySystemInformation` / Linux `/proc/diskstats` 真实磁盘 I/O 波形，彻底修复内存与磁盘无曲线图及单白点问题。

### 2. 个人资料与局域网红队协同空间
- **个人资料体系（[profile.rs](../apps/handler-desktop/src-tauri/src/state/profile.rs)、[ProfileModal.tsx](../apps/handler-desktop/src/components/ProfileModal.tsx)、[Sidebar.tsx](../apps/handler-desktop/src/components/Sidebar.tsx)）**：
  - 独立「个人资料」弹窗支持自定义昵称与 `256×256` PNG 本地头像持久化，全端同步替换硬编码 `Captain`，并将侧边栏菜单图标配色与其他入口统一。
- **局域网 Host-Peer 红队协同（[crates/handler-collab](../crates/handler-collab/src/lib.rs)、[team.rs](../apps/handler-desktop/src-tauri/src/state/team.rs)、[TeamCreateJoinModal.tsx](../apps/handler-desktop/src/components/TeamCreateJoinModal.tsx)、[TeamManageModal.tsx](../apps/handler-desktop/src/components/TeamManageModal.tsx)）**：
  - 支持创建局域网 Host Teamserver（自定义团队名/图标/描述、自动生成 6 位邀请码）、Peer 加入协同、实时项目同步、Claim Lock 互斥认领及个人/团队空间视图严格隔离。

---

## 六、桌面端 UI、多格式文件预览、武器库与文件上传体验修复

1. **全端版本标签统一为 `v0.7.0`**：同步更新 [TitleBar.tsx](../apps/handler-desktop/src/components/TitleBar.tsx)、[AboutView.tsx](../apps/handler-desktop/src/components/AboutView.tsx)、[HandlerGuidesView.tsx](../apps/handler-desktop/src/components/HandlerGuidesView.tsx)、[WelcomeView.tsx](../apps/handler-desktop/src/components/WelcomeView.tsx)、[tauri.conf.json](../apps/handler-desktop/src-tauri/tauri.conf.json) 与各 `Cargo.toml`。
2. **技能库净化（[skills.rs](../crates/handler-core/src/skills.rs)、[arsenal.rs](../apps/handler-desktop/src-tauri/src/state/arsenal.rs)、[install_local.ps1](../scripts/install_local.ps1)）**：
   - 排除外部未筛选的 `cyberstrike` 与 `_repos` 目录，保持内建 83 项核心安全技能整洁干净。
3. **全局态势图保持 v0.6.9 完整体验 & 轻量化 Canvas/多标签文件预览工作台（[WorkspaceFileEditorPane.tsx](../apps/handler-desktop/src/components/WorkspaceFileEditorPane.tsx)、[canvas/](../apps/handler-desktop/src/components/canvas/)、[docker.rs](../apps/handler-desktop/src-tauri/src/state/docker.rs)）**：
   - 全局态势图保留完整 v0.6.9 `AssetGraphModal` 交互；中间栏重构为停靠式多标签文件查看/编辑面板（去除多余蓝线），集成 **CodeMirror 6** 代码编辑、**Markdown 表格渲染**、**图片缩放/旋转预览**、**Chromium 原生 PDF Blob 预览**、**`mammoth` DOCX 文档预览** 与 **二进制 Hex 检视器**（`read_workspace_file_binary`）。
4. **Kali 场景工具包安装防卡死与可中止修复（[tools_store.rs](../apps/handler-desktop/src-tauri/src/state/tools_store.rs)、[BottomTerminalPanel.tsx](../apps/handler-desktop/src/components/BottomTerminalPanel.tsx)、[ToolsStorePanel.tsx](../apps/handler-desktop/src/components/ToolsStorePanel.tsx)）**：
   - 去掉静默吞输出的 `apt-get update -qq`，10 分钟内已有新鲜索引自动跳过重复拉取，注入 `DEBIAN_FRONTEND=noninteractive`、`NEEDRESTART_MODE=a`、`Acquire::ForceIPv4=true`、`Timeout=15s` 与 `--force-confdef/--force-confold`；
   - 修复「逆向与二进制套装」`pwn_extras`（`seccomp-tools`）错误指向 `elfutils` 的包配置，为 `pip` 增加 `--prefer-binary --timeout 30`；
   - 加入 10 秒下载心跳、进度条旁 **「停止」** 按钮（`cancel_tool_install`）以及安装结束后自动刷新全部套装卡片状态。
5. **点击上传 & 拖拽上传全链路零拷贝重构（[tauri.conf.json](../apps/handler-desktop/src-tauri/tauri.conf.json)、[commands.rs](../apps/handler-desktop/src-tauri/src/commands.rs)、[assets.rs](../apps/handler-desktop/src-tauri/src/state/assets.rs)、[fileUpload.ts](../apps/handler-desktop/src/utils/fileUpload.ts)、[Composer.tsx](../apps/handler-desktop/src/components/Composer.tsx)、[ProjectOverview.tsx](../apps/handler-desktop/src/components/ProjectOverview.tsx)、[RightDrawer.tsx](../apps/handler-desktop/src/components/RightDrawer.tsx)、[App.tsx](../apps/handler-desktop/src/App.tsx)）**：
   - 修复输入框 `+` 按钮下拉菜单被 `overflow-hidden` 裁剪的问题，通过 `PortalPopover` 呈现极简 `+` 悬浮菜单（仅保留 **`上传文件`**），点击即调起原生系统多选文件框（`pick_local_files_dialog`）；
   - 已上传文件展示为独立于主输入框正上方的精致圆角卡片（带文件类型图标徽章如蓝色 `M↓`、文件名与体积、悬停 `×` 移除、点击预览）；
   - **根治 Windows WebView2 拖拽失效**：实测定位 Tauri v2 默认 `dragDropEnabled: true` 会导致 `wry` 调用 `SetAllowExternalDrop(false)` 且跨进程 `RegisterDragDrop` 失败（`OleDropTarget=0`）；改为 `"dragDropEnabled": false` 恢复 Chromium `Chrome_WidgetWin_1` 原生 `IDropTarget`（实测 `OleDropTarget != 0`，Windows 显示原生 `+ 复制` 光标），接入精准局部圆角虚线拖放区（「松开以添加到对话」/「松开以直接上传至工作区」）、**文件夹递归拖入（`webkitGetAsEntry`）** 及 **>4 MiB 自动 2 MiB 分片流式上传**（`upload_attachment_chunk` + `finalize_chunked_attachment`），零堆溢出落盘至 `uploads/` 或 CTF `attachments/`。

---

## 七、回归门禁与本地交付验证

- **自动化回归门禁（[regression_t29_t35.rs](../crates/handler-bench/tests/regression_t29_t35.rs)）**：**7/7 全部通过（0.42s）**
  - `T29`：Lazy MCP Bus 首轮 Token 预算与暖调用延迟门禁
  - `T30`：内容寻址只读缓存、CTF JEV Early-Stop 与 3 轮停滞熔断门禁
  - `T31`：Desktop / CLI TUI / `handler exec` / Docker 四端 100% 能力与 JEV 裁决等价门禁
  - `T32`：常驻 `handler-execd` 100 次连续派发微基准与退出 0 孤儿进程门禁
  - `T33`：TSecBench `<3GB` 容器规格、网关环境变量覆写与 OpenAPI v1 冒烟门禁
  - `T34`：局域网红队 Host + 双 Peer 实时同步、互斥锁与个人/团队视图隔离门禁
  - `T35`：统一 2D Canvas 2,000 节点四叉树与 CodeMirror 6 门禁
- **本机部署与瘦身**：
  - 已构建并部署至 `C:\Users\roc\AppData\Local\Handler`（`Handler.exe` + `handler-cli.exe` + 83 项内建 Skills + 本地 KBs + Prompts）。
  - Docker 镜像已构建验证：`handler-docker:v0.7.0`、`handler-docker:latest`、`handler-tsecbench:v0.7.0`（均约 `1.62 GB`）。
  - 工作区已通过 `scripts/clean_workspace.ps1` 清理构建缓存并保持在 **`~204 MB`**。
