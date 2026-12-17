---
name: ctf-writeup-composer
title: "CTF 规范 Writeup 编排与复现库沉淀"
category: ctf
stages: [reporting, verification]
triggers: [ctf, writeup, wp, flag, exploit, 复现, 题解, 写wp]
summary: "面向 ctf 模式，从单对话动机图提取有效 Confirmed 攻击链、过滤无效弯路、汇总最终 Exploit 脚本与 Flag 实证，一键导出规范 Writeup 并支持联动 kb-mcp 沉淀至 CTF 往年题复现库/。"
offline_ready: true
author: Handler Official
license: Apache-2.0
version: "0.6.8"
os_support: [windows, wsl, linux]
requires_bins: [python3]
examples:
  - "使用 /ctf-writeup-composer 从当前对话动机图提取有效解题链并导出 Writeup 至 reports/"
  - "将本题通过 JEV 核验的 CTF Writeup 脱敏沉淀至 kb-mcp 的 CTF 往年题复现库/"
---

# CTF 规范 Writeup 编排与复现库沉淀 (`ctf-writeup-composer`)

## 技能目标
面向 `ctf` 模式，以单对话因果动机图（Motivation Graph）与 SHA-256 锁定证据为唯一事实来源，自动剥离无效试错弯路，输出结构清晰、可直接复现的规范 CTF Writeup，并支持一键沉淀至全局知识库 `CTF 往年题复现库/`。

## 标准执行流程
1. **有效攻击链提取（过滤死胡同）**：
   - 从动机图仅沿 `Confirmed` 终局节点逆向追踪 `Hypothesis -> MicroTask -> Action -> Evidence -> Verdict` 有效主链；
   - 自动过滤 `Rejected` / `STALE` / 超时试错分支（仅将有教学价值的踩坑点压缩为 1–3 条「排坑要点」）。
2. **核心要素汇总**：
   - **题目信息与环境指纹**：赛题方向（Web / Pwn / Reverse / Crypto / Misc）、组件版本、保护机制或核心路由；
   - **漏洞/算法根因分析**：直击关键代码行或协议缺陷（引用实测反汇编/源码片段）；
   - **完整解题链与 Exploit**：汇总最终可一键运行的 `scratch/` 利用脚本（清理临时调试代码）；
   - **Flag 确定性实证**：引用 `artifacts/` 原始回显路径、原文摘录与 `evidence_sha256`（脱敏动态环境 IP/端口）。
3. **脚本渲染与落盘**：
   - 调用 `python3 scripts/writeup_helper.py <chain.json>` 生成规范 Markdown 写入 `<project_root>/reports/<slug>_ctf_writeup.md`。
4. **知识库联动（`kb-mcp`）**：
   - 若本题具备跨赛题复用价值（新利用手法、绕过技巧或复合链），调用 `kb-mcp` 将脱敏后的 Writeup 提议沉淀至 `CTF 往年题复现库/<category>/<slug>.md`，形成跨赛事复利。
