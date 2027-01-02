/// Metadata changes only. Status transitions require a separate TaskStatus.
/// Nullable fields distinguish omission (None), clearing (Some(None)) and replacement.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskPatch {
    pub effective_cwd: Option<String>,
    pub workspace_mode: Option<String>,
    pub worktree_repo_root: Option<Option<String>>,
    pub worktree_path: Option<Option<String>>,
    pub attempt: Option<i64>,
    pub spent_usd: Option<f64>,
    pub thread_id: Option<Option<String>>,
    pub active_run_id: Option<Option<String>>,
    pub pool_slot_id: Option<Option<String>>,
    pub failure_sig: Option<String>,
    pub repeat_fail_count: Option<i64>,
    pub max_attempts: Option<i64>,
    pub title: Option<String>,
    pub verify_commands: Option<Vec<String>>,
    pub protected_paths: Option<Vec<String>>,
    pub budget_usd: Option<Option<f64>>,
    pub archived_at: Option<Option<i64>>,
    pub plan_mode: Option<bool>,
    pub plan_phase: Option<Option<String>>,
}
