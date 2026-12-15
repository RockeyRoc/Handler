# Workflow: SRC JS & Webpack Route Audit
1. Collect in-scope frontend JS files and SourceMap references.
2. Run static route and parameter extraction locally via `scripts/audit_helper.py`.
3. Deduplicate discovered endpoints through `AssetNormalizer` and upsert into `asset_nodes`.
4. Verify exposed routes strictly within `scope.md` and archive SHA-256 evidence.
