# Handler v0.6.9 完整更新、修复与架构交付总结

- **发布版本**：`v0.6.9`
- **更新日期**：`2026-12-17` – `2026-12-19`
- **基线版本**：`v0.6.8`（Commit `d19df8d`）
- **版本主题**：**100x 流畅度与极低内存架构重构、内置轻量化 Chromium 浏览器与 `:6521` 零卡顿代理/完整 DevTools、Windows Defender 误报根除、`4nubisr00t/Handler` 24 项 RE/PWN 能力全量融合、武器库极速缓存与真实品牌图标、VSCode 风格底部停靠终端与丝滑动画、四标签「主机」工作台、CTF 按任务目录隔离与 Desktop 环回控制 API（TSecBench 实战对接）**

---

## 一、100x 流畅度、稳定性与极低内存占用架构重构

围绕「不增加资源、不牺牲功能与正确性，将系统流畅运行能力提升至极限、将常驻内存压至最低」的目标，从进程模型、IPC 吞吐、状态缓存与前端渲染四层进行重构：

1. **内核级孤儿进程零残留与秒退守护（[win_job.rs](../apps/handler-desktop/src-tauri/src/win_job.rs)、[lib.rs](../apps/handler-desktop/src-tauri/src/lib.rs)、[host_pty.rs](../apps/handler-desktop/src-tauri/src/host_pty.rs)、[persistent_shell.rs](../crates/handler-runner/src/persistent_shell.rs)）**：
   - 将 Handler 主进程及其所有派生子进程纳入 Win32 Job Object（`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`），并配合带外退出看门狗 `spawn_exit_watchdog`，彻底根治应用关闭卡死以及残留 PowerShell / WSL / MCP / OpenConsole 孤儿进程的问题。
2. **异步零阻塞 IPC 合并与持久化防抖（[commands.rs](../apps/handler-desktop/src-tauri/src/commands.rs)、[lib.rs](../apps/handler-desktop/src-tauri/src/lib.rs)、[async_lanes.rs](../apps/handler-desktop/src-tauri/src/async_lanes.rs)）**：
   - 对高频 `SwarmEvent::WorkerOutput` 与 `TaskStreamEvent::{ThoughtDelta, ContentDelta}` 引入 `30ms` IPC 批合并，大幅降低 WebView 跨进程桥接开销与主线程抖动。
   - 窗口移动/缩放持久化改为异步防抖落盘，消除拖拽窗口时主线程同步 `fs::write` 卡顿。
3. **前端按需懒加载、零空转轮询与极低常驻内存（[App.tsx](../apps/handler-desktop/src/App.tsx)、[TitleBar.tsx](../apps/handler-desktop/src/components/TitleBar.tsx)、[RightDrawer.tsx](../apps/handler-desktop/src/components/RightDrawer.tsx)、[HostsView.tsx](../apps/handler-desktop/src/components/HostsView.tsx)）**：
   - 对重型页面与组件（`ArsenalView`、`HostsView`、`KnowledgeBaseView`、`SettingsView`、`TaskWorkbenchView`、`AssetGraphModal`、`HackerBrowserPane`、`InteractivePtyTerminal`、`ResearchGraphView`）全面实施 `React.lazy` 按需加载。
   - 模态框与可折叠面板采用条件卸载（`AnimatePresence` 关闭即卸载 DOM 与 Canvas，闲置内存为 0）；`ToolsStorePanel` 引入 `React.memo` 卡片与 `useDeferredValue` 过滤；主机实时遥测仅在停留在「主机 → 概览」页时每 `3s` 轮询一次，切离即停（0% 后台空转）。
