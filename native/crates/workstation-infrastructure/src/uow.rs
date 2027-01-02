use crate::clock::SystemClock;
use crate::db::Db;
use crate::outbox::emit_event_tx_with_clock;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use workstation_application::{
    AppError, Clock, EventBroadcaster, OutboxEvent, TaskHeader, UnitOfWork, UnitOfWorkTx,
};
use workstation_domain::model::truncate_chars;
use workstation_domain::planner::{NodeRowWrite, NodeRuntimeInfo};
use workstation_domain::{DomainError, WorkflowSpec};
use workstation_protocol::{EventEnvelope, GraphVersionEntry};

pub struct SqliteUnitOfWork {
    pub db: Db,
    pub bus: Arc<dyn EventBroadcaster>,
    pub clock: Arc<dyn Clock>,
}

impl SqliteUnitOfWork {
    pub fn new(db: Db, bus: Arc<dyn EventBroadcaster>) -> Arc<Self> {
        Self::with_clock(db, bus, Arc::new(SystemClock))
    }

    pub fn with_clock(db: Db, bus: Arc<dyn EventBroadcaster>, clock: Arc<dyn Clock>) -> Arc<Self> {
        Arc::new(Self { db, bus, clock })
    }
}

pub fn map_sql_err(e: rusqlite::Error) -> AppError {
    map_sql_err_ref(&e)
}

pub fn map_sql_err_ref(e: &rusqlite::Error) -> AppError {
    if let rusqlite::Error::SqliteFailure(code, _) = e
        && (code.code == rusqlite::ErrorCode::DatabaseBusy
            || code.code == rusqlite::ErrorCode::DatabaseLocked)
    {
        return AppError::Domain(DomainError::StorageBusy { backoff_ms: 200 });
    }
    AppError::infra("INTERNAL_ERROR", "数据库读写失败", false)
}

pub fn map_uow_anyhow(ae: anyhow::Error) -> AppError {
    if let Some(app) = ae.downcast_ref::<AppError>() {
        return app.clone();
    }
    if let Some(dom) = ae.downcast_ref::<DomainError>() {
        return AppError::Domain(dom.clone());
    }
    if let Some(re) = ae.downcast_ref::<rusqlite::Error>() {
        return map_sql_err_ref(re);
    }
    AppError::infra("INTERNAL_ERROR", "事务执行失败", false)
}

impl UnitOfWork for SqliteUnitOfWork {
    fn run<T: Send + 'static>(
        &self,
        work: Box<
            dyn FnOnce(&mut dyn UnitOfWorkTx, &mut Vec<OutboxEvent>) -> Result<T, AppError>
                + Send
                + 'static,
        >,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, AppError>> + Send>> {
        let commit = self.commit_outbox(true, move |tx, outbox| {
            let mut ctx = SqliteTx { tx };
            work(&mut ctx, outbox).map_err(anyhow::Error::new)
        });
        Box::pin(async move { commit.await.map(|(out, _)| out).map_err(map_uow_anyhow) })
    }
}

impl SqliteUnitOfWork {
    /// Execute repository writes and persist their ordered outbox on the same
    /// connection. No observer sees an envelope until the transaction commits.
    pub(crate) fn commit_outbox<T: Send + 'static, F>(
        &self,
        broadcast: bool,
        work: F,
    ) -> impl Future<Output = anyhow::Result<(T, Vec<EventEnvelope>)>> + Send + use<T, F>
    where
        F: FnOnce(&rusqlite::Transaction<'_>, &mut Vec<OutboxEvent>) -> anyhow::Result<T>
            + Send
            + 'static,
    {
        let db = self.db.clone();
        let bus = self.bus.clone();
        let clock = self.clock.clone();
        async move {
            let (out, envelopes) = db
                .run(move |conn| {
                    let tx = conn.transaction()?;
                    let mut outbox = Vec::new();
                    let out = work(&tx, &mut outbox)?;
                    let mut envelopes = Vec::with_capacity(outbox.len());
                    for ev in outbox {
                        envelopes.push(emit_event_tx_with_clock(
                            &tx,
                            clock.as_ref(),
                            ev.task_id.as_deref(),
                            ev.run_id.as_deref(),
                            &ev.kind,
                            ev.payload.into_value(),
                        )?);
                    }
                    tx.commit()?;
                    Ok((out, envelopes))
                })
                .await?;
            if broadcast {
                for ev in &envelopes {
                    bus.broadcast(ev);
                }
            }
            Ok((out, envelopes))
        }
    }
}

struct SqliteTx<'t> {
    tx: &'t rusqlite::Transaction<'t>,
}

