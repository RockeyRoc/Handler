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


class _SrcNamespace:
    """Deterministic SRC surface discovery, API inventory, identity diff, and evidence binding engine.

    Zero external dependencies beyond Python stdlib (optional Playwright if installed locally).
    Designed to offload repetitive recon, parsing, and response comparison from LLM turns into <50ms code.
    """

    _CDN_HEADER_SIGNATURES = {
        "cloudflare": ("cf-ray", "cf-cache-status", "cloudflare"),
        "akamai": ("akamai", "x-akamai-transformed", "akamaighost"),
        "fastly": ("x-served-by", "fastly", "x-fastly-request-id"),
        "cloudfront": ("x-amz-cf-id", "x-amz-cf-pop", "cloudfront"),
        "aliyun_cdn": ("eagleid", "x-swift-savetime", "tengine", "alikunlun"),
        "tencent_cdn": ("x-nws-log-uuid", "eo-cache-status"),
        "nginx_proxy": ("nginx",),
        "envoy": ("x-envoy-upstream-service-time", "envoy"),
    }

    _ROUTE_PATTERNS = [
        _re.compile(r"""['"`](/(?:api|v[0-9]+|graphql|gql|rest|rpc|internal|admin|manage|portal|auth|oauth|sso|user|account|order|pay|wallet|billing|upload|file|export|webhook|x)/[A-Za-z0-9_./:{}\-$?=&]{1,140})['"`]"""),
        _re.compile(r"""(?:axios|fetch|\$http|request|client)\s*(?:\.\s*(?:get|post|put|patch|delete|request))?\s*\(\s*['"`]((?:/|https?://)[A-Za-z0-9_./:{}\-$?=&]{2,160})['"`]"""),
        _re.compile(r"""(?:baseURL|apiBase|endpoint|url|path)\s*[:=]\s*['"`]((?:/|https?://)[A-Za-z0-9_./:{}\-$]{2,140})['"`]"""),
    ]

    _CHUNK_RE = _re.compile(
        r"""['"`]((?:/|\./)?[A-Za-z0-9_./-]*?(?:chunk|app|main|vendor|bundle|index|pages|routes)[A-Za-z0-9_.-]*\.js(?:\?[^'"`\s]*)?)['"`]"""
    )
    _SOURCEMAP_RE = _re.compile(r"""sourceMappingURL\s*=\s*([^\s'"`]+)""")
    _PARAM_RE = _re.compile(r"""[?&]([A-Za-z_][A-Za-z0-9_.-]{1,36})=""")
    _JSON_KEY_RE = _re.compile(r"""['"]([A-Za-z_][A-Za-z0-9_]{1,36})['"]\s*:""")
    _AUTH_HINT_RE = _re.compile(
        r"""\b(isAdmin|is_admin|role|roles|permission|permissions|requireAuth|authGuard|middleware|authorize|PreAuthorize|Secured|login_required|jwt_required|auth_required)\b"""
    )
    _SENSITIVE_FIELDS = {
        "email", "phone", "mobile", "id_card", "idcard", "ssn", "address", "password",
        "secret", "token", "access_token", "refresh_token", "session", "cookie",
        "bank_card", "balance", "salary", "real_name", "realname", "openid", "unionid",
    }
    _HEDGING_PHRASES = (
        "可能存在", "理论上", "疑似存在", "或许可以", "猜测", "未经验证",
        "potentially vulnerable", "might be vulnerable", "theoretically", "unverified",
    )

    @staticmethod
    def normalize_route_template(url_or_path: str) -> str:
        """Normalizes dynamic numeric/UUID/hex IDs in a URL path into `{id}` templates."""
        parsed = urllib.parse.urlparse(url_or_path)
        path = parsed.path if parsed.scheme else url_or_path.split("?", 1)[0]
        parts = []
        for seg in path.split("/"):
            if not seg:
                continue
            if _re.fullmatch(r"[0-9]+", seg):
                parts.append("{id}")
            elif _re.fullmatch(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}", seg):
                parts.append("{uuid}")
            elif _re.fullmatch(r"[0-9a-fA-F]{24,64}", seg):
                parts.append("{hex_id}")
            else:
                parts.append(seg)
        return "/" + "/".join(parts)

    def _detect_cdn_and_stack(self, headers: Dict[str, str], body: str = "") -> Dict[str, Any]:
        h_low = {k.lower(): str(v).lower() for k, v in headers.items()}
        joined = " ".join(f"{k}:{v}" for k, v in h_low.items())
        cdn_hits = []
        for vendor, markers in self._CDN_HEADER_SIGNATURES.items():
            if any(m in joined for m in markers):
                cdn_hits.append(vendor)
        stack = []
        server = h_low.get("server", "")
        powered = h_low.get("x-powered-by", "")
        body_low = body[:4096].lower()
        if "spring" in body_low or "whitelabel error page" in body_low:
            stack.append("spring-boot")
        if "next.js" in powered or "__next_data__" in body_low:
            stack.append("nextjs")
        if "express" in powered:
            stack.append("express")
        if "werkzeug" in server or "flask" in body_low:
            stack.append("flask")
        if "django" in body_low or "csrfmiddlewaretoken" in body_low:
            stack.append("django")
        if "php" in powered or "phpsessid" in h_low.get("set-cookie", ""):
            stack.append("php")
        if "openresty" in server or "nginx" in server:
            stack.append("nginx")
        if "envoy" in server or "x-envoy-upstream-service-time" in h_low:
            stack.append("envoy")
        return {
            "cdn_or_proxy": sorted(set(cdn_hits)),
            "inferred_stack": sorted(set(stack)),
            "server_header": headers.get("Server") or headers.get("server") or "",
        }

    def passive_recon(
        self,
        domain: str,
        *,
        scope_domains: Optional[List[str]] = None,
        timeout: float = 8.0,
        probe_404: bool = True,
    ) -> Dict[str, Any]:
        """Passive-first asset discovery (CT logs with fallback + header FQDN harvest + 404 layer attribution).

        Implements Scanner-Failure Discipline: failed/timed-out sources are explicitly reported
        in `degraded_sources` instead of silently looking like 0 results.
        """
        root = domain.strip().lower().removeprefix("https://").removeprefix("http://").split("/")[0]
        subdomains: set[str] = {root}
        degraded_sources: List[Dict[str, str]] = []
        header_fqdns: set[str] = set()
        layer_404: Dict[str, Any] = {}

        # 1. Passive CT log source 1: crt.sh
        ct_ok = False
        try:
            url = f"https://crt.sh/?q=%25.{urllib.parse.quote(root)}&output=json"
            req = urllib.request.Request(url, headers={"User-Agent": "Handler-SRC-Recon/0.7.3"})
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                rows = json.loads(resp.read().decode("utf-8", errors="ignore") or "[]")
                for row in rows[:2000]:
                    nv = str(row.get("name_value", ""))
                    for line in nv.splitlines():
                        h = line.strip().lower().lstrip("*.")
                        if h.endswith(f".{root}") or h == root:
                            subdomains.add(h)
            ct_ok = True
        except Exception as exc:
            degraded_sources.append({"source": "crt.sh", "reason": str(exc)[:180]})

        # 2. Passive CT fallback: CertSpotter API
        if not ct_ok:
            try:
                url = f"https://api.certspotter.com/v1/issuances?domain={urllib.parse.quote(root)}&include_subdomains=true&expand=dns_names"
                req = urllib.request.Request(url, headers={"User-Agent": "Handler-SRC-Recon/0.7.3"})
                with urllib.request.urlopen(req, timeout=timeout) as resp:
                    rows = json.loads(resp.read().decode("utf-8", errors="ignore") or "[]")
                    for row in rows[:500]:
                        for name in row.get("dns_names", []) or []:
                            h = str(name).strip().lower().lstrip("*.")
                            if h.endswith(f".{root}") or h == root:
                                subdomains.add(h)
            except Exception as exc:
                degraded_sources.append({"source": "certspotter", "reason": str(exc)[:180]})

        # 3. Single low-noise root & random-404 probe for header FQDN harvesting + 404 layer attribution
        if probe_404:
            s = Session(timeout=timeout)
            try:
                r_home = s.get(f"https://{root}/")
                r_404 = s.get(f"https://{root}/__handler_nonexistent_404_check_{int(time.time())}")
                fqdn_re = _re.compile(r"\b([a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9-]{1,63})+)\b")
                for hdr_k in ("Content-Security-Policy", "content-security-policy", "Location", "location", "Access-Control-Allow-Origin", "Link"):
                    val = r_home.headers.get(hdr_k) or ""
                    for m in fqdn_re.findall(val.lower()):
                        if m.endswith(f".{root}") or m == root:
                            header_fqdns.add(m)
                            subdomains.add(m)
                layer_404 = {
                    "home_status": r_home.status,
                    "not_found_status": r_404.status,
                    "not_found_length": len(r_404.body),
                    "home_fingerprint": self._detect_cdn_and_stack(r_home.headers, r_home.body),
                    "not_found_fingerprint": self._detect_cdn_and_stack(r_404.headers, r_404.body),
                }
            except Exception as exc:
                degraded_sources.append({"source": "https_404_probe", "reason": str(exc)[:180]})

        allowed = sorted(subdomains)
        if scope_domains:
            norm_scope = [d.strip().lower().lstrip("*.") for d in scope_domains if d.strip()]
            allowed = [h for h in allowed if any(h == sd or h.endswith(f".{sd}") for sd in norm_scope)]

        return {
            "root_domain": root,
            "subdomain_count": len(allowed),
            "subdomains": allowed[:500],
            "header_harvested_fqdns": sorted(header_fqdns),
            "layer_404_attribution": layer_404,
            "degraded_sources": degraded_sources,
        }

    def harvest_js(
        self,
        source: str | List[str],
        *,
        max_chunks: int = 40,
        timeout: float = 8.0,
    ) -> Dict[str, Any]:
        """Deep static JS / Webpack chunk / SourceMap API route & parameter harvester.

        Accepts either a local file/directory path OR one/more HTTP(S) entry URLs.
        Extracts normalized API endpoints, query/JSON parameters, auth hints, and SourceMap refs.
        """
        routes: set[str] = set()
        params: set[str] = set()
        auth_hints: set[str] = set()
        sourcemaps: set[str] = set()
        scanned_files: List[str] = []
        degraded: List[str] = []

        def _scan_text(label: str, text: str) -> None:
            scanned_files.append(label)
            for pat in self._ROUTE_PATTERNS:
                for m in pat.findall(text):
                    clean = m.strip()
                    if len(clean) >= 2 and not clean.endswith((".png", ".jpg", ".svg", ".css", ".woff", ".woff2", ".ico")):
                        routes.add(clean)
            for p in self._PARAM_RE.findall(text):
                params.add(p)
            for k in self._JSON_KEY_RE.findall(text):
                if len(k) <= 32 and k.lower() in self._SENSITIVE_FIELDS:
                    params.add(k)
            for ah in self._AUTH_HINT_RE.findall(text):
                auth_hints.add(ah)
            for sm in self._SOURCEMAP_RE.findall(text):
                sourcemaps.add(sm)

        items = [source] if isinstance(source, str) else list(source)
        http_urls: List[str] = []
        for item in items:
            if item.startswith(("http://", "https://")):
                http_urls.append(item)
            elif os.path.isdir(item):
                for walk_root, _, files in os.walk(item):
                    for fn in files:
                        if fn.endswith((".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx", ".vue", ".map", ".html")):
                            fp = os.path.join(walk_root, fn)
                            try:
                                with open(fp, "r", encoding="utf-8", errors="ignore") as fh:
                                    raw = fh.read(2_000_000)
                                if fn.endswith(".map"):
                                    try:
                                        sm_obj = json.loads(raw)
                                        for idx, src_code in enumerate(sm_obj.get("sourcesContent") or []):
                                            if isinstance(src_code, str):
                                                _scan_text(f"{fp}#src{idx}", src_code)
                                    except Exception:
                                        _scan_text(fp, raw)
                                else:
                                    _scan_text(fp, raw)
                            except Exception as exc:
                                degraded.append(f"{fp}: {exc}")
            elif os.path.isfile(item):
                try:
                    with open(item, "r", encoding="utf-8", errors="ignore") as fh:
                        _scan_text(item, fh.read(2_000_000))
                except Exception as exc:
                    degraded.append(f"{item}: {exc}")

        if http_urls:
            s = Session(timeout=timeout)
            queue: List[str] = list(http_urls)
            visited: set[str] = set()
            script_src_re = _re.compile(r"""<script[^>]+src=['"]([^'"]+)['"]""", _re.I)
            while queue and len(visited) < max_chunks:
                batch = []
                while queue and len(batch) < 8 and (len(visited) + len(batch)) < max_chunks:
                    u = queue.pop(0)
                    if u not in visited:
                        visited.add(u)
                        batch.append(u)
                if not batch:
                    break
                resps = s.batch_get(batch, max_workers=min(4, len(batch)), timeout=timeout)
                for r in resps:
                    if r.status >= 400:
                        continue
                    _scan_text(r.url, r.body)
                    for sc in script_src_re.findall(r.body):
                        full = urllib.parse.urljoin(r.url, sc)
                        if full not in visited:
                            queue.append(full)
                    for ch in self._CHUNK_RE.findall(r.body):
                        full = urllib.parse.urljoin(r.url, ch)
                        if full not in visited:
                            queue.append(full)

        normalized_routes = sorted({self.normalize_route_template(r) for r in routes})
        frontier_seed = [
            {
                "surface_key": rt,
                "risk_area": "authz" if any(k in rt.lower() for k in ("user", "order", "admin", "manage", "account", "export", "pay", "wallet")) else "input_validation",
                "vector": "identity_diff" if any(k in rt.lower() for k in ("user", "order", "admin", "manage", "account")) else "schema_and_param_check",
                "actor": "unauth",
                "status": "queued",
                "priority_score": 0.85 if any(k in rt.lower() for k in ("admin", "pay", "wallet", "oauth", "sso", "export", "upload")) else 0.65,
            }
            for rt in normalized_routes[:120]
        ]

        return {
            "scanned_count": len(scanned_files),
            "route_count": len(routes),
            "routes": sorted(routes)[:300],
            "normalized_routes": normalized_routes[:200],
            "parameters": sorted(params)[:150],
            "auth_hints": sorted(auth_hints)[:50],
            "sourcemaps": sorted(sourcemaps)[:40],
            "frontier_seed": frontier_seed,
            "degraded": degraded[:20],
        }

    def diff_identity(
        self,
        records_or_db: str | List[Dict[str, Any]],
        *,
        role_a: str = "user_a",
        role_b: str = "user_b",
        unauth: str = "unauth",
    ) -> Dict[str, Any]:
        """Zero-network-request structured authorization diff across recorded HTTP exchanges.

        Accepts either a list of exchange dicts (`role`, `method`, `url`, `status`, `headers`, `body`)
        OR a path to `.handler/handler.db` containing `traffic_evidence`.
        Identifies unauth access, cross-tenant BOLA/IDOR overlap, role BFLA gaps, sensitive field exposure,
        and public-cache leakage on private user responses.
        """
        records: List[Dict[str, Any]] = []
        if isinstance(records_or_db, str):
            import sqlite3
            if os.path.isfile(records_or_db):
                conn = sqlite3.connect(records_or_db)
                try:
                    cur = conn.execute(
                        "SELECT method, url, status_code, req_path, resp_path, source, sha256 FROM traffic_evidence ORDER BY created_at DESC LIMIT 500"
                    )
                    for method, url, status, req_p, resp_p, source, sha in cur.fetchall():
                        body = ""
                        headers: Dict[str, str] = {}
                        if resp_p and os.path.isfile(resp_p):
                            try:
                                with open(resp_p, "r", encoding="utf-8", errors="ignore") as fh:
                                    raw = fh.read(65536)
                                parts = raw.split("\r\n\r\n", 1) if "\r\n\r\n" in raw else raw.split("\n\n", 1)
                                if len(parts) == 2:
                                    for hline in parts[0].splitlines()[1:]:
                                        if ":" in hline:
                                            hk, hv = hline.split(":", 1)
                                            headers[hk.strip().lower()] = hv.strip()
                                    body = parts[1]
                                else:
                                    body = raw
                            except Exception:
                                pass
                        records.append({
                            "role": (source or unauth).lower(),
                            "method": (method or "GET").upper(),
                            "url": url or "",
                            "status": int(status or 0),
                            "headers": headers,
                            "body": body,
                            "sha256": sha or "",
                        })
                finally:
                    conn.close()
        else:
            records = list(records_or_db)

        def _flatten_json(obj: Any, prefix: str = "") -> Dict[str, Any]:
            flat: Dict[str, Any] = {}
            if isinstance(obj, dict):
                for k, v in obj.items():
                    nk = f"{prefix}.{k}" if prefix else str(k)
                    if isinstance(v, (dict, list)):
                        flat.update(_flatten_json(v, nk))
                    else:
                        flat[nk] = v
            elif isinstance(obj, list):
                for idx, v in enumerate(obj[:10]):
                    nk = f"{prefix}[{idx}]"
                    if isinstance(v, (dict, list)):
                        flat.update(_flatten_json(v, nk))
                    else:
                        flat[nk] = v
            return flat

        def _parse_flat(body: Any) -> Dict[str, Any]:
            if isinstance(body, (dict, list)):
                return _flatten_json(body)
            if isinstance(body, str):
                try:
                    return _flatten_json(json.loads(body))
                except Exception:
                    return {}
            return {}

        grouped: Dict[str, Dict[str, Dict[str, Any]]] = {}
        for rec in records:
            method = str(rec.get("method", "GET")).upper()
            url = str(rec.get("url", ""))
            tmpl = f"{method} {self.normalize_route_template(url)}"
            role = str(rec.get("role", unauth)).strip().lower()
            grouped.setdefault(tmpl, {})[role] = rec

        findings: List[Dict[str, Any]] = []
        ra, rb, ru = role_a.lower(), role_b.lower(), unauth.lower()

        for tmpl, by_role in sorted(grouped.items()):
            rec_a = by_role.get(ra)
            rec_b = by_role.get(rb)
            rec_u = by_role.get(ru)

            flat_a = _parse_flat(rec_a.get("body", "")) if rec_a else {}
            flat_b = _parse_flat(rec_b.get("body", "")) if rec_b else {}
            flat_u = _parse_flat(rec_u.get("body", "")) if rec_u else {}

            # 1. Unauthenticated access equivalence check
            if rec_a and rec_u and 200 <= int(rec_a.get("status", 0)) < 300 and 200 <= int(rec_u.get("status", 0)) < 300:
                shared_keys = sorted(set(flat_a.keys()) & set(flat_u.keys()))
                sensitive_shared = [
                    k for k in shared_keys if any(sf in k.lower() for sf in self._SENSITIVE_FIELDS)
                ]
                same_payload = bool(flat_a) and flat_a == flat_u
                if same_payload or sensitive_shared:
                    findings.append({
                        "endpoint": tmpl,
                        "category": "unauth_access",
                        "severity": "high" if sensitive_shared else "medium",
                        "reason": f"Unauthenticated request returned HTTP {rec_u.get('status')} matching {ra} response",
                        "sensitive_fields": sensitive_shared[:20],
                        "evidence_sha256": [rec_a.get("sha256", ""), rec_u.get("sha256", "")],
                    })

            # 2. Cross-tenant BOLA / IDOR or Role BFLA overlap check
            if rec_a and rec_b and 200 <= int(rec_a.get("status", 0)) < 300 and 200 <= int(rec_b.get("status", 0)) < 300:
                shared_exact = [
                    k for k in (set(flat_a.keys()) & set(flat_b.keys()))
                    if flat_a[k] == flat_b[k] and flat_a[k] not in (None, "", True, False, 0, "ok", "success")
                ]
                sensitive_exact = [
                    k for k in shared_exact if any(sf in k.lower() for sf in self._SENSITIVE_FIELDS)
                ]
                is_write = tmpl.split(" ", 1)[0] in ("POST", "PUT", "PATCH", "DELETE")
                if sensitive_exact or (flat_a and flat_a == flat_b and rec_a.get("url") == rec_b.get("url")):
                    findings.append({
                        "endpoint": tmpl,
                        "category": "bfla_role_bypass" if is_write else "bola_idor_candidate",
                        "severity": "high",
                        "reason": f"{rb} received identical/sensitive object fields as {ra} on {rec_a.get('url')}",
                        "shared_sensitive_fields": sensitive_exact[:20],
                        "shared_value_keys": sorted(shared_exact)[:20],
                        "evidence_sha256": [rec_a.get("sha256", ""), rec_b.get("sha256", "")],
                    })

            # 3. Excessive private data exposure + Public Cache header check
            for role_name, rec in by_role.items():
                hdrs = {str(k).lower(): str(v).lower() for k, v in (rec.get("headers") or {}).items()}
                flat = _parse_flat(rec.get("body", ""))
                sens = [k for k in flat if any(sf in k.lower() for sf in self._SENSITIVE_FIELDS)]
                cc = hdrs.get("cache-control", "")
                if sens and "public" in cc and "private" not in cc:
                    findings.append({
                        "endpoint": tmpl,
                        "category": "web_cache_private_data",
                        "severity": "medium",
                        "reason": f"Response for `{role_name}` contains sensitive keys with `Cache-Control: {cc}`",
                        "sensitive_fields": sens[:15],
                        "evidence_sha256": [rec.get("sha256", "")],
                    })

        return {
            "analyzed_exchanges": len(records),
            "grouped_endpoints": len(grouped),
            "finding_count": len(findings),
            "findings": findings,
        }

    def extract_source_surface(self, source_dir: str, *, max_files: int = 400) -> Dict[str, Any]:
        """Deterministic greybox route, auth-decorator, and security-review sink extractor."""
        route_res = [
            _re.compile(r"""@(?:Get|Post|Put|Delete|Patch|Request)Mapping\s*\(\s*(?:value\s*=\s*)?['"]([^'"]+)['"]"""),
            _re.compile(r"""(?:app|router)\.(?:get|post|put|delete|patch|all|use)\s*\(\s*['"]([^'"]+)['"]"""),
            _re.compile(r"""@(?:app|bp|router)\.(?:route|get|post|put|delete|patch)\s*\(\s*['"]([^'"]+)['"]"""),
            _re.compile(r"""(?:HandleFunc|Handle|GET|POST|PUT|DELETE|PATCH)\s*\(\s*['"]([^'"]+)['"]"""),
        ]
        sink_res = {
            "sql_query_concat": _re.compile(r"""(?:execute|raw|query)\s*\([^)]*(?:\+|%s|f['"]|\$\{)"""),
            "outbound_http_sink": _re.compile(r"""(?:requests\.|urllib\.request|http\.Get|axios\.|fetch\(|HttpClient)"""),
            "file_path_sink": _re.compile(r"""(?:send_file|sendFile|readFile|os\.Open|FileInputStream|open\()"""),
            "deserialization_sink": _re.compile(r"""(?:pickle\.loads|yaml\.load\(|ObjectInputStream|unserialize\(|JSON\.parseObject)"""),
            "template_render_sink": _re.compile(r"""(?:render_template_string|Template\(|Velocity\.evaluate)"""),
        }
        exts = (".py", ".js", ".ts", ".tsx", ".jsx", ".vue", ".java", ".kt", ".go", ".php", ".rb")
        skip_dirs = {".git", "node_modules", "target", "dist", "build", "__pycache__", ".venv", "vendor"}

        routes: List[Dict[str, Any]] = []
        sinks: List[Dict[str, Any]] = []
        scanned = 0

        for walk_root, dirnames, filenames in os.walk(source_dir):
            dirnames[:] = [d for d in dirnames if d not in skip_dirs]
            for fn in filenames:
                if scanned >= max_files or not fn.endswith(exts):
                    continue
                fp = os.path.join(walk_root, fn)
                rel = os.path.relpath(fp, source_dir).replace("\\", "/")
                scanned += 1
                try:
                    with open(fp, "r", encoding="utf-8", errors="ignore") as fh:
                        lines = fh.readlines()
                except Exception:
                    continue
                seen_line_routes: set[tuple[int, str]] = set()
                for idx, line in enumerate(lines, 1):
                    for rre in route_res:
                        for m in rre.findall(line):
                            if (idx, m) in seen_line_routes:
                                continue
                            seen_line_routes.add((idx, m))
                            ctx = "".join(lines[max(0, idx - 4):min(len(lines), idx + 3)])
                            has_auth = bool(self._AUTH_HINT_RE.search(ctx))
                            routes.append({
                                "route": m,
                                "file": rel,
                                "line": idx,
                                "auth_annotation_detected": has_auth,
                            })
                    for sink_kind, sre in sink_res.items():
                        if sre.search(line):
                            sinks.append({
                                "kind": sink_kind,
                                "file": rel,
                                "line": idx,
                                "snippet": line.strip()[:140],
                            })

        frontier_seed = [
            {
                "surface_key": r["route"],
                "risk_area": "authz" if not r["auth_annotation_detected"] else "input_validation",
                "vector": "missing_auth_middleware" if not r["auth_annotation_detected"] else "greybox_sink_review",
                "actor": "unauth",
                "status": "queued",
                "priority_score": 0.9 if not r["auth_annotation_detected"] else 0.7,
                "notes": f"{r['file']}:{r['line']}",
            }
            for r in routes[:100]
        ]

        return {
            "scanned_files": scanned,
            "route_count": len(routes),
            "routes": routes[:200],
            "unannotated_auth_routes": [r for r in routes if not r["auth_annotation_detected"]][:100],
            "sink_count": len(sinks),
            "sinks": sinks[:150],
            "frontier_seed": frontier_seed,
        }

    def compare_responses(
        self,
        baseline: HttpResponse,
        control: HttpResponse,
        probe: HttpResponse,
    ) -> Dict[str, Any]:
        """Three-gate structural response comparator (baseline vs benign control vs probe)."""
        len_b, len_c, len_p = len(baseline.body), len(control.body), len(probe.body)
        status_diff = (probe.status != baseline.status) and (probe.status != control.status)
        length_delta = abs(len_p - len_b)
        control_delta = abs(len_c - len_b)
        structural_anomaly = length_delta > max(64, control_delta * 3)
        timing_ratio = probe.elapsed_ms / max(1, max(baseline.elapsed_ms, control.elapsed_ms))
        return {
            "baseline": {"status": baseline.status, "len": len_b, "ms": baseline.elapsed_ms},
            "control": {"status": control.status, "len": len_c, "ms": control.elapsed_ms},
            "probe": {"status": probe.status, "len": len_p, "ms": probe.elapsed_ms},
            "status_diff": status_diff,
            "structural_anomaly": structural_anomaly,
            "timing_ratio": round(timing_ratio, 2),
            "signal_detected": bool(status_diff or structural_anomaly or timing_ratio >= 3.0),
        }

    def dedup_and_bind(
        self,
        finding: Dict[str, Any],
        existing_findings: Optional[List[Dict[str, Any]]] = None,
    ) -> Dict[str, Any]:
        """Enforces traffic evidence binding, anti-speculation phrase gate, and DUP_BETTER upgrades."""
        existing = list(existing_findings or [])
        summary = str(finding.get("summary", "")) + " " + str(finding.get("title", ""))
        hedging_hits = [p for p in self._HEDGING_PHRASES if p.lower() in summary.lower()]
        ev_refs = finding.get("evidence_refs") or finding.get("evidence_sha256") or []
        if isinstance(ev_refs, str):
            ev_refs = [ev_refs] if ev_refs.strip() else []

        gate_errors = []
        if not ev_refs:
            gate_errors.append("missing_evidence_ref: finding must bind at least one captured traffic/artifact hash")
        if hedging_hits:
            gate_errors.append(f"speculative_phrasing_blocked: {hedging_hits}")

        key = (
            self.normalize_route_template(str(finding.get("endpoint", ""))),
            str(finding.get("category", "")).strip().lower(),
        )
        score = float(finding.get("confidence_score", 0.5)) + 0.1 * len(ev_refs)
        action = "NEW"
        matched_id = None
        for prev in existing:
            pkey = (
                self.normalize_route_template(str(prev.get("endpoint", ""))),
                str(prev.get("category", "")).strip().lower(),
            )
            if pkey == key:
                prev_refs = prev.get("evidence_refs") or prev.get("evidence_sha256") or []
                prev_score = float(prev.get("confidence_score", 0.5)) + 0.1 * len(prev_refs)
                matched_id = prev.get("id")
                action = "DUP_BETTER" if score > prev_score else "DUP_SKIP"
                break

        return {
            "accepted": len(gate_errors) == 0 and action != "DUP_SKIP",
            "action": action,
            "matched_id": matched_id,
            "gate_errors": gate_errors,
            "canonical_key": f"{key[0]}::{key[1]}",
        }


http = _HttpNamespace()
re_tools = _ReNamespace()
re = re_tools  # noqa: A001 - matches `h.re` SDK contract in Handler v0.7.2
mcp = _McpNamespace()
blackboard = _BlackboardNamespace()
src = _SrcNamespace()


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
