#!/usr/bin/env python3
"""Offline A/B benchmark & verification suite for Handler v0.7.3 SRC 100x deterministic engine."""
import json
import os
import re
import sys
import tempfile
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(REPO_ROOT / "scripts" / "lib"))
import h  # noqa: E402


def bench_js_harvest() -> dict:
    old_re = re.compile(r'["\'](/(?:api|v[0-9]+|graphql|admin|internal)/[a-zA-Z0-9_./{}:-]+)["\']')
    with tempfile.TemporaryDirectory() as tmp:
        d = Path(tmp)
        (d / "app.chunk.js").write_text(
            """
            const apiBase = "/rest/v2/billing";
            axios.get("/user/profile?uid=1001&include_email=1");
            fetch("/order/export/20260101");
            client.post("/oauth/token/refresh");
            const x = "/api/v1/items/42";
            const isAdmin = user.roles && user.permission;
            //# sourceMappingURL=app.chunk.js.map
            """,
            encoding="utf-8",
        )
        sm = {
            "version": 3,
            "sources": ["src/admin.ts", "src/wallet.ts"],
            "sourcesContent": [
                'export function delUser(id){ return fetch("/manage/users/" + id); }\nconst ep = "/webhook/callback/verify";',
                'export const p = axios.post("/wallet/withdraw/confirm", { balance: 10, phone: "138" });\nconst q = "/graphql/query";',
            ],
        }
        (d / "app.chunk.js.map").write_text(json.dumps(sm), encoding="utf-8")

        raw_js = (d / "app.chunk.js").read_text(encoding="utf-8")
        old_routes = sorted(set(old_re.findall(raw_js)))

        t0 = time.perf_counter()
        new_res = h.src.harvest_js(str(d))
        elapsed_ms = (time.perf_counter() - t0) * 1000.0

        assert new_res["route_count"] >= 7, f"expected >=7 routes, got {new_res}"
        assert len(old_routes) == 1, f"old regex baseline expected 1, got {old_routes}"
        assert "isAdmin" in new_res["auth_hints"]
        assert len(new_res["frontier_seed"]) >= 6
        return {
            "old_routes": len(old_routes),
            "new_routes": new_res["route_count"],
            "recall_multiplier": round(new_res["route_count"] / max(1, len(old_routes)), 2),
            "elapsed_ms": round(elapsed_ms, 2),
        }


def bench_identity_diff() -> dict:
    exchanges = [
        # 1. Unauth access on private profile
        {"role": "user_a", "method": "GET", "url": "https://api.example.com/api/v1/profile/1001", "status": 200, "headers": {"cache-control": "private"}, "body": '{"uid":1001,"email":"a@example.com","phone":"13800001111"}', "sha256": "h1"},
        {"role": "unauth", "method": "GET", "url": "https://api.example.com/api/v1/profile/1001", "status": 200, "headers": {"cache-control": "private"}, "body": '{"uid":1001,"email":"a@example.com","phone":"13800001111"}', "sha256": "h2"},
        # 2. Cross-tenant BOLA / IDOR
        {"role": "user_a", "method": "GET", "url": "https://api.example.com/api/v1/orders/9001", "status": 200, "headers": {}, "body": '{"order_id":9001,"real_name":"Alice","address":"Road 1"}', "sha256": "h3"},
        {"role": "user_b", "method": "GET", "url": "https://api.example.com/api/v1/orders/9001", "status": 200, "headers": {}, "body": '{"order_id":9001,"real_name":"Alice","address":"Road 1"}', "sha256": "h4"},
        # 3. Write-method BFLA
        {"role": "user_a", "method": "POST", "url": "https://api.example.com/admin/v1/role/update", "status": 200, "headers": {}, "body": '{"updated":true,"role":"admin","token":"tok_abc"}', "sha256": "h5"},
        {"role": "user_b", "method": "POST", "url": "https://api.example.com/admin/v1/role/update", "status": 200, "headers": {}, "body": '{"updated":true,"role":"admin","token":"tok_abc"}', "sha256": "h6"},
        # 4. Private data cached publicly
        {"role": "user_a", "method": "GET", "url": "https://api.example.com/api/v1/account/settings", "status": 200, "headers": {"Cache-Control": "public, max-age=3600"}, "body": '{"uid":1001,"email":"a@example.com"}', "sha256": "h7"},
        # 5. Clean public endpoint (must NOT be flagged as BOLA/unauth sensitive)
        {"role": "user_a", "method": "GET", "url": "https://api.example.com/api/v1/public/ping", "status": 200, "headers": {"cache-control": "public"}, "body": '{"status":"ok"}', "sha256": "h8"},
        {"role": "user_b", "method": "GET", "url": "https://api.example.com/api/v1/public/ping", "status": 200, "headers": {"cache-control": "public"}, "body": '{"status":"ok"}', "sha256": "h9"},
    ]
    # Add 40 benign public exchanges to test throughput
    for i in range(40):
        exchanges.append({"role": "unauth", "method": "GET", "url": f"https://api.example.com/api/v1/catalog/{i}", "status": 200, "headers": {}, "body": f'{{"item":{i},"name":"item-{i}"}}', "sha256": f"pub_{i}"})

    t0 = time.perf_counter()
    res = h.src.diff_identity(exchanges, role_a="user_a", role_b="user_b", unauth="unauth")
    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    cats = {f["category"] for f in res["findings"]}
    assert "unauth_access" in cats, f"missing unauth_access: {res}"
    assert "bola_idor_candidate" in cats, f"missing bola_idor_candidate: {res}"
    assert "bfla_role_bypass" in cats, f"missing bfla_role_bypass: {res}"
    assert "web_cache_private_data" in cats, f"missing web_cache_private_data: {res}"
    return {
        "exchanges": res["analyzed_exchanges"],
        "detected_categories": sorted(cats),
        "network_requests": 0,
        "elapsed_ms": round(elapsed_ms, 2),
    }


