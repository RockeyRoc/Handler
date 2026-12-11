---
name: jwt-crypto-attack
category: web
triggers:
  - jwt
  - bearer token
  - eyJ
  - authorization header
summary: Offline JWT header/claim auditing for alg=none, HS256/RS256 key confusion, weak secrets, and kid injection.
offline_ready: true
---

# JWT Cryptographic Attack SOP

## Objective
Inspect captured JSON Web Tokens locally without external wordlists or network calls, testing deterministic signature bypasses first.

## Standard Operating Procedure
1. Decode the JWT header and payload locally using Python `base64.urlsafe_b64decode` into `scratch/jwt_decoded.json`.
2. Check `alg`, `kid`, `jku`, and `x5u` fields in the header and privilege claims (`role`, `admin`, `sub`, `exp`) in the payload.
3. Test `alg: "none"` (empty signature segment, preserving trailing dot) against an authenticated endpoint and diff against an invalid-signature baseline.
4. If `alg` is `RS256` and a public key or JWKS endpoint is available locally, test `HS256` HMAC key confusion using the PEM bytes as the secret.
5. Check `kid` path traversal (`../../dev/null` signed with empty key) when `kid` is present.

## Pitfalls
- Never assume an endpoint accepts forged tokens without comparing against both valid-token and tampered-signature baselines.
- Preserve exact JSON key ordering/whitespace only when needed; focus on observable authorization behavior changes.
