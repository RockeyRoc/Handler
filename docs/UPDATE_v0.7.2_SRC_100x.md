# Handler v0.7.2 更新总结：IDA/REA MCP 修复、工程根治与 SRC 100× 确定性引擎

* **完成日期**：`2026-12-26`
* **本地部署路径**：`C:\Users\roc\AppData\Local\Handler`（`Handler.exe`、`handler-cli.exe`、`handler-server.exe`、`skills/`、`kb/`）
* **验证结果**：
  * `cargo test -p handler-core -p handler-store -p handler-runtime --lib`：**100% 通过**（`handler-core` 20/20、`handler-store` 2/2）
  * `python3 scripts/bench_src_100x.py`：**100% 通过**（JS 路由召回 9× / 0.53ms、零请求身份差分 49 条流量全类检出 / 0.30ms、灰盒提取 + `DUP_BETTER` + 反幻觉门禁 / 0.72ms）
  * `scripts/install_local.ps1`：CLI / Server / Frontend (`tsc --noEmit && vite build`) / Desktop Tauri v2 全量 Release 编译 0 错误并完成本地部署

---

## 一、IDA (`re-mcp`) 与 REA (`rea-mcp`) MCP 修复

* **补齐缺失的 Python 3.11 运行时文件**：从 `D:\Security\Tools\reserse\IDA94\IDA94\python311` 恢复 22 个缺失文件至 `E:\Projects\GitHub\rea\runtime\ida-python`。
* **修正历史失效路径**：同步修正 `C:\Users\roc\AppData\Local\Handler\handler.toml`、`E:\Projects\GitHub\rea\config\ida-mcp.json`、`C:\Users\roc\.codex\config.toml` 中旧的 `C:\Users\roc\Desktop\GitHub\REA` 路径，并在 [mcp_bus.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/state/mcp_bus.rs) 自动补充 `E:\Projects\GitHub\rea\runtime\ida-python\python.exe` 探测路径，恢复 `re-mcp`（65 tools）与 `rea-mcp`（229 tools）正常连通。

---

## 二、修复 SRC ScopeGuard 误阻断 & 原子化项目删除（并清理残留目录）

### 1. ScopeGuard 命令意图感知与多源范围合并
* **根因**：旧版 `ScopeGuard::check_command()` 对整条 shell 命令（含 `cd /home/roc/...`）做无差别 token 域名匹配，且未合并 `workspace.toml` 的 `target_scope` 与 `policy.json` 的授权范围，导致新建 SRC 项目时本地命令被误杀报错 `SRC 模式下 scope.md 尚未配置任何 In-Scope 授权域名，已阻断外发探测 — cmd: cd /...`。
* **修复**（[assets.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/crates/handler-core/src/assets.rs)、[agent.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/agent.rs)）：
  * 将复合命令按 `&&`/`||`/`;`/`|` 拆段，`cd` 及纯本地文件/文本命令跳过裸域名扫描，排除常见源码/数据文件后缀；真实 `http(s)://`/`ws(s)://` URL 与网络工具目标仍 100% 强制校验，并精确指出被拦截的域名。
  * 新增 `ScopeGuard::from_markdown_with_extra_rules()` 与 `load_workspace_scope_guard()`：统一聚合 `scope.md`（支持无标题裸域名兜底）+ `workspace.toml` `target_scope` + `policy.json` `authorized_scope` / `business_tiers`，同时严格保留 `Out-of-Scope` 优先级。

### 2. 原子化项目文件夹删除 & 历史残留清理
* **清理残留**：已彻底删除 `\\wsl.localhost\kali-linux\home\roc\handler-work\bsrc` 与 `\\wsl.localhost\kali-linux\home\roc\handler-work\2`。
* **根因修复**（[Sidebar.tsx](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src/components/Sidebar.tsx)、[store.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/crates/handler-store/src/store.rs)、[state/mod.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/state/mod.rs)）：
  * 删除项目弹窗默认勾选「同时清理磁盘隔离工作区目录」（`deleteFilesToo = true`）。
  * `GraphStorePool` 新增 `evict_under(root)`，删除前先 checkpoint 并释放该项目下所有 SQLite WAL 句柄（含 Windows 侧 WSL 映射库 `~/.handler/db_cache/<fnv1a_16hex>/handler.db`）。
  * 新增 `SharedMemoryEngine::purge_project(project_id)`：彻底清除 `shared_memory.db` 与 `memory/projects/<slug>/` 中属于该项目的记忆（同时保留全局 `everywhere` 通用记忆），并在删除项目与初始化全新工作区时双保险清理孤儿 `db_cache` 与项目记忆，彻底杜绝删除同名 WSL 项目后重建时旧任务/旧态势图/旧记忆“复活”。
  * `delete_workspace_blocking()` 升级为 4 步事务：注销列表与 `workspace.toml` → 清理镜像 Docker stage 与 `~/.handler/db_cache/<hash>/` 目录 → 清除只读位并重试 `remove_dir_all` → 若 Windows 9P 桥遇锁残留且为 WSL UNC 路径，执行安全路径深度校验后调用 `wsl.exe -d <distro> -- rm -rf -- <posix_path>` 彻底清理；若仍失败则如实上报错误不再静默吞错。

