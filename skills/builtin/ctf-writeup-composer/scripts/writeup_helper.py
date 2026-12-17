#!/usr/bin/env python3
"""Renders a clean CTF Writeup from a Motivation Graph confirmed causal chain JSON, filtering dead ends."""
import json
import re
import sys
from pathlib import Path


def sanitize_dynamic_endpoints(text: str) -> str:
    if not text:
        return ""
    text = re.sub(
        r"\b(?:10\.\d{1,3}\.\d{1,3}\.\d{1,3}|192\.168\.\d{1,3}\.\d{1,3}|172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3})\b",
        "<TARGET_IP>",
        text,
    )
    return text


def filter_effective_chain(nodes: list) -> tuple:
    effective = []
    pitfalls = []
    for node in nodes:
        status = str(node.get("verdict_status") or node.get("status") or "").lower()
        is_stale = bool(node.get("is_stale", False))
        if is_stale or status in ("rejected", "failed", "stale", "dead_end"):
            note = str(node.get("pitfall_note") or node.get("summary") or "").strip()
            if note and len(pitfalls) < 3:
                pitfalls.append(note[:140])
            continue
        effective.append(node)
    return effective, pitfalls


def render_writeup(data: dict) -> str:
    title = str(data.get("title") or "CTF Challenge Writeup").strip()
    category = str(data.get("category") or "Web").strip()
    event_name = str(data.get("event") or "CTF Practice").strip()
    fingerprint = sanitize_dynamic_endpoints(str(data.get("fingerprint") or "未记录").strip())
    root_cause = str(data.get("root_cause") or "请补充核心漏洞/算法成因分析。").strip()
    exploit_lang = str(data.get("exploit_lang") or "python").strip()
    exploit_code = sanitize_dynamic_endpoints(str(data.get("exploit_code") or "# Exploit script").strip())
    flag_excerpt = str(data.get("flag_excerpt") or "").strip()
    evidence_path = str(data.get("evidence_path") or "").strip()
    evidence_sha256 = str(data.get("evidence_sha256") or "").strip()
    kb_target = str(data.get("kb_target_dir") or f"CTF 往年题复现库/{category}/").strip()

    raw_nodes = data.get("chain_nodes") or []
    effective, auto_pitfalls = filter_effective_chain(raw_nodes)
    pitfalls = data.get("pitfalls") or auto_pitfalls

    if effective:
        chain_lines = "\n".join(
            f"{idx}. **[{n.get('node_type', 'step')}] {n.get('title', 'Step')}**：{sanitize_dynamic_endpoints(str(n.get('summary', '')).strip())}"
            for idx, n in enumerate(effective, 1)
        )
    else:
        chain_lines = "1. （请提供动机图有效 Confirmed 节点列表）"

    pitfall_md = (
        "\n".join(f"- {p}" for p in pitfalls)
        if pitfalls
        else "- 本题无显著误报弯路记录。"
    )

    return f"""# {title}

- **赛事 / 来源**：{event_name}
- **题目方向**：`{category}`
- **环境指纹**：`{fingerprint}`
- **知识库建议归档路径**：`{kb_target}`

## 1. 核心思路与根因分析
{root_cause}

## 2. 有效攻击链（已自动过滤无效弯路）
{chain_lines}

## 3. 最终 Exploit 脚本
```{exploit_lang}
{exploit_code}
```

## 4. Flag 实证与证据锚点
- **证据路径**：`{evidence_path}`
- **证据 SHA-256**：`{evidence_sha256}`
```text
{flag_excerpt or "(待填入 JEV Confirmed Flag 原文摘录)"}
```

## 5. 排坑要点与可复用技法
{pitfall_md}
"""


def main() -> None:
    if len(sys.argv) < 2:
        print(json.dumps({"ok": False, "error": "usage: writeup_helper.py <chain.json>"}, ensure_ascii=False))
        sys.exit(1)
    data = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8", errors="ignore"))
    print(render_writeup(data))


if __name__ == "__main__":
    main()
