"""Handler v0.7.2 Programmatic Code Mode SDK (`h.py`).

Preloaded inside the persistent Python Code Mode worker (`handler-execd` / WSL)
and projected into external CLIs via Armory Projection:
- `h.http` (and top-level `get`/`post`/`sess`/`fuzz`/`batch_get`): concurrent HTTP probing & noise filtering
- `h.re`: 4 binary reverse-engineering primitives (`info`, `strings`, `symbols`, `decompile_hint`)
- `h.mcp.<server>.<tool>(**kwargs)`: on-demand RPC proxy to `127.0.0.1:6522/mcp` (L4 fault-shielded)
- `h.submit_flag(flag, evidence_path=...)`: authoritative JEV flag submission receipt
- `h.blackboard`: Sapper-v2 shared blackboard read/write (`pin`, `list`, `record_failed_hypothesis`)
"""

from __future__ import annotations

import concurrent.futures
import hashlib
import http.cookiejar as _cookiejar
import json
import os
import re as _re
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass
from typing import Any, Callable, Dict, Iterable, List, Optional

DEFAULT_TIMEOUT = 15.0
DEFAULT_EVIDENCE_DIR = os.environ.get("HANDLER_EVIDENCE_DIR", "artifacts")
DEFAULT_SERVER_URL = os.environ.get("HANDLER_SERVER_URL", "http://127.0.0.1:6522").rstrip("/")
DEFAULT_BLACKBOARD_PATH = os.environ.get(
    "HANDLER_BLACKBOARD_PATH", os.path.join(".handler", "sapper_blackboard.json")
)


@dataclass
class HttpResponse:
    url: str
    status: int
    headers: Dict[str, str]
    body: str
    elapsed_ms: int
    evidence_path: Optional[str] = None

    @property
    def ok(self) -> bool:
        return 200 <= self.status < 400

    def json(self) -> Any:
        return json.loads(self.body)

    def summary(self, preview_len: int = 240) -> str:
        snippet = self.body.replace("\n", " ")[:preview_len]
        return f"HTTP {self.status} ({self.elapsed_ms}ms, {len(self.body)}B) {self.url} :: {snippet}"


def _persist_evidence(
    method: str,
    url: str,
    status: int,
    headers: Dict[str, str],
    body: str,
    save_as: Optional[str] = None,
) -> Optional[str]:
    if not save_as:
        return None
    base_dir = DEFAULT_EVIDENCE_DIR
    os.makedirs(base_dir, exist_ok=True)
    safe_name = os.path.basename(save_as)
    path = os.path.join(base_dir, safe_name)
    record = {
        "method": method,
        "url": url,
        "status": status,
        "headers": headers,
        "length": len(body),
        "body_preview": body[:16384],
    }
    with open(path, "w", encoding="utf-8") as fh:
        json.dump(record, fh, ensure_ascii=False, indent=2)
    return path