4. **全局态势图与研究流图卡死修复（[AssetGraphModal.tsx](../apps/handler-desktop/src/components/AssetGraphModal.tsx)、[ForceGraphCanvas.tsx](../apps/handler-desktop/src/components/asset-graph/ForceGraphCanvas.tsx)、[forceLayout.ts](../apps/handler-desktop/src/components/asset-graph/forceLayout.ts)、[ResearchGraphView.tsx](../apps/handler-desktop/src/components/ResearchGraphView.tsx)、[elkLayout.ts](../apps/handler-desktop/src/utils/elkLayout.ts)）**：
   - 修复全局态势图打不开与高频迭代卡死问题，优化力导向与 ELK 布局收敛性能；将 ReactFlow `<MiniMap>` 统一适配暗色主题（`bgColor="#16171a"`、`maskColor="rgba(10,11,14,0.72)"`），消除刺眼白框。

---

## 二、内置轻量化 Chromium 浏览器、`:6521` 代理插件与 Chromium 一致性 DevTools

### 1. 真正独立隔离的内置 Chromium 引擎
- **独立运行与零泄漏（[hacker_browser.rs](../apps/handler-desktop/src-tauri/src/state/hacker_browser.rs)、[HackerBrowserPane.tsx](../apps/handler-desktop/src/components/HackerBrowserPane.tsx)）**：
  - 改为独立隔离的 WebView2 `data_directory`，彻底解决 `0x8007139F` 初始化失败问题，不再打开外部本机 Edge，杜绝本机浏览器隐私与账号数据混入。
  - 针对 Win32 嵌入式子 WebView 实现 `promote_embedded_child_webview_zorder` 与弹层帧隔离（`hacker_browser_quick_frame`），修复点击全屏变黑、网页内点击扩展/菜单全屏变黑、胶囊白边以及视图比例失调问题。
- **极简黑客风起始页与完整浏览体验**：
  - 打造兼具简约感与专业感的 `handler://newtab` 起始页（保留原有深色背景风格），支持多标签浏览、URL 直达与搜索引擎访问、页内查找、缩放控制、设备模拟工具栏、页面截图。
  - 新增独立下载与下载历史管理页（[BrowserDownloadsView.tsx](../apps/handler-desktop/src/components/BrowserDownloadsView.tsx)）及浏览器 Cookie / 历史记录导入弹窗（[BrowserImportModal.tsx](../apps/handler-desktop/src/components/BrowserImportModal.tsx)）。
- **设置集成与文案精简（[BrowserSettingsPanel.tsx](../apps/handler-desktop/src/components/BrowserSettingsPanel.tsx)、[SettingsView.tsx](../apps/handler-desktop/src/components/SettingsView.tsx)）**：
  - 在「设置 → 集成 → 浏览器」提供统一配置入口，支持从浏览器菜单一键跳转；界面名称统一精简为 **`浏览器`**，链接打开方式精简为 **`Handler`** 与 **`浏览器`**，移除多余绿框装饰。

### 2. Chromium 风格扩展工具栏与内置不可删 `OmegaProxy`（默认 `:6521`）
- **扩展管理机制**：工具栏提供 Chromium 风格扩展拼图按钮，支持将插件固定/取消固定到顶栏，并支持自定义快捷键（如 `Alt+Shift+P` 唤起代理面板、`Alt+Shift+T` 跳转抓包流量）。
- **零卡顿 `OmegaProxy` 插件**：
  - 作为不可删除的系统内置扩展常驻，参考 SwitchyOmega 精简交互，**默认代理端口设为 `127.0.0.1:6521`**。
  - **彻底移除易引发全局卡死的 `auto_switch` 自动切换模式**，修复「直接连接」不可用的 Bug，实现 `[直接连接]`、`[系统代理]`、`proxy (默认 6521)`、`burp (8080)`、`yakit (8083)` 0ms 瞬时无感切换。
  - 代理抓包流量视图整合进开发者工具的独立 **`抓包流量`** 标签页，支持按 Cookie / Auth 过滤及一键复制 cURL。