impl<'t> SqliteTx<'t> {
    fn header_inner(&self, task_id: &str) -> Result<Option<TaskHeader>, AppError> {
        self.tx
            .query_row(
                "SELECT id, mode, status, objective, workflow_graph_version FROM tasks WHERE id=?1",
                params![task_id],
                |r| {
                    Ok(TaskHeader {
                        id: r.get(0)?,
                        mode: r.get(1)?,
                        status: r.get(2)?,
                        objective: r.get(3)?,
                        graph_version: r.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(map_sql_err)
    }
}

impl<'t> UnitOfWorkTx for SqliteTx<'t> {
    fn idempotency_lookup(
        &mut self,
        scope: &str,
        task_id: &str,
        key: &str,
    ) -> Result<Option<String>, AppError> {
        let stored: Option<String> = self.tx.query_row(
            "SELECT first_response_json FROM workflow_idempotency WHERE scope=?1 AND task_id=?2 AND idem_key=?3 LIMIT 1",
            params![scope, task_id, key], |r| r.get(0),
        ).optional().map_err(map_sql_err)?;
        if let Some(s) = stored {
            return Ok(Some(s));
        }
        // Backward-compatible fallback for idempotency keys written before the dedicated table existed.
        let legacy: Option<(i64, i64)> = self.tx.query_row(
            "SELECT graph_version, previous_version FROM workflow_graph_versions WHERE task_id=?1 AND idempotency_key=?2 LIMIT 1",
            params![task_id, key], |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional().map_err(map_sql_err)?;
        Ok(legacy.map(|(gv, prev_gv)| {
            let (spec_js, lay_js): (Option<String>, Option<String>) = self
                .tx
                .query_row(
                    "SELECT workflow_spec_json, layout_json FROM task_specs WHERE task_id=?1",
                    params![task_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .ok()
                .flatten()
                .unwrap_or((None, None));
            let spec_v: Value = spec_js
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or(Value::Null);
            let layout_v: Value = lay_js
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_else(|| json!({}));
            json!({
                "taskId": task_id, "graphVersion": gv, "previousVersion": prev_gv,
                "spec": spec_v, "layout": layout_v, "rewiredEdges": [], "warnings": [],
            })
            .to_string()
        }))
    }

    fn idempotency_record(
        &mut self,
        scope: &str,
        task_id: &str,
        key: &str,
        response_json: &str,
        now_ms: i64,
    ) -> Result<(), AppError> {
        self.tx.execute(
            "INSERT OR IGNORE INTO workflow_idempotency(scope, task_id, idem_key, first_response_json, created_at) VALUES(?1,?2,?3,?4,?5)",
            params![scope, task_id, key, response_json, now_ms],
        ).map_err(map_sql_err)?;
        Ok(())
    }

    fn task_header(&mut self, task_id: &str) -> Result<Option<TaskHeader>, AppError> {
        self.header_inner(task_id)
    }

    fn load_spec_and_layout(
        &mut self,
        task_id: &str,
    ) -> Result<(Option<String>, Option<String>), AppError> {
        Ok(self
            .tx
            .query_row(
                "SELECT workflow_spec_json, layout_json FROM task_specs WHERE task_id=?1",
                params![task_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(map_sql_err)?
            .unwrap_or((None, None)))
    }

    fn graph_version_spec(
        &mut self,
        task_id: &str,
        graph_version: i64,
        current_version: i64,
    ) -> Result<Option<String>, AppError> {
        if graph_version == current_version {
            let (spec_js, _): (Option<String>, Option<String>) =
                self.load_spec_and_layout(task_id)?;
            if let Some(s) = spec_js
                && serde_json::from_str::<Value>(&s).is_ok()
            {
                return Ok(Some(s));
            }
        }
        let js: Option<String> = self.tx.query_row(
            "SELECT spec_json FROM workflow_graph_versions WHERE task_id=?1 AND graph_version=?2",
            params![task_id, graph_version], |r| r.get(0),
        ).optional().map_err(map_sql_err)?;
        Ok(js.filter(|s| serde_json::from_str::<Value>(s).is_ok()))
    }

    fn graph_version_entry(
        &mut self,
        task_id: &str,
        graph_version: i64,
    ) -> Result<Option<GraphVersionEntry>, AppError> {
        let row: Option<(i64, String, String, String, i64)> = self
            .tx
            .query_row(
                "SELECT previous_version, spec_json, actor, reason, created_at \
                 FROM workflow_graph_versions WHERE task_id=?1 AND graph_version=?2",
                params![task_id, graph_version],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(map_sql_err)?;
        Ok(row.map(|(prev, sj, actor, reason, ts)| GraphVersionEntry {
            task_id: task_id.to_string(),
            graph_version,
            previous_version: prev,
            spec: serde_json::from_str::<Value>(&sj).unwrap_or(Value::Null),
            actor,
            reason,
            created_at: ts,
        }))
    }

    fn runtime_states(
        &mut self,
        task_id: &str,
    ) -> Result<HashMap<String, NodeRuntimeInfo>, AppError> {
        let mut stmt = self.tx.prepare("SELECT node_id, status, attempt, summary, child_task_id FROM workflow_nodes WHERE parent_task_id=?1 LIMIT 500").map_err(map_sql_err)?;
        let rows = stmt
            .query_map(params![task_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    NodeRuntimeInfo {
                        status: r.get(1)?,
                        attempt: r.get(2)?,
                        summary: r.get(3)?,
                        child_task_id: r.get(4)?,
                    },
                ))
            })
            .map_err(map_sql_err)?;
        let mut out = HashMap::new();
        for r in rows {
            let (k, v) = r.map_err(map_sql_err)?;
            out.insert(k, v);
        }
        Ok(out)
    }

    fn save_layout(
        &mut self,
        task_id: &str,
        layout_json: &str,
        now_ms: i64,
    ) -> Result<(), AppError> {
        self.tx
            .execute(
                "INSERT INTO task_specs(task_id, layout_json, updated_at) VALUES(?1,?2,?3) \
                 ON CONFLICT(task_id) DO UPDATE SET layout_json=excluded.layout_json, updated_at=excluded.updated_at",
                params![task_id, layout_json, now_ms],
            )
            .map_err(map_sql_err)?;
        Ok(())
    }

    fn save_graph_spec(
        &mut self,
        task_id: &str,
        spec_json: &str,
        layout_json: Option<&str>,
        next_version: i64,
        now_ms: i64,
    ) -> Result<(), AppError> {
        self.tx.execute(
            "INSERT INTO task_specs(task_id, workflow_spec_json, layout_json, updated_at) VALUES(?1,?2,COALESCE(?3,'{}'),?4) \
             ON CONFLICT(task_id) DO UPDATE SET workflow_spec_json=excluded.workflow_spec_json, \
             layout_json=CASE WHEN ?3 IS NOT NULL THEN excluded.layout_json ELSE COALESCE(task_specs.layout_json, '{}') END, updated_at=excluded.updated_at",
            params![task_id, spec_json, layout_json, now_ms],
        ).map_err(map_sql_err)?;
        self.tx
            .execute(
                "UPDATE tasks SET workflow_graph_version=?1, updated_at=?2 WHERE id=?3",
                params![next_version, now_ms, task_id],
            )
            .map_err(map_sql_err)?;
        Ok(())
    }

    fn write_node_rows(
        &mut self,
        task_id: &str,
        writes: &[NodeRowWrite],
        now_ms: i64,
    ) -> Result<(), AppError> {
        for w in writes {
            self.tx.execute(
                "INSERT INTO workflow_nodes(parent_task_id,node_id,title,kind,status,child_task_id,attempt,summary,updated_at) VALUES(?1,?2,?3,?4,?5,NULL,COALESCE(?6,0),?7,?8) \
                 ON CONFLICT(parent_task_id,node_id) DO UPDATE SET title=excluded.title, kind=excluded.kind, status=excluded.status, attempt=COALESCE(?6, attempt), summary=excluded.summary, updated_at=excluded.updated_at",
                params![task_id, w.node_id, truncate_chars(&w.title, 300), w.kind, w.status, w.attempt, truncate_chars(&w.summary, 4000), now_ms],
            ).map_err(map_sql_err)?;
        }
        Ok(())
    }

    fn cancel_open_gates_for_nodes(
        &mut self,
        task_id: &str,
        node_ids: &[String],
        now_ms: i64,
    ) -> Result<Vec<String>, AppError> {
        let mut cancelled = Vec::new();
        if node_ids.is_empty() {
            return Ok(cancelled);
        }
        let open_g: Vec<(String, String)> = {
            let mut stmt = self.tx.prepare("SELECT id, context_json FROM gates WHERE task_id=?1 AND kind IN ('workflow_node_failed','workflow_approval') AND status='open'").map_err(map_sql_err)?;
            let rs = stmt
                .query_map(params![task_id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(map_sql_err)?;
            rs.filter_map(|r| r.ok()).collect()
        };
        for (gid, cx) in open_g {
            let cv: Value = serde_json::from_str(&cx).unwrap_or(Value::Null);
            let nid = cv.get("nodeId").and_then(Value::as_str).unwrap_or("");
            if node_ids.iter().any(|x| x == nid) {
                let changed = self.tx.execute("UPDATE gates SET status='cancelled', revision=revision+1, resolved_at=? WHERE id=? AND status='open'", params![now_ms, gid]).map_err(map_sql_err)?;
                if changed > 0 {
                    cancelled.push(gid);
                }
            }
        }
        Ok(cancelled)
    }

    fn prune_graph_history(
        &mut self,
        task_id: &str,
        keep_from_version: i64,
        now_ms: i64,
    ) -> Result<(), AppError> {
        self.tx
            .execute(
                "DELETE FROM workflow_graph_versions WHERE task_id=?1 AND graph_version <= ?2",
                params![task_id, keep_from_version],
            )
            .map_err(map_sql_err)?;
        self.tx.execute(
            "DELETE FROM workflow_nodes WHERE parent_task_id=?1 AND status='removed' AND (updated_at < ?2 OR rowid NOT IN (SELECT rowid FROM workflow_nodes WHERE parent_task_id=?1 AND status='removed' ORDER BY updated_at DESC, rowid DESC LIMIT 100))",
            params![task_id, now_ms - 30 * 24 * 60 * 60 * 1000],
        ).map_err(map_sql_err)?;
        Ok(())
    }

    fn insert_graph_version(
        &mut self,
        record: workstation_application::GraphVersionInsert<'_>,
    ) -> Result<(), AppError> {
        self.tx.execute(
            "INSERT INTO workflow_graph_versions(task_id, graph_version, previous_version, spec_json, ops_json, actor, reason, idempotency_key, created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                record.task_id,
                record.graph_version,
                record.previous_version,
                record.spec_json,
                record.ops_json,
                record.actor,
                record.reason,
                record.idem_key,
                record.now_ms,
            ],
        ).map_err(map_sql_err)?;
        Ok(())
    }

    fn revive_task_to_ready(&mut self, task_id: &str) -> Result<(), AppError> {
        self.tx.execute("UPDATE tasks SET status='ready' WHERE id=?1 AND status NOT IN ('running','verifying','repairing')", params![task_id]).map_err(map_sql_err)?;
        Ok(())
    }

    fn clear_waiting_gate_if_no_open_gates(&mut self, task_id: &str) -> Result<(), AppError> {
        let open_cnt: i64 = self
            .tx
            .query_row(
                "SELECT COUNT(*) FROM gates WHERE task_id=?1 AND status='open'",
                params![task_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if open_cnt == 0 {
            self.tx
                .execute(
                    "UPDATE tasks SET status='running' WHERE id=?1 AND status='waiting_gate'",
                    params![task_id],
                )
                .map_err(map_sql_err)?;
        }
        Ok(())
    }
}

#[allow(dead_code)]
fn _assert_spec_type(_: &WorkflowSpec) {}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;
    use rusqlite::ffi::{Error as FfiError, SQLITE_BUSY, SQLITE_LOCKED};
    use workstation_application::GraphVersionInsert;

    struct RecordingBus(Mutex<Vec<EventEnvelope>>);

    impl RecordingBus {
        fn new() -> Arc<Self> {
            Arc::new(Self(Mutex::new(Vec::new())))
        }

        fn events(&self) -> Vec<EventEnvelope> {
            self.0.lock().clone()
        }
    }

    impl EventBroadcaster for RecordingBus {
        fn broadcast(&self, ev: &EventEnvelope) {
            self.0.lock().push(ev.clone());
        }
    }

    struct FixedClock(i64);

    impl Clock for FixedClock {
        fn now_ms(&self) -> i64 {
            self.0
        }
    }

    fn seed_task(conn: &rusqlite::Connection, id: &str, status: &str, graph_version: i64) {
        conn.execute(
            "INSERT INTO tasks(
                id, title, objective, status, mode, driver_kind, cwd, effective_cwd,
                workspace_mode, isolation_mode, autonomy_profile, created_at, updated_at,
                workflow_graph_version
            ) VALUES (?1, 'title', 'objective', ?2, 'workflow', 'codex', '/tmp', '/tmp', 'shared', 'none', 'balanced', 100, 100, ?3)",
            params![id, status, graph_version],
        )
        .expect("insert task");
    }

    fn seed_gate(
        conn: &rusqlite::Connection,
        id: &str,
        task_id: &str,
        kind: &str,
        status: &str,
        context_json: &str,
    ) {
        conn.execute(
            "INSERT INTO gates(
                id, task_id, kind, status, title, action_digest, choices_json, context_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, 'Gate', 'digest', '[]', ?5, 100)",
            params![id, task_id, kind, status, context_json],
        )
        .expect("insert gate");
    }

    #[test]
    fn map_sql_err_ref_maps_busy_locked_and_generic_errors() {
        let busy = rusqlite::Error::SqliteFailure(FfiError::new(SQLITE_BUSY), None);
        assert!(matches!(
            map_sql_err_ref(&busy),
            AppError::Domain(DomainError::StorageBusy { backoff_ms: 200 })
        ));

        let locked = rusqlite::Error::SqliteFailure(FfiError::new(SQLITE_LOCKED), None);
        assert!(matches!(
            map_sql_err_ref(&locked),
            AppError::Domain(DomainError::StorageBusy { backoff_ms: 200 })
        ));

        let other = rusqlite::Error::QueryReturnedNoRows;
        assert!(matches!(
            map_sql_err_ref(&other),
            AppError::Infra {
                ref code,
                retryable: false,
                ..
            } if code == "INTERNAL_ERROR"
        ));
    }

    #[test]
    fn map_uow_anyhow_downcasts_app_domain_rusqlite_and_fallback() {
        let app = AppError::infra("CUSTOM_ERR", "custom", true);
        let mapped_app = map_uow_anyhow(anyhow::Error::new(app));
        assert!(matches!(
            mapped_app,
            AppError::Infra {
                ref code,
                retryable: true,
                ..
            } if code == "CUSTOM_ERR"
        ));

        let dom = DomainError::StorageBusy { backoff_ms: 555 };
        let mapped_dom = map_uow_anyhow(anyhow::Error::new(dom));
        assert!(matches!(
            mapped_dom,
            AppError::Domain(DomainError::StorageBusy { backoff_ms: 555 })
        ));

        let sql_busy = rusqlite::Error::SqliteFailure(FfiError::new(SQLITE_BUSY), None);
        let mapped_sql = map_uow_anyhow(anyhow::Error::new(sql_busy));
        assert!(matches!(
            mapped_sql,
            AppError::Domain(DomainError::StorageBusy { backoff_ms: 200 })
        ));

        let fallback = map_uow_anyhow(anyhow::anyhow!("unexpected failure"));
        assert!(matches!(
            fallback,
            AppError::Infra {
                ref code,
                retryable: false,
                ..
            } if code == "INTERNAL_ERROR"
        ));
    }

    #[tokio::test]
    async fn silent_batches_commit_in_order_without_notifying_subscribers() {
        use workstation_application::EventRepository;
        let db = Db::open_in_memory().await.unwrap();
        let bus = RecordingBus::new();
        let uow = SqliteUnitOfWork::with_clock(db, bus.clone(), Arc::new(FixedClock(1234)));
        let repo = crate::SqliteEventRepo::with_uow(uow);
        let event = |kind: &str| OutboxEvent {
            task_id: None,
            run_id: None,
            kind: kind.into(),
            payload: json!({}).into(),
        };
        let batch = repo
            .append_events_batch(vec![event("first"), event("second")], false)
            .await
            .unwrap();
        assert_eq!(batch.len(), 2);
        assert!(batch[0].seq < batch[1].seq);
        assert_eq!(batch[1].ts, 1234);
        assert!(bus.events().is_empty());
        let live = repo
            .append_events_batch(vec![event("live")], true)
            .await
            .unwrap();
        assert_eq!(bus.events().len(), 1);
        assert_eq!(bus.events()[0].seq, live[0].seq);
        let (rows, _) = repo.events_after_page(None, 0, 10).await.unwrap();
        assert_eq!(
            rows.iter().map(|row| row.kind.as_str()).collect::<Vec<_>>(),
            ["first", "second", "live"]
        );
    }

    #[tokio::test]
    async fn uow_commit_broadcasts_with_injected_clock_and_rollback_emits_nothing() {
        let db = Db::open_in_memory().await.expect("open in-memory db");
        db.run(|conn| {
            seed_task(conn, "task-uow", "running", 1);
            Ok(())
        })
        .await
        .expect("seed task");

        let bus = RecordingBus::new();
        let uow = SqliteUnitOfWork::with_clock(
            db.clone(),
            bus.clone(),
            Arc::new(FixedClock(1_700_000_123_456)),
        );

        // Commit path persists state and broadcasts outbox event with exact injected clock ts.
        let committed = uow
            .run(Box::new(|tx, outbox| {
                tx.idempotency_record("scope", "task-uow", "k1", r#"{"ok":1}"#, 1000)?;
                outbox.push(OutboxEvent {
                    task_id: Some("task-uow".into()),
                    run_id: Some("run-9".into()),
                    kind: "workflow_mutated".into(),
                    payload: json!({ "v": 2 }).into(),
                });
                Ok("committed")
            }))
            .await
            .expect("commit uow");
        assert_eq!(committed, "committed");

        let broadcasted = bus.events();
        assert_eq!(broadcasted.len(), 1);
        assert_eq!(broadcasted[0].ts, 1_700_000_123_456);
        assert_eq!(broadcasted[0].task_seq, 1);
        assert_eq!(broadcasted[0].kind, "workflow_mutated");
        assert_eq!(broadcasted[0].run_id.as_deref(), Some("run-9"));

        // Rollback path discards DB writes and broadcasts zero events.
        let err = uow
            .run::<()>(Box::new(|tx, outbox| {
                tx.idempotency_record("scope", "task-uow", "k-rolled-back", r#"{"ok":0}"#, 2000)?;
                outbox.push(OutboxEvent {
                    task_id: Some("task-uow".into()),
                    run_id: None,
                    kind: "should_not_emit".into(),
                    payload: json!({}).into(),
                });
                Err(AppError::infra("ABORT", "abort tx", false))
            }))
            .await
            .expect_err("rollback expected");
        assert!(matches!(err, AppError::Infra { ref code, .. } if code == "ABORT"));
        assert_eq!(bus.events().len(), 1);

        let (idem_count, event_count): (i64, i64) = db
            .read(|conn| {
                let ic: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM workflow_idempotency WHERE idem_key = 'k-rolled-back'",
                    [],
                    |r| r.get(0),
                )?;
                let ec: i64 = conn.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))?;
                Ok((ic, ec))
            })
            .await
            .expect("verify rollback");
        assert_eq!(idem_count, 0);
        assert_eq!(event_count, 1);

        db.close().await;
    }

    #[tokio::test]
    async fn idempotency_lookup_prefers_primary_and_falls_back_to_legacy_graph_versions() {
        let db = Db::open_in_memory().await.expect("open in-memory db");
        db.run(|conn| {
            seed_task(conn, "task-idem", "running", 3);
            Ok(())
        })
        .await
        .expect("seed task");

        let uow = SqliteUnitOfWork::new(db.clone(), RecordingBus::new());

        let (miss, primary_hit, legacy_hit) = uow
            .run(Box::new(|tx, _| {
                let miss = tx.idempotency_lookup("mutate", "task-idem", "missing-key")?;

                // Primary table lookup.
                tx.idempotency_record(
                    "mutate",
                    "task-idem",
                    "primary-key",
                    r#"{"source":"primary"}"#,
                    100,
                )?;
                let primary_hit = tx.idempotency_lookup("mutate", "task-idem", "primary-key")?;

                // Legacy fallback via workflow_graph_versions + task_specs.
                tx.save_graph_spec(
                    "task-idem",
                    r#"{"nodes":[{"id":"n1"}]}"#,
                    Some(r#"{"n1":{"x":10,"y":20}}"#),
                    4,
                    200,
                )?;
                tx.insert_graph_version(GraphVersionInsert {
                    task_id: "task-idem",
                    graph_version: 4,
                    previous_version: 3,
                    spec_json: r#"{"nodes":[{"id":"n1"}]}"#,
                    ops_json: "[]",
                    actor: "user",
                    reason: "legacy",
                    idem_key: Some("legacy-key"),
                    now_ms: 200,
                })?;
                let legacy_hit = tx.idempotency_lookup("mutate", "task-idem", "legacy-key")?;

                Ok((miss, primary_hit, legacy_hit))
            }))
            .await
            .expect("run idempotency lookup test");

        assert_eq!(miss, None);
        assert_eq!(primary_hit.as_deref(), Some(r#"{"source":"primary"}"#));

        let legacy_val: Value =
            serde_json::from_str(&legacy_hit.expect("legacy fallback hit")).expect("parse json");
        assert_eq!(legacy_val["taskId"], "task-idem");
        assert_eq!(legacy_val["graphVersion"], 4);
        assert_eq!(legacy_val["previousVersion"], 3);
        assert_eq!(legacy_val["spec"], json!({ "nodes": [{ "id": "n1" }] }));
        assert_eq!(legacy_val["layout"], json!({ "n1": { "x": 10, "y": 20 } }));
        assert_eq!(legacy_val["rewiredEdges"], json!([]));
        assert_eq!(legacy_val["warnings"], json!([]));

        db.close().await;
    }

    #[tokio::test]
    async fn cancel_open_gates_for_nodes_updates_only_matching_open_workflow_gates() {
        let db = Db::open_in_memory().await.expect("open in-memory db");
        db.run(|conn| {
            seed_task(conn, "task-gates", "waiting_gate", 1);
            seed_gate(
                conn,
                "g-match-fail",
                "task-gates",
                "workflow_node_failed",
                "open",
                r#"{"nodeId":"n1"}"#,
            );
            seed_gate(
                conn,
                "g-match-appr",
                "task-gates",
                "workflow_approval",
                "open",
                r#"{"nodeId":"n2"}"#,
            );
            seed_gate(
                conn,
                "g-other-node",
                "task-gates",
                "workflow_approval",
                "open",
                r#"{"nodeId":"n3"}"#,
            );
            seed_gate(
                conn,
                "g-other-kind",
                "task-gates",
                "command_exec",
                "open",
                r#"{"nodeId":"n1"}"#,
            );
            seed_gate(
                conn,
                "g-already-closed",
                "task-gates",
                "workflow_approval",
                "resolved",
                r#"{"nodeId":"n1"}"#,
            );
            Ok(())
        })
        .await
        .expect("seed gates");

        let uow = SqliteUnitOfWork::new(db.clone(), RecordingBus::new());
        let (empty_res, cancelled) = uow
            .run(Box::new(|tx, _| {
                let empty_res = tx.cancel_open_gates_for_nodes("task-gates", &[], 9999)?;
                let cancelled = tx.cancel_open_gates_for_nodes(
                    "task-gates",
                    &["n1".to_string(), "n2".to_string()],
                    55_000,
                )?;
                Ok((empty_res, cancelled))
            }))
            .await
            .expect("cancel gates");

        assert!(empty_res.is_empty());
        let mut sorted = cancelled;
        sorted.sort();
        assert_eq!(
            sorted,
            vec!["g-match-appr".to_string(), "g-match-fail".to_string()]
        );

        let states: HashMap<String, (String, i64, Option<i64>)> = db
            .read(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT id, status, revision, resolved_at FROM gates WHERE task_id = 'task-gates'",
                )?;
                let rows = stmt.query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?)))
                })?;
                Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
            })
            .await
            .expect("read gate states");

        assert_eq!(
            states["g-match-fail"],
            ("cancelled".into(), 2, Some(55_000))
        );
        assert_eq!(
            states["g-match-appr"],
            ("cancelled".into(), 2, Some(55_000))
        );
        assert_eq!(states["g-other-node"], ("open".into(), 1, None));
        assert_eq!(states["g-other-kind"], ("open".into(), 1, None));
        assert_eq!(states["g-already-closed"], ("resolved".into(), 1, None));

        db.close().await;
    }

    #[tokio::test]
    async fn prune_graph_history_deletes_old_versions_stale_and_excess_removed_nodes() {
        let db = Db::open_in_memory().await.expect("open in-memory db");
        let now_ms = 100 * 24 * 60 * 60 * 1000_i64;
        let thirty_one_days_ago = now_ms - 31 * 24 * 60 * 60 * 1000_i64;

        db.run(move |conn| {
            seed_task(conn, "task-prune", "running", 5);
            for gv in 1..=5_i64 {
                conn.execute(
                    "INSERT INTO workflow_graph_versions(task_id, graph_version, previous_version, spec_json, created_at) VALUES ('task-prune', ?1, ?2, '{}', ?3)",
                    params![gv, gv - 1, now_ms],
                )?;
            }
            // Active node should never be pruned.
            conn.execute(
                "INSERT INTO workflow_nodes(parent_task_id, node_id, title, kind, status, updated_at) VALUES ('task-prune', 'active-node', 'Active', 'agent', 'running', ?1)",
                params![thirty_one_days_ago],
            )?;
            // Stale removed node (> 30 days old) should be pruned.
            conn.execute(
                "INSERT INTO workflow_nodes(parent_task_id, node_id, title, kind, status, updated_at) VALUES ('task-prune', 'stale-removed', 'Stale', 'agent', 'removed', ?1)",
                params![thirty_one_days_ago],
            )?;
            // 105 recent removed nodes -> only newest 100 should survive.
            for i in 0..105_i64 {
                conn.execute(
                    "INSERT INTO workflow_nodes(parent_task_id, node_id, title, kind, status, updated_at) VALUES ('task-prune', ?1, 'Removed', 'agent', 'removed', ?2)",
                    params![format!("recent-removed-{i:03}"), now_ms - 1000 + i],
                )?;
            }
            Ok(())
        })
        .await
        .expect("seed prune data");

        let uow = SqliteUnitOfWork::new(db.clone(), RecordingBus::new());
        uow.run(Box::new(move |tx, _| {
            tx.prune_graph_history("task-prune", 3, now_ms)
        }))
        .await
        .expect("prune graph history");

        let (versions, active_cnt, stale_cnt, removed_cnt): (Vec<i64>, i64, i64, i64) = db
            .read(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT graph_version FROM workflow_graph_versions WHERE task_id = 'task-prune' ORDER BY graph_version ASC",
                )?;
                let versions: Vec<i64> = stmt
                    .query_map([], |r| r.get(0))?
                    .collect::<Result<Vec<_>, _>>()?;
                let active_cnt: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM workflow_nodes WHERE parent_task_id = 'task-prune' AND node_id = 'active-node'",
                    [],
                    |r| r.get(0),
                )?;
                let stale_cnt: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM workflow_nodes WHERE parent_task_id = 'task-prune' AND node_id = 'stale-removed'",
                    [],
                    |r| r.get(0),
                )?;
                let removed_cnt: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM workflow_nodes WHERE parent_task_id = 'task-prune' AND status = 'removed'",
                    [],
                    |r| r.get(0),
                )?;
                Ok((versions, active_cnt, stale_cnt, removed_cnt))
            })
            .await
            .expect("verify prune results");

        assert_eq!(versions, vec![4, 5]);
        assert_eq!(active_cnt, 1);
        assert_eq!(stale_cnt, 0);
        assert_eq!(removed_cnt, 100);

        db.close().await;
    }

    #[tokio::test]
    async fn revive_task_to_ready_and_clear_waiting_gate_transitions() {
        let db = Db::open_in_memory().await.expect("open in-memory db");
        db.run(|conn| {
            seed_task(conn, "t-failed", "failed", 1);
            seed_task(conn, "t-running", "running", 1);
            seed_task(conn, "t-verifying", "verifying", 1);
            seed_task(conn, "t-repairing", "repairing", 1);
            seed_task(conn, "t-wait-open", "waiting_gate", 1);
            seed_task(conn, "t-wait-clear", "waiting_gate", 1);
            seed_gate(
                conn,
                "g-open",
                "t-wait-open",
                "workflow_approval",
                "open",
                "{}",
            );
            seed_gate(
                conn,
                "g-closed",
                "t-wait-clear",
                "workflow_approval",
                "resolved",
                "{}",
            );
            Ok(())
        })
        .await
        .expect("seed tasks");

        let uow = SqliteUnitOfWork::new(db.clone(), RecordingBus::new());
        uow.run(Box::new(|tx, _| {
            for id in ["t-failed", "t-running", "t-verifying", "t-repairing"] {
                tx.revive_task_to_ready(id)?;
            }
            tx.clear_waiting_gate_if_no_open_gates("t-wait-open")?;
            tx.clear_waiting_gate_if_no_open_gates("t-wait-clear")?;
            Ok(())
        }))
        .await
        .expect("run status transitions");

        let statuses: HashMap<String, String> = db
            .read(|conn| {
                let mut stmt = conn.prepare("SELECT id, status FROM tasks")?;
                let rows =
                    stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
                Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
            })
            .await
            .expect("read statuses");

        assert_eq!(statuses["t-failed"], "ready");
        assert_eq!(statuses["t-running"], "running");
        assert_eq!(statuses["t-verifying"], "verifying");
        assert_eq!(statuses["t-repairing"], "repairing");
        assert_eq!(statuses["t-wait-open"], "waiting_gate");
        assert_eq!(statuses["t-wait-clear"], "running");

        db.close().await;
    }

    #[tokio::test]
    async fn sqlite_tx_graph_spec_versions_and_node_rows_round_trip() {
        let db = Db::open_in_memory().await.expect("open in-memory db");
        db.run(|conn| {
            seed_task(conn, "task-rt", "running", 1);
            Ok(())
        })
        .await
        .expect("seed task");

        let uow = SqliteUnitOfWork::new(db.clone(), RecordingBus::new());
        let (header, cur_spec, hist_spec, states) = uow
            .run(Box::new(|tx, _| {
                tx.insert_graph_version(GraphVersionInsert {
                    task_id: "task-rt",
                    graph_version: 1,
                    previous_version: 0,
                    spec_json: r#"{"version":1}"#,
                    ops_json: "[]",
                    actor: "sys",
                    reason: "init",
                    idem_key: None,
                    now_ms: 100,
                })?;
                tx.save_graph_spec("task-rt", r#"{"version":2}"#, Some(r#"{"x":1}"#), 2, 200)?;
                // Saving again with layout_json = None preserves existing layout.
                tx.save_graph_spec("task-rt", r#"{"version":3}"#, None, 3, 300)?;

                tx.write_node_rows(
                    "task-rt",
                    &[NodeRowWrite {
                        node_id: "n1".into(),
                        title: "Step 1".into(),
                        kind: "agent".into(),
                        status: "running".into(),
                        summary: "working".into(),
                        attempt: Some(2),
                        mark_removed: false,
                    }],
                    300,
                )?;

                let header = tx.task_header("task-rt")?;
                let (spec_js, layout_js) = tx.load_spec_and_layout("task-rt")?;
                assert_eq!(spec_js.as_deref(), Some(r#"{"version":3}"#));
                assert_eq!(layout_js.as_deref(), Some(r#"{"x":1}"#));

                let cur_spec = tx.graph_version_spec("task-rt", 3, 3)?;
                let hist_spec = tx.graph_version_spec("task-rt", 1, 3)?;
                let states = tx.runtime_states("task-rt")?;
                Ok((header, cur_spec, hist_spec, states))
            }))
            .await
            .expect("round trip");

        let header = header.expect("task header");
        assert_eq!(header.graph_version, 3);
        let parse = |s: Option<String>| s.map(|s| serde_json::from_str::<Value>(&s).unwrap());
        assert_eq!(parse(cur_spec), Some(json!({ "version": 3 })));
        assert_eq!(parse(hist_spec), Some(json!({ "version": 1 })));
        assert_eq!(states["n1"].status, "running");
        assert_eq!(states["n1"].attempt, 2);
        assert_eq!(states["n1"].summary, "working");

        db.close().await;
    }
}