class Session:
    """Reusable cookie-aware HTTP session with concurrent batch probing and noise filtering."""

    def __init__(
        self,
        base_url: str = "",
        headers: Optional[Dict[str, str]] = None,
        timeout: float = DEFAULT_TIMEOUT,
    ) -> None:
        self.base_url = base_url.rstrip("/")
        self.timeout = timeout
        self.default_headers: Dict[str, str] = dict(headers or {})
        self.jar = _cookiejar.CookieJar()
        self.opener = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(self.jar)
        )

    def _resolve_url(self, url: str) -> str:
        if url.startswith("http://") or url.startswith("https://") or not self.base_url:
            return url
        return f"{self.base_url}/{url.lstrip('/')}"

    def request(
        self,
        method: str,
        url: str,
        *,
        params: Optional[Dict[str, Any]] = None,
        data: Optional[Dict[str, Any] | bytes | str] = None,
        json_body: Any = None,
        headers: Optional[Dict[str, str]] = None,
        timeout: Optional[float] = None,
        save_as: Optional[str] = None,
    ) -> HttpResponse:
        full_url = self._resolve_url(url)
        if params:
            sep = "&" if "?" in full_url else "?"
            full_url = f"{full_url}{sep}{urllib.parse.urlencode(params, doseq=True)}"

        merged_headers = dict(self.default_headers)
        if headers:
            merged_headers.update(headers)

        payload_bytes: Optional[bytes] = None
        if json_body is not None:
            payload_bytes = json.dumps(json_body).encode("utf-8")
            merged_headers.setdefault("Content-Type", "application/json")
        elif isinstance(data, dict):
            payload_bytes = urllib.parse.urlencode(data, doseq=True).encode("utf-8")
            merged_headers.setdefault("Content-Type", "application/x-www-form-urlencoded")
        elif isinstance(data, str):
            payload_bytes = data.encode("utf-8")
        elif isinstance(data, bytes):
            payload_bytes = data

        req = urllib.request.Request(
            full_url,
            data=payload_bytes,
            headers=merged_headers,
            method=method.upper(),
        )
        t0 = time.monotonic()
        try:
            with self.opener.open(req, timeout=timeout or self.timeout) as resp:
                raw = resp.read()
                status = int(resp.status)
                resp_headers = {k: v for k, v in resp.headers.items()}
        except urllib.error.HTTPError as err:
            raw = err.read() if err.fp else b""
            status = int(err.code)
            resp_headers = {k: v for k, v in (err.headers.items() if err.headers else [])}
        elapsed_ms = int((time.monotonic() - t0) * 1000)
        body = raw.decode("utf-8", errors="replace")
        ev_path = _persist_evidence(method.upper(), full_url, status, resp_headers, body, save_as)
        return HttpResponse(
            url=full_url,
            status=status,
            headers=resp_headers,
            body=body,
            elapsed_ms=elapsed_ms,
            evidence_path=ev_path,
        )

    def get(self, url: str, **kwargs: Any) -> HttpResponse:
        return self.request("GET", url, **kwargs)

    def post(self, url: str, **kwargs: Any) -> HttpResponse:
        return self.request("POST", url, **kwargs)

    def batch_get(
        self,
        urls: Iterable[str],
        *,
        max_workers: int = 8,
        timeout: Optional[float] = None,
        keep_if: Optional[Callable[[HttpResponse], bool]] = None,
    ) -> List[HttpResponse]:
        """Concurrently probes multiple URLs in one Code Mode turn and filters noise locally."""
        url_list = list(urls)
        if not url_list:
            return []

        def _probe(u: str) -> Optional[HttpResponse]:
            try:
                r = self.request("GET", u, timeout=timeout or self.timeout)
                if keep_if is None or keep_if(r):
                    return r
                return None
            except Exception:
                return None

        results: List[HttpResponse] = []
        with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, min(max_workers, len(url_list)))) as pool:
            for item in pool.map(_probe, url_list):
                if item is not None:
                    results.append(item)
        return results

    def fuzz(
        self,
        url_template: str,
        candidates: Iterable[str],
        *,
        method: str = "GET",
        timeout: Optional[float] = None,
        max_workers: int = 8,
        exclude_status: Iterable[int] = (),
    ) -> List[Dict[str, Any]]:
        """Concurrently probes `{}`-templated paths/values and returns compact high-SNR summaries."""
        excluded = set(exclude_status)
        cand_list = list(candidates)

        def _one(cand: str) -> Optional[Dict[str, Any]]:
            target = (
                url_template.format(cand)
                if "{}" in url_template
                else f"{url_template.rstrip('/')}/{cand.lstrip('/')}"
            )
            try:
                resp = self.request(method, target, timeout=timeout or self.timeout)
                if resp.status in excluded:
                    return None
                return {
                    "item": cand,
                    "url": resp.url,
                    "status": resp.status,
                    "length": len(resp.body),
                    "elapsed_ms": resp.elapsed_ms,
                }
            except Exception as exc:
                return {"item": cand, "url": target, "error": str(exc)}

        results: List[Dict[str, Any]] = []
        with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, min(max_workers, max(1, len(cand_list))))) as pool:
            for item in pool.map(_one, cand_list):
                if item is not None:
                    results.append(item)
        return results


