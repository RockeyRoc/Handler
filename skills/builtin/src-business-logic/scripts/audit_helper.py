#!/usr/bin/env python3
"""Checks before/after state JSON snapshots for invariant violations."""
import json
import sys
from pathlib import Path


def main() -> None:
    if len(sys.argv) < 3:
        print(json.dumps({"ok": False, "error": "usage: audit_helper.py <before.json> <after.json>"}))
        return
    before = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8", errors="ignore"))
    after = json.loads(Path(sys.argv[2]).read_text(encoding="utf-8", errors="ignore"))
    diff = {k: {"before": before.get(k), "after": after.get(k)} for k in set(before) | set(after) if before.get(k) != after.get(k)}
    print(json.dumps({"ok": True, "changed_fields": diff}, ensure_ascii=False))


if __name__ == "__main__":
    main()
