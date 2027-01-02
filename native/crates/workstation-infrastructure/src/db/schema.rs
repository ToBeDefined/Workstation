use rusqlite::Connection;

pub(super) fn init_schema(conn: &Connection) -> anyhow::Result<()> {
    conn.execute_batch(
        "
BEGIN IMMEDIATE;
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
INSERT OR REPLACE INTO meta(key, value) VALUES ('schema_version', '1'), ('engine', 'rust-workstation-server');

CREATE TABLE IF NOT EXISTS tasks (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    objective TEXT NOT NULL,
    status TEXT NOT NULL,
    mode TEXT NOT NULL,
    driver_kind TEXT NOT NULL,
    cwd TEXT NOT NULL,
    effective_cwd TEXT NOT NULL,
    workspace_mode TEXT NOT NULL,
    isolation_mode TEXT NOT NULL,
    autonomy_profile TEXT NOT NULL,
    verify_commands_json TEXT NOT NULL DEFAULT '[]',
    protected_paths_json TEXT NOT NULL DEFAULT '[]',
    budget_usd REAL,
    spent_usd REAL NOT NULL DEFAULT 0,
    attempt INTEGER NOT NULL DEFAULT 0,
    max_attempts INTEGER NOT NULL DEFAULT 4,
    thread_id TEXT,
    active_run_id TEXT,
    pool_slot_id TEXT,
    parent_task_id TEXT,
    last_task_seq INTEGER NOT NULL DEFAULT 0,
    last_event_seq INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    failure_sig TEXT NOT NULL DEFAULT '',
    repeat_fail_count INTEGER NOT NULL DEFAULT 0,
    idempotency_key TEXT,
    workflow_graph_version INTEGER NOT NULL DEFAULT 1,
    archived_at INTEGER,
    model TEXT,
    reasoning_effort TEXT,
    plan_mode INTEGER NOT NULL DEFAULT 0,
    plan_phase TEXT,
    pr_provider TEXT,
    pr_url TEXT,
    pr_number INTEGER,
    pr_head_sha TEXT,
    ci_status TEXT,
    forked_from_task_id TEXT,
    forked_from_checkpoint_id TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_tasks_idem ON tasks(idempotency_key) WHERE idempotency_key IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_tasks_status_updated ON tasks(status, updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_tasks_updated_keyset ON tasks(updated_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_tasks_thread ON tasks(thread_id) WHERE thread_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_tasks_parent ON tasks(parent_task_id, status) WHERE parent_task_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS runs (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    ended_at INTEGER,
    exit_code INTEGER,
    failure_sig TEXT NOT NULL DEFAULT '',
    verify_status TEXT,
    tree_hash TEXT NOT NULL DEFAULT '',
    cost_usd REAL NOT NULL DEFAULT 0,
    tokens INTEGER NOT NULL DEFAULT 0,
    summary TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_runs_task_started ON runs(task_id, started_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_runs_status ON runs(status) WHERE status IN ('running','verifying');

CREATE TABLE IF NOT EXISTS events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    task_id TEXT,
    task_seq INTEGER NOT NULL DEFAULT 0,
    run_id TEXT,
    kind TEXT NOT NULL,
    ts INTEGER NOT NULL,
    payload_json TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_events_task_seq ON events(task_id, task_seq) WHERE task_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_events_task_global_seq ON events(task_id, seq) WHERE task_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_events_kind_ts ON events(kind, ts DESC);
CREATE INDEX IF NOT EXISTS idx_events_ts ON events(ts);
CREATE INDEX IF NOT EXISTS idx_events_null_task_ts ON events(ts) WHERE task_id IS NULL;

CREATE VIRTUAL TABLE IF NOT EXISTS events_fts USING fts5(
    task_id UNINDEXED,
    kind UNINDEXED,
    body,
    tokenize='unicode61'
);
CREATE TRIGGER IF NOT EXISTS events_fts_ad AFTER DELETE ON events BEGIN
    DELETE FROM events_fts WHERE rowid = old.seq;
END;

CREATE TABLE IF NOT EXISTS hypotheses (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    statement TEXT NOT NULL,
    status TEXT NOT NULL,
    evidence TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_hyp_task ON hypotheses(task_id, updated_at DESC);

CREATE TABLE IF NOT EXISTS decisions (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    title TEXT NOT NULL,
    rationale TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_dec_task ON decisions(task_id, created_at DESC);

CREATE TABLE IF NOT EXISTS work_units (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    title TEXT NOT NULL,
    status TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_wu_task ON work_units(task_id, updated_at DESC);

CREATE TABLE IF NOT EXISTS verifications (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    run_id TEXT,
    attempt INTEGER NOT NULL,
    status TEXT NOT NULL,
    commands_json TEXT NOT NULL,
    tree_hash TEXT NOT NULL,
    baseline_tree_hash TEXT NOT NULL,
    protected_violations_json TEXT NOT NULL,
    log_digest_json TEXT NOT NULL,
    log_artifact_id TEXT,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_ver_task ON verifications(task_id, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS gates (
    id TEXT PRIMARY KEY,
    task_id TEXT,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    title TEXT NOT NULL,
    summary TEXT NOT NULL DEFAULT '',
    risk_class TEXT NOT NULL DEFAULT 'medium',
    action_digest TEXT NOT NULL,
    choices_json TEXT NOT NULL,
    recommended TEXT,
    revision INTEGER NOT NULL DEFAULT 1,
    choice TEXT,
    context_json TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL,
    resolved_at INTEGER,
    idempotency_key TEXT
);
CREATE INDEX IF NOT EXISTS idx_gates_open ON gates(created_at ASC, id ASC) WHERE status = 'open';
CREATE INDEX IF NOT EXISTS idx_gates_closed_resolved ON gates(COALESCE(resolved_at, created_at)) WHERE status != 'open';
CREATE INDEX IF NOT EXISTS idx_gates_task ON gates(task_id, created_at DESC) WHERE task_id IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS idx_gates_idem ON gates(idempotency_key) WHERE idempotency_key IS NOT NULL;

CREATE TABLE IF NOT EXISTS gate_notes (
    gate_id TEXT PRIMARY KEY,
    note TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS steer_items (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    text TEXT NOT NULL,
    mode TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    consumed_at INTEGER,
    attachments_json TEXT NOT NULL DEFAULT '[]'
);
CREATE INDEX IF NOT EXISTS idx_steer_queued ON steer_items(task_id, created_at ASC) WHERE status = 'queued';

CREATE TABLE IF NOT EXISTS writer_leases (
    scope TEXT PRIMARY KEY,
    holder_task_id TEXT NOT NULL,
    holder_run_id TEXT,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_wl_exp ON writer_leases(expires_at);

CREATE TABLE IF NOT EXISTS pool_slots (
    id TEXT PRIMARY KEY,
    root_path TEXT NOT NULL UNIQUE,
    label TEXT NOT NULL,
    state TEXT NOT NULL,
    holder_task_id TEXT,
    lease_expires_at INTEGER,
    project_mode TEXT NOT NULL DEFAULT 'directory-pool',
    reset_cmd TEXT
);
CREATE INDEX IF NOT EXISTS idx_pool_state ON pool_slots(state);

CREATE TABLE IF NOT EXISTS device_leases (
    device_id TEXT PRIMARY KEY,
    platform TEXT NOT NULL,
    name TEXT NOT NULL,
    state TEXT NOT NULL,
    holder_task_id TEXT,
    lease_expires_at INTEGER
);

CREATE TABLE IF NOT EXISTS capsules (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    from_driver TEXT NOT NULL,
    to_driver TEXT NOT NULL,
    summary_md TEXT NOT NULL,
    estimated_tokens INTEGER NOT NULL,
    omitted_count INTEGER NOT NULL,
    capsule_json TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_cap_task ON capsules(task_id, created_at DESC);

CREATE TABLE IF NOT EXISTS auth_tokens (
    token_hash TEXT PRIMARY KEY,
    principal_id TEXT NOT NULL,
    scopes_json TEXT NOT NULL,
    kind TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER,
    revoked INTEGER NOT NULL DEFAULT 0,
    jwk_thumbprint TEXT
);

CREATE TABLE IF NOT EXISTS dpop_jti (
    jti TEXT PRIMARY KEY,
    seen_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_jti_time ON dpop_jti(seen_at);

CREATE TABLE IF NOT EXISTS totp_last_counter (
    scope_key TEXT PRIMARY KEY,
    last_counter INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS task_specs (
    task_id TEXT PRIMARY KEY,
    mobile_spec_json TEXT,
    workflow_spec_json TEXT,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS workflow_nodes (
    parent_task_id TEXT NOT NULL,
    node_id TEXT NOT NULL,
    title TEXT NOT NULL,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    child_task_id TEXT,
    attempt INTEGER NOT NULL DEFAULT 0,
    summary TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (parent_task_id, node_id)
);
CREATE INDEX IF NOT EXISTS idx_wfn_parent ON workflow_nodes(parent_task_id, status);
CREATE INDEX IF NOT EXISTS idx_wfn_active ON workflow_nodes(parent_task_id) WHERE status IN ('running', 'waiting_gate');

CREATE TABLE IF NOT EXISTS workflow_templates (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    category TEXT NOT NULL DEFAULT 'custom',
    tags_json TEXT NOT NULL DEFAULT '[]',
    builtin INTEGER NOT NULL DEFAULT 0,
    head_version INTEGER NOT NULL DEFAULT 0,
    published_spec_json TEXT,
    layout_json TEXT NOT NULL DEFAULT '{}',
    draft_json TEXT,
    archived INTEGER NOT NULL DEFAULT 0,
    use_count INTEGER NOT NULL DEFAULT 0,
    last_used_at INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_wft_list ON workflow_templates(archived, category, updated_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS workflow_template_versions (
    template_id TEXT NOT NULL,
    version INTEGER NOT NULL,
    spec_json TEXT NOT NULL,
    layout_json TEXT NOT NULL DEFAULT '{}',
    note TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    PRIMARY KEY (template_id, version)
);
CREATE INDEX IF NOT EXISTS idx_wftv_time ON workflow_template_versions(template_id, created_at DESC);

CREATE TABLE IF NOT EXISTS workflow_graph_versions (
    task_id TEXT NOT NULL,
    graph_version INTEGER NOT NULL,
    previous_version INTEGER NOT NULL DEFAULT 1,
    spec_json TEXT NOT NULL,
    ops_json TEXT NOT NULL DEFAULT '[]',
    actor TEXT NOT NULL DEFAULT '',
    reason TEXT NOT NULL DEFAULT '',
    idempotency_key TEXT,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (task_id, graph_version)
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_wfgv_idem
    ON workflow_graph_versions(task_id, idempotency_key)
    WHERE idempotency_key IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_wfgv_task_time
    ON workflow_graph_versions(task_id, created_at DESC);
CREATE TABLE IF NOT EXISTS workflow_idempotency (
    scope TEXT NOT NULL,
    task_id TEXT NOT NULL,
    idem_key TEXT NOT NULL,
    first_response_json TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (scope, task_id, idem_key)
);
CREATE INDEX IF NOT EXISTS idx_wfid_created ON workflow_idempotency(created_at);

CREATE TABLE IF NOT EXISTS mobile_runs (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    platform TEXT NOT NULL,
    device_id TEXT NOT NULL,
    status TEXT NOT NULL,
    summary TEXT NOT NULL,
    evidence_json TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_mobile_runs_task ON mobile_runs(task_id, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS checkpoints (
    id TEXT PRIMARY KEY,
    task_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    tree_oid TEXT NOT NULL,
    tree_hash TEXT NOT NULL,
    ref_name TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_checkpoints_task ON checkpoints(task_id, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS policy_rules (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    workspace_root TEXT NOT NULL DEFAULT '',
    program TEXT NOT NULL,
    prefix_tokens_json TEXT NOT NULL DEFAULT '[]',
    max_risk_class TEXT NOT NULL DEFAULT 'medium',
    created_at INTEGER NOT NULL,
    created_by TEXT NOT NULL DEFAULT 'user'
);
CREATE INDEX IF NOT EXISTS idx_policy_rules_scope_ws ON policy_rules(scope, workspace_root, program);

PRAGMA user_version = 3;
COMMIT;
",
    )?;
    ensure_column(
        conn,
        "tasks",
        "workflow_graph_version",
        "INTEGER NOT NULL DEFAULT 1",
    )?;
    ensure_column(conn, "tasks", "archived_at", "INTEGER")?;
    ensure_column(conn, "tasks", "model", "TEXT")?;
    ensure_column(conn, "tasks", "reasoning_effort", "TEXT")?;
    ensure_column(conn, "tasks", "plan_mode", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "tasks", "plan_phase", "TEXT")?;
    ensure_column(conn, "tasks", "worktree_repo_root", "TEXT")?;
    ensure_column(conn, "tasks", "worktree_path", "TEXT")?;
    ensure_column(conn, "tasks", "pr_provider", "TEXT")?;
    ensure_column(conn, "tasks", "pr_url", "TEXT")?;
    ensure_column(conn, "tasks", "pr_number", "INTEGER")?;
    ensure_column(conn, "tasks", "pr_head_sha", "TEXT")?;
    ensure_column(conn, "tasks", "ci_status", "TEXT")?;
    ensure_column(conn, "tasks", "forked_from_task_id", "TEXT")?;
    ensure_column(conn, "tasks", "forked_from_checkpoint_id", "TEXT")?;
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_tasks_archived_updated ON tasks(archived_at, updated_at DESC);",
    )?;
    ensure_column(conn, "task_specs", "source_template_id", "TEXT")?;
    ensure_column(conn, "task_specs", "source_template_version", "INTEGER")?;
    ensure_column(
        conn,
        "task_specs",
        "layout_json",
        "TEXT NOT NULL DEFAULT '{}'",
    )?;
    ensure_column(conn, "gates", "consumed_at", "INTEGER")?;
    ensure_column(
        conn,
        "steer_items",
        "attachments_json",
        "TEXT NOT NULL DEFAULT '[]'",
    )?;
    conn.execute("UPDATE gates SET consumed_at=COALESCE(resolved_at, 0) WHERE consumed_at IS NULL AND status != 'open'", [])?;
    conn.execute_batch(
        "
CREATE INDEX IF NOT EXISTS idx_gates_unconsumed ON gates(task_id, status, kind) WHERE consumed_at IS NULL;
DELETE FROM meta WHERE key LIKE 'wf_mut:%' OR key LIKE 'wf_budget_done:%' OR key LIKE 'wf_budget_last:%';
",
    )?;
    crate::events::backfill_events_fts_conn(conn)?;
    Ok(())
}

fn ensure_column(conn: &Connection, table: &str, col: &str, decl: &str) -> anyhow::Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", table))?;
    let names: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .flatten()
        .collect();
    if !names.iter().any(|n| n == col) {
        conn.execute_batch(&format!(
            "ALTER TABLE {} ADD COLUMN {} {}",
            table, col, decl
        ))?;
    }
    Ok(())
}
