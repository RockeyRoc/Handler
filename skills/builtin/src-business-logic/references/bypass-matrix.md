# State Machine Audit Matrix
- Step ordering: verify Step N rejects requests when Step N-1 has not completed server-side.
- Parameter trust: verify client-supplied totals, roles, or status flags are ignored by backend.
- Concurrency: verify idempotency keys and database transactions prevent duplicate ledger updates.
