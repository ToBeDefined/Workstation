use super::*;

#[allow(clippy::too_many_arguments)]
pub(in crate::workflow) async fn schedule_ready_nodes(
    state: &Arc<AppState>,
    task_id: &str,
    spec: &WorkflowSpec,
    rt: &Arc<crate::supervisor::TaskRuntime>,
    executor: &Arc<dyn WorkflowNodeExecutor>,
    out_tx: &mpsc::UnboundedSender<NodeOutcome>,
    base_cwd: &str,
    pctx: &ParentContext,
    max_parallel: usize,
    rows: &[Value],
    rows_dirty: &mut bool,
    status_map: &mut HashMap<String, (String, i64)>,
    running: &mut HashMap<String, RunningNode>,
    directives_md: &str,
    queued_attachments: &[crate::types::PromptAttachment],
    queued_steer_ids: &[String],
    delivered_steer_ids: &mut Vec<String>,
) -> bool {
    let mut created_open_gate = false;
    for n in &spec.nodes {
        if !is_node_ready_to_schedule(n, running.contains_key(&n.id), status_map) {
            continue;
        }
        let att = status_map.get(&n.id).map(|x| x.1).unwrap_or(0);

        if n.kind == "gate" {
            let new_attempt = att + 1;
            let goal_txt = n.goal.clone().unwrap_or_default();
            let summary_txt = if goal_txt.trim().is_empty() {
                format!(
                    "请审阅「{}」前置成果后决定是否放行下游。批准后本节点完成并继续；知情跳过将记录审计；驳回将终止工作流并标记失败。",
                    n.title
                )
            } else {
                interpolate_text(&goal_txt, &pctx.objective, base_cwd, &n.id, &n.title)
            };
            // Persist waiting_gate before creating the open gate so concurrent readers
            // never observe an open workflow_approval gate while the node is still pending.
            state
                .store
                .upsert_workflow_node(
                    task_id,
                    &n.id,
                    &n.title,
                    &n.kind,
                    "waiting_gate",
                    None,
                    "等待人工审批门禁裁决",
                    Some(new_attempt),
                )
                .await
                .ok();
            let created = state
                .store
                .create_gate(
                    Some(task_id.to_string()),
                    "workflow_approval",
                    &format!("审批门禁：{}", n.title),
                    &summary_txt,
                    "medium",
                    &json!({ "kind": "workflow_approval", "nodeId": n.id }),
                    vec![
                        GateChoice {
                            id: "approve".into(),
                            label: "批准通过，继续下游".into(),
                            rule_prefixes: Vec::new(),
                        },
                        GateChoice {
                            id: "skip_node".into(),
                            label: "知情跳过此审批并继续".into(),
                            rule_prefixes: Vec::new(),
                        },
                        GateChoice {
                            id: "reject".into(),
                            label: "驳回并终止工作流（标记失败）".into(),
                            rule_prefixes: Vec::new(),
                        },
                    ],
                    Some("approve".into()),
                    json!({ "nodeId": n.id, "nodeAttempt": new_attempt, "workflowApproval": true }),
                    Some(format!("wfap:{}:{}:a{}", task_id, n.id, new_attempt)),
                )
                .await;
            match created {
                Ok((g, _)) => {
                    created_open_gate = true;
                    *rows_dirty = true;
                    status_map.insert(n.id.clone(), ("waiting_gate".into(), new_attempt));
                    state
                        .store
                        .record_task_event(
                            task_id,
                            None,
                            "workflow_approval_requested",
                            json!({ "nodeId": n.id, "gateId": g.id, "attempt": new_attempt }),
                        )
                        .await;
                    state.hub.publish_push(
                        "overview",
                        json!({
                            "reason": "workflow_approval_gate",
                            "gateId": g.id,
                            "taskId": task_id,
                            "nodeId": n.id
                        }),
                    );
                }
                Err(e) => {
                    state
                        .store
                        .upsert_workflow_node(
                            task_id,
                            &n.id,
                            &n.title,
                            &n.kind,
                            "pending",
                            None,
                            "",
                            Some(att),
                        )
                        .await
                        .ok();
                    eprintln!("workflow approval gate create failed: {}", e.message);
                }
            }
            continue;
        }

        if running.len() >= max_parallel {
            continue;
        }
        let target_cwd_s = match resolve_node_cwd(n.cwd.as_deref(), base_cwd) {
            Ok(p) => p.to_string_lossy().into_owned(),
            Err(e) => {
                let new_attempt = att + 1;
                state
                    .store
                    .upsert_workflow_node(
                        task_id,
                        &n.id,
                        &n.title,
                        &n.kind,
                        "failed",
                        None,
                        &e,
                        Some(new_attempt),
                    )
                    .await
                    .ok();
                status_map.insert(n.id.clone(), ("failed".into(), new_attempt));
                state
                    .store
                    .record_task_event(
                        task_id,
                        None,
                        "workflow_node_finished",
                        json!({
                            "nodeId": n.id,
                            "ok": false,
                            "summary": e,
                            "attempt": new_attempt
                        }),
                    )
                    .await;
                continue;
            }
        };
        if running.values().any(|r| r.target_cwd == target_cwd_s) {
            // Conflict domain: two concurrently executing nodes must not mutate the same target directory.
            continue;
        }

        let mut ups: Vec<String> = Vec::new();
        for d in &n.depends_on {
            if let Some(r) = rows
                .iter()
                .find(|r| r.get("nodeId").and_then(Value::as_str) == Some(d.as_str()))
                && let Some(sm) = r
                    .get("summary")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
            {
                ups.push(format!("- {}: {}", d, truncate_chars(sm, 1600)));
            }
        }
        let upstream_md = ups.join("\n");
        let prev_summary = rows
            .iter()
            .find(|r| r.get("nodeId").and_then(Value::as_str) == Some(n.id.as_str()))
            .and_then(|r| r.get("summary").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();

        let new_attempt = att + 1;
        state
            .store
            .upsert_workflow_node(
                task_id,
                &n.id,
                &n.title,
                &n.kind,
                "running",
                None,
                "",
                Some(new_attempt),
            )
            .await
            .ok();
        *rows_dirty = true;
        running.insert(
            n.id.clone(),
            RunningNode {
                target_cwd: target_cwd_s,
            },
        );

        let exec_c = executor.clone();
        let n_clone = n.clone();
        let bcwd = base_cwd.to_string();
        let pctx_c = pctx.clone();
        let (dirs_c, atts_c) =
            if n.kind == "agent" && (!directives_md.is_empty() || !queued_attachments.is_empty()) {
                if delivered_steer_ids.is_empty() {
                    *delivered_steer_ids = queued_steer_ids.to_vec();
                }
                (directives_md.to_string(), queued_attachments.to_vec())
            } else {
                (String::new(), Vec::new())
            };
        let tx_c = out_tx.clone();
        let tid_c = task_id.to_string();
        let (node_cancel_tx, mut node_cancel_rx) = tokio::sync::watch::channel(false);
        rt.node_cancels.lock().insert(n.id.clone(), node_cancel_tx);
        let mut parent_cancel_rx = rt.cancel_tx.subscribe();
        let initial_cancel = rt.cancel_signal.load(Ordering::SeqCst);
        let eff_cancel = Arc::new(AtomicBool::new(initial_cancel));
        let (eff_cancel_tx, eff_cancel_rx) = tokio::sync::watch::channel(initial_cancel);
        let eff_c_rel = eff_cancel.clone();
        let (done_tx, mut done_rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            if eff_c_rel.load(Ordering::SeqCst) {
                return;
            }
            tokio::select! {
                _ = &mut done_rx => {}
                _ = crate::wait_for_true(&mut parent_cancel_rx) => {
                    CANCEL_MIRROR_WAKEUPS.fetch_add(1, Ordering::Relaxed);
                    eff_c_rel.store(true, Ordering::SeqCst);
                    let _ = eff_cancel_tx.send(true);
                }
                _ = crate::wait_for_true(&mut node_cancel_rx) => {
                    CANCEL_MIRROR_WAKEUPS.fetch_add(1, Ordering::Relaxed);
                    eff_c_rel.store(true, Ordering::SeqCst);
                    let _ = eff_cancel_tx.send(true);
                }
            }
        });
        tokio::spawn(async move {
            let out = exec_c
                .execute_node(NodeExecutionRequest {
                    parent_task_id: tid_c,
                    node: n_clone,
                    attempt: new_attempt,
                    base_cwd: bcwd,
                    upstream_md,
                    prev_summary,
                    directives_md: dirs_c,
                    attachments: atts_c,
                    parent_context: pctx_c,
                    cancel: eff_cancel,
                    cancel_rx: eff_cancel_rx,
                })
                .await;
            let _ = done_tx.send(());
            let _ = tx_c.send(out);
        });
    }
    created_open_gate
}
