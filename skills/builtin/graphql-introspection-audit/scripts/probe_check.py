#!/usr/bin/env python3
"""Authorized baseline diagnostic check for `graphql-introspection-audit` (read-only JSON output)."""
import argparse
import hashlib
import json
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser(description="Baseline diagnostic helper for graphql-introspection-audit")
    parser.add_argument("--input", required=False, default="", help="Evidence file or target metadata path")
    parser.add_argument("--out", required=False, default="", help="Optional JSON report output path")
    args = parser.parse_args()

    result = {
        "skill_id": "graphql-introspection-audit",
        "mode": "baseline_diagnostic",
        "status": "ok",
        "input_exists": False,
        "sha256": None,
        "matched_indicators": [],
    }

    if args.input:
        p = Path(args.input)
        if p.is_file():
            raw = p.read_bytes()
            result["input_exists"] = True
            result["sha256"] = hashlib.sha256(raw).hexdigest()
            text = raw.decode("utf-8", errors="ignore")
            pat_file = Path(__file__).resolve().parent.parent / "assets" / "patterns.json"
            if pat_file.is_file():
                patterns = json.loads(pat_file.read_text(encoding="utf-8"))
                for item in patterns.get("patterns", []):
                    ind = item.get("indicator", "")
                    if ind and ind.lower() in text.lower():
                        result["matched_indicators"].append(item["id"])

    encoded = json.dumps(result, ensure_ascii=False, indent=2)
    if args.out:
        out_p = Path(args.out)
        out_p.parent.mkdir(parents=True, exist_ok=True)
        out_p.write_text(encoded + "\n", encoding="utf-8")
    print(encoded)


if __name__ == "__main__":
    main()
