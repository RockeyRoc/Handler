#!/usr/bin/env python3
"""Renders a 100% VulBox / BILISRC form-compliant SRC Markdown report with zero-URL/payload summary validation."""
import json
import re
import sys
from pathlib import Path
from typing import Dict, List, Tuple

# Standard 2-level vulnerability category mapping (VulBox / BILISRC)
CATEGORY_MAP: Dict[str, Tuple[str, str]] = {
    "lfi": ("Web漏洞", "文件包含"),
    "rfi": ("Web漏洞", "文件包含"),
    "file_inclusion": ("Web漏洞", "文件包含"),
    "file_read": ("Web漏洞", "任意文件操作"),
    "path_traversal": ("Web漏洞", "任意文件操作"),
    "arbitrary_file": ("Web漏洞", "任意文件操作"),
    "upload": ("Web漏洞", "上传漏洞"),
    "file_upload": ("Web漏洞", "上传漏洞"),
    "redirect": ("Web漏洞", "URL重定向"),
    "open_redirect": ("Web漏洞", "URL重定向"),
    "xxe": ("Web漏洞", "XXE"),
    "ssrf": ("Web漏洞", "SSRF"),
    "sqli": ("Web漏洞", "SQL注入"),
    "sql_injection": ("Web漏洞", "SQL注入"),
    "xss": ("Web漏洞", "XSS"),
    "logic": ("Web漏洞", "逻辑漏洞"),
    "business_logic": ("Web漏洞", "逻辑漏洞"),
    "idor": ("Web漏洞", "越权访问"),
    "bola": ("Web漏洞", "越权访问"),
    "bfla": ("Web漏洞", "越权访问"),
    "privilege_escalation": ("Web漏洞", "越权访问"),
    "rce": ("Web漏洞", "命令执行"),
    "cmdi": ("Web漏洞", "命令执行"),
    "ssti": ("Web漏洞", "命令执行"),
    "info_leak": ("Web漏洞", "信息泄露"),
    "unauth": ("Web漏洞", "未授权访问"),
    "csrf": ("Web漏洞", "CSRF"),
    "deserialization": ("Web漏洞", "反序列化"),
    "android": ("移动客户端漏洞", "Android客户端漏洞"),
    "ios": ("移动客户端漏洞", "iOS客户端漏洞"),
    "miniprogram": ("移动客户端漏洞", "小程序漏洞"),
    "hardware": ("智能硬件", "硬件接口未授权"),
    "firmware": ("智能硬件", "固件逆向/提取"),
    "pc": ("PC客户端漏洞", "本地提权"),
    "dll_hijack": ("PC客户端漏洞", "DLL劫持"),
}

SEVERITY_CN = {
    "critical": "严重",
    "high": "高危",
    "medium": "中危",
    "low": "低危",
    "ignore": "忽略(不收录)",
}

# Hard-rule patterns forbidden inside 漏洞简述 (URLs, paths, exploit payloads)
FORBIDDEN_SUMMARY_PATTERNS: List[Tuple[str, re.Pattern]] = [
    ("URL/协议头", re.compile(r"https?://[^\s]+", re.IGNORECASE)),
    ("域名/主机地址", re.compile(r"\b(?:[a-z0-9-]+\.)+(?:com|cn|net|org|io|gov|edu|internal|local)\b", re.IGNORECASE)),
    ("URL接口路径", re.compile(r"(?:^|\s)/[a-zA-Z0-9_.\-/]{2,}(?:\?[^\s]*)?")),
    ("SQL注入Payload", re.compile(r"(?:'\s*(?:or|and)\s*['\d]|union\s+select|sleep\s*\(|benchmark\s*\(|extractvalue\s*\()", re.IGNORECASE)),
    ("XSS/HTMLPayload", re.compile(r"<\s*(?:script|img|svg|iframe)\b|javascript:|onerror\s*=|onload\s*=", re.IGNORECASE)),
    ("命令/模板/路径穿越Payload", re.compile(r"(?:\.\./|\.\.\\|\$\{[^}]+\}|\{\{[^}]+\}\}|;\s*(?:id|whoami|cat|curl|wget|bash|nc)\b|/etc/passwd)", re.IGNORECASE)),
    ("原始HTTP请求行", re.compile(r"\b(?:GET|POST|PUT|DELETE|PATCH)\s+/\S+\s+HTTP/1\.[01]", re.IGNORECASE)),
]


def validate_summary_text(summary: str) -> List[str]:
    violations: List[str] = []
    for label, pattern in FORBIDDEN_SUMMARY_PATTERNS:
        m = pattern.search(summary)
        if m:
            violations.append(f"漏洞简述违规包含{label}: `{m.group(0).strip()}`")
    return violations


def sanitize_http_packet(raw: str) -> str:
    if not raw:
        return ""
    out = re.sub(
        r"(?im)^((?:Cookie|Set-Cookie|Authorization|X-Auth-Token|X-CSRF-Token)\s*:\s*)(.+)$",
        r"\1<REDACTED>",
        raw,
    )
    out = re.sub(r"\b1[3-9]\d{9}\b", "138****0000", out)
    return out


