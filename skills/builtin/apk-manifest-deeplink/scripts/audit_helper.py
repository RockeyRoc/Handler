#!/usr/bin/env python3
"""
Handler Built-in Skill Diagnostic Helper
Skill: apk-manifest-deeplink (Android Manifest 组件与 DeepLink 审计)
Category: mobile-iot
Safe, read-only preflight and evidence packaging helper.
"""
import argparse
import hashlib
import json
import shutil
import sys
from datetime import datetime, timezone
from pathlib import Path

REQUIRED_BINS = ["adb"]


def check_environment() -> dict:
    bins_status = {b: shutil.which(b) is not None for b in REQUIRED_BINS}
    return {
        "skill": "apk-manifest-deeplink",
        "category": "mobile-iot",
        "checked_at": datetime.now(timezone.utc).isoformat(),
        "required_bins": bins_status,
        "ready": all(bins_status.values()) if bins_status else True,
    }


def hash_artifact(file_path: Path) -> dict:
    data = file_path.read_bytes()
    return {
        "path": str(file_path),
        "size_bytes": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Android Manifest 组件与 DeepLink 审计 — 诊断与证据归档辅助脚本")
    parser.add_argument("--check-env", action="store_true", help="检查技能运行依赖工具状态")
    parser.add_argument("--hash-file", type=str, default="", help="计算指定证据文件的 SHA-256 摘要")
    parser.add_argument("--out", type=str, default="", help="可选：将 JSON 结果落盘至指定路径")
    args = parser.parse_args()

    result = check_environment()
    if args.hash_file:
        p = Path(args.hash_file)
        if not p.is_file():
            print(json.dumps({"error": f"file not found: {p}"}, ensure_ascii=False))
            return 1
        result["artifact"] = hash_artifact(p)

    rendered = json.dumps(result, ensure_ascii=False, indent=2)
    if args.out:
        out_path = Path(args.out)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(rendered + "\n", encoding="utf-8")
    print(rendered)
    return 0


if __name__ == "__main__":
    sys.exit(main())
