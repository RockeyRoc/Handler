#!/usr/bin/env python3
"""Deterministic three-gate HTTP baseline vs attack differential probe (stdlib-only)."""

from __future__ import annotations

import argparse
import difflib
import hashlib
import json
import re
import sys
import time
import urllib.error
import urllib.request
from typing import Any


def _send_request(
    url: str,
    method: str = "GET",
    body: str | None = None,
    headers: dict[str, str] | None = None,
    expect_regex: str | None = None,
    timeout: float = 10.0,
) -> dict[str, Any]:
    data = body.encode("utf-8") if body is not None else None
    req = urllib.request.Request(url, data=data, method=method.upper())
    for k, v in (headers or {}).items():
        req.add_header(k, v)

    start = time.monotonic()
    status_code = 0
    raw_bytes = b""
    error_msg: str | None = None

    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            status_code = int(resp.status)
            raw_bytes = resp.read()
    except urllib.error.HTTPError as err:
        status_code = int(err.code)
        raw_bytes = err.read() if err.fp is not None else b""
    except Exception as exc:  # noqa: BLE001
        error_msg = str(exc)

    duration_ms = round((time.monotonic() - start) * 1000.0, 2)
    text = raw_bytes.decode("utf-8", errors="replace")
    regex_matched = bool(re.search(expect_regex, text)) if expect_regex else False

    return {
        "status_code": status_code,
        "body_len": len(raw_bytes),
        "duration_ms": duration_ms,
        "body_sha256": hashlib.sha256(raw_bytes).hexdigest(),
        "body_snippet": text[:512],
        "regex_matched": regex_matched,
        "error": error_msg,
        "_text": text,
    }


def run_http_diff(
    baseline_url: str,
    attack_url: str,
    method: str = "GET",
    baseline_body: str | None = None,
    attack_body: str | None = None,
    headers: dict[str, str] | None = None,
    expect_regex: str | None = None,
    timeout: float = 10.0,
) -> dict[str, Any]:
    base = _send_request(
        baseline_url,
        method=method,
        body=baseline_body,
        headers=headers,
        expect_regex=expect_regex,
        timeout=timeout,
    )
    atk = _send_request(
        attack_url,
        method=method,
        body=attack_body,
        headers=headers,
        expect_regex=expect_regex,
        timeout=timeout,
    )

    base_text = base.pop("_text")
    atk_text = atk.pop("_text")

    status_changed = base["status_code"] != atk["status_code"]
    length_delta = atk["body_len"] - base["body_len"]
    latency_delta_ms = round(atk["duration_ms"] - base["duration_ms"], 2)
    similarity = round(
        difflib.SequenceMatcher(None, base_text[:4096], atk_text[:4096]).ratio(),
        4,
    )

    if atk["regex_matched"] and not base["regex_matched"]:
        gate_hint = "strong_diff"
    elif (
        not status_changed
        and length_delta == 0
        and base["body_sha256"] == atk["body_sha256"]
        and not atk["regex_matched"]
    ):
        gate_hint = "no_diff"
    elif atk["status_code"] == 0 or base["status_code"] == 0:
        gate_hint = "no_diff" if atk["status_code"] == 0 else "ambiguous"
    elif abs(latency_delta_ms) >= 2500.0 and base["duration_ms"] < 1000.0:
        gate_hint = "strong_diff"
    elif status_changed or abs(length_delta) >= 64 or similarity < 0.85:
        gate_hint = "ambiguous"
    else:
        gate_hint = "no_diff"

    return {
        "baseline_url": baseline_url,
        "attack_url": attack_url,
        "method": method.upper(),
        "baseline": base,
        "attack": atk,
        "status_changed": status_changed,
        "length_delta": length_delta,
        "latency_delta_ms": latency_delta_ms,
        "similarity_ratio": similarity,
        "gate_hint": gate_hint,
    }


def _parse_headers(raw_headers: list[str] | None) -> dict[str, str]:
    parsed: dict[str, str] = {}
    for item in raw_headers or []:
        if ":" in item:
            k, v = item.split(":", 1)
            parsed[k.strip()] = v.strip()
    return parsed


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Handler three-gate HTTP diff probe")
    parser.add_argument("--baseline-url", required=True)
    parser.add_argument("--attack-url", required=True)
    parser.add_argument("--method", default="GET")
    parser.add_argument("--baseline-body", default=None)
    parser.add_argument("--attack-body", default=None)
    parser.add_argument("--header", action="append", default=[])
    parser.add_argument("--expect-regex", default=None)
    parser.add_argument("--timeout", type=float, default=10.0)
    parser.add_argument("--out", default=None)
    args = parser.parse_args(argv)

    result = run_http_diff(
        baseline_url=args.baseline_url,
        attack_url=args.attack_url,
        method=args.method,
        baseline_body=args.baseline_body,
        attack_body=args.attack_body,
        headers=_parse_headers(args.header),
        expect_regex=args.expect_regex,
        timeout=args.timeout,
    )
    rendered = json.dumps(result, ensure_ascii=False, indent=2)
    if args.out:
        with open(args.out, "w", encoding="utf-8") as fh:
            fh.write(rendered + "\n")
    print(rendered)
    return 0


if __name__ == "__main__":
    sys.exit(main())