class _HttpNamespace:
    Session = Session

    @staticmethod
    def sess(
        base_url: str = "",
        headers: Optional[Dict[str, str]] = None,
        timeout: float = DEFAULT_TIMEOUT,
    ) -> Session:
        return Session(base_url=base_url, headers=headers, timeout=timeout)

    @staticmethod
    def get(url: str, **kwargs: Any) -> HttpResponse:
        return Session().get(url, **kwargs)

    @staticmethod
    def post(url: str, **kwargs: Any) -> HttpResponse:
        return Session().post(url, **kwargs)

    @staticmethod
    def batch_get(urls: Iterable[str], **kwargs: Any) -> List[HttpResponse]:
        return Session().batch_get(urls, **kwargs)

    @staticmethod
    def fuzz(url_template: str, candidates: Iterable[str], **kwargs: Any) -> List[Dict[str, Any]]:
        return Session().fuzz(url_template, candidates, **kwargs)


class _ReNamespace:
    """4 lightweight reverse-engineering primitives (`info`, `strings`, `symbols`, `xrefs`)."""

    @staticmethod
    def info(path: str) -> Dict[str, Any]:
        with open(path, "rb") as fh:
            head = fh.read(64)
        size = os.path.getsize(path)
        sha256 = hashlib.sha256(open(path, "rb").read()).hexdigest()
        fmt = "unknown"
        if head.startswith(b"\x7fELF"):
            bits = "64-bit" if len(head) > 4 and head[4] == 2 else "32-bit"
            fmt = f"ELF {bits}"
        elif head.startswith(b"MZ"):
            fmt = "PE/Windows"
        elif head.startswith(b"PK\x03\x04"):
            fmt = "ZIP/APK/JAR"
        return {"path": path, "format": fmt, "size": size, "sha256": sha256}

    @staticmethod
    def strings(path: str, min_len: int = 5, pattern: Optional[str] = None, limit: int = 80) -> List[str]:
        with open(path, "rb") as fh:
            data = fh.read()
        regex = _re.compile(rb"[\x20-\x7e]{%d,}" % max(3, min_len))
        out: List[str] = []
        pat_re = _re.compile(pattern, _re.IGNORECASE) if pattern else None
        for m in regex.finditer(data):
            s = m.group(0).decode("ascii", errors="ignore")
            if pat_re is None or pat_re.search(s):
                out.append(s)
                if len(out) >= limit:
                    break
        return out

    @staticmethod
    def symbols(path: str, limit: int = 80) -> List[str]:
        for cmd in (["nm", "-C", path], ["readelf", "-s", path]):
            try:
                proc = subprocess.run(cmd, capture_output=True, text=True, timeout=5)
                if proc.returncode == 0 and proc.stdout.strip():
                    return [ln.strip() for ln in proc.stdout.splitlines() if ln.strip()][:limit]
            except Exception:
                continue
        return []

    @staticmethod
    def xrefs(path: str, symbol: str, limit: int = 40) -> List[str]:
        return _ReNamespace.strings(path, min_len=4, pattern=_re.escape(symbol), limit=limit)


class _McpServerProxy:
    def __init__(self, server_name: str, endpoint: str) -> None:
        self._server = server_name
        self._endpoint = endpoint

    def __getattr__(self, tool_name: str) -> Callable[..., Any]:
        qualified = f"{self._server}:{tool_name}"

        def _invoke(**kwargs: Any) -> Any:
            payload = json.dumps(
                {
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "tools/call",
                    "params": {"name": qualified, "arguments": kwargs},
                }
            ).encode("utf-8")
            req = urllib.request.Request(
                self._endpoint,
                data=payload,
                headers={"Content-Type": "application/json"},
                method="POST",
            )
            with urllib.request.urlopen(req, timeout=DEFAULT_TIMEOUT) as resp:
                return json.loads(resp.read().decode("utf-8", errors="replace"))

        return _invoke


