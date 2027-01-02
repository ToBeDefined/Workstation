use super::*;

pub const GATE_COLS: &str = "id,task_id,kind,status,title,summary,risk_class,action_digest,choices_json,recommended,revision,choice,created_at,resolved_at,context_json";

pub fn extract_input_gate_metadata(
    kind: &str,
    context_json: &str,
) -> (Option<bool>, Option<String>, Option<bool>) {
    if kind != "input_request" {
        return (None, None, None);
    }
    let ctx: Value = serde_json::from_str(context_json).unwrap_or_else(|_| json!({}));
    let is_secret = ctx
        .get("isSecret")
        .or_else(|| ctx.get("secret"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let multiline = ctx
        .get("multiline")
        .and_then(Value::as_bool)
        .or_else(|| {
            ctx.get("method")
                .and_then(Value::as_str)
                .map(|m| m == "editor")
        })
        .unwrap_or(false);
    let prefill = if is_secret {
        None
    } else {
        ctx.get("prefill")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    };
    (Some(is_secret), prefill, Some(multiline))
}

pub fn gate_from_row(r: &Row) -> rusqlite::Result<GateRecord> {
    let kind: String = r.get(2)?;
    let cj: String = r.get(8)?;
    let cx: String = r.get(14)?;
    let (is_secret, prefill, multiline) = extract_input_gate_metadata(&kind, &cx);
    Ok(GateRecord {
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
    })
}

pub fn list_gates_conn(
    conn: &Connection,
    status: Option<&str>,
    task_id: Option<&str>,
    limit: i64,
) -> rusqlite::Result<Vec<GateRecord>> {
    let lim = limit.clamp(1, 500);
    let mut sql = format!("SELECT {} FROM gates", GATE_COLS);
    let mut binds: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
    let mut conds = Vec::new();
    if let Some(st) = status.filter(|s| !s.is_empty() && *s != "all") {
        conds.push("status = ?");
        binds.push(Box::new(st.to_string()));
    }
    if let Some(tid) = task_id.filter(|s| !s.is_empty()) {
        conds.push("task_id = ?");
        binds.push(Box::new(tid.to_string()));
    }
    if !conds.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&conds.join(" AND "));
    }
    sql.push_str(if status == Some("open") {
        " ORDER BY created_at ASC, id ASC LIMIT ?"
    } else {
        " ORDER BY created_at DESC, id DESC LIMIT ?"
    });
    binds.push(Box::new(lim));
    let refs: Vec<&dyn rusqlite::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(refs.as_slice(), gate_from_row)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn list_task_open_gates_conn(
    conn: &Connection,
    task_id: &str,
    limit: i64,
) -> rusqlite::Result<Vec<GateRecord>> {
    let lim = limit.clamp(1, 500);
    let mut stmt = conn.prepare(&format!(
        "SELECT {} FROM gates WHERE task_id = ?1 AND status = 'open' ORDER BY created_at DESC, id DESC LIMIT ?2",
        GATE_COLS
    ))?;
    let rows = stmt.query_map(params![task_id, lim], gate_from_row)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn queued_steer_count_conn(conn: &Connection, task_id: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM steer_items WHERE task_id=? AND status='queued'",
        params![task_id],
        |r| r.get(0),
    )
    .unwrap_or(0)
}
