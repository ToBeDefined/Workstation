use crate::types::RpcResult;
use serde_json::Value;
use workstation_application::ports::TaskPatch;

/// Decode legacy Store callers at the boundary. As before, unknown and
/// mistyped fields are ignored and only explicit null clears nullable data.
pub(super) fn decode(value: Value) -> RpcResult<TaskPatch> {
    decode_patch(
        value,
        "task status cannot be mutated via patch_task; use Store::transition_task_status",
    )
}

pub(super) fn decode_transition(value: Value) -> RpcResult<TaskPatch> {
    decode_patch(
        value,
        "task status must be passed as a typed TaskStatus, not inside patch JSON",
    )
}

fn decode_patch(value: Value, status_error: &str) -> RpcResult<TaskPatch> {
    if value.get("status").is_some() {
        return Err(workstation_domain::DomainError::field_invalid("status", status_error).into());
    }
    let get = |key: &str| value.get(key);
    let string = |v: &Value| v.as_str().map(str::to_owned);
    let strings = |v: &Value| {
        v.as_array()
            .map(|items| items.iter().filter_map(string).collect())
    };
    Ok(TaskPatch {
        effective_cwd: get("effectiveCwd").and_then(string),
        workspace_mode: get("workspaceMode").and_then(string),
        worktree_repo_root: nullable(get("worktreeRepoRoot"), string),
        worktree_path: nullable(get("worktreePath"), string),
        attempt: get("attempt").and_then(Value::as_i64),
        spent_usd: get("spentUsd").and_then(Value::as_f64),
        thread_id: nullable(get("threadId"), string),
        active_run_id: nullable(get("activeRunId"), string),
        pool_slot_id: nullable(get("poolSlotId"), string),
        failure_sig: get("failureSig").and_then(string),
        repeat_fail_count: get("repeatFailCount").and_then(Value::as_i64),
        max_attempts: get("maxAttempts").and_then(Value::as_i64),
        title: get("title").and_then(string),
        verify_commands: get("verifyCommands").and_then(strings),
        protected_paths: get("protectedPaths").and_then(strings),
        budget_usd: nullable(get("budgetUsd"), Value::as_f64),
        archived_at: nullable(get("archivedAt"), Value::as_i64),
        plan_mode: get("planMode").and_then(Value::as_bool),
        plan_phase: nullable(get("planPhase"), string),
    })
}

fn nullable<T>(
    value: Option<&Value>,
    parse: impl FnOnce(&Value) -> Option<T>,
) -> Option<Option<T>> {
    match value? {
        Value::Null => Some(None),
        other => parse(other).map(Some),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn distinguishes_omission_clear_and_update() {
        let patch = decode(
            json!({"budgetUsd":null,"activeRunId":"run","threadId":false,
            "protectedPaths":["src", 42],"planMode":false,"archivedAt":0}),
        )
        .unwrap();
        assert_eq!(patch.budget_usd, Some(None));
        assert_eq!(patch.active_run_id, Some(Some("run".into())));
        assert_eq!(patch.thread_id, None);
        assert_eq!(patch.plan_phase, None);
        assert_eq!(patch.protected_paths, Some(vec!["src".into()]));
        assert_eq!(patch.archived_at, Some(Some(0)));
        assert_eq!(patch.plan_mode, Some(false));
        assert!(decode(json!({"status":null})).is_err());
    }
}
