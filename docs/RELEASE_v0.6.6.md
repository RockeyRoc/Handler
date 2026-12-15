# Handler v0.6.6 完整更新与架构交付总结

- **发布版本**：`v0.6.6`
- **发布日期**：`2026-12-14`
- **基线版本**：`v0.6.5`（Commit `28ad61c`）
- **版本主题**：**实战提效、防污染取证闭环、轻量化子智能体调度、全格式文档解析与 ClawsGO 级桌面体验重构**

---

## 一、核心架构与底层能力升级

### 1. 统一内置 Rust `memory-mcp`（`builtin://memory`）与三段宽松混合检索
- **废除外部 npx 依赖**：内置原生 Rust `MemoryMcpServer`（作为第 5 个默认内置 MCP 服务自动注册），启动时自动迁移旧版 `npx @modelcontextprotocol/server-memory` 配置，零 Node/npm 外部故障点。
- **完整工具面与别名兼容**：暴露 `memory_search`、`memory_upsert_entity`、`memory_link_relation`、`memory_read_graph`（并兼容 `search_nodes`、`create_entities`、`create_relations`、`read_graph`、`memory_write`、`memory_link`）。
- **三段宽松混合检索引擎**（`crates/handler-brain/src/shared_memory.rs`）：
  1. **Stage 1（分词与清洗）**：中英文实体词 + 技术 Token + CJK 2-gram 提取，过滤停用词并保持带下划线标识符完整。
  2. **Stage 2（宽召回 + 融合）**：FTS5 严格 `AND` → 宽松 `OR` BM25 降级 + 词法重叠得分 + 可选 `/v1/embeddings` RRF（`k=60`）。
  3. **Stage 3（图谱扩散 + 离线兜底）**：1–2 跳 `[[slug]]` 知识图谱扩散；空库或零命中时自动降级检索离线知识库（`kb-mcp`），杜绝静默返回空数组 `[]`。
- **A-MEM 战果自动回写**：仅当发现经 JEV 裁决为 `Confirmed` 且绑定非空磁盘 `evidence_path` 时，才异步沉淀至长期共享记忆，彻底杜绝未核验猜测污染记忆库。

### 2. 目标健康度背压（`TargetBackpressureController`）与温和护栏
- **按源 30 秒滑动窗口健康监控**（`crates/handler-swarm/src/orchestrator.rs`）：跟踪每个目标 origin 的 `Healthy` / `Throttled` / `CircuitOpen` 状态。连续出现 `>=2` 次 `502/503/429` 或 `>=3` 次超时自动将活跃扫描上限降为 `1`；当 `502/503` 比例 `>=50%` 时触发 `TARGET_OVERLOADED_BACKOFF` 并执行 `500ms–2000ms` 退避，保护脆弱靶机不被并发打崩。
- **克制并发封顶**：收敛各模式默认活跃并发上限——`Solo = 0`、`MasterWorker = 3`（内置专精专家）、`Cluster = 5`（上限 `8`，含外部 CLI）。
- **温和效率护栏**（`EfficiencyGuardState::evaluate_turn_v066`）：取消容易误杀深挖任务的 L3 强制封口，改为全程最多 2 次非阻断温和建议，并对「已有子智能体运行」「靶标过载退避」「单攻击面深度钻研」3 类场景静默豁免。

### 3. 9 大非 Kali 一等 MCP 工具提权与 5 源实时 `cve-mcp` 联邦
- **跨服一等工具提权**：将 `cyberchef_magic`、`cyberchef_bake`、`cve_search_latest`、`cve_enrich`、`kb_search`、`memory_search`、`osint_recon`、`aig_audit`、`semgrep_scan` 提升为一等直调工具，减少绕弯与重复造 Python 轮子；统一归一化前后端 `kali-mcp` 徽章展示，并加入零 LLM 运行时特征提示（`inject_runtime_feature_hints`）。
- **5 源实时 CVE 联邦**（`crates/handler-mcp/src/cve_server.rs`）：新增 `cve_search_latest` 并升级 `cve_enrich`，并行联邦查询 **MITRE `cvelistV5`**、**OSV.dev**、**GitHub Advisory (GHSA)**、**CISA KEV + FIRST EPSS** 与 **NVD 2.0**，采用 15 分钟短 TTL 缓存，显著提升新公开漏洞覆盖率与实效性。

### 4. `CapabilitySanitizer`、四态互斥计数与 JEV 前后双锁校准
- **确定性能力清洗**（`crates/handler-core/src/trust.rs`）：废除宽松正则凭据刮取，全面接入 `CapabilitySanitizer` 拦截路径噪音、代码片段、中文标点、重复分隔符与猜测凭证，同时规范化端点去重键。
- **四态互斥可信度恒等式**：前后端严格统一 `Total == 已核验 (Confirmed) + 待复核 (Verify) + 已过期 (Stale) + 原始线索 (Raw)`，在 `RightDrawer.tsx` 提供可点击筛选标签；`Raw` 草稿折叠展示且禁止进入动机图与 JEV 队列。
- **JEV 前置防注入 + 后置原文硬核验双锁**（`crates/handler-judge/`）：
  - **前置锁**：使用 `<untrusted_target_artifact sha256="...">` 隔离不可信靶标响应并转义闭合标签，防止间接提示词注入操控裁决。
  - **后置锁**：Rust 确定性逐字核验 `evidence_quotes`，伪造或错位摘录触发 `JevHallucinationRejected` 自动降级为 `NeedsVerify`。
