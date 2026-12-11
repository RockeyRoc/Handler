# Security Policy & Authorized Use Boundary

## Authorized Use Only (合法授权与免责声明)

**Handler** is designed strictly for:
- Authorized penetration testing and red-team engagements with explicit written scope;
- Capture The Flag (CTF) competitions and personal isolated lab ranges;
- Compliant Security Response Center (SRC) and defensive vulnerability verification.

Users are solely responsible for ensuring every target probed or scanned through Handler is explicitly authorized within the active Workspace `scope` and complies with applicable laws. Never use Handler against unauthorized third-party systems.

## Built-in Safety Guardrails

- **Air-Gap Egress Lock (`offline_solo`)**: Blocks outbound internet LLM/MCP/updater calls when enabled.
- **Reversible Privacy Masking (`PrivacyMasker`)**: Automatically masks private IPv4/IPv6 addresses, Cookies, Bearer/JWT tokens, PEM keys, and custom domains/terms before any outbound cloud LLM request.
- **Dangerous Host Command Guard (`handler-runner`)**: Intercepts destructive host-mount commands (`/mnt/c` wiping, unauthorized persistence, `rm -rf /`).
- **Audit Logging**: Every executed shell probe and verdict decision is recorded in `<workspace>/artifacts/audit.jsonl` and `<workspace>/graph/handler.db`.

## Reporting Vulnerabilities in Handler

If you discover a security vulnerability in Handler itself (e.g., command injection in an adapter, secret leakage in logs, or sandbox escape in path bridging):

1. **Do NOT open a public GitHub Issue** with active exploit details before triage.
2. Open a private GitHub Security Advisory on the repository or contact the maintainer directly.
3. Include a minimal reproduction, affected crate/component, and suggested remediation if available.
