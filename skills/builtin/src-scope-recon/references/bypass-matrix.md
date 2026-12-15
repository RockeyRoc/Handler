# Rate & Noise Control Matrix
- Default concurrency cap in SRC mode: 2 workers.
- On repeated HTTP 429/502/503 responses, immediately defer to `TargetBackpressureController` backoff.
- Prefer passive DNS/CT logs over aggressive brute-force enumeration.