def bench_greybox_and_dedup() -> dict:
    with tempfile.TemporaryDirectory() as tmp:
        d = Path(tmp)
        (d / "server.py").write_text(
            """
@app.route("/api/v2/export/report")
def export_report():
    cursor.execute("SELECT * FROM reports WHERE id = " + req_id)
    return send_file(path)

@login_required
@app.post("/api/v2/webhook/test")
def test_webhook():
    return requests.get(target_url).text
""",
            encoding="utf-8",
        )
        t0 = time.perf_counter()
        gb = h.src.extract_source_surface(str(d))
        gb_ms = (time.perf_counter() - t0) * 1000.0
        assert gb["route_count"] == 2
        assert len(gb["unannotated_auth_routes"]) == 1
        assert gb["sink_count"] >= 3

    # Verify DUP_BETTER and anti-speculation gate
    bad = h.src.dedup_and_bind({"endpoint": "/api/orders/123", "category": "bola", "summary": "可能存在越权漏洞"})
    assert not bad["accepted"] and len(bad["gate_errors"]) == 2

    first = {"id": "f1", "endpoint": "/api/orders/123", "category": "bola", "summary": "确认跨账号读取订单", "evidence_refs": ["sha256:111"], "confidence_score": 0.7}
    g1 = h.src.dedup_and_bind(first, [])
    assert g1["accepted"] and g1["action"] == "NEW"

    better = {"id": "f2", "endpoint": "/api/orders/456", "category": "bola", "summary": "双账号对照确认订单越权", "evidence_refs": ["sha256:111", "sha256:222"], "confidence_score": 0.95}
    g2 = h.src.dedup_and_bind(better, [first])
    assert g2["accepted"] and g2["action"] == "DUP_BETTER"

    # Verify 3-gate comparator
    r_base = h.HttpResponse("https://t/1", 200, {}, "A" * 500, 30)
    r_ctrl = h.HttpResponse("https://t/2", 200, {}, "A" * 504, 32)
    r_probe = h.HttpResponse("https://t/3", 500, {}, "ERR" * 400, 35)
    cmp_res = h.src.compare_responses(r_base, r_ctrl, r_probe)
    assert cmp_res["signal_detected"] and cmp_res["status_diff"] and cmp_res["structural_anomaly"]

    return {
        "greybox_routes": gb["route_count"],
        "unannotated_auth": len(gb["unannotated_auth_routes"]),
        "greybox_sinks": gb["sink_count"],
        "greybox_ms": round(gb_ms, 2),
        "dup_better_verified": True,
        "anti_speculation_gate_verified": True,
    }


def main() -> None:
    report = {
        "js_harvest": bench_js_harvest(),
        "identity_diff": bench_identity_diff(),
        "greybox_and_dedup": bench_greybox_and_dedup(),
    }
    print(json.dumps(report, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
