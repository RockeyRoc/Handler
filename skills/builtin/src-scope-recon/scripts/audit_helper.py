#!/usr/bin/env python3
"""Read-only scope.md parser & asset list deduplicator for src-scope-recon."""
import json
import sys
from pathlib import Path


def main() -> None:
    if len(sys.argv) < 2:
        print(json.dumps({"ok": False, "error": "usage: audit_helper.py <scope.md>"}))
        return
    p = Path(sys.argv[1])
    if not p.is_file():
        print(json.dumps({"ok": False, "error": f"missing file: {p}"}))
        return
    lines = [ln.strip() for ln in p.read_text(encoding="utf-8", errors="ignore").splitlines()]
    rules = [ln.lstrip("-* ").strip() for ln in lines if ln and not ln.startswith("#")]
    print(json.dumps({"ok": True, "rule_count": len(rules), "rules": rules[:50]}, ensure_ascii=False))


if __name__ == "__main__":
    main()