### 3. 与 Chromium 一致的底部停靠 DevTools + CDP 权限门禁
- **9 大完整标签页（[BrowserDevToolsDock.tsx](../apps/handler-desktop/src/components/BrowserDevToolsDock.tsx)）**：
  - 支持 `F12` 快捷键开关及拖出独立窗口；内置与 Chromium 对齐的 9 大面板：
    - **元素**：实时 DOM 树、悬停页面元素高亮、在线编辑/复制/删除 `outerHTML`、内联 `element.style` 实时调试、Computed 样式、盒模型 Layout 与 `事件监听器`（`DOMDebugger.getEventListeners`）。
    - **控制台**：基于 CDP `Runtime.evaluate`，支持 `$0` 当前选中节点与顶层 `await`、日志分级过滤与命令历史。
    - **源代码 / 来源**、**网络**、**抓包流量**、**性能**、**内存**、**应用**（Cookie 查看/增删/复制/一键同步至 Agent、LocalStorage & SessionStorage 检视）、**安全**。
- **双端 `full_cdp_enabled` 权限门禁**：
  - 前后端同步校验 `full_cdp_enabled` 开关，未授权时高级 CDP 标签处于锁定提示态，需在「设置 → 集成 → 浏览器 → 开发者模式 → 启用完整 CDP 访问权限」开启（支持一键解锁或直达设置项）。

---

## 三、Windows Defender 风险误报根因排查与彻底消除

- **根因定位**：排查发现两个触发 Windows Defender 启发式规则的高危特征：
  1. 浏览器导入逻辑曾直接扫描并解密外部 Chrome/Edge 的 `Local State`、`Login Data`、`Network\Cookies` 数据库（调用 `CryptUnprotectData` / `os_crypt`），命中典型信息窃取（Stealer）行为特征。
  2. [build.rs](../apps/handler-desktop/src-tauri/build.rs) 在编译期将原始 `.py` 安全测试脚本直接嵌入可执行文件。
- **修复与实测**：彻底移除外部浏览器 DPAPI/凭据库抓取代码与 `build.rs` 原始脚本内嵌；重新编译 Release 版 `Handler.exe`（`33.18 MB`）并通过 `MpCmdRun.exe -Scan -ScanType 3` 扫描验证：**`found no threats`（0 风险项）**。

---

## 四、合作者 `4nubisr00t/Handler` RE/PWN 能力全量融合与武器库重构

### 1. 融合 24 项 RE/PWN 内置专业 Skill 与工具链脚本
- 完整吸收合作者 `4nubisr00t/Handler` 对二进制逆向与漏洞利用能力的强化，更新 [skills/registry.json](../skills/registry.json)、补充 `kb/` 本地知识库，并新增 [setup_re_toolchain.ps1](../scripts/setup_re_toolchain.ps1) 与 [setup_re_wsl.sh](../scripts/setup_re_wsl.sh) 一键配环境脚本：

| 方向 | 数量 | 内置 Skill 列表（`skills/builtin/`） |
| :--- | :--- | :--- |
| **PWN 二进制利用** | `12` 项 | `pwn-cross-arch-mips-arm`、`pwn-env-triage-patch`、`pwn-exploit-stabilize-debug`、`pwn-fmtstr-exploitation`、`pwn-heap-fsop-iofile`、`pwn-heap-tcache-fastbin`、`pwn-heap-unsorted-largebin`、`pwn-kernel-lpe-basics`、`pwn-shellcode-seccomp-orw`、`pwn-srop-dlresolve-advanced`、`pwn-stack-rop-ret2libc`、`pwn-vm-jit-interpreter` |
| **RE 逆向工程** | `12` 项 | `re-android-apk-jni`、`re-crypto-algo-recovery`、`re-dotnet-unity-game`、`re-emulation-sidechannel`、`re-go-rust-wasm`、`re-obfuscation-mba`、`re-patch-hook-bypass`、`re-python-pyc-packer`、`re-to-pwn-handoff`、`re-triage-static-dynamic`、`re-unpack-antidebug`、`re-vm-bytecode` |

