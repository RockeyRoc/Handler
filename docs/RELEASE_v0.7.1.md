# Handler v0.7.1 完整更新、架构重构与问题修复总结

- **发布版本**：`v0.7.1`
- **更新日期**：`2026-12-24`
- **基线版本**：`v0.7.0`（[RELEASE_v0.7.0.md](RELEASE_v0.7.0.md)）
- **核心提交**：
  - `7d38628` — `release(v0.7.1): WSL native paths, memory isolation & FlagSourceGuard, 7-cat CTF board, ContestScheduler, L2 CFI & shell tool alias fix`（75 files, `+4701 / -464`）
  - `08c0e52` — `fix(v0.7.1): strict CTF topic isolation, real env display, memory dedup, SSH password keyring, explicit Goal mode, MCP/L3 fixes & 100x desktop runtime parity`（33 files, `+2935 / -544`）
- **版本主题**：**CTF 严格一题一文件夹与按题隔离、真实执行环境展示与零静默回退、记忆强隔离与 `FlagSourceGuard` 防污染、7 大类实时赛题进度看板与 CTF 态势图精简、SSH 密码加密持久化与临时密钥全生命周期清理、显式 Goal 自主模式、外部 MCP/L3 体验加固，以及 CLI × Desktop 运行时逻辑统一与桌面端 100× 性能引擎落地**

---

## 一、CTF 严格一题一文件夹、目录隔离与防串题

彻底解决旧版 CTF 工作区在根目录产生重复 `run_*` 目录、跨题共享附件、目录切换静默失败导致串题等问题：

1. **一题一目录强绑定（[topic.rs](../crates/handler-core/src/topic.rs)、[workspace.rs](../crates/handler-core/src/workspace.rs)）**
   - 新增 `Workspace::register_local_topic()`、`local_topic()`、`topic_file()` 与 `bind_local_attachments()`。
   - CTF 模式下每次新建赛题对话自动生成独立目录结构：`challenges/<分类>/<run_id>/{attachments, work, artifacts, memory, writeups}` 及 `.topic.json` 身份清单，禁止使用符号链接/重解析点跨目录越界。
   - `task_work_dir()` 与 `run_artifacts_dir()` 均严格指向本题私有 `work/` 与 `artifacts/`；历史旧会话维持原路径不破坏兼容。
   - 上传的附件在绑定到某题时做 SHA-256 完整性校验并快照至本题 `attachments/`，防止跨题覆盖或串读。
2. **文件读取与持久 Shell 严格防串题（[agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)、[persistent_shell.rs](../crates/handler-runner/src/persistent_shell.rs)）**
   - CTF 模式下 `resolve_task_file_path()` 与 `find_workspace_file_fallback()` 严禁回退至项目根目录或其它赛题目录。
   - 修复持久 Shell `cd '{dir}' 2>/dev/null || true` 静默忽略失败的缺陷：当 `cd` 失败时直接报错并返回非零退出码，绝不在上一题的工作目录中继续执行命令。
3. **WSL 原生路径与一键目录归整（[v068.rs](../apps/handler-desktop/src-tauri/src/state/v068.rs)、[workspace.rs](../crates/handler-core/src/workspace.rs)）**
   - 支持 WSL 原生路径解析、NTFS ADS 副流名过滤，以及针对 `\\wsl.localhost` 的快速归整路径 `try_fast_wsl_migrate_v068()`（已实测归整本地 CTF 项目 `/home/roc/handler-work/proj-8fd8229e`）。

---

## 二、真实执行环境展示 & 禁止 WSL 静默回退 Windows

1. **步骤时间线展示真实执行环境（[agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)、[TaskWorkbenchView.tsx](../apps/handler-desktop/src/components/TaskWorkbenchView.tsx)）**
   - 新增 `shell_step_kind(backend, distro, wsl_fallback)`，将真实执行后端编码进每条历史步骤元数据（`shell:<backend>[:<distro>]`），前端 `shellStepBadge()` 精准渲染为 `WSL · kali-linux · Bash`、`Windows · PowerShell (Execd)`、`Execd · Bash`、`SSH · Bash`、`Windows · Git Bash` 等，不再笼统显示「工具 · Shell」或随当前选中主机漂移。
