#!/usr/bin/env bash
set -euo pipefail

# Handler v0.8.0 — Smart Entrypoint for `handler-docker`
# 1. Explicit shell escape (`bash` / `sh`)
if [ "${1:-}" = "bash" ] || [ "${1:-}" = "sh" ]; then
    exec "$@"
fi

# 2. TSecBench competition mode (`--smoke-check` or `TSECBENCH_API_BASE` / `BENCHMARK_BASE_URL` set)
if [ "${1:-}" = "--smoke-check" ]; then
    exec /opt/handler/handler-cli bench-worker --adapter tsecbench "$@"
fi
if [ $# -eq 0 ] && { [ -n "${TSECBENCH_API_BASE:-}" ] || [ -n "${BENCHMARK_BASE_URL:-}" ]; }; then
    exec /opt/handler/handler-cli bench-worker --adapter tsecbench
fi

# 3. Direct CLI subcommand / prompt (`docker run handler-docker exec "..."`, `bench`, `doctor`, etc.)
if [ $# -gt 0 ]; then
    if [ "$1" = "handler" ] || [ "$1" = "handler-cli" ]; then
        shift
    fi
    exec /opt/handler/handler-cli "$@"
fi

# 4. Interactive TTY with no args -> Full-screen Codex-paradigm Handler TUI
if [ -t 0 ] && [ -t 1 ]; then
    exec /opt/handler/handler-cli --workspace "${HANDLER_WORKSPACE:-/workspace}"
fi

# 5. Non-TTY detached / Docker Desktop Run -> Stay alive serving JSON-RPC 2.0 App Server on :6525
echo "[handler-docker] Starting Handler v0.8.0 App Server on 0.0.0.0:6522 (workspace=${HANDLER_WORKSPACE:-/workspace})"
echo "[handler-docker] Attach interactive TUI anytime: docker exec -it <container> handler"
exec /opt/handler/handler-cli --workspace "${HANDLER_WORKSPACE:-/workspace}" server --listen 0.0.0.0:6522
