---
name: src-report-composer
title: "SRC 标准漏洞报告编排（漏洞盒子 / BILISRC 表单 100% 对齐）"
category: src-audit
stages: [reporting, verification]
triggers: [src, report, writeup, butian, bilisrc, vulbox, hackerone, poc, 漏洞报告, 提交报告, 漏洞盒子]
summary: "从资产母图节点、JEV Confirmed 证据链与 policy.json 自动生成 100% 对齐漏洞盒子/BILISRC 表单字段的标准 SRC 报告（含简述零 URL/Payload 硬校验与分字段一键复制块）。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.8"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /src-report-composer 基于已通过 JEV 核验的漏洞生成 BILISRC/漏洞盒子 标准报告至 reports/"
---

# SRC 标准漏洞报告编排 (`src-report-composer`)

## 技能目标
严守「零薛定谔证据主义」，仅基于 JEV `Confirmed` 证据与 `policy.json` 生成 100% 对齐**漏洞盒子 / BILISRC** 提交表单的合规 Markdown 报告与分字段纯文本复制块。

## 表单字段 100% 映射规范
1. **项目名称**：直接读取 `<project_root>/policy.json` 中的 `program_name`（无策略文件时取项目名）。
2. **漏洞标题**：强制 `厂商-功能点-漏洞类型` 三段式（如 `哔哩哔哩-头像上传接口-水平越权漏洞`），禁止拼接 `run_id` 或随机哈希。
3. **漏洞域名**：归一化准确子域名（如 `api.bilibili.com`，不含协议头与路径）。
4. **漏洞类型（标准二级联动映射表）**：
   - `Web漏洞`：`文件包含` · `任意文件操作` · `上传漏洞` · `URL重定向` · `XXE` · `SSRF` · `SQL注入` · `XSS` · `逻辑漏洞` · `越权访问` · `命令执行` · `信息泄露` · `未授权访问` · `CSRF` · `反序列化`
   - `移动客户端漏洞`：`Android客户端漏洞` · `iOS客户端漏洞` · `小程序漏洞`
   - `智能硬件`：`固件逆向/提取` · `硬件接口未授权` · `通信协议漏洞`
   - `PC客户端漏洞`：`本地提权` · `DLL劫持` · `内存破坏/RCE`
   - `其他`：`供应链/第三方组件` · `弱口令` · `配置安全`
5. **漏洞等级 + 条款依据**：引用 JEV 结合 `policy.json`（`business_tiers` + `severity_rubric`）判定的最终等级（`严重 / 高危 / 中危 / 低危`）与命中条款原文；若命中 `ignore` 条款则阻断报告生成。
6. **漏洞简述（硬规则约束）**：仅概述漏洞成因与业务危害，**严禁出现任何 URL、域名、路径或利用 Payload**（由 `scripts/audit_helper.py` 与 Rust 校验器双重合规拦截）。
7. **复现步骤**：按 `1 / 2 / 3` 编号输出，必须包含：
   - **功能导航路径**（如 `设置 --> 个人信息 --> 头像`）；
   - **脱敏后的完整 HTTP 请求/响应数据包**（Cookie / Authorization / 手机号 / Token 脱敏）；
   - **证据 SHA-256 校验码**与 `artifacts/` 路径。
8. **修复建议**：面向研发给出**根因定位** + **可直接参考的修复代码/伪代码**。

## 标准执行流程
1. **核验过滤**：仅读取 `asset_anchors` 中 `relation = vuln_confirmed` 且具备有效 `evidence_sha256` 的条目，核对 `policy.json` 非 `Ignore`。
2. **脱敏与简述校验**：调用 `python3 scripts/audit_helper.py <finding.json>` 自动映射二级漏洞类型、脱敏 HTTP 包，并对「漏洞简述」执行零 URL / 零 Payload 确定性正则校验。
3. **报告落盘**：写入 `<project_root>/reports/<slug>_src_report.md`（附各表单字段一键复制块），同步记录关联资产与证据索引。
