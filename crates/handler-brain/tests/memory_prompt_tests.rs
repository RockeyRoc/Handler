use std::fs;
use std::path::PathBuf;

use handler_brain::{
    assemble_three_layer_prompt, compute_memory_strength, DynamicPromptContext, MemoryKind,
    MemoryReadStatus, MemoryScope, MemoryVerdict, PromptRole, SharedMemoryEngine,
    SharedMemoryWriteRequest, TurnReminderContext,
};
use tempfile::tempdir;

#[test]
fn three_layer_prompt_preserves_static_prefix_and_isolates_notifications() {
    let role_body = "You are a coordinator. Delegate deep probes cleanly.";
    let dyn_ctx_t1 = DynamicPromptContext {
        host_label: "local-win".to_string(),
        work_dir: "E:\\Target".to_string(),
        available_tools: vec!["sqlmap".to_string(), "nuclei".to_string()],
        project_instructions: "Follow scope strictly.".to_string(),
        memory_digest: "## Digest\n- Confirmed SQLi on /login".to_string(),
        ..Default::default()
    };
    let rem_t1 = TurnReminderContext {
        active_skills: vec!["sqli-probe".to_string()],
        subagent_notifications: vec!["worker-1 finished probing /login".to_string()],
        pending_gates: vec![],
        context_pressure_hint: None,
        ..Default::default()
    };
    let rem_t2 = TurnReminderContext {
        active_skills: vec!["sqli-probe".to_string(), "auth-bypass".to_string()],
        subagent_notifications: vec!["worker-2 completed token check".to_string()],
        pending_gates: vec!["Gate G1 awaiting approval".to_string()],
        context_pressure_hint: Some("Context 72% full".to_string()),
        ..Default::default()
    };

    let p1 = assemble_three_layer_prompt(PromptRole::Coordinator, role_body, &dyn_ctx_t1, &rem_t1);
    let p2 = assemble_three_layer_prompt(PromptRole::Coordinator, role_body, &dyn_ctx_t1, &rem_t2);

    // Layer 1 MUST remain byte-identical across turns for KV Cache hits
    assert_eq!(p1.static_prefix, p2.static_prefix);
    assert!(p1.static_prefix.contains("Zero-Hallucination & Confirmed Evidence Iron Law"));
    assert!(p1.static_prefix.contains(role_body));
    // Layer 2 preserves AGENTS.md + Digest
    assert!(p1.dynamic_context.contains("Project Instructions (AGENTS.md)"));
    assert!(p1.dynamic_context.contains("Follow scope strictly."));
    // Layer 3 isolates notifications from user input
    assert!(p1.turn_reminder.contains("[SYSTEM NOTIFICATION - NOT USER INPUT]"));
    assert!(p2.turn_reminder.contains("<decision-gate>"));
    assert!(p2.turn_reminder.contains("Context Budget Hint: Context 72% full"));
}

