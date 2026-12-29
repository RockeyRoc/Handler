# API & GraphQL Security Assessment Checklist

## 1. Object & Function Level Authorization (BOLA / BFLA)
- Build a multi-role identity matrix (anonymous, standard user A, standard user B, administrator) and diff status codes + response schemas per endpoint.
- Test IDOR across both numeric sequential IDs and UUID/slug references on read, update, and delete operations.
- Verify administrative and batch endpoints enforce role checks independent of client-side routing.

## 2. Schema & Input Contract Validation
- Verify strict field allowlisting to prevent mass assignment (`role`, `isAdmin`, `tenantId`, `balance`).
- Check GraphQL introspection exposure, query depth/complexity limits, alias batching rate limits, and field-level authorization resolvers.
- Confirm server-side validation for numeric bounds, currency precision, and state machine transitions.

## 3. Session, Rate Limiting & Evidence Logging
- Validate JWT algorithm pinning, signature verification, key rotation (`kid`/`jku`), and token revocation on logout.
- Check concurrency controls and idempotency keys on quota-sensitive operations (vouchers, transfers, inventory locks).
- Capture canonical request/response pairs via proxy replay to ensure every finding is deterministically reproducible.
