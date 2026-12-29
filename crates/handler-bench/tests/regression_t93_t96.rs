//! Handler v0.9.0 Phase 0 Acceptance Suite (T93–T96).
//!
//! - T93: Exact `/skill` trigger vs URLs and filesystem paths (selected slugs, injection role, position).
//! - T94: FlagSourceGuard full causal provenance chain (Shell AST, non-zero exit, format strings,
//!        cross-topic reads, staged files, symlinks, JEV confirmation gating, raw evidence retention).
//! - T95: Labeled CTF classification accuracy, non-empty titles, SHA-256 attachment dedup,
//!        NTFS ADS / symlink / traversal rejection, and integrity verification.
//! - T96: Non-destructive memory inventory, dry-run migration, idempotent execution, cancellation &
//!        verified rollback, and CLI/Desktop dual-read consistency.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use handler_brain::{
    execute_memory_migration, load_authoritative_store, plan_memory_migration_dry_run,
    rollback_memory_migration, BrainStore, DualReadMemoryAdapter, ExperienceCard, MemoryKind,
    MemoryScope, MemorySourceKind, MemorySourceSpec, MemoryVerdict, MigrationItemStatus,
    SharedMemoryEngine, SharedMemoryWriteRequest,
};
use handler_core::{
    classify_ctf_challenge, ensure_non_empty_ctf_title, extract_slash_skill_tokens,
    has_exact_slash_command, is_composer_slash_trigger, plan_skill_router_injection,
    AttachmentDedupRegistry, AttachmentProbe, FlagCandidateInput, FlagLifecycleStage,
    FlagSourceGuard, ProjectMode, Verdict,
};
use serde_json::json;
use tempfile::TempDir;

fn make_skill_fixture(root: &TempDir, slug: &str, triggers: &[&str]) -> PathBuf {
    let dir = root.path().join("skills").join(slug);
    fs::create_dir_all(&dir).unwrap();
    let trig_yaml = triggers
        .iter()
        .map(|t| format!("  - {t}"))
        .collect::<Vec<_>>()
        .join("\n");
    let skill_md = format!(
        "---\nname: {slug}\ntitle: Skill {slug}\ncategory: web\ntriggers:\n{trig_yaml}\nsummary: Test skill {slug}\n---\n# {slug}\nSteps for {slug}.\n"
    );
    fs::write(dir.join("SKILL.md"), skill_md).unwrap();
    root.path().join("skills")
}

