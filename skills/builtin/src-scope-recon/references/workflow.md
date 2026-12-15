# Workflow: SRC Scope Recon
1. Read `<project_root>/scope.md` and validate all in-scope domains and excluded paths.
2. Collect passive asset records before any active HTTP probing.
3. Deduplicate and upsert into `asset_nodes`, preserving `manual_override = 1` entries.
4. Sync `memory/global_assets.md`.
