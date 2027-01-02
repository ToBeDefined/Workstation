use crate::db::Db;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::sync::Arc;
use workstation_domain::WorkflowSpec;
use workstation_domain::model::truncate_chars;
use workstation_protocol::{
    WorkflowTemplateDetail, WorkflowTemplateDetailResponse, WorkflowTemplateVersionMeta,
};

mod gateway;
mod repository;

pub(super) fn clean_tags(tags: &Option<Vec<String>>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(list) = tags {
        for t in list {
            let s = truncate_chars(t.trim(), 24);
            if !s.is_empty() && !out.contains(&s) && out.len() < 12 {
                out.push(s);
            }
        }
    }
    out
}

pub(super) fn clean_category(cat: Option<&str>) -> String {
    let c = cat.unwrap_or("custom").trim();
    let c = if c.is_empty() { "custom" } else { c };
    truncate_chars(c, 32)
}

pub(super) fn clean_template_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

pub(super) fn canonical_template_spec(mut spec: WorkflowSpec) -> WorkflowSpec {
    spec.graph_version = 1;
    if spec.max_parallel.is_none() {
        spec.max_parallel = Some(3);
    }
    spec
}

pub(super) fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

pub(super) fn read_versions_meta_conn(
    conn: &Connection,
    template_id: &str,
    limit: i64,
    offset: i64,
) -> rusqlite::Result<Vec<WorkflowTemplateVersionMeta>> {
    let mut stmt = conn.prepare(
        "SELECT version, note, created_at, COALESCE(json_array_length(json_extract(spec_json, '$.nodes')), 0) \
         FROM workflow_template_versions WHERE template_id=?1 ORDER BY version DESC LIMIT ?2 OFFSET ?3",
    )?;
    let rows = stmt.query_map(params![template_id, limit, offset], |r| {
        Ok(WorkflowTemplateVersionMeta {
            version: r.get(0)?,
            note: r.get(1)?,
            created_at: r.get(2)?,
            node_count: r.get(3)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

type TemplateDetailRow = (
    String,
    String,
    String,
    String,
    i64,
    i64,
    Option<String>,
    String,
    Option<String>,
    i64,
    i64,
    i64,
    i64,
    i64,
);
pub(super) type TemplateDraftRow = (
    i64,
    i64,
    String,
    String,
    String,
    String,
    Option<String>,
    i64,
);
pub(super) type TemplatePublishRow = (
    i64,
    i64,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    i64,
);

pub(super) fn read_template_detail_conn(
    conn: &Connection,
    id: &str,
) -> anyhow::Result<Option<WorkflowTemplateDetailResponse>> {
    let row: Option<TemplateDetailRow> = conn
        .query_row(
            "SELECT name, description, category, tags_json, builtin, head_version, published_spec_json, layout_json, draft_json, archived, use_count, last_used_at, created_at, updated_at FROM workflow_templates WHERE id=?1",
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
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                    r.get(12)?,
                    r.get(13)?,
                ))
            },
        )
        .optional()?;
    let Some((
        name,
        description,
        category,
        tags_json,
        builtin,
        head_version,
        pub_spec,
        layout_js,
        draft_js,
        archived,
        use_count,
        last_used_at,
        created_at,
        updated_at,
    )) = row
    else {
        return Ok(None);
    };
    let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
    let published_spec: Value = pub_spec
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null);
    let layout: Value = serde_json::from_str(&layout_js).unwrap_or_else(|_| json!({}));
    let draft: Value = draft_js
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null);
    let has_draft = !draft.is_null();
    let versions = read_versions_meta_conn(conn, id, 20, 0)?;
    Ok(Some(WorkflowTemplateDetailResponse {
        template: WorkflowTemplateDetail {
            id: id.to_string(),
            name,
            description,
            category,
            tags,
            builtin: builtin != 0,
            head_version,
            published_spec,
            layout,
            draft,
            has_draft,
            archived: archived != 0,
            use_count,
            last_used_at,
            created_at,
            updated_at,
        },
        versions,
    }))
}

pub struct SqliteTemplateRepo {
    pub db: Db,
}

impl SqliteTemplateRepo {
    pub fn new(db: Db) -> Arc<Self> {
        Arc::new(Self { db })
    }
}
