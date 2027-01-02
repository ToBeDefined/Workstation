use super::*;

#[allow(clippy::too_many_arguments)]
pub(in crate::workflow) async fn drain_and_apply_outcomes(
    state: &Arc<AppState>,
    task_id: &str,
    spec: &WorkflowSpec,
    spec_by_id: &HashMap<String, WorkflowNodeSpec>,
    rt: &Arc<crate::supervisor::TaskRuntime>,
    running: &mut HashMap<String, RunningNode>,
    pending_outcome: &mut Option<NodeOutcome>,
    out_rx: &mut mpsc::UnboundedReceiver<NodeOutcome>,
    rows: &mut Vec<Value>,
    rows_dirty: &mut bool,
) -> DrainOutcome {
    // Drain node outcomes; ignore stale outcomes (node retried, cancelled or removed meanwhile).
    let mut outcomes = Vec::new();
    if let Some(first) = pending_outcome.take() {
        outcomes.push(first);
    }
    while let Ok(out) = out_rx.try_recv() {
        outcomes.push(out);
    }
    for out in outcomes {
        running.remove(&out.node_id);
        rt.node_cancels.lock().remove(&out.node_id);
        let Some(node) = spec_by_id.get(&out.node_id) else {
            continue;
        };
        if *rows_dirty {
            *rows = state.store.list_workflow_nodes(task_id).await;
            *rows_dirty = false;
        }
        let cur_row = rows
            .iter()
            .find(|r| r.get("nodeId").and_then(Value::as_str) == Some(out.node_id.as_str()));
        let (cur_st, cur_att) = cur_row
            .as_ref()
            .map(|r| {
                (
                    r.get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    r.get("attempt").and_then(Value::as_i64).unwrap_or(0),
                )
            })
            .unwrap_or_default();
        if cur_st != "running" || cur_att != out.attempt {
            state
                .store
                .record_task_event(
                    task_id,
                    None,
                    "workflow_stale_outcome_ignored",
                    json!({
                        "nodeId": out.node_id,
                        "outcomeAttempt": out.attempt,
                        "currentStatus": cur_st,
                        "currentAttempt": cur_att
                    }),
                )
                .await;
            continue;
        }

        let mut updated_rows: Option<Vec<Value>> = None;
        if out.cancelled {
            state
                .store
                .upsert_workflow_node(
                    task_id,
                    &out.node_id,
                    &node.title,
                    &node.kind,
                    "cancelled",
                    out.child_task_id.as_deref(),
                    &out.summary,
                    None,
                )
                .await
                .ok();
            state
                .store
                .record_task_event(
                    task_id,
                    None,
                    "workflow_node_cancelled",
                    json!({ "nodeId": out.node_id, "summary": out.summary }),
                )
                .await;
        } else if out.ok {
            if let Ok(r) = state
                .store
                .complete_workflow_node_ok(
                    task_id,
                    &out.node_id,
                    &node.title,
                    &node.kind,
                    out.child_task_id.as_deref(),
                    &out.summary,
                    out.attempt,
                )
                .await
            {
                updated_rows = Some(r);
            }
        } else {
            state
                .store
                .upsert_hypothesis(
                    task_id,
                    &format!("wf_{}", out.node_id),
                    &format!("工作流节点「{}」本轮尝试可达成", node.title),
                    "rejected",
                    &out.summary,
                )
                .await
                .ok();
            state
                .store
                .record_task_event(
                    task_id,
                    None,
                    "workflow_node_failed",
                    json!({
                        "nodeId": out.node_id,
                        "infraBusy": out.infra_busy,
                        "attempt": out.attempt,
                        "summary": out.summary
                    }),
                )
                .await;
            match apply_node_failure_policy(
                state,
                task_id,
                node,
                out.attempt,
                out.child_task_id.as_deref(),
                &out.summary,
                out.infra_busy,
            )
            .await
            {
                FailureOutcome::Handled => {}
                FailureOutcome::TerminateWorkflow(reason) => {
                    finalize_workflow_failed(state, task_id, spec, &node.id, &reason, rt).await;
                    return DrainOutcome::TerminatedFailed;
                }
            }
        }
        *rows = match updated_rows {
            Some(r) => r,
            None => state.store.list_workflow_nodes(task_id).await,
        };
        *rows_dirty = false;
        sync_plan(&state.store, task_id, spec, rows).await;
        state.hub.publish_push(
            "overview",
            json!({ "reason": "workflow_progress", "taskId": task_id }),
        );
    }
    DrainOutcome::Continue
}
