---
name: find-skill
description: On-demand skill discovery and loading workflow. Use `/find-skill <query>` or `find_skill` + `load_skill` tools to locate and mount real installed Handler skills without polluting the system prompt.
category: workflow
tags: [skill, discovery, catalog, on-demand]
---

# On-Demand Skill Discovery (`/find-skill`)

Handler v0.9.1 disables automatic keyword-based skill injection so the static KV-Cache prefix stays 100% stable and context stays free of irrelevant playbooks.

## Workflow
1. **Discover**: Call `find_skill(query, category?, limit?)` with concise technical terms (for example `"sqli"`, `"ghidra"`, `"webpack"`, `"jwt"`, `"k8s"`, `"src-report"`).
2. **Inspect Compact Summaries**: Review returned `slug`, `title`, `summary`, `category`, and `requires_bins` fields before loading any full skill body.
3. **Load Only What You Need**: Call `load_skill(slug, section?)` for the 1–2 skills directly relevant to the current task. Loaded skill content enters as a standard `tool_result` without altering the system prompt prefix.
4. **Apply & Verify**: Follow the skill's deterministic verification and evidence rules; do not invent tools or binaries that are absent on the active host.

## Anti-Patterns
- Never load more than 3 unrelated skills in one turn.
- Never assume a URL path like `/api-recon` or filesystem path like `/etc/passwd` is a slash-skill invocation.
- Never claim a skill's external binary ran unless `run_shell` or MCP returned real observed output.
