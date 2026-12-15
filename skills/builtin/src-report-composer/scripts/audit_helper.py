#!/usr/bin/env python3
"""Renders a compliant SRC Markdown report from a JSON finding payload."""
import json
import sys
from pathlib import Path


def main() -> None:
    if len(sys.argv) < 2:
        print(json.dumps({"ok": False, "error": "usage: audit_helper.py <finding.json>"}))
        return
    data = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8", errors="ignore"))
    md = (
        f"# {data.get('title', 'SRC Security Finding')}\n\n"
        f"- **Severity**: {data.get('severity', 'medium')}\n"
        f"- **Asset**: `{data.get('asset', 'unknown')}`\n"
        f"- **Evidence SHA-256**: `{data.get('evidence_sha256', '')}`\n\n"
        f"## Summary\n{data.get('summary', '')}\n\n"
        f"## Remediation\n{data.get('remediation', 'Enforce strict server-side validation and least-privilege checks.')}\n"
    )
    print(md)


if __name__ == "__main__":
    main()
