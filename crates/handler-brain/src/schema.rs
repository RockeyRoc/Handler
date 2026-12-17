/// SQLite + FTS5 schema for `~/.handler/brain.db`.
pub const INIT_BRAIN_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS experience_cards (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    category TEXT NOT NULL,
    target_fingerprint TEXT NOT NULL,
    trigger_condition TEXT NOT NULL,
    payload_template TEXT NOT NULL,
    pitfalls_json TEXT NOT NULL,
    tags_json TEXT NOT NULL,
    confidence REAL NOT NULL,
    severity TEXT,
    pinned INTEGER NOT NULL DEFAULT 0,
    source_workspace TEXT NOT NULL,
    source_run_id TEXT NOT NULL,
    source_node_id TEXT NOT NULL,
    evidence_path TEXT NOT NULL,
    causal_chain_summary TEXT NOT NULL,
    exported_skill_name TEXT,
    recall_count INTEGER NOT NULL DEFAULT 0,
    retracted INTEGER NOT NULL DEFAULT 0,
    retracted_reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(source_run_id, source_node_id)
);

CREATE INDEX IF NOT EXISTS idx_brain_category_conf
    ON experience_cards(category, confidence DESC);

CREATE INDEX IF NOT EXISTS idx_brain_source_run
    ON experience_cards(source_run_id);

CREATE VIRTUAL TABLE IF NOT EXISTS experience_cards_fts USING fts5(
    card_id UNINDEXED,
    title,
    category,
    target_fingerprint,
    trigger_condition,
    payload_template,
    pitfalls,
    tags,
    causal_chain_summary,
    tokenize='unicode61'
);

CREATE TABLE IF NOT EXISTS skill_opt_proposals (
    id TEXT PRIMARY KEY,
    skill_name TEXT NOT NULL,
    skill_md_path TEXT NOT NULL,
    source_run_id TEXT NOT NULL,
    rationale TEXT NOT NULL,
    ops_json TEXT NOT NULL,
    staged_diff TEXT NOT NULL,
    proposed_markdown TEXT NOT NULL,
    token_estimate INTEGER NOT NULL,
    status TEXT NOT NULL DEFAULT 'staged',
    rejection_reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_skill_opt_status
    ON skill_opt_proposals(status, updated_at DESC);

CREATE TABLE IF NOT EXISTS rejected_edit_buffer (
    id TEXT PRIMARY KEY,
    skill_name TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    op_kind TEXT NOT NULL,
    summary TEXT NOT NULL,
    rejection_reason TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE(skill_name, fingerprint)
);
"#;