- **修复 JEV 对真实 RCE / 文件读取实证误判 `REJECTED (0%)`**：
  - `HardGateValidator`（`hard_gate.rs`）在确认非空磁盘证据 + `exit_code == 0` 且排除代码回显/异常栈噪声后，新增确定性识别 POSIX `uid=... gid=...`（如 `uid=0(root) gid=0(root)`）、`/etc/passwd`（`root:x:0:0:`）及 Windows `NT AUTHORITY\SYSTEM` 直接实证，直接稳健 `Confirmed`（置信度 `0.96`）。
  - 重写 `prompts/online_llm_judge.md` 与 `prompts/offline_jev.md` 为**双轨判别标准**：直接决定性实证优先 `confirm`（不再因 `report_capability` 未附完整 curl 或 HTTP 基线对照而误杀）；缺少基线或待补证统一返 `probe_again`，`reject` 仅限被证伪或纯噪声，彻底避免误触发 Gatyusha 级联把有效子节点标成 `STALE`。
  - `agent.rs` 在 `report_capability` / `report_finding` 调 JEV 时透传 `label + detail` 完整上下文，并将真实校准置信度写入图谱节点。

### 5. 48 项技能包升级、完整商店安装与轻量化 KV-Cache 友好 `SkillRouter`
- **48 项内置技能包工业化升级**：15 个核心高频技能补齐完整资产结构（`agents/trigger.yaml`、`assets/{icon.svg, payloads.json, patterns.json}`、`references/{workflow.md, bypass-matrix.md, verification-rules.md, resource-manifest.json}`、`scripts/{probe_check.py, verify_evidence.py, render_finding.py}`），其余 33 项补齐 `agents/trigger.yaml` 与 `references/resource-manifest.json`。
- **商店完整目录下载与规范化**（`state/arsenal.rs`、`crates/handler-core/src/skills.rs`）：支持通过 GitHub Trees API 递归拉取第三方多文件技能包至 `~/.handler/skills/installed/<slug>/`，自动运行 `SkillBundleNormalizer`（生成 `.handler/resource-manifest.json`、`.handler/auto-trigger.yaml`、WSL 路径映射与缺链/依赖检测）及 A.I.G 意图一致性审计。
- **轻量化低 Token `SkillRouter` 与子智能体系统提示词**：
  - 参考 ClawsGO 范式，将子智能体派发契约（何时立刻并行委托、专精角色表、默认 `fork_turns="none"` + 3 行精炼简报、空闲专家 `followup_task` 复用、`wait_agent` 汇总与 `interrupt_agent` 过载熔断）直接写入静态 Layer-1 系统提示词（`prompts/master_system.md`、`coordinator.md`、`cluster_orchestrator.md`、`solo_operator.md`）。
  - 提高 `SkillRouter` 触发门槛，收紧 `ctf-fast-triage` 触发词（杜绝普通 SRC/渗透项目误激活），每轮默认最多自动激活 1 个技能（显式 `/slug` 除外），仅在 `iter == 0` 或新指纹到达时扫描。
  - `render_activation_card()` 压缩为 2 行渐进式指针（Token 体积下降 ~70%），且 `iter > 0` 采用尾部追加而非头部插入，**100% 保护 LLM Prompt KV Cache 不被击穿**。

### 6. 全格式富文档读取（PDF / DOCX / XLSX / PPTX / ODT / DOC / RTF）
- 新增 `apps/handler-desktop/src-tauri/src/doc_reader.rs`，同时接入 Agent 的 `read_file` 工具与工作区文件预览（`read_evidence_file`）：
  - **`.pdf`**：原生/WSL `pdftotext` 优先，自动回退 Python `pypdf`/`fitz`/`pdfplumber`/`pdfminer` 与纯 Rust 文本流兜底，完美支持中文规范文档与表格。
  - **`.docx` / `.xlsx` / `.pptx` / `.odt` / `.ods` / `.odp`**：基于 Python 标准库 `zipfile + xml` 零依赖提取段落、表格行与幻灯片内容（Windows 静默无黑窗）。
  - **`.doc` / `.rtf` / UTF-16 BOM / GB18030 中文文本**：自动识别编码并输出洁净 UTF-8，不再出现乱码或二进制报错。

---

## 二、桌面端体验重构与关键缺陷修复

