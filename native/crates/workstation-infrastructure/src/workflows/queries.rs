use crate::gates::{GATE_COLS, gate_from_row};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use workstation_application::workflow_policy::node_kind_label;
use workstation_domain::MobileVerifySpec;
use workstation_protocol::GateRecord;

pub struct WorkflowTaskSpecsRow {
    pub workflow_spec: Option<Value>,
    pub raw_layout: Value,
    pub source_template_id: Option<String>,
    pub source_template_version: Option<i64>,
    pub has_parent_mobile: bool,
}

pub fn list_mobile_runs_conn(
    conn: &Connection,
    task_id: Option<&str>,
    limit: i64,
) -> rusqlite::Result<Vec<Value>> {
    let lim = limit.clamp(1, 100);
    let mut out = Vec::new();
    if let Some(tid) = task_id.filter(|s| !s.is_empty()) {
        let mut stmt = conn.prepare(
            "SELECT evidence_json FROM mobile_runs WHERE task_id=?1 ORDER BY created_at DESC, id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![tid, lim], |r| r.get::<_, String>(0))?;
        for r in rows.flatten() {
            if let Ok(v) = serde_json::from_str::<Value>(&r) {
                out.push(v);
            }
        }
    } else {
        let mut stmt = conn.prepare(
            "SELECT evidence_json FROM mobile_runs ORDER BY created_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![lim], |r| r.get::<_, String>(0))?;
        for r in rows.flatten() {
            if let Ok(v) = serde_json::from_str::<Value>(&r) {
                out.push(v);
            }
        }
    }
    Ok(out)
}

pub fn list_child_open_gates_conn(
    conn: &Connection,
    parent_id: &str,
) -> rusqlite::Result<Vec<GateRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM gates WHERE status='open' AND task_id IN (SELECT id FROM tasks WHERE parent_task_id=?1) ORDER BY created_at ASC, id ASC LIMIT 200",
        GATE_COLS
    ))?;
    let rows = stmt.query_map(params![parent_id], gate_from_row)?;
    let mut out = Vec::new();
    for r in rows.flatten() {
        out.push(r);
    }
    Ok(out)
}

pub fn get_workflow_task_specs_conn(
    conn: &Connection,
    task_id: &str,
) -> rusqlite::Result<WorkflowTaskSpecsRow> {
    let row = conn
        .query_row(
            "SELECT workflow_spec_json, layout_json, source_template_id, source_template_version, mobile_spec_json FROM task_specs WHERE task_id=?1",
            params![task_id],
            |r| {
                let wj: Option<String> = r.get(0)?;
                let lj: Option<String> = r.get(1)?;
                let source_template_id: Option<String> = r.get(2)?;
                let source_template_version: Option<i64> = r.get(3)?;
                let mj: Option<String> = r.get(4)?;
                Ok(WorkflowTaskSpecsRow {
                    workflow_spec: wj.and_then(|s| serde_json::from_str(&s).ok()),
                    raw_layout: lj
                        .and_then(|s| serde_json::from_str(&s).ok())
                        .unwrap_or_else(|| json!({})),
                    source_template_id,
                    source_template_version,
                    has_parent_mobile: mj
                        .and_then(|s| serde_json::from_str::<MobileVerifySpec>(&s).ok())
                        .is_some(),
                })
            },
        )
        .optional()?;
    Ok(row.unwrap_or_else(|| WorkflowTaskSpecsRow {
        workflow_spec: None,
        raw_layout: json!({}),
        source_template_id: None,
        source_template_version: None,
        has_parent_mobile: false,
    }))
}

pub fn get_workflow_spec_conn(conn: &Connection, task_id: &str) -> rusqlite::Result<Option<Value>> {
    let row: Option<Option<String>> = conn
        .query_row(
            "SELECT workflow_spec_json FROM task_specs WHERE task_id=?1",
            params![task_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(row.flatten().and_then(|s| serde_json::from_str(&s).ok()))
}

pub fn get_workflow_graph_version_conn(conn: &Connection, task_id: &str) -> rusqlite::Result<i64> {
    let row: Option<Option<i64>> = conn
        .query_row(
            "SELECT workflow_graph_version FROM tasks WHERE id=?1",
            params![task_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(row.flatten().unwrap_or(1))
}

pub fn child_runtime_map_conn(
    conn: &Connection,
    parent_id: &str,
) -> rusqlite::Result<HashMap<String, (String, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT t.id, t.status, (SELECT COUNT(*) FROM gates g WHERE g.task_id=t.id AND g.status='open') FROM tasks t WHERE t.parent_task_id=?1 LIMIT 500",
    )?;
    let rows = stmt.query_map(params![parent_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            (r.get::<_, String>(1)?, r.get::<_, i64>(2)?),
        ))
    })?;
    let mut out = HashMap::new();
    for r in rows.flatten() {
        out.insert(r.0, r.1);
    }
    Ok(out)
}

pub fn list_wfn_conn(conn: &Connection, parent_id: &str) -> Vec<Value> {
    let mut stmt = match conn.prepare(
        "SELECT node_id, title, kind, status, child_task_id, attempt, summary, updated_at FROM workflow_nodes WHERE parent_task_id=?1 AND status != 'removed' ORDER BY rowid ASC LIMIT 200",
    ) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let rows = stmt.query_map(params![parent_id], |r| {
        let kind: String = r.get(2)?;
        let kl = node_kind_label(&kind);
        Ok(json!({
            "nodeId": r.get::<_, String>(0)?,
            "id": r.get::<_, String>(0)?,
            "title": r.get::<_, String>(1)?,
            "kind": kind,
            "kindLabel": kl,
            "status": r.get::<_, String>(3)?,
            "childTaskId": r.get::<_, Option<String>>(4)?,
            "childStatus": Value::Null,
            "childOpenGates": 0,
            "blockedByChildGate": false,
            "attempt": r.get::<_, i64>(5)?,
            "summary": r.get::<_, String>(6)?,
            "updatedAt": r.get::<_, i64>(7)?,
            "dependsOn": [],
            "verifyCommands": [],
            "optional": false,
            "locked": false,
            "protectedPaths": [],
        }))
    });
    match rows {
        Ok(rs) => rs.flatten().collect(),
        Err(_) => Vec::new(),
    }
}
