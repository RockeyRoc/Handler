#!/usr/bin/env python3
"""Static JS / Webpack / SourceMap route & parameter harvester backed by Handler `h.src` SDK."""
import json
import os
import sys
from pathlib import Path

# Locate shared scripts/lib/h.py cleanly
_HERE = Path(__file__).resolve()
for _anc in _HERE.parents:
    _cand = _anc / "scripts" / "lib"
    if (_cand / "h.py").is_file():
        sys.path.insert(0, str(_cand))
        break

import h  # noqa: E402


def main() -> None:
    if len(sys.argv) < 2:
        print(json.dumps({"ok": False, "error": "usage: audit_helper.py <file_or_dir_or_url> [max_chunks]"}))
        return
    target = sys.argv[1]
    max_chunks = int(sys.argv[2]) if len(sys.argv) > 2 and sys.argv[2].isdigit() else 40
    res = h.src.harvest_js(target, max_chunks=max_chunks)
    res["ok"] = True
    print(json.dumps(res, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
