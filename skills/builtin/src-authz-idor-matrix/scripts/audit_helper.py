#!/usr/bin/env python3
"""Zero-request multi-role identity differential analyzer backed by Handler `h.src.diff_identity`."""
import json
import sys
from pathlib import Path

_HERE = Path(__file__).resolve()
for _anc in _HERE.parents:
    _cand = _anc / "scripts" / "lib"
    if (_cand / "h.py").is_file():
        sys.path.insert(0, str(_cand))
        break

import h  # noqa: E402


def main() -> None:
    if len(sys.argv) < 2:
        print(json.dumps({
            "ok": False,
            "error": "usage: audit_helper.py <handler.db|exchanges.json> [role_a] [role_b] [unauth]",
        }))
        return
    src_arg = sys.argv[1]
    role_a = sys.argv[2] if len(sys.argv) > 2 else "user_a"
    role_b = sys.argv[3] if len(sys.argv) > 3 else "user_b"
    unauth = sys.argv[4] if len(sys.argv) > 4 else "unauth"
    if src_arg.endswith(".json") and Path(src_arg).is_file():
        records = json.loads(Path(src_arg).read_text(encoding="utf-8", errors="ignore"))
        res = h.src.diff_identity(records, role_a=role_a, role_b=role_b, unauth=unauth)
    else:
        res = h.src.diff_identity(src_arg, role_a=role_a, role_b=role_b, unauth=unauth)
    res["ok"] = True
    print(json.dumps(res, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
