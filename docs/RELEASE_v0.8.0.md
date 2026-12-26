# Handler v0.8.0 完整变更与功能总结

* **发布日期**：`2026-12-26`
* **版本标签**：`v0.8.0`
* **许可证**：`Apache-2.0`
* **本地部署路径**：`<LOCALAPPDATA>/Handler`（含 `Handler.exe` 桌面端、`handler-cli.exe` CLI、`handler-server.exe`、`skills/artex/` 23 项移植技能、`kb/artex-taxonomy/` 官方分类知识包、`prompts/`、`weapons/` 及桌面/开始菜单快捷方式 `Handler.lnk`）
* **验证结果**：`T51–T68`（18/18 PASS）+ `T69–T92`（5/5 集成套件 PASS）+ `handler-kb` 单元/集成测试 PASS + `tsc --noEmit && vite build` PASS + Tauri v2 Release 构建部署 PASS + `scripts/hygiene_check.py` 全仓 0 违规 PASS

---

## 一、v0.8.0 八大核心模块（M1–M8）落地清单

### M1. 零本地信息与 GitHub 卫生门禁（GitHub Hygiene Gate）
- **统一路径收口与脱敏过滤器（`crates/handler-core/src/paths.rs`）**：
  - 统一通过 `handler_home()`、`config_path()`、`db_path()`、`agents_dir()`、`agent_overrides_dir()`、`agent_custom_dir()`、`skills_dir()`、`prompts_dir()`、`backups_dir()` 动态解析路径，支持 `HANDLER_HOME` 与 `HANDLER_CONFIG` 环境变量覆写。
  - 提供原子文件写入 `atomic_write_file()`（临时文件 + 锁文件 + Windows 安全替换）与 `PathRedactor`（导出日志/报告自动替换 `<USER_HOME>`、`<LOCALAPPDATA>`、`<PROJECT_ROOT>`、`<WSL_MOUNT>`）。
- **双端自动化卫生门禁（`scripts/hygiene_check.py`、`.githooks/pre-commit`、`.github/workflows/hygiene.yml`）**：
  - 自动拦截本机绝对路径、WSL UNC 路径、本机主机名、非 RFC 5737 私网调试地址及明文凭据；强化 `.gitignore` 忽略本地设计与调试产物。

### M2. ARTEX 23 项实战技能移植与三档双轨知识库（`handler-kb`）
- **23 个 ARTEX 完整技能目录直接移植（`skills/artex/*`、`skills/registry.json`）**：
  - 完整移植 `ad-network-audit`、`ai-app-security`、`android-device`、`android-surface`、`api-recon`、`api-security`、`bbot-recon`、`binary-security-review`、`cloud-k8s-audit`、`codeaudit`、`edr-compat-path-re`、`electron-fuses`、`finding-evidence`、`ghidra`、`greybox-source`、`gsc-sast`、`homoglyph`、`nuclei-scan`、`patch-diff`、`playwright-cli`、`rea`、`scopesentry`、`third-party-code-review` 共 23 个完整技能目录并注册进 `skills/registry.json`（全库总计 103 项技能）。
- **官方分类知识包与纯 Rust FTS5/BM25 引擎（`kb/artex-taxonomy/*`、`crates/handler-kb/`）**：
  - 移植 `attack.json`、`cwe.json`、`wstg.json`、`sources.json`，冷启动自动种子化 120+ 真实条目（不编造虚构 exp）。
  - 新建独立 workspace crate `handler-kb`（`models.rs`、`external.rs`、`seed.rs`、`store.rs`），基于 `rusqlite` 内置 FTS5 实现英文 `unicode61` + 中文 CJK 2-gram 双语分词与加权 BM25 排序（`title=3.0`、`tags=2.5`、`cwe_cve=2.5`、`body=1.0`），预留 `VectorRetriever` 向量检索扩展接口。
