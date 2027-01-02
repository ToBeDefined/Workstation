use super::*;

#[allow(clippy::too_many_arguments)]
pub(in crate::workflow) async fn try_complete_workflow(
    state: &Arc<AppState>,
    task_id: &str,
    spec: &WorkflowSpec,
    rows_now: &[Value],
    running_len: usize,
    has_open_now: bool,
    cached_graph_version: i64,
    rt: &Arc<crate::supervisor::TaskRuntime>,
) -> CompletionCheck {
    if !should_mark_workflow_done(spec, rows_now, running_len, has_open_now) {
        return CompletionCheck::InProgress;
    }
    // Re-check graph version and pending reactivation before persisting terminal `done`
    // so a concurrent workflow.mutate/apply landing during completion evaluation is
    // executed immediately rather than overwritten with `done`.
    let latest_gv = state.store.get_workflow_graph_version(task_id).await;
    if latest_gv != cached_graph_version || rt.has_pending_restart() {
        return CompletionCheck::NeedsReloop;
    }
    sync_plan(&state.store, task_id, spec, rows_now).await;
    let done_cnt = rows_now
        .iter()
        .filter(|r| r.get("status").and_then(Value::as_str) == Some("done"))
        .count();
    state
        .store
        .upsert_work_unit(
            task_id,
            &format!("wf_{}", task_id),
            "工作流编排完成",
            "done",
        )
        .await
        .ok();
    state
        .store
        .transition_task_status_with_patch(
            task_id,
            TaskStatus::Done,
            json!({ "activeRunId": Value::Null }),
            None,
        )
        .await
        .ok();
    let summary = format!(
        "工作流「{}」（图 v{}）已完成：{} 个节点完成，{} 个跳过",
        spec.name.clone().unwrap_or_default(),
        spec.graph_version,
        done_cnt,
        spec.nodes.len().saturating_sub(done_cnt)
    );
    state
        .store
        .append_task_done(
            task_id,
            None,
            workstation_protocol::TaskDonePayload::new(summary)
                .with_graph_version(spec.graph_version),
        )
        .await
        .ok();
    state.hub.publish_push(
        "overview",
        json!({ "reason": workstation_protocol::event::TASK_DONE_KIND, "taskId": task_id }),
    );
    CompletionCheck::Completed
}

pub(in crate::workflow) async fn apply_node_failure_policy(
    state: &Arc<AppState>,
    task_id: &str,
    node: &WorkflowNodeSpec,
    attempt: i64,
    child_task_id: Option<&str>,
    summary: &str,
    infra_busy: bool,
) -> FailureOutcome {
    match decide_node_failure_policy(node, attempt, summary, infra_busy) {
        NodeFailureDecision::AutoRetry {
            max_auto_retry,
            message,
        } => {
            state
                .store
                .upsert_workflow_node(
                    task_id,
                    &node.id,
                    &node.title,
                    &node.kind,
                    "pending",
                    child_task_id,
                    &message,
                    None,
                )
                .await
                .ok();
            state
                .store
                .record_task_event(
                    task_id,
                    None,
                    "workflow_node_auto_retry",
                    json!({
                        "nodeId": node.id,
                        "failedAttempt": attempt,
                        "autoRetryIndex": attempt,
                        "maxAutoRetry": max_auto_retry,
                        "summary": summary,
                    }),
                )
                .await;
            FailureOutcome::Handled
        }
        NodeFailureDecision::SkipByPolicy { optional, message } => {
            state
                .store
                .upsert_workflow_node(
                    task_id,
                    &node.id,
                    &node.title,
                    &node.kind,
                    "skipped",
                    child_task_id,
                    &message,
                    None,
                )
                .await
                .ok();
            state
                .store
                .record_task_event(
                    task_id,
                    None,
                    "workflow_node_skipped_by_policy",
                    json!({ "nodeId": node.id, "attempt": attempt, "optional": optional }),
                )
                .await;
            FailureOutcome::Handled
        }
        NodeFailureDecision::TerminateWorkflow { reason } => {
            FailureOutcome::TerminateWorkflow(reason)
        }
        NodeFailureDecision::OpenFailureGate {
            title,
            risk_class,
            choices,
        } => {
            // Persist waiting_gate before creating the open gate so any concurrent reader
            // observing the gate immediately sees the node in waiting_gate status.
            state
                .store
                .upsert_workflow_node(
                    task_id,
                    &node.id,
                    &node.title,
                    &node.kind,
                    "waiting_gate",
                    child_task_id,
                    summary,
                    None,
                )
                .await
                .ok();
            let created = state
                .store
                .create_gate(
                    Some(task_id.to_string()),
                    "workflow_node_failed",
                    &title,
                    summary,
                    risk_class,
                    &json!({ "kind": "workflow_node_failed", "nodeId": node.id, "attempt": attempt }),
                    choices,
                    Some("retry_node".into()),
                    json!({ "nodeId": node.id, "nodeAttempt": attempt }),
                    Some(format!("wfnf:{}:{}:a{}", task_id, node.id, attempt)),
                )
                .await;
            if let Ok((g, _)) = created {
                state.hub.publish_push(
                    "overview",
                    json!({ "reason": "workflow_node_failed", "gateId": g.id, "taskId": task_id }),
                );
            }
            FailureOutcome::Handled
        }
    }
}

pub(in crate::workflow) async fn finalize_workflow_failed(
    state: &Arc<AppState>,
    task_id: &str,
    spec: &WorkflowSpec,
    failed_node_id: &str,
    reason: &str,
    rt: &Arc<crate::supervisor::TaskRuntime>,
) {
    rt.set_cancel(true);
    let rows = state.store.list_workflow_nodes(task_id).await;
    for r in &rows {
        let nid = r.get("nodeId").and_then(Value::as_str).unwrap_or("");
        let st = r.get("status").and_then(Value::as_str).unwrap_or("");
        if nid.is_empty() || matches!(st, "done" | "skipped" | "removed") {
            continue;
        }
        let title = r.get("title").and_then(Value::as_str).unwrap_or(nid);
        let kind = r.get("kind").and_then(Value::as_str).unwrap_or("command");
        if nid == failed_node_id {
            state
                .store
                .upsert_workflow_node(
                    task_id,
                    nid,
                    title,
                    kind,
                    "failed",
                    None,
                    &truncate_chars(reason, 1400),
                    None,
                )
                .await
                .ok();
        } else {
            if st == "running"
                && let Some(cid) = r.get("childTaskId").and_then(Value::as_str)
            {
                state.supervisor.cancel_task(state, cid).await.ok();
            }
            state
                .store
                .upsert_workflow_node(
                    task_id,
                    nid,
                    title,
                    kind,
                    "skipped",
                    None,
                    &format!("因工作流失败终止而未执行：{}", truncate_chars(reason, 200)),
                    None,
                )
                .await
                .ok();
        }
    }
    state
        .store
        .cancel_open_workflow_gates(task_id, "工作流已失败终止")
        .await
        .ok();
    let summary = format!("工作流未通过终止：{}", reason);
    state
        .store
        .transition_task_status_with_patch(
            task_id,
            TaskStatus::Failed,
            json!({ "activeRunId": Value::Null }),
            None,
        )
        .await
        .ok();
    state
        .store
        .record_task_event(
            task_id,
            None,
            "task_failed",
            json!({
                "summary": summary,
                "failedNodeId": failed_node_id,
                "graphVersion": spec.graph_version,
            }),
        )
        .await;
    state.hub.publish_push(
        "overview",
        json!({ "reason": "task_failed", "taskId": task_id }),
    );
}
