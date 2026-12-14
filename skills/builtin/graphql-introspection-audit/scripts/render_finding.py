#!/usr/bin/env python3
"""Structured dual-coordinate finding renderer for `graphql-introspection-audit` (JEV-ready JSON/Markdown)."""
import argparse
import hashlib
import json
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser(description="Render structured finding for graphql-introspection-audit")
    parser.add_argument("--title", required=True)
    parser.add_argument("--target", required=True)
    parser.add_argument("--evidence", required=True)
    parser.add_argument("--severity", default="medium")
    parser.add_argument("--summary", default="")
    args = parser.parse_args()

    ev_path = Path(args.evidence)
    sha = hashlib.sha256(ev_path.read_bytes()).hexdigest() if ev_path.is_file() else None
    payload = {
        "skill_id": "graphql-introspection-audit",
        "title": args.title,
        "target_location": args.target,
        "evidence_path": args.evidence,
        "evidence_sha256": sha,
        "severity": args.severity,
        "summary": args.summary,
        "trust_state": "verify" if sha else "raw",
    }
    print(json.dumps(payload, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