- **三档分库、完整 CRUD、外部知识库管理与 Agent 三重自动钩子**：
  - 区分 **弹药（`ammo`）**、**打法（`playbook`）**、**负面情报（`negative`）** 三档与 14 大归类 / 6 类型。
  - 支持新增、编辑、切换已验证/负面、删除、只读外部条目一键克隆到内置库、JSON 导入导出；支持外部知识库（Obsidian / 本地目录 / Git / MCP）增、删、启停、BM25 权重调节与 SHA-256 增量同步（停用或移除后条目立即从检索清除）。
  - Agent 三重钩子：① `preflight_for_agent` 强制预算 `弹药 <= 3 / 打法 <= 2 / 负面 <= 2`；② 分档返回；③ `kb_get` 仅在 Agent 调用时递增 `hit_count` 并追加 `used_on`（UI 翻看不加）；发现置为 `Confirmed` 或复测 `reproduced` 时按三件套强校验自动回填且 `ON CONFLICT(code) DO UPDATE` 保留已有 `hit_count`。
- **Desktop 左右双栏 UI（`apps/handler-desktop/src/components/TacticalKbView.tsx`）**：
  - 顶栏实时统计角标（`总 N · 已验证 M · 累计复用 K · 负面 F`）+ 导入/导出/外部知识库/新建条目；左侧多维筛选与三档分组卡片；右侧未选中时展示 4 KPI 概览 + 三重钩子/回填说明 + 外部知识库管理区，选中时展示在线 CRUD 编辑面板。

### M3. ARTEX 四大核心优势移植与自身安全加固
- **`:6521` 统一出站代理、ScopeGuard 与 Traffic Replay（`crates/handler-gateway/src/egress_proxy.rs`）**：
  - 默认生成代理与 CA 环境变量接管 `code_mode`、`run_shell`、外部 CLI 与浏览器流量；透传 `orig_ip:dst_port` 同时保留虚拟主机 `Host` 头；越界请求硬拦截返回 `403 X-Handler-Scope-Blocked`；提供单任务/全局 `compat-path` 开关并写入审计日志；支持 `replay_exchange` 修改 Header/Body 重放并生成结构化行级 Diff。
- **确定性协议探测原语（`crates/handler-core/src/artex_probes.rs`）**：
  - `probe_body_contract_with`：自动执行字段删除、JSON 类型变异与随机金丝雀对照，确定性标注 `REQUIRED` / `NOT_REQUIRED` / `TYPE_VALIDATED` / `RECOGNIZED` / `IGNORED`。
  - `evaluate_timing_samples` / `verify_timing_http`：交错采样计算中位数与 MAD，按 `detectable_delay_ms = max(3 * 1.4826 * MAD_b, 400 ms)` 区分 `CONFIRMED` 与高抖动 `NOISY`（零假阳性）。
- **Shell AST `argv` 审批、Turbo 模式、敏感目标红线与间接注入防护（`crates/handler-core/src/artex_guard.rs`）**：
  - AST 级简单命令 `argv` 解析，精准放行白名单前缀（如 `["git", "status"]`），硬拦截管道、重定向、命令替换、子 Shell、复合连接符与包装器变体绕过。
  - Turbo 模式在授权 Scope 子集内放行安全只读探测，对跨 Scope 及持久化修改（`.ssh/authorized_keys`、crontab、MCP/Skill/Agent 目录）强制人工审批。
  - 敏感目标红线默认拦截 `.gov` / `.mil` / `.gov.cn` / `.edu` / `.edu.cn`，需 3 重确认步骤 + 授权单号方可单项目放行。
  - `sanitize_external_html_cfi`（应对 `CVE-2026-151911`）：剥离 HTML 注释、`<script>`/`<style>` 及 `display:none`/`visibility:hidden`/`aria-hidden` 隐藏节点，包裹带随机 `nonce` 的 `<untrusted_external_data>` 边界。
- **Coverage Epochs 收敛与 ScopeSentry 规范化（`crates/handler-core/src/artex_coverage.rs`）**：
  - 严格限制最多 4 轮 Coverage Epochs，杜绝无限爬测死循环，明确区分 `blocked_missing_auth` 与 `untested_at_finish`。

### M4. Orca 级终端五态同步引擎
- **`crates/handler-core/src/orca_sync.rs`**：
  - `AgentPaneState` 五态互斥语义（`working` / `waiting_input` / `done` / `failed` / `idle`），杜绝状态色标混淆与静默误判 `done`。
  - 双源融合（Hook/Gateway 权威事件 + 无 Hook CLI 的 PTY 输出/PGID 检测），配合 5s `reap_stale_panes` 原子清理幽灵行与 `snapshot()` 即时水合。