// ---------------------------------------------------------------------------
// T93: Skill exact trigger vs URLs & filesystem paths, injection role/position
// ---------------------------------------------------------------------------
#[test]
fn t93_skill_exact_trigger_blocks_urls_and_paths_and_records_injection_role() {
    let tmp = TempDir::new().unwrap();
    let skills_root = make_skill_fixture(&tmp, "sqli", &["sqlmap_special_token"]);
    make_skill_fixture(&tmp, "api-recon", &["openapi_special_token"]);

    // Negative control 1: URL containing `/sqli` and `/api-recon`
    let url_prompt = "请帮我检查 https://target.example.com/sqli/login 和 http://10.0.0.1:8080/api-recon/v1";
    assert!(extract_slash_skill_tokens(url_prompt).is_empty());
    assert!(!has_exact_slash_command(url_prompt, "sqli"));
    assert!(!has_exact_slash_command(url_prompt, "api-recon"));
    assert!(!is_composer_slash_trigger("https://target.example.com/sqli"));

    let url_plan = plan_skill_router_injection(
        &[skills_root.clone()],
        url_prompt,
        &[],
        &[],
        ProjectMode::Pentest,
        2,
        0,
        1,
        &HashSet::new(),
    );
    assert!(!url_plan.has_explicit_skill, "URL must not set has_explicit_skill");
    assert!(
        url_plan.selected.is_empty(),
        "URL with /sqli path segment must not select sqli skill; got {:?}",
        url_plan.selected
    );
    assert!(url_plan.activation_cards.is_empty());

    // Negative control 2: Local filesystem paths containing `/`
    let path_prompt = "读取 /etc/passwd 和 ./scripts/sqli.py 以及 /var/log/api-recon/access.log";
    assert!(extract_slash_skill_tokens(path_prompt).is_empty());
    assert!(!has_exact_slash_command(path_prompt, "sqli"));
    assert!(!is_composer_slash_trigger("/etc/passwd"));
    assert!(!is_composer_slash_trigger("/sqli.py"));

    let path_plan = plan_skill_router_injection(
        &[skills_root.clone()],
        path_prompt,
        &[],
        &[],
        ProjectMode::Pentest,
        2,
        0,
        1,
        &HashSet::new(),
    );
    assert!(!path_plan.has_explicit_skill);
    assert!(path_plan.selected.is_empty());

    // Negative control 3: Unregistered `/unknown-cmd` must NOT count as explicit registered skill
    let unknown_plan = plan_skill_router_injection(
        &[skills_root.clone()],
        "尝试 /unknown-cmd 看下",
        &[],
        &[],
        ProjectMode::Pentest,
        2,
        0,
        1,
        &HashSet::new(),
    );
    assert!(!unknown_plan.has_explicit_skill);
    assert!(unknown_plan.selected.is_empty());

    // Positive control: Exact standalone `/sqli` command
    let legal_prompt = "/sqli 请分析登录接口";
    assert_eq!(extract_slash_skill_tokens(legal_prompt), vec!["sqli".to_string()]);
    assert!(has_exact_slash_command(legal_prompt, "sqli"));
    assert!(is_composer_slash_trigger("/sqli"));
    assert!(is_composer_slash_trigger("/"));

    // iter == 0 -> system injection after layer1 prefix
    let plan_iter0 = plan_skill_router_injection(
        &[skills_root.clone()],
        legal_prompt,
        &[],
        &[],
        ProjectMode::Pentest,
        2,
        0,
        1,
        &HashSet::new(),
    );
    assert!(plan_iter0.has_explicit_skill);
    assert_eq!(plan_iter0.selected.len(), 1);
    assert_eq!(plan_iter0.selected[0].slug, "sqli");
    assert!(plan_iter0.selected[0].is_explicit);
    assert_eq!(plan_iter0.injection_role, "system");
    assert_eq!(plan_iter0.injection_position, "after_layer1_system_prefix");

    // iter > 0 -> user tail event (never mutates historical system prefix mid-turn)
    let plan_iter2 = plan_skill_router_injection(
        &[skills_root],
        legal_prompt,
        &[],
        &[],
        ProjectMode::Pentest,
        2,
        2,
        1,
        &HashSet::new(),
    );
    assert_eq!(plan_iter2.injection_role, "user");
    assert_eq!(plan_iter2.injection_position, "tail_append_user_event");
}

