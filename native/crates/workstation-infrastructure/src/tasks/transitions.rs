use super::rows::{TASK_COLS, task_from_row};
use crate::outbox::now_ms;
use crate::util::map_repo_anyhow;
use rusqlite::{OptionalExtension, params};
use workstation_application::ports::TaskPatch;
use workstation_application::{BoxFuture, OutboxEvent};
use workstation_domain::model::truncate_chars;
use workstation_domain::{DomainError, TaskStatus, validate_task_status_transition};
use workstation_protocol::TaskRecord;

impl super::SqliteTaskRepo {
    pub(super) fn transition_task_status_impl(
        &self,
        id: &str,
        to: TaskStatus,
        emit_kind: Option<String>,
    ) -> BoxFuture<'_, TaskRecord> {
        let uow = self.uow.clone();
        let id = id.to_string();
        Box::pin(async move {
            let (t, _) = uow
                .commit_outbox(true, move |tx, outbox| {
                    let cur_status: Option<String> = tx
                        .query_row(
                            "SELECT status FROM tasks WHERE id = ?",
                            params![id],
                            |r| r.get(0),
                        )
                        .optional()?;
                    let Some(cur_status) = cur_status else {
                        return Err(anyhow::Error::new(DomainError::not_found("task", &id)));
                    };
                    let from = TaskStatus::parse(&cur_status).map_err(anyhow::Error::new)?;
                    validate_task_status_transition(from, to).map_err(anyhow::Error::new)?;
                    let clear_run = to.clears_active_run_id();
                    tx.execute(
                        "UPDATE tasks SET status = ?1, active_run_id = CASE WHEN ?2 THEN NULL ELSE active_run_id END, updated_at = ?3 WHERE id = ?4",
                        params![to.as_str(), clear_run, now_ms(), id],
                    )?;
                    let t: TaskRecord = tx.query_row(
                        &format!("SELECT {} FROM tasks WHERE id = ?", TASK_COLS),
                        params![id],
                        task_from_row,
                    )?;
                    if let Some(kind) = emit_kind {
                        outbox.push(OutboxEvent {
                            task_id: Some(id),
                            run_id: t.active_run_id.clone(),
                            kind,
                            payload: serde_json::to_value(&t)?.into(),
                        });
                    }
                    Ok(t)
                })
                .await
                .map_err(map_repo_anyhow)?;
            Ok(t)
        })
    }

    pub(super) fn transition_task_status_with_patch_impl(
        &self,
        id: &str,
        to: TaskStatus,
        patch: TaskPatch,
        emit_kind: Option<String>,
    ) -> BoxFuture<'_, TaskRecord> {
        let uow = self.uow.clone();
        let id = id.to_string();
        Box::pin(async move {
            let (t, _) = uow
                .commit_outbox(true, move |tx, outbox| {
                    let cur: Option<TaskRecord> = tx
                        .query_row(
                            &format!("SELECT {} FROM tasks WHERE id = ?", TASK_COLS),
                            params![id],
                            task_from_row,
                        )
                        .optional()?;
                    let Some(cur) = cur else {
                        return Err(anyhow::Error::new(DomainError::not_found("task", &id)));
                    };
                    let from = TaskStatus::parse(&cur.status).map_err(anyhow::Error::new)?;
                    validate_task_status_transition(from, to).map_err(anyhow::Error::new)?;
                    let task = merge_metadata(cur, patch, to.clears_active_run_id());
                    let verify_json = serde_json::to_string(&task.verify_commands)?;
                    let prot_json = serde_json::to_string(&task.protected_paths)?;
                    tx.execute(
                        "UPDATE tasks SET status=?, effective_cwd=?, workspace_mode=?, worktree_repo_root=?, worktree_path=?, attempt=?, spent_usd=?, thread_id=?, active_run_id=?, pool_slot_id=?, failure_sig=?, repeat_fail_count=?, max_attempts=?, updated_at=?, title=?, verify_commands_json=?, protected_paths_json=?, budget_usd=?, archived_at=?, plan_mode=?, plan_phase=? WHERE id=?",
                        params![
                            to.as_str(),
                            task.effective_cwd,
                            task.workspace_mode,
                            task.worktree_repo_root,
                            task.worktree_path,
                            task.attempt,
                            task.spent_usd,
                            task.thread_id,
                            task.active_run_id,
                            task.pool_slot_id,
                            task.failure_sig,
                            task.repeat_fail_count,
                            task.max_attempts,
                            now_ms(),
                            task.title,
                            verify_json,
                            prot_json,
                            task.budget_usd,
                            task.archived_at,
                            task.plan_mode,
                            task.plan_phase,
                            id,
                        ],
                    )?;
                    let t: TaskRecord = tx.query_row(
                        &format!("SELECT {} FROM tasks WHERE id = ?", TASK_COLS),
                        params![id],
                        task_from_row,
                    )?;
                    if let Some(kind) = emit_kind {
                        outbox.push(OutboxEvent {
                            task_id: Some(id),
                            run_id: t.active_run_id.clone(),
                            kind,
                            payload: serde_json::to_value(&t)?.into(),
                        });
                    }
                    Ok(t)
                })
                .await
                .map_err(map_repo_anyhow)?;
            Ok(t)
        })
    }

    pub(super) fn patch_task_impl(&self, id: &str, patch: TaskPatch) -> BoxFuture<'_, TaskRecord> {
        let db = self.db.clone();
        let id = id.to_string();
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<TaskRecord> {
                let tx = conn.transaction()?;
                let cur: TaskRecord = tx.query_row(
                    &format!("SELECT {} FROM tasks WHERE id = ?", TASK_COLS),
                    params![id],
                    task_from_row,
                )?;
                let task = merge_metadata(cur, patch, false);
                let verify_json = serde_json::to_string(&task.verify_commands)?;
                let prot_json = serde_json::to_string(&task.protected_paths)?;
                tx.execute(
                    "UPDATE tasks SET effective_cwd=?, workspace_mode=?, worktree_repo_root=?, worktree_path=?, attempt=?, spent_usd=?, thread_id=?, active_run_id=?, pool_slot_id=?, failure_sig=?, repeat_fail_count=?, max_attempts=?, updated_at=?, title=?, verify_commands_json=?, protected_paths_json=?, budget_usd=?, archived_at=?, plan_mode=?, plan_phase=? WHERE id=?",
                    params![
                        task.effective_cwd,
                        task.workspace_mode,
                        task.worktree_repo_root,
                        task.worktree_path,
                        task.attempt,
                        task.spent_usd,
                        task.thread_id,
                        task.active_run_id,
                        task.pool_slot_id,
                        task.failure_sig,
                        task.repeat_fail_count,
                        task.max_attempts,
                        now_ms(),
                        task.title,
                        verify_json,
                        prot_json,
                        task.budget_usd,
                        task.archived_at,
                        task.plan_mode,
                        task.plan_phase,
                        id,
                    ],
                )?;
                let t: TaskRecord = tx.query_row(
                    &format!("SELECT {} FROM tasks WHERE id = ?", TASK_COLS),
                    params![id],
                    task_from_row,
                )?;
                tx.commit()?;
                Ok(t)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
}

