/// Applied on shared-memory startup, including databases already at schema 68.
/// Ordinary workspace databases do not pay for indexes they never query.
pub const SHARED_MEMORY_LIST_INDEXES: &str = r#"
CREATE INDEX IF NOT EXISTS idx_shared_mem_project_recent
    ON shared_memories(lower(trim(scope)), project_id, pinned DESC, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_shared_mem_recent
    ON shared_memories(pinned DESC, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_shared_memory_links_reverse
    ON shared_memory_links(to_slug, from_slug);
"#;

/// SQLite schema for the Handler scientific research-flow graph (`design_v0_1.md` §3.3).
pub const INIT_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS runs (
    id TEXT PRIMARY KEY,
    target TEXT NOT NULL,
    goal TEXT NOT NULL,
    mode TEXT NOT NULL,
    model_profile TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL,
    title TEXT,
    pinned INTEGER NOT NULL DEFAULT 0,
    sort_order INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS deleted_runs (
    run_id TEXT PRIMARY KEY,
    deleted_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS graph_nodes (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    node_type TEXT NOT NULL,
    title TEXT NOT NULL,
    summary TEXT NOT NULL,
    evidence_path TEXT,
    verdict_status TEXT,
    confidence REAL,
    metadata_json TEXT,
    revision INTEGER NOT NULL DEFAULT 1,
    is_stale INTEGER NOT NULL DEFAULT 0,
    stale_reason TEXT,
    created_at TEXT NOT NULL,
    FOREIGN KEY (run_id) REFERENCES runs(id)
);

CREATE TABLE IF NOT EXISTS graph_edges (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    from_node TEXT NOT NULL,
    to_node TEXT NOT NULL,
    relation TEXT NOT NULL,
    created_at TEXT NOT NULL,
    FOREIGN KEY (run_id) REFERENCES runs(id)
);

CREATE TABLE IF NOT EXISTS missing_skills (
    name TEXT PRIMARY KEY,
    first_run_id TEXT NOT NULL,
    last_run_id TEXT NOT NULL,
    hit_count INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS compaction_anchors (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    before_tokens INTEGER NOT NULL,
    after_tokens INTEGER NOT NULL,
    folded_node_ids_json TEXT NOT NULL,
    preserved_confirmed_ids_json TEXT NOT NULL,
    preserved_capability_ids_json TEXT NOT NULL,
    retained_recent_ids_json TEXT NOT NULL,
    anchor_markdown TEXT NOT NULL,
    created_at TEXT NOT NULL,
    FOREIGN KEY (run_id) REFERENCES runs(id)
);

CREATE TABLE IF NOT EXISTS chat_messages (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    thinking TEXT,
    steps_json TEXT,
    model_used TEXT,
    elapsed_ms INTEGER,
    created_at TEXT NOT NULL,
    FOREIGN KEY (run_id) REFERENCES runs(id)
);

CREATE TABLE IF NOT EXISTS session_messages (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    seq INTEGER NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    tool_calls_json TEXT,
    compacted INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    FOREIGN KEY (run_id) REFERENCES runs(id)
);

CREATE TABLE IF NOT EXISTS core_state_blocks (
    run_id TEXT PRIMARY KEY,
    state_json TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    FOREIGN KEY (run_id) REFERENCES runs(id)
);

CREATE TABLE IF NOT EXISTS agent_messages (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    from_agent TEXT NOT NULL,
    to_agent TEXT NOT NULL,
    kind TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    read_flag INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    FOREIGN KEY (run_id) REFERENCES runs(id)
);

CREATE INDEX IF NOT EXISTS idx_nodes_run ON graph_nodes(run_id, node_type);
CREATE INDEX IF NOT EXISTS idx_edges_run ON graph_edges(run_id);
CREATE INDEX IF NOT EXISTS idx_compaction_run ON compaction_anchors(run_id, created_at);
CREATE INDEX IF NOT EXISTS idx_chat_messages_run ON chat_messages(run_id, created_at);
CREATE INDEX IF NOT EXISTS idx_session_messages_run ON session_messages(run_id, compacted, seq);
CREATE INDEX IF NOT EXISTS idx_agent_messages_run ON agent_messages(run_id, to_agent, read_flag);

-- v0.6.0 Incremental Schema: WSL-as-Host, Cluster/Orca Orchestration, Shared Memory & Knowledge Base
CREATE TABLE IF NOT EXISTS wsl_hosts (
    id TEXT PRIMARY KEY,
    distro_name TEXT NOT NULL UNIQUE,
    default_user TEXT,
    default_workdir TEXT,
    connect_on_launch INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1,
    last_seen_at INTEGER
);

CREATE TABLE IF NOT EXISTS orchestration_runs (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    name TEXT NOT NULL,
    mode TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS orchestration_tasks (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES orchestration_runs(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    spec TEXT NOT NULL,
    depends_on_json TEXT NOT NULL DEFAULT '[]',
    status TEXT NOT NULL,
    bounce_count INTEGER NOT NULL DEFAULT 0,
    evidence_path TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS orchestration_dispatches (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL REFERENCES orchestration_tasks(id) ON DELETE CASCADE,
    worker_kind TEXT NOT NULL,
    host_id TEXT NOT NULL,
    model_id TEXT,
    effort TEXT,
    status TEXT NOT NULL,
    summary TEXT,
    duration_ms INTEGER DEFAULT 0,
    started_at INTEGER NOT NULL,
    finished_at INTEGER
);

CREATE TABLE IF NOT EXISTS orchestration_gates (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES orchestration_runs(id) ON DELETE CASCADE,
    task_id TEXT,
    kind TEXT NOT NULL,
    reason TEXT NOT NULL,
    status TEXT NOT NULL,
    resolved_by_kind TEXT,
    resolved_by_actor TEXT,
    resolution_note TEXT,
    created_at INTEGER NOT NULL,
    resolved_at INTEGER
);

CREATE TABLE IF NOT EXISTS orchestration_messages (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES orchestration_runs(id) ON DELETE CASCADE,
    from_actor TEXT NOT NULL,
    to_actor TEXT NOT NULL,
    kind TEXT NOT NULL,
    subject TEXT NOT NULL,
    body TEXT NOT NULL,
    read_flag INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS shared_memories (
    slug TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    project_id TEXT,
    agent_id TEXT,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    file_path TEXT NOT NULL,
    tags_json TEXT NOT NULL DEFAULT '[]',
    verdict TEXT,
    evidence_path TEXT,
    pinned INTEGER NOT NULL DEFAULT 0,
    strength REAL NOT NULL DEFAULT 1.0,
    access_count INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL,
    last_accessed_at INTEGER NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS shared_memories_fts USING fts5(
    slug UNINDEXED, title, tags, body, tokenize='unicode61'
);

CREATE TABLE IF NOT EXISTS shared_memory_links (
    from_slug TEXT NOT NULL,
    to_slug TEXT NOT NULL,
    PRIMARY KEY (from_slug, to_slug)
);

CREATE TABLE IF NOT EXISTS shared_memory_embeddings (
    slug TEXT PRIMARY KEY REFERENCES shared_memories(slug) ON DELETE CASCADE,
    model TEXT NOT NULL,
    dim INTEGER NOT NULL,
    vector BLOB NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS kb_entries (
    id TEXT PRIMARY KEY,
    root_path TEXT NOT NULL,
    rel_path TEXT NOT NULL,
    category TEXT NOT NULL,
    title TEXT NOT NULL,
    tags_json TEXT NOT NULL DEFAULT '[]',
    mtime_ms INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL,
    UNIQUE(root_path, rel_path)
);

CREATE VIRTUAL TABLE IF NOT EXISTS kb_entries_fts USING fts5(
    entry_id UNINDEXED, category, title, tags, body, tokenize='unicode61'
);

CREATE INDEX IF NOT EXISTS idx_orch_tasks_run ON orchestration_tasks(run_id, status);
CREATE INDEX IF NOT EXISTS idx_orch_dispatches_task ON orchestration_dispatches(task_id, status);
CREATE INDEX IF NOT EXISTS idx_orch_gates_run ON orchestration_gates(run_id, status);
CREATE INDEX IF NOT EXISTS idx_orch_messages_run ON orchestration_messages(run_id, to_actor, read_flag);
CREATE INDEX IF NOT EXISTS idx_shared_mem_scope ON shared_memories(scope, project_id, agent_id);
CREATE INDEX IF NOT EXISTS idx_kb_entries_cat ON kb_entries(root_path, category);

-- v0.6.1 Docker Workbench & CVE Cache Schema
CREATE TABLE IF NOT EXISTS docker_tool_slots (
    slot_id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    category TEXT NOT NULL,
    image_ref TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    default_shell TEXT NOT NULL DEFAULT 'bash',
    default_network TEXT NOT NULL DEFAULT 'none',
    is_builtin INTEGER NOT NULL DEFAULT 1,
    enabled INTEGER NOT NULL DEFAULT 1,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS docker_sessions (
    session_id TEXT PRIMARY KEY,
    container_id TEXT NOT NULL,
    slot_id TEXT NOT NULL,
    image_ref TEXT NOT NULL,
    workspace_rel TEXT NOT NULL,
    network_mode TEXT NOT NULL DEFAULT 'none',
    status TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    last_exec_at INTEGER
);

CREATE TABLE IF NOT EXISTS cve_cache (
    cache_key TEXT PRIMARY KEY,
    payload_json TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    ttl_secs INTEGER NOT NULL DEFAULT 86400
);

CREATE INDEX IF NOT EXISTS idx_docker_sessions_status ON docker_sessions(status, started_at);
CREATE INDEX IF NOT EXISTS idx_cve_cache_fetched ON cve_cache(fetched_at);

-- v0.6.1 Capabilities Backpack, Execution Steps & Multi-Hop Causal TDG Graph
CREATE TABLE IF NOT EXISTS session_capabilities (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    label TEXT NOT NULL,
    detail_json TEXT NOT NULL,
    source_step_id TEXT,
    evidence_path TEXT NOT NULL,
    verified_by_jev INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS execution_steps (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    global_seq INTEGER NOT NULL DEFAULT 0,
    phase TEXT NOT NULL DEFAULT 'recon',
    step_kind TEXT NOT NULL DEFAULT 'action',
    title TEXT NOT NULL,
    detail TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'done',
    evidence_path TEXT,
    node_id TEXT,
    elapsed_ms INTEGER,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_session_caps_session ON session_capabilities(session_id, created_at);
CREATE INDEX IF NOT EXISTS idx_exec_steps_run ON execution_steps(run_id, global_seq);

-- v0.6.4 Skill Registry State, MCP Servers v2 & MCP Call Logs
CREATE TABLE IF NOT EXISTS skill_registry_state (
    slug TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    installed INTEGER NOT NULL DEFAULT 1,
    enabled INTEGER NOT NULL DEFAULT 1,
    uninstalled_builtin INTEGER NOT NULL DEFAULT 0,
    audit_status TEXT DEFAULT 'unchecked',
    audit_summary TEXT,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS mcp_servers_v2 (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    source TEXT NOT NULL,
    transport TEXT NOT NULL,
    command_or_url TEXT NOT NULL,
    args_json TEXT NOT NULL DEFAULT '[]',
    env_json TEXT NOT NULL DEFAULT '{}',
    enabled INTEGER NOT NULL DEFAULT 1,
    host_app_path TEXT,
    allowed_agents_json TEXT NOT NULL DEFAULT '["*"]',
    last_probe_status TEXT,
    last_tool_count INTEGER DEFAULT 0,
    last_tools_json TEXT NOT NULL DEFAULT '[]',
    notes TEXT NOT NULL DEFAULT '',
    startup_timeout_secs INTEGER NOT NULL DEFAULT 60,
    docker_image TEXT,
    runtime_mode TEXT NOT NULL DEFAULT 'native',
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS mcp_call_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    server_id TEXT NOT NULL,
    tool_name TEXT NOT NULL,
    caller_agent TEXT NOT NULL,
    duration_ms INTEGER NOT NULL,
    success INTEGER NOT NULL,
    error_msg TEXT,
    created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_mcp_call_logs_created ON mcp_call_logs(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_mcp_call_logs_server ON mcp_call_logs(server_id, created_at DESC);

-- v0.6.5 Trust Foundation: H-05 Verdict History Archive, H-04/H-06 Lane Outcomes, H-02 4D External Agent Capabilities
CREATE TABLE IF NOT EXISTS jev_verdict_history (
    id TEXT PRIMARY KEY,
    entity_type TEXT NOT NULL,
    entity_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    label TEXT NOT NULL,
    evidence_path TEXT NOT NULL,
    evidence_sha256 TEXT NOT NULL,
    jev_verdict_id TEXT NOT NULL,
    judge_source TEXT NOT NULL,
    verdict_summary TEXT NOT NULL,
    verified_at TEXT NOT NULL,
    archived_at TEXT NOT NULL,
    archive_reason TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS lane_outcomes (
    lane_id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    parent_agent_id TEXT,
    fork_turns TEXT NOT NULL DEFAULT 'all',
    lifecycle_state TEXT NOT NULL DEFAULT 'running',
    execution_status TEXT NOT NULL DEFAULT 'unknown',
    exit_code INTEGER,
    termination_reason TEXT,
    partial_output TEXT,
    artifact_paths_json TEXT NOT NULL DEFAULT '[]',
    host_kind TEXT,
    permission_ceiling TEXT NOT NULL DEFAULT 'request_review',
    ended_at TEXT,
    last_confirmed_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS external_agent_capabilities (
    agent_id TEXT PRIMARY KEY,
    installed INTEGER NOT NULL DEFAULT 0,
    cli_version TEXT,
    routed INTEGER NOT NULL DEFAULT 0,
    authenticated TEXT NOT NULL DEFAULT 'unknown',
    verified TEXT NOT NULL DEFAULT 'unknown',
    session_profile TEXT NOT NULL DEFAULT 'persistent',
    supports_session_resume INTEGER NOT NULL DEFAULT 0,
    supports_approval_passthrough INTEGER NOT NULL DEFAULT 0,
    supports_tool_calls INTEGER NOT NULL DEFAULT 0,
    verified_for_version TEXT,
    updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_jev_history_entity ON jev_verdict_history(entity_type, entity_id, archived_at DESC);
CREATE INDEX IF NOT EXISTS idx_lane_outcomes_run ON lane_outcomes(run_id, updated_at DESC);

-- v0.6.7 Master Asset Graph, Traffic Evidence, KB Evolution Proposals & Evolution Telemetry
CREATE TABLE IF NOT EXISTS asset_nodes (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    asset_type TEXT NOT NULL,
    parent_id TEXT,
    canonical_key TEXT NOT NULL,
    display_name TEXT NOT NULL,
    metadata_json TEXT NOT NULL DEFAULT '{}',
    test_status TEXT NOT NULL DEFAULT 'untested',
    manual_override INTEGER NOT NULL DEFAULT 0,
    business_tier TEXT,
    suspected_honeypot INTEGER NOT NULL DEFAULT 0,
    honeypot_reason TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(project_id, canonical_key)
);

CREATE TABLE IF NOT EXISTS asset_anchors (
    id TEXT PRIMARY KEY,
    asset_id TEXT NOT NULL REFERENCES asset_nodes(id) ON DELETE CASCADE,
    run_id TEXT NOT NULL,
    graph_node_id TEXT NOT NULL,
    relation TEXT NOT NULL,
    severity TEXT,
    vuln_title TEXT,
    evidence_sha256 TEXT,
    manual_override INTEGER NOT NULL DEFAULT 0,
    policy_clause_matched TEXT,
    repro_steps_json TEXT NOT NULL DEFAULT '[]',
    http_snapshots_json TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS traffic_evidence (
    id TEXT PRIMARY KEY,
    asset_id TEXT REFERENCES asset_nodes(id) ON DELETE SET NULL,
    run_id TEXT,
    method TEXT NOT NULL,
    url TEXT NOT NULL,
    status_code INTEGER,
    req_path TEXT NOT NULL,
    resp_path TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    source TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS kb_evolution_proposals (
    id TEXT PRIMARY KEY,
    project_id TEXT,
    run_id TEXT,
    operation TEXT NOT NULL,
    target_dir TEXT NOT NULL,
    target_rel_path TEXT NOT NULL,
    title TEXT NOT NULL,
    surprise_score REAL NOT NULL DEFAULT 0.0,
    evidence_sha256 TEXT,
    sanitization_passed INTEGER NOT NULL DEFAULT 0,
    sanitization_warnings_json TEXT NOT NULL DEFAULT '[]',
    unified_diff TEXT NOT NULL,
    proposed_content TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending',
    rejection_reason TEXT,
    history_backup_path TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS evolution_telemetry (
    id TEXT PRIMARY KEY,
    project_id TEXT,
    run_id TEXT NOT NULL,
    project_mode TEXT NOT NULL DEFAULT 'pentest',
    active_skills_json TEXT NOT NULL DEFAULT '[]',
    kb_hit_count INTEGER NOT NULL DEFAULT 0,
    jev_confirmed_count INTEGER NOT NULL DEFAULT 0,
    jev_rejected_count INTEGER NOT NULL DEFAULT 0,
    waf_block_count INTEGER NOT NULL DEFAULT 0,
    bypass_after_block_count INTEGER NOT NULL DEFAULT 0,
    token_usage INTEGER NOT NULL DEFAULT 0,
    elapsed_ms INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS src_coverage_cells (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL,
    run_id TEXT,
    surface_key TEXT NOT NULL,
    risk_area TEXT NOT NULL,
    vector TEXT NOT NULL,
    actor TEXT NOT NULL DEFAULT 'unauth',
    status TEXT NOT NULL DEFAULT 'queued',
    priority_score REAL NOT NULL DEFAULT 0.5,
    evidence_ref TEXT,
    notes TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(project_id, surface_key, risk_area, vector, actor)
);

CREATE INDEX IF NOT EXISTS idx_asset_nodes_project ON asset_nodes(project_id, asset_type);
CREATE INDEX IF NOT EXISTS idx_asset_anchors_asset ON asset_anchors(asset_id, relation);
CREATE INDEX IF NOT EXISTS idx_asset_anchors_run ON asset_anchors(run_id);
CREATE INDEX IF NOT EXISTS idx_traffic_evidence_asset ON traffic_evidence(asset_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_kb_proposals_status ON kb_evolution_proposals(status, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_evolution_telemetry_created ON evolution_telemetry(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_src_coverage_frontier ON src_coverage_cells(project_id, status, priority_score DESC);
"#;
