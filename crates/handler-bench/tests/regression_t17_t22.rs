use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use handler_brain::{
    compute_decay_weight, compute_surprise_score, record_run_telemetry,
    summarize_telemetry_for_skillopt, DualTrackDistiller, KbEvolutionOp, KbEvolutionWriter,
    KbSampleKind, KbSanitizer, MemoryKind, RunTelemetryInput, SharedMemoryEngine,
    StageKbProposalRequest, SurpriseDecision, SurpriseInput, TrajectoryEvent,
};
use handler_core::{
    format_attached_files_xml, parse_burp_xml, parse_har_json, parse_httpx_jsonl, parse_scope_txt,
    sha256_hex, AssetAnchorRelation, AssetNodeRecord, AssetNormalizer, AssetTestStatus,
    AssetType, ChatAttachmentItem, ChatMessageRecord, FindingTrustState, HostExecContext,
    ProjectMode, RunMode, RunRecord, ScopeDecision, ScopeGuard, SkillRouter, VulnSeverity,
    Workspace,
};
use handler_store::GraphStore;
use tempfile::TempDir;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

/// T17: Composer attachment persistence, SHA-256 deduplication, `<attached_files>` XML injection,
/// and `chat_messages.attachments_json` roundtrip in SQLite.
#[test]
fn t17_composer_attachments_dedup_xml_and_sqlite_persistence() {
    let tmp = TempDir::new().unwrap();
    let ws = Workspace::init_with_mode(
        tmp.path(),
        "Attachment Lab",
        None,
        None,
        ProjectMode::Src,
    )
    .unwrap();
    let uploads_dir = ws.uploads_dir();
    assert!(uploads_dir.is_dir());

    let payload_a = b"OpenAPI 3.0 internal API specification\npaths:\n  /v1/users:\n    get:\n";
    let sha_a = sha256_hex(payload_a);
    let path_a = uploads_dir.join("api_spec.yaml");
    fs::write(&path_a, payload_a).unwrap();

    // Verify duplicate content hashes match deterministically for dedup reuse
    let sha_a_dup = sha256_hex(payload_a);
    assert_eq!(sha_a, sha_a_dup);

    let attachments = vec![ChatAttachmentItem {
        path: "uploads/api_spec.yaml".to_string(),
        name: "api_spec.yaml".to_string(),
        sha256: sha_a.clone(),
        file_type: "code".to_string(),
        size_bytes: payload_a.len() as u64,
        pages: Some(1),
        char_count: Some(payload_a.len()),
        preview: Some("OpenAPI 3.0 internal API specification".to_string()),
        status: "ready".to_string(),
    }];

    // Empty attachments produce zero injected XML (zero token tax)
    assert!(format_attached_files_xml(&[]).is_empty());

    let xml = format_attached_files_xml(&attachments);
    assert!(xml.contains("<attached_files>"));
    assert!(xml.contains("path=\"uploads/api_spec.yaml\""));
    assert!(xml.contains(&format!("sha256=\"{}\"", &sha_a[..16])));
    assert!(xml.contains("pages=\"1\""));
    assert!(xml.contains("OpenAPI 3.0"));
    assert!(xml.contains("</attached_files>"));

    // Verify `chat_messages.attachments_json` roundtrip persistence
    let store = GraphStore::open(&ws.graph_db_path()).unwrap();
    let run = RunRecord::new("https://api.example.com", "Audit spec", RunMode::OfflineSolo, "local");
    store.create_run(&run).unwrap();

    let mut msg = ChatMessageRecord::new(&run.id, "user", "请审计附带的 API 规范");
    msg.attachments_json = Some(serde_json::to_string(&attachments).unwrap());
    store.insert_chat_message(&msg).unwrap();

    let loaded = store.list_chat_messages(&run.id).unwrap();
    assert_eq!(loaded.len(), 1);
    let restored: Vec<ChatAttachmentItem> =
        serde_json::from_str(loaded[0].attachments_json.as_deref().unwrap()).unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].path, "uploads/api_spec.yaml");
    assert_eq!(restored[0].sha256, sha_a);
}