#[test]
fn shared_memory_gate_corrupt_unknown_links_decay_digest_and_rrf() {
    let dir = tempdir().unwrap();
    let engine = SharedMemoryEngine::open(
        dir.path().join("memory"),
        dir.path().join("handler.db"),
    )
    .unwrap();

    // 1. Unconfirmed Finding targeting shared project scope -> downgraded to Agent scope
    let downgraded = engine
        .write(SharedMemoryWriteRequest {
            slug: Some("unverified-ssrf".to_string()),
            scope: MemoryScope::Project,
            project_id: Some("proj-alpha".to_string()),
            agent_id: Some("worker-1".to_string()),
            kind: MemoryKind::Finding,
            title: "Potential SSRF on webhook".to_string(),
            body: "Saw timeout on /webhook, unverified.".to_string(),
            tags: vec!["ssrf".to_string()],
            verdict: Some(MemoryVerdict::Draft),
            evidence_path: None,
            pinned: false,
            human_confirmed: false,
            strict_gate: false,
        })
        .unwrap();
    assert_eq!(downgraded.scope, MemoryScope::Agent);
    assert!(downgraded.gate_downgraded);

    // Strict gate refuses unconfirmed shared finding
    let strict_err = engine.write(SharedMemoryWriteRequest {
        slug: Some("strict-fail".to_string()),
        scope: MemoryScope::Everywhere,
        project_id: None,
        agent_id: Some("worker-1".to_string()),
        kind: MemoryKind::Finding,
        title: "Unconfirmed RCE".to_string(),
        body: "Guessed RCE".to_string(),
        tags: vec![],
        verdict: Some(MemoryVerdict::Draft),
        evidence_path: None,
        pinned: false,
        human_confirmed: false,
        strict_gate: true,
    });
    assert!(strict_err.is_err());

    // 2. Confirmed Finding with evidence_path enters Project scope cleanly
    let confirmed = engine
        .write(SharedMemoryWriteRequest {
            slug: Some("confirmed-sqli-login".to_string()),
            scope: MemoryScope::Project,
            project_id: Some("proj-alpha".to_string()),
            agent_id: Some("worker-1".to_string()),
            kind: MemoryKind::Finding,
            title: "Confirmed SQLi on /login".to_string(),
            body: "SQLi verified against [[token-leak-note]] and JWT signer.".to_string(),
            tags: vec!["sqli".to_string(), "auth".to_string()],
            verdict: Some(MemoryVerdict::Confirmed),
            evidence_path: Some("artifacts/sqli_poc.txt".to_string()),
            pinned: false,
            human_confirmed: false,
            strict_gate: true,
        })
        .unwrap();
    assert_eq!(confirmed.scope, MemoryScope::Project);
    assert!(!confirmed.gate_downgraded);

    // Second note for 1-2 hop wikilink graph spreading
    let linked = engine
        .write(SharedMemoryWriteRequest {
            slug: Some("token-leak-note".to_string()),
            scope: MemoryScope::Project,
            project_id: Some("proj-alpha".to_string()),
            agent_id: Some("worker-2".to_string()),
            kind: MemoryKind::Project,
            title: "JWT Signer Rotation".to_string(),
            body: "Service trusts weak HMAC secret; references [[jwt-rotation-policy]].".to_string(),
            tags: vec!["jwt".to_string()],
            verdict: None,
            evidence_path: None,
            pinned: true,
            human_confirmed: true,
            strict_gate: false,
        })
        .unwrap();
    assert!(linked.pinned);

    engine
        .write(SharedMemoryWriteRequest {
            slug: Some("jwt-rotation-policy".to_string()),
            scope: MemoryScope::Everywhere,
            project_id: None,
            agent_id: None,
            kind: MemoryKind::Reference,
            title: "Global Key Policy".to_string(),
            body: "All HMAC secrets under 256 bits fail audit.".to_string(),
            tags: vec!["policy".to_string()],
            verdict: None,
            evidence_path: None,
            pinned: false,
            human_confirmed: true,
            strict_gate: false,
        })
        .unwrap();

    // Bidirectional links
    let links = engine.get_bidirectional_links("token-leak-note").unwrap();
    assert!(links.contains(&"confirmed-sqli-login".to_string()));
    assert!(links.contains(&"jwt-rotation-policy".to_string()));

    // 3. FTS5 search + 2-hop graph spreading finds `jwt-rotation-policy` from `sqli` query
    let hits = engine
        .search_with_optional_vector("SQLi", None, None, None, Some("proj-alpha"), 10)
        .unwrap();
    assert!(hits.iter().any(|h| h.record.slug == "confirmed-sqli-login" && h.via_graph_hop == 0));
    assert!(hits.iter().any(|h| h.record.slug == "token-leak-note" && h.via_graph_hop == 1));
    assert!(hits.iter().any(|h| h.record.slug == "jwt-rotation-policy" && h.via_graph_hop == 2));

    // 4. RRF vector + FTS5 mock fusion boosts semantically matched item
    engine
        .store_embedding("jwt-rotation-policy", "mock-embed", &[0.99, 0.01, 0.0])
        .unwrap();
    engine
        .store_embedding("confirmed-sqli-login", "mock-embed", &[0.0, 0.1, 0.99])
        .unwrap();
    let vec_hits = engine
        .search_with_optional_vector(
            "unrelated_token_xyz",
            Some(&[1.0, 0.0, 0.0]),
            None,
            None,
            None,
            5,
        )
        .unwrap();
    assert_eq!(vec_hits.first().unwrap().record.slug, "jwt-rotation-policy");

    // 5. Digest stays strictly within token budget
    let digest = engine
        .build_agent_digest(Some("proj-alpha"), Some("worker-1"), 120)
        .unwrap();
    assert!(!digest.is_empty());
    assert!(digest.chars().count() <= 120 * 3);

    // 6. Exponential decay (lambda=0.05 => ~14d half-life), EXCEPT pinned & Confirmed findings
    let normal_0 = compute_memory_strength(0.0, 0, false, false);
    let normal_14 = compute_memory_strength(14.0, 0, false, false);
    assert!((normal_14 / normal_0 - 0.5).abs() < 0.01);
    let pinned_0 = compute_memory_strength(0.0, 0, true, false);
    let pinned_30 = compute_memory_strength(30.0, 0, true, false);
    let confirmed_0 = compute_memory_strength(0.0, 0, false, true);
    let confirmed_30 = compute_memory_strength(30.0, 0, false, true);
    assert!((pinned_30 - pinned_0).abs() < 1e-6);
    assert!((confirmed_30 - confirmed_0).abs() < 1e-6);
    assert!(pinned_30 > normal_0);

    // 7. Corrupt file yields MemoryReadStatus::Unknown instead of panic/fabrication
    fs::write(PathBuf::from(&confirmed.file_path), "CORRUPT NO FRONTMATTER").unwrap();
    match engine.read("confirmed-sqli-login").unwrap() {
        MemoryReadStatus::Unknown { slug, .. } => assert_eq!(slug, "confirmed-sqli-login"),
        other => panic!("expected Unknown on corrupted memory file, got {other:?}"),
    }
}
