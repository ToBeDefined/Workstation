use super::{
    SqliteTemplateRepo, canonical_template_spec, escape_like, read_template_detail_conn,
    read_versions_meta_conn,
};
use crate::outbox::now_ms;
use crate::util::map_repo_anyhow;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use workstation_application::workflow_policy::complete_layout;
use workstation_application::{AppError, BoxFuture, TemplateRepository};
use workstation_domain::model::truncate_chars;
use workstation_domain::{WorkflowSpec, validate_dag};
use workstation_protocol::{
    GraphVersionEntry, TemplateSeedOwned, WorkflowArchiveTemplateResponse, WorkflowHistoryEntry,
    WorkflowHistoryResponse, WorkflowTemplateDetailResponse, WorkflowTemplateListResponse,
    WorkflowTemplateSummary, WorkflowTemplateVersionListResponse, WorkflowTemplateVersionResponse,
};

impl TemplateRepository for SqliteTemplateRepo {
    fn seed_builtin_templates(&self, seeds: Vec<TemplateSeedOwned>) -> BoxFuture<'_, usize> {
        let db = self.db.clone();
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<usize> {
                let tx = conn.transaction()?;
                let mut inserted = 0usize;
                let base_now = now_ms();
                for (s_idx, s) in seeds.iter().enumerate() {
                    let exists: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM workflow_templates WHERE id=?1)",
                        params![s.id],
                        |r| r.get::<_, i64>(0),
                    )? != 0;
                    if exists {
                        continue;
                    }
                    let spec = canonical_template_spec(s.spec.clone());
                    validate_dag(&spec)
                        .map_err(|e| anyhow::anyhow!("内置模板 {} 拓扑非法: {}", s.id, e))?;
                    let spec_js = serde_json::to_string(&spec)?;
                    let layout = complete_layout(None, &spec);
                    let layout_js = layout.to_string();
                    let tags_js = serde_json::to_string(&s.tags)?;
                    let now = base_now + (seeds.len() as i64 - s_idx as i64);
                    tx.execute(
                        "INSERT INTO workflow_templates(id, name, description, category, tags_json, builtin, head_version, published_spec_json, layout_json, draft_json, archived, use_count, last_used_at, created_at, updated_at) \
                         VALUES(?1,?2,?3,?4,?5,1,1,?6,?7,NULL,0,0,0,?8,?8)",
                        params![s.id, s.name, s.description, s.category, tags_js, spec_js, layout_js, now],
                    )?;
                    tx.execute(
                        "INSERT INTO workflow_template_versions(template_id, version, spec_json, layout_json, note, created_at) VALUES(?1,1,?2,?3,?4,?5)",
                        params![s.id, spec_js, layout_js, s.note, now],
                    )?;
                    inserted += 1;
                }
                tx.commit()?;
                Ok(inserted)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn list_templates(
        &self,
        category: Option<String>,
        query: Option<String>,
        include_archived: bool,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, WorkflowTemplateListResponse> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<WorkflowTemplateListResponse> {
                let mut conds: Vec<String> = Vec::new();
                let mut binds: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
                if !include_archived {
                    conds.push("archived = 0".into());
                }
                if let Some(c) = category
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "all")
                {
                    binds.push(Box::new(c.to_string()));
                    conds.push(format!("category = ?{}", binds.len()));
                }
                if let Some(q) = query.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    let pat = format!("%{}%", escape_like(&truncate_chars(q, 120)));
                    let n1 = binds.len() + 1;
                    let n2 = n1 + 1;
                    let n3 = n1 + 2;
                    binds.push(Box::new(pat.clone()));
                    binds.push(Box::new(pat.clone()));
                    binds.push(Box::new(pat));
                    conds.push(format!(
                        "(name LIKE ?{} ESCAPE '\\' OR description LIKE ?{} ESCAPE '\\' OR tags_json LIKE ?{} ESCAPE '\\')",
                        n1, n2, n3
                    ));
                }
                let where_sql = if conds.is_empty() {
                    String::new()
                } else {
                    format!(" WHERE {}", conds.join(" AND "))
                };
                let count_sql = format!("SELECT COUNT(*) FROM workflow_templates{}", where_sql);
                let total: i64 = {
                    let refs: Vec<&dyn rusqlite::ToSql> =
                        binds.iter().map(|b| b.as_ref()).collect();
                    conn.query_row(&count_sql, refs.as_slice(), |r| r.get(0))?
                };
                let lim = limit.clamp(1, 200);
                let off = offset.max(0);
                binds.push(Box::new(lim));
                let lim_idx = binds.len();
                binds.push(Box::new(off));
                let off_idx = binds.len();
                let sql = format!(
                    "SELECT id, name, description, category, tags_json, builtin, head_version, \
                     COALESCE(json_array_length(json_extract(published_spec_json, '$.nodes')), COALESCE(json_array_length(json_extract(draft_json, '$.spec.nodes')), 0)), \
                     (draft_json IS NOT NULL), archived, use_count, last_used_at, created_at, updated_at \
                     FROM workflow_templates{} ORDER BY updated_at DESC, id DESC LIMIT ?{} OFFSET ?{}",
                    where_sql, lim_idx, off_idx
                );
                let mut stmt = conn.prepare(&sql)?;
                let refs: Vec<&dyn rusqlite::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
                let rows = stmt.query_map(refs.as_slice(), |r| {
                    let tj: String = r.get(4)?;
                    Ok(WorkflowTemplateSummary {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        description: r.get(2)?,
                        category: r.get(3)?,
                        tags: serde_json::from_str::<Vec<String>>(&tj).unwrap_or_default(),
                        builtin: r.get::<_, i64>(5)? != 0,
                        head_version: r.get(6)?,
                        node_count: r.get(7)?,
                        has_draft: r.get::<_, i64>(8)? != 0,
                        archived: r.get::<_, i64>(9)? != 0,
                        use_count: r.get(10)?,
                        last_used_at: r.get(11)?,
                        created_at: r.get(12)?,
                        updated_at: r.get(13)?,
                    })
                })?;
                let mut list = Vec::new();
                for r in rows {
                    list.push(r?);
                }
                Ok(WorkflowTemplateListResponse {
                    templates: list,
                    total,
                })
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn get_template(&self, id: &str) -> BoxFuture<'_, Option<WorkflowTemplateDetailResponse>> {
        let db = self.db.clone();
        let id_c = id.to_string();
        Box::pin(async move {
            db.read(
                move |conn| -> anyhow::Result<Option<WorkflowTemplateDetailResponse>> {
                    read_template_detail_conn(conn, &id_c)
                },
            )
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn list_template_versions(
        &self,
        template_id: &str,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, WorkflowTemplateVersionListResponse> {
        let db = self.db.clone();
        let tid = template_id.to_string();
        let lim = limit.clamp(1, 50);
        let off = offset.max(0);
        Box::pin(async move {
            db.read(
                move |conn| -> anyhow::Result<WorkflowTemplateVersionListResponse> {
                    let total: i64 = conn.query_row(
                        "SELECT COUNT(*) FROM workflow_template_versions WHERE template_id=?1",
                        params![tid],
                        |r| r.get(0),
                    )?;
                    let versions = read_versions_meta_conn(conn, &tid, lim, off)?;
                    Ok(WorkflowTemplateVersionListResponse {
                        template_id: tid,
                        versions,
                        total,
                    })
                },
            )
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn get_template_version(
        &self,
        template_id: &str,
        version: i64,
    ) -> BoxFuture<'_, Option<WorkflowTemplateVersionResponse>> {
        let db = self.db.clone();
        let tid = template_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<Option<WorkflowTemplateVersionResponse>> {
                let row: Option<(String, String, String, i64)> = conn
                    .query_row(
                        "SELECT spec_json, layout_json, note, created_at FROM workflow_template_versions WHERE template_id=?1 AND version=?2",
                        params![tid, version],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?;
                Ok(row.map(|(sj, lj, note, ts)| WorkflowTemplateVersionResponse {
                    template_id: tid,
                    version,
                    spec: serde_json::from_str::<Value>(&sj).unwrap_or(Value::Null),
                    layout: serde_json::from_str::<Value>(&lj).unwrap_or_else(|_| json!({})),
                    note,
                    created_at: ts,
                }))
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn archive_template(
        &self,
        id: &str,
        archived: bool,
    ) -> BoxFuture<'_, WorkflowArchiveTemplateResponse> {
        let db = self.db.clone();
        let id_c = id.to_string();
        Box::pin(async move {
            db.run(
                move |conn| -> anyhow::Result<WorkflowArchiveTemplateResponse> {
                    let builtin: Option<i64> = conn
                        .query_row(
                            "SELECT builtin FROM workflow_templates WHERE id=?1",
                            params![id_c],
                            |r| r.get(0),
                        )
                        .optional()?;
                    let Some(b) = builtin else {
                        return Err(anyhow::anyhow!("NOT_FOUND:模板不存在: {}", id_c));
                    };
                    if b != 0 {
                        return Err(anyhow::anyhow!("INVALID_INPUT:内置模板不可归档"));
                    }
                    let now = now_ms();
                    conn.execute(
                        "UPDATE workflow_templates SET archived=?1, updated_at=?2 WHERE id=?3",
                        params![if archived { 1 } else { 0 }, now, id_c],
                    )?;
                    Ok(WorkflowArchiveTemplateResponse { id: id_c, archived })
                },
            )
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn resolve_workflow_template_spec(
        &self,
        template_id: &str,
        version: Option<i64>,
    ) -> BoxFuture<'_, (WorkflowSpec, i64)> {
        let db = self.db.clone();
        let tid = template_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<(WorkflowSpec, i64)> {
                let row: Option<(i64, Option<String>, Option<String>, String)> = conn
                    .query_row(
                        "SELECT head_version, published_spec_json, draft_json, name FROM workflow_templates WHERE id=?1",
                        params![tid],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?;
                let Some((head_version, pub_spec, _draft, name)) = row else {
                    return Err(anyhow::anyhow!("NOT_FOUND:工作流模板不存在: {}", tid));
                };
                if let Some(v) = version {
                    let spec_js: Option<String> = conn
                        .query_row(
                            "SELECT spec_json FROM workflow_template_versions WHERE template_id=?1 AND version=?2",
                            params![tid, v],
                            |r| r.get(0),
                        )
                        .optional()?;
                    let sj = spec_js.ok_or_else(|| {
                        anyhow::anyhow!("INVALID_INPUT:模板「{}」不存在版本 v{}", name, v)
                    })?;
                    let spec: WorkflowSpec = serde_json::from_str(&sj).map_err(|e| {
                        anyhow::anyhow!("INTERNAL:模板版本 spec 解析失败: {}", e)
                    })?;
                    return Ok((spec, v));
                }
                if head_version > 0
                    && let Some(sj) = pub_spec
                {
                    let spec: WorkflowSpec = serde_json::from_str(&sj).map_err(|e| {
                        anyhow::anyhow!("INTERNAL:模板发布 spec 解析失败: {}", e)
                    })?;
                    return Ok((spec, head_version));
                }
                Err(anyhow::anyhow!(
                    "INVALID_INPUT:模板「{}」尚未发布任何版本，请先发布模板或在请求中显式传入 workflowSpec",
                    name
                ))
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn touch_template_used(&self, template_id: &str) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let tid = template_id.to_string();
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<()> {
                conn.execute(
                    "UPDATE workflow_templates SET use_count=use_count+1, last_used_at=?1 WHERE id=?2",
                    params![now_ms(), tid],
                )?;
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn record_initial_workflow_graph_version(
        &self,
        task_id: &str,
        spec: WorkflowSpec,
        actor: &str,
        reason: &str,
    ) -> BoxFuture<'_, ()> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        let actor_s = truncate_chars(actor, 120);
        let reason_s = truncate_chars(reason, 300);
        Box::pin(async move {
            let sj = serde_json::to_string(&spec)
                .map_err(|e| AppError::infra("INTERNAL_ERROR", e.to_string(), false))?;
            db.run(move |conn| -> anyhow::Result<()> {
                let now = now_ms();
                conn.execute(
                    "UPDATE tasks SET workflow_graph_version=1 WHERE id=?1 AND workflow_graph_version < 1",
                    params![tid],
                )?;
                conn.execute(
                    "INSERT INTO workflow_graph_versions(task_id, graph_version, previous_version, spec_json, ops_json, actor, reason, idempotency_key, created_at) VALUES(?1,1,1,?2,'[]',?3,?4,NULL,?5) \
                     ON CONFLICT(task_id, graph_version) DO NOTHING",
                    params![tid, sj, actor_s, reason_s, now],
                )?;
                Ok(())
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn list_workflow_graph_history(
        &self,
        task_id: &str,
        limit: i64,
    ) -> BoxFuture<'_, WorkflowHistoryResponse> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        let lim = limit.clamp(1, 100);
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<WorkflowHistoryResponse> {
                let cur_gv: i64 = conn
                    .query_row(
                        "SELECT workflow_graph_version FROM tasks WHERE id=?1",
                        params![tid],
                        |r| r.get(0),
                    )
                    .unwrap_or(1);
                let mut stmt = conn.prepare(
                    "SELECT graph_version, previous_version, actor, reason, COALESCE(json_array_length(ops_json), 0), COALESCE(json_array_length(json_extract(spec_json, '$.nodes')), 0), created_at \
                     FROM workflow_graph_versions WHERE task_id=?1 ORDER BY graph_version DESC LIMIT ?2",
                )?;
                let rows = stmt.query_map(params![tid, lim], |r| {
                    Ok(WorkflowHistoryEntry {
                        graph_version: r.get(0)?,
                        previous_version: r.get(1)?,
                        actor: r.get(2)?,
                        reason: r.get(3)?,
                        ops_count: r.get(4)?,
                        node_count: r.get(5)?,
                        created_at: r.get(6)?,
                        has_snapshot: true,
                    })
                })?;
                let mut out = Vec::new();
                for r in rows {
                    out.push(r?);
                }
                Ok(WorkflowHistoryResponse {
                    task_id: tid,
                    current_graph_version: cur_gv,
                    versions: out,
                })
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }

    fn get_workflow_graph_version_entry(
        &self,
        task_id: &str,
        graph_version: i64,
    ) -> BoxFuture<'_, Option<GraphVersionEntry>> {
        let db = self.db.clone();
        let tid = task_id.to_string();
        Box::pin(async move {
            db.read(move |conn| -> anyhow::Result<Option<GraphVersionEntry>> {
                let row: Option<(i64, String, String, String, i64)> = conn
                    .query_row(
                        "SELECT previous_version, spec_json, actor, reason, created_at FROM workflow_graph_versions WHERE task_id=?1 AND graph_version=?2",
                        params![tid, graph_version],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    )
                    .optional()?;
                Ok(row.map(|(prev, sj, actor, reason, ts)| GraphVersionEntry {
                    task_id: tid,
                    graph_version,
                    previous_version: prev,
                    spec: serde_json::from_str::<Value>(&sj).unwrap_or(Value::Null),
                    actor,
                    reason,
                    created_at: ts,
                }))
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
}
