use super::super::rows::{TASK_COLS, task_from_row};
use crate::outbox::{emit_event_tx, now_ms};
use crate::util::map_repo_anyhow;
use rusqlite::params;
use serde_json::json;
use workstation_application::BoxFuture;
use workstation_protocol::{EventEnvelope, TaskRecord};

impl super::super::SqliteTaskRepo {
    pub(in crate::tasks) fn set_task_archived_impl(
        &self,
        task_id: &str,
        archived: bool,
    ) -> BoxFuture<'_, TaskRecord> {
        let db = self.db.clone();
        let bus = self.uow.bus.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            let (t, ev_tx) = db
                .run(move |conn| -> anyhow::Result<(TaskRecord, EventEnvelope)> {
                    let tx = conn.transaction()?;
                    let now = now_ms();
                    let archived_at: Option<i64> = if archived { Some(now) } else { None };
                    tx.execute(
                        "UPDATE tasks SET archived_at=?1, active_run_id=CASE WHEN ?2 THEN NULL ELSE active_run_id END, updated_at=?3 WHERE id=?4",
                        params![archived_at, archived, now, tid],
                    )?;
                    let t: TaskRecord = tx.query_row(
                        &format!("SELECT {} FROM tasks WHERE id = ?", TASK_COLS),
                        params![tid],
                        task_from_row,
                    )?;
                    let ev_kind = if archived {
                        "task_archived"
                    } else {
                        "task_restored"
                    };
                    let ev_tx = emit_event_tx(
                        &tx,
                        Some(&tid),
                        None,
                        ev_kind,
                        json!({ "taskId": tid, "archived": archived, "archivedAt": t.archived_at, "status": t.status }),
                    )?;
                    tx.commit()?;
                    Ok((t, ev_tx))
                })
                .await
                .map_err(map_repo_anyhow)?;
            bus.broadcast(&ev_tx);
            Ok(t)
        })
    }

    pub(in crate::tasks) fn set_task_pr_link_impl(
        &self,
        task_id: &str,
        provider: &str,
        url: &str,
        number: Option<i64>,
        head_sha: Option<String>,
        ci_status: Option<String>,
    ) -> BoxFuture<'_, Option<TaskRecord>> {
        let db = self.db.clone();
        let bus = self.uow.bus.clone();
        let tid = task_id.to_string();
        let prov = provider.trim().to_string();
        let pr_url = url.trim().to_string();
        let sha = head_sha
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let ci = ci_status
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Box::pin(async move {
            let res = db
                .run(
                    move |conn| -> anyhow::Result<Option<(TaskRecord, EventEnvelope)>> {
                        let tx = conn.transaction()?;
                        let now = now_ms();
                        let changed = tx.execute(
                            "UPDATE tasks SET pr_provider=?1, pr_url=?2, pr_number=?3, pr_head_sha=COALESCE(?4, pr_head_sha), ci_status=COALESCE(?5, ci_status), updated_at=?6 WHERE id=?7",
                            params![prov, pr_url, number, sha, ci, now, tid],
                        )?;
                        if changed == 0 {
                            tx.commit()?;
                            return Ok(None);
                        }
                        let t: TaskRecord = tx.query_row(
                            &format!("SELECT {} FROM tasks WHERE id = ?", TASK_COLS),
                            params![tid],
                            task_from_row,
                        )?;
                        let ev_tx = emit_event_tx(
                            &tx,
                            Some(&tid),
                            None,
                            "task_pr_linked",
                            json!({
                                "taskId": tid,
                                "prProvider": t.pr_provider,
                                "prUrl": t.pr_url,
                                "prNumber": t.pr_number,
                                "prHeadSha": t.pr_head_sha,
                                "ciStatus": t.ci_status,
                            }),
                        )?;
                        tx.commit()?;
                        Ok(Some((t, ev_tx)))
                    },
                )
                .await
                .map_err(map_repo_anyhow)?;
            if let Some((t, ev_tx)) = res {
                bus.broadcast(&ev_tx);
                Ok(Some(t))
            } else {
                Ok(None)
            }
        })
    }

    pub(in crate::tasks) fn set_task_ci_status_impl(
        &self,
        task_id: &str,
        ci_status: &str,
        head_sha: Option<String>,
    ) -> BoxFuture<'_, bool> {
        let db = self.db.clone();
        let bus = self.uow.bus.clone();
        let tid = task_id.to_string();
        let ci = ci_status.trim().to_string();
        let sha = head_sha
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Box::pin(async move {
            let ev_opt = db
                .run(move |conn| -> anyhow::Result<Option<EventEnvelope>> {
                    let tx = conn.transaction()?;
                    let now = now_ms();
                    let changed = tx.execute(
                        "UPDATE tasks SET ci_status=?1, pr_head_sha=COALESCE(?2, pr_head_sha), updated_at=?3 WHERE id=?4",
                        params![ci, sha, now, tid],
                    )?;
                    if changed == 0 {
                        tx.commit()?;
                        return Ok(None);
                    }
                    let ev_tx = emit_event_tx(
                        &tx,
                        Some(&tid),
                        None,
                        "task_ci_updated",
                        json!({
                            "taskId": tid,
                            "ciStatus": ci,
                            "prHeadSha": sha,
                        }),
                    )?;
                    tx.commit()?;
                    Ok(Some(ev_tx))
                })
                .await
                .map_err(map_repo_anyhow)?;
            if let Some(ev_tx) = ev_opt {
                bus.broadcast(&ev_tx);
                Ok(true)
            } else {
                Ok(false)
            }
        })
    }

    pub(in crate::tasks) fn archive_or_delete_task_impl(
        &self,
        task_id: &str,
        delete: bool,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let bus = self.uow.bus.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            let ev_opt = db
                .run(move |conn| -> anyhow::Result<Option<EventEnvelope>> {
                    let tx = conn.transaction()?;
                    let now = now_ms();
                    if delete {
                        tx.execute("DELETE FROM checkpoints WHERE task_id=?", params![tid])?;
                        tx.execute("DELETE FROM runs WHERE task_id=?", params![tid])?;
                        tx.execute("DELETE FROM verifications WHERE task_id=?", params![tid])?;
                        tx.execute("DELETE FROM hypotheses WHERE task_id=?", params![tid])?;
                        tx.execute("DELETE FROM decisions WHERE task_id=?", params![tid])?;
                        tx.execute("DELETE FROM work_units WHERE task_id=?", params![tid])?;
                        tx.execute("DELETE FROM steer_items WHERE task_id=?", params![tid])?;
                        tx.execute("DELETE FROM gates WHERE task_id=?", params![tid])?;
                        tx.execute("DELETE FROM events WHERE task_id=?", params![tid])?;
                        tx.execute("DELETE FROM tasks WHERE id=?", params![tid])?;
                        tx.commit()?;
                        Ok(None)
                    } else {
                        tx.execute(
                            "UPDATE tasks SET archived_at=?1, active_run_id=NULL, updated_at=?1 WHERE id=?2",
                            params![now, tid],
                        )?;
                        let ev_tx = emit_event_tx(
                            &tx,
                            Some(&tid),
                            None,
                            "task_archived",
                            json!({ "taskId": tid, "archived": true, "archivedAt": now }),
                        )?;
                        tx.commit()?;
                        Ok(Some(ev_tx))
                    }
                })
                .await
                .map_err(map_repo_anyhow)?;
            if let Some(ev) = ev_opt {
                bus.broadcast(&ev);
            }
            Ok(())
        })
    }
}