2. **显式 WSL 主机不可用时拒绝静默回退（[agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)）**
   - 当用户明确选择 WSL 发行版（如 `wsl_kali` / `wsl:*`）且目标发行版未运行或不可用时，直接返回明确错误提示，阻止静默回落到 Windows PowerShell 执行 Linux 命令。
3. **主机池在线状态与工具安装状态准确性修复（[hosts.rs](../apps/handler-desktop/src-tauri/src/hosts.rs)、[commands.rs](../apps/handler-desktop/src-tauri/src/commands.rs)、[tools_store.rs](../apps/handler-desktop/src-tauri/src/state/tools_store.rs)）**
   - 新增 `list_hosts_overview_fresh()`（5 秒 TTL 实时刷新 WSL 运行状态），修复 WSL 已在线却显示「已停止」的问题。
   - 修复 `pwn_extras`（`seccomp-tools`）已安装却误报「待安装」的探测逻辑。

---

## 三、按题记忆隔离、`FlagSourceGuard` 防污染与去重机制

1. **三层记忆强隔离与主键防覆盖（[shared_memory.rs](../crates/handler-brain/src/shared_memory.rs)、[schema.rs](../crates/handler-store/src/schema.rs)）**
   - `MemoryScope::Everywhere` 严格禁止写入 `finding` / `flag` 记录，仅允许跨项目通用经验与偏好。
   - 未显式指定 slug 的记忆使用 `SHA-256(scope, project_id, agent_id, raw_title)` 生成所有权隔离键，并在 SQLite 事务内执行所有权校验，防止不同项目/赛题的同名标题相互覆写。
   - 新增共享记忆列表复合索引 `SHARED_MEMORY_LIST_INDEXES`，加速按作用域与时间排序查询。
2. **修复 `flag{...}` 标题被误裁与空中断战报污染（[shared_memory.rs](../crates/handler-brain/src/shared_memory.rs)）**
   - 新增 `strip_forbidden_title_ids_preserving_flags()`：在清理 `run_id` / UUID / 杂散哈希时完整保护 `{...}` 内的 Flag 内容，不再把真实 Flag 裁成空 `flag{}`。
   - 强化 `should_skip_empty_session_report()`：用户中断且无新增发现/经验时，若 `touched_assets` 仅包含原始靶标 URL 本身，直接静默跳过，不再生成伪 `Confirmed` 会话战报。
   - **保留历史用户数据**：不批量清空既有记忆；提供 `handler-cli doctor --clean-memory` 按规则精准清理脏数据（已对本地 `C:\Users\roc\.handler\shared_memory.db` 执行：清理 9 条 `everywhere` 污染记录与 3 条空/占位 Flag，完整保留 5 条 `lesson_learned`，剩余 89 条有效记忆）。
3. **消除 Flag 双重核验重复写库 & CTF 笔记私有化（[agent_modes.rs](../apps/handler-desktop/src-tauri/src/agent_modes.rs)、[agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)）**
   - Flag 核验统一由 `agent.rs` 的 JEV Trigger ① 单通道触发（经过 `FlagSourceGuard` 拦截记忆文件/Writeup/报告/账本/占位符），避免 `auto_extract_capabilities_and_findings` 重复触发双写。
   - CTF 项目中的已核验发现与阶段小结仅追加写入本题私有 `challenges/<分类>/<run_id>/memory/notes.md`，绝不写入项目级或全局共享记忆；CLI `HandlerRuntime` 在 CTF 项目中亦禁用项目级全局记忆服务。

---

## 四、7 大类实时赛题进度看板 & CTF 模式隐藏态势图/攻击图

