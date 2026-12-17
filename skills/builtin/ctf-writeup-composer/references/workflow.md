# Workflow: CTF Writeup Composer (v0.6.8)
1. Query current run's Motivation Graph (`graph_nodes` / `graph_edges`) for `Confirmed` terminal nodes and trace upstream causal chain.
2. Drop `Rejected`, `STALE`, and dead-end branches; distill at most 3 high-value pitfalls.
3. Collect final reproducible exploit script from `scratch/` and Flag verbatim excerpt + SHA-256 from `artifacts/`.
4. Render standardized Writeup via `scripts/writeup_helper.py` into `<project_root>/reports/<slug>_ctf_writeup.md`.
5. Optionally archive sanitized Writeup to `kb-mcp` under `CTF 往年题复现库/<category>/`.
