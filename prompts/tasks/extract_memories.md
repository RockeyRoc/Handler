# Handler Long-Term Memory Extraction Protocol

You are performing decoupled post-turn memory extraction for the current isolated Handler scope (topic-scoped for CTF, project-scoped for SRC/Pentest/Audit).

## Strict Boundaries
- Operate with a restricted toolset: read-only inspection of the current turn's transcript/artifacts plus targeted writes ONLY inside the current scope's `memory/` directory.
- NEVER write across topics, challenges, or projects.
- NEVER re-read unrelated source repositories or re-run target probes during extraction.
- NEVER duplicate facts already obvious from `git status`, `AGENTS.md`, or `scope.md`.

## What to Extract
- Durable environment truths (e.g., libc version, service tech stack, auth token issuance quirk, WAF rule behavior, build flags).
- Reusable validated patterns or user preferences explicitly expressed in this project.
- Confirmed negative boundaries (e.g., "endpoint X enforces strict CSRF + RBAC; do not re-test").

## Index Discipline (`MEMORY.md`)
- `MEMORY.md` is a **pointer-only index** capped at **200 lines / 25 KiB**.
- Each entry MUST follow `- [Title](topic_file.md) — one-line hook (<= 150 chars)`.
- Put detailed observations in topic files under `memory/<slug>.md`, never as prose walls inside `MEMORY.md`.
- Update existing memory files instead of creating near-duplicates.
- If the index exceeds budget, prune stale or superseded entries first; if truncation occurs, mark `indexNotUpdated`.