/// T18: ProjectMode (`src` / `pentest` / `ctf` / `audit`), automatic `scope.md` scaffolding,
/// 100% deterministic `ScopeGuard` enforcement, and mode-aware `SkillRouter`.
#[test]
fn t18_project_mode_scope_guard_and_mode_aware_skill_router() {
    let tmp = TempDir::new().unwrap();
    let mut ws = Workspace::init_with_mode(
        tmp.path(),
        "Acme SRC Program",
        None,
        None,
        ProjectMode::Src,
    )
    .unwrap();
    assert_eq!(ws.config().project_mode, ProjectMode::Src);
    assert!(ws.scope_md_path().is_file(), "SRC mode must auto-create scope.md");
    assert!(ws.traffic_dir().is_dir(), "SRC mode must initialize assets/traffic/");
    assert!(ws.runs_dir().is_dir(), "SRC mode must initialize runs/");
    assert!(ws.memory_sessions_dir().is_dir(), "SRC mode must initialize memory/sessions/");

    // Write concrete scope rules and verify 100% deterministic enforcement
    let scope_md = r#"
# Acme SRC Scope

## In-Scope (授权范围)
- *.acme-corp.example
- https://portal.acme-partner.example

## Out-of-Scope (黑名单)
- pay.acme-corp.example
- sso-prod.acme-corp.example

## Blacklisted Paths (禁止路径)
- /api/v1/account/delete
- /logout
"#;
    fs::write(ws.scope_md_path(), scope_md).unwrap();
    let guard = ScopeGuard::from_markdown(scope_md);

    // In-scope targets allowed
    assert!(guard
        .check_target(ProjectMode::Src, "https://api.acme-corp.example/v1/profile")
        .is_allowed());
    assert!(guard
        .check_target(ProjectMode::Src, "https://portal.acme-partner.example/login")
        .is_allowed());

    // Out-of-scope domain blocked 100% in SRC mode
    assert!(matches!(
        guard.check_target(ProjectMode::Src, "https://evil-unrelated.org/admin"),
        ScopeDecision::BlockedOutOfScope { .. }
    ));

    // Blacklisted subdomain wins over wildcard `*.acme-corp.example`
    assert!(matches!(
        guard.check_target(ProjectMode::Src, "https://pay.acme-corp.example/checkout"),
        ScopeDecision::BlockedBlacklist { .. }
    ));

    // Blacklisted path blocked even on in-scope host
    assert!(matches!(
        guard.check_target(ProjectMode::Src, "https://api.acme-corp.example/api/v1/account/delete"),
        ScopeDecision::BlockedBlacklist { .. }
    ));

    // Command-level interception
    assert!(!guard
        .check_command(ProjectMode::Src, "curl -s https://pay.acme-corp.example/status")
        .is_allowed());

    // Switching mode persists cleanly without overwriting existing `scope.md`
    ws.set_project_mode(ProjectMode::Audit).unwrap();
    let reopened = Workspace::open(ws.root()).unwrap();
    assert_eq!(reopened.config().project_mode, ProjectMode::Audit);
    assert!(fs::read_to_string(reopened.scope_md_path())
        .unwrap()
        .contains("*.acme-corp.example"));

    // Mode-aware SkillRouter: SRC boosts `src-*` and suppresses `ctf-*`
    let skills_dir = repo_root().join("skills").join("builtin");
    let src_hits = SkillRouter::match_skills_for_mode(
        &[skills_dir.clone()],
        "src scope recon asset subdomain ctf triage",
        &["scope.md".to_string()],
        &["scope.md".to_string()],
        ProjectMode::Src,
        3,
    );
    assert!(
        src_hits.iter().any(|c| c.slug == "src-scope-recon"),
        "SRC mode must activate src-scope-recon, got: {:?}",
        src_hits.iter().map(|c| &c.slug).collect::<Vec<_>>()
    );
    assert!(
        !src_hits.iter().any(|c| c.slug.starts_with("ctf-")),
        "SRC mode must silently suppress ctf-* skills"
    );

    // Anti-noise regression: boilerplate `scope.md` / `inventory.json` in an SRC project must NEVER
    // auto-activate unrelated skills (such as `src-authz-idor-matrix`) on an unrelated prompt!
    let unrelated_hits = SkillRouter::match_skills_for_mode(
        &[skills_dir],
        "分析目标音频上传接口 /api/echo/s2tt 的分片上传行为并检查命令注入风险",
        &["HTTP/1.1 200 OK\nContent-Type: application/json".to_string()],
        &[
            "scope.md".to_string(),
            "inventory.json".to_string(),
            "workspace.toml".to_string(),
            "AGENTS.md".to_string(),
        ],
        ProjectMode::Src,
        3,
    );
    assert!(
        !unrelated_hits.iter().any(|c| c.slug == "src-authz-idor-matrix"),
        "boilerplate scope.md must NEVER falsely trigger src-authz-idor-matrix, got: {:?}",
        unrelated_hits.iter().map(|c| (&c.slug, &c.matched_signals)).collect::<Vec<_>>()
    );
    assert_eq!(
        HostExecContext::map_host_path_to_linux(r"\\?\C:\Users\alice\AppData\Local\Handler\skills\a.py"),
        "/mnt/c/Users/alice/AppData/Local/Handler/skills/a.py"
    );
}

