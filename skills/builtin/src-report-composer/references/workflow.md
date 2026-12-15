# Workflow: SRC Report Composer
1. Query project `asset_anchors` for `vuln_confirmed` items with valid `evidence_sha256`.
2. Sanitize sensitive credentials and PII from request/response excerpts.
3. Render standardized Markdown report into `<project_root>/reports/`.
4. Verify every cited evidence file exists and matches its SHA-256 digest.
