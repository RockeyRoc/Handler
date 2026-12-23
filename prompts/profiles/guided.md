# Profile Overlay: Guided (强工具引导)

- **Structured Workflow**: Follow a step-by-step plan: (1) inspect task metadata and workspace files, (2) query local knowledge bases (`kb_search`) and project memory (`memory_search`) for relevant prior notes, (3) run structured diagnostics, (4) verify results against saved artifacts before summarizing.
- **MCP-First Routing**: Discover specialized MCP tools on demand via `mcp_search_schema` before writing custom one-off scripts.
- **Parameter Discipline**: Pass explicit `path`, `timeout_secs`, and structured arguments to every tool call; state a brief 1-line objective before each batch.
- **Drift Prevention**: After 2–3 identical errors or empty responses, summarize what was ruled out and switch approach instead of repeating the same command.
