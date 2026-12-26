use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use handler_kb::{
    BackfillFindingInput, ExternalKbSourceKind, KbEntryDraft, KbListFilter, KbTier,
    KnowledgeBaseStore,
};
use tempfile::tempdir;

#[test]
fn t71_t72_t73_fts5_external_and_three_hooks() {
    let tmp = tempdir().unwrap();
    let db = tmp.path().join("kb.db");
    let t0 = Instant::now();
    let kb = KnowledgeBaseStore::open(&db).unwrap();
    let tax_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../kb/artex-taxonomy");
    let seeded = kb.seed_from_artex_taxonomy(&tax_dir, 40).unwrap();
    assert!(seeded >= 100, "expected >=100 seeded taxonomy entries, got {seeded}");
    let cold_ms = t0.elapsed().as_millis();
    assert!(cold_ms < 2000, "cold index too slow: {cold_ms}ms");

    let q0 = Instant::now();
    let hits = kb
        .list_and_search(&KbListFilter {
            query: Some("SQL Injection".to_string()),
            match_body: true,
            limit: Some(20),
            ..Default::default()
        })
        .unwrap();
    assert!(!hits.is_empty());
    assert!(q0.elapsed().as_millis() < 50);

    // T73: agent hooks + hit_count preservation on backfill
    let neg = kb
        .upsert_builtin_entry(KbEntryDraft {
            code: Some("neg-sqli-waf".to_string()),
            title: "负面情报：SQLi 静态 WAF 假阳性".to_string(),
            tier: Some(KbTier::Negative),
            category: "web-injection".to_string(),
            product: "WAF".to_string(),
            cwe_cve: "CWE-89".to_string(),
            tags: vec!["sqli".to_string(), "negative".to_string()],
            summary: "单次延迟不可信".to_string(),
            body: "SQL Injection 静态过滤页".to_string(),
            verified: false,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(neg.tier, KbTier::Negative);

    let bundle = kb.preflight_for_agent("SQL Injection").unwrap();
    assert!(bundle.ammo.len() <= 3 && bundle.playbook.len() <= 2 && bundle.negative.len() <= 2);

    let first_code = bundle.ammo[0].code.clone();
    let ui_read = kb.get_entry(&first_code, false, None).unwrap().unwrap();
    assert_eq!(ui_read.hit_count, 0);
    let agent_read = kb
        .get_entry(&first_code, true, Some("Handler task#7"))
        .unwrap()
        .unwrap();
    assert_eq!(agent_read.hit_count, 1);

    let bf = kb
        .backfill_from_finding(BackfillFindingInput {
            code: first_code.clone(),
            title: "Confirmed SQLi Evidence".to_string(),
            category: "web-injection".to_string(),
            product: "SampleApp".to_string(),
            cwe_cve: "CWE-89".to_string(),
            summary: "Verified timing".to_string(),
            body: "Verified via MAD timing".to_string(),
            engagement: "sample-src".to_string(),
            asset_target: "api.example.test".to_string(),
            verified: true,
            verified_note: "reproduced".to_string(),
            tags: vec!["sqli".to_string()],
        })
        .unwrap();
    assert!(bf.persisted);
    let after = kb.get_entry(&first_code, false, None).unwrap().unwrap();
    assert_eq!(after.hit_count, 1, "hit_count must be preserved on backfill");

    // T72: external source add / sha256 skip / disable / remove
    let ext_dir = tmp.path().join("obsidian_vault");
    fs::create_dir_all(&ext_dir).unwrap();
    fs::write(ext_dir.join("idor.md"), "# 越权实战笔记\n针对 SampleApp 的 IDOR 核查").unwrap();
    let src = kb
        .add_external_source("Obsidian Vault", ExternalKbSourceKind::Obsidian, ext_dir.to_str().unwrap(), 1.2)
        .unwrap();
    assert_eq!(src.entry_count, 1);
    let rep2 = kb.sync_external_source(&src.id).unwrap();
    assert_eq!(rep2.indexed, 0);
    assert_eq!(rep2.skipped_unchanged, 1);

    let ext_hits = kb
        .list_and_search(&KbListFilter {
            query: Some("越权实战".to_string()),
            match_body: true,
            ..Default::default()
        })
        .unwrap();
    assert!(!ext_hits.is_empty());

    kb.set_external_source_enabled(&src.id, false).unwrap();
    let disabled_hits = kb
        .list_and_search(&KbListFilter {
            query: Some("越权实战".to_string()),
            match_body: true,
            ..Default::default()
        })
        .unwrap();
    assert!(disabled_hits.is_empty());

    kb.remove_external_source(&src.id).unwrap();
    assert!(kb.list_external_sources().unwrap().is_empty());
}
