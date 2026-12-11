#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 1 ]; then
    echo "Usage: $0 <elf_binary>" >&2
    exit 2
fi

BIN="$1"
if [ ! -f "$BIN" ]; then
    echo "Binary not found: $BIN" >&2
    exit 1
fi

echo "=== FILE ==="
file "$BIN"

echo "=== CHECKSEC / HEADERS ==="
if command -v checksec >/dev/null 2>&1; then
    checksec --file="$BIN" || true
else
    readelf -h -l -W "$BIN" | head -n 40
fi

echo "=== DANGEROUS IMPORTS ==="
nm -D "$BIN" 2>/dev/null | grep -E '\b(gets|strcpy|strcat|sprintf|scanf|system|execve|popen|printf)\b' | head -n 30 || true

echo "=== INTERESTING STRINGS ==="
strings -n 5 "$BIN" | grep -Ei '(flag|ctf|admin|secret|password|/bin/sh|Usage)' | head -n 40 || true