### 2. Kali 全量工具探测、真实品牌 Logo 与武器库性能/安装修复
- **全量探测与真实联网 Logo（[tools.rs](../crates/handler-runner/src/tools.rs)、[tools_store.rs](../apps/handler-desktop/src-tauri/src/state/tools_store.rs)、[arsenal.rs](../apps/handler-desktop/src-tauri/src/state/arsenal.rs)、[BrandIcons.tsx](../apps/handler-desktop/src/components/BrandIcons.tsx)）**：
  - 清理过期冗余工具条目，全量探测本机与 Kali（WSL）安全工具并纳入 Handler 武器库软件集合；为 85+ 工具与软件接入真实官方品牌 Logo。
- **极速响应与状态自动同步（[ArsenalView.tsx](../apps/handler-desktop/src/components/ArsenalView.tsx)、[ToolsStorePanel.tsx](../apps/handler-desktop/src/components/ToolsStorePanel.tsx)）**：
  - 后端对 WSL 发行版探测、Docker 守护进程与工具包列表引入 `60s / 120s` 缓存，彻底消除点击「武器库」标签页卡顿加载的问题。
  - 应用启动后台执行安全工具探测并通过 `handler://security-tools-updated` 主动推送前端，工具「已就绪」状态实时自动同步，无需手动点击刷新。
- **Kali 工具包一键安装稳定性与底部终端联动**：
  - 安装链路改用 `apt-get update || true` + `--fix-missing` + 单包降级容错，修复因单个软件源报错导致整包安装失败的问题。
  - 安装任务持久化到全局状态并自动展开底部终端流式展示下载与安装进度，退出 Kali 工具包弹窗不会中断安装。

---

## 五、VSCode 风格底部停靠终端、三键统一顶栏与丝滑交互动画

- **底部停靠终端（[BottomTerminalPanel.tsx](../apps/handler-desktop/src/components/BottomTerminalPanel.tsx)、[InteractivePtyTerminal.tsx](../apps/handler-desktop/src/components/InteractivePtyTerminal.tsx)）**：
  - 将原右侧抽屉中的终端完整移植至底部停靠区，由顶栏「总览」与「右侧栏」之间的开关按钮控制；顶部三枚布局按钮统一为 `18×18` 圆角线框风格，底部终端按钮内嵌上下方向小箭头指示开合态。
  - **两行式清爽布局**：上栏为功能胶囊栏（仅保留 **`终端`** 与 **`Agent 输出流`** 两项，带弹性切换底色及 `+`、`∨`、`^`、`×` 控制键），下栏为多终端会话标签列（最多支持 **`8`** 个并发 PTY 会话）。
  - **智能默认主机与零裁切类型菜单**：当设置中开启 `WSL 作为主机` 且存在可用 WSL 发行版时，点击 `+` 自动创建默认 WSL（如 `kali-linux`）终端；右侧 `∨` 下拉菜单通过 `PortalPopover` 挂载至 `document.body` 彻底修复被 `overflow-hidden` 裁切无法显示的 Bug，支持指定创建 `PowerShell`、`Command Prompt`、`Git Bash`、各 WSL 发行版及 SSH 主机终端。
  - **零割裂布局与会话切换收起**：在任务工作台（[TaskWorkbenchView.tsx](../apps/handler-desktop/src/components/TaskWorkbenchView.tsx)）中底部终端严格位于中间对话卡片下方、右侧抽屉保持通高，配合 `hideHeader` 与 `#1c1c1e` 无缝融合底色消除拼缝割裂感；切换至其他对话时自动收起底部终端。
- **丝滑滑入动画与 UI 缺陷修复**：
  - 为底部终端与右侧抽屉加入 `220ms` `cubic-bezier(0.22, 1, 0.36, 1)` `AnimatePresence` 滑入/滑出过渡动画（拖拽调节宽高时自动关闭过渡，保持 0ms 跟手）。
  - 修复快速点击 [TitleBar.tsx](../apps/handler-desktop/src/components/TitleBar.tsx) 右侧按钮时 `onDoubleClick` 冒泡导致窗口意外全屏/最大化的 Bug，并收紧右侧栏最大宽度边界。
  - 在 [index.css](../apps/handler-desktop/src/index.css) 与 [HostPoolSidebarSection.tsx](../apps/handler-desktop/src/components/HostPoolSidebarSection.tsx) 统一清理刺眼白色 `:focus-visible` 焦点白框与选中白边，保持深色系视觉一致。