/// T19: Master Asset Graph deduplication, Burp/HAR/httpx import, Zero-Schrödinger JEV promotion,
/// and `manual_override = 1` protection against automated overwrites.
#[test]
fn t19_master_asset_graph_dedup_jev_promotion_and_manual_override() {
    let tmp = TempDir::new().unwrap();
    let ws = Workspace::init_with_mode(tmp.path(), "SRC Graph", None, None, ProjectMode::Src).unwrap();
    let store = GraphStore::open(&ws.graph_db_path()).unwrap();
    let pid = &ws.config().project_slug;

    // 1. Repeated / differently formatted subdomain & endpoint reports deduplicate via canonical_key
    let key1 = AssetNormalizer::canonical_key(
        AssetType::Endpoint,
        "https://API.Example.COM:443/v1//users/?id=1#frag",
        Some("get"),
    )
    .unwrap();
    let key2 = AssetNormalizer::canonical_key(
        AssetType::Endpoint,
        "https://api.example.com/v1/users",
        Some("GET"),
    )
    .unwrap();
    assert_eq!(key1, key2);

    let ep_a = store
        .upsert_asset_node(&AssetNodeRecord::new(pid, AssetType::Endpoint, &key1, "GET /v1/users"))
        .unwrap();
    let ep_b = store
        .upsert_asset_node(&AssetNodeRecord::new(pid, AssetType::Endpoint, &key2, "GET /v1/users"))
        .unwrap();
    assert_eq!(ep_a.id, ep_b.id, "duplicate endpoint must upsert into same node");

    // 2. Zero-Schrödinger gate: `Raw` findings MUST NOT enter asset_anchors or severity counts
    let raw_attempt = store
        .promote_jev_finding_to_asset(
            &ep_a.id,
            "run_001",
            "node_raw",
            FindingTrustState::Raw,
            VulnSeverity::Critical,
            "Unverified SQLi Guess",
            None,
        )
        .unwrap();
    assert!(raw_attempt.is_none(), "Raw leads must never pollute Master Asset Graph");

    // 3. JEV `Confirmed` finding promotes cleanly and increments High severity counter
    let confirmed = store
        .promote_jev_finding_to_asset(
            &ep_a.id,
            "run_001",
            "node_conf_1",
            FindingTrustState::Confirmed,
            VulnSeverity::High,
            "IDOR on /v1/users",
            Some("deadbeef1234567890"),
        )
        .unwrap()
        .expect("Confirmed finding must promote");
    assert_eq!(confirmed.relation, AssetAnchorRelation::VulnConfirmed);

    // 4. Manual override protection: human edit locks node so automated re-scan cannot overwrite
    let locked = store
        .update_asset_node_manual(
            &ep_a.id,
            Some("GET /v1/users [人工确认高价值]"),
            Some("{\"owner\":\"payments\",\"note\":\"verified by analyst\"}"),
            Some(AssetTestStatus::Tested),
            true,
        )
        .unwrap();
    assert!(locked.manual_override);

    let mut auto_rescan = AssetNodeRecord::new(pid, AssetType::Endpoint, &key1, "GET /v1/users AUTO");
    auto_rescan.test_status = AssetTestStatus::Untested;
    auto_rescan.manual_override = false;
    let after_rescan = store.upsert_asset_node(&auto_rescan).unwrap();
    assert_eq!(
        after_rescan.display_name, "GET /v1/users [人工确认高价值]",
        "automated re-scan must not overwrite manual_override=1 node"
    );
    assert_eq!(after_rescan.test_status, AssetTestStatus::Tested);

    // 5. Batch importers (scope.txt, httpx JSONL, Burp XML, HAR JSON)
    let scope_batch = parse_scope_txt("api.example.com\nhttps://admin.example.com:8443");
    let httpx_batch = parse_httpx_jsonl(
        r#"{"url":"https://api.example.com","status_code":200,"title":"API","tech":["Nginx","Spring Boot"]}"#,
    );
    let burp_batch = parse_burp_xml(
        r#"<items><item><url>https://api.example.com/v1/orders?oid=42</url><method>GET</method><status>200</status><request base64="false">GET /v1/orders?oid=42 HTTP/1.1</request><response base64="false">HTTP/1.1 200 OK</response></item></items>"#,
    );
    let har_batch = parse_har_json(
        r#"{"log":{"entries":[{"request":{"method":"POST","url":"https://api.example.com/v1/pay","headers":[],"postData":{"text":"{\"amt\":1}"}},"response":{"status":201,"headers":[],"content":{"text":"{\"ok\":true}"}}}]}}"#,
    );

    let (n1, _) = store.import_asset_batch(pid, &scope_batch, Some(&ws.traffic_dir())).unwrap();
    let (n2, _) = store.import_asset_batch(pid, &httpx_batch, Some(&ws.traffic_dir())).unwrap();
    let (n3, t3) = store.import_asset_batch(pid, &burp_batch, Some(&ws.traffic_dir())).unwrap();
    let (n4, t4) = store.import_asset_batch(pid, &har_batch, Some(&ws.traffic_dir())).unwrap();
    assert!(n1 > 0 && n2 > 0 && n3 > 0 && n4 > 0);
    assert_eq!(t3 + t4, 2);

    let summary = store.summarize_asset_graph(pid).unwrap();
    assert_eq!(summary.high_count, 1);
    assert_eq!(summary.critical_count, 0);
    assert!(summary.domain_count >= 2);
    assert!(summary.site_count >= 2);
    assert!(summary.endpoint_count >= 3);
    assert!(summary.fingerprint_count >= 2);
}

