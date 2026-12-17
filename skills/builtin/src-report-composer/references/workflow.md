# Workflow: SRC Report Composer (v0.6.8)
1. Query project `asset_anchors` for `relation = vuln_confirmed` with valid `evidence_sha256` and load `<project_root>/policy.json`.
2. Verify finding does not hit `policy.json.severity_rubric.ignore`; record `business_tier` (L0–L3) and verbatim `matched_policy_clause`.
3. Compose 漏洞标题 (`厂商-功能点-漏洞类型`), 漏洞域名 (normalized subdomain), and 2-level category (`一级分类 / 二级分类`).
4. Draft 漏洞简述 containing ONLY vulnerability overview and business impact — run zero-URL / zero-Payload validator before rendering.
5. Format 复现步骤 as `1 / 2 / 3` with navigation path (`A --> B --> C`), sanitized raw HTTP request/response packets, and `evidence_sha256`.
6. Provide root-cause analysis + developer-ready fix code/pseudocode and write to `<project_root>/reports/<slug>_src_report.md`.