class _McpNamespace:
    def __init__(self, endpoint: Optional[str] = None) -> None:
        self._endpoint = endpoint or f"{DEFAULT_SERVER_URL}/mcp"

    def __getattr__(self, server_name: str) -> _McpServerProxy:
        return _McpServerProxy(server_name, self._endpoint)


class _BlackboardNamespace:
    """Sapper-v2 shared blackboard helper for cross-turn and cross-agent state."""

    def __init__(self, path: Optional[str] = None) -> None:
        self._path = path or DEFAULT_BLACKBOARD_PATH

    def _load(self) -> Dict[str, Any]:
        if os.path.isfile(self._path):
            try:
                with open(self._path, "r", encoding="utf-8") as fh:
                    return json.load(fh)
            except Exception:
                pass
        return {"facts": [], "failed_hypotheses": [], "evidence_paths": []}

    def _save(self, data: Dict[str, Any]) -> None:
        parent = os.path.dirname(self._path)
        if parent:
            os.makedirs(parent, exist_ok=True)
        with open(self._path, "w", encoding="utf-8") as fh:
            json.dump(data, fh, ensure_ascii=False, indent=2)

    def pin(self, fact: str, source: str = "code_mode", evidence_path: Optional[str] = None) -> Dict[str, Any]:
        data = self._load()
        entry = {"fact": fact, "source": source, "ts": int(time.time())}
        if evidence_path:
            entry["evidence_path"] = evidence_path
            if evidence_path not in data["evidence_paths"]:
                data["evidence_paths"].append(evidence_path)
        data["facts"].append(entry)
        self._save(data)
        return entry

    def record_failed_hypothesis(self, hypothesis: str, reason: str = "") -> Dict[str, Any]:
        data = self._load()
        entry = {"hypothesis": hypothesis, "reason": reason, "ts": int(time.time())}
        data["failed_hypotheses"].append(entry)
        self._save(data)
        return entry

    def snapshot(self) -> Dict[str, Any]:
        return self._load()


def submit_flag(flag: str, evidence_path: Optional[str] = None) -> Dict[str, Any]:
    """Records a deterministic local flag submission receipt."""
    os.makedirs(DEFAULT_EVIDENCE_DIR, exist_ok=True)
    receipt = {
        "flag": flag.strip(),
        "evidence_path": evidence_path,
        "submitted_at": int(time.time()),
        "status": "recorded",
    }
    receipt_path = os.path.join(DEFAULT_EVIDENCE_DIR, "flag_receipt.json")
    with open(receipt_path, "w", encoding="utf-8") as fh:
        json.dump(receipt, fh, ensure_ascii=False, indent=2)
    return receipt


http = _HttpNamespace()
re_tools = _ReNamespace()
re = re_tools  # noqa: A001 - matches `h.re` SDK contract in Handler v0.7.2
mcp = _McpNamespace()
blackboard = _BlackboardNamespace()


def sess(
    base_url: str = "",
    headers: Optional[Dict[str, str]] = None,
    timeout: float = DEFAULT_TIMEOUT,
) -> Session:
    return Session(base_url=base_url, headers=headers, timeout=timeout)


def get(url: str, **kwargs: Any) -> HttpResponse:
    return Session().get(url, **kwargs)


def post(url: str, **kwargs: Any) -> HttpResponse:
    return Session().post(url, **kwargs)


def fuzz(url_template: str, candidates: Iterable[str], **kwargs: Any) -> List[Dict[str, Any]]:
    return Session().fuzz(url_template, candidates, **kwargs)
