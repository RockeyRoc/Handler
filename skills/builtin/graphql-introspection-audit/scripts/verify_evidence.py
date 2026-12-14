#!/usr/bin/env python3
"""Deterministic evidence SHA-256 and verbatim excerpt verifier for `graphql-introspection-audit`."""
import argparse
import hashlib
import json
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser(description="Verify local evidence file integrity for graphql-introspection-audit")
    parser.add_argument("--evidence", required=True, help="Path to local evidence artifact")
    parser.add_argument("--excerpt", required=False, default="", help="Verbatim substring to confirm")
    args = parser.parse_args()

    p = Path(args.evidence)
    if not p.is_file():
        print(json.dumps({"verified": False, "reason": "evidence file not found", "path": args.evidence}))
        raise SystemExit(1)

    raw = p.read_bytes()
    if not raw:
        print(json.dumps({"verified": False, "reason": "evidence file is empty", "path": args.evidence}))
        raise SystemExit(1)

    sha = hashlib.sha256(raw).hexdigest()
    text = raw.decode("utf-8", errors="ignore").replace("\r\n", "\n")
    excerpt_ok = True
    if args.excerpt:
        excerpt_ok = args.excerpt.replace("\r\n", "\n") in text

    print(json.dumps({
        "skill_id": "graphql-introspection-audit",
        "verified": excerpt_ok,
        "path": str(p),
        "size_bytes": len(raw),
        "sha256": sha,
        "excerpt_matched": excerpt_ok,
    }, ensure_ascii=False, indent=2))
    if not excerpt_ok:
        raise SystemExit(2)


if __name__ == "__main__":
    main()
