use super::SqliteWorkflowRepo;
use crate::outbox::now_ms;
use crate::util::map_repo_anyhow;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use workstation_application::BoxFuture;
use workstation_domain::MobileVerifySpec;
use workstation_domain::model::truncate_chars;

impl SqliteWorkflowRepo {
    pub(super) fn set_task_mobile_spec_impl(
        &self,
        task_id: &str,
        spec_json: &str,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        let js = truncate_chars(spec_json, 128 * 1024);
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<()> {
                conn.execute(
                    "INSERT INTO task_specs(task_id, mobile_spec_json, updated_at) VALUES(?1,?2,?3) ON CONFLICT(task_id) DO UPDATE SET mobile_spec_json=excluded.mobile_spec_json, updated_at=excluded.updated_at",
                    params![tid, js, now_ms()],
                )?;
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
    pub(super) fn get_task_mobile_spec_impl(
        &self,
        task_id: &str,
    ) -> BoxFuture<'_, Option<MobileVerifySpec>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            let row: Option<String> = db
                .read(move |conn| -> anyhow::Result<Option<String>> {
                    Ok(conn
                        .query_row(
                            "SELECT mobile_spec_json FROM task_specs WHERE task_id=?1",
                            params![tid],
                            |r| r.get(0),
                        )
                        .optional()?)
                })
                .await
                .map_err(map_repo_anyhow)?;
            Ok(row.and_then(|s| serde_json::from_str(&s).ok()))
        })
    }
    pub(super) fn set_task_workflow_spec_impl(
        &self,
        task_id: &str,
        spec_json: &str,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        let js = truncate_chars(spec_json, 256 * 1024);
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<()> {
                conn.execute(
                    "INSERT INTO task_specs(task_id, workflow_spec_json, updated_at) VALUES(?1,?2,?3) ON CONFLICT(task_id) DO UPDATE SET workflow_spec_json=excluded.workflow_spec_json, updated_at=excluded.updated_at",
                    params![tid, js, now_ms()],
                )?;
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
    pub(super) fn get_workflow_spec_impl(&self, task_id: &str) -> BoxFuture<'_, Option<Value>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            let row: Option<String> = db
                .read(move |conn| -> anyhow::Result<Option<String>> {
                    Ok(conn
                        .query_row(
                            "SELECT workflow_spec_json FROM task_specs WHERE task_id=?1",
                            params![tid],
                            |r| r.get(0),
                        )
                        .optional()?)
                })
                .await
                .map_err(map_repo_anyhow)?;
            Ok(row.and_then(|s| serde_json::from_str(&s).ok()))
        })
    }
    pub(super) fn save_workflow_layout_impl(
        &self,
        task_id: &str,
        layout: Value,
    ) -> BoxFuture<'_, i64> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        let js = truncate_chars(&layout.to_string(), 256 * 1024);
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<i64> {
                let now = now_ms();
                conn.execute(
                    "INSERT INTO task_specs(task_id, layout_json, updated_at) VALUES(?1,?2,?3) ON CONFLICT(task_id) DO UPDATE SET layout_json=excluded.layout_json, updated_at=excluded.updated_at",
                    params![tid, js, now],
                )?;
                Ok(now)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
    pub(super) fn get_workflow_layout_and_origin_impl(
        &self,
        task_id: &str,
    ) -> BoxFuture<'_, (Value, Option<String>, Option<i64>)> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(
                move |conn| -> anyhow::Result<(Value, Option<String>, Option<i64>)> {
                    let row: Option<(Option<String>, Option<String>, Option<i64>)> = conn
                        .query_row(
                            "SELECT layout_json, source_template_id, source_template_version FROM task_specs WHERE task_id=?1",
                            params![tid],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .optional()?;
                    Ok(match row {
                        Some((lj, sid, sver)) => (
                            lj.and_then(|s| serde_json::from_str(&s).ok())
                                .unwrap_or_else(|| json!({})),
                            sid,
                            sver,
                        ),
                        None => (json!({}), None, None),
                    })
                },
            )
            .await
            .map_err(map_repo_anyhow)
        })
    }
    pub(super) fn set_task_workflow_origin_and_layout_impl(
        &self,
        task_id: &str,
        template_id: Option<String>,
        template_version: Option<i64>,
        layout: Option<Value>,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        let sid = template_id.map(|s| truncate_chars(&s, 80));
        let lj = layout.map(|l| truncate_chars(&l.to_string(), 256 * 1024));
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<()> {
                let now = now_ms();
                conn.execute(
                    "INSERT INTO task_specs(task_id, source_template_id, source_template_version, layout_json, updated_at) VALUES(?1,?2,?3,COALESCE(?4,'{}'),?5) \
                     ON CONFLICT(task_id) DO UPDATE SET source_template_id=excluded.source_template_id, source_template_version=excluded.source_template_version, layout_json=CASE WHEN ?4 IS NOT NULL THEN excluded.layout_json ELSE task_specs.layout_json END, updated_at=excluded.updated_at",
                    params![tid, sid, template_version, lj, now],
                )?;
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
}
