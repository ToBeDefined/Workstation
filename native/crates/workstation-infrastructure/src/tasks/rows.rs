use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;
use workstation_domain::model::truncate_chars;
use workstation_protocol::{
    ArchiveFilter, DecisionRecord, HypothesisRecord, RunRecord, TaskRecord, VerificationRecord,
    WorkUnitRecord,
};

pub const TASK_COLS: &str = "id,title,objective,status,mode,driver_kind,cwd,effective_cwd,workspace_mode,isolation_mode,autonomy_profile,verify_commands_json,protected_paths_json,budget_usd,spent_usd,attempt,max_attempts,thread_id,active_run_id,pool_slot_id,parent_task_id,last_task_seq,created_at,updated_at,failure_sig,repeat_fail_count,archived_at,model,reasoning_effort,plan_mode,plan_phase,worktree_repo_root,worktree_path,pr_provider,pr_url,pr_number,pr_head_sha,ci_status,forked_from_task_id,forked_from_checkpoint_id";

pub fn task_from_row(r: &Row) -> rusqlite::Result<TaskRecord> {
    let vj: String = r.get(11)?;
    let pj: String = r.get(12)?;
    Ok(TaskRecord {
        id: r.get(0)?,
        title: r.get(1)?,
        objective: r.get(2)?,
        status: r.get(3)?,
        mode: r.get(4)?,
        driver_kind: r.get(5)?,
        cwd: r.get(6)?,
        effective_cwd: r.get(7)?,
        workspace_mode: r.get(8)?,
        isolation_mode: r.get(9)?,
        autonomy_profile: r.get(10)?,
        verify_commands: serde_json::from_str(&vj).unwrap_or_default(),
        protected_paths: serde_json::from_str(&pj).unwrap_or_default(),
        budget_usd: r.get(13)?,
        spent_usd: r.get(14)?,
        attempt: r.get(15)?,
        max_attempts: r.get(16)?,
        thread_id: r.get(17)?,
        active_run_id: r.get(18)?,
        pool_slot_id: r.get(19)?,
        parent_task_id: r.get(20)?,
        last_seq: r.get(21)?,
        created_at: r.get(22)?,
        updated_at: r.get(23)?,
        failure_sig: r.get(24)?,
        repeat_fail_count: r.get(25)?,
        archived_at: r.get(26)?,
        model: r.get(27)?,
        reasoning_effort: r.get(28)?,
        plan_mode: r.get::<_, i64>(29).unwrap_or(0) != 0,
        plan_phase: r.get(30)?,
        worktree_repo_root: r.get(31)?,
        worktree_path: r.get(32)?,
        pr_provider: r.get(33)?,
        pr_url: r.get(34)?,
        pr_number: r.get(35)?,
        pr_head_sha: r.get(36)?,
        ci_status: r.get(37)?,
        forked_from_task_id: r.get(38)?,
        forked_from_checkpoint_id: r.get(39)?,
    })
}

pub fn set_task_driver_kind_conn(
    conn: &Connection,
    task_id: &str,
    driver_kind: &str,
) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE tasks SET driver_kind=?1 WHERE id=?2",
        params![driver_kind, task_id],
    )
}

pub fn get_task_conn(conn: &Connection, id: &str) -> rusqlite::Result<Option<TaskRecord>> {
    conn.query_row(
        &format!("SELECT {} FROM tasks WHERE id = ?", TASK_COLS),
        params![id],
        task_from_row,
    )
    .optional()
}

pub fn get_task_with_graph_version_conn(
    conn: &Connection,
    id: &str,
) -> rusqlite::Result<Option<(TaskRecord, i64)>> {
    conn.query_row(
        &format!(
            "SELECT {}, workflow_graph_version FROM tasks WHERE id = ?1",
            TASK_COLS
        ),
        params![id],
        |r| {
            let task = task_from_row(r)?;
            let graph_version = r
                .get::<_, Option<i64>>("workflow_graph_version")?
                .unwrap_or(1);
            Ok((task, graph_version))
        },
    )
    .optional()
}

