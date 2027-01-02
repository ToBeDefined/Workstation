mod context;
use crate::db::Db;
use crate::outbox::{emit_event_tx, now_ms};
use crate::util::{action_digest, map_repo_anyhow, new_id};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;
use workstation_application::{BoxFuture, EventBroadcaster, GateRepository};
use workstation_domain::model::truncate_chars;
use workstation_protocol::{
    CreateGateInput, EventEnvelope, GateRecord, GateResolveRequest, PromptAttachment,
    QueuedSteerItem,
};

mod rows;
mod transitions;
pub use rows::*;

pub struct SqliteGateRepo {
    pub db: Db,
    pub bus: Arc<dyn EventBroadcaster>,
}

impl SqliteGateRepo {
    pub fn new(db: Db, bus: Arc<dyn EventBroadcaster>) -> Arc<Self> {
        Arc::new(Self { db, bus })
    }
}

impl GateRepository for SqliteGateRepo {
    fn create_gate(&self, input: CreateGateInput) -> BoxFuture<'_, (GateRecord, bool, bool)> {
        self.create(input)
    }

    fn resolve_gate_with_transition(
        &self,
        req: GateResolveRequest,
    ) -> BoxFuture<'_, (GateRecord, bool)> {
        self.resolve(req)
    }

    fn cancel_gate_from_driver(&self, gate_id: &str) -> BoxFuture<'_, Option<GateRecord>> {
        self.cancel_from_driver(gate_id)
    }

    fn get_gate_note(&self, gate_id: &str) -> BoxFuture<'_, Option<String>> {
        let db = self.db.clone();
        let gid = gate_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<Option<String>> {
                Ok(conn
                    .query_row(
                        "SELECT note FROM gate_notes WHERE gate_id=?",
                        params![gid],
                        |r| r.get(0),
                    )
                    .optional()?)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn get_gate(&self, gate_id: &str) -> BoxFuture<'_, Option<GateRecord>> {
        let db = self.db.clone();
        let gid = gate_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<Option<GateRecord>> {
                Ok(conn
                    .query_row(
                        &format!("SELECT {} FROM gates WHERE id = ?", GATE_COLS),
                        params![gid],
                        gate_from_row,
                    )
                    .optional()?)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn get_gate_context(
        &self,
        gate_id: &str,
    ) -> BoxFuture<'_, workstation_application::ports::GateContext> {
        let db = self.db.clone();
        let gid = gate_id.to_string();
        Box::pin(async move {
            let s = db
                .read(move |conn| -> anyhow::Result<String> {
                    Ok(conn
                        .query_row(
                            "SELECT context_json FROM gates WHERE id=?",
                            params![gid],
                            |r| r.get(0),
                        )
                        .unwrap_or_else(|_| "{}".into()))
                })
                .await
                .map_err(map_repo_anyhow)?;
            Ok(context::decode(&s))
        })
    }

    fn list_gates(
        &self,
        status: Option<String>,
        task_id: Option<String>,
        limit: i64,
    ) -> BoxFuture<'_, Vec<GateRecord>> {
        let db = self.db.clone();
        let lim = limit.clamp(1, 500);
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<Vec<GateRecord>> {
                Ok(list_gates_conn(
                    conn,
                    status.as_deref(),
                    task_id.as_deref(),
                    lim,
                )?)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn enqueue_steer_with_attachments(
        &self,
        task_id: &str,
        text: &str,
        mode: &str,
        attachments: Vec<PromptAttachment>,
    ) -> BoxFuture<'_, String> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        let tx_text = truncate_chars(text, 32768);
        let m = mode.to_string();
        let att_json = serde_json::to_string(&attachments).unwrap_or_else(|_| "[]".to_string());
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<String> {
                let id = new_id("st");
                conn.execute(
                    "INSERT INTO steer_items(id,task_id,text,mode,status,created_at,attachments_json) VALUES (?,?,?,?, 'queued', ?, ?)",
                    params![id, tid, tx_text, m, now_ms(), att_json],
                )?;
                Ok(id)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn drain_queued_steer_items(
        &self,
        task_id: &str,
        limit: i64,
    ) -> BoxFuture<'_, Vec<QueuedSteerItem>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<Vec<QueuedSteerItem>> {
                let tx = conn.transaction()?;
                let mut items = Vec::new();
                {
                    let mut stmt = tx.prepare(
                        "SELECT id,text,attachments_json FROM steer_items WHERE task_id=? AND status='queued' ORDER BY created_at ASC, rowid ASC LIMIT ?",
                    )?;
                    let rows = stmt.query_map(params![tid, limit], |r| {
                        let id: String = r.get(0)?;
                        let text: String = r.get(1)?;
                        let att_json: String =
                            r.get::<_, Option<String>>(2)?.unwrap_or_else(|| "[]".into());
                        let attachments: Vec<PromptAttachment> =
                            serde_json::from_str(&att_json).unwrap_or_default();
                        Ok(QueuedSteerItem {
                            id,
                            text,
                            attachments,
                        })
                    })?;
                    for r in rows {
                        items.push(r?);
                    }
                }
                for item in &items {
                    tx.execute(
                        "UPDATE steer_items SET status='consumed', consumed_at=? WHERE id=?",
                        params![now_ms(), item.id],
                    )?;
                }
                tx.commit()?;
                Ok(items)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn peek_queued_steer_items(
        &self,
        task_id: &str,
        limit: i64,
    ) -> BoxFuture<'_, Vec<QueuedSteerItem>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<Vec<QueuedSteerItem>> {
                let mut stmt = conn.prepare(
                    "SELECT id,text,attachments_json FROM steer_items WHERE task_id=?1 AND status='queued' ORDER BY created_at ASC, rowid ASC LIMIT ?2",
                )?;
                let rows = stmt.query_map(params![tid, limit.clamp(1, 200)], |r| {
                    let id: String = r.get(0)?;
                    let text: String = r.get(1)?;
                    let att_json: String =
                        r.get::<_, Option<String>>(2)?.unwrap_or_else(|| "[]".into());
                    let attachments: Vec<PromptAttachment> =
                        serde_json::from_str(&att_json).unwrap_or_default();
                    Ok(QueuedSteerItem {
                        id,
                        text,
                        attachments,
                    })
                })?;
                let mut out = Vec::new();
                for r in rows {
                    out.push(r?);
                }
                Ok(out)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn consume_steer_ids(&self, ids: Vec<String>) -> BoxFuture<'_, usize> {
        let db = self.db.clone();
        Box::pin(async move {
            if ids.is_empty() {
                return Ok(0);
            }
            db.run(move |conn| -> anyhow::Result<usize> {
                let now = now_ms();
                let mut n = 0usize;
                for id in &ids {
                    n += conn.execute(
                        "UPDATE steer_items SET status='consumed', consumed_at=?1 WHERE id=?2 AND status='queued'",
                        params![now, id],
                    )?;
                }
                Ok(n)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn mark_gates_consumed(&self, ids: Vec<String>) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        Box::pin(async move {
            if ids.is_empty() {
                return Ok(());
            }
            db.run(move |conn| -> anyhow::Result<()> {
                let now = now_ms();
                for id in &ids {
                    conn.execute(
                        "UPDATE gates SET consumed_at=?1 WHERE id=?2 AND consumed_at IS NULL",
                        params![now, id],
                    )?;
                }
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn list_unconsumed_resolved_gates(
        &self,
        task_id: &str,
        kinds: Vec<String>,
    ) -> BoxFuture<'_, Vec<(GateRecord, Value)>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            if kinds.is_empty() {
                return Ok(Vec::new());
            }
            db.read(move |conn| -> anyhow::Result<Vec<(GateRecord, Value)>> {
                let placeholders: Vec<String> =
                    (1..=kinds.len()).map(|i| format!("?{}", i + 1)).collect();
                let sql = format!(
                    "SELECT id, task_id, kind, status, title, summary, risk_class, action_digest, choices_json, recommended, revision, choice, created_at, resolved_at, context_json \
                     FROM gates WHERE task_id=?1 AND status='resolved' AND consumed_at IS NULL AND kind IN ({}) ORDER BY resolved_at ASC, created_at ASC, rowid ASC LIMIT 100",
                    placeholders.join(",")
                );
                let mut binds: Vec<Box<dyn rusqlite::ToSql>> = Vec::with_capacity(kinds.len() + 1);
                binds.push(Box::new(tid));
                for k in &kinds {
                    binds.push(Box::new(k.clone()));
                }
                let refs: Vec<&dyn rusqlite::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
                let mut stmt = conn.prepare(&sql)?;
                let rows = stmt.query_map(refs.as_slice(), |r| {
                    let kind: String = r.get(2)?;
                    let cj: String = r.get(8)?;
                    let cx: String = r.get(14)?;
                    let (is_secret, prefill, multiline) = extract_input_gate_metadata(&kind, &cx);
                    Ok((
                        GateRecord {
                            id: r.get(0)?,
                            task_id: r.get(1)?,
                            kind,
                            status: r.get(3)?,
                            title: r.get(4)?,
                            summary: r.get(5)?,
                            risk_class: r.get(6)?,
                            action_digest: r.get(7)?,
                            choices: serde_json::from_str(&cj).unwrap_or_default(),
                            recommended: r.get(9)?,
                            revision: r.get(10)?,
                            choice: r.get(11)?,
                            created_at: r.get(12)?,
                            resolved_at: r.get(13)?,
                            is_secret,
                            prefill,
                            multiline,
                        },
                        serde_json::from_str::<Value>(&cx).unwrap_or_else(|_| json!({})),
                    ))
                })?;
                let mut out = Vec::new();
                for r in rows {
                    out.push(r?);
                }
                Ok(out)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn open_workflow_gate_node_ids(&self, task_id: &str) -> BoxFuture<'_, HashSet<String>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<HashSet<String>> {
                let mut stmt = conn.prepare(
                    "SELECT DISTINCT json_extract(context_json, '$.nodeId') FROM gates WHERE task_id=?1 AND status='open' AND kind IN ('workflow_node_failed','workflow_approval')",
                )?;
                let rows = stmt.query_map(params![tid], |r| r.get::<_, Option<String>>(0))?;
                let mut out = HashSet::new();
                for r in rows.flatten().flatten() {
                    out.insert(r);
                }
                Ok(out)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn has_open_gates(&self, task_id: &str) -> BoxFuture<'_, bool> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<bool> {
                Ok(conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM gates WHERE task_id=?1 AND status='open')",
                    params![tid],
                    |r| r.get::<_, i64>(0),
                )? != 0)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn last_workflow_budget_gate_base(&self, task_id: &str) -> BoxFuture<'_, Option<f64>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<Option<f64>> {
                let cx: Option<String> = conn
                    .query_row(
                        "SELECT context_json FROM gates WHERE task_id=?1 AND kind='budget' AND json_extract(context_json, '$.workflowBudget')=1 ORDER BY created_at DESC, rowid DESC LIMIT 1",
                        params![tid],
                        |r| r.get(0),
                    )
                    .optional()?;
                Ok(cx
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .and_then(|v| v.get("budgetBase").and_then(Value::as_f64)))
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn cancel_open_workflow_gates(&self, task_id: &str, reason: &str) -> BoxFuture<'_, usize> {
        let db = self.db.clone();
        let bus = self.bus.clone();
        let tid = task_id.to_string();
        let rsn = truncate_chars(reason, 300);
        Box::pin(async move {
            let (count, evs) = db
                .run(move |conn| -> anyhow::Result<(usize, Vec<EventEnvelope>)> {
                    let tx = conn.transaction()?;
                    let ids: Vec<String> = {
                        let mut stmt = tx.prepare(
                            "SELECT id FROM gates WHERE task_id=?1 AND status='open' AND kind IN ('workflow_node_failed','workflow_approval','budget')",
                        )?;
                        let rs = stmt.query_map(params![tid], |r| r.get::<_, String>(0))?;
                        rs.collect::<rusqlite::Result<Vec<_>>>()?
                    };
                    let now = now_ms();
                    let mut evs = Vec::new();
                    for gid in &ids {
                        let changed = tx.execute(
                            "UPDATE gates SET status='cancelled', revision=revision+1, resolved_at=?1 WHERE id=?2 AND status='open'",
                            params![now, gid],
                        )?;
                        if changed > 0 {
                            let ev = emit_event_tx(
                                &tx,
                                Some(&tid),
                                None,
                                "gate_cancelled",
                                json!({ "gateId": gid, "reason": rsn }),
                            )?;
                            evs.push(ev);
                        }
                    }
                    tx.commit()?;
                    Ok((ids.len(), evs))
                })
                .await
                .map_err(map_repo_anyhow)?;
            for ev in &evs {
                bus.broadcast(ev);
            }
            Ok(count)
        })
    }

    fn queued_steer_count(&self, task_id: &str) -> BoxFuture<'_, i64> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<i64> { Ok(queued_steer_count_conn(conn, &tid)) })
                .await
                .map_err(map_repo_anyhow)
        })
    }
}
