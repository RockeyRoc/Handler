#!/usr/bin/env python3
"""Static API route extractor for local JavaScript bundles."""
import json
import re
import sys
from pathlib import Path

ROUTE_RE = re.compile(r'["\'](/(?:api|v[0-9]+|graphql|admin|internal)/[a-zA-Z0-9_./{}:-]+)["\']')


def main() -> None:
    if len(sys.argv) < 2:
        print(json.dumps({"ok": False, "error": "usage: audit_helper.py <bundle.js>"}))
        return
    p = Path(sys.argv[1])
    if not p.is_file():
        print(json.dumps({"ok": False, "error": f"missing file: {p}"}))
        return
    text = p.read_text(encoding="utf-8", errors="ignore")
    routes = sorted(set(ROUTE_RE.findall(text)))
    print(json.dumps({"ok": True, "route_count": len(routes), "routes": routes[:200]}, ensure_ascii=False))


if __name__ == "__main__":
    main()
