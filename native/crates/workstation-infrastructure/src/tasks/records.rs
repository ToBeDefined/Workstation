mod artifacts;
mod lifecycle;
mod runs;

use serde_json::Value;

pub(super) struct FinishRunArgs<'a> {
    pub(super) run_id: &'a str,
    pub(super) status: &'a str,
    pub(super) exit_code: Option<i64>,
    pub(super) summary: &'a str,
    pub(super) tree_hash: &'a str,
    pub(super) failure_sig: &'a str,
    pub(super) verify_status: Option<String>,
    pub(super) cost_usd: f64,
    pub(super) tokens: i64,
}

pub(super) struct SaveCapsuleArgs<'a> {
    pub(super) task_id: &'a str,
    pub(super) from_driver: &'a str,
    pub(super) to_driver: &'a str,
    pub(super) summary_md: &'a str,
    pub(super) est_tokens: i64,
    pub(super) omitted: i64,
    pub(super) capsule: Value,
}
