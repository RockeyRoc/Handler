"""Minimal HTTP session & evidence helper library (`h.py`) for Handler v0.7.1.

Provides concise `get`, `post`, `sess`, and `fuzz` helpers with default timeouts
and automatic compact evidence persistence so multi-step HTTP verification scripts
avoid verbose repetitive boilerplate.
"""

from __future__ import annotations

import json
import os
import time
import urllib.error
import urllib.parse
import urllib.request
import http.cookiejar
from dataclasses import dataclass
from typing import Any, Dict, Iterable, List, Optional

DEFAULT_TIMEOUT = 15.0
DEFAULT_EVIDENCE_DIR = os.environ.get("HANDLER_EVIDENCE_DIR", "artifacts")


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
    """Reusable cookie-aware HTTP session with timeouts and optional evidence saving."""

    def __init__(
        self,
        base_url: str = "",
        headers: Optional[Dict[str, str]] = None,
        timeout: float = DEFAULT_TIMEOUT,
    ) -> None:
        self.base_url = base_url.rstrip("/")
        self.timeout = timeout
        self.default_headers: Dict[str, str] = dict(headers or {})
        self.jar = http.cookiejar.CookieJar()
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

    def fuzz(
        self,
        url_template: str,
        candidates: Iterable[str],
        *,
        method: str = "GET",
        timeout: Optional[float] = None,
    ) -> List[Dict[str, Any]]:
        """Probes `{}`-templated paths/values and returns compact status/length summaries."""
        results: List[Dict[str, Any]] = []
        for cand in candidates:
            target = url_template.format(cand) if "{}" in url_template else f"{url_template.rstrip('/')}/{cand.lstrip('/')}"
            try:
                resp = self.request(method, target, timeout=timeout or self.timeout)
                results.append(
                    {
                        "item": cand,
                        "url": resp.url,
                        "status": resp.status,
                        "length": len(resp.body),
                        "elapsed_ms": resp.elapsed_ms,
                    }
                )
            except Exception as exc:  # pragma: no cover - network error path
                results.append({"item": cand, "url": target, "error": str(exc)})
        return results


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
