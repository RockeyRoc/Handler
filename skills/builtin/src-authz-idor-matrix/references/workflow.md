# Workflow: SRC Authz & IDOR Matrix
1. Prepare controlled test accounts A and B strictly within `scope.md`.
2. Replay target endpoints across Owner(A), Peer(B), and Unauthenticated baselines.
3. Compare response status, JSON keys, and ownership markers via `scripts/audit_helper.py`.
4. Submit SHA-256 bound dual-request evidence to JEV before promoting to Master Asset Graph.
