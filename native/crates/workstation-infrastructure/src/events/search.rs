use super::fts::{sanitize_fts5_query, truncate_chars};
use rusqlite::{Connection, params};
use workstation_protocol::{TaskSearchEventHit, TaskSearchResponse, TaskSearchTaskHit};

const SEARCH_DEFAULT_LIMIT: i64 = 20;
const SEARCH_MAX_LIMIT: i64 = 50;

pub fn clamp_search_limit(limit: Option<i64>) -> i64 {
    limit
        .unwrap_or(SEARCH_DEFAULT_LIMIT)
        .clamp(1, SEARCH_MAX_LIMIT)
}

fn escape_sql_like(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn event_kind_visible(kind: &str, include_gates: bool, include_evidence: bool) -> bool {
    match kind {
        "gate_opened" | "gate_resolved" | "gate_cancelled" | "workflow_approval_requested" => {
            include_gates
        }
        "mobile_verify_completed" => include_evidence,
        _ => true,
    }
}

/// Searches persisted tasks and full-text event transcripts using the read-only connection pool.
pub fn search_tasks_and_events_conn(
    conn: &Connection,
    raw_query: &str,
    limit: Option<i64>,
    include_gates: bool,
    include_evidence: bool,
) -> rusqlite::Result<TaskSearchResponse> {
    let trimmed = raw_query.trim();
    let lim = clamp_search_limit(limit);
    if trimmed.is_empty() {
        return Ok(TaskSearchResponse {
            query: String::new(),
            tasks: Vec::new(),
            events: Vec::new(),
        });
    }

    let like_pat = format!("%{}%", escape_sql_like(&trimmed.to_lowercase()));
    let tasks = {
        let mut stmt = conn.prepare(
            "SELECT id, title, objective, status, cwd, updated_at \
             FROM tasks \
             WHERE lower(title) LIKE ?1 ESCAPE '\\' \
                OR lower(objective) LIKE ?1 ESCAPE '\\' \
                OR lower(cwd) LIKE ?1 ESCAPE '\\' \
             ORDER BY \
                CASE WHEN lower(title) LIKE ?1 ESCAPE '\\' THEN 0 ELSE 1 END ASC, \
                updated_at DESC \
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![like_pat, lim], |r| {
            let title: String = r.get(1)?;
            let objective: String = r.get(2)?;
            let snippet = if !objective.is_empty() {
                truncate_chars(&objective, 160)
            } else {
                truncate_chars(&title, 160)
            };
            Ok(TaskSearchTaskHit {
                task_id: r.get(0)?,
                title,
                objective,
                status: r.get(3)?,
                cwd: r.get(4)?,
                updated_at: r.get(5)?,
                snippet,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    let mut events = Vec::new();
    if let Some(fts_query) = sanitize_fts5_query(trimmed) {
        // Fetch slightly more than `lim` if visibility filtering might drop rows.
        let fetch_limit = if include_gates && include_evidence {
            lim
        } else {
            (lim * 2).min(SEARCH_MAX_LIMIT * 2)
        };
        let mut stmt = conn.prepare(
            "SELECT e.task_id, COALESCE(t.title, ''), e.seq, e.task_seq, e.kind, e.ts, \
                    snippet(events_fts, 2, '', '', '…', 24) \
             FROM events_fts \
             JOIN events e ON e.seq = events_fts.rowid \
             LEFT JOIN tasks t ON t.id = e.task_id \
             WHERE events_fts MATCH ?1 \
             ORDER BY bm25(events_fts) ASC, e.seq DESC \
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![fts_query, fetch_limit], |r| {
            let tid: Option<String> = r.get(0)?;
            Ok(TaskSearchEventHit {
                task_id: tid.unwrap_or_default(),
                task_title: r.get(1)?,
                seq: r.get(2)?,
                task_seq: r.get(3)?,
                kind: r.get(4)?,
                ts: r.get(5)?,
                snippet: r.get(6)?,
            })
        })?;
        for row in rows {
            let hit = row?;
            if hit.task_id.is_empty() {
                continue;
            }
            if !event_kind_visible(&hit.kind, include_gates, include_evidence) {
                continue;
            }
            events.push(hit);
            if events.len() as i64 >= lim {
                break;
            }
        }
    }

    Ok(TaskSearchResponse {
        query: trimmed.to_string(),
        tasks,
        events,
    })
}
