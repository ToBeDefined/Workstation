use super::queries::{
    child_runtime_map_conn, list_child_open_gates_conn, list_mobile_runs_conn, list_wfn_conn,
};
use crate::db::Db;
use crate::outbox::{emit_event_tx, now_ms};
use crate::tasks::{TASK_COLS, task_from_row};
use crate::util::{map_repo_anyhow, new_id};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use workstation_application::{BoxFuture, EventBroadcaster, WorkflowRepository};
use workstation_domain::MobileVerifySpec;
use workstation_domain::model::truncate_chars;
use workstation_protocol::{EventEnvelope, GateRecord, LaunchRequest, TaskRecord};

pub struct SqliteWorkflowRepo {
    pub db: Db,
    pub bus: Arc<dyn EventBroadcaster>,
}

impl SqliteWorkflowRepo {
    pub fn new(db: Db, bus: Arc<dyn EventBroadcaster>) -> Arc<Self> {
        Arc::new(Self { db, bus })
    }
}

impl WorkflowRepository for SqliteWorkflowRepo {
    fn child_runtime_map(&self, parent_id: &str) -> BoxFuture<'_, HashMap<String, (String, i64)>> {
        let db = self.db.clone();
        let p = parent_id.to_string();
        Box::pin(async move {
            db.read(move |conn| Ok(child_runtime_map_conn(conn, &p)?))
                .await
                .map_err(map_repo_anyhow)
        })
    }

    fn set_task_mobile_spec(&self, task_id: &str, spec_json: &str) -> BoxFuture<'_, ()> {
        self.set_task_mobile_spec_impl(task_id, spec_json)
    }

    fn get_task_mobile_spec(&self, task_id: &str) -> BoxFuture<'_, Option<MobileVerifySpec>> {
        self.get_task_mobile_spec_impl(task_id)
    }

    fn set_task_workflow_spec(&self, task_id: &str, spec_json: &str) -> BoxFuture<'_, ()> {
        self.set_task_workflow_spec_impl(task_id, spec_json)
    }

    fn get_workflow_spec(&self, task_id: &str) -> BoxFuture<'_, Option<Value>> {
        self.get_workflow_spec_impl(task_id)
    }

    fn save_workflow_layout(&self, task_id: &str, layout: Value) -> BoxFuture<'_, i64> {
        self.save_workflow_layout_impl(task_id, layout)
    }

    fn get_workflow_layout_and_origin(
        &self,
        task_id: &str,
    ) -> BoxFuture<'_, (Value, Option<String>, Option<i64>)> {
        self.get_workflow_layout_and_origin_impl(task_id)
    }

    fn set_task_workflow_origin_and_layout(
        &self,
        task_id: &str,
        template_id: Option<String>,
        template_version: Option<i64>,
        layout: Option<Value>,
    ) -> BoxFuture<'_, ()> {
        self.set_task_workflow_origin_and_layout_impl(
            task_id,
            template_id,
            template_version,
            layout,
        )
    }

    fn insert_mobile_run(
        &self,
        id: &str,
        task_id: &str,
        platform: &str,
        device_id: &str,
        status: &str,
        summary: &str,
        evidence: Value,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let (id_c, tid_c, p_c, d_c, st_c, sm_c, ej_c) = (
            id.to_string(),
            task_id.to_string(),
            platform.to_string(),
            device_id.to_string(),
            status.to_string(),
            truncate_chars(summary, 4000),
            evidence.to_string(),
        );
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<()> {
                conn.execute(
                    "INSERT INTO mobile_runs(id, task_id, platform, device_id, status, summary, evidence_json, created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![id_c, tid_c, p_c, d_c, st_c, sm_c, ej_c, now_ms()],
                )?;
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn list_mobile_runs(&self, task_id: Option<String>, limit: i64) -> BoxFuture<'_, Vec<Value>> {
        let db = self.db.clone();
        let lim = limit.clamp(1, 100);
        Box::pin(async move {
            db.read(move |conn| Ok(list_mobile_runs_conn(conn, task_id.as_deref(), lim)?))
                .await
                .map_err(map_repo_anyhow)
        })
    }

    fn upsert_workflow_node(
        &self,
        parent_id: &str,
        node_id: &str,
        title: &str,
        kind: &str,
        status: &str,
        child_task_id: Option<String>,
        summary: &str,
        attempt: Option<i64>,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let (p, n, t, k, s, ct, sm, at) = (
            parent_id.to_string(),
            node_id.to_string(),
            truncate_chars(title, 300),
            kind.to_string(),
            status.to_string(),
            child_task_id,
            truncate_chars(summary, 4000),
            attempt,
        );
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<()> {
                conn.execute(
                    "INSERT INTO workflow_nodes(parent_task_id, node_id, title, kind, status, child_task_id, attempt, summary, updated_at) VALUES(?1,?2,?3,?4,?5,?6,COALESCE(?7,0),?8,?9) \
                     ON CONFLICT(parent_task_id, node_id) DO UPDATE SET title=excluded.title, kind=excluded.kind, status=excluded.status, child_task_id=COALESCE(excluded.child_task_id, child_task_id), attempt=COALESCE(?7, attempt), summary=excluded.summary, updated_at=excluded.updated_at",
                    params![p, n, t, k, s, ct, at, sm, now_ms()],
                )?;
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn complete_workflow_node_ok(
        &self,
        parent_id: &str,
        node_id: &str,
        title: &str,
        kind: &str,
        child_task_id: Option<String>,
        summary: &str,
        attempt: i64,
    ) -> BoxFuture<'_, Vec<Value>> {
        let db = self.db.clone();
        let bus = self.bus.clone();
        let p = parent_id.to_string();
        let n = node_id.to_string();
        let t = truncate_chars(title, 300);
        let k = kind.to_string();
        let sm_node = truncate_chars(summary, 4000);
        let hid = format!("wf_{}", node_id);
        let h_stmt = truncate_chars(&format!("工作流节点「{}」达成目标", title), 2048);
        let h_ev = truncate_chars(summary, 8192);
        let ev_payload = json!({
            "nodeId": node_id,
            "kind": kind,
            "attempt": attempt,
            "summary": summary,
        });
        Box::pin(async move {
            let (rows, ev_hyp, ev_done) = db
                .run(
                    move |conn| -> anyhow::Result<(Vec<Value>, EventEnvelope, EventEnvelope)> {
                        let tx = conn.transaction()?;
                        let now = now_ms();
                        tx.execute(
                            "INSERT INTO workflow_nodes(parent_task_id, node_id, title, kind, status, child_task_id, attempt, summary, updated_at) VALUES(?1,?2,?3,?4,'done',?5,0,?6,?7) \
                             ON CONFLICT(parent_task_id, node_id) DO UPDATE SET title=excluded.title, kind=excluded.kind, status='done', child_task_id=COALESCE(excluded.child_task_id, child_task_id), summary=excluded.summary, updated_at=excluded.updated_at",
                            params![p, n, t, k, child_task_id, sm_node, now],
                        )?;
                        tx.execute(
                            "INSERT INTO hypotheses(id,task_id,statement,status,evidence,created_at,updated_at) VALUES (?,?,?,?,?,?,?) \
                             ON CONFLICT(id) DO UPDATE SET status=excluded.status, evidence=excluded.evidence, updated_at=excluded.updated_at",
                            params![hid, p, h_stmt, "supported", h_ev, now, now],
                        )?;
                        tx.execute(
                            "DELETE FROM hypotheses WHERE task_id=? AND id NOT IN (SELECT id FROM hypotheses WHERE task_id=? ORDER BY updated_at DESC LIMIT 200)",
                            params![p, p],
                        )?;
                        let ev_hyp = emit_event_tx(
                            &tx,
                            Some(&p),
                            None,
                            "hypothesis_recorded",
                            json!({ "id": hid, "statement": h_stmt, "status": "supported", "evidence": h_ev }),
                        )?;
                        let ev_done =
                            emit_event_tx(&tx, Some(&p), None, "workflow_node_done", ev_payload)?;
                        let rows = list_wfn_conn(&tx, &p);
                        tx.commit()?;
                        Ok((rows, ev_hyp, ev_done))
                    },
                )
                .await
                .map_err(map_repo_anyhow)?;
            bus.broadcast(&ev_hyp);
            bus.broadcast(&ev_done);
            Ok(rows)
        })
    }

    fn create_workflow_child_task(
        &self,
        req: LaunchRequest,
        parent_id: &str,
        node_id: &str,
        node_title: &str,
        node_kind: &str,
        attempt: i64,
        mark_local_trusted: bool,
    ) -> BoxFuture<'_, (TaskRecord, bool)> {
        let db = self.db.clone();
        let bus = self.bus.clone();
        let p = parent_id.to_string();
        let n = node_id.to_string();
        let nt = truncate_chars(node_title, 300);
        let nk = node_kind.to_string();
        Box::pin(async move {
            let (t, idempotent_hit, created_ev) = db
                .run(
                    move |conn| -> anyhow::Result<(TaskRecord, bool, Option<EventEnvelope>)> {
                        let tx = conn.transaction()?;
                        let now = now_ms();
                        let existing = if let Some(k) = &req.idempotency_key {
                            tx.query_row(
                                &format!(
                                    "SELECT {} FROM tasks WHERE idempotency_key = ?",
                                    TASK_COLS
                                ),
                                params![k],
                                task_from_row,
                            )
                            .optional()?
                        } else {
                            None
                        };
                        let (t, idempotent_hit, created_ev) = if let Some(t) = existing {
                            (t, true, None)
                        } else {
                            let goal = truncate_chars(req.goal.trim(), 32 * 1024);
                            if goal.is_empty() {
                                return Err(anyhow::anyhow!(
                                    "INVALID_INPUT:goal must not be empty"
                                ));
                            }
                            let id = new_id("task");
                            let title = req
                                .title
                                .clone()
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| truncate_chars(&goal, 60));
                            let cwd = req.cwd.clone().unwrap_or_else(|| ".".into());
                            let iso = req.isolation_mode.clone().unwrap_or_else(|| "auto".into());
                            let autonomy =
                                req.autonomy_profile.clone().unwrap_or_else(|| "A2".into());
                            let driver =
                                req.driver_kind.clone().unwrap_or_else(|| "omp-rpc".into());
                            let max_attempts = req.max_attempts.unwrap_or(4).clamp(1, 20);
                            let vj =
                                serde_json::to_string(&req.verify_commands).unwrap_or_default();
                            let pj =
                                serde_json::to_string(&req.protected_paths).unwrap_or_default();
                            let model =
                                crate::tasks::normalize_optional_launch_setting(req.model.as_deref());
                            let reasoning_effort = crate::tasks::normalize_optional_launch_setting(
                                req.reasoning_effort.as_deref(),
                            );
                            tx.execute(
                                "INSERT INTO tasks(id,title,objective,status,mode,driver_kind,cwd,effective_cwd,workspace_mode,isolation_mode,autonomy_profile,verify_commands_json,protected_paths_json,budget_usd,spent_usd,attempt,max_attempts,parent_task_id,created_at,updated_at,idempotency_key,model,reasoning_effort) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                                params![
                                    id,
                                    title,
                                    goal,
                                    "ready",
                                    "autonomy",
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
                                    reasoning_effort
                                ],
                            )?;
                            let t: TaskRecord = tx.query_row(
                                &format!("SELECT {} FROM tasks WHERE id = ?", TASK_COLS),
                                params![id],
                                task_from_row,
                            )?;
                            let ev = emit_event_tx(
                                &tx,
                                Some(&t.id),
                                None,
                                "task_created",
                                serde_json::to_value(&t).unwrap_or(Value::Null),
                            )?;
                            (t, false, Some(ev))
                        };
                        if mark_local_trusted {
                            tx.execute(
                                "INSERT INTO meta(key, value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                                params![format!("task_origin:{}", t.id), "local"],
                            )?;
                        }
                        tx.execute(
                            "INSERT INTO workflow_nodes(parent_task_id, node_id, title, kind, status, child_task_id, attempt, summary, updated_at) VALUES(?1,?2,?3,?4,'running',?5,?6,?7,?8) \
                             ON CONFLICT(parent_task_id, node_id) DO UPDATE SET title=excluded.title, kind=excluded.kind, status='running', child_task_id=COALESCE(excluded.child_task_id, child_task_id), attempt=?6, summary=excluded.summary, updated_at=excluded.updated_at",
                            params![p, n, nt, nk, t.id, attempt, "子任务已启动", now],
                        )?;
                        tx.commit()?;
                        Ok((t, idempotent_hit, created_ev))
                    },
                )
                .await
                .map_err(map_repo_anyhow)?;
            if let Some(ev) = created_ev {
                bus.broadcast(&ev);
            }
            Ok((t, idempotent_hit))
        })
    }

    fn list_workflow_nodes(&self, parent_id: &str) -> BoxFuture<'_, Vec<Value>> {
        let db = self.db.clone();
        let p = parent_id.to_string();
        Box::pin(async move {
            db.read(move |conn| Ok(list_wfn_conn(conn, &p)))
                .await
                .map_err(map_repo_anyhow)
        })
    }

    fn list_child_open_gates(&self, parent_id: &str) -> BoxFuture<'_, Vec<GateRecord>> {
        let db = self.db.clone();
        let p = parent_id.to_string();
        Box::pin(async move {
            db.read(move |conn| Ok(list_child_open_gates_conn(conn, &p)?))
                .await
                .map_err(map_repo_anyhow)
        })
    }

    fn sum_child_spent(&self, parent_id: &str) -> BoxFuture<'_, f64> {
        let db = self.db.clone();
        let p = parent_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<f64> {
                Ok(conn
                    .query_row(
                        "SELECT COALESCE(SUM(spent_usd), 0) FROM tasks WHERE parent_task_id=?1",
                        params![p],
                        |r| r.get(0),
                    )
                    .unwrap_or(0.0))
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn list_child_paused_tasks(&self, parent_id: &str) -> BoxFuture<'_, Vec<String>> {
        let db = self.db.clone();
        let p = parent_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<Vec<String>> {
                let mut stmt = conn.prepare(
                    "SELECT id FROM tasks WHERE parent_task_id=?1 AND status IN ('paused','waiting_gate') LIMIT 100",
                )?;
                let rs = stmt.query_map(params![p], |r| r.get::<_, String>(0))?;
                Ok(rs.flatten().collect())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn get_workflow_graph_version(&self, task_id: &str) -> BoxFuture<'_, i64> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<i64> {
                Ok(conn
                    .query_row(
                        "SELECT workflow_graph_version FROM tasks WHERE id=?",
                        params![tid],
                        |r| r.get(0),
                    )
                    .unwrap_or(1))
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
}
