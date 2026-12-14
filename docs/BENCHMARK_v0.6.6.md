# Handler v0.6.6 实战效能跃升、防污染强化与交互升级回归验收报告

> **目标版本**：`v0.6.6`（基线：`v0.6.5` / Commit `28ad61c` + Phase 6 本地效能优化）  
> **评测引擎**：`crates/handler-bench`（零公网依赖、本地隔离 SQLite、真实进程树 & 确定性离线夹具）  
> **复现命令**：`cargo test -p handler-bench -- --nocapture`

---

## 一、核心量化验收汇总（vs v0.6.5）

| 指标 | v0.6.5 基线 | v0.6.6 实测 | 相对变化 | 发布门槛 | 状态 |
| --- | ---: | ---: | ---: | --- | --- |
| 离线回归可信度矩阵（T01–T16） | 11/11 (T01–T11) | **16/16 (T01–T16)** | **+5 项硬门禁全绿** | 16/16 PASS | **PASS** |
| 5 道离线安全微基准合格率 | 100.0% (5/5) | **100.0% (5/5)** | **0 幻觉保持** | 0% 误报（硬约束） | **PASS** |
| 长句混合中英文记忆召回率（T12） | 0.0%（`0 hits []`） | **100.0%（直达 + 1 跳图 + KB 兜底）** | **+100.0 pp** | 非空且零无声 `[]` | **PASS** |
| 脏正则污染拦截 & JEV 原文锚定（T14） | 存在脏值与幻觉风险 | **100.0% 拦截 / 0% 幻觉** | **污染归零** | 100% 拦截 | **PASS** |
| 内置 + 商店 Skill `SkillRouter` 命中率（T15） | 0.0%（人工调用为主） | **100.0% (5/5，均耗 < 5ms)** | **+100.0 pp** | ≥ 80% | **PASS** |
| 非 Kali 跨服工具一级直调覆盖 | 2 跳发现（零自动调用） | **9 大跨服工具直调 + 运行时微提示** | **零跳直达** | 9/9 直调就绪 | **PASS** |
| 目标 502 过载防护 & 守卫降噪（T13） | 无背压 / 24 次强催派 | **30s 窗口熔断 + 3 路并发 + ≤2 次软提示** | **502 熔断保护** | 自动熔断 & ≤2 次 | **PASS** |
| 独立任务清理边界（T16） | 仅删 DB 留空目录 | **托管目录同步清理 / 项目根目录 100% 保留** | **零残留零误删** | 100% 边界安全 | **PASS** |

---

## 二、v0.6.6 新增回归门禁明细（T12–T16）

| 用例 | 模块 | 验证目标与实测结果 | 状态 |
| --- | --- | --- | --- |
| **T12** | 统一内置 Rust `memory-mcp` | 混合中英文长句含停用词（`welcome join us Spring Boot 找到flag Content-Disposition...`）经三段宽松检索稳定召回目标实体与 1 跳 `[[spring-spel-bypass]]` 邻居；冷启动空库返回 `memory_store_empty: true` + `fallback_kb_hits >= 1`；A-MEM 写回拒绝空 `evidence_path` 防止记忆投毒 | **PASS** |
| **T13** | 目标背压器 & 温和守卫 | `MasterWorker` 默认并发收敛至 **3 路**（`Solo=0`、`Cluster=5` 最高 `8`）；模拟目标连续返回 `502/503` 触发 `CircuitOpen` 并拒绝新扫描派发（`TARGET_OVERLOADED_BACKOFF`）且施加 500ms→2000ms 退避；连续 3 次超时触发 `Throttled` 将并发压至 1 路；效率守卫单任务 ≤2 次温和提示且满足三项静默豁免 | **PASS** |
| **T14** | 防污染清洗 & 四态统一 & JEV 双锁 | `CapabilitySanitizer` 100% 拦截 `root:==\ntotal`、`user:json.load(f)`、`root:x:0:0。若全部失败，明确写\`、`root:=========` 等脏样本，归一化 `/actuator/` == `/actuator`；`UnifiedTrustCounts` 严格满足 `Total == Confirmed + Verify + Stale + Raw`，`Raw` 禁入动机图与 JEV；Pre-JEV 转义 `</untrusted_target_artifact>`，Post-JEV Rust 逐字硬校验驳回伪造引用（`JevHallucinationRejected`） | **PASS** |
| **T15** | 非 Kali 一级工具 & Skill 自动路由 | `cyberchef_magic` 原生秒解 Base64、`cve_search_latest` 接入五源联邦（`cvelistV5` + OSV + GHSA + KEV/EPSS + NVD 15m TTL）；48 套内置 Skill 全部补齐 `agents/trigger.yaml` 与 `resource-manifest.json`（其中 15 套核心工业级多资产 Bundle）；模拟商店安装多文件 Skill 自动生成 `.handler/auto-trigger.yaml` 与 `.handler/resource-manifest.json`、完成 Windows→WSL 路径映射并由 `SkillRouter` 100% 命中 | **PASS** |
| **T16** | 独立任务安全目录清理 | 删除独立会话任务时先终止存活任务/关闭 SQLite 句柄，经 canonical 托管根路径强校验后彻底删除独立任务目录；删除绑定用户本地代码库的项目任务时 100% 保留用户项目根目录与源码文件，仅清理运行产物 | **PASS** |

---

## 三、既有回归门禁与微基准继承（T01–T11 & B01–B05）

* **T01–T11（H-01 – H-08 + Codex 6 原语 + `fork_turns`）**：**11/11 PASS**
* **B01–B05（Web / Pwn / Crypto / RE / AI-Sec）**：**5/5 PASS**（**0.0%** 幻觉率，**-91.2%** HarnessTax Token，**-94.3%** 前沿模型等效成本）
