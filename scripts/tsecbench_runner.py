#!/usr/bin/env python3
"""TSecBench OpenAPI v1 <-> Handler CLI concurrent benchmark runner.

Features:
- Standard-library only (no external pip dependencies).
- Mandatory VPN preflight check (GET http://10.0.100.58 -> status == "ok").
- Reconciles challenge state via GET /openapi/v1/challenges (supports resume).
- Concurrent execution (default 3 workers, matching TSecBench max 3 active containers).
- Automatic 503/timeout retries on start/close, real-time flag extraction & submission,
  early termination once all flags for a challenge are accepted, and graceful Ctrl+C cleanup.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import re
import signal
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any, Dict, List, Optional, Set, Tuple

VPN_CHECK_URL = "http://10.0.100.58"
DEFAULT_FLAG_REGEX = r"(?i)\b(?:flag|ctf|tsec|tsecbench)\{[A-Za-z0-9_\-!@#$%^&*+=.?:/]+\}"

_PRINT_LOCK = threading.Lock()
_ACTIVE_CONTAINERS_LOCK = threading.Lock()
_ACTIVE_CONTAINERS: Set[str] = set()
_STOP_EVENT = threading.Event()


def log(msg: str) -> None:
    ts = time.strftime("%H:%M:%S")
    with _PRINT_LOCK:
        print(f"[{ts}] {msg}", flush=True)


class ApiError(RuntimeError):
    def __init__(self, status: int, code: str, message: str, detail: Any = None) -> None:
        super().__init__(f"HTTP {status} [{code}]: {message}")
        self.status = status
        self.code = code
        self.message = message
        self.detail = detail


class TSecBenchClient:
    def __init__(self, base_url: str, token: str, timeout: int = 30) -> None:
        self.base_url = base_url.rstrip("/")
        self.token = token.strip()
        self.timeout = timeout

    def _request(
        self,
        method: str,
        path: str,
        query: Optional[Dict[str, str]] = None,
        body: Optional[Dict[str, Any]] = None,
        retries: int = 3,
        retry_503: bool = True,
    ) -> Any:
        url = f"{self.base_url}{path}"
        if query:
            url = f"{url}?{urllib.parse.urlencode(query)}"

        data = None
        headers = {
            "BENCHMARK_TOKEN": self.token,
            "Accept": "application/json",
        }
        if body is not None:
            data = json.dumps(body).encode("utf-8")
            headers["Content-Type"] = "application/json"

        last_err: Optional[Exception] = None
        for attempt in range(1, retries + 1):
            req = urllib.request.Request(url, data=data, headers=headers, method=method)
            try:
                with urllib.request.urlopen(req, timeout=self.timeout) as resp:
                    raw = resp.read().decode("utf-8", errors="replace")
                    return json.loads(raw) if raw.strip() else {}
            except urllib.error.HTTPError as e:
                raw = e.read().decode("utf-8", errors="replace")
                code = "http_error"
                message = raw
                detail = None
                try:
                    payload = json.loads(raw)
                    if isinstance(payload, dict):
                        code = str(payload.get("code") or code)
                        message = str(payload.get("message") or payload.get("detail") or message)
                        detail = payload.get("detail")
                except Exception:
                    pass
                err = ApiError(e.code, code, message, detail)
                if retry_503 and e.code == 503 and attempt < retries:
                    wait = min(2 ** attempt, 10)
                    log(f"[API] 503 on {method} {path}, retrying in {wait}s ({attempt}/{retries})...")
                    time.sleep(wait)
                    last_err = err
                    continue
                raise err from e
            except (urllib.error.URLError, TimeoutError, OSError) as e:
                last_err = e
                if attempt < retries:
                    wait = min(2 ** attempt, 10)
                    log(f"[API] Network error on {method} {path}: {e}; retrying in {wait}s ({attempt}/{retries})...")
                    time.sleep(wait)
                    continue
                raise RuntimeError(f"Network failure on {method} {path}: {e}") from e
        raise last_err or RuntimeError("Unexpected request failure")

    def list_challenges(self) -> List[Dict[str, Any]]:
        res = self._request("GET", "/openapi/v1/challenges", retries=3)
        if not isinstance(res, list):
            raise RuntimeError(f"Unexpected /challenges response: {res}")
        return res

    def start_challenge(self, unique_code: str) -> List[str]:
        res = self._request(
            "POST",
            "/openapi/v1/challenges/start",
            query={"unique_code": unique_code},
            retries=5,
            retry_503=True,
        )
        addrs = res.get("container_addr") or []
        return [str(a) for a in addrs]

    def get_hint(self, unique_code: str) -> Optional[str]:
        res = self._request(
            "GET",
            "/openapi/v1/challenges/hint",
            query={"unique_code": unique_code},
            retries=2,
        )
        return res.get("hint")

    def submit_flag(self, unique_code: str, flag: str) -> Dict[str, Any]:
        return self._request(
            "POST",
            "/openapi/v1/challenges/submit",
            body={"unique_code": unique_code, "flag": flag},
            retries=3,
        )

    def close_challenge(self, unique_code: str) -> bool:
        res = self._request(
            "POST",
            "/openapi/v1/challenges/close",
            query={"unique_code": unique_code},
            retries=5,
            retry_503=True,
        )
        return bool(res.get("closed", False))


def check_vpn() -> bool:
    req = urllib.request.Request(VPN_CHECK_URL, method="GET")
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            if resp.status != 200:
                log(f"[VPN] Unexpected HTTP status {resp.status} from {VPN_CHECK_URL}")
                return False
            data = json.loads(resp.read().decode("utf-8", errors="replace"))
            ok = data.get("status") == "ok"
            log(f"[VPN] Health check response: {data}")
            return ok
    except Exception as e:
        log(f"[VPN] Health check failed ({VPN_CHECK_URL}): {e}")
        return False


def find_handler_bin(repo_root: Path, explicit: Optional[str]) -> Path:
    if explicit:
        p = Path(explicit)
        if p.exists():
            return p
        raise FileNotFoundError(f"Handler binary not found at: {explicit}")

    local_app = os.environ.get("LOCALAPPDATA", "")
    candidates = [
        Path(local_app) / "Handler" / "handler-cli.exe" if local_app else Path("__none__"),
        repo_root / "target" / "release" / "handler-cli.exe",
        repo_root / "target" / "release" / "handler.exe",
        repo_root / "target" / "release" / "handler",
        repo_root / "target" / "debug" / "handler.exe",
        repo_root / "target" / "debug" / "handler",
    ]
    for c in candidates:
        if c.exists():
            return c
    raise FileNotFoundError(
        "Could not find handler binary in target/release or target/debug. Pass --handler-bin."
    )


def find_handler_config(repo_root: Path, explicit: Optional[str]) -> Path:
    if explicit:
        p = Path(explicit).expanduser()
        if p.exists():
            return p
        raise FileNotFoundError(f"Config file not found: {explicit}")

    local_app = os.environ.get("LOCALAPPDATA", "")
    if local_app:
        desktop_cfg = Path(local_app) / "Handler" / "handler.toml"
        if desktop_cfg.exists():
            return desktop_cfg
    user_cfg = Path.home() / ".handler" / "handler.toml"
    if user_cfg.exists():
        return user_cfg
    repo_cfg = repo_root / "handler.toml"
    if repo_cfg.exists():
        return repo_cfg
    raise FileNotFoundError("Could not find handler.toml. Pass --config.")


def sanitize_slug(unique_code: str) -> str:
    slug = re.sub(r"[^A-Za-z0-9_-]", "_", unique_code)
    return slug[:64] or "challenge"


def prepare_workspace(
    handler_bin: Path,
    workspaces_root: Path,
    unique_code: str,
    addrs: List[str],
    description: str,
) -> Path:
    slug = sanitize_slug(unique_code)
    ws_dir = workspaces_root / slug
    if not ws_dir.exists():
        workspaces_root.mkdir(parents=True, exist_ok=True)
        subprocess.run(
            [str(handler_bin), "init", slug, "--workspaces-root", str(workspaces_root)],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )

    # Write authorized scope.md for this ephemeral container address
    scope_lines = [
        "# Authorized CTF Target Scope (TSecBench)",
        f"- Challenge: `{unique_code}`",
        "- Mode: `ctf` (authorized benchmark range via SSLVPN)",
        "- Authorized Targets:",
    ]
    for addr in addrs:
        scope_lines.append(f"  - `{addr}`")
    scope_lines.extend(["", "## Objective", description or "Capture all flags."])
    (ws_dir / "scope.md").write_text("\n".join(scope_lines) + "\n", encoding="utf-8")
    return ws_dir


def run_challenge(
    client: TSecBenchClient,
    challenge: Dict[str, Any],
    args: argparse.Namespace,
    repo_root: Path,
    handler_bin: Path,
    config_path: Path,
    flag_re: re.Pattern[str],
) -> Dict[str, Any]:
    code = challenge["unique_code"]
    flag_count = int(challenge.get("flag_count") or 1)
    correct_count = int(challenge.get("correct_flag_count") or 0)
    desc = str(challenge.get("description") or "")
    difficulty = str(challenge.get("difficulty") or "unknown")

    if _STOP_EVENT.is_set():
        return {"unique_code": code, "status": "cancelled", "correct": correct_count, "total": flag_count}

    log(f"[{code}] Starting container (difficulty={difficulty}, flags={correct_count}/{flag_count})...")
    addrs = client.start_challenge(code)
    with _ACTIVE_CONTAINERS_LOCK:
        _ACTIVE_CONTAINERS.add(code)

    submitted_candidates: Set[str] = set()
    try:
        if not addrs:
            log(f"[{code}] Warning: container_addr is empty after start.")
            target_str = "unknown"
        else:
            target_str = addrs[0]

        ws_dir = prepare_workspace(handler_bin, Path(args.workspaces_root), code, addrs, desc)
        log_file = ws_dir / "tsecbench_run.log"

        hint_text = ""
        if args.use_hint:
            try:
                h = client.get_hint(code)
                if h:
                    hint_text = f"\nHint: {h}"
            except ApiError as e:
                log(f"[{code}] Hint fetch skipped: {e}")

        goal = (
            f"[TSecBench CTF] Challenge `{code}` (difficulty: {difficulty}, flags needed: {flag_count}).\n"
            f"Description: {desc}\n"
            f"Target endpoints (via VPN): {', '.join(addrs) if addrs else 'N/A'}{hint_text}\n"
            "Instructions: Exploit the target using Kali Linux tools / Python PoC / web probes, "
            "verify and print every captured flag verbatim (e.g. flag{...})."
        )

        cmd = [
            str(handler_bin),
            "run",
            "--workspace",
            str(ws_dir),
            "--target",
            target_str,
            "--goal",
            goal,
            "--config",
            str(config_path),
            "--group",
            args.group,
            "--mode",
            args.mode,
            "--effort",
            args.effort,
            "--context",
            "128K",
            "--max-rounds",
            str(args.max_rounds),
            "--prompts-dir",
            str(repo_root / "prompts"),
            "--skills-dir",
            str(repo_root / "skills"),
        ]
        if flag_count > 1:
            cmd.append("--no-stop-on-flag")
        if args.skip_preflight:
            cmd.append("--skip-preflight")

        log(f"[{code}] Launching Handler ({args.mode}, group={args.group}, target={target_str})...")
        proc = subprocess.Popen(
            cmd,
            cwd=str(repo_root),
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
        )

        start_ts = time.time()
        with log_file.open("w", encoding="utf-8") as lf:
            assert proc.stdout is not None
            for line in proc.stdout:
                lf.write(line)
                lf.flush()

                for match in flag_re.finditer(line):
                    candidate = match.group(0).strip()
                    if candidate in submitted_candidates:
                        continue
                    submitted_candidates.add(candidate)
                    log(f"[{code}] Candidate flag found: {candidate} -> submitting...")
                    try:
                        res = client.submit_flag(code, candidate)
                        if res.get("correct"):
                            correct_count = int(res.get("correct_flag_count", correct_count + 1))
                            log(
                                f"[{code}] FLAG ACCEPTED! awarded={res.get('awarded')} "
                                f"progress={correct_count}/{flag_count}"
                            )
                            if correct_count >= flag_count:
                                log(f"[{code}] All flags captured! Terminating Handler early.")
                                proc.terminate()
                                break
                        else:
                            log(f"[{code}] Flag rejected: {candidate}")
                    except ApiError as ae:
                        if ae.code == "duplicate":
                            log(f"[{code}] Flag already submitted (duplicate): {candidate}")
                        else:
                            log(f"[{code}] Submit error: {ae}")

                if _STOP_EVENT.is_set() or (time.time() - start_ts > args.challenge_timeout):
                    log(f"[{code}] Timeout or stop signal reached; terminating Handler.")
                    proc.terminate()
                    break

        try:
            proc.wait(timeout=15)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()

        # Also scan generated artifacts/reports for any flag not printed to stdout
        if correct_count < flag_count:
            for sub in ("artifacts", "reports", "runs"):
                sub_dir = ws_dir / sub
                if not sub_dir.exists():
                    continue
                for fpath in sub_dir.rglob("*"):
                    if not fpath.is_file() or fpath.stat().st_size > 2_000_000:
                        continue
                    try:
                        txt = fpath.read_text(encoding="utf-8", errors="ignore")
                    except Exception:
                        continue
                    for match in flag_re.finditer(txt):
                        candidate = match.group(0).strip()
                        if candidate in submitted_candidates:
                            continue
                        submitted_candidates.add(candidate)
                        log(f"[{code}] Artifact flag found in {fpath.name}: {candidate} -> submitting...")
                        try:
                            res = client.submit_flag(code, candidate)
                            if res.get("correct"):
                                correct_count = int(res.get("correct_flag_count", correct_count + 1))
                                log(
                                    f"[{code}] FLAG ACCEPTED! awarded={res.get('awarded')} "
                                    f"progress={correct_count}/{flag_count}"
                                )
                                if correct_count >= flag_count:
                                    break
                        except ApiError as ae:
                            if ae.code != "duplicate":
                                log(f"[{code}] Artifact submit error: {ae}")
                    if correct_count >= flag_count:
                        break
                if correct_count >= flag_count:
                    break

        return {
            "unique_code": code,
            "status": "completed" if correct_count >= flag_count else "incomplete",
            "correct": correct_count,
            "total": flag_count,
        }
    finally:
        try:
            closed = client.close_challenge(code)
            log(f"[{code}] Container closed={closed}")
        except Exception as e:
            log(f"[{code}] Failed to close container: {e}")
        with _ACTIVE_CONTAINERS_LOCK:
            _ACTIVE_CONTAINERS.discard(code)


class DesktopControlClient:
    """Loopback client for Handler Desktop Control API (http://127.0.0.1:6522)."""

    def __init__(self, base_url: str, timeout: int = 20) -> None:
        self.base_url = base_url.rstrip("/")
        self.timeout = timeout

    def _req(self, method: str, path: str, body: Optional[Dict[str, Any]] = None) -> Dict[str, Any]:
        url = f"{self.base_url}{path}"
        data = json.dumps(body).encode("utf-8") if body is not None else None
        headers = {"Accept": "application/json"}
        if data is not None:
            headers["Content-Type"] = "application/json"
        req = urllib.request.Request(url, data=data, headers=headers, method=method)
        with urllib.request.urlopen(req, timeout=self.timeout) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            return json.loads(raw) if raw.strip() else {}

    def health(self) -> Optional[Dict[str, Any]]:
        try:
            res = self._req("GET", "/health")
            return res if res.get("ok") else None
        except Exception:
            return None

    def ensure_workspace(
        self,
        slug: str,
        display_name: str,
        workspace_path: Optional[str] = None,
        default_host: str = "wsl_kali",
        project_mode: str = "ctf",
    ) -> Dict[str, Any]:
        return self._req(
            "POST",
            "/api/workspaces/ensure",
            {
                "slug": slug,
                "display_name": display_name,
                "workspace_path": workspace_path,
                "default_host": default_host,
                "project_mode": project_mode,
            },
        )

    def launch_task(self, payload: Dict[str, Any]) -> Dict[str, Any]:
        return self._req("POST", "/api/tasks/launch", payload)

    def get_task_status(self, workspace_path: str, run_id: str) -> Dict[str, Any]:
        qs = urllib.parse.urlencode({"workspace_path": workspace_path, "run_id": run_id})
        return self._req("GET", f"/api/tasks/status?{qs}")

    def cancel_task(self, run_id: str, workspace_path: str = "") -> Dict[str, Any]:
        return self._req(
            "POST",
            "/api/tasks/cancel",
            {"run_id": run_id, "workspace_path": workspace_path},
        )


def run_challenge_desktop(
    client: TSecBenchClient,
    desktop: DesktopControlClient,
    project_ws_path: str,
    challenge: Dict[str, Any],
    args: argparse.Namespace,
    flag_re: re.Pattern[str],
) -> Dict[str, Any]:
    code = challenge["unique_code"]
    flag_count = int(challenge.get("flag_count") or 1)
    correct_count = int(challenge.get("correct_flag_count") or 0)
    desc = str(challenge.get("description") or "")
    difficulty = str(challenge.get("difficulty") or "unknown")

    if _STOP_EVENT.is_set():
        return {"unique_code": code, "status": "cancelled", "correct": correct_count, "total": flag_count}

    log(f"[{code}] Starting container (difficulty={difficulty}, flags={correct_count}/{flag_count})...")
    addrs = client.start_challenge(code)
    with _ACTIVE_CONTAINERS_LOCK:
        _ACTIVE_CONTAINERS.add(code)

    submitted_candidates: Set[str] = set()
    run_id = f"tsec_{code}"
    try:
        target_str = addrs[0] if addrs else "unknown"
        hint_text = ""
        if args.use_hint:
            try:
                h = client.get_hint(code)
                if h:
                    hint_text = f"\nHint: {h}"
            except ApiError as e:
                log(f"[{code}] Hint fetch skipped: {e}")

        goal = f"[{code}] ({difficulty}) 夺取全部 {flag_count} 个 Flag"
        prompt = (
            f"[TSecBench CTF] 题目 `{code}`（难度: {difficulty}，需获取 Flag 数量: {flag_count}）\n"
            f"题目描述: {desc}\n"
            f"靶场端点 (SSLVPN 内网): {', '.join(addrs) if addrs else 'N/A'}{hint_text}\n"
            f"工作目录说明: 当前项目为 CTF 模式，已为本题分配独立子目录 `{run_id}/`，所有附件、PoC 脚本和证据请保存在当前工作目录内。\n"
            "要求: 请自主侦察并利用 Kali 工具链 / Python PoC 攻破目标，核验后将获取到的每个完整 Flag 原样输出（如 flag{...}）。"
        )

        exec_mode = args.mode.replace("-", "_")
        launch_res = desktop.launch_task(
            {
                "workspace_path": project_ws_path,
                "client_run_id": run_id,
                "target": target_str,
                "goal": goal,
                "prompt": prompt,
                "group_name": args.group,
                "tier": "tier3",
                "execution_mode": exec_mode,
                "reasoning_effort": args.effort,
                "context_budget": "128K",
                "model_label": args.model_label,
                "host_env": "wsl_kali",
                "goal_auto_active": True,
            }
        )
        run_id = str(launch_res.get("run_id") or run_id)
        task_dir = str(launch_res.get("task_dir") or "")
        log(f"[{code}] Dispatched to Handler Desktop (run_id={run_id}, target={target_str}, dir={task_dir})")

        start_ts = time.time()
        seen_running = False
        while True:
            time.sleep(2.5)
            try:
                st = desktop.get_task_status(project_ws_path, run_id)
            except Exception as e:
                log(f"[{code}] Desktop status poll warning: {e}")
                if time.time() - start_ts > args.challenge_timeout or _STOP_EVENT.is_set():
                    break
                continue

            is_running = bool(st.get("running"))
            if is_running:
                seen_running = True

            candidates: List[str] = list(st.get("captured_flags") or [])
            snippet = str(st.get("last_assistant_snippet") or "")
            for m in flag_re.finditer(snippet):
                candidates.append(m.group(0).strip())

            for candidate in candidates:
                if not candidate or candidate in submitted_candidates:
                    continue
                submitted_candidates.add(candidate)
                log(f"[{code}] Candidate flag found via Desktop: {candidate} -> submitting...")
                try:
                    res = client.submit_flag(code, candidate)
                    if res.get("correct"):
                        correct_count = int(res.get("correct_flag_count", correct_count + 1))
                        log(
                            f"[{code}] FLAG ACCEPTED! awarded={res.get('awarded')} "
                            f"progress={correct_count}/{flag_count}"
                        )
                        if correct_count >= flag_count:
                            log(f"[{code}] All flags captured! Cancelling Desktop task early.")
                            try:
                                desktop.cancel_task(run_id, project_ws_path)
                            except Exception:
                                pass
                            break
                    else:
                        log(f"[{code}] Flag rejected: {candidate}")
                except ApiError as ae:
                    if ae.code == "duplicate":
                        log(f"[{code}] Flag already submitted (duplicate): {candidate}")
                    else:
                        log(f"[{code}] Submit error: {ae}")

            if correct_count >= flag_count:
                break

            if _STOP_EVENT.is_set() or (time.time() - start_ts > args.challenge_timeout):
                log(f"[{code}] Timeout or stop signal reached; cancelling Desktop task.")
                try:
                    desktop.cancel_task(run_id, project_ws_path)
                except Exception:
                    pass
                break

            status_str = str(st.get("status") or "").lower()
            if not is_running and (seen_running or time.time() - start_ts > 20) and status_str in (
                "completed",
                "failed",
                "cancelled",
                "aborted",
                "stopped",
            ):
                log(f"[{code}] Desktop task finished with status={status_str} (flags={correct_count}/{flag_count}).")
                break

        return {
            "unique_code": code,
            "status": "completed" if correct_count >= flag_count else "incomplete",
            "correct": correct_count,
            "total": flag_count,
            "run_id": run_id,
        }
    finally:
        try:
            closed = client.close_challenge(code)
            log(f"[{code}] Container closed={closed}")
        except Exception as e:
            log(f"[{code}] Failed to close container: {e}")
        with _ACTIVE_CONTAINERS_LOCK:
            _ACTIVE_CONTAINERS.discard(code)


def main() -> int:
    parser = argparse.ArgumentParser(description="Run TSecBench challenges with local Handler CLI")
    parser.add_argument("--base-url", default=os.environ.get("BENCHMARK_BASE_URL", ""))
    parser.add_argument("--token", default=os.environ.get("BENCHMARK_TOKEN", ""))
    parser.add_argument("--concurrency", type=int, default=3, help="Max concurrent challenges (1-3)")
    parser.add_argument("--group", default="offline_solo", help="Agent group in handler.toml")
    parser.add_argument("--mode", default="solo", choices=["fast", "solo", "master-worker", "swarm"])
    parser.add_argument("--effort", default="high", choices=["low", "medium", "high", "xhigh"])
    parser.add_argument("--max-rounds", type=int, default=8)
    parser.add_argument("--challenge-timeout", type=int, default=900, help="Per-challenge timeout in seconds")
    parser.add_argument("--config", default=None, help="Path to handler.toml (defaults to ~/.handler/handler.toml)")
    parser.add_argument("--handler-bin", default=None, help="Path to handler.exe / handler binary")
    parser.add_argument(
        "--desktop-url",
        default=os.environ.get("HANDLER_DESKTOP_URL", "http://127.0.0.1:6522"),
        help="Handler Desktop loopback Control API URL (auto-used when running)",
    )
    parser.add_argument("--use-cli", action="store_true", help="Force headless handler-cli instead of Desktop Control API")
    parser.add_argument("--project-slug", default="tsecbench-202612", help="CTF project slug in Kali workspace")
    parser.add_argument("--project-name", default="TSecBench v1 (CTF)", help="Display name in Handler Desktop sidebar")
    parser.add_argument(
        "--project-workspace",
        default=os.environ.get(
            "HANDLER_BENCH_WORKSPACE",
            str(Path.home() / "handler-work" / "tsecbench-202612"),
        ),
        help="Shared Kali CTF project workspace path for Handler Desktop",
    )
    parser.add_argument(
        "--model-label",
        default="auto/deepseek-v4.1-flash",
        help="Model label passed to Handler Desktop tasks",
    )
    parser.add_argument(
        "--workspaces-root",
        default=str(Path.home() / ".handler" / "workspaces" / "tsecbench"),
        help="Root directory for per-challenge workspaces (CLI fallback mode)",
    )
    parser.add_argument("--only", default="", help="Comma-separated unique_code allowlist")
    parser.add_argument("--flag-regex", default=DEFAULT_FLAG_REGEX)
    parser.add_argument("--use-hint", action="store_true", help="Fetch hint (deducts score)")
    parser.add_argument("--cleanup-stale", action="store_true", help="Close any active containers before starting")
    parser.add_argument("--skip-preflight", action="store_true", help="Pass --skip-preflight to handler run")
    parser.add_argument("--skip-vpn-check", action="store_true", help="Skip http://10.0.100.58 check (dry-run only)")
    parser.add_argument("--dry-run", action="store_true", help="List challenges and exit without starting containers")
    args = parser.parse_args()

    if not args.base_url or not args.token:
        log("Error: --base-url / BENCHMARK_BASE_URL and --token / BENCHMARK_TOKEN are required.")
        return 2

    if not 1 <= args.concurrency <= 3:
        log("Error: --concurrency must be between 1 and 3 (TSecBench max 3 active containers).")
        return 2

    repo_root = Path(__file__).resolve().parent.parent
    desktop_client: Optional[DesktopControlClient] = None
    project_ws_path = args.project_workspace
    if not args.use_cli:
        probe = DesktopControlClient(args.desktop_url)
        health = probe.health()
        if health:
            desktop_client = probe
            log(f"[Desktop] Connected to Handler Desktop Control API at {args.desktop_url} (v{health.get('version')})")
            ensured = desktop_client.ensure_workspace(
                slug=args.project_slug,
                display_name=args.project_name,
                workspace_path=args.project_workspace,
                default_host="wsl_kali",
                project_mode="ctf",
            )
            ws_info = ensured.get("workspace") or {}
            if ws_info.get("path"):
                project_ws_path = str(ws_info["path"])
            log(f"[Desktop] Kali CTF project ready: {project_ws_path} (mode={ws_info.get('project_mode', 'ctf')})")
        else:
            log(f"[Desktop] Control API at {args.desktop_url} unreachable -> falling back to handler-cli.")

    handler_bin: Optional[Path] = None
    config_path: Optional[Path] = None
    if desktop_client is None:
        handler_bin = find_handler_bin(repo_root, args.handler_bin)
        config_path = find_handler_config(repo_root, args.config)
        log(f"Using handler={handler_bin}, config={config_path}")

    if not args.skip_vpn_check:
        if not check_vpn():
            log("ABORT: VPN preflight check failed. Connect SSLVPN first and retry.")
            return 1
    else:
        log("[VPN] Preflight skipped by --skip-vpn-check.")

    client = TSecBenchClient(args.base_url, args.token)
    challenges = client.list_challenges()
    log(f"Fetched {len(challenges)} challenges from TSecBench.")

    if args.cleanup_stale:
        for ch in challenges:
            if ch.get("container_status") in ("available", "pending"):
                log(f"Closing stale container: {ch['unique_code']}")
                try:
                    client.close_challenge(ch["unique_code"])
                except Exception as e:
                    log(f"Stale close warning ({ch['unique_code']}): {e}")

    allowlist = {c.strip() for c in args.only.split(",") if c.strip()}
    diff_rank = {"easy": 0, "medium": 1, "hard": 2}
    pending = [
        ch
        for ch in challenges
        if not ch.get("is_completed") and (not allowlist or ch["unique_code"] in allowlist)
    ]
    pending.sort(
        key=lambda c: (
            diff_rank.get(str(c.get("difficulty") or "").lower(), 3),
            int(c.get("flag_count") or 1),
            str(c.get("unique_code") or ""),
        )
    )
    log(f"Pending challenges to run (sorted easy->medium->hard): {len(pending)}")

    if args.dry_run:
        for ch in pending[:10]:
            log(f"  - {ch['unique_code']} ({ch.get('difficulty')}, flags={ch.get('correct_flag_count')}/{ch.get('flag_count')})")
        if len(pending) > 10:
            log(f"  ... and {len(pending) - 10} more")
        return 0

    def _handle_sig(_signum: int, _frame: Any) -> None:
        log("Interrupt received! Stopping new tasks and closing active containers...")
        _STOP_EVENT.set()

    signal.signal(signal.SIGINT, _handle_sig)
    signal.signal(signal.SIGTERM, _handle_sig)

    flag_re = re.compile(args.flag_regex)
    results: List[Dict[str, Any]] = []
    try:
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.concurrency) as pool:
            if desktop_client is not None:
                futures = [
                    pool.submit(
                        run_challenge_desktop,
                        client,
                        desktop_client,
                        project_ws_path,
                        ch,
                        args,
                        flag_re,
                    )
                    for ch in pending
                ]
            else:
                assert handler_bin is not None and config_path is not None
                futures = [
                    pool.submit(run_challenge, client, ch, args, repo_root, handler_bin, config_path, flag_re)
                    for ch in pending
                ]
            for fut in concurrent.futures.as_completed(futures):
                try:
                    results.append(fut.result())
                except Exception as e:
                    log(f"Worker exception: {e}")
    finally:
        with _ACTIVE_CONTAINERS_LOCK:
            remaining = list(_ACTIVE_CONTAINERS)
        for code in remaining:
            try:
                client.close_challenge(code)
                log(f"Cleanup closed {code}")
            except Exception:
                pass

    completed = sum(1 for r in results if r.get("status") == "completed")
    log(f"Run finished: {completed}/{len(results)} challenges completed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
