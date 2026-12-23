# ==============================================================================
# Handler v0.7.1 — TSecBench Hosted Docker Container (< 3.0 GB, target 1.4-2.2 GB)
# 100% capability parity with Handler Desktop via unified `handler-runtime`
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
# Stage 2: Pure Headless Debian Bookworm Slim Runtime (Zero X11/GUI, < 2.2 GB)
# ------------------------------------------------------------------------------
FROM debian:bookworm-slim AS runtime

ENV DEBIAN_FRONTEND=noninteractive \
    HANDLER_HOME=/opt/handler \
    PYTHONPATH="/opt/handler/lib" \
    PATH="/opt/handler:/opt/handler/venv/bin:${PATH}" \
    PYTHONDONTWRITEBYTECODE=1 \
    PIP_NO_CACHE_DIR=1

# Layer 1: Core Web / Network / Recon + PWN / RE / Crypto + Offline OCR system tools (Debian Bookworm)
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl wget jq ripgrep git openssl netcat-openbsd dnsutils \
      nmap sqlmap tshark binwalk libimage-exiftool-perl file tesseract-ocr \
      python3 python3-venv python3-pip python3-dev \
      gdb checksec gcc g++ patchelf binutils strace ltrace \
      libdbus-1-3 libgmp-dev libmpfr-dev libmpc-dev libssl-dev libffi-dev \
    && rm -rf /var/lib/apt/lists/*

# Layer 2: Compact High-Frequency Web Wordlist
RUN mkdir -p /opt/handler/wordlists /opt/handler/work \
    && printf "admin\nlogin\napi\nrobots.txt\n.git/HEAD\n.env\nbackup.zip\nflag\nflag.txt\nphpinfo.php\nserver-status\n" \
       > /opt/handler/wordlists/common-top.txt

# Layer 3: Isolated Python venv for PWN / RE / Crypto / Web exploit scripting
RUN python3 -m venv /opt/handler/venv \
    && /opt/handler/venv/bin/pip install --no-cache-dir \
       pwntools z3-solver pycryptodome gmpy2 requests pyelftools httpx beautifulsoup4

# Layer 4: Handler Unified Runtime Binary + Built-in Skills + 5 Local KBs + Prompts + h.py helper
WORKDIR /opt/handler
COPY --from=builder /build/target/release/handler-cli /opt/handler/handler-cli
COPY handler.toml /opt/handler/handler.toml
COPY prompts /opt/handler/prompts
COPY skills /opt/handler/skills
COPY kb /opt/handler/kb
COPY scripts/lib/h.py /opt/handler/lib/h.py

# Verify CLI smoke check & capability manifest at image build time
RUN chmod +x /opt/handler/handler-cli \
    && ln -sf /opt/handler/handler-cli /usr/local/bin/handler \
    && ln -sf /opt/handler/handler-cli /usr/local/bin/handler-cli \
    && /opt/handler/handler-cli bench-worker --adapter tsecbench --smoke-check > /opt/handler/smoke_manifest.json \
    && rm -rf /tmp/handler-tsecbench-ws

# Optional debug port for connecting local Handler Desktop to container App Server
EXPOSE 6525

ENTRYPOINT ["handler-cli", "bench-worker", "--adapter", "tsecbench"]