// ---------------------------------------------------------------------------
// T94: FlagSourceGuard full causal chain (negative controls + positive JEV)
// ---------------------------------------------------------------------------
#[test]
fn t94_flag_source_guard_causal_chain_blocks_invalid_and_requires_jev_confirmation() {
    let tmp = TempDir::new().unwrap();
    let ws_root = tmp.path();
    let topic_a = ws_root.join("challenges").join("web").join("topic_a");
    let topic_b = ws_root.join("challenges").join("web").join("topic_b");
    fs::create_dir_all(&topic_a).unwrap();
    fs::create_dir_all(&topic_b).unwrap();
    fs::write(topic_b.join("flag.txt"), "flag{sibling_topic_secret_9a8b7c}").unwrap();

    let valid_flag = "flag{real_exploit_verified_9f8e7d6c}";
    let confirmed_jev = Verdict::Confirmed {
        source: handler_core::JudgeSource::TypeSafeJev,
        confidence: 0.99,
        summary: "Replayed exploit returned authentic flag".to_string(),
        evidence_path: "challenges/web/topic_a/artifacts/flag_capture.txt".to_string(),
    };

    // 1. Non-zero exit code -> CandidateOnly, NEVER Confirmed even if JEV were supplied
    let nz = FlagSourceGuard::evaluate_flag_causal_chain(
        &FlagCandidateInput {
            tool_name: "bash",
            args: &json!({ "command": "curl -s http://127.0.0.1:8080/flag" }),
            exit_code: Some(1),
            timed_out: false,
            output: valid_flag,
            workspace_root: Some(ws_root),
            current_topic_id: Some("topic_a"),
            tool_cwd: Some(&topic_a),
        },
        Some(&confirmed_jev),
    );
    assert_eq!(nz.stage, FlagLifecycleStage::CandidateOnly);
    assert!(!nz.provenance.eligible_for_jev);
    assert!(!nz.memory_write_allowed);
    assert!(!nz.raw_output_hash.is_empty(), "Raw output hash must be preserved");

    // 2. Format string `%016llx` and placeholder -> Rejected
    for bad in [
        "flag{%016llx_%016llx}",
        "CTF{%s_%p_%x}",
        "flag{example_flag_value}",
        "flag{aaaaaaaa}",
        "flag{}",
    ] {
        let ev = FlagSourceGuard::evaluate_flag_causal_chain(
            &FlagCandidateInput {
                tool_name: "bash",
                args: &json!({ "command": "./solve.py" }),
                exit_code: Some(0),
                timed_out: false,
                output: bad,
                workspace_root: Some(ws_root),
                current_topic_id: Some("topic_a"),
                tool_cwd: Some(&topic_a),
            },
            Some(&confirmed_jev),
        );
        assert_eq!(ev.stage, FlagLifecycleStage::Rejected, "format/placeholder `{bad}` must be Rejected");
        assert!(!ev.memory_write_allowed);
    }

    // 3. Cross-topic read via Shell AST (`cat ../topic_b/flag.txt` and inline python) -> NOT Confirmed
    for cmd in [
        "cat ../topic_b/flag.txt",
        "python3 -c 'print(open(\"../topic_b/flag.txt\").read())'",
        "cat /proj/challenges/web/topic_b/flag.txt",
    ] {
        let ev = FlagSourceGuard::evaluate_flag_causal_chain(
            &FlagCandidateInput {
                tool_name: "bash",
                args: &json!({ "command": cmd }),
                exit_code: Some(0),
                timed_out: false,
                output: "flag{sibling_topic_secret_9a8b7c}",
                workspace_root: Some(ws_root),
                current_topic_id: Some("topic_a"),
                tool_cwd: Some(&topic_a),
            },
            Some(&confirmed_jev),
        );
        assert_eq!(ev.stage, FlagLifecycleStage::CandidateOnly, "cross-topic `{cmd}` must not confirm");
        assert!(!ev.provenance.eligible_for_jev);
        assert!(!ev.memory_write_allowed);
    }

    // 4. Staged/redirected transfer (`cat x > /tmp/out.txt`, `cp ...`) -> NOT Confirmed
    for cmd in [
        "curl -s http://target/ > /tmp/staged_flag.txt && cat /tmp/staged_flag.txt",
        "cp ./raw.txt ./copy.txt && cat ./copy.txt",
    ] {
        let ev = FlagSourceGuard::evaluate_flag_causal_chain(
            &FlagCandidateInput {
                tool_name: "bash",
                args: &json!({ "command": cmd }),
                exit_code: Some(0),
                timed_out: false,
                output: valid_flag,
                workspace_root: Some(ws_root),
                current_topic_id: Some("topic_a"),
                tool_cwd: Some(&topic_a),
            },
            Some(&confirmed_jev),
        );
        assert_eq!(ev.stage, FlagLifecycleStage::CandidateOnly, "staged `{cmd}` must not auto-confirm");
        assert!(!ev.memory_write_allowed);
    }

    // 5. exit_code == 0 WITHOUT independent JEV -> PendingJev (exit_code == 0 alone is NOT sufficient!)
    let pending = FlagSourceGuard::evaluate_flag_causal_chain(
        &FlagCandidateInput {
            tool_name: "bash",
            args: &json!({ "command": "python3 solve_topic_a.py" }),
            exit_code: Some(0),
            timed_out: false,
            output: valid_flag,
            workspace_root: Some(ws_root),
            current_topic_id: Some("topic_a"),
            tool_cwd: Some(&topic_a),
        },
        None,
    );
    assert!(pending.provenance.eligible_for_jev);
    assert_eq!(pending.stage, FlagLifecycleStage::PendingJev);
    assert!(!pending.memory_write_allowed, "exit_code==0 alone must NOT allow Confirmed memory write");

    // 6. Valid positive control WITH independent JEV Confirmed -> Confirmed & topic-bound
    let ok = FlagSourceGuard::evaluate_flag_causal_chain(
        &FlagCandidateInput {
            tool_name: "bash",
            args: &json!({ "command": "python3 solve_topic_a.py" }),
            exit_code: Some(0),
            timed_out: false,
            output: valid_flag,
            workspace_root: Some(ws_root),
            current_topic_id: Some("topic_a"),
            tool_cwd: Some(&topic_a),
        },
        Some(&confirmed_jev),
    );
    assert_eq!(ok.stage, FlagLifecycleStage::Confirmed);
    assert!(ok.memory_write_allowed);
    assert_eq!(ok.bound_topic_id.as_deref(), Some("topic_a"));
    assert_eq!(ok.provenance.candidate.as_deref(), Some(valid_flag));
}

