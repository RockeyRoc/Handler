use handler_core::{CoreError, CtfLedger};
use serde_json::json;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn ledger_at(root: &Path, entries: serde_json::Value) -> Vec<u8> {
    let dir = root.join(".handler");
    fs::create_dir_all(&dir).unwrap();
    let bytes = serde_json::to_vec(&json!({
        "version": "0.7.2",
        "challenges": entries
    }))
    .unwrap();
    fs::write(dir.join("ctf_ledger.json"), &bytes).unwrap();
    bytes
}

#[test]
fn new_project_is_empty_without_writes_and_read_errors_are_not_zeros() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    assert_eq!(
        CtfLedger::read_board_snapshot(root).unwrap().recorded_count,
        0
    );
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
    assert!(matches!(
        CtfLedger::read_board_snapshot(&root.join("absent")),
        Err(CoreError::WorkspaceNotFound(_))
    ));
    let path = root.join(".handler/ctf_ledger.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "{broken").unwrap();
    let err = CtfLedger::read_board_snapshot(root).unwrap_err();
    assert!(err.to_string().contains("ctf_ledger.json"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "{broken");
    ledger_at(root, json!({}));
    fs::write(root.join("challenges"), "not a directory").unwrap();
    assert!(CtfLedger::read_board_snapshot(root).is_err());
}

#[test]
fn same_name_in_two_categories_is_distinct_and_repeatable() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    for cat in ["web", "pwn"] {
        fs::create_dir_all(root.join(format!("challenges/{cat}/demo"))).unwrap();
    }
    fs::create_dir_all(root.join("challenges/web/.private")).unwrap();
    let board = CtfLedger::read_board_snapshot(root).unwrap();
    assert_eq!(board.recorded_count, 2);
    assert_eq!(board.solved_count, 0);
    assert_ne!(
        board.challenges[0].challenge_id,
        board.challenges[1].challenge_id
    );
    for row in &board.challenges {
        assert_eq!(
            row.challenge_dir.as_ref().unwrap(),
            &format!("challenges/{}/demo", row.category)
        );
    }
    assert_eq!(
        serde_json::to_value(&board).unwrap(),
        serde_json::to_value(CtfLedger::read_board_snapshot(root).unwrap()).unwrap()
    );
    let mut old_api = CtfLedger::default();
    old_api.sync_from_challenges_dir(root);
    old_api.sync_from_challenges_dir(root);
    assert_eq!(old_api.challenges.len(), 2);
    assert!(!root.join(".handler").exists());
}

#[test]
fn restores_legacy_bindings_and_only_discloses_counts() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    for path in ["web/demo", "pwn/demo", "web/unbound"] {
        fs::create_dir_all(root.join("challenges").join(path)).unwrap();
    }
    let original = ledger_at(
        root,
        json!({
            "old-id": {
                "challenge_id": "old-id", "title": "Web private-value", "category": "Web",
                "challenge_dir": "challenges\\web\\demo", "run_id": "old-run",
                "verified_flags": ["private-value"], "submitted_flags": ["private-value", "rejected-text"],
                "container_addr": "private-host", "total_flags": 2,
            },
            "unbound": {"challenge_id": "unbound", "title": "Old title", "category": "web"},
            "local:pwn/demo": {
                "challenge_id": "local:pwn/demo", "title": "Unrelated ID collision", "category": "other",
                "challenge_dir": "../../unrelated"
            }
        }),
    );
    let board = CtfLedger::read_board_snapshot(root).unwrap();
    assert_eq!(board.recorded_count, 4);
    assert_eq!(board.solved_count, 0);
    assert_eq!(board.total_verified_flags, 1);
    let web = board
        .challenges
        .iter()
        .find(|c| c.challenge_id == "old-id")
        .unwrap();
    assert_eq!(web.category, "web");
    assert_eq!(web.run_id.as_deref(), Some("old-run"));
    assert_eq!(web.challenge_dir.as_deref(), Some("challenges/web/demo"));
    assert_eq!(web.verified_flags.len(), 1);
    assert_eq!(web.submitted_flags.len(), 2);
    assert_eq!(web.container_addr, None);
    let pwn = board
        .challenges
        .iter()
        .find(|c| c.category == "pwn")
        .unwrap();
    assert_ne!(pwn.challenge_id, "local:pwn/demo");
    assert_eq!(pwn.challenge_dir.as_deref(), Some("challenges/pwn/demo"));
    assert!(pwn.verified_flags.is_empty());
    let old = board
        .challenges
        .iter()
        .find(|c| c.title == "Old title")
        .unwrap();
    assert_eq!(old.challenge_dir.as_deref(), Some("challenges/web/unbound"));
    let text = serde_json::to_string(&board).unwrap();
    for secret in [
        "private-value",
        "private-host",
        "rejected-text",
        "../../unrelated",
    ] {
        assert!(!text.contains(secret));
    }
    assert_eq!(
        fs::read(root.join(".handler/ctf_ledger.json")).unwrap(),
        original
    );
}

#[test]
fn local_metadata_only_links_exact_run_and_does_not_supply_display_text() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    for (slug, id) in [
        ("run_alpha", "run_alpha"),
        ("run_beta", "run_other"),
        ("demo", "demo"),
    ] {
        let dir = root.join("challenges/other").join(slug);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(".topic.json"),
            json!({"id": id, "title": "ignored"}).to_string(),
        )
        .unwrap();
    }
    let board = CtfLedger::read_board_snapshot(root).unwrap();
    assert_eq!(board.recorded_count, 3);
    for row in board.challenges {
        assert_ne!(row.title, "ignored");
        assert_eq!(
            row.run_id.as_deref(),
            (row.title == "run_alpha").then_some("run_alpha")
        );
    }
}