1. **统一 CLI × Desktop 只读账本模型与实时同步（[ctf_ledger.rs](../crates/handler-core/src/ctf_ledger.rs)、[commands.rs](../apps/handler-desktop/src-tauri/src/commands.rs)、[main.rs](../crates/handler-cli/src/main.rs)、[CtfBoardPanel.tsx](../apps/handler-desktop/src/components/CtfBoardPanel.tsx)）**
   - `CtfLedger::read_board_snapshot()` 实现只读、零副作用、跨分类同名不冲突（`web/demo` 与 `pwn/demo` 独立编号）、敏感 Flag 内容脱敏仅暴露计数的统一读模型；CLI 新增 `handler-cli ctf-board` 输出完全一致的 JSON 快照。
   - 统一 `submit_flag_with()` 实现 `0ms` 本地去重、原子写入 `.handler/submissions.jsonl` 收据与 `.handler/ctf_ledger.json` 账本，并在 `409 invalid_state` 时自动标为 `closed`。
   - 后端在 CTF 会话创建、Flag 核验和阶段完成时主动广播 `handler://ctf-board-updated`，前端 `CtfBoardPanel.tsx` 订阅事件实现毫秒级实时刷新。
2. **CTF 模式全面隐藏态势图与攻击图（[App.tsx](../apps/handler-desktop/src/App.tsx)、[ProjectOverview.tsx](../apps/handler-desktop/src/components/ProjectOverview.tsx)、[RightDrawer.tsx](../apps/handler-desktop/src/components/RightDrawer.tsx)、[agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)）**
   - 前端通过 `resolveWorkspaceView()` 计算 `showTaskGraph` / `showAssetGraph`：在 CTF 项目中隐藏全局态势图入口、右侧抽屉「攻击图」标签页与对话动机图，项目总览默认展示 7 大类赛题进度看板。
   - 后端在 CTF 模式下跳过 `sync_hints_to_asset_graph()` 资产图谱写入与资产镜像刷新，减少无效 I/O 与图谱噪音。

---

## 五、SSH 密码登录、加密持久化、测试连接、清除凭据与临时 PEM 清理

1. **三种认证模式与 OS 凭据库加密存储（[persistent_shell.rs](../crates/handler-runner/src/persistent_shell.rs)、[hosts.rs](../apps/handler-desktop/src-tauri/src/hosts.rs)、[host_pty.rs](../apps/handler-desktop/src-tauri/src/host_pty.rs)）**
   - 扩展 `SshAuthMethod`（`agent` / `private_key` / `password`）、`SshHostConfig`、`UpsertSshHostRequest` 与 `HostOverviewDto`；`SshConnectionSpec` 自定义 `Debug` 自动脱敏密码为 `[REDACTED]`。
   - 密码与私钥全部写入系统加密凭据库（Windows DPAPI / OS Keyring，`secret://ssh_password_<alias>`、`secret://ssh_key_<alias>`），绝不以明文形式出现在 `hosts.json` 中。
   - 新增 `EphemeralAskpass`：仅生成极简 `SSH_ASKPASS` 辅助脚本（密码本身不落盘，仅通过子进程环境变量 `HANDLER_SSH_ASKPASS_SECRET` 传递），配合 `SSH_ASKPASS_REQUIRE=force` 同时支持后台 `SshShellPool` 与交互式 `host_pty` 自动登录，并在 `Drop` 时自动删除脚本文件。
2. **测试连接、清除凭据与临时 `.pem` 全生命周期清理（[hosts.rs](../apps/handler-desktop/src-tauri/src/hosts.rs)、[settings.rs](../apps/handler-desktop/src-tauri/src/state/settings.rs)、[commands.rs](../apps/handler-desktop/src-tauri/src/commands.rs)、[state/mod.rs](../apps/handler-desktop/src-tauri/src/state/mod.rs)）**
   - 新增 Tauri 命令 `test_ssh_host`（实测握手延迟与远端 `uname -sr`）与 `clear_ssh_host_credentials`。
   - 新增 `cleanup_ephemeral_ssh_keys()`，在删除 SSH 主机、清除凭据、替换私钥及应用退出（`DesktopState::shutdown()`）时自动清理 `ssh_keys_ephemeral/*.pem`。
