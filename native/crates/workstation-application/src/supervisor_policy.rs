use serde_json::Value;
use workstation_domain::model::truncate_chars;

mod gate;
mod lifecycle;
mod prompts;

#[cfg(test)]
mod tests;

pub use gate::{
    build_choices_from_acp, build_omp_permission_choices, classify_ui_dialog_is_permission,
    contains_shell_control_or_subshell, extract_command_candidates, first_command_token,
    is_allow_choice, looks_allow, looks_reject, pick_acp_option, pick_omp_option, risk_severity,
};

pub use lifecycle::{
    SupervisorLifecycleError, compute_budget_continue_max_attempts,
    compute_stagnation_retry_max_attempts, is_stagnated, pause_target_status,
    pause_target_task_status, plan_retry_transition, resolve_switched_driver_kind,
    validate_archive_transition, validate_pause_transition, validate_resume_transition,
};

pub use prompts::{
    build_plan_approved_prompt, build_plan_mode_prompt, build_repair_prompt, build_turn_prompt,
    is_in_planning_phase, is_plan_write_blocked, parse_verify_commands_from_note, partition_steers,
};

pub fn truncate_json(v: &Value, max_chars: usize) -> Value {
    let s = serde_json::to_string(v).unwrap_or_default();
    if s.len() <= max_chars {
        return v.clone();
    }
    Value::String(truncate_chars(&s, max_chars))
}

pub fn short6(s: &str) -> String {
    let v: Vec<char> = s.chars().rev().take(6).collect();
    v.into_iter().rev().collect()
}

pub fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

pub fn char_prefix_bytes(s: &str, max_bytes: usize) -> &str {
    &s[..floor_char_boundary(s, max_bytes.min(s.len()))]
}