/// T20: Dual-layer project memory (`session_report` + `global_asset`), Markdown mirroring
/// (`memory/sessions/<run_id>.md`, `memory/global_assets.md`), decay weights, and `<= 1200 tokens` startup digest.
#[test]
fn t20_dual_layer_project_memory_markdown_sync_and_token_cap() {
    let tmp = TempDir::new().unwrap();
    let ws = Workspace::init_with_mode(tmp.path(), "DualMem SRC", None, None, ProjectMode::Src).unwrap();
    let mem_dir = tmp.path().join("shared_mem_root");
    let mem_db = tmp.path().join("shared_memory.db");
    let engine = SharedMemoryEngine::open(mem_dir, mem_db).unwrap();
    let store = GraphStore::open(&ws.graph_db_path()).unwrap();
    let pid = &ws.config().project_slug;

    // Seed an asset & confirmed finding, then sync global_asset memory
    let ep = store
        .upsert_asset_node(&AssetNodeRecord::new(
            pid,
            AssetType::Endpoint,
            "endpoint|api.demo.test|GET|/v1/me",
            "GET /v1/me",
        ))
        .unwrap();
    store
        .promote_jev_finding_to_asset(
            &ep.id,
            "run_s1",
            "gn_1",
            FindingTrustState::Confirmed,
            VulnSeverity::Medium,
            "Sensitive Field Exposure",
            Some("abcdef0123456789"),
        )
        .unwrap();

    let summary = store.summarize_asset_graph(pid).unwrap();
    let nodes = store.list_asset_nodes(pid).unwrap();
    let anchors = store.list_asset_anchors(pid, None).unwrap();

    let (global_rec, global_md_path) = engine
        .sync_global_asset_memory(pid, ws.root(), &summary, &nodes, &anchors)
        .unwrap();
    assert_eq!(global_rec.kind, MemoryKind::GlobalAsset);
    assert!(global_rec.pinned);
    assert!(global_md_path.is_file());
    assert!(global_md_path.ends_with(Path::new("memory").join("global_assets.md")));

    // Write session report memory + verify `memory/sessions/<run_id>.md`
    let (sess_rec, sess_md_path) = engine
        .write_session_report(
            pid,
            ws.root(),
            "run_s1",
            "第一轮接口鉴权排查战报",
            "https://api.demo.test",
            &["api.demo.test".to_string(), "/v1/me".to_string()],
            "确认中危敏感字段暴露 1 项",
            "待测 /v1/export 导出接口",
        )
        .unwrap();
    assert_eq!(sess_rec.kind, MemoryKind::SessionReport);
    assert!(sess_md_path.is_file());
    assert!(sess_md_path.ends_with(Path::new("memory").join("sessions").join("run_s1.md")));

    // Verify MIRAS decay weights: GlobalAsset never decays; unpinned Finding decays over 60 days
    assert_eq!(compute_decay_weight(MemoryKind::GlobalAsset, 365.0, 0, false), 1.0);
    assert!(compute_decay_weight(MemoryKind::Finding, 60.0, 0, false) < 0.35);
    assert!(
        compute_decay_weight(MemoryKind::LessonLearned, 90.0, 3, false)
            > compute_decay_weight(MemoryKind::Finding, 90.0, 0, false)
    );

    // Startup digest MUST be strictly capped at <= 1200 tokens (~3600 chars)
    let digest = engine
        .build_project_startup_digest(Some(pid), Some(ws.root()), Some("main"), 1200)
        .unwrap();
    assert!(!digest.is_empty());
    assert!(
        digest.chars().count() <= 1200 * 3,
        "startup digest exceeded 1200 token cap: {} chars",
        digest.chars().count()
    );
}

