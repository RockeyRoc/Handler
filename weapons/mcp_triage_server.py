#!/usr/bin/env python3
"""Offline stdio MCP server exposing local JWT & flag triage tools (stdlib-only)."""

from __future__ import annotations

import base64
import json
import re
import sys
from typing import Any


TOOLS = [
    {
        "name": "jwt_decode",
        "description": "Decode a JWT token locally without network calls and flag alg=none or admin claims.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "token": {"type": "string"},
            },
            "required": ["token"],
        },
    },
    {
        "name": "flag_scan",
        "description": "Scan text output for CTF flag patterns such as flag{...} or CTF{...}.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "text": {"type": "string"},
            },
            "required": ["text"],
        },
    },
]


def _b64url_decode(segment: str) -> dict[str, Any]:
    padded = segment + ("=" * ((4 - len(segment) % 4) % 4))
    raw = base64.urlsafe_b64decode(padded.encode("ascii"))
    return json.loads(raw.decode("utf-8"))


def _reply(req_id: Any, result: Any) -> None:
    payload = {"jsonrpc": "2.0", "id": req_id, "result": result}
    print(json.dumps(payload, ensure_ascii=False), flush=True)


def _reply_error(req_id: Any, code: int, message: str) -> None:
    payload = {
        "jsonrpc": "2.0",
        "id": req_id,
        "error": {"code": code, "message": message},
    }
    print(json.dumps(payload, ensure_ascii=False), flush=True)


class UnknownToolError(Exception):
    """Raised when an unknown MCP tool name is invoked."""


def _handle_tool_call(name: str, args: dict[str, Any]) -> dict[str, Any]:
    if name == "jwt_decode":
        token = str(args.get("token") or "").strip()
        parts = token.split(".")
        if len(parts) < 2 or not parts[0] or not parts[1]:
            return {
                "content": [{"type": "text", "text": "invalid or missing 'token' JWT format"}],
                "isError": True,
            }
        header = _b64url_decode(parts[0])
        payload = _b64url_decode(parts[1])
        findings: list[str] = []
        if str(header.get("alg", "")).lower() == "none":
            findings.append("alg=none unsigned token")
        if payload.get("admin") is True or payload.get("role") == "admin":
            findings.append("privileged admin claim present")
        out = {
            "header": header,
            "payload": payload,
            "has_signature": len(parts) >= 3 and bool(parts[2]),
            "findings": findings,
        }
        return {
            "content": [{"type": "text", "text": json.dumps(out, ensure_ascii=False)}],
            "isError": False,
        }

    if name == "flag_scan":
        if "text" not in args or args.get("text") is None:
            return {
                "content": [{"type": "text", "text": "invalid arguments: 'text' is required"}],
                "isError": True,
            }
        text = str(args.get("text", ""))
        matches = re.findall(r"(?:flag|CTF)\{[A-Za-z0-9_\-!@#$%^&*+=.?]+\}", text)
        out = {"count": len(matches), "matches": matches}
        return {
            "content": [{"type": "text", "text": json.dumps(out, ensure_ascii=False)}],
            "isError": False,
        }

    raise UnknownToolError(f"unknown tool: {name}")


def main() -> None:
    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError as exc:
            _reply_error(None, -32700, f"invalid JSON: {exc}")
            continue

        method = msg.get("method")
        req_id = msg.get("id")
        params = msg.get("params") or {}

        if req_id is None:
            continue

        if method == "initialize":
            _reply(
                req_id,
                {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "triage_tools", "version": "0.1.0"},
                },
            )
        elif method == "ping":
            _reply(req_id, {})
        elif method == "tools/list":
            _reply(req_id, {"tools": TOOLS})
        elif method == "tools/call":
            tool_name = params.get("name", "")
            tool_args = params.get("arguments") or {}
            try:
                _reply(req_id, _handle_tool_call(tool_name, tool_args))
            except UnknownToolError as exc:
                _reply_error(req_id, -32602, str(exc))
            except Exception as exc:  # noqa: BLE001
                _reply(
                    req_id,
                    {
                        "content": [{"type": "text", "text": f"tool error: {exc}"}],
                        "isError": True,
                    },
                )
        else:
            _reply_error(req_id, -32601, f"method not found: {method}")


if __name__ == "__main__":
    main()
