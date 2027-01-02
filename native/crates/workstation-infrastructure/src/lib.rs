pub mod auth;
pub mod checkpoints;
pub mod clock;
pub mod db;
pub mod events;
pub mod gates;
pub mod idempotency;
pub mod leases;
pub mod maintenance;
pub mod meta;
pub mod mobile;
pub mod outbox;
pub mod policy_rules;
mod repositories;
pub use repositories::SqliteRepositories;
pub mod tasks;
pub mod templates;
pub mod uow;
pub mod util;
pub mod workflows;

pub use auth::SqliteAuthRepo;
pub use checkpoints::{
    SqliteCheckpointRepo, checkpoint_from_row, delete_task_checkpoints_tx, get_checkpoint_conn,
    insert_checkpoint_tx, list_checkpoints_conn, prune_old_checkpoints_tx,
    record_workspace_rewound_tx,
};
pub use clock::SystemClock;
pub use db::Db;
pub use events::{
    SqliteEventRepo, backfill_events_fts_conn, clamp_search_limit, event_from_row,
    events_after_page_conn, extract_searchable_event_text, index_event_fts_tx,
    last_agent_message_conn, recent_events_page_conn, sanitize_fts5_query,
    search_tasks_and_events_conn,
};
pub use gates::{
    GATE_COLS, SqliteGateRepo, extract_input_gate_metadata, gate_from_row, list_gates_conn,
    list_task_open_gates_conn, queued_steer_count_conn,
};
pub use idempotency::{IDEMPOTENCY_TTL_MS, SqliteIdempotencyRepo, prune_expired_idempotency_conn};
pub use leases::{SqliteLeaseRepo, dev_from_row, pool_from_row};
pub use maintenance::{SqliteMaintenanceRepo, db_stats_conn, sweep_storage_conn};
pub use meta::{SqliteMetaRepo, list_local_trusted_task_ids_conn, meta_get_conn, meta_set_conn};
pub use outbox::{emit_event_tx, emit_event_tx_with_clock};
pub use policy_rules::{
    SqlitePolicyRuleRepo, delete_policy_rule_conn, list_active_policy_rules_for_workspace_conn,
    list_policy_rules_conn, policy_rule_from_row, upsert_policy_rule_conn,
};
pub use tasks::{SqliteTaskRepo, TASK_COLS, set_task_driver_kind_conn, task_from_row};
pub use templates::SqliteTemplateRepo;
pub use uow::SqliteUnitOfWork;
pub use workflows::SqliteWorkflowRepo;