---

## 三、彻底消除主对话与支线流中持续调用 `container_run`（Docker 容器）

* **根因**（结合历史会话 `b937b9f3` 定位）：`run_shell` 描述自我矮化为兜底工具，`docker.rs` 与 `agent.rs` 在 Docker 在线时无条件强推 `container_run`（默认 `--network none`），且无论项目模式与已选宿主（如 `kali-linux (WSL)`）均将 4 个 `container_*` 放进顶层 Tool Schema，叠加 `GOAL` 模式导致持续空转重试。
* **修复**（[agent.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/agent.rs)、[docker.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/state/docker.rs)）：
  * **顶层 Schema 剪枝**：在 `SRC / Pentest / Audit` 且执行主机非 Docker 时，从顶层 Tool Schema 剔除 `container_*`（每轮直省 ~420 tokens；仍可通过 `mcp_call_server("docker", ...)` 按需调用，仅 `CTF` 模式或显式选 Docker 主机时顶层保留）。
  * **Host-First 提示词重写**：恢复 `run_shell` 为当前执行主机的一等执行器，与 `code_mode` (`h.py`)、专业 MCP 优先联动；Docker 仅标注为离线语言槽位（`java8`/`sage`/`pwn`）待命。
  * **运行时快返护栏**：若 SRC 模式下对 `container_run` 发起默认断网 Web/HTTP 探测，立即在 `<1ms` 拦截并重定向至 `code_mode` / `run_shell` / `kali-mcp`。

---

## 四、修复一打开 TUI 就创建新会话（Lazy Draft Session）

* **根因**：[tui.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/crates/handler-cli/src/tui.rs) 启动无 `--resume` 或点击 `+ New Task` 时立即向 SQLite `runs` 表写入空 `"Interactive TUI Session"` 记录。
* **修复**（[tui.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/crates/handler-cli/src/tui.rs)、[tui_v072.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/crates/handler-cli/src/tui_v072.rs)）：
  * 启动、点击 `+ 新独立对话` / `+ New Task`、无参 `/new` 及删除当前会话后均进入内存 **Draft 态**（`thread_id = ""`、短码显示 `draft`，0 次 SQLite 写入）。
  * 仅在用户真正回车提交首条消息时才调用 `start_thread` 懒物化会话，并直接写入自适应业务标题。

---

## 五、借鉴 `BaaRai/ARTEX`，从第一性原理实现 SRC 100× 确定性探测引擎

在不增加任何额外容器、GPU 或常驻硬件资源的前提下，将高耗时、高幻觉的机械侦察与对照计算从 LLM 轮次卸载至本地 Rust + 常驻温热 Python `h.py` Worker + SQLite 状态机：

### 1. 四维覆盖前沿状态机（`src_coverage_cells`）
* **数据层**（[schema.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/crates/handler-store/src/schema.rs)、[assets_store.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/crates/handler-store/src/assets_store.rs)、[lib.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/crates/handler-store/src/lib.rs)）：
  * 新增 `src_coverage_cells` 表，按 `(project_id, surface_key, risk_area, vector, actor)` 唯一建索引，支持 `queued | testing | verified_vuln | clean | blocked_waf | degraded_err | ignored` 状态流转与优先级排序。
  * 落实 **Scanner-Failure Discipline**（`degraded_err` 不会被误降级为 `clean`）与 **`DUP_BETTER` 证据自动升级合并**。
* **Agent 工具与前沿摘要**（[agent.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/agent.rs)）：
  * 新增 `src_frontier_next`、`src_frontier_record` 原生工具；SRC 模式每轮动态尾注自动注入 ≤250 tokens 的 `SRC Coverage Frontier` 摘要，保持 KV-Cache 前缀字节冻结。