3. **前端交互完善（[AddSshHostModal.tsx](../apps/handler-desktop/src/components/AddSshHostModal.tsx)、[HostPoolSidebarSection.tsx](../apps/handler-desktop/src/components/HostPoolSidebarSection.tsx)、[HandoffView.tsx](../apps/handler-desktop/src/components/HandoffView.tsx)、[bridge.ts](../apps/handler-desktop/src/api/bridge.ts)）**
   - 弹窗提供「系统 SSH Agent / 私钥认证 / 密码认证」三选一卡片、密码框与「记住密码」勾选框、「测试连接」按钮与即时状态反馈、「清除凭据」按钮；侧边栏主机卡片新增认证方式徽标与「编辑」入口。

---

## 六、显式 Goal 自主模式、外部 MCP/L3 体验加固与本地环境配置

1. **修复普通对话自动开启 Goal 模式（[App.tsx](../apps/handler-desktop/src/App.tsx)、[Composer.tsx](../apps/handler-desktop/src/components/Composer.tsx)、[agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)）**
   - 新增显式 `goalModeEnabled` 状态（默认 `false`），输入框右上角 `GOAL` 改为手动切换开关。
   - 发送普通消息/URL 时不再将消息文本回填到 `goal` 输入框，也不再因 `target`/`goal` 非空而隐式触发 Goal 自主推进模式；仅当用户主动开启 `GOAL` 开关或使用 `/goal` 斜杠指令时才激活。
2. **TscanPlus 测绘引擎配置 & 防循环提示（[agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)）**
   - 已定位并备份本机 TscanPlus 实际生效配置 `C:\Users\roc\.config\TscanPlus\config\config.yaml`（备份文件 `config.yaml.bak`），开启免 Key 证书测绘引擎 `certspotter: true`（商业测绘引擎 FOFA/Hunter/Quake 等可按需填入 Key 后开启）。
   - 在 `mcp_call_server` 中针对 `tscanplus-mcp` 返回「未启用测绘引擎」时附加明确配置路径与替代工具提示，避免模型反复重试失败工具。
3. **`github-mcp` 参数兼容 & 工具别名统一（[agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)、[engine.rs](../crates/handler-runtime/src/engine.rs)）**
   - `normalize_external_mcp_tool_args()` 自动将 `github-mcp` 等搜索工具常见的 `query`/`keyword`/`keywords`/`search`/`term` 参数映射为必填字段 `q`，消除 `Invalid input: path: ["q"], message: "Required"` 错误。
   - 统一归一化模型可能输出的壳工具别名（`Bash`/`bash`/`sh`/`shell`/`exec_command`/`powershell` → `run_shell`；`lookup_kb`/`search_kb` → `kb_search`），并兼容 `cmd`/`script` 参数名，彻底解决 `Unknown tool 'Bash'`。
4. **L2/L3 护盾在 CTF 场景的精准策略（[anti_honeypot.rs](../crates/handler-core/src/anti_honeypot.rs)、[agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)）**
   - L2 CFI 实现基于目标地址的出站判定（支持 `/dev/tcp/<host>/<port>` 等解析）。
   - L3 反蜜罐护盾在 CTF 项目以及识别到常见 CTF 平台域名（如 `*.wetolink.com`、`*.ctf*`、`*.buuoj.cn`、`*.ctfhub.com` 等）时仅记录观测标签而不中断主解题循环。

---

## 七、CLI × Desktop 逻辑统一与 100× 性能攻坚

1. **统一单核能力与调度组件（[contest_scheduler.rs](../crates/handler-swarm/src/contest_scheduler.rs)、[prompt_assembler.rs](../crates/handler-runtime/src/prompt_assembler.rs)、[cve_auto_hint.rs](../crates/handler-runtime/src/cve_auto_hint.rs)、[PromptProfileModal.tsx](../apps/handler-desktop/src/components/PromptProfileModal.tsx)）**
   - 落地 `ContestScheduler`（多题槽位调度、重建身份保护、熔断与超时控制）、正交 4 模式 × 2 可编辑提示词档位（`minimal.md` / `guided.md`）、`CveAutoHintHook` 版本横幅自动公告提示与 `scripts/lib/h.py` 轻量工具库。
   - CLI（`crates/handler-runtime/src/engine.rs`）与桌面端（`apps/handler-desktop/src-tauri/src/agent.rs`）共享工具别名归一化 `normalize_runtime_tool_name()`、`CveAutoHintHook`、同一套 `CtfLedger` 读模型与 `Workspace` 赛题隔离逻辑。
