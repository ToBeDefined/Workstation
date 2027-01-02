use super::scheduler::finalize_workflow_failed;
use crate::AppState;
use crate::types::{GateChoice, GateRecord, TaskRecord};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use workstation_application::workflow_policy::{
    WorkflowGateAction, decide_workflow_gate_resolution,
};
use workstation_domain::{WorkflowNodeSpec, WorkflowSpec};

pub(super) enum GateProcessOutcome {
    Continue,
    AbortRequested,
    TerminatedFailed,
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn process_resolved_gates(
    state: &Arc<AppState>,
    task_id: &str,
    spec: &WorkflowSpec,
    spec_by_id: &HashMap<String, WorkflowNodeSpec>,
    rt: &Arc<crate::supervisor::TaskRuntime>,
    rows: &mut Vec<Value>,
    rows_dirty: &mut bool,
) -> GateProcessOutcome {
    // Consume resolved unconsumed gates via SQL consumed_at IS NULL (no meta keys, no history scans).
    let resolved_gates = state
        .store
        .list_unconsumed_resolved_gates(
            task_id,
            &["workflow_node_failed", "workflow_approval", "budget"],
        )
        .await;
    for (g, ctx) in resolved_gates {
        if rt.flags.cancel_requested.load(Ordering::SeqCst)
            || rt.cancel_signal.load(Ordering::SeqCst)
        {
            break;
        }
        match g.kind.as_str() {
            "workflow_node_failed" | "workflow_approval" => {
                let nid = ctx
                    .get("nodeId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let Some(n) = spec_by_id.get(&nid).cloned() else {
                    state
                        .store
                        .mark_gates_consumed(std::slice::from_ref(&g.id))
                        .await
                        .ok();
                    continue;
                };
                if *rows_dirty {
                    *rows = state.store.list_workflow_nodes(task_id).await;
                    *rows_dirty = false;
                }
                let Some(row) = rows
                    .iter()
                    .find(|r| r.get("nodeId").and_then(Value::as_str) == Some(nid.as_str()))
                else {
                    state
                        .store
                        .mark_gates_consumed(std::slice::from_ref(&g.id))
                        .await
                        .ok();
                    continue;
                };
                if row.get("status").and_then(Value::as_str) != Some("waiting_gate") {
                    state
                        .store
                        .mark_gates_consumed(std::slice::from_ref(&g.id))
                        .await
                        .ok();
                    continue;
                }
                let row_att = row.get("attempt").and_then(Value::as_i64).unwrap_or(0);
                let ctx_att = ctx
                    .get("nodeAttempt")
                    .and_then(Value::as_i64)
                    .unwrap_or(row_att);
                if ctx_att != row_att {
                    state
                        .store
                        .mark_gates_consumed(std::slice::from_ref(&g.id))
                        .await
                        .ok();
                    continue;
                }

                let prev = row.get("summary").and_then(Value::as_str).unwrap_or("");
                match decide_workflow_gate_resolution(
                    &g.kind,
                    g.choice.as_deref().unwrap_or(""),
                    &n.title,
                    prev,
                    0.0,
                ) {
                    WorkflowGateAction::ApproveNode => {
                        state
                            .store
                            .upsert_workflow_node(
                                task_id,
                                &nid,
                                &n.title,
                                &n.kind,
                                "done",
                                None,
                                "人工审批门禁已通过，继续下游",
                                None,
                            )
                            .await
                            .ok();
                        state
                            .store
                            .upsert_hypothesis(
                                task_id,
                                &format!("wf_{}", nid),
                                &format!("人工审批节点「{}」已获批准", n.title),
                                "supported",
                                "人工审批通过",
                            )
                            .await
                            .ok();
                        state
                            .store
                            .record_task_event(
                                task_id,
                                None,
                                "workflow_node_done",
                                json!({
                                    "nodeId": nid,
                                    "kind": n.kind,
                                    "attempt": row_att,
                                    "approval": true,
                                    "summary": "人工审批门禁已通过"
                                }),
                            )
                            .await;
                        state
                            .store
                            .record_task_event(
                                task_id,
                                None,
                                "workflow_gate_consumed",
                                json!({ "gateId": g.id, "nodeId": nid, "action": "approve" }),
                            )
                            .await;
                        state
                            .store
                            .mark_gates_consumed(std::slice::from_ref(&g.id))
                            .await
                            .ok();
                        *rows_dirty = true;
                    }
                    WorkflowGateAction::SkipApprovalNode => {
                        state
                            .store
                            .upsert_workflow_node(
                                task_id,
                                &nid,
                                &n.title,
                                &n.kind,
                                "skipped",
                                None,
                                "人工知情跳过此审批门禁",
                                None,
                            )
                            .await
                            .ok();
                        state
                            .store
                            .record_task_event(
                                task_id,
                                None,
                                "workflow_gate_consumed",
                                json!({ "gateId": g.id, "nodeId": nid, "action": "skip_node" }),
                            )
                            .await;
                        state
                            .store
                            .mark_gates_consumed(std::slice::from_ref(&g.id))
                            .await
                            .ok();
                        *rows_dirty = true;
                    }
                    WorkflowGateAction::RejectApprovalNode {
                        node_summary,
                        workflow_reason,
                    } => {
                        state
                            .store
                            .mark_gates_consumed(std::slice::from_ref(&g.id))
                            .await
                            .ok();
                        state
                            .store
                            .upsert_workflow_node(
                                task_id,
                                &nid,
                                &n.title,
                                &n.kind,
                                "failed",
                                None,
                                &node_summary,
                                None,
                            )
                            .await
                            .ok();
                        finalize_workflow_failed(state, task_id, spec, &nid, &workflow_reason, rt)
                            .await;
                        return GateProcessOutcome::TerminatedFailed;
                    }
                    WorkflowGateAction::RetryFailedNode => {
                        state
                            .store
                            .upsert_workflow_node(
                                task_id,
                                &nid,
                                &n.title,
                                &n.kind,
                                "pending",
                                None,
                                "人工批准重试此节点",
                                None,
                            )
                            .await
                            .ok();
                        state
                            .store
                            .record_task_event(
                                task_id,
                                None,
                                "workflow_gate_consumed",
                                json!({ "gateId": g.id, "nodeId": nid, "action": "retry_node" }),
                            )
                            .await;
                        state
                            .store
                            .mark_gates_consumed(std::slice::from_ref(&g.id))
                            .await
                            .ok();
                        *rows_dirty = true;
                    }
                    WorkflowGateAction::SkipFailedNode => {
                        state
                            .store
                            .upsert_workflow_node(
                                task_id,
                                &nid,
                                &n.title,
                                &n.kind,
                                "skipped",
                                None,
                                "人工批准跳过此节点继续下游",
                                None,
                            )
                            .await
                            .ok();
                        state
                            .store
                            .record_task_event(
                                task_id,
                                None,
                                "workflow_gate_consumed",
                                json!({ "gateId": g.id, "nodeId": nid, "action": "skip_node" }),
                            )
                            .await;
                        state
                            .store
                            .mark_gates_consumed(std::slice::from_ref(&g.id))
                            .await
                            .ok();
                        *rows_dirty = true;
                    }
                    WorkflowGateAction::FailWorkflowFromNode { workflow_reason } => {
                        state
                            .store
                            .mark_gates_consumed(std::slice::from_ref(&g.id))
                            .await
                            .ok();
                        state
                            .store
                            .upsert_workflow_node(
                                task_id,
                                &nid,
                                &n.title,
                                &n.kind,
                                "failed",
                                None,
                                "人工裁决标记失败并终止工作流",
                                None,
                            )
                            .await
                            .ok();
                        finalize_workflow_failed(state, task_id, spec, &nid, &workflow_reason, rt)
                            .await;
                        return GateProcessOutcome::TerminatedFailed;
                    }
                    WorkflowGateAction::AbortWorkflow {
                        record_consumed_event,
                    } => {
                        state
                            .store
                            .mark_gates_consumed(std::slice::from_ref(&g.id))
                            .await
                            .ok();
                        if record_consumed_event {
                            state
                                .store
                                .record_task_event(
                                    task_id,
                                    None,
                                    "workflow_gate_consumed",
                                    json!({ "gateId": g.id, "nodeId": nid, "action": "abort" }),
                                )
                                .await;
                        }
                        rt.flags.cancel_requested.store(true, Ordering::SeqCst);
                        rt.set_cancel(true);
                        return GateProcessOutcome::AbortRequested;
                    }
                    _ => continue,
                }
            }
            "budget" => {
                if !ctx
                    .get("workflowBudget")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    state
                        .store
                        .mark_gates_consumed(std::slice::from_ref(&g.id))
                        .await
                        .ok();
                    continue;
                }
                let current_b = state
                    .store
                    .get_task(task_id)
                    .await
                    .ok()
                    .flatten()
                    .and_then(|t| t.budget_usd)
                    .unwrap_or(0.0);
                match decide_workflow_gate_resolution(
                    "budget",
                    g.choice.as_deref().unwrap_or(""),
                    "",
                    "",
                    current_b,
                ) {
                    WorkflowGateAction::IncreaseBudget { next_budget_usd } => {
                        state
                            .store
                            .patch_task(task_id, json!({ "budgetUsd": next_budget_usd }))
                            .await
                            .ok();
                        state
                            .store
                            .mark_gates_consumed(std::slice::from_ref(&g.id))
                            .await
                            .ok();
                    }
                    WorkflowGateAction::AbortWorkflow { .. } => {
                        state
                            .store
                            .mark_gates_consumed(std::slice::from_ref(&g.id))
                            .await
                            .ok();
                        rt.flags.cancel_requested.store(true, Ordering::SeqCst);
                        rt.set_cancel(true);
                        return GateProcessOutcome::AbortRequested;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    GateProcessOutcome::Continue
}

pub(super) async fn maybe_open_budget_gate(
    state: &Arc<AppState>,
    task_id: &str,
    parent_task_now: Option<&TaskRecord>,
    child_spent: f64,
    open_parent_gates: &[GateRecord],
) -> (bool, bool) {
    let budget_exceeded = parent_task_now
        .and_then(|t| t.budget_usd)
        .map(|b| child_spent >= b)
        .unwrap_or(false);
    let has_open_budget_gate = open_parent_gates.iter().any(|g| g.kind == "budget");
    let mut created_open_gate = false;
    if budget_exceeded && !has_open_budget_gate {
        let b = parent_task_now.and_then(|t| t.budget_usd).unwrap_or(0.0);
        let last_base = state.store.last_workflow_budget_gate_base(task_id).await;
        let already_asked_for_b = last_base.map(|lb| (lb - b).abs() < 1e-9).unwrap_or(false);
        if !already_asked_for_b {
            let g_res = state
                .store
                .create_gate(
                    Some(task_id.to_string()),
                    "budget",
                    "工作流累计成本已达预算上限",
                    &format!(
                        "当前子任务累计花费 ${:.4}，父工作流预算上限 ${:.4}。已暂停调度新的待执行节点（执行中节点不受影响）。可选择追加预算或终止工作流。",
                        child_spent, b
                    ),
                    "medium",
                    &json!({ "kind": "workflow_budget", "spentUsd": child_spent, "budgetUsd": b }),
                    vec![
                        GateChoice {
                            id: "continue_more".into(),
                            label: "追加一倍预算继续".into(),
                            rule_prefixes: Vec::new(),
                        },
                        GateChoice {
                            id: "abort".into(),
                            label: "终止整个工作流".into(),
                            rule_prefixes: Vec::new(),
                        },
                    ],
                    Some("continue_more".into()),
                    json!({ "workflowBudget": true, "budgetBase": b }),
                    Some(format!("wf-budget:{}:{:x}", task_id, b.to_bits())),
                )
                .await;
            if let Ok((g, _)) = g_res {
                created_open_gate = true;
                state.hub.publish_push(
                    "overview",
                    json!({
                        "reason": "workflow_budget_gate",
                        "gateId": g.id,
                        "taskId": task_id
                    }),
                );
            }
        }
    }
    (budget_exceeded, created_open_gate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::Supervisor;
    use crate::supervisor::test_support::{create_test_task, make_test_state_with};

    #[tokio::test]
    async fn maybe_open_budget_gate_opens_once_when_spent_reaches_budget() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor).await;
        let mut task = create_test_task(&state, "workflow", &ws_dir, "omp-rpc").await;
        task.budget_usd = Some(5.0);

        let (exceeded, created) =
            maybe_open_budget_gate(&state, &task.id, Some(&task), 5.5, &[]).await;
        assert!(exceeded);
        assert!(created);

        let open = state
            .store
            .list_gates(Some("open".into()), Some(task.id.clone()), 10)
            .await
            .unwrap();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].kind, "budget");

        let (exceeded2, created2) =
            maybe_open_budget_gate(&state, &task.id, Some(&task), 5.5, &open).await;
        assert!(exceeded2);
        assert!(!created2);
    }
}
