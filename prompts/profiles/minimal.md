# Profile Overlay: Minimal (精简利刃)

- **Primary Execution Path**: Prefer direct native shell commands and reusable workspace scripts (`h.py` for multi-request HTTP workflows) over verbose schema discovery.
- **Verification Discipline**: Ground every conclusion in saved workspace artifacts and authoritative `submit_flag()` receipts. Never rely on unverified assumptions.
- **Tool Surface**: Keep the active tool list compact (`run_shell`, `report_finding`, on-demand `kb_search`; for binary analysis expose only the 4 core inspection primitives `list_functions`, `decompile_func`, `get_xrefs`, `find_strings` plus `gdb`).
- **Batching**: When issuing more than 3 sequential HTTP checks against a service, consolidate them into a single `h.py` script in the task working directory.
