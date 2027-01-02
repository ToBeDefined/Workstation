use super::{
    SqliteTemplateRepo, TemplateDraftRow, TemplatePublishRow, canonical_template_spec,
    clean_category, clean_tags, clean_template_id, read_template_detail_conn,
};
use crate::outbox::now_ms;
use crate::util::{map_repo_anyhow, new_id};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use workstation_application::workflow_policy::{complete_layout, preflight_template_errors};
use workstation_application::{AppError, BoxFuture, TemplateGateway};
use workstation_domain::model::truncate_chars;
use workstation_domain::{DomainError, WorkflowSpec, validate_dag};
use workstation_protocol::{
    TemplateDraftSaveResponse, TemplateInput, TemplatePublishResponse,
    WorkflowTemplateDetailResponse,
};
impl TemplateGateway for SqliteTemplateRepo {
    fn create_template(
        &self,
        input: TemplateInput,
    ) -> BoxFuture<'_, WorkflowTemplateDetailResponse> {
        let db = self.db.clone();
        Box::pin(async move {
            db.run(move |conn| -> anyhow::Result<WorkflowTemplateDetailResponse> {
                let tx = conn.transaction()?;
                let name_raw = input
                    .name
                    .clone()
                    .or_else(|| input.spec.as_ref().and_then(|s| s.name.clone()))
                    .unwrap_or_default();
                let name = truncate_chars(name_raw.trim(), 120);
                if name.is_empty() {
                    return Err(anyhow::anyhow!("INVALID_INPUT:模板名称 name 不能为空"));
                }
                let spec_raw = input
                    .spec
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("INVALID_INPUT:模板图定义 spec 不能为空"))?;
                let spec = canonical_template_spec(spec_raw);
                validate_dag(&spec).map_err(|e| anyhow::anyhow!("INVALID_INPUT:{}", e))?;
                let publish = input.publish.unwrap_or(true);
                if publish {
                    preflight_template_errors(&spec)
                        .map_err(|e| anyhow::anyhow!("INVALID_INPUT:{}", e))?;
                }
                let id = input
                    .id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| new_id("wft"));
                if !clean_template_id(&id) {
                    return Err(anyhow::anyhow!(
                        "INVALID_INPUT:模板 id 非法（仅允许 1..=80 位字母、数字与 _.-）: {}",
                        id
                    ));
                }
                if id.starts_with("wft-builtin-") {
                    return Err(anyhow::anyhow!(
                        "INVALID_INPUT:不能使用内置模板 id 前缀 wft-builtin-"
                    ));
                }
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM workflow_templates WHERE id=?1)",
                    params![id],
                    |r| r.get::<_, i64>(0),
                )? != 0;
                if exists {
                    return Err(anyhow::anyhow!(
                        "VERSION_CONFLICT:模板 id 已存在，请更换名称/id 或使用发布新版本: {}",
                        id
                    ));
                }
                let description =
                    truncate_chars(input.description.as_deref().unwrap_or("").trim(), 2000);
                let category = clean_category(input.category.as_deref());
                let tags = clean_tags(&input.tags);
                let tags_js = serde_json::to_string(&tags)?;
                let layout = complete_layout(input.layout.as_ref(), &spec);
                let layout_js = layout.to_string();
                let spec_js = serde_json::to_string(&spec)?;
                let now = now_ms();
                if publish {
                    let note = input
                        .note
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|s| truncate_chars(s, 300))
                        .unwrap_or_else(|| "初始版本 v1".to_string());
                    tx.execute(
                        "INSERT INTO workflow_templates(id, name, description, category, tags_json, builtin, head_version, published_spec_json, layout_json, draft_json, archived, use_count, last_used_at, created_at, updated_at) \
                         VALUES(?1,?2,?3,?4,?5,0,1,?6,?7,NULL,0,0,0,?8,?8)",
                        params![id, name, description, category, tags_js, spec_js, layout_js, now],
                    )?;
                    tx.execute(
                        "INSERT INTO workflow_template_versions(template_id, version, spec_json, layout_json, note, created_at) VALUES(?1,1,?2,?3,?4,?5)",
                        params![id, spec_js, layout_js, note, now],
                    )?;
                } else {
                    let draft = json!({
                        "spec": spec,
                        "layout": layout,
                        "name": name,
                        "description": description,
                        "category": category,
                        "tags": tags,
                        "baseVersion": 0,
                        "savedAt": now,
                    });
                    tx.execute(
                        "INSERT INTO workflow_templates(id, name, description, category, tags_json, builtin, head_version, published_spec_json, layout_json, draft_json, archived, use_count, last_used_at, created_at, updated_at) \
                         VALUES(?1,?2,?3,?4,?5,0,0,NULL,?6,?7,0,0,0,?8,?8)",
                        params![id, name, description, category, tags_js, layout_js, draft.to_string(), now],
                    )?;
                }
                tx.commit()?;
                let detail = read_template_detail_conn(conn, &id)?
                    .ok_or_else(|| anyhow::anyhow!("INTERNAL:template disappeared after insert"))?;
                Ok(detail)
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
    fn save_draft(&self, input: TemplateInput) -> BoxFuture<'_, TemplateDraftSaveResponse> {
        let db = self.db.clone();
        Box::pin(async move {
            let id = input
                .resolved_id()
                .ok_or_else(|| AppError::infra("INVALID_INPUT", "模板 id 不能为空", false))?;
            db.run(move |conn| -> anyhow::Result<TemplateDraftSaveResponse> {
                let tx = conn.transaction()?;
                let row: Option<TemplateDraftRow> = tx
                    .query_row(
                        "SELECT builtin, head_version, name, description, category, tags_json, draft_json, updated_at FROM workflow_templates WHERE id=?1",
                        params![id],
                        |r| {
                            Ok((
                                r.get(0)?,
                                r.get(1)?,
                                r.get(2)?,
                                r.get(3)?,
                                r.get(4)?,
                                r.get(5)?,
                                r.get(6)?,
                                r.get(7)?,
                            ))
                        },
                    )
                    .optional()?;
                let Some((
                    builtin,
                    head_version,
                    cur_name,
                    cur_desc,
                    cur_cat,
                    cur_tags,
                    cur_draft,
                    cur_updated,
                )) = row
                else {
                    return Err(anyhow::anyhow!("NOT_FOUND:模板不存在: {}", id));
                };
                if builtin != 0 {
                    return Err(anyhow::anyhow!(
                        "INVALID_INPUT:内置模板为只读基准，请使用「另存为我的模板」（workflow.createTemplate）保存修改"
                    ));
                }
                let force = input.force.unwrap_or(false);
                if !force
                    && let Some(exp) = input.expected_updated_at
                    && exp != cur_updated
                {
                    return Err(anyhow::Error::new(DomainError::DraftVersionConflict {
                        expected: exp,
                        actual: cur_updated,
                    }));
                }
                let spec = canonical_template_spec(
                    input
                        .spec
                        .clone()
                        .ok_or_else(|| anyhow::anyhow!("INVALID_INPUT:草稿 spec 不能为空"))?,
                );
                let draft_parsed: Value = cur_draft
                    .as_deref()
                    .and_then(|s| serde_json::from_str(s).ok())
                    .unwrap_or(Value::Null);
                let name = input
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| truncate_chars(s, 120))
                    .unwrap_or(cur_name);
                let description = input
                    .description
                    .as_deref()
                    .map(|s| truncate_chars(s.trim(), 2000))
                    .unwrap_or(cur_desc);
                let category = input
                    .category
                    .as_deref()
                    .map(|c| clean_category(Some(c)))
                    .unwrap_or(cur_cat);
                let tags = input
                    .tags
                    .as_ref()
                    .map(|t| clean_tags(&Some(t.clone())))
                    .unwrap_or_else(|| serde_json::from_str(&cur_tags).unwrap_or_default());
                let layout = complete_layout(
                    input.layout.as_ref().or_else(|| draft_parsed.get("layout")),
                    &spec,
                );
                let now = now_ms().max(cur_updated + 1);
                let draft = json!({
                    "spec": spec,
                    "layout": layout,
                    "name": name,
                    "description": description,
                    "category": category,
                    "tags": tags,
                    "baseVersion": head_version,
                    "savedAt": now,
                });
                let tags_js = serde_json::to_string(&tags)?;
                tx.execute(
                    "UPDATE workflow_templates SET name=?1, description=?2, category=?3, tags_json=?4, draft_json=?5, updated_at=?6 WHERE id=?7",
                    params![name, description, category, tags_js, draft.to_string(), now, id],
                )?;
                tx.commit()?;
                Ok(TemplateDraftSaveResponse {
                    id: id.clone(),
                    saved_at: now,
                    updated_at: now,
                    head_version,
                    has_draft: true,
                    draft,
                })
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
    fn publish_template(&self, input: TemplateInput) -> BoxFuture<'_, TemplatePublishResponse> {
        let db = self.db.clone();
        Box::pin(async move {
            let id = input
                .resolved_id()
                .ok_or_else(|| AppError::infra("INVALID_INPUT", "模板 id 不能为空", false))?;
            db.run(move |conn| -> anyhow::Result<TemplatePublishResponse> {
                let tx = conn.transaction()?;
                let row: Option<TemplatePublishRow> = tx
                    .query_row(
                        "SELECT builtin, head_version, name, description, category, tags_json, layout_json, draft_json, updated_at FROM workflow_templates WHERE id=?1",
                        params![id],
                        |r| {
                            Ok((
                                r.get(0)?,
                                r.get(1)?,
                                r.get(2)?,
                                r.get(3)?,
                                r.get(4)?,
                                r.get(5)?,
                                r.get(6)?,
                                r.get(7)?,
                                r.get(8)?,
                            ))
                        },
                    )
                    .optional()?;
                let Some((
                    builtin,
                    head_version,
                    cur_name,
                    cur_desc,
                    cur_cat,
                    cur_tags,
                    cur_layout_js,
                    cur_draft,
                    cur_updated,
                )) = row
                else {
                    return Err(anyhow::anyhow!("NOT_FOUND:模板不存在: {}", id));
                };
                if builtin != 0 {
                    return Err(anyhow::anyhow!(
                        "INVALID_INPUT:内置模板为只读基准，不能发布新版本；请使用「另存为我的模板」"
                    ));
                }
                let force = input.force.unwrap_or(false);
                if !force
                    && let Some(exp) = input.expected_head_version
                    && exp != head_version
                {
                    return Err(anyhow::Error::new(DomainError::VersionConflict {
                        expected: exp,
                        actual: head_version,
                    }));
                }
                let draft_v: Value = cur_draft
                    .as_deref()
                    .and_then(|s| serde_json::from_str(s).ok())
                    .unwrap_or(Value::Null);
                let spec_src = input
                    .spec
                    .clone()
                    .or_else(|| {
                        draft_v
                            .get("spec")
                            .cloned()
                            .and_then(|v| serde_json::from_value(v).ok())
                    })
                    .ok_or_else(|| {
                        anyhow::anyhow!("INVALID_INPUT:没有可发布的图定义（spec 为空且无草稿）")
                    })?;
                let mut spec = canonical_template_spec(spec_src);
                spec.name = Some(
                    input
                        .name
                        .clone()
                        .map(|n| n.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            draft_v
                                .get("name")
                                .and_then(Value::as_str)
                                .map(|s| s.to_string())
                        })
                        .unwrap_or(spec.name.unwrap_or_else(|| cur_name.clone())),
                );
                validate_dag(&spec).map_err(|e| anyhow::anyhow!("INVALID_INPUT:{}", e))?;
                let validation = preflight_template_errors(&spec)
                    .map_err(|e| anyhow::anyhow!("INVALID_INPUT:{}", e))?;
                let layout_in = input
                    .layout
                    .clone()
                    .or_else(|| draft_v.get("layout").cloned());
                let cur_layout_val: Value =
                    serde_json::from_str(&cur_layout_js).unwrap_or_else(|_| json!({}));
                let layout = complete_layout(layout_in.as_ref().or(Some(&cur_layout_val)), &spec);
                let layout_js = layout.to_string();
                let spec_js = serde_json::to_string(&spec)?;
                let version = head_version + 1;
                let now = now_ms().max(cur_updated + 1);
                let name = input
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| truncate_chars(s, 120))
                    .unwrap_or_else(|| {
                        draft_v
                            .get("name")
                            .and_then(Value::as_str)
                            .map(|s| s.to_string())
                            .unwrap_or(cur_name)
                    });
                let description = input
                    .description
                    .as_deref()
                    .map(|s| truncate_chars(s.trim(), 2000))
                    .unwrap_or_else(|| {
                        draft_v
                            .get("description")
                            .and_then(Value::as_str)
                            .map(|s| s.to_string())
                            .unwrap_or(cur_desc)
                    });
                let category = input
                    .category
                    .as_deref()
                    .map(|c| clean_category(Some(c)))
                    .unwrap_or_else(|| {
                        draft_v
                            .get("category")
                            .and_then(Value::as_str)
                            .map(|s| clean_category(Some(s)))
                            .unwrap_or(cur_cat)
                    });
                let tags = input
                    .tags
                    .as_ref()
                    .map(|t| clean_tags(&Some(t.clone())))
                    .unwrap_or_else(|| {
                        draft_v
                            .get("tags")
                            .cloned()
                            .and_then(|v| serde_json::from_value::<Vec<String>>(v).ok())
                            .unwrap_or_else(|| serde_json::from_str(&cur_tags).unwrap_or_default())
                    });
                let tags_js = serde_json::to_string(&tags)?;
                let note = input
                    .note
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| truncate_chars(s, 300))
                    .unwrap_or_else(|| format!("发布版本 v{}", version));
                tx.execute(
                    "INSERT INTO workflow_template_versions(template_id, version, spec_json, layout_json, note, created_at) VALUES(?1,?2,?3,?4,?5,?6)",
                    params![id, version, spec_js, layout_js, note, now],
                )?;
                tx.execute(
                    "UPDATE workflow_templates SET name=?1, description=?2, category=?3, tags_json=?4, head_version=?5, published_spec_json=?6, layout_json=?7, draft_json=NULL, updated_at=?8 WHERE id=?9",
                    params![
                        name,
                        description,
                        category,
                        tags_js,
                        version,
                        spec_js,
                        layout_js,
                        now,
                        id
                    ],
                )?;
                tx.execute(
                    "DELETE FROM workflow_template_versions WHERE template_id=?1 AND version <= ?2",
                    params![id, version - 50],
                )?;
                tx.commit()?;
                Ok(TemplatePublishResponse {
                    id: id.clone(),
                    version,
                    head_version: version,
                    spec: serde_json::to_value(&spec)?,
                    layout: serde_json::to_value(&layout)?,
                    saved_at: now,
                    updated_at: now,
                    note,
                    validation,
                })
            })
            .await
            .map_err(map_repo_anyhow)
        })
    }
    fn rollback_template(&self, input: TemplateInput) -> BoxFuture<'_, TemplatePublishResponse> {
        let db = self.db.clone();
        Box::pin(async move {
            let template_id = input
                .resolved_id()
                .ok_or_else(|| AppError::infra("INVALID_INPUT", "模板 id 不能为空", false))?;
            let version = input.version.ok_or_else(|| {
                AppError::infra("INVALID_INPUT", "回滚目标 version 不能为空", false)
            })?;
            let tid = template_id.clone();
            let row: Option<(String, String)> = db
                .read(move |conn| -> anyhow::Result<Option<(String, String)>> {
                    Ok(conn
                        .query_row(
                            "SELECT spec_json, layout_json FROM workflow_template_versions WHERE template_id=?1 AND version=?2",
                            params![tid, version],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .optional()?)
                })
                .await
                .map_err(map_repo_anyhow)?;
            let Some((spec_js, layout_js)) = row else {
                return Err(AppError::infra(
                    "NOT_FOUND",
                    format!(
                        "模板 {} 的版本 v{} 不存在或已超出 50 版保留窗口",
                        template_id, version
                    ),
                    false,
                ));
            };
            let spec: WorkflowSpec = serde_json::from_str(&spec_js).map_err(|e| {
                AppError::infra(
                    "INTERNAL_ERROR",
                    format!("stored template version parse failed: {}", e),
                    false,
                )
            })?;
            let layout: Value = serde_json::from_str(&layout_js).unwrap_or_else(|_| json!({}));
            let n = input
                .note
                .map(|s| format!("回滚自 v{}（{}）", version, truncate_chars(&s, 120)))
                .unwrap_or_else(|| format!("回滚自 v{}", version));
            self.publish_template(TemplateInput {
                id: Some(template_id),
                spec: Some(spec),
                layout: Some(layout),
                note: Some(n),
                expected_head_version: input.expected_head_version,
                ..Default::default()
            })
            .await
        })
    }
}
