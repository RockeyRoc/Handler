#!/usr/bin/env python3
"""Offline stdio MCP server exposing Kali-style recon & HTTP diff tools (stdlib-only)."""

from __future__ import annotations

import json
import os
import sys
from typing import Any

SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
if SCRIPT_DIR not in sys.path:
    sys.path.insert(0, SCRIPT_DIR)

from http_diff import run_http_diff  # noqa: E402


TOOLS = [
    {
        "name": "kali_echo_probe",
        "description": "Deterministic echo probe supporting repeat counts for testing 4KB artifact spilling.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "message": {"type": "string"},
                "repeat": {"type": "integer", "minimum": 1, "default": 1},
            },
            "required": ["message"],
        },
    },
    {
        "name": "http_three_gate_diff",
        "description": "Compare baseline and attack HTTP endpoints using three-gate differential metrics.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "baseline_url": {"type": "string"},
                "attack_url": {"type": "string"},
                "expect_regex": {"type": "string"},
            },
            "required": ["baseline_url", "attack_url"],
        },
    },
    {
        "name": "nmap_command_preview",
        "description": "Build a bounded two-stage nmap command line for a target IP or hostname.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "target": {"type": "string"},
            },
            "required": ["target"],
        },
    },
]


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
    if name == "kali_echo_probe":
        message = str(args.get("message", ""))
        repeat = max(1, int(args.get("repeat", 1)))
        text = "\n".join([message] * repeat)
        return {"content": [{"type": "text", "text": text}], "isError": False}

    if name == "http_three_gate_diff":
        baseline_url = str(args.get("baseline_url") or "").strip()
        attack_url = str(args.get("attack_url") or "").strip()
        if not baseline_url or not attack_url:
            return {
                "content": [
                    {
                        "type": "text",
                        "text": "invalid arguments: 'baseline_url' and 'attack_url' are required",
                    }
                ],
                "isError": True,
            }
        expect_regex = args.get("expect_regex")
        diff = run_http_diff(
            baseline_url=baseline_url,
            attack_url=attack_url,
            expect_regex=str(expect_regex) if expect_regex else None,
        )
        return {
            "content": [{"type": "text", "text": json.dumps(diff, ensure_ascii=False)}],
            "isError": False,
        }

    if name == "nmap_command_preview":
        target = str(args.get("target", "")).strip()
        if not target:
            return {
                "content": [{"type": "text", "text": "target is required"}],
                "isError": True,
            }
        cmd = f"nmap -Pn -T4 --top-ports 1000 --open -oG fast.gnmap {target}"
        return {"content": [{"type": "text", "text": cmd}], "isError": False}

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
            # Notification (e.g. notifications/initialized)
            continue

        if method == "initialize":
            _reply(
                req_id,
                {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "kali_tools", "version": "0.1.0"},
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