/// T21: Self-evolution dual-track distillation, SurpriseScore gate, `KbSanitizer` 100% redaction,
/// `KbEvolutionWriter` Diff proposal -> approve -> FTS5 instant hit -> `.kb_history/` rollback,
/// and `evolution_telemetry` consumption by `skillopt`.
#[test]
fn t21_self_evolution_distill_sanitize_kb_write_rollback_and_telemetry() {
    let tmp = TempDir::new().unwrap();
    let kb_root = tmp.path().join("kb");
    fs::create_dir_all(&kb_root).unwrap();
    let store = GraphStore::open(&tmp.path().join("orchestration.db")).unwrap();

    // 1. Surprise Score gate: Raw never enters GlobalKbEvolution; high similarity dedups
    let raw_eval = compute_surprise_score(&SurpriseInput {
        jev_confirmed: false,
        bypass_after_block: true,
        kb_max_similarity: 0.1,
        severity: Some(VulnSeverity::Critical),
        is_high_cost_failure: true,
    });
    assert_eq!(raw_eval.decision, SurpriseDecision::ProjectEpisodicMemory);

    let dup_eval = compute_surprise_score(&SurpriseInput {
        jev_confirmed: true,
        bypass_after_block: true,
        kb_max_similarity: 0.90,
        severity: Some(VulnSeverity::High),
        is_high_cost_failure: false,
    });
    assert_eq!(dup_eval.decision, SurpriseDecision::DuplicateKbHit);

    // 2. ReasoningBank dual-track distillation (WAF block followed by JEV-confirmed bypass)
    let events = vec![
        TrajectoryEvent {
            endpoint: "/api/v2/search".to_string(),
            method: "POST".to_string(),
            payload: "raw_probe_blocked".to_string(),
            status_code: Some(403),
            response_snippet: "Cloudflare WAF Access Denied".to_string(),
            waf_blocked: true,
            jev_confirmed: false,
            severity: None,
            tech_stack: vec!["nginx".to_string(), "java".to_string()],
            evidence_sha256: None,
        },
        TrajectoryEvent {
            endpoint: "/api/v2/search".to_string(),
            method: "POST".to_string(),
            payload: "encoded_variant_verified".to_string(),
            status_code: Some(200),
            response_snippet: "verified differential match".to_string(),
            waf_blocked: false,
            jev_confirmed: true,
            severity: Some(VulnSeverity::High),
            tech_stack: vec!["nginx".to_string(), "java".to_string()],
            evidence_sha256: Some("0123456789abcdef0123456789abcdef".to_string()),
        },
    ];
    let distilled = DualTrackDistiller::distill(&events, 0.2);
    assert_eq!(distilled.surprise.decision, SurpriseDecision::GlobalKbEvolution);
    assert!(distilled.surprise.score >= 0.60);
    assert_eq!(distilled.positive_patterns.len(), 1);
    assert!(distilled.positive_patterns[0].bypass_after_block);
    assert_eq!(distilled.negative_patterns.len(), 1);

    // 3. `KbSanitizer` 100% redaction of customer domains, tokens, cookies, JWT, AK/SK, internal IPs
    let raw_md = r#"# WAF Bypass Note
Target: https://api.secret-client.com/v2/search
Authorization: Bearer live_token_xyz_123456
Cookie: SESSIONID=supersecretcookie999
Internal: 10.24.8.15
AWS Key: AKIAIOSFODNN7EXAMPLE
Contact: alice@secret-client.com 13812345678
"#;
    let sanitized = KbSanitizer::sanitize(raw_md, &["secret-client.com".to_string()]);
    assert!(sanitized.passed, "expected clean redaction, warnings: {:?}", sanitized.warnings);
    assert!(!sanitized.sanitized_text.contains("secret-client.com"));
    assert!(!sanitized.sanitized_text.contains("live_token_xyz_123456"));
    assert!(!sanitized.sanitized_text.contains("supersecretcookie999"));
    assert!(!sanitized.sanitized_text.contains("10.24.8.15"));
    assert!(!sanitized.sanitized_text.contains("AKIAIOSFODNN7EXAMPLE"));
    assert!(!sanitized.sanitized_text.contains("13812345678"));
    assert!(sanitized.sanitized_text.contains("{{TARGET_HOST}}"));
    assert!(sanitized.sanitized_text.contains("{{AUTH_TOKEN}}"));
    assert!(sanitized.sanitized_text.contains("{{SESSION_COOKIE}}"));
    assert!(sanitized.sanitized_text.contains("{{INTERNAL_IP}}"));
    assert!(sanitized.sanitized_text.contains("{{CLOUD_SECRET}}"));

    // 4. Stage Diff proposal into `漏洞绕过速查表/` -> Approve -> FTS5 instant hit -> Rollback
    let proposal = KbEvolutionWriter::stage_proposal(
        &store,
        &kb_root,
        &StageKbProposalRequest {
            project_id: Some("acme-src".to_string()),
            run_id: Some("run_evo_1".to_string()),
            project_mode: ProjectMode::Src,
            sample_kind: KbSampleKind::WafOrAuthBypass,
            operation: KbEvolutionOp::Create,
            file_name: "waf-json-bypass.md".to_string(),
            title: "WAF JSON 解析差异绕过".to_string(),
            raw_content: raw_md.to_string(),
            patch_target: None,
            surprise_score: distilled.surprise.score,
            evidence_sha256: Some("0123456789abcdef".to_string()),
            customer_domains: vec!["secret-client.com".to_string()],
        },
    )
    .unwrap();
    assert_eq!(proposal.target_dir, "漏洞绕过速查表");
    assert!(proposal.sanitization_passed);
    assert!(proposal.unified_diff.contains("+++ b/漏洞绕过速查表/waf-json-bypass.md"));

    let applied = KbEvolutionWriter::approve_and_apply(
        &store,
        &kb_root,
        &proposal.id,
        None,
        &["secret-client.com".to_string()],
    )
    .unwrap();
    let written_file = kb_root.join(&applied.written_rel_path);
    assert!(written_file.is_file());
    assert!(Path::new(&applied.backup_path).is_file());

    // Immediate FTS5 search hit check
    let fts_hits: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM kb_entries_fts WHERE kb_entries_fts MATCH 'TARGET_HOST'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(fts_hits >= 1, "FTS5 incremental reindex must match immediately after approval");

    // One-click rollback removes newly created file and clears FTS5 index
    KbEvolutionWriter::rollback_proposal(&store, &kb_root, &proposal.id).unwrap();
    assert!(!written_file.exists(), "rollback of created KB doc must remove file");
    let fts_after: i64 = store
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM kb_entries_fts WHERE kb_entries_fts MATCH 'TARGET_HOST'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(fts_after, 0, "rollback must clean FTS5 index");

    // 5. `evolution_telemetry` bridge consumed by `skillopt`
    record_run_telemetry(
        &store,
        &RunTelemetryInput {
            project_id: Some("acme-src".to_string()),
            run_id: "run_evo_1".to_string(),
            project_mode: ProjectMode::Src,
            active_skills: vec!["src-authz-idor-matrix".to_string()],
            kb_hit_count: 2,
            jev_confirmed_count: 1,
            jev_rejected_count: 0,
            waf_block_count: 1,
            bypass_after_block_count: 1,
            token_usage: 4200,
            elapsed_ms: 15000,
        },
    )
    .unwrap();
    let summaries = summarize_telemetry_for_skillopt(&store, 50).unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].skill_slug, "src-authz-idor-matrix");
    assert_eq!(summaries[0].jev_confirmed_total, 1);
    assert_eq!(summaries[0].bypass_success_total, 1);
}

