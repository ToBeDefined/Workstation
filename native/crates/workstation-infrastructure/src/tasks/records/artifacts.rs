use super::super::rows::{
    list_decisions_conn, list_hypotheses_conn, list_work_units_conn, set_task_driver_kind_conn,
};
use super::SaveCapsuleArgs;
use crate::outbox::{emit_event_tx, now_ms};
use crate::util::{map_repo_anyhow, new_id};
use rusqlite::params;
use serde_json::json;
use workstation_application::BoxFuture;
use workstation_domain::model::truncate_chars;
use workstation_protocol::{DecisionRecord, EventEnvelope, HypothesisRecord, WorkUnitRecord};

impl super::super::SqliteTaskRepo {
    pub(in crate::tasks) fn upsert_hypothesis_impl(
        &self,
        task_id: &str,
        id: &str,
        statement: &str,
        status: &str,
        evidence: &str,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let bus = self.uow.bus.clone();
        let tid = task_id.to_string();
        let hid = id.to_string();
        let st = truncate_chars(statement, 2048);
        let sta = status.to_string();
        let ev_str = truncate_chars(evidence, 8192);
        Box::pin(async move {
            let ev_tx = db
                .run(move |conn| -> anyhow::Result<EventEnvelope> {
                    let tx = conn.transaction()?;
                    let now = now_ms();
                    tx.execute(
                        "INSERT INTO hypotheses(id,task_id,statement,status,evidence,created_at,updated_at) VALUES (?,?,?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET status=excluded.status, evidence=excluded.evidence, updated_at=excluded.updated_at",
                        params![hid, tid, st, sta, ev_str, now, now],
                    )?;
                    tx.execute(
                        "DELETE FROM hypotheses WHERE task_id=? AND id NOT IN (SELECT id FROM hypotheses WHERE task_id=? ORDER BY updated_at DESC LIMIT 200)",
                        params![tid, tid],
                    )?;
                    let ev_tx = emit_event_tx(
                        &tx,
                        Some(&tid),
                        None,
                        "hypothesis_recorded",
                        json!({ "id": hid, "statement": st, "status": sta, "evidence": ev_str }),
                    )?;
                    tx.commit()?;
                    Ok(ev_tx)
                })
                .await
                .map_err(map_repo_anyhow)?;
            bus.broadcast(&ev_tx);
            Ok(())
        })
    }

    pub(in crate::tasks) fn add_decision_impl(
        &self,
        task_id: &str,
        title: &str,
        rationale: &str,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        let t = truncate_chars(title, 512);
        let r = truncate_chars(rationale, 4096);
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<()> {
                let id = new_id("dec");
                conn.execute(
                    "INSERT INTO decisions(id,task_id,title,rationale,created_at) VALUES (?,?,?,?,?)",
                    params![id, tid, t, r, now_ms()],
                )?;
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(in crate::tasks) fn upsert_work_unit_impl(
        &self,
        task_id: &str,
        id: &str,
        title: &str,
        status: &str,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        let wid = id.to_string();
        let t = truncate_chars(title, 512);
        let st = status.to_string();
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<()> {
                conn.execute(
                    "INSERT INTO work_units(id,task_id,title,status,updated_at) VALUES (?,?,?,?,?) ON CONFLICT(id) DO UPDATE SET title=excluded.title, status=excluded.status, updated_at=excluded.updated_at",
                    params![wid, tid, t, st, now_ms()],
                )?;
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(in crate::tasks) fn upsert_work_units_batch_impl(
        &self,
        task_id: &str,
        units: Vec<(String, String, String)>,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            if units.is_empty() {
                return Ok(());
            }
            db.run(move |conn| -> anyhow::Result<()> {
                let tx = conn.transaction()?;
                let now = now_ms();
                {
                    let mut stmt = tx.prepare_cached(
                        "INSERT INTO work_units(id,task_id,title,status,updated_at) VALUES (?,?,?,?,?) \
                         ON CONFLICT(id) DO UPDATE SET title=excluded.title, status=excluded.status, updated_at=excluded.updated_at",
                    )?;
                    for (wid, title, st) in units {
                        let t = truncate_chars(&title, 512);
                        stmt.execute(params![wid, tid, t, st, now])?;
                    }
                }
                tx.commit()?;
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(in crate::tasks) fn list_hypotheses_impl(
        &self,
        task_id: &str,
    ) -> BoxFuture<'_, Vec<HypothesisRecord>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| Ok(list_hypotheses_conn(conn, &tid)?))
                .await
                .map_err(map_repo_anyhow)
        })
    }

    pub(in crate::tasks) fn list_decisions_impl(
        &self,
        task_id: &str,
    ) -> BoxFuture<'_, Vec<DecisionRecord>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| Ok(list_decisions_conn(conn, &tid)?))
                .await
                .map_err(map_repo_anyhow)
        })
    }

    pub(in crate::tasks) fn list_work_units_impl(
        &self,
        task_id: &str,
    ) -> BoxFuture<'_, Vec<WorkUnitRecord>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| Ok(list_work_units_conn(conn, &tid)?))
                .await
                .map_err(map_repo_anyhow)
        })
    }

    pub(in crate::tasks) fn save_capsule_impl(
        &self,
        args: SaveCapsuleArgs<'_>,
    ) -> BoxFuture<'_, String> {
        let SaveCapsuleArgs {
            task_id,
            from_driver,
            to_driver,
            summary_md,
            est_tokens,
            omitted,
            capsule,
        } = args;
        let db = self.db.clone();
        let tid = task_id.to_string();
        let fd = from_driver.to_string();
        let td = to_driver.to_string();
        let sm = summary_md.to_string();
        let cj = serde_json::to_string(&capsule).unwrap_or_else(|_| "{}".into());
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<String> {
                let id = new_id("cap");
                conn.execute(
                    "INSERT INTO capsules(id,task_id,from_driver,to_driver,summary_md,estimated_tokens,omitted_count,capsule_json,created_at) VALUES (?,?,?,?,?,?,?,?,?)",
                    params![id, tid, fd, td, sm, est_tokens, omitted, cj, now_ms()],
                )?;
                Ok(id)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(in crate::tasks) fn set_task_driver_kind_impl(
        &self,
        task_id: &str,
        driver_kind: &str,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        let dk = driver_kind.to_string();
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<()> {
                set_task_driver_kind_conn(conn, &tid, &dk)?;
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
}
