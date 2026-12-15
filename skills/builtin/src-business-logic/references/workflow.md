# Workflow: SRC Business Logic Invariant Audit
1. Map all workflow steps and expected server-side invariants for the target flow.
2. Verify server-side recalculation and strict step-order enforcement on owned test accounts.
3. Verify idempotency and single-use token invalidation with controlled low-rate tests.
4. Capture before/after state snapshots with SHA-256 digests for JEV adjudication.