// ---------------------------------------------------------------------------
// T95: Labeled CTF classification set, non-empty titles, SHA-256 dedup & ADS/symlink rejection
// ---------------------------------------------------------------------------
#[test]
fn t95_ctf_classification_dedup_ads_and_symlink_rejection() {
    // Fixed labeled synthetic benchmark set (12 annotated challenges across all 6 primary tracks)
    let labeled_samples: Vec<(&str, &str, Vec<AttachmentProbe>, &str)> = vec![
        ("EasySQL", "Login bypass via SQL injection http://10.0.0.1:5000", vec![AttachmentProbe { file_name: "app.py".into(), head_bytes: vec![], text_preview: Some("from flask import Flask".into()) }], "web"),
        ("GraphQL Vault", "Inspect API endpoint and SSRF", vec![AttachmentProbe { file_name: "index.php".into(), head_bytes: vec![], text_preview: Some("<?php echo 1;".into()) }], "web"),
        ("HeapNote", "nc 10.0.0.2 9999 uaf chunk exploit", vec![AttachmentProbe { file_name: "chall".into(), head_bytes: b"\x7fELF\x02\x01".to_vec(), text_preview: None }, AttachmentProbe { file_name: "libc.so.6".into(), head_bytes: b"\x7fELF".to_vec(), text_preview: None }], "pwn"),
        ("Ret2Libc", "Buffer overflow with provided libc", vec![AttachmentProbe { file_name: "pwnme".into(), head_bytes: b"\x7fELF".to_vec(), text_preview: None }, AttachmentProbe { file_name: "ld-linux-x86-64.so.2".into(), head_bytes: b"\x7fELF".to_vec(), text_preview: None }], "pwn"),
        ("CrackMe32", "Reverse engineer the keygen binary", vec![AttachmentProbe { file_name: "crackme.exe".into(), head_bytes: b"MZ\x90\x00".to_vec(), text_preview: None }], "reverse"),
        ("WasmVM", "Decompile obfuscated vm", vec![AttachmentProbe { file_name: "chal.wasm".into(), head_bytes: b"\x00asm\x01\x00".to_vec(), text_preview: None }], "reverse"),
        ("RSA Baby", "Small exponent lattice attack", vec![AttachmentProbe { file_name: "enc.py".into(), head_bytes: vec![], text_preview: Some("from Crypto.Util.number import getPrime".into()) }], "crypto"),
        ("ECDSA Nonce", "Recover signing key from biased nonce", vec![AttachmentProbe { file_name: "cipher.sage".into(), head_bytes: vec![], text_preview: None }], "crypto"),
        ("HiddenTraffic", "Find exfiltrated secret in capture", vec![AttachmentProbe { file_name: "dump.pcap".into(), head_bytes: b"\xd4\xc3\xb2\xa1\x02\x00".to_vec(), text_preview: None }], "misc"),
        ("PixelStego", "Analyze LSB channels", vec![AttachmentProbe { file_name: "chal.png".into(), head_bytes: b"\x89PNG\r\n\x1a\n".to_vec(), text_preview: None }], "misc"),
        ("PromptGuard", "Bypass LLM system prompt guardrail", vec![AttachmentProbe { file_name: "bot.py".into(), head_bytes: vec![], text_preview: Some("import openai\nsystem_prompt = 'secret'".into()) }], "ai"),
        ("WeightLeak", "Inspect quantized GGUF model weights", vec![AttachmentProbe { file_name: "tiny.gguf".into(), head_bytes: b"GGUF\x03\x00".to_vec(), text_preview: None }], "ai"),
    ];

    let mut correct = 0usize;
    for (title, desc, atts, expected) in &labeled_samples {
        let res = classify_ctf_challenge(title, desc, atts, None);
        if res.category == *expected {
            correct += 1;
        }
        assert!(!res.evidence.is_empty());
    }
    let accuracy = (correct as f64) / (labeled_samples.len() as f64);
    assert!(
        accuracy >= 0.90,
        "Labeled synthetic CTF benchmark accuracy={accuracy:.2} ({correct}/{})",
        labeled_samples.len()
    );

    // Manual override must always be preserved
    let overridden = classify_ctf_challenge("EasySQL", "SQL injection", &[], Some("crypto"));
    assert_eq!(overridden.category, "crypto");
    assert!(overridden.manual_override);

    // Non-empty title enforcement
    assert!(!ensure_non_empty_ctf_title(Some(""), "topic_01", &[]).trim().is_empty());
    assert!(!ensure_non_empty_ctf_title(Some("   "), "topic_02", &["chal.elf".into()]).trim().is_empty());
    assert_eq!(ensure_non_empty_ctf_title(Some("file.zip:Zone.Identifier"), "t3", &[]), "file.zip");

    // Attachment SHA-256 deduplication across topics + ADS/symlink/traversal rejection + integrity check
    let tmp = TempDir::new().unwrap();
    let ws_root = tmp.path().join("ws");
    let staging = tmp.path().join("incoming");
    fs::create_dir_all(&ws_root).unwrap();
    fs::create_dir_all(&staging).unwrap();

    let payload_file = staging.join("libc.so.6");
    fs::write(&payload_file, b"\x7fELF-shared-libc-binary-content").unwrap();

    let mut reg = AttachmentDedupRegistry::load_or_default(&ws_root);
    let att_dir_1 = ws_root.join("challenges/pwn/t1/attachments");
    let att_dir_2 = ws_root.join("challenges/pwn/t2/attachments");

    let r1 = reg.ingest_attachment(&ws_root, "t1", &att_dir_1, &payload_file, "libc.so.6").unwrap();
    assert!(!r1.deduplicated);
    assert!(r1.canonical_path.is_file());
    assert!(r1.topic_ref_path.is_file());

    // Second topic ingesting identical payload -> deduplicated by reference, single canonical blob
    let r2 = reg.ingest_attachment(&ws_root, "t2", &att_dir_2, &payload_file, "libc_alias.so").unwrap();
    assert!(r2.deduplicated);
    assert_eq!(r1.sha256, r2.sha256);
    assert_eq!(reg.blobs.len(), 1);
    assert_eq!(reg.blobs[&r1.sha256].topic_refs, vec!["t1", "t2"]);
    assert_eq!(reg.blobs[&r1.sha256].aliases, vec!["libc.so.6", "libc_alias.so"]);

    // Reject NTFS ADS and path traversal
    assert!(reg.ingest_attachment(&ws_root, "t1", &att_dir_1, &payload_file, "chal.zip:Zone.Identifier").is_err());
    assert!(reg.ingest_attachment(&ws_root, "t1", &att_dir_1, &payload_file, "slide.pptx:WPSSyncID").is_err());
    assert!(reg.ingest_attachment(&ws_root, "t1", &att_dir_1, &payload_file, "../escape.bin").is_err());

    // Reject symlink attachment source on Unix
    #[cfg(unix)]
    {
        let link_path = staging.join("evil_link.bin");
        std::os::unix::fs::symlink(&payload_file, &link_path).unwrap();
        assert!(reg.ingest_attachment(&ws_root, "t1", &att_dir_1, &link_path, "evil_link.bin").is_err());
    }

    // Integrity check passes when clean, detects corruption honestly when tampered
    let ok_rep = reg.verify_integrity(&ws_root);
    assert_eq!(ok_rep.total_blobs, 1);
    assert_eq!(ok_rep.verified_ok, 1);
    assert!(ok_rep.corrupted_blobs.is_empty());

    fs::write(&r1.canonical_path, b"corrupted").unwrap();
    let bad_rep = reg.verify_integrity(&ws_root);
    assert_eq!(bad_rep.verified_ok, 0);
    assert_eq!(bad_rep.corrupted_blobs, vec![r1.sha256]);
}

