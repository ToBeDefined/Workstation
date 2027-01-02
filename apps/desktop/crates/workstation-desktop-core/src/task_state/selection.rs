#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskCandidate {
    pub id: String,
    pub status: String,
    pub archived: bool,
}

pub fn select_auto_task(
    missions: &[TaskCandidate],
    selected_id: &str,
    active_tab: &str,
    task_filter: &str,
) -> Option<String> {
    let has_sel = !selected_id.is_empty();
    let sel_exists = has_sel && missions.iter().any(|m| m.id == selected_id);
    if active_tab != "task" || (has_sel && sel_exists) {
        return None;
    }
    let show_archived = task_filter == "archived";
    missions
        .iter()
        .filter(|m| m.archived == show_archived)
        .find(|m| {
            matches!(
                m.status.as_str(),
                "waiting_gate" | "running" | "repairing" | "verifying"
            )
        })
        .or_else(|| missions.iter().find(|m| m.archived == show_archived))
        .or_else(|| missions.first())
        .map(|m| m.id.clone())
}

pub fn select_first_pending_gate_task(
    missions: &[TaskCandidate],
    open_gate_task_ids: &[Option<String>],
) -> Option<String> {
    missions
        .iter()
        .find(|m| m.status == "waiting_gate")
        .map(|m| m.id.clone())
        .or_else(|| {
            open_gate_task_ids
                .iter()
                .find_map(|id| id.as_ref().filter(|s| !s.is_empty()).cloned())
        })
}

pub fn should_clear_stream(task_status: &str, turn_in_flight: bool) -> bool {
    let is_terminal = matches!(
        task_status,
        "done"
            | "succeeded"
            | "completed"
            | "failed"
            | "cancelled"
            | "canceled"
            | "paused"
            | "stagnated"
    );
    let is_non_streaming = !task_status.is_empty()
        && !matches!(task_status, "running" | "repairing" | "verifying")
        && !turn_in_flight;
    is_terminal || is_non_streaming
}

pub fn task_matches_filter(status: &str, filter: &str) -> bool {
    match filter {
        "active" => matches!(
            status,
            "running" | "repairing" | "verifying" | "waiting_gate" | "ready" | "queued_lease"
        ),
        "gates" | "waiting_gate" => status == "waiting_gate",
        "done" => matches!(status, "done" | "succeeded" | "completed"),
        "failed" => matches!(status, "failed" | "cancelled" | "canceled"),
        _ => true,
    }
}

pub fn is_terminal_task_status(status: &str) -> bool {
    matches!(
        status,
        "done" | "succeeded" | "passed" | "completed" | "failed" | "cancelled" | "canceled"
    )
}

pub fn mission_matches_sidebar_filter(
    title: &str,
    objective: &str,
    cwd: &str,
    status: &str,
    archived: bool,
    query_lower: &str,
    filter: &str,
) -> bool {
    let ok_q = query_lower.is_empty()
        || title.to_lowercase().contains(query_lower)
        || objective.to_lowercase().contains(query_lower)
        || cwd.to_lowercase().contains(query_lower);
    let ok_f = if filter == "archived" {
        archived
    } else {
        !archived && task_matches_filter(status, filter)
    };
    ok_q && ok_f
}
