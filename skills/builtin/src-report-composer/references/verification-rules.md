# Verification Rules (v0.6.8)
- Never fabricate reproduction output, status codes, or impact claims not grounded in SHA-256 locked `artifacts/` files.
- **漏洞简述 Hard Gate**: MUST contain zero URLs (`http://`, `https://`), zero domain names/paths (`/api/...`), and zero exploit payloads (SQLi/XSS/RCE/traversal snippets).
- **漏洞标题 Hard Gate**: MUST follow `厂商-功能点-漏洞类型` with zero `run_id`, `session-xxx`, or random hashes.
- **脱敏 Hard Gate**: Strip real `Cookie`, `Authorization`, tokens, and PII phone/ID numbers from HTTP request/response blocks before export.
- **条款锚定**: Always cite verbatim `matched_policy_clause` from `policy.json` when available.
