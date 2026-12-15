#!/usr/bin/env python3
"""Extracts endpoint inventory from a local OpenAPI/Swagger JSON document."""
import json
import sys
from pathlib import Path


def main() -> None:
    if len(sys.argv) < 2:
        print(json.dumps({"ok": False, "error": "usage: audit_helper.py <openapi.json>"}))
        return
    doc = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8", errors="ignore"))
    paths = doc.get("paths", {}) if isinstance(doc, dict) else {}
    endpoints = []
    for path, methods in paths.items():
        if isinstance(methods, dict):
            for method in methods:
                if method.lower() in {"get", "post", "put", "patch", "delete", "options", "head"}:
                    endpoints.append(f"{method.upper()} {path}")
    print(json.dumps({"ok": True, "endpoint_count": len(endpoints), "endpoints": sorted(endpoints)[:300]}, ensure_ascii=False))


if __name__ == "__main__":
    main()