### 1. ClawsGO 风格非对称 Bento 首页与扁平哑光矢量插画
- 重构 `WelcomeView.tsx` 为非对称两列三支柱 Bento 布局（`sm:grid-cols-[1.22fr_1fr] sm:grid-rows-2`）：
  - 左侧通高主卡：**实战 `SCENARIOS`**（扁平哑光单色细线风格 **Hacker Glider 滑翔机** 矢量插画，与右侧两卡风格完全统一）；
  - 右上卡片：**指南 `GUIDES`**（暖金哑光罗盘线稿 + 3 大架构交互式指南）；
  - 右下卡片：**接力 `HANDOFF`**（冷蓝归档盒-终端线稿，支持本地文件夹接力、SSH 远程服务器接力与 Git 仓库审计接力）。
- 重绘 `PracticeGalleryView.tsx` 6 大攻防实战场景的矢量主图，提升视觉表现力与专业度。

### 2. 对话一致性、跨项目状态隔离与 SSH 主机即时同步
- **修复多轮对话重复/错位与乐观气泡消失**（`App.tsx`、`TaskWorkbenchView.tsx`、`state/mod.rs`）：
  - `LiveRunStreamState` 记录 `basePersistedCount`，`displayedChatMessages` 改为仅对本轮新增持久化消息执行 1 对 1 匹配，重复发送相同指令（如连续发送 `"继续找到flag"`）不再吞掉当前轮用户气泡。
  - 前端 `launchingRunIdsRef` + 后端 `active_cancels` 同 `run_id` 硬互斥锁，防止并发双发导致消息交错。
  - 中途实时补充消息标记 `model_used = "user_injection"`，不再错误堆叠在主回复上方。
- **修复跨项目状态泄漏（未知 CTF URL / 旧目标 / 旧上下文环残留）**（`App.tsx`、`Composer.tsx`、`ProjectOverview.tsx`）：
  - 切换进入项目首页、下拉切换工作区或接力本地文件夹时，强制清空 `selectedRunId`、`graph`、`chatMessages`、`contextUsage`、`target`、`goal`；`refreshWorkspaceData(wsPath, null)` 不再误回填旧任务。
  - 项目首页移除「动机图」按钮，并在非对话视图隐藏输入框上下文进度环（`showContextRing={surface === "task"}`）。
- **修复删除远程服务器需重启才生效 & 统一 SSH 弹窗**（`AddSshHostModal.tsx`、`HostsView.tsx`、`HandoffView.tsx`、`App.tsx`）：
  - 抽离共享 `AddSshHostModal.tsx`，主机页与接力页的「添加 SSH 远程服务器」弹窗 100% 像素一致。
  - 主机增删改及默认主机变更后立即触发 `refreshBootstrap()`，输入框主机选项标签秒级同步并在当前选中主机被删时自动回退。

### 3. 文件夹导航、文件上传、独立任务安全清理与 60fps 零抖动拖拽
- **项目文件上传升级**（`ProjectOverview.tsx`、`RightDrawer.tsx`）：文件区「上传文件」图标直接打开系统文件选择器，支持多选上传 PDF/DOCX/压缩包等至 `uploads/` 并自动展开刷新。
- **优化项目卡片导航逻辑**（`Sidebar.tsx`）：在任务详情页点击左侧栏顶部当前项目卡片返回**项目首页**；仅当已在项目首页（`surface === "project"`）时再次点击才打开「项目设置」。
- **独立任务目录安全清理**（`state/mod.rs`）：删除独立任务前先中断进程并关闭 SQLite 句柄，经规范路径校验后彻底清理托管独立任务目录，同时 100% 保护用户自定义项目根目录。
- **彻底消除侧边栏与右侧抽屉拖拽抖动 + 字体质感精修**（`Sidebar.tsx`、`RightDrawer.tsx`、`App.tsx`、`TaskWorkbenchView.tsx`、`index.css`）：
  - 将左右可调面板由 `<motion.aside animate={{ width }}>` 改为原生 `<aside>`，拖拽态交由 `requestAnimationFrame` 直接写 DOM 并暂停 `ResizeObserver` 与相邻区域 `pointer-events`，实现 60fps 零抖动跟手缩放。
  - 参考 ClawsGO 校准中英文无衬线/等宽字体栈、深色中性层次与 14px 对话排版；统一标题栏与全端版本标签为 `v0.6.6`。

---

## 三、测试与基准验收结果

- **Rust Workspace 全量测试**：12 个核心 Crate 全部通过，0 失败。
- **回归验收门禁（`handler-bench`）**：`T01`–`T11`（11/11 PASS）+ `T12`–`T16`（5/5 PASS）+ 5 项离线微基准全部达标（详见 [BENCHMARK_v0.6.6.md](BENCHMARK_v0.6.6.md)）。
- **Judge 裁决器测试（`handler-judge`）**：9/9 PASS。
- **Desktop Tauri 后端测试**：`31 passed, 0 failed`（含独立任务目录安全清理 `v066_t16`、中途插入与取消保护、16 分支并发编排等）。
- **前端类型检查与生产构建**：`tsc --noEmit && vite build` 零错误通过。
- **本地 Windows Release 部署校验**：`Handler.exe`（`0.6.6`）与 `handler-cli.exe`（`handler 0.6.6`）均已验证并实机运行通过。
