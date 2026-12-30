---
name: skillopt
title: SkillOpt 技能提炼与迭代优化
category: general-ops
stages:
  - verification
  - reporting
triggers:
  - skillopt
  - distill
  - skill
  - optimize
  - 提炼技能
summary: 从已验证的评估对话与关键证据检查点中提炼可复用的标准化 SKILL.md，或对现有技能执行增量优化与去冗余精炼。
offline_ready: true
requires_bins: []
author: Handler Official
license: Apache-2.0
version: "0.9.11"
os_support:
  - windows
  - wsl
  - linux
  - macos
examples:
  - "使用 /skillopt 将当前会话中已验证的关键复现步骤提炼为一个标准 SKILL.md"
  - "使用 /skillopt 审查并精炼目标技能的触发条件与验证门禁"
---

# SkillOpt — 技能提炼与迭代优化指南

## 适用场景
当本轮安全评估、代码审计或排障会话沉淀出**经过真实证据验证**的可复用方法论、检测流程或修复校验步骤时，调用 `/skillopt` 将其标准化为可复用的 `SKILL.md` 技能包，或对已有技能进行静默增量优化。

## 执行步骤

### 1. 盘点本轮已核验检查点
- 仅采集本会话中**实际执行且有确定输出/证据支撑**的步骤，严禁将未验证假设、失败死胡同或临时路径写入技能。
- 剥离所有靶标特定信息：真实域名、私有 IP、Cookie、Bearer Token、API Key、本地用户名路径，统一替换为占位符（如 `https://target.example.test`、`<TOKEN>`）。

### 2. 检索现有技能避免重复
- 调用 `find_skill(query="<领域关键词>")` 检查是否已有相近技能：
  - 若已有相近技能：调用 `load_skill(slug="<existing>")` 阅读其内容，以最小增量补丁方式修订，避免重复创建碎片技能。
  - 若属于全新领域流程：在用户技能目录 `~/.handler/skills/installed/<slug>/SKILL.md` 生成新技能。

### 3. 编写高质量 `SKILL.md`
生成的 `SKILL.md` 必须包含标准 YAML Frontmatter 与结构化正文：
```yaml
---
name: <kebab-case-slug>
title: <简洁中文/双语标题>
category: <web-api | recon | pwn-re | crypto | ai-security | general-ops>
triggers: [keyword1, keyword2]
summary: <一句话说明适用场景与验证标准>
offline_ready: true
requires_bins: []
license: Apache-2.0
---
```
正文按以下结构组织（总长度控制在 1.5–4 KiB，保持高信息密度）：
1. **适用前提与前置校验**：输入条件、依赖工具与范围红线检查。
2. **标准执行流水线**：分步骤的确定性探测/差分验证/分析流程。
3. **误报排除与裁决门禁**：明确的真阳性判定标准与证据留存路径。
4. **修复与回归校验建议**：可验证的防御与复测方法。

### 4. 校验与登记
- 确认写入后的 `SKILL.md` YAML frontmatter 语法合法、无敏感信息残留。
- 向操作员回报新生成或更新的技能路径、`/<slug>` 调用方式及精炼要点摘要。
