use super::super::rows::{list_verifications_conn, recent_runs_conn};
use super::FinishRunArgs;
use crate::outbox::{emit_event_tx, now_ms};
use crate::util::map_repo_anyhow;
use rusqlite::params;
use serde_json::Value;
use workstation_application::BoxFuture;
use workstation_domain::model::truncate_chars;
use workstation_protocol::{EventEnvelope, RunRecord, VerificationRecord};

impl super::super::SqliteTaskRepo {
    pub(in crate::tasks) fn insert_run_impl(
        &self,
        id: &str,
        task_id: &str,
        attempt: i64,
        kind: &str,
        status: &str,
    ) -> BoxFuture<'_, RunRecord> {
        let db = self.db.clone();
        let id = id.to_string();
        let tid = task_id.to_string();
        let k = kind.to_string();
        let st = status.to_string();
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<RunRecord> {
                let now = now_ms();
                conn.execute(
                    "INSERT INTO runs(id, task_id, attempt, kind, status, started_at) VALUES (?,?,?,?,?,?)",
                    params![id, tid, attempt, k, st, now],
                )?;
                Ok(RunRecord {
                    id,
                    task_id: tid,
                    attempt,
                    kind: k,
                    status: st,
                    started_at: now,
                    ended_at: None,
                    exit_code: None,
                    failure_sig: String::new(),
                    verify_status: None,
                    tree_hash: String::new(),
                    cost_usd: 0.0,
                    tokens: 0,
                    summary: String::new(),
                    verification: None,
                })
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(in crate::tasks) fn finish_run_impl(&self, args: FinishRunArgs<'_>) -> BoxFuture<'_, ()> {
        let FinishRunArgs {
            run_id,
            status,
            exit_code,
            summary,
            tree_hash,
            failure_sig,
            verify_status,
            cost_usd,
            tokens,
        } = args;
        let db = self.db.clone();
        let rid = run_id.to_string();
        let st = status.to_string();
        let sm = truncate_chars(summary, 4096);
        let th = tree_hash.to_string();
        let fs = failure_sig.to_string();
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<()> {
                conn.execute(
                    "UPDATE runs SET status=?, ended_at=?, exit_code=?, summary=?, tree_hash=?, failure_sig=?, verify_status=?, cost_usd=?, tokens=? WHERE id=?",
                    params![
                        st,
                        now_ms(),
                        exit_code,
                        sm,
                        th,
                        fs,
                        verify_status,
                        cost_usd,
                        tokens.max(0),
                        rid
                    ],
                )?;
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(in crate::tasks) fn task_total_tokens_impl(&self, task_id: &str) -> BoxFuture<'_, i64> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<i64> {
                Ok(conn.query_row(
                    "SELECT COALESCE(SUM(tokens), 0) FROM runs WHERE task_id = ?",
                    params![tid],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    pub(in crate::tasks) fn recent_runs_impl(
        &self,
        task_id: &str,
        limit: i64,
    ) -> BoxFuture<'_, Vec<RunRecord>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        let lim = limit.clamp(1, 100);
        Box::pin(async move {
            db.read(move |conn| Ok(recent_runs_conn(conn, &tid, lim)?))
                .await
                .map_err(map_repo_anyhow)
        })
    }

    pub(in crate::tasks) fn save_verification_impl(
        &self,
        v: VerificationRecord,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let bus = self.uow.bus.clone();
        Box::pin(async move {
            let ev_tx = db
                .run(move |conn| -> anyhow::Result<EventEnvelope> {
                    let tx = conn.transaction()?;
                    tx.execute(
                        "INSERT INTO verifications(id,task_id,run_id,attempt,status,commands_json,tree_hash,baseline_tree_hash,protected_violations_json,log_digest_json,log_artifact_id,created_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)",
                        params![
                            v.id,
                            v.task_id,
                            v.run_id,
                            v.attempt,
                            v.status,
                            serde_json::to_string(&v.commands)?,
                            v.tree_hash,
                            v.baseline_tree_hash,
                            serde_json::to_string(&v.protected_violations)?,
                            serde_json::to_string(&v.log_digest)?,
                            v.log_artifact_id,
                            v.created_at
                        ],
                    )?;
                    let ev_tx = emit_event_tx(
                        &tx,
                        Some(&v.task_id),
                        v.run_id.as_deref(),
                        "verification_completed",
                        serde_json::to_value(&v).unwrap_or(Value::Null),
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

    pub(in crate::tasks) fn list_verifications_impl(
        &self,
        task_id: &str,
        limit: i64,
    ) -> BoxFuture<'_, Vec<VerificationRecord>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        let lim = limit.clamp(1, 100);
        Box::pin(async move {
            db.read(move |conn| Ok(list_verifications_conn(conn, &tid, lim)?))
                .await
                .map_err(map_repo_anyhow)
        })
    }
}
