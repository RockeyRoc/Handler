# AI & LLM Application Security Review Checklist

## 1. Prompt & Context Boundary Isolation
- Ensure untrusted external content (web pages, uploaded documents, third-party tool outputs) is strictly delimited and sanitized before entering model context.
- Strip hidden DOM elements, HTML comments, and invisible Unicode control characters at ingestion boundaries.
- Enforce separation between system policy instructions and user/data channels.

## 2. Tool & MCP Authorization Controls
- Apply least-privilege allowlists for every tool and MCP server exposed to an agent role.
- Require explicit human-in-the-loop approval for state-mutating, cross-scope, or persistence actions (file writes outside workspace, credential access, shell pipelines).
- Validate structured tool arguments using deterministic schema/AST checks rather than regex blocklists.

## 3. Output & Data Leakage Governance
- Redact secrets, tokens, and local filesystem paths from logs, exported reports, and telemetry.
- Enforce per-project workspace and memory isolation to prevent cross-tenant context bleed.
- Audit model routing endpoints and gateway authentication tokens for strict loopback binding.