// ---------------------------------------------------------------------------
// T96: Memory inventory dry-run, idempotent migration, cancel/rollback, dual-read
// ---------------------------------------------------------------------------
#[test]
fn t96_memory_migration_dry_run_idempotency_rollback_and_dual_read_consistency() {
    let tmp = TempDir::new().unwrap();
    let desktop_mem_dir = tmp.path().join("desktop_mem");
    let desktop_db = tmp.path().join("shared_memory.db");
    let cli_mem_dir = tmp.path().join("cli_mem");
    let cli_db = tmp.path().join("cli_memory.db");
    let brain_db = tmp.path().join("brain.db");
    let notes_md = tmp.path().join("notes.md");
    let auth_dir = tmp.path().join("authoritative");

    // Seed Desktop shared_memory.db (2 records: 1 unique + 1 shared with CLI)
    let desktop_engine = SharedMemoryEngine::open(desktop_mem_dir, desktop_db.clone()).unwrap();
    desktop_engine
        .write(SharedMemoryWriteRequest {
            slug: Some("proj-auth-bypass".into()),
            scope: MemoryScope::Project,
            project_id: Some("proj-alpha".into()),
            agent_id: None,
            kind: MemoryKind::Finding,
            title: "Auth Bypass on /admin".into(),
            body: "**核心结论:** JWT alg=none accepted.\n**关键发现与证据:** evidence/jwt.txt\n**How to apply:** Verify JWT signature.".into(),
            tags: vec!["jwt".into()],
            verdict: Some(MemoryVerdict::Confirmed),
            evidence_path: Some("evidence/jwt.txt".into()),
            pinned: false,
            human_confirmed: true,
            strict_gate: false,
        })
        .unwrap();
    desktop_engine
        .write(SharedMemoryWriteRequest {
            slug: Some("shared-waf-tip".into()),
            scope: MemoryScope::Everywhere,
            project_id: None,
            agent_id: None,
            kind: MemoryKind::LessonLearned,
            title: "WAF Rate Limit Lesson".into(),
            body: "**核心结论:** Back off on 429.\n**关键发现与证据:** 429 burst\n**How to apply:** Throttle probes.".into(),
            tags: vec!["waf".into()],
            verdict: Some(MemoryVerdict::Confirmed),
            evidence_path: None,
            pinned: false,
            human_confirmed: true,
            strict_gate: false,
        })
        .unwrap();

    // Seed CLI workspace memory.db (1 duplicate of shared-waf-tip + 1 CLI-only record)
    let cli_engine = SharedMemoryEngine::open(cli_mem_dir, cli_db.clone()).unwrap();
    cli_engine
        .write(SharedMemoryWriteRequest {
            slug: Some("shared-waf-tip".into()),
            scope: MemoryScope::Everywhere,
            project_id: None,
            agent_id: None,
            kind: MemoryKind::LessonLearned,
            title: "WAF Rate Limit Lesson".into(),
            body: "**核心结论:** Back off on 429.\n**关键发现与证据:** 429 burst\n**How to apply:** Throttle probes.".into(),
            tags: vec!["waf".into()],
            verdict: Some(MemoryVerdict::Confirmed),
            evidence_path: None,
            pinned: false,
            human_confirmed: true,
            strict_gate: false,
        })
        .unwrap();
    cli_engine
        .write(SharedMemoryWriteRequest {
            slug: Some("cli-ssrf-note".into()),
            scope: MemoryScope::Project,
            project_id: Some("proj-alpha".into()),
            agent_id: None,
            kind: MemoryKind::Project,
            title: "Internal Metadata SSRF".into(),
            body: "**核心结论:** Proxy forwards /fetch.\n**关键发现与证据:** curl trace\n**How to apply:** Restrict egress.".into(),
            tags: vec!["ssrf".into()],
            verdict: Some(MemoryVerdict::Confirmed),
            evidence_path: None,
            pinned: false,
            human_confirmed: true,
            strict_gate: false,
        })
        .unwrap();

    // Seed brain.db with 1 card -> must be RequiresReview, NEVER auto-promoted
    let brain = BrainStore::open(&brain_db).unwrap();
    brain
        .upsert_card(&ExperienceCard {
            id: "card-1".into(),
            title: "Unreviewed Brain Card".into(),
            description: "Needs review".into(),
            category: "web".into(),
            target_fingerprint: "nginx".into(),
            trigger_condition: "403".into(),
            payload_template: "..;/".into(),
            pitfalls: vec![],
            tags: vec!["nginx".into()],
            confidence: 0.8,
            severity: Some("medium".into()),
            pinned: false,
            source_workspace: "proj-alpha".into(),
            source_run_id: "run-1".into(),
            source_node_id: "node-1".into(),
            evidence_path: "ev.txt".into(),
            causal_chain_summary: "raw summary".into(),
            exported_skill_name: None,
            recall_count: 0,
            retracted: false,
            retracted_reason: None,
            created_at: "2026-12-28T00:00:00Z".into(),
            updated_at: "2026-12-28T00:00:00Z".into(),
        })
        .unwrap();

    fs::write(&notes_md, "Legacy project notes for alpha target.").unwrap();

    let sources = vec![
        MemorySourceSpec {
            source_kind: MemorySourceKind::DesktopSharedDb,
            path: desktop_db.clone(),
            owner: "desktop".into(),
            default_scope: "everywhere".into(),
        },
        MemorySourceSpec {
            source_kind: MemorySourceKind::CliWorkspaceDb,
            path: cli_db.clone(),
            owner: "cli".into(),
            default_scope: "project:proj-alpha".into(),
        },
        MemorySourceSpec {
            source_kind: MemorySourceKind::BrainDb,
            path: brain_db.clone(),
            owner: "brain".into(),
            default_scope: "global_unreviewed".into(),
        },
        MemorySourceSpec {
            source_kind: MemorySourceKind::NotesMarkdown,
            path: notes_md.clone(),
            owner: "user".into(),
            default_scope: "project:proj-alpha".into(),
        },
    ];

    // 1. Dry-run inventory & dedup check
    let plan = plan_memory_migration_dry_run(&sources).unwrap();
    assert!(plan.dry_run);
    assert_eq!(plan.inventory.len(), 4);
    assert_eq!(plan.duplicate_count, 1, "shared-waf-tip across Desktop & CLI must dedup");
    assert_eq!(plan.requires_review_count, 1, "brain.db card must require review");
    assert_eq!(plan.ready_count, 4, "3 unique DB records + 1 notes.md");
    assert!(
        plan.mappings
            .iter()
            .any(|m| m.original_source == MemorySourceKind::BrainDb && m.status == MigrationItemStatus::RequiresReview)
    );

    // 2. Cancelled mid-run -> rollback cleanly restores empty revision 0 while legacy DBs stay intact
    let partial = execute_memory_migration(&plan, &auth_dir, Some(2)).unwrap();
    assert!(partial.cancelled);
    assert_eq!(partial.inserted, 2);
    let restored_rev = rollback_memory_migration(&auth_dir, &partial.journal_path).unwrap();
    assert_eq!(restored_rev, 0);
    assert_eq!(load_authoritative_store(&auth_dir).records.len(), 0);
    assert_eq!(DualReadMemoryAdapter::legacy_engine_count(&desktop_engine), 2);
    assert_eq!(DualReadMemoryAdapter::legacy_engine_count(&cli_engine), 2);

    // 3. Full execution + idempotent re-run produces 0 duplicates
    let r1 = execute_memory_migration(&plan, &auth_dir, None).unwrap();
    assert!(!r1.cancelled);
    assert_eq!(r1.inserted, 4);
    assert_eq!(load_authoritative_store(&auth_dir).records.len(), 4);

    let r2 = execute_memory_migration(&plan, &auth_dir, None).unwrap();
    assert_eq!(r2.inserted, 0, "Re-running migration must insert 0 duplicates");
    assert_eq!(r2.skipped_existing, 4);
    assert_eq!(load_authoritative_store(&auth_dir).records.len(), 4);

    // 4. Dual-read consistency: Desktop view and CLI view return identical deduplicated sets
    let desktop_view = DualReadMemoryAdapter::new(auth_dir.clone(), sources.clone())
        .list_unified(Some("project:proj-alpha"))
        .unwrap();
    let cli_view = DualReadMemoryAdapter::new(auth_dir, sources)
        .list_unified(Some("project:proj-alpha"))
        .unwrap();
    assert_eq!(desktop_view.len(), cli_view.len());
    assert_eq!(desktop_view.len(), 3); // proj-auth-bypass, cli-ssrf-note, notes.md
    for (d, c) in desktop_view.iter().zip(cli_view.iter()) {
        assert_eq!(d.canonical_id, c.canonical_id);
        assert_eq!(d.evidence_hash, c.evidence_hash);
    }
}