/// T22: Repository governance & pure Apache-2.0 compliance gate.
#[test]
fn t22_repository_governance_and_apache_2_compliance_gate() {
    let root = repo_root();

    // 1. Standard LICENSE (Apache-2.0 Sections 1-9 + Appendix) and NOTICE present
    let license_text = fs::read_to_string(root.join("LICENSE")).expect("LICENSE must exist");
    assert!(license_text.contains("Apache License"));
    assert!(license_text.contains("Version 2.0, January 2004"));
    assert!(license_text.contains("9. Accepting Warranty or Additional Liability."));
    assert!(license_text.contains("APPENDIX: How to apply the Apache License to your work."));

    let notice_text = fs::read_to_string(root.join("NOTICE")).expect("NOTICE must exist");
    assert!(notice_text.contains("Copyright 2025-2026 RockeyRoc"));
    assert!(notice_text.contains("Apache License, Version 2.0"));

    // 2. `.gitignore` excludes local design docs
    let gitignore = fs::read_to_string(root.join(".gitignore")).expect(".gitignore must exist");
    assert!(gitignore.contains("DESIGN_*.md"));
    assert!(gitignore.contains("docs/design/"));

    // 3. Root Cargo.toml + all 12 crates + desktop Cargo.toml + package.json + tauri.conf.json are Apache-2.0
    let root_cargo = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(root_cargo.contains("license = \"Apache-2.0\""));

    for entry in fs::read_dir(root.join("crates")).unwrap().flatten() {
        let cargo_path = entry.path().join("Cargo.toml");
        if cargo_path.is_file() {
            let txt = fs::read_to_string(&cargo_path).unwrap();
            assert!(
                txt.contains("license.workspace = true") || txt.contains("license = \"Apache-2.0\""),
                "crate {:?} missing Apache-2.0 license",
                cargo_path
            );
        }
    }

    let desktop_cargo = fs::read_to_string(
        root.join("apps/handler-desktop/src-tauri/Cargo.toml"),
    )
    .unwrap();
    assert!(desktop_cargo.contains("license = \"Apache-2.0\""));

    let pkg_json: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(root.join("apps/handler-desktop/package.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(pkg_json["license"].as_str(), Some("Apache-2.0"));

    let tauri_conf: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(root.join("apps/handler-desktop/src-tauri/tauri.conf.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(tauri_conf["bundle"]["license"].as_str(), Some("Apache-2.0"));
    assert!(tauri_conf["bundle"]["licenseFile"]
        .as_str()
        .unwrap_or("")
        .ends_with("LICENSE"));

    // 4. `git ls-files` contains ZERO `DESIGN_*.md` files
    if let Ok(output) = Command::new("git")
        .arg("-C")
        .arg(&root)
        .arg("ls-files")
        .output()
    {
        if output.status.success() {
            let tracked = String::from_utf8_lossy(&output.stdout);
            for line in tracked.lines() {
                let file_name = Path::new(line)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("");
                assert!(
                    !file_name.starts_with("DESIGN_") && !file_name.starts_with("design-"),
                    "design doc must never be tracked in git: {line}"
                );
            }
        }
    }
}
