use super::rows::{
    TASK_COLS, get_task_conn, list_tasks_conn, normalize_optional_launch_setting, task_from_row,
};
use crate::meta::meta_set_conn;
use crate::outbox::{emit_event_tx, now_ms};
use crate::util::{map_repo_anyhow, new_id};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use workstation_application::BoxFuture;
use workstation_domain::DomainError;
use workstation_domain::model::truncate_chars;
use workstation_protocol::{
    ArchiveFilter, EventEnvelope, LaunchRequest, LaunchTaskBundle, TaskRecord,
};

pub(super) struct RecordTaskForkedArgs<'a> {
    pub(super) task_id: &'a str,
    pub(super) effective_cwd: &'a str,
    pub(super) worktree_repo_root: &'a str,
    pub(super) forked_from_task_id: &'a str,
    pub(super) forked_from_checkpoint_id: &'a str,
    pub(super) checkpoint_attempt: i64,
    pub(super) tree_oid: &'a str,
}

impl super::SqliteTaskRepo {
    pub(super) fn create_task_impl(
        &self,
        req: LaunchRequest,
        mode: String,
    ) -> BoxFuture<'_, (TaskRecord, bool)> {
        let db = self.db.clone();
        let bus = self.uow.bus.clone();
        Box::pin(async move {
            let (t, dedup, ev) = db
                .run(
                    move |conn| -> anyhow::Result<(TaskRecord, bool, Option<EventEnvelope>)> {
                        let tx = conn.transaction()?;
                        if let Some(k) = &req.idempotency_key {
                            let existing: Option<TaskRecord> = tx
                                .query_row(
                                    &format!(
                                        "SELECT {} FROM tasks WHERE idempotency_key = ?",
                                        TASK_COLS
                                    ),
                                    params![k],
                                    task_from_row,
                                )
                                .optional()?;
                            if let Some(t) = existing {
                                tx.commit()?;
                                return Ok((t, true, None));
                            }
                        }
                        let goal = truncate_chars(req.goal.trim(), 32 * 1024);
                        if goal.is_empty() {
                            return Err(anyhow::anyhow!("INVALID_INPUT:goal must not be empty"));
                        }
                        let id = new_id("task");
                        let now = now_ms();
                        let title = req
                            .title
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| truncate_chars(&goal, 60));
                        let cwd = req.cwd.clone().unwrap_or_else(|| ".".into());
                        let iso = req.isolation_mode.clone().unwrap_or_else(|| "auto".into());
                        let autonomy = req.autonomy_profile.clone().unwrap_or_else(|| "A2".into());
                        let driver = req.driver_kind.clone().unwrap_or_else(|| "omp-rpc".into());
                        let max_attempts = req.max_attempts.unwrap_or(4).clamp(1, 20);
                        let vj = serde_json::to_string(&req.verify_commands).unwrap_or_default();
                        let pj = serde_json::to_string(&req.protected_paths).unwrap_or_default();
                        let model = normalize_optional_launch_setting(req.model.as_deref());
                        let reasoning_effort =
                            normalize_optional_launch_setting(req.reasoning_effort.as_deref());
                        let plan_mode_int: i64 = if req.plan_mode { 1 } else { 0 };
                        let initial_plan_phase: Option<&str> =
                            if req.plan_mode { Some("planning") } else { None };
                        tx.execute(
                            "INSERT INTO tasks(id,title,objective,status,mode,driver_kind,cwd,effective_cwd,workspace_mode,isolation_mode,autonomy_profile,verify_commands_json,protected_paths_json,budget_usd,spent_usd,attempt,max_attempts,parent_task_id,created_at,updated_at,idempotency_key,model,reasoning_effort,plan_mode,plan_phase) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                            params![
                                id,
                                title,
                                goal,
                                "ready",
                                mode,
                                driver,
                                cwd,
                                cwd,
                                iso,
                                iso,
                                autonomy,
                                vj,
                                pj,
                                req.budget_usd,
                                0.0f64,
                                0,
                                max_attempts,
                                req.parent_task_id,
                                now,
                                now,
                                req.idempotency_key,
                                model,
                                reasoning_effort,
                                plan_mode_int,
                                initial_plan_phase
                            ],
                        )?;
                        let t: TaskRecord = tx.query_row(
                            &format!("SELECT {} FROM tasks WHERE id = ?", TASK_COLS),
                            params![id],
                            task_from_row,
                        )?;
                        let ev_tx = emit_event_tx(
                            &tx,
                            Some(&t.id),
                            None,
                            "task_created",
                            serde_json::to_value(&t).unwrap_or(Value::Null),
                        )?;
                        tx.commit()?;
                        Ok((t, false, Some(ev_tx)))
                    },
                )
                .await
                .map_err(map_repo_anyhow)?;
            if let Some(ev) = ev {
                bus.broadcast(&ev);
            }
            Ok((t, dedup))
        })
    }

    pub(super) fn create_launched_task_bundle_impl(
        &self,
        bundle: LaunchTaskBundle,
    ) -> BoxFuture<'_, (TaskRecord, bool)> {
        let db = self.db.clone();
        let bus = self.uow.bus.clone();
        Box::pin(async move {
            let (t, dedup, ev) = db
                .run(
                    move |conn| -> anyhow::Result<(TaskRecord, bool, Option<EventEnvelope>)> {
                        let tx = conn.transaction()?;
                        if let Some(k) = &bundle.req.idempotency_key {
                            let existing: Option<TaskRecord> = tx
                                .query_row(
                                    &format!(
                                        "SELECT {} FROM tasks WHERE idempotency_key = ?",
                                        TASK_COLS
                                    ),
                                    params![k],
                                    task_from_row,
                                )
                                .optional()?;
                            if let Some(t) = existing {
                                tx.commit()?;
                                return Ok((t, true, None));
                            }
                        }

                        let goal = truncate_chars(bundle.req.goal.trim(), 32 * 1024);
                        if goal.is_empty() {
                            return Err(anyhow::anyhow!("INVALID_INPUT:goal must not be empty"));
                        }
                        let id = new_id("task");
                        let now = now_ms();
                        let title = bundle
                            .req
                            .title
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| truncate_chars(&goal, 60));
                        let cwd = bundle.req.cwd.clone().unwrap_or_else(|| ".".into());
                        let iso = bundle
                            .req
                            .isolation_mode
                            .clone()
                            .unwrap_or_else(|| "auto".into());
                        let autonomy = bundle
                            .req
                            .autonomy_profile
                            .clone()
                            .unwrap_or_else(|| "A2".into());
                        let driver = bundle
                            .req
                            .driver_kind
                            .clone()
                            .unwrap_or_else(|| "omp-rpc".into());
                        let max_attempts = bundle.req.max_attempts.unwrap_or(4).clamp(1, 20);
                        let vj =
                            serde_json::to_string(&bundle.req.verify_commands).unwrap_or_default();
                        let pj =
                            serde_json::to_string(&bundle.req.protected_paths).unwrap_or_default();
                        let model = normalize_optional_launch_setting(bundle.req.model.as_deref());
                        let reasoning_effort = normalize_optional_launch_setting(
                            bundle.req.reasoning_effort.as_deref(),
                        );
                        let plan_mode_int: i64 = if bundle.req.plan_mode { 1 } else { 0 };
                        let initial_plan_phase: Option<&str> = if bundle.req.plan_mode {
                            Some("planning")
                        } else {
                            None
                        };

                        tx.execute(
                            "INSERT INTO tasks(id,title,objective,status,mode,driver_kind,cwd,effective_cwd,workspace_mode,isolation_mode,autonomy_profile,verify_commands_json,protected_paths_json,budget_usd,spent_usd,attempt,max_attempts,parent_task_id,created_at,updated_at,idempotency_key,workflow_graph_version,model,reasoning_effort,plan_mode,plan_phase) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                            params![
                                id,
                                title,
                                goal,
                                "ready",
                                bundle.mode,
                                driver,
                                cwd,
                                cwd,
                                iso,
                                iso,
                                autonomy,
                                vj,
                                pj,
                                bundle.req.budget_usd,
                                0.0f64,
                                0,
                                max_attempts,
                                bundle.req.parent_task_id,
                                now,
                                now,
                                bundle.req.idempotency_key,
                                1i64,
                                model,
                                reasoning_effort,
                                plan_mode_int,
                                initial_plan_phase,
                            ],
                        )?;
                        let t: TaskRecord = tx.query_row(
                            &format!("SELECT {} FROM tasks WHERE id = ?", TASK_COLS),
                            params![id],
                            task_from_row,
                        )?;

                        let mobile_spec_json = bundle
                            .mobile_spec_json
                            .as_deref()
                            .map(|s| truncate_chars(s, 128 * 1024));
                        let workflow_spec_json = bundle
                            .workflow_spec_json
                            .as_deref()
                            .map(|s| truncate_chars(s, 256 * 1024));
                        let source_template_id = bundle
                            .source_template_id
                            .as_deref()
                            .map(|s| truncate_chars(s, 80));
                        let layout_json = bundle
                            .layout_json
                            .as_deref()
                            .map(|s| truncate_chars(s, 256 * 1024));
                        if mobile_spec_json.is_some()
                            || workflow_spec_json.is_some()
                            || source_template_id.is_some()
                            || bundle.source_template_version.is_some()
                            || layout_json.is_some()
                        {
                            tx.execute(
                                "INSERT INTO task_specs(task_id, mobile_spec_json, workflow_spec_json, source_template_id, source_template_version, layout_json, updated_at) VALUES(?1,?2,?3,?4,?5,COALESCE(?6,'{}'),?7) \
                                 ON CONFLICT(task_id) DO UPDATE SET mobile_spec_json=COALESCE(excluded.mobile_spec_json, task_specs.mobile_spec_json), workflow_spec_json=COALESCE(excluded.workflow_spec_json, task_specs.workflow_spec_json), source_template_id=COALESCE(excluded.source_template_id, task_specs.source_template_id), source_template_version=COALESCE(excluded.source_template_version, task_specs.source_template_version), layout_json=CASE WHEN ?6 IS NOT NULL THEN excluded.layout_json ELSE task_specs.layout_json END, updated_at=excluded.updated_at",
                                params![
                                    &t.id,
                                    mobile_spec_json,
                                    workflow_spec_json,
                                    source_template_id,
                                    bundle.source_template_version,
                                    layout_json,
                                    now,
                                ],
                            )?;
                        }

                        if !bundle.workflow_nodes.is_empty() {
                            let mut stmt = tx.prepare_cached(
                                "INSERT INTO workflow_nodes(parent_task_id, node_id, title, kind, status, child_task_id, attempt, summary, updated_at) VALUES(?1,?2,?3,?4,'pending',NULL,0,'',?5) \
                                 ON CONFLICT(parent_task_id, node_id) DO UPDATE SET title=excluded.title, kind=excluded.kind, status=excluded.status, child_task_id=COALESCE(excluded.child_task_id, child_task_id), attempt=excluded.attempt, summary=excluded.summary, updated_at=excluded.updated_at",
                            )?;
                            for node in &bundle.workflow_nodes {
                                let node_title = truncate_chars(&node.title, 300);
                                stmt.execute(params![
                                    &t.id,
                                    &node.node_id,
                                    node_title,
                                    &node.kind,
                                    now
                                ])?;
                            }
                        }

                        if let Some(spec_json) = &bundle.initial_graph_version_spec_json {
                            let actor = truncate_chars(
                                bundle
                                    .initial_graph_version_actor
                                    .as_deref()
                                    .unwrap_or("launch"),
                                120,
                            );
                            let reason = truncate_chars(
                                bundle.initial_graph_version_reason.as_deref().unwrap_or(""),
                                300,
                            );
                            tx.execute(
                                "INSERT INTO workflow_graph_versions(task_id, graph_version, previous_version, spec_json, ops_json, actor, reason, idempotency_key, created_at) VALUES(?1,1,1,?2,'[]',?3,?4,NULL,?5) \
                                 ON CONFLICT(task_id, graph_version) DO NOTHING",
                                params![&t.id, spec_json, actor, reason, now],
                            )?;
                        }

                        if let Some(tid) = &bundle.touch_template_id {
                            tx.execute(
                                "UPDATE workflow_templates SET use_count=use_count+1, last_used_at=?1 WHERE id=?2",
                                params![now, tid],
                            )?;
                        }

                        meta_set_conn(&tx, &format!("task_origin:{}", t.id), &bundle.origin)?;

                        if !bundle.work_units.is_empty() {
                            let mut stmt = tx.prepare_cached(
                                "INSERT INTO work_units(id,task_id,title,status,updated_at) VALUES (?,?,?,?,?) \
                                 ON CONFLICT(id) DO UPDATE SET title=excluded.title, status=excluded.status, updated_at=excluded.updated_at",
                            )?;
                            for (wid, wu_title, st) in &bundle.work_units {
                                let wu_title_t = truncate_chars(wu_title, 512);
                                stmt.execute(params![wid, &t.id, wu_title_t, st, now])?;
                            }
                        }

                        let ev_tx = emit_event_tx(
                            &tx,
                            Some(&t.id),
                            None,
                            "task_created",
                            serde_json::to_value(&t).unwrap_or(Value::Null),
                        )?;
                        tx.commit()?;
                        Ok((t, false, Some(ev_tx)))
                    },
                )
                .await
                .map_err(map_repo_anyhow)?;
            if let Some(ev) = ev {
                bus.broadcast(&ev);
            }
            Ok((t, dedup))
        })
    }

    pub(super) fn record_task_forked_impl(
        &self,
        args: RecordTaskForkedArgs<'_>,
    ) -> BoxFuture<'_, TaskRecord> {
        let RecordTaskForkedArgs {
            task_id,
            effective_cwd,
            worktree_repo_root,
            forked_from_task_id,
            forked_from_checkpoint_id,
            checkpoint_attempt,
            tree_oid,
        } = args;
        let db = self.db.clone();
        let bus = self.uow.bus.clone();
        let tid = task_id.to_string();
        let eff = effective_cwd.to_string();
        let repo_root = worktree_repo_root.to_string();
        let src_tid = forked_from_task_id.to_string();
        let src_cp = forked_from_checkpoint_id.to_string();
        let oid = tree_oid.to_string();
        Box::pin(async move {
            let (t, ev) = db
                .run(move |conn| -> anyhow::Result<(TaskRecord, EventEnvelope)> {
                    let tx = conn.transaction()?;
                    let now = now_ms();
                    let changed = tx.execute(
                        "UPDATE tasks SET effective_cwd = ?1, workspace_mode = 'worktree', isolation_mode = 'worktree', worktree_repo_root = ?2, worktree_path = ?1, forked_from_task_id = ?3, forked_from_checkpoint_id = ?4, updated_at = ?5 WHERE id = ?6",
                        params![eff, repo_root, src_tid, src_cp, now, tid],
                    )?;
                    if changed == 0 {
                        return Err(anyhow::Error::new(DomainError::not_found("task", &tid)));
                    }
                    let t: TaskRecord = tx.query_row(
                        &format!("SELECT {} FROM tasks WHERE id = ?", TASK_COLS),
                        params![tid],
                        task_from_row,
                    )?;
                    let payload = json!({
                        "taskId": t.id,
                        "forkedFromTaskId": src_tid,
                        "forkedFromCheckpointId": src_cp,
                        "worktreePath": eff,
                        "attempt": checkpoint_attempt,
                        "treeOid": oid,
                    });
                    let ev_tx = emit_event_tx(&tx, Some(&t.id), None, "task_forked", payload)?;
                    tx.commit()?;
                    Ok((t, ev_tx))
                })
                .await
                .map_err(map_repo_anyhow)?;
            bus.broadcast(&ev);
            Ok(t)
        })
    }

    pub(super) fn get_task_impl(&self, id: &str) -> BoxFuture<'_, Option<TaskRecord>> {
        let db = self.db.clone();
        let id = id.to_string();
        Box::pin(async move {
            db.read(move |conn| Ok(get_task_conn(conn, &id)?))
                .await
                .map_err(map_repo_anyhow)
        })
    }

    pub(super) fn get_task_by_thread_impl(
        &self,
        thread_id: &str,
    ) -> BoxFuture<'_, Option<TaskRecord>> {
        let db = self.db.clone();
        let tid = thread_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<Option<TaskRecord>> {
                Ok(conn
                    .query_row(
                        &format!(
                            "SELECT {} FROM tasks WHERE thread_id = ? ORDER BY updated_at DESC LIMIT 1",
                            TASK_COLS
                        ),
                        params![tid],
                        task_from_row,
                    )
                    .optional()?)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(super) fn list_tasks_impl(
        &self,
        status: Option<String>,
        archive_filter: ArchiveFilter,
        limit: i64,
        cursor_updated_at: Option<i64>,
        cursor_id: Option<String>,
    ) -> BoxFuture<'_, Vec<TaskRecord>> {
        let db = self.db.clone();
        let lim = limit.clamp(1, 200);
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<Vec<TaskRecord>> {
                Ok(list_tasks_conn(
                    conn,
                    status.as_deref(),
                    archive_filter,
                    lim,
                    cursor_updated_at,
                    cursor_id.as_deref(),
                )?)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
}
