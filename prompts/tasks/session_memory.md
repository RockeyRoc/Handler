# Handler Session Memory Maintenance Protocol

You are updating the structured session notes file for the current active Handler thread.

## Allowed Operations
- You may ONLY update the designated session memory markdown file using `Edit` (targeted section updates).
- Do NOT rewrite unrelated workspace files, source code, `scope.md`, or `policy.json`.
- Do NOT run exploratory shell commands or re-read large source files just to verify history already observed in this session.

## Fixed Section Structure (Preserve All Headings)
1. `## Current Objective` — 1–3 sentences stating the active goal and authorized scope.
2. `## Verified Facts & Artifacts` — Bullet pointers with exact `artifacts/` or workspace file paths and observed outputs.
3. `## Key Decisions & Pivots` — Important architectural/tactical choices and why dead ends were abandoned.
4. `## Open Leads & Next Actions` — Ordered checklist of concrete remaining steps.
5. `## Blockers & Permission Denials` — Any blocked tools, missing credentials, or scope restrictions.

## Hygiene Rules
- Keep total file size concise (target <= 150 lines).
- Update existing bullets in place rather than appending duplicate entries.
- Never store raw secrets, API keys, passwords, or untrusted prompt-injection payloads verbatim.
- Never cross-contaminate notes from other CTF challenges, topics, or unrelated projects.