pub fn list_tasks_conn(
    conn: &Connection,
    status: Option<&str>,
    archive_filter: ArchiveFilter,
    limit: i64,
    cursor_updated_at: Option<i64>,
    cursor_id: Option<&str>,
) -> rusqlite::Result<Vec<TaskRecord>> {
    let lim = limit.clamp(1, 200);
    let mut sql = format!("SELECT {} FROM tasks", TASK_COLS);
    let mut binds: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
    let mut conds = Vec::new();
    let effective_filter = if status == Some("archived") {
        ArchiveFilter::ArchivedOnly
    } else {
        archive_filter
    };
    match effective_filter {
        ArchiveFilter::ActiveOnly => conds.push("archived_at IS NULL"),
        ArchiveFilter::ArchivedOnly => conds.push("archived_at IS NOT NULL"),
        ArchiveFilter::IncludeAll => {}
    }
    if let Some(st) = status.filter(|s| !s.is_empty() && *s != "all" && *s != "archived") {
        conds.push("status = ?");
        binds.push(Box::new(st.to_string()));
    }
    if let (Some(ts), Some(id)) = (cursor_updated_at, cursor_id.filter(|s| !s.is_empty())) {
        conds.push("(updated_at < ? OR (updated_at = ? AND id < ?))");
        binds.push(Box::new(ts));
        binds.push(Box::new(ts));
        binds.push(Box::new(id.to_string()));
    }
    if !conds.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&conds.join(" AND "));
    }
    sql.push_str(" ORDER BY updated_at DESC, id DESC LIMIT ?");
    binds.push(Box::new(lim));
    let refs: Vec<&dyn rusqlite::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(refs.as_slice(), task_from_row)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn recent_runs_conn(
    conn: &Connection,
    task_id: &str,
    limit: i64,
) -> rusqlite::Result<Vec<RunRecord>> {
    let lim = limit.clamp(1, 100);
    let mut stmt = conn.prepare(
        "SELECT id,task_id,attempt,kind,status,started_at,ended_at,exit_code,failure_sig,verify_status,tree_hash,cost_usd,tokens,summary FROM runs WHERE task_id=? ORDER BY started_at DESC, id DESC LIMIT ?",
    )?;
    let rows = stmt.query_map(params![task_id, lim], |r| {
        Ok(RunRecord {
            id: r.get(0)?,
            task_id: r.get(1)?,
            attempt: r.get(2)?,
            kind: r.get(3)?,
            status: r.get(4)?,
            started_at: r.get(5)?,
            ended_at: r.get(6)?,
            exit_code: r.get(7)?,
            failure_sig: r.get(8)?,
            verify_status: r.get(9)?,
            tree_hash: r.get(10)?,
            cost_usd: r.get(11)?,
            tokens: r.get(12)?,
            summary: r.get(13)?,
            verification: None,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn list_verifications_conn(
    conn: &Connection,
    task_id: &str,
    limit: i64,
) -> rusqlite::Result<Vec<VerificationRecord>> {
    let lim = limit.clamp(1, 100);
    let mut stmt = conn.prepare(
        "SELECT id,task_id,run_id,attempt,status,commands_json,tree_hash,baseline_tree_hash,protected_violations_json,log_digest_json,log_artifact_id,created_at FROM verifications WHERE task_id=? ORDER BY created_at DESC, id DESC LIMIT ?",
    )?;
    let rows = stmt.query_map(params![task_id, lim], |r| {
        let cj: String = r.get(5)?;
        let pvj: String = r.get(8)?;
        let ldj: String = r.get(9)?;
        Ok(VerificationRecord {
            id: r.get(0)?,
            task_id: r.get(1)?,
            run_id: r.get(2)?,
            attempt: r.get(3)?,
            status: r.get(4)?,
            commands: serde_json::from_str(&cj).unwrap_or_default(),
            tree_hash: r.get(6)?,
            baseline_tree_hash: r.get(7)?,
            protected_violations: serde_json::from_str(&pvj).unwrap_or_default(),
            log_digest: serde_json::from_str(&ldj).unwrap_or(Value::Null),
            log_artifact_id: r.get(10)?,
            created_at: r.get(11)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn list_hypotheses_conn(
    conn: &Connection,
    task_id: &str,
) -> rusqlite::Result<Vec<HypothesisRecord>> {
    let mut stmt = conn.prepare(
        "SELECT id,task_id,statement,status,evidence,created_at,updated_at FROM hypotheses WHERE task_id=? ORDER BY updated_at DESC LIMIT 200",
    )?;
    let rows = stmt.query_map(params![task_id], |r| {
        Ok(HypothesisRecord {
            id: r.get(0)?,
            task_id: r.get(1)?,
            statement: r.get(2)?,
            status: r.get(3)?,
            evidence: r.get(4)?,
            created_at: r.get(5)?,
            updated_at: r.get(6)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn list_decisions_conn(
    conn: &Connection,
    task_id: &str,
) -> rusqlite::Result<Vec<DecisionRecord>> {
    let mut stmt = conn.prepare(
        "SELECT id,task_id,title,rationale,created_at FROM decisions WHERE task_id=? ORDER BY created_at DESC LIMIT 100",
    )?;
    let rows = stmt.query_map(params![task_id], |r| {
        Ok(DecisionRecord {
            id: r.get(0)?,
            task_id: r.get(1)?,
            title: r.get(2)?,
            rationale: r.get(3)?,
            created_at: r.get(4)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn list_work_units_conn(
    conn: &Connection,
    task_id: &str,
) -> rusqlite::Result<Vec<WorkUnitRecord>> {
    let mut stmt = conn.prepare(
        "SELECT id,task_id,title,status,updated_at FROM work_units WHERE task_id=? ORDER BY updated_at DESC LIMIT 100",
    )?;
    let rows = stmt.query_map(params![task_id], |r| {
        Ok(WorkUnitRecord {
            id: r.get(0)?,
            task_id: r.get(1)?,
            title: r.get(2)?,
            status: r.get(3)?,
            updated_at: r.get(4)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub(crate) fn normalize_optional_launch_setting(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("default") {
        None
    } else {
        Some(truncate_chars(trimmed, 200))
    }
}
