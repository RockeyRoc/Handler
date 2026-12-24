use handler_brain::{MemoryScope, SharedMemoryEngine};
use handler_store::GraphStore;
use rusqlite::params;
use std::time::Instant;
use tempfile::tempdir;

/// Run this exact file on the baseline and modified revisions, with the same Cargo profile:
/// cargo test --offline --locked -p handler-brain --test memory_isolation bench_recent -- --ignored --nocapture --test-threads=1
/// Includes database opening, record decoding and bidirectional links, but not fixture creation.
#[test]
#[ignore = "manual local timing comparison; no external data"]
fn bench_recent() {
    const N: usize = 2_000;
    const ROUNDS: usize = 9;
    let temp = tempdir().unwrap();
    let db = temp.path().join("memory.db");
    let engine = SharedMemoryEngine::open(temp.path().join("notes"), db.clone()).unwrap();
    {
        let store = GraphStore::open(&db).unwrap();
        let tx = store.conn().unchecked_transaction().unwrap();
        for i in 0..N {
            let slug = format!("note-{i:04}");
            let project = if i % 2 == 0 { "first" } else { "second" };
            tx.execute(
                "INSERT INTO shared_memories
                 (slug, scope, project_id, kind, title, description, file_path, updated_at, last_accessed_at)
                 VALUES (?1, 'project', ?2, 'reference', ?1, 'Local note', '', ?3, ?3)",
                params![slug, project, i],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO shared_memory_links (from_slug, to_slug) VALUES (?1, ?2)",
                params![slug, format!("note-{:04}", (i + 2) % N)],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }
    for limit in [1, 40, 200] {
        let mut samples = Vec::new();
        for round in 0..ROUNDS + 2 {
            let start = Instant::now();
            let list = engine
                .list_recent(Some(MemoryScope::Project), Some("first"), limit)
                .unwrap();
            let micros = start.elapsed().as_micros();
            assert_eq!(list.len(), limit);
            for (position, row) in list.iter().enumerate() {
                let i = N - 2 * (position + 1);
                assert_eq!(row.slug, format!("note-{i:04}"));
                assert_eq!(row.project_id.as_deref(), Some("first"));
                let mut expected = vec![format!("note-{:04}", i - 2), format!("note-{:04}", (i + 2) % N)];
                expected.sort();
                assert_eq!(row.links, expected);
            }
            if round >= 2 {
                samples.push(micros);
            }
        }
        samples.sort_unstable();
        println!(
            "rows={N} links={N} limit={limit} samples_us={samples:?} median_us={}",
            samples[ROUNDS / 2]
        );
    }
}