2. **桌面端直接接入 `handler-execd` 与 `ReadOnlyToolCache`（[state/mod.rs](../apps/handler-desktop/src-tauri/src/state/mod.rs)、[agent.rs](../apps/handler-desktop/src-tauri/src/agent.rs)）**
   - 在 `DesktopState` 中挂载与 CLI 同源的 `Arc<ReadOnlyToolCache>` 与 `Arc<ExecdDaemon>`：
     - 本机 `host_local` 命令直连常驻热执行进程池 `ExecdClient::in_process`，消除每次命令冷启动子进程延迟。
     - 幂等只读工具（`read_file`/`Read`/`Glob`/`Grep`/`list_dir`/纯只读 `run_shell`）按 `workspace::run_id` 作用域实现内容寻址 `0ms` 缓存命中，任何文件写入或变异命令自动递增 Epoch 失效。

---

## 八、测试验证、性能基准与部署记录

### 1. 自动化测试全绿
- **前端构建与类型检查**：`apps/handler-desktop` 执行 `tsc --noEmit && vite build` 零错误通过。
- **核心与记忆隔离测试**：
  - `handler-core --test board_read_model`：**4/4 通过**
  - `handler-core local_topics_isolate_files_and_preserve_history`：**1/1 通过**
  - `handler-brain --lib`：**3/3 通过**
- **全套回归测试（T29–T50）**：
  - [regression_t29_t35.rs](../crates/handler-bench/tests/regression_t29_t35.rs)：**7/7 通过**
  - [regression_t36_t44.rs](../crates/handler-bench/tests/regression_t36_t44.rs)：**8/8 通过**
  - [regression_t45_t50.rs](../crates/handler-bench/tests/regression_t45_t50.rs)（新增，覆盖 CTF 严格目录隔离、Flag 标题保留与项目记忆防覆盖、空中断战报门禁、SSH 密码脱敏与 Askpass 销毁、CLI/Desktop 工具对齐与 `0ms` 缓存 + `execd` 热执行）：**4/4 通过**
- **桌面端定向单元测试**：`handler-desktop` 的 SSH 私钥/密码加密持久化、临时 `.pem` 清理、`normalize_tool_call_name` 全部通过。

### 2. 本机实测性能基准（`handler-cli.exe bench`，`N=25`）

| 基准项 | 优化前 (Baseline) | 优化后 (Optimized) | 实测加速比 | 备注 |
| :--- | ---: | ---: | ---: | :--- |
| 常驻 `handler-execd` vs 冷启 Shell | 23.84 ms | 0.324 ms | **73.5×** | warm=0.324ms |
| 原生 Rust `read_file` vs Shell 子进程 | 12.82 ms | 0.239 ms | **53.8×** | 零子进程 FS 读取 |
| `ReadOnlyToolCache` 命中 vs 未缓存探针 | 12.82 ms | 0.001 ms (`1.3 µs`) | **10,178.7×** | SHA-256 内容寻址缓存 |
| `JoinSet` 8 路并发 Grep vs 8 次串行 Shell | 203.63 ms | 3.102 ms | **65.7×** | 8 路原生并发 |
| Lazy MCP Turn-0 Token vs 全量 Schema 注入 | 11,020 tok | 860 tok | **12.8×** | 节省 92% 首轮 Token |
| `OnceLock` 清单缓存 vs 冷扫描技能目录 | 73.77 ms | 0.030 ms (`29.9 µs`) | **2,464.5×** | O(1) 热启动 |
| **综合延迟加速比 / 峰值加速比** | — | — | **226.8× / 10,178.7×** | — |

### 3. 本地部署与 Git 同步状态
- **本地二进制同步**：已通过 `scripts/install_local.ps1 -SkipShortcuts` 完成 Release 编译并部署至 `C:\Users\roc\AppData\Local\Handler`（含最新 `Handler.exe` 与 `handler-cli.exe`）。
- **Git 仓库状态**：已提交至 `main`（`08c0e52`）并强制更新远端标签 `v0.7.1` 推送至 `origin`。