---

## 六、完整化「主机」四标签工作台与左侧执行主机池

- **左侧专属主机侧边栏（[Sidebar.tsx](../apps/handler-desktop/src/components/Sidebar.tsx)、[HostPoolSidebarSection.tsx](../apps/handler-desktop/src/components/HostPoolSidebarSection.tsx)）**：
  - 切换至「主机」视图时隐藏对话与项目列表，顶部呈现 `← 返回` 按钮，下方完整承接 **`执行主机池`**（此电脑 Local + Windows 默认终端 Shell 三选一 + SSH 远程主机 + WSL 发行版开关、`作为主机` 切换、`kali-linux` 启动/打开终端/移除与自动连接配置）。
- **右侧「这台主机」四标签主工作区（[HostsView.tsx](../apps/handler-desktop/src/components/HostsView.tsx)、[hosts.rs](../apps/handler-desktop/src-tauri/src/hosts.rs)）**：
  - 顶部配备支持前进/后退历史导航的面包屑栏，精简去除冗余「项目」与「独立任务」入口，聚焦四大核心视图：
    1. **概览**：实时 CPU / 内存 / 磁盘利用率 SVG 折线图、最近活动流与硬件规格详情。
    2. **环境**：基于 90s 缓存的 `get_host_environment` 采集 OS / 内核 / 架构 / OpenSSL、开发工具链、完整双栏 Python 包清单（上限 `2,000` 个）与全局 npm 包。
    3. **终端**：通高直连当前选中主机的交互式 PTY 终端。
    4. **设置**：支持重命名主机、队友协作权限下拉（`仅自己 / 可派任务 / 完全控制`）、连接状态检查、设为默认主机、默认 Shell / WSL 自动连接配置，以及 `移出团队` 与 `断开此电脑 / 移除主机` 操作。

---

## 七、CTF 按任务目录隔离、Desktop 环回控制 API、TSecBench 实战联动与 CLI 对齐

1. **CTF 模式按任务自动文件夹隔离（[workspace.rs](../crates/handler-core/src/workspace.rs)、[agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)）**：
   - 在 `ProjectMode::Ctf` 下，每个独立任务/赛题自动在项目根目录创建专属顶层目录 `ws.task_work_dir(run_id)` 及 `artifacts/` 子目录。
   - `Bash` 执行 `cwd`、`Write` / `Edit` / `Read` / `Glob` / `Grep` / `list_dir` 工具与系统提示词路径提示自动锚定至该任务目录，彻底避免多题并发互相污染；`ProjectMode::Src` 保持原有共享项目结构不变。
2. **Desktop 环回控制 API（`127.0.0.1:6522`，[control_api.rs](../apps/handler-desktop/src-tauri/src/control_api.rs)、[commands.rs](../apps/handler-desktop/src-tauri/src/commands.rs)）**：
   - 严格仅监听本机环回地址 `127.0.0.1:6522`，提供 `/health`、`/api/workspaces/ensure`、`/api/tasks/launch`、`/api/tasks/status`、`/api/tasks/cancel` 接口。
   - 外部编排器调用建项或派发任务时，通过 `dispatch_task_with_app` 自动推送 `handler://workspaces-updated` 与 `handler://runs-updated` 事件，桌面端 UI 实时同步展示全过程推理与工具流。
3. **CLI 与桌面端协同对齐（[main.rs](../crates/handler-cli/src/main.rs)、[solo.rs](../crates/handler-cli/src/solo.rs)）**：
   - 参考 Codex CLI 与 Codex Desktop 协同范式统一配置、模型组与工作区路径；修复重复 Skill 注册表导致的崩溃（`scan_dirs_deduped`），为 `--mode master-worker` 接通 `native_llm` 模型组并支持实时 `CAPTURED_FLAG` 捕获。
