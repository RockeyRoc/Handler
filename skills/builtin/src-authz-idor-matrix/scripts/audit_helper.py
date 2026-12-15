#!/usr/bin/env python3
"""Compares baseline owner vs peer JSON response files for authorization differential checks."""
import json
import sys
from pathlib import Path


def main() -> None:
    if len(sys.argv) < 3:
        print(json.dumps({"ok": False, "error": "usage: audit_helper.py <owner.json> <peer.json>"}))
        return
    a = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8", errors="ignore"))
    b = json.loads(Path(sys.argv[2]).read_text(encoding="utf-8", errors="ignore"))
    keys_a = set(a.keys()) if isinstance(a, dict) else set()
    keys_b = set(b.keys()) if isinstance(b, dict) else set()
    print(json.dumps({
        "ok": True,
        "exact_match": a == b,
        "shared_keys": sorted(keys_a & keys_b),
        "owner_only_keys": sorted(keys_a - keys_b),
    }, ensure_ascii=False))


if __name__ == "__main__":
    main()
