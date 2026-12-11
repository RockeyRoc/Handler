#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 1 ]; then
    echo "Usage: $0 <target> [output_prefix]" >&2
    exit 2
fi

TARGET="$1"
PREFIX="${2:-fast_enum}"

nmap -Pn -T4 --top-ports 1000 --open -oG "${PREFIX}.gnmap" "$TARGET" >/dev/null
PORTS="$(awk -F'Ports: ' '/Ports:/{print $2}' "${PREFIX}.gnmap" | tr ',' '\n' | awk -F'/' '/open/{print $1}' | paste -sd, -)"

if [ -z "$PORTS" ]; then
    echo "NO_OPEN_PORTS"
    exit 0
fi

echo "OPEN_PORTS=${PORTS}"
nmap -Pn -sV -sC -p "$PORTS" -oN "${PREFIX}_svc.txt" "$TARGET"
