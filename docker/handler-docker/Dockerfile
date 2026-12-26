# ==============================================================================
# Handler v0.8.0 — Unified Codex-Paradigm Container (`handler-docker`)
# 100% capability parity with Handler Desktop via unified `handler-runtime`:
# - Interactive TTY (`docker run -it handler-docker`) -> Full-screen `ratatui` TUI
# - Detached / Docker Desktop (`docker run -d -p 6525:6525 handler-docker`) -> App Server :6525
# - Headless CLI (`docker run handler-docker exec "..." | doctor | bench`)
# - Competition mode (`TSECBENCH_API_BASE=...` or `--smoke-check`) -> `bench-worker`
# ==============================================================================

# ------------------------------------------------------------------------------
# Stage 1: Static Release Builder (~30 MB stripped Rust binary)
# ------------------------------------------------------------------------------
FROM rust:1-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
      libdbus-1-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

RUN cargo build --release -p handler-cli --bin handler-cli \
    && strip /build/target/release/handler-cli

# ------------------------------------------------------------------------------
# Stage 2: Lean Headless Debian Bookworm Slim Runtime (< 2.2 GB, Zero X11/GUI)
# ------------------------------------------------------------------------------
FROM debian:bookworm-slim AS runtime

LABEL org.opencontainers.image.title="Handler-docker" \
      org.opencontainers.image.version="0.8.0" \
      org.opencontainers.image.description="Handler v0.8.0 Autonomous Offensive Security Engine (Unified CLI x Desktop x Docker)"

ENV DEBIAN_FRONTEND=noninteractive \
    HANDLER_HOME=/opt/handler \
    HANDLER_CONFIG_PATH=/opt/handler/handler.toml \
    HANDLER_WORKSPACE=/workspace \
    TERM=xterm-256color \
    PATH="/opt/handler:/opt/handler/venv/bin:${PATH}" \
    PYTHONDONTWRITEBYTECODE=1 \
    PIP_NO_CACHE_DIR=1

# Layer 1: Core Web / Network / Recon + PWN / RE / Crypto system tools
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl wget jq ripgrep git openssl netcat-openbsd dnsutils \
      nmap sqlmap tshark binwalk libimage-exiftool-perl file \
      python3 python3-venv python3-pip python3-dev \
      gdb checksec gcc g++ patchelf binutils strace ltrace \
      libdbus-1-3 libgmp-dev libmpfr-dev libmpc-dev libssl-dev libffi-dev \
    && rm -rf /var/lib/apt/lists/*

# Layer 2: Compact High-Frequency Web Wordlist & Default Workspace
RUN mkdir -p /opt/handler/wordlists /opt/handler/work /workspace \
    && printf "admin\nlogin\napi\nrobots.txt\n.git/HEAD\n.env\nbackup.zip\nflag\nflag.txt\nphpinfo.php\nserver-status\n" \
       > /opt/handler/wordlists/common-top.txt

# Layer 3: Isolated Python venv for PWN / RE / Crypto / Web exploit scripting
RUN python3 -m venv /opt/handler/venv \
    && /opt/handler/venv/bin/pip install --no-cache-dir \
       pwntools z3-solver pycryptodome gmpy2 requests pyelftools httpx beautifulsoup4

# Layer 4: Handler Unified Runtime Binary + Built-in Skills + 5 Local KBs + Prompts + Entrypoint
COPY --from=builder /build/target/release/handler-cli /opt/handler/handler-cli
COPY handler.toml /opt/handler/handler.toml
COPY prompts /opt/handler/prompts
COPY skills /opt/handler/skills
COPY kb /opt/handler/kb
COPY docker/handler-docker/entrypoint.sh /opt/handler/entrypoint.sh

# Normalize line endings, symlink binaries, and verify build-time manifest
RUN sed -i 's/\r$//' /opt/handler/entrypoint.sh \
    && chmod +x /opt/handler/handler-cli /opt/handler/entrypoint.sh \
    && ln -sf /opt/handler/handler-cli /usr/local/bin/handler \
    && ln -sf /opt/handler/handler-cli /usr/local/bin/handler-cli \
    && /opt/handler/handler-cli bench-worker --adapter tsecbench --smoke-check > /opt/handler/smoke_manifest.json \
    && rm -rf /tmp/handler-tsecbench-ws /tmp/handler-doctor-ws

WORKDIR /workspace
VOLUME ["/workspace"]

# JSON-RPC 2.0 App Server port (for connecting Handler Desktop or remote clients)
EXPOSE 6525

ENTRYPOINT ["/opt/handler/entrypoint.sh"]
