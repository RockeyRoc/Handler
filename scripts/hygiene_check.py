#!/usr/bin/env python3
"""Handler v0.8.0 M1 GitHub Hygiene Gate (`scripts/hygiene_check.py`).

Scans staged files, explicit paths, or the tracked repository tree and returns a
non-zero exit code if any local privacy leak, absolute OS path, private hostname,
non-RFC5737 internal debug IP, or credential/secret token is detected.

Usage:
    python3 scripts/hygiene_check.py                 # scan tracked git files
    python3 scripts/hygiene_check.py --staged        # scan git staged files (pre-commit)
    python3 scripts/hygiene_check.py <path> [...]    # scan explicit files/directories
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Iterable, List, Optional, Sequence, Tuple


@dataclass
class Finding:
    file: str
    line: int
    category: str
    rule: str
    snippet: str


# Allowed RFC 5737 documentation IPs & loopback/bind placeholders
SAFE_IP_PREFIXES = (
    "127.",
    "0.0.0.0",
    "192.0.2.",
    "198.51.100.",
    "203.0.113.",
    "255.255.",
)

# Paths intentionally exempt from scanning (e.g. hygiene scanner's own regex definitions,
# vendored lockfiles, binary assets, or test fixture definitions explicitly marked).
SKIP_DIRS = {
    ".git",
    "target",
    "node_modules",
    "dist",
    "dist-bundle",
    ".handler",
    ".handler-dev",
    "__pycache__",
    "artifacts",
    "reference",
    "参考",
}

SKIP_EXTENSIONS = {
    ".png",
    ".jpg",
    ".jpeg",
    ".gif",
    ".ico",
    ".icns",
    ".webp",
    ".woff",
    ".woff2",
    ".ttf",
    ".otf",
    ".zip",
    ".zst",
    ".tar",
    ".gz",
    ".exe",
    ".dll",
    ".so",
    ".dylib",
    ".pdf",
    ".db",
    ".db-wal",
    ".db-shm",
    ".lock",
}

SKIP_REL_FILES = {
    "scripts/hygiene_check.py",
    "Cargo.lock",
    "apps/handler-desktop/package-lock.json",
}

INLINE_ALLOW_MARKER = "hygiene:allow"

# High-severity blocking rules matching design-v0-8-0.md §2.2
RULES: Sequence[Tuple[str, str, re.Pattern[str]]] = (
    (
        "local_abs_path",
        "Windows drive absolute path (Users/Projects/Work/Desktop/Documents)",
        re.compile(r"[A-Za-z]:\\(?:Users|Projects|Work|Desktop|Documents|Downloads|Security)\\[^\s\"'`<>]+"),
    ),
    (
        "local_abs_path",
        "macOS home path (/Users/<name>/)",
        re.compile(r"(?<![A-Za-z0-9_])/Users/[a-zA-Z0-9._-]+/"),
    ),
    (
        "local_abs_path",
        "Linux home path (/home/<name>/)",
        re.compile(r"(?<![A-Za-z0-9_])/home/(?!user/|runner/|ubuntu/|demo/|alice/|bob/|test/|tester/|operator/|operator1/|pwn/)[a-zA-Z0-9._-]+/"),
    ),
    (
        "local_abs_path",
        "WSL file URI (file:///mnt/<drive>/)",
        re.compile(r"file:///mnt/[a-z]/", re.IGNORECASE),
    ),
    (
        "local_abs_path",
        "WSL UNC network path (\\\\wsl.localhost\\<distro>\\...)",
        re.compile(r"\\\\wsl\.localhost\\[A-Za-z0-9._-]+\\", re.IGNORECASE),
    ),
    (
        "local_hostname",
        "Windows auto-generated machine hostname (LAPTOP-/DESKTOP-)",
        re.compile(r"\b(?:LAPTOP|DESKTOP)-[A-Z0-9]{4,}\b"),
    ),
    (
        "secret_credential",
        "OpenAI/Anthropic/GitHub/AWS API key literal",
        re.compile(
            r"\b(?:sk-(?:proj-|ant-)?[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{24,}|AKIA[0-9A-Z]{16})\b"
        ),
    ),
    (
        "secret_credential",
        "Private key header block",
        re.compile(r"-----BEGIN (?:RSA |EC |OPENSSH |DSA )?PRIVATE KEY-----"),
    ),
    (
        "secret_credential",
        "Hardcoded JWT token",
        re.compile(r"\beyJ[A-Za-z0-9_-]{12,}\.eyJ[A-Za-z0-9_-]{12,}\.[A-Za-z0-9_-]{12,}\b"),
    ),
    (
        "secret_credential",
        "Hardcoded real Bearer/Cookie credential",
        re.compile(
            r"(?i)\b(?:Authorization:\s*Bearer\s+(?!<|YOUR_|REDACTED|TEST_|DUMMY|EXAMPLE|TOKEN)[A-Za-z0-9._-]{24,}|Cookie:\s*(?:SESSDATA|JSESSIONID|sessionid|connect\.sid)=[A-Za-z0-9%_.-]{16,})"
        ),
    ),
)

PRIVATE_IPV4_RE = re.compile(
    r"\b(?:10\.(?:\d{1,3}\.){2}\d{1,3}|172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3}|192\.168\.\d{1,3}\.\d{1,3})\b"
)

# Private config residuals forbidden in top-level public docs
PUBLIC_DOC_FILES = {"README.md", "CHANGELOG.md"}
PRIVATE_DOC_RESIDUAL_RE = re.compile(
    r"(?:SESSDATA=[A-Za-z0-9%_-]{8,}|C:\\Users\\[^<\s\\]+|/mnt/[c-z]/(?:Users|Projects|AI)/)",
    re.IGNORECASE,
)


def is_safe_placeholder_line(line: str) -> bool:
    if INLINE_ALLOW_MARKER in line:
        return True
    # Allow explicit generic placeholder syntax such as C:\Users\<user>\...
    if "<user>" in line.lower() or "<username>" in line.lower() or "<user_home>" in line.lower():
        return True
    return False


def is_test_or_fixture_path(rel_path: str) -> bool:
    norm = rel_path.replace("\\", "/")
    return (
        "/tests/" in norm
        or norm.endswith("_test.rs")
        or norm.endswith("_tests.rs")
        or norm.endswith(".test.ts")
        or norm.endswith(".spec.ts")
    )


def scan_file(path: Path, repo_root: Optional[Path] = None) -> List[Finding]:
    findings: List[Finding] = []
    rel = (
        str(path.relative_to(repo_root)).replace("\\", "/")
        if repo_root is not None and path.is_relative_to(repo_root)
        else str(path).replace("\\", "/")
    )
    if rel in SKIP_REL_FILES:
        return findings
    if path.suffix.lower() in SKIP_EXTENSIONS:
        return findings

    try:
        raw = path.read_bytes()
    except OSError:
        return findings

    if b"\x00" in raw[:8192]:
        return findings

    text = raw.decode("utf-8", errors="replace")
    is_public_doc = (
        path.name in PUBLIC_DOC_FILES
        or path.name.startswith("RELEASE_")
        or path.name.startswith("UPDATE_")
    )
    is_test = is_test_or_fixture_path(rel)

    for idx, line in enumerate(text.splitlines(), start=1):
        if is_safe_placeholder_line(line):
            continue

        for category, rule_name, pattern in RULES:
            # Allow synthetic unit-test paths under /tmp/handler-test or alice/demo in test suites,
            # while ALWAYS blocking real usernames, real machine names, and credentials.
            m = pattern.search(line)
            if not m:
                continue
            matched = m.group(0)
            if category == "local_abs_path":
                low = line.lower()
                is_inline_test = is_test or "docker_server.rs" in rel
                if is_inline_test and any(
                    tok in low
                    for tok in (
                        "\\users\\alice",
                        "\\users\\demo",
                        "\\users\\test",
                        "\\users\\user",
                        "\\users\\operator",
                        "\\home\\alice",
                        "/users/alice/",
                        "/users/demo/",
                        "/users/test/",
                        "/tmp/handler-test",
                    )
                ):
                    continue
                if "handler-core/src/paths.rs" in rel or "handler-core/src/config.rs" in rel:
                    if any(tok in low for tok in ("operator1", "alice", "demo", "<user")):
                        continue
            if category == "secret_credential":
                low = rel.lower()
                if is_test or "src-tauri/src/lib.rs" in rel or "addsshhostmodal.tsx" in low:
                    if any(
                        tok in line
                        for tok in (
                            "EXAMPLE",
                            "SECRET_LAB_KEY_BODY",
                            "MIIEpAIBAAKCAQEAtestkeydata",
                            "sk-test-",
                            "tok_live_secret_",
                            "tok_live_1234567890abcdef",
                            "supersecretcookie999",
                            "eyJhbGciOiJub25lIi",
                            "eyJzdWIiOiIxMjM0NTY3ODkwIn0",
                            "-----BEGIN OPENSSH PRIVATE KEY----- ...",
                        )
                    ):
                        continue
            findings.append(
                Finding(
                    file=rel,
                    line=idx,
                    category=category,
                    rule=rule_name,
                    snippet=line.strip()[:160],
                )
            )

        # Check private debug IPv4 in public docs / release notes / default configs
        if is_public_doc or path.name == "handler.toml":
            for m_ip in PRIVATE_IPV4_RE.finditer(line):
                ip = m_ip.group(0)
                if not any(ip.startswith(pref) for pref in SAFE_IP_PREFIXES):
                    findings.append(
                        Finding(
                            file=rel,
                            line=idx,
                            category="private_ip",
                            rule="Hardcoded non-RFC5737 private IPv4 address",
                            snippet=line.strip()[:160],
                        )
                    )

        if is_public_doc:
            m_priv = PRIVATE_DOC_RESIDUAL_RE.search(line)
            if m_priv:
                findings.append(
                    Finding(
                        file=rel,
                        line=idx,
                        category="private_doc_residual",
                        rule="Unredacted local path or private credential in public doc",
                        snippet=line.strip()[:160],
                    )
                )

    return findings


def collect_git_files(repo_root: Path, staged: bool) -> List[Path]:
    cmd = ["git", "-C", str(repo_root), "diff", "--cached", "--name-only", "--diff-filter=ACM"]
    if not staged:
        cmd = ["git", "-C", str(repo_root), "ls-files"]
    proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        return list(walk_files(repo_root))
    out: List[Path] = []
    for line in proc.stdout.splitlines():
        rel = line.strip()
        if not rel:
            continue
        p = repo_root / rel
        if p.is_file():
            out.append(p)
    return out


def walk_files(root: Path) -> Iterable[Path]:
    if root.is_file():
        yield root
        return
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = [d for d in dirnames if d not in SKIP_DIRS]
        for fname in filenames:
            yield Path(dirpath) / fname


def run_gitleaks_if_available(repo_root: Path, staged: bool) -> Optional[str]:
    if not shutil.which("gitleaks"):
        return None
    cmd = (
        ["gitleaks", "protect", "--staged", "--no-banner", "--redact"]
        if staged
        else ["gitleaks", "detect", "--no-git", "--no-banner", "--redact", "--source", str(repo_root)]
    )
    proc = subprocess.run(cmd, cwd=str(repo_root), capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        return (proc.stdout + "\n" + proc.stderr).strip()
    return None


def main(argv: Sequence[str]) -> int:
    parser = argparse.ArgumentParser(description="Handler M1 GitHub Hygiene Gate")
    parser.add_argument("--staged", action="store_true", help="Scan only git staged files")
    parser.add_argument("--no-gitleaks", action="store_true", help="Skip optional gitleaks check")
    parser.add_argument("paths", nargs="*", help="Explicit files or directories to scan")
    args = parser.parse_args(argv)

    repo_root = Path(__file__).resolve().parent.parent
    files: List[Path] = []
    if args.paths:
        for raw in args.paths:
            p = Path(raw).resolve()
            files.extend(walk_files(p))
    else:
        files = collect_git_files(repo_root, staged=args.staged)

    all_findings: List[Finding] = []
    for f in files:
        all_findings.extend(scan_file(f, repo_root=repo_root if not args.paths else None))

    gitleaks_err: Optional[str] = None
    if not args.no_gitleaks and not args.paths:
        gitleaks_err = run_gitleaks_if_available(repo_root, staged=args.staged)

    if all_findings or gitleaks_err:
        print(f"[HYGIENE BLOCKED] Found {len(all_findings)} violation(s):", file=sys.stderr)
        for item in all_findings[:80]:
            print(
                f"  - {item.file}:{item.line} [{item.category}] {item.rule}\n"
                f"    {item.snippet}",
                file=sys.stderr,
            )
        if len(all_findings) > 80:
            print(f"  ... and {len(all_findings) - 80} more.", file=sys.stderr)
        if gitleaks_err:
            print(f"[HYGIENE BLOCKED] gitleaks reported leaks:\n{gitleaks_err}", file=sys.stderr)
        return 1

    print(f"[HYGIENE OK] Scanned {len(files)} file(s): zero local paths, hostnames, or secrets detected.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