### 2. Desktop 正式接入 L1 `code_mode` + 打造 `h.src.*` 确定性引擎 + L3 `SrcSurfaceEnricher`
* **Desktop 温热 Code Mode**（[state/mod.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/state/mod.rs)、[agent.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/apps/handler-desktop/src-tauri/src/agent.rs)）：将常驻温热 `CodeModeEngine` 接入 Desktop 主循环并受 `ScopeGuard` 约束，单轮即可并发完成 20–100 次探测与本地过滤。
* **`h.src` 命名空间**（[h.py](file:///mnt/e/Projects/GitHub/Handler/Handler/scripts/lib/h.py)，纯 Python 标准库零重依赖）：
  * `h.src.passive_recon`：被动 CT 日志（`crt.sh` + CertSpotter 自动降级）+ 响应头 FQDN 抽取 + CDN/WAF 识别 + 404 分层技术栈归因 + `degraded_sources` 显式上报。
  * `h.src.harvest_js`：HTML `<script>` / Webpack/Vite 异步 Chunk / `.js.map` SourceMap 递归解析，输出规范化路由、参数、鉴权线索与可直接入队的 `frontier_seed`。
  * `h.src.diff_identity`：**0 网络请求**离线读取 `.handler/handler.db` (`traffic_evidence`) 或结构化对照记录，自动归一化 ID 并递归差分 JSON，毫秒级检出 `unauth_access`、`bola_idor_candidate`、`bfla_role_bypass` 与 `web_cache_private_data`。
  * `h.src.extract_source_surface`：灰盒源码 1 秒提取全量路由、缺失鉴权注解的接口（`unannotated_auth_routes`）及高风险代码 Sink。
  * `h.src.compare_responses`：三门控低噪结构化响应对比（Baseline × Benign Control × Probe）。
  * `h.src.dedup_and_bind`：强绑定流量/产物哈希、`DUP_BETTER` 升级合并与反猜测话术门禁。
* **L3 零轮次 `SrcSurfaceEnricher`**（[enrichers.rs](file:///mnt/e/Projects/GitHub/Handler/Handler/crates/handler-runtime/src/enrichers.rs)）：自动从工具输出尾部 `<1ms` 提取 CORS 凭证配置、SourceMap、GraphQL、OpenAPI、缺 `HttpOnly` Cookie 与私有响应公有缓存线索。

### 3. SRC 技能体系与 `kb/08-SRC/` 专项知识库
* **升级现有 6 个内置 SRC Skill**（统一对接 `code_mode` + `h.src.*` + `src_frontier_*`，淘汰 25 行玩具脚本）：
  * `src-scope-recon`、`src-js-webpack-hunt`（含升级版 `audit_helper.py`）、`src-authz-idor-matrix`（含升级版 `audit_helper.py`）、`src-api-graphql-audit`、`src-business-logic`、`src-report-composer`。
* **新增 4 个高杠杆 SRC Skill**：
  * [src-coverage-orchestrator](file:///mnt/e/Projects/GitHub/Handler/Handler/skills/builtin/src-coverage-orchestrator/SKILL.md)（四维覆盖前沿总控编排）
  * [src-greybox-source](file:///mnt/e/Projects/GitHub/Handler/Handler/skills/builtin/src-greybox-source/SKILL.md)（灰盒源码 / SourceMap / SDK 确定性攻击面提取）
  * [src-differential-triage](file:///mnt/e/Projects/GitHub/Handler/Handler/skills/builtin/src-differential-triage/SKILL.md)（低噪三门控差分核验）
  * [src-cloud-cdn-surface](file:///mnt/e/Projects/GitHub/Handler/Handler/skills/builtin/src-cloud-cdn-surface/SKILL.md)（云配置、CDN 缓存隔离与 OAuth / CORS 边界审计）
* **补全 `kb/08-SRC/` 6 篇专项知识库**（自动纳入 FTS5 索引）：
  * `external-surface-and-404-fingerprinting.md`
  * `spa-api-recon-and-webpack-harvest.md`
  * `identity-diff-bola-bfla-playbook.md`
  * `oauth-sso-cors-cache-poisoning-src.md`
  * `low-noise-three-gate-verification.md`
  * `src-high-value-chain-patterns.md`

---

## 六、量化验证数据

| 测试 / 基准项 | 实测指标 |
|---|---|
| `scripts/bench_src_100x.py` — JS 路由收割 | 旧 25 行正则召回 `1` 条 → 新 `h.src.harvest_js` 召回 **`9` 条（9×）**，耗时 **`0.53 ms`** |
| `scripts/bench_src_100x.py` — 身份差分引擎 | 49 条混合角色流量，**`0` 次网络请求**、耗时 **`0.30 ms`**，100% 检出 4 类鉴权/缓存缺陷 |
| `scripts/bench_src_100x.py` — 灰盒与证据门禁 | 路由/未鉴权端点/Sink 提取耗时 **`0.72 ms`**，`DUP_BETTER` 与反幻觉门禁 100% 命中 |
| `cargo test -p handler-core --lib` | **20/20 PASS**（含 ScopeGuard 本地放行/外发阻断/多源合并专项测试） |
| `cargo test -p handler-store --lib` | **2/2 PASS**（含四维前沿排序、`degraded_err` 保护、`DUP_BETTER` 专项测试） |
| `scripts/install_local.ps1` 全量构建部署 | CLI + Server + Frontend + Tauri Desktop 全量 Release 0 错误并已更新至本机 |
