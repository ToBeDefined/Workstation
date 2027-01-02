#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupervisorLifecycleError {
    InvalidState {
        reason: &'static str,
        message: String,
    },
}

pub fn pause_target_status(mode: &str) -> &'static str {
    pause_target_task_status(mode).as_str()
}

pub fn pause_target_task_status(mode: &str) -> workstation_domain::TaskStatus {
    if mode == "session" {
        workstation_domain::TaskStatus::Ready
    } else {
        workstation_domain::TaskStatus::Paused
    }
}

pub fn validate_pause_transition(
    task_id: &str,
    status: &str,
) -> Result<(), SupervisorLifecycleError> {
    if matches!(status, "done" | "failed" | "cancelled") {
        return Err(SupervisorLifecycleError::InvalidState {
            reason: "invalid_task_state",
            message: format!("task '{}' is '{}' and cannot be paused", task_id, status),
        });
    }
    Ok(())
}

pub fn validate_resume_transition(
    task_id: &str,
    status: &str,
) -> Result<(), SupervisorLifecycleError> {
    if status != "paused" {
        return Err(SupervisorLifecycleError::InvalidState {
            reason: "invalid_task_state",
            message: format!(
                "task '{}' is '{}' and cannot be resumed (must be paused)",
                task_id, status
            ),
        });
    }
    Ok(())
}

pub fn plan_retry_transition(
    task_id: &str,
    status: &str,
    attempt: i64,
    max_attempts: i64,
) -> Result<i64, SupervisorLifecycleError> {
    if !matches!(
        status,
        "failed" | "cancelled" | "stagnated" | "budget_exhausted"
    ) {
        return Err(SupervisorLifecycleError::InvalidState {
            reason: "invalid_task_state",
            message: format!(
                "task '{}' is '{}' and cannot be retried (must be failed, cancelled, stagnated, or budget_exhausted)",
                task_id, status
            ),
        });
    }
    let next_max_attempts = if attempt >= max_attempts {
        (attempt + 1).max(max_attempts + 1).clamp(1, 50)
    } else {
        max_attempts
    };
    Ok(next_max_attempts)
}

pub fn validate_archive_transition(
    task_id: &str,
    status: &str,
    turn_in_flight: bool,
) -> Result<(), SupervisorLifecycleError> {
    let is_active_status = matches!(
        status,
        "running" | "repairing" | "verifying" | "queued_lease" | "waiting_gate"
    );
    let is_terminal_status = matches!(
        status,
        "done" | "failed" | "cancelled" | "stagnated" | "budget_exhausted"
    );
    if is_active_status || (!is_terminal_status && turn_in_flight) {
        return Err(SupervisorLifecycleError::InvalidState {
            reason: "invalid_task_state",
            message: format!(
                "cannot archive active task '{}' in status '{}'; pause or cancel it first",
                task_id, status
            ),
        });
    }
    Ok(())
}

pub fn is_stagnated(repeat_fail: i64, tree_same: bool) -> bool {
    repeat_fail >= 3 || (tree_same && repeat_fail >= 2)
}

pub fn compute_stagnation_retry_max_attempts(attempt: i64, max_attempts: i64) -> i64 {
    (max_attempts + 10).max(attempt + 5)
}

pub fn compute_budget_continue_max_attempts(attempt: i64) -> i64 {
    attempt + 5
}

pub fn resolve_switched_driver_kind(
    target_driver_kind: &str,
    resolved_cmd: Option<&str>,
    allow_custom_override: bool,
) -> String {
    let is_acp = target_driver_kind.starts_with("acp");
    if is_acp {
        if !allow_custom_override {
            "acp-v1".into()
        } else if target_driver_kind == "acp" || target_driver_kind == "acp-v1" {
            format!("acp:{}", resolved_cmd.unwrap_or("claude-code-acp"))
        } else {
            target_driver_kind.to_string()
        }
    } else {
        "omp-rpc".into()
    }
}
