use super::executor::{
    CANCEL_MIRROR_WAKEUPS, NodeExecutionRequest, NodeOutcome, ParentContext, WorkflowNodeExecutor,
    resolve_node_cwd,
};
use crate::AppState;
use crate::types::{GateChoice, truncate_chars};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;
use workstation_application::workflow_policy::{
    NodeFailureDecision, build_plan_work_units, decide_node_failure_policy, interpolate_text,
    is_node_ready_to_schedule, should_mark_workflow_done,
};
use workstation_domain::{TaskStatus, WorkflowNodeSpec, WorkflowSpec};

pub(super) struct RunningNode {
    pub target_cwd: String,
}

pub(super) enum DrainOutcome {
    Continue,
    TerminatedFailed,
}

pub(super) enum CompletionCheck {
    Completed,
    NeedsReloop,
    InProgress,
}

pub(in crate::workflow) enum FailureOutcome {
    Handled,
    TerminateWorkflow(String),
}

pub(super) async fn sync_plan(
    store: &crate::store::Store,
    parent_id: &str,
    spec: &WorkflowSpec,
    rows: &[Value],
) {
    let units = build_plan_work_units(spec, rows);
    store.upsert_work_units_batch(parent_id, units).await.ok();
}

pub(super) async fn handle_workflow_cancellation(
    state: &Arc<AppState>,
    task_id: &str,
    rt: &Arc<crate::supervisor::TaskRuntime>,
) {
    rt.set_cancel(true);
    for r in state.store.list_workflow_nodes(task_id).await.iter() {
        if r.get("status").and_then(Value::as_str) == Some("running") {
            if let Some(cid) = r.get("childTaskId").and_then(Value::as_str) {
                state.supervisor.cancel_task(state, cid).await.ok();
            }
            let nid = r.get("nodeId").and_then(Value::as_str).unwrap_or("");
            let nt = r.get("title").and_then(Value::as_str).unwrap_or(nid);
            let nk = r.get("kind").and_then(Value::as_str).unwrap_or("agent");
            if !nid.is_empty() {
                state
                    .store
                    .upsert_workflow_node(
                        task_id,
                        nid,
                        nt,
                        nk,
                        "cancelled",
                        None,
                        "工作流已取消",
                        None,
                    )
                    .await
                    .ok();
            }
        }
    }
    state
        .store
        .cancel_open_workflow_gates(task_id, "工作流已取消")
        .await
        .ok();
    state
        .store
        .transition_task_status(task_id, TaskStatus::Cancelled, Some("task_cancelled"))
        .await
        .ok();
    state.hub.publish_push(
        "overview",
        json!({ "reason": "task_cancelled", "taskId": task_id }),
    );
}

mod complete;
mod drain;
mod schedule;

pub(super) use complete::finalize_workflow_failed;
pub(in crate::workflow) use complete::{apply_node_failure_policy, try_complete_workflow};
pub(in crate::workflow) use drain::drain_and_apply_outcomes;
pub(in crate::workflow) use schedule::schedule_ready_nodes;

#[cfg(test)]
mod tests;
