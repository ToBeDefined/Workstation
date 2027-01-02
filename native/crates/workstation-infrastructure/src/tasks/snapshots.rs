use super::rows::{
    get_task_conn, get_task_with_graph_version_conn, list_decisions_conn, list_hypotheses_conn,
    list_tasks_conn, list_verifications_conn, list_work_units_conn, recent_runs_conn,
};
use crate::checkpoints::list_checkpoints_conn;
use crate::gates::{list_gates_conn, list_task_open_gates_conn, queued_steer_count_conn};
use crate::outbox::{emit_event_tx, now_ms};
use crate::util::map_repo_anyhow;
use crate::workflows::{
    child_runtime_map_conn, get_workflow_graph_version_conn, get_workflow_spec_conn,
    get_workflow_task_specs_conn, list_child_open_gates_conn, list_mobile_runs_conn, list_wfn_conn,
};
use rusqlite::{TransactionBehavior, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use workstation_application::BoxFuture;
use workstation_domain::{TaskStatus, validate_task_status_transition};
use workstation_protocol::{
    ArchiveFilter, CapsuleInputs, EventEnvelope, MissionSnapshot, OverviewSnapshot,
    WorkflowGraphSnapshot, WorkflowNodesSnapshot,
};

impl super::SqliteTaskRepo {
    pub(super) fn get_overview_snapshot_impl(
        &self,
        limit: i64,
        archive_filter: ArchiveFilter,
    ) -> BoxFuture<'_, OverviewSnapshot> {
        let db = self.db.clone();
        let lim = limit.clamp(1, 200);
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<OverviewSnapshot> {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Deferred)?;
                let tasks = list_tasks_conn(&tx, None, archive_filter, lim, None, None)?;
                let open_gates = list_gates_conn(&tx, Some("open"), None, 500)?;
                let mut cost_known_tasks = std::collections::HashSet::new();
                for t in &tasks {
                    if t.spent_usd > 0.0 {
                        cost_known_tasks.insert(t.id.clone());
                    }
                }
                if let Ok(mut stmt) = tx.prepare(
                    "SELECT DISTINCT task_id FROM events WHERE kind = 'turn_usage' AND task_id IS NOT NULL AND json_extract(payload_json, '$.costKnown') = 1",
                ) && let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0))
                {
                    for tid in rows.flatten() {
                        cost_known_tasks.insert(tid);
                    }
                }
                tx.commit()?;
                Ok(OverviewSnapshot {
                    tasks,
                    open_gates,
                    cost_known_tasks,
                })
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(super) fn get_mission_snapshot_impl(
        &self,
        task_id: &str,
    ) -> BoxFuture<'_, Option<MissionSnapshot>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<Option<MissionSnapshot>> {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Deferred)?;
                let Some(task) = get_task_conn(&tx, &tid)? else {
                    tx.commit()?;
                    return Ok(None);
                };
                let hypotheses = list_hypotheses_conn(&tx, &tid)?;
                let decisions = list_decisions_conn(&tx, &tid)?;
                let work_units = list_work_units_conn(&tx, &tid)?;
                let verifications = list_verifications_conn(&tx, &tid, 20)?;
                let runs = recent_runs_conn(&tx, &tid, 30)?;
                let open_gates = list_task_open_gates_conn(&tx, &tid, 100)?;
                let queued_steer_count = queued_steer_count_conn(&tx, &tid);
                let checkpoints = list_checkpoints_conn(&tx, &tid, 50)?;
                let child_open_gates = list_child_open_gates_conn(&tx, &tid)?;
                let workflow_nodes = list_wfn_conn(&tx, &tid);
                let mobile_runs = list_mobile_runs_conn(&tx, Some(&tid), 20)?;
                let total_tokens: i64 = tx
                    .query_row(
                        "SELECT COALESCE(SUM(tokens), 0) FROM runs WHERE task_id = ?",
                        params![tid],
                        |r| r.get::<_, i64>(0),
                    )
                    .unwrap_or(0);
                let mut cost_known = task.spent_usd > 0.0;
                let mut context_used: Option<i64> = None;
                let mut context_size: Option<i64> = None;
                if !cost_known
                    && let Ok(known_cnt) = tx.query_row(
                        "SELECT COUNT(1) FROM events WHERE task_id = ? AND kind = 'turn_usage' AND json_extract(payload_json, '$.costKnown') = 1",
                        params![tid],
                        |r| r.get::<_, i64>(0),
                    )
                    && known_cnt > 0
                {
                    cost_known = true;
                }
                if let Ok(payload_str) = tx.query_row(
                    "SELECT payload_json FROM events WHERE task_id = ? AND kind = 'turn_usage' ORDER BY seq DESC LIMIT 1",
                    params![tid],
                    |r| r.get::<_, String>(0),
                ) && let Ok(payload) = serde_json::from_str::<Value>(&payload_str)
                {
                    if payload.get("costKnown").and_then(Value::as_bool) == Some(true) {
                        cost_known = true;
                    }
                    context_used = payload.get("contextUsed").and_then(Value::as_i64);
                    context_size = payload.get("contextSize").and_then(Value::as_i64);
                }
                tx.commit()?;
                Ok(Some(MissionSnapshot {
                    task,
                    hypotheses,
                    decisions,
                    work_units,
                    verifications,
                    runs,
                    open_gates,
                    queued_steer_count,
                    checkpoints,
                    child_open_gates,
                    workflow_nodes,
                    mobile_runs,
                    total_tokens,
                    cost_known,
                    context_used,
                    context_size,
                }))
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(super) fn get_workflow_graph_snapshot_impl(
        &self,
        task_id: &str,
    ) -> BoxFuture<'_, Option<WorkflowGraphSnapshot>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(
                move |conn| -> anyhow::Result<Option<WorkflowGraphSnapshot>> {
                    let tx = conn.transaction_with_behavior(TransactionBehavior::Deferred)?;
                    let Some((task, graph_version)) = get_task_with_graph_version_conn(&tx, &tid)?
                    else {
                        tx.commit()?;
                        return Ok(None);
                    };
                    if task.mode != "workflow" {
                        tx.commit()?;
                        return Ok(Some(WorkflowGraphSnapshot {
                            task,
                            graph_version,
                            workflow_spec: None,
                            runtime_nodes: Vec::new(),
                            child_runtime_map: HashMap::new(),
                            raw_layout: json!({}),
                            source_template_id: None,
                            source_template_version: None,
                            has_parent_mobile: false,
                        }));
                    }
                    let specs = get_workflow_task_specs_conn(&tx, &tid)?;
                    let runtime_nodes = list_wfn_conn(&tx, &tid);
                    let child_runtime_map = child_runtime_map_conn(&tx, &tid)?;
                    tx.commit()?;
                    Ok(Some(WorkflowGraphSnapshot {
                        task,
                        graph_version,
                        workflow_spec: specs.workflow_spec,
                        runtime_nodes,
                        child_runtime_map,
                        raw_layout: specs.raw_layout,
                        source_template_id: specs.source_template_id,
                        source_template_version: specs.source_template_version,
                        has_parent_mobile: specs.has_parent_mobile,
                    }))
                },
            )
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(super) fn get_workflow_nodes_snapshot_impl(
        &self,
        task_id: &str,
    ) -> BoxFuture<'_, WorkflowNodesSnapshot> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<WorkflowNodesSnapshot> {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Deferred)?;
                let graph_version = get_workflow_graph_version_conn(&tx, &tid)?;
                let nodes = list_wfn_conn(&tx, &tid);
                let spec = get_workflow_spec_conn(&tx, &tid)?;
                tx.commit()?;
                Ok(WorkflowNodesSnapshot {
                    nodes,
                    spec,
                    graph_version,
                })
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(super) fn get_capsule_inputs_impl(&self, task_id: &str) -> BoxFuture<'_, CapsuleInputs> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<CapsuleInputs> {
                let tx = conn.transaction_with_behavior(TransactionBehavior::Deferred)?;
                let hypotheses = list_hypotheses_conn(&tx, &tid)?;
                let decisions = list_decisions_conn(&tx, &tid)?;
                let work_units = list_work_units_conn(&tx, &tid)?;
                let verifications = list_verifications_conn(&tx, &tid, 10)?;
                let runs = recent_runs_conn(&tx, &tid, 12)?;
                let event_count: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM (SELECT 1 FROM events WHERE task_id=?1 AND seq > 0 ORDER BY seq ASC LIMIT 500)",
                    params![tid],
                    |r| r.get(0),
                )?;
                tx.commit()?;
                Ok(CapsuleInputs {
                    hypotheses,
                    decisions,
                    work_units,
                    verifications,
                    runs,
                    event_count,
                })
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(super) fn recover_after_restart_tx_impl(
        &self,
    ) -> BoxFuture<'_, Vec<(String, String, bool)>> {
        type RestartRecoveryOutcome = (Vec<(String, String, bool)>, Vec<EventEnvelope>);
        let db = self.db.clone();
        let bus = self.uow.bus.clone();
        Box::pin(async move {
            let now = now_ms();
            let (interrupted, evs) = db
                .run(move |conn| -> anyhow::Result<RestartRecoveryOutcome> {
                        let tx = conn.transaction()?;
                        tx.execute(
                            "UPDATE pool_slots SET state='idle', holder_task_id=NULL, lease_expires_at=NULL WHERE state IN ('leased','releasing')",
                            [],
                        )?;
                        tx.execute("DELETE FROM writer_leases", [])?;
                        tx.execute(
                            "UPDATE device_leases SET state='idle', holder_task_id=NULL, lease_expires_at=NULL WHERE state='leased'",
                            [],
                        )?;

                        let mut evs = Vec::new();
                        let orphan_driver_gates: Vec<String> = {
                            let mut stmt = tx.prepare(
                                "SELECT id FROM gates WHERE status='open' AND kind IN ('permission','input_request','select_request')",
                            )?;
                            let rs = stmt.query_map([], |r| r.get::<_, String>(0))?;
                            rs.flatten().collect()
                        };
                        for gid in orphan_driver_gates {
                            let changed = tx.execute(
                                "UPDATE gates SET status='cancelled', revision=revision+1, resolved_at=? WHERE id=? AND status='open'",
                                params![now, gid],
                            )?;
                            if changed > 0
                                && let Ok(ev) = emit_event_tx(
                                    &tx,
                                    None,
                                    None,
                                    "gate_cancelled",
                                    json!({ "gateId": gid, "reason": "server_restart_orphan_dialog" }),
                                )
                            {
                                evs.push(ev);
                            }
                        }

                        let _ = tx.execute(
                            "UPDATE workflow_nodes SET status='pending', summary='服务重启：中断节点已重置为待执行（已完成节点保留）', updated_at=? WHERE status='running'",
                            params![now],
                        )?;

                        let candidates: Vec<(String, String, String)> = {
                            let mut stmt = tx.prepare(
                                "SELECT id, mode, status FROM tasks WHERE status IN ('running','verifying','repairing','queued_lease') \
                                 OR (status='waiting_gate' AND id NOT IN (SELECT task_id FROM gates WHERE status='open' AND task_id IS NOT NULL))",
                            )?;
                            let rs = stmt.query_map([], |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, String>(1)?,
                                    r.get::<_, String>(2)?,
                                ))
                            })?;
                            rs.flatten().collect()
                        };
                        let mut interrupted = Vec::new();
                        for (tid, mode, old_st) in candidates {
                            let from =
                                TaskStatus::parse(&old_st).map_err(anyhow::Error::new)?;
                            validate_task_status_transition(from, TaskStatus::Paused)
                                .map_err(anyhow::Error::new)?;
                            tx.execute(
                                "UPDATE tasks SET status=?1, active_run_id=NULL, updated_at=?2 WHERE id=?3",
                                params![TaskStatus::Paused.as_str(), now, tid],
                            )?;
                            if let Ok(ev) = emit_event_tx(
                                &tx,
                                Some(&tid),
                                None,
                                "task_interrupted",
                                json!({ "reason": "server_restart", "previousStatus": old_st, "mode": mode }),
                            ) {
                                evs.push(ev);
                            }
                            let open_cnt: i64 = tx
                                .query_row(
                                    "SELECT COUNT(*) FROM gates WHERE task_id=? AND status='open'",
                                    params![tid],
                                    |r| r.get(0),
                                )
                                .unwrap_or(0);
                            interrupted.push((tid, mode, open_cnt == 0));
                        }
                        tx.commit()?;
                        Ok((interrupted, evs))
                    },
                )
                .await
                .map_err(map_repo_anyhow)?;
            for ev in &evs {
                bus.broadcast(ev);
            }
            Ok(interrupted)
        })
    }
}