fn merge_metadata(mut task: TaskRecord, patch: TaskPatch, clear_run: bool) -> TaskRecord {
    task.effective_cwd = patch.effective_cwd.unwrap_or(task.effective_cwd);
    task.workspace_mode = patch.workspace_mode.unwrap_or(task.workspace_mode);
    task.worktree_repo_root = patch.worktree_repo_root.unwrap_or(task.worktree_repo_root);
    task.worktree_path = patch.worktree_path.unwrap_or(task.worktree_path);
    task.attempt = patch.attempt.unwrap_or(task.attempt);
    task.spent_usd = patch.spent_usd.unwrap_or(task.spent_usd);
    task.thread_id = patch.thread_id.unwrap_or(task.thread_id);
    task.active_run_id =
        patch
            .active_run_id
            .unwrap_or(if clear_run { None } else { task.active_run_id });
    task.pool_slot_id = patch.pool_slot_id.unwrap_or(task.pool_slot_id);
    task.failure_sig = patch.failure_sig.unwrap_or(task.failure_sig);
    task.repeat_fail_count = patch.repeat_fail_count.unwrap_or(task.repeat_fail_count);
    task.max_attempts = patch.max_attempts.unwrap_or(task.max_attempts).clamp(1, 50);
    task.title = patch
        .title
        .map(|s| truncate_chars(&s, 300))
        .unwrap_or(task.title);
    task.verify_commands = patch.verify_commands.unwrap_or(task.verify_commands);
    task.protected_paths = patch.protected_paths.unwrap_or(task.protected_paths);
    task.budget_usd = patch.budget_usd.unwrap_or(task.budget_usd);
    task.archived_at = patch.archived_at.unwrap_or(task.archived_at);
    task.plan_mode = patch.plan_mode.unwrap_or(task.plan_mode);
    task.plan_phase = patch.plan_phase.unwrap_or(task.plan_phase);
    task
}