### M5. 多主机攻击链账本、并发热伸缩与 `.tar.zst` 备份恢复
- **`crates/handler-core/src/pivot_ledger.rs`**：
  - `HostPivotLedger` 记录多主机拓扑、凭据与隧道，支持 `shortest_reach_path` 最短跳板路径计算。
  - `ConcurrencyController` 支持运行中 `worker_count` 在 `0`（暂停派发）或 `1–50` 间热伸缩并优雅 Drain。
  - `create_project_backup_zst` / `restore_project_backup_zst` 提供 zstd 压缩与逐文件 + 清单 SHA-256 校验的一键项目备份与恢复。

### M6. 智能体管理与自定义中心（左侧「武器库」前置入口）
- **13 个系统内置智能体与 Overlay 覆写（`crates/handler-core/src/agents_registry.rs`）**：
  - 内置 7 个核心编排/裁决角色（`mainagent`、`goals`、`planner`、`worker`、`judge`、`reviewer`、`auto`）+ 6 个专项预设子智能体（`pentest`、`recon`、`web_auditor`、`pwn_reverse`、`reporter`、`retester`）。
  - 内置项禁止删除，修改以 Overlay 写入 `<HANDLER_HOME>/agents/overrides/<slug>.toml` 并递增版本，支持变量渲染预览与一键恢复 `v1 built-in default`；自定义智能体落盘至 `<HANDLER_HOME>/agents/custom/<slug>.toml`。
- **Desktop 智能体中心 UI（`AgentsCenterView.tsx`、`agents/AgentDetailDrawer.tsx`、`agents/CreateAgentModal.tsx`）**：
  - 在 `Sidebar.tsx` 的「武器库」正上方新增 `智能体（内置 / 自定义）` 顶层入口；右侧 5-Tab 抽屉支持 `配置与提示词` / `收尾提示词` / `MCP` / 可搜索多选 `预载技能` / `工具`，新建弹窗同步内嵌 MCP 与 `预载技能` 选择器。

### M7. ARTEX 级渗透 / SRC 模式工作台与纯净态势图
- **顶栏清理与双模式分流（`TitleBar.tsx`、`Sidebar.tsx`、`App.tsx`）**：
  - 彻底移除主窗口顶部标题栏右侧的全局 `态势图` 按钮。
  - 渗透/SRC 项目（`project_mode in ["src", "pentest"]`）在左侧「项目任务」上方新增 **`测试项目`** 导航组（`控制台` / `任务` / `发现` / `资产` / `态势图`）并默认进入控制台 Dashboard；CTF 项目保持原有解题视图不受影响。
- **单源数据模型与企业 ScopeParser（`crates/handler-core/src/scope_parser.rs`、`crates/handler-store/src/pentest_store.rs`）**：
  - `parse_company_scope_lines` 自动识别 `domain` / `ip` / `cidr` / `icp` / `keyword`；前 4 类自动认领匹配资产并同步写入 `:6521` ScopeGuard，企业关键词严格仅作 Agent 提示绝不自动归属资产。
- **五大子视图（`PentestWorkbenchView.tsx`、`PureSituationGraph.tsx`）**：
  - `控制台`：5 枚 KPI（活跃任务/确认发现/资产节点/流量交互/Token 用量）+ Token/缓存命中率趋势 + 活动流/发现双栏 + 资产分布/`:6521` 状态码/系统状态三栏。
  - `任务`：当前/已归档切换、星标置顶、C/H/M/L 发现统计与直连 M5 的 `并发设置` 滑块。
  - `发现`：8 枚统计卡、流量证据计数徽章、点击资产直达态势图定位、`Retest` / `Deepen` / 状态切换自动触发 M2 知识库回填。
  - `资产`：7 类分 Tab（企业/根域名/IP/子域名/应用/服务/接口）+ `新增企业` 弹窗与认领回执。
  - `态势图`：**无左右侧边框**纯净全画布交互力导向图，仅保留左上角悬浮图例（`In scope N · Tested M` + 刷新按钮 + 7 类节点色标 + 3 种覆盖态色标 + 簇折叠提示）。