def normalize_domain(raw: str) -> str:
    cleaned = raw.strip()
    cleaned = re.sub(r"^https?://", "", cleaned, flags=re.IGNORECASE)
    cleaned = cleaned.split("/", 1)[0].split("?", 1)[0]
    return cleaned


def resolve_category(data: dict) -> Tuple[str, str]:
    if data.get("category_l1") and data.get("category_l2"):
        return str(data["category_l1"]), str(data["category_l2"])
    key = str(data.get("vuln_type_key") or data.get("vuln_type") or "").strip().lower()
    if key in CATEGORY_MAP:
        return CATEGORY_MAP[key]
    for k, pair in CATEGORY_MAP.items():
        if k in key:
            return pair
    return ("Web漏洞", "逻辑漏洞")


def ensure_three_part_title(vendor: str, feature: str, vuln_label: str, raw_title: str) -> str:
    if raw_title and raw_title.count("-") >= 2 and not re.search(r"run[_-]?[0-9a-f]{6,}", raw_title, re.I):
        return raw_title.strip()
    v = (vendor or "目标厂商").strip()
    f = (feature or "核心功能接口").strip()
    t = (vuln_label or "安全漏洞").strip()
    return f"{v}-{f}-{t}"


def render_report(data: dict) -> Tuple[str, List[str]]:
    summary = str(data.get("summary", "")).strip()
    violations = validate_summary_text(summary)

    program_name = str(data.get("program_name") or data.get("vendor") or "未指定 SRC 项目").strip()
    cat_l1, cat_l2 = resolve_category(data)
    title = ensure_three_part_title(
        str(data.get("vendor") or program_name),
        str(data.get("feature") or ""),
        str(data.get("vuln_type") or cat_l2),
        str(data.get("title") or ""),
    )
    domain = normalize_domain(str(data.get("domain") or data.get("asset") or "unknown"))
    sev_raw = str(data.get("severity") or "medium").strip().lower()
    sev_cn = SEVERITY_CN.get(sev_raw, sev_raw)
    tier = str(data.get("business_tier") or "L1").strip()
    policy_clause = str(data.get("matched_policy_clause") or "依据项目评分标准与业务影响综合定级").strip()
    sha256 = str(data.get("evidence_sha256") or "").strip()
    evidence_path = str(data.get("evidence_path") or "").strip()
    nav_path = str(data.get("navigation_path") or "首页 --> 目标功能模块 --> 触发操作").strip()

    steps = data.get("repro_steps") or []
    if not steps:
        steps = [
            f"登录测试账号，按导航路径 `{nav_path}` 进入目标功能页面。",
            "拦截并重放关键请求数据包（见下方脱敏请求/响应），构造最小化无害验证输入。",
            f"观察响应体差分结果，确认漏洞触发并核对证据摘要 `{sha256}`。",
        ]
    steps_md = "\n".join(f"{idx}. {step}" for idx, step in enumerate(steps, 1))

    raw_req = sanitize_http_packet(str(data.get("http_request") or ""))
    raw_resp = sanitize_http_packet(str(data.get("http_response") or ""))
    root_cause = str(data.get("root_cause") or "服务端未对关键业务参数与对象归属执行严格权限校验或输入边界过滤。").strip()
    fix_code = str(
        data.get("fix_code")
        or "// 伪代码示例：强制校验当前登录主体与资源归属一致\nif (resource.ownerId != currentUser.id) {\n    throw new ForbiddenException(\"Access denied\");\n}"
    ).strip()

    md = f"""# {title}

## 表单字段速填（漏洞盒子 / BILISRC 一键复制）

| 表单字段 | 填写值 |
| :--- | :--- |
| **项目名称** | {program_name} |
| **漏洞标题** | {title} |
| **漏洞域名** | `{domain}` |
| **漏洞类型** | {cat_l1} / {cat_l2} |
| **漏洞等级** | {sev_cn}（业务等级 `{tier}` · 条款依据：{policy_clause}） |

---

## 漏洞简述（不含 URL 与 Payload）

```text
{summary}
```

## 复现步骤

- **功能导航路径**：`{nav_path}`
- **证据文件路径**：`{evidence_path}`
- **证据 SHA-256**：`{sha256}`

{steps_md}

### 脱敏 HTTP 请求包
```http
{raw_req or "(请粘贴已脱敏原始 HTTP 请求)"}
```

### 脱敏 HTTP 响应包
```http
{raw_resp or "(请粘贴已脱敏关键 HTTP 响应)"}
```

## 修复建议

### 根因定位
{root_cause}

### 参考修复代码
```text
{fix_code}
```
"""
    return md, violations


def main() -> None:
    if len(sys.argv) < 2:
        print(json.dumps({"ok": False, "error": "usage: audit_helper.py <finding.json> [--strict]"}, ensure_ascii=False))
        sys.exit(1)

    strict = "--strict" in sys.argv[2:]
    data = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8", errors="ignore"))
    md, violations = render_report(data)
    if violations and strict:
        print(json.dumps({"ok": False, "violations": violations}, ensure_ascii=False))
        sys.exit(2)
    if violations:
        sys.stderr.write("VALIDATION WARNINGS:\n" + "\n".join(violations) + "\n")
    print(md)


if __name__ == "__main__":
    main()