4. **TSecBench 3 并发自动化压测接入（[tsecbench_runner.py](../scripts/tsecbench_runner.py)、[run_tsecbench.ps1](../scripts/run_tsecbench.ps1)）**：
   - 支持 3 并发自动拉起与评测，优先自动探测 Desktop `127.0.0.1:6522` 控制 API，将赛题实时派发至 Kali CTF 项目并支持实时 Flag 提取与回传；当桌面端未运行时无缝回退至 `handler-cli`。

---

## 八、新增与核心变更文件索引

| 模块 | 新增文件 | 核心修改文件 |
| :--- | :--- | :--- |
| **桌面端后端 (`src-tauri`)** | `src/win_job.rs`、`src/control_api.rs` | `src/lib.rs`、`src/commands.rs`、`src/agent.rs`、`src/hosts.rs`、`src/host_pty.rs`、`src/state/hacker_browser.rs`、`src/state/tools_store.rs`、`src/state/arsenal.rs`、`src/state/settings.rs`、`build.rs`、`tauri.conf.json` |
| **桌面端前端 (`src/`)** | `components/BottomTerminalPanel.tsx`、`components/BrowserDevToolsDock.tsx`、`components/BrowserDownloadsView.tsx`、`components/BrowserImportModal.tsx`、`components/BrowserSettingsPanel.tsx`、`components/HostPoolSidebarSection.tsx` | `App.tsx`、`api/bridge.ts`、`types/handler.ts`、`index.css`、`TitleBar.tsx`、`Sidebar.tsx`、`RightDrawer.tsx`、`TaskWorkbenchView.tsx`、`HackerBrowserPane.tsx`、`HostsView.tsx`、`InteractivePtyTerminal.tsx`、`ArsenalView.tsx`、`ToolsStorePanel.tsx`、`SettingsView.tsx`、`BrandIcons.tsx`、`AssetGraphModal.tsx`、`ResearchGraphView.tsx` |
| **Rust Core / CLI / Runner / Store** | — | `crates/handler-core/src/{config,workspace}.rs`、`crates/handler-cli/src/{main,solo}.rs`、`crates/handler-runner/src/{backend,persistent_shell,tools}.rs`、`crates/handler-store/src/{store,assets_store}.rs`、`crates/handler-mcp/src/{kb_server,transport}.rs`、`crates/handler-llm/src/client.rs`、`crates/handler-gateway/src/server.rs` |
| **Skills / KB / Scripts** | `skills/builtin/pwn-*`（12 项）、`skills/builtin/re-*`（12 项）、`kb/`、`scripts/setup_re_toolchain.ps1`、`scripts/setup_re_wsl.sh`、`scripts/tsecbench_runner.py`、`scripts/run_tsecbench.ps1` | `skills/registry.json`、`prompts/master_system.md`、`scripts/install_local.ps1`、`Cargo.toml`、`apps/handler-desktop/package.json` |

---

## 九、验证、安全扫描与本地部署结果

- **前端类型与构建检查**：`npx tsc --noEmit`（`apps/handler-desktop`）**0 errors**。
- **Rust 后端与工作区编译**：`cargo check`（`handler-desktop` 与全 workspace Crates）**0 errors**。
- **脚本语法校验**：`python3 -m py_compile scripts/tsecbench_runner.py` **通过**。
- **Release 构建与本地部署**：执行 [install_local.ps1](../scripts/install_local.ps1) 完成 Release 版 `Handler.exe`（`33.18 MB`）与 `handler-cli.exe` 编译并部署至 `%LOCALAPPDATA%\Handler`。
- **Windows Defender 安全查杀验证**：`MpCmdRun.exe -Scan -ScanType 3` 扫描已部署的 `Handler.exe` 结果为 **`found no threats`（0 误报 / 0 威胁）**。
- **版本标识同步**：全仓 `Cargo.toml`、`package.json`、`tauri.conf.json`、`package_dist.*` 与 `TitleBar.tsx` 版本号统一更新为 **`v0.6.9`**。