### M8. CLI 与 Desktop 单配置文件共享与 100% 功能等价
- **统一 RPC 控制面（`crates/handler-server/src/v080_rpc.rs`、`crates/handler-server/src/lib.rs`、`apps/handler-desktop/src-tauri/src/lib.rs`、`apps/handler-desktop/src/api/v080Rpc.ts`）**：
  - CLI 与 Desktop 共享同一份 `<HANDLER_HOME>/config.toml` 与 `<HANDLER_HOME>/handler.db`，通过 `V080ControlPlane` 暴露统一的 `config/*`、`proxy/*`、`kb/*`、`agent/*`、`pentest/*`、`guard/*`、`concurrency/*`、`terminal/*` 方法簇。
- **CLI 1:1 映射命令（`crates/handler-cli/src/v080_cmd.rs`、`crates/handler-cli/src/main.rs`）**：
  - 新增 `handler config`、`handler proxy`、`handler kb`（含 `kb ext`）、`handler agent`、`handler project`、`handler company`、`handler finding`、`handler guard`、`handler concurrency` 子命令，与 Desktop 行为和落盘结果 100% 等价。

---

## 二、版本标签统一与本地 Release 部署

- 全仓 53 个活跃源码、配置、前端组件、提示词、Dockerfile 与打包/安装脚本（含 `Cargo.toml`、`tauri.conf.json`、`package.json`、`README.md`、`CHANGELOG.md`、`scripts/install_local.ps1` 等）版本号与状态标签全部统一更新至 `v0.8.0` / `0.8.0`。
- 执行 `scripts/install_local.ps1` 完成 `handler-cli`、`handler-server`、Desktop React/Vite 产物与 Tauri v2 `Handler.exe` 全量 Release 构建并部署至 `<LOCALAPPDATA>/Handler`，同步验证：
  - `handler-cli --version` 输出 `handler 0.8.0`
  - `handler-cli agent list` 返回 13 个内置智能体
  - `handler-cli kb stats` 显示 120 条内置条目（`ammo: 40` / `playbook: 80` / `verified: 40`）
  - `skills/artex/` 全部 23 项技能与 `kb/artex-taxonomy/` 4 份官方数据完整到位

---

## 三、自动化验收测试矩阵（`T69–T92`）

测试文件：`crates/handler-bench/tests/regression_t69_t92.rs` 与 `crates/handler-kb/tests/kb_v080.rs`

| 套件 / 检查项 | 覆盖范围 | 结果 |
| :--- | :--- | :--- |
| `t69_t70_hygiene_script_and_path_redactor` | M1 卫生门禁脚本与 `PathRedactor` 脱敏 | PASS |
| `t71_t72_t73_t74_kb_three_tiers_external_hooks_and_artex_skills` | M2 三档 FTS5/BM25、外部 KB 增删同步、Agent 三重钩子与回填保 `hit_count`、23 项 ARTEX 技能扫描 | PASS |
| `t75_t76_t77_egress_proxy_scope_guard_compat_and_replay` | M3 `:6521` 出站代理、`origIP:dstPort` 保留、`403 X-Handler-Scope-Blocked`、compat-path 审计、Traffic Replay Diff | PASS |
| `t78_t79_t80_t81_t82_t83_probes_ast_guard_coverage_and_cfi` | M3 `probe_body_contract`、`verify_timing`（真延迟 vs 高抖动 `NOISY`）、AST `argv` 防 6 类绕过、Turbo + 敏感红线 3 重确认、Coverage Epochs 4 轮收敛、`CVE-2026-151911` HTML 隐藏指令净化 | PASS |
| `t84_t85_t86_t87_t88_t89_t90_t91_t92_orca_pivot_agents_pentest_and_parity` | M4 Orca 五态 + 5s Reaper、M5 多主机跳板/并发热伸缩/`.tar.zst` 备份恢复、M6 13 内置智能体 Overlay/回滚/自定义、M7 移除顶栏态势图/`新增企业` ScopeParser/纯净态势图与 Retest 回填、M8 单 `config.toml` CLI×Desktop 100% 等价 | PASS |
| `regression_t51_t68` | v0.7.2 基线全套回归（18/18） | PASS |
| `scripts/hygiene_check.py` | 全仓零本机路径、主机名、明文凭据扫描 | PASS |
| `npm run build` & `cargo build --release --features custom-protocol` | Desktop 前端与 Tauri v2 桌面端 Release 构建 | PASS |
