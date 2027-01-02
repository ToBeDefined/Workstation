use super::*;

pub struct AgentNodeHandler;

impl NodeHandler for AgentNodeHandler {
    fn kind(&self) -> &'static str {
        "agent"
    }

    fn execute(&self, ctx: NodeExecContext) -> NodeExecutionFuture {
        Box::pin(async move {
            let NodeExecContext {
                state,
                parent_task_id,
                node,
                attempt,
                cwd_pb,
                effective_cwd,
                timeout_ms,
                upstream_md,
                prev_summary,
                directives_md,
                attachments,
                parent_context: pctx,
                cancel,
                mut cancel_rx,
            } = ctx;
            let timeout_secs = timeout_ms / 1000;
            let verify_commands = if !node.verify_commands.is_empty() {
                node.verify_commands.clone()
            } else {
                pctx.verify_commands.clone()
            };
            let mut protected_paths = union_strings(&pctx.protected_paths, &node.protected_paths);
            for sp in verify::extract_script_protected_paths(&verify_commands, &cwd_pb) {
                if !protected_paths.contains(&sp) {
                    protected_paths.push(sp);
                }
            }
            let base_goal = build_agent_node_goal(
                &node,
                &pctx.objective,
                &pctx.base_cwd,
                attempt,
                &prev_summary,
                &upstream_md,
                &directives_md,
            );

            let driver_kind = node
                .driver_kind
                .clone()
                .or(Some(pctx.driver_kind.clone()))
                .filter(|s| !s.trim().is_empty());
            let iso = node
                .isolation_mode
                .clone()
                .unwrap_or_else(|| "in-place".into());
            let launch_req = LaunchRequest {
                goal: base_goal,
                title: Some(format!("{} · {}", node.title, parent_task_id)),
                mode: Some("autonomy".into()),
                cwd: Some(effective_cwd.clone()),
                driver_kind: driver_kind.clone(),
                isolation_mode: Some(iso),
                autonomy_profile: node
                    .autonomy_profile
                    .clone()
                    .or(Some(pctx.autonomy_profile.clone())),
                verify_commands: verify_commands.clone(),
                protected_paths,
                acceptance_contract: None,
                budget_usd: None,
                max_attempts: Some(pctx.max_attempts.clamp(1, 50)),
                idempotency_key: Some(format!("wf:{}:{}:a{}", parent_task_id, node.id, attempt)),
                auto_start: false,
                parent_task_id: Some(parent_task_id.clone()),
                pool_slot_id: None,
                driver_command: None,
                model: None,
                reasoning_effort: None,
                mobile: None,
                workflow_spec: None,
                template_id: None,
                mcp_servers: Vec::new(),
                template_version: None,
                workflow_layout: None,
                plan_mode: false,
                attachments: Vec::new(),
            };
            let is_local_trusted = state.supervisor.is_local_trusted(&parent_task_id);
            let (child, _) = match state
                .store
                .create_workflow_child_task(
                    &launch_req,
                    &parent_task_id,
                    &node.id,
                    &node.title,
                    &node.kind,
                    attempt,
                    is_local_trusted,
                )
                .await
            {
                Ok(v) => v,
                Err(e) => {
                    return NodeOutcome {
                        node_id: node.id.clone(),
                        attempt,
                        ok: false,
                        cancelled: false,
                        infra_busy: false,
                        summary: format!("创建子任务失败: {}", e.message),
                        child_task_id: None,
                    };
                }
            };
            let child_id = child.id.clone();

            // Propagate per-task driver command override and local trust (e.g. fake omp in tests or custom binary) from parent to child.
            if is_local_trusted {
                state.supervisor.authorize_local_task(&child_id);
            }
            {
                let mut extra = state.supervisor.driver_env_extra.lock().unwrap();
                if let Some(dc) = extra
                    .get(&format!("__task_driver:{}", parent_task_id))
                    .cloned()
                {
                    extra.insert(format!("__task_driver:{}", child_id), dc);
                }
                if let Some(ac) = extra
                    .get(&format!("__task_acp:{}", parent_task_id))
                    .cloned()
                {
                    extra.insert(format!("__task_acp:{}", child_id), ac);
                }
            }

            state.hub.publish_push(
                "overview",
                json!({
                    "reason": "workflow_child_started",
                    "taskId": parent_task_id,
                    "childTaskId": child_id,
                    "nodeId": node.id
                }),
            );

            let child_rt = state.supervisor.get_or_create_rt(&child_id).await;
            let mut status_rx = child_rt.status_tx.subscribe();

            if state
                .supervisor
                .spawn_loop_with_attachments(state.clone(), &child_id, None, attachments)
                .await
                .is_err()
            {
                return NodeOutcome {
                    node_id: node.id.clone(),
                    attempt,
                    ok: false,
                    cancelled: false,
                    infra_busy: true,
                    summary: "启动子任务闭环失败".into(),
                    child_task_id: Some(child_id),
                };
            }

            let mut clock = ActiveTimeoutClock::new(Duration::from_millis(timeout_ms));
            let mut need_db_refresh = false;
            loop {
                if cancel.load(Ordering::SeqCst) || *cancel_rx.borrow() {
                    state.supervisor.cancel_task(&state, &child_id).await.ok();
                    return NodeOutcome {
                        node_id: node.id.clone(),
                        attempt,
                        ok: false,
                        cancelled: true,
                        infra_busy: false,
                        summary: "节点已随工作流取消而终止".into(),
                        child_task_id: Some(child_id),
                    };
                }

                let watched_status = status_rx.borrow_and_update().clone();
                let mut fetched_task: Option<crate::types::TaskRecord> = None;
                let status = if need_db_refresh || watched_status.is_empty() {
                    need_db_refresh = false;
                    match state.store.get_task(&child_id).await {
                        Ok(Some(t)) => {
                            let st = t.status.clone();
                            fetched_task = Some(t);
                            st
                        }
                        _ => watched_status,
                    }
                } else {
                    watched_status
                };

                let now = tokio::time::Instant::now();
                clock.on_status(&status, now);

                if status == "done" {
                    let t = match fetched_task {
                        Some(t) => Some(t),
                        None => state.store.get_task(&child_id).await.ok().flatten(),
                    };
                    let (t_attempt, t_title) = t
                        .as_ref()
                        .map(|t| (t.attempt, t.title.clone()))
                        .unwrap_or((1, node.title.clone()));
                    let runs = state
                        .store
                        .recent_runs(&child_id, 3)
                        .await
                        .unwrap_or_default();
                    let ver = runs.first().map(|r| r.summary.clone()).unwrap_or_default();
                    let last_msg = state
                        .store
                        .last_agent_message(&child_id)
                        .await
                        .unwrap_or(t_title);
                    let summary = format!(
                        "子任务 {} 完成（{} 轮，验收：{}）。产出：{}",
                        child_id,
                        t_attempt,
                        truncate_chars(&ver, 400),
                        truncate_chars(&last_msg, 1200)
                    );
                    return NodeOutcome {
                        node_id: node.id.clone(),
                        attempt,
                        ok: true,
                        cancelled: false,
                        infra_busy: false,
                        summary: truncate_chars(&summary, 1400),
                        child_task_id: Some(child_id),
                    };
                }
                if matches!(status.as_str(), "failed" | "cancelled") {
                    let t = match fetched_task {
                        Some(t) => Some(t),
                        None => state.store.get_task(&child_id).await.ok().flatten(),
                    };
                    let (t_attempt, t_failure_sig) = t
                        .as_ref()
                        .map(|t| (t.attempt, t.failure_sig.clone()))
                        .unwrap_or((1, String::new()));
                    let runs = state
                        .store
                        .recent_runs(&child_id, 2)
                        .await
                        .unwrap_or_default();
                    let ver = runs
                        .iter()
                        .find(|r| !r.summary.is_empty())
                        .map(|r| r.summary.clone())
                        .unwrap_or_default();
                    let summary = format!(
                        "子任务 {} 结束于状态 {}（尝试 {} 轮）：{} {}",
                        child_id,
                        status,
                        t_attempt,
                        truncate_chars(&ver, 700),
                        truncate_chars(&t_failure_sig, 80)
                    );
                    return NodeOutcome {
                        node_id: node.id.clone(),
                        attempt,
                        ok: false,
                        cancelled: false,
                        infra_busy: false,
                        summary: truncate_chars(&summary, 1400),
                        child_task_id: Some(child_id),
                    };
                }
                if clock.is_timed_out(now) {
                    state.supervisor.cancel_task(&state, &child_id).await.ok();
                    return NodeOutcome {
                        node_id: node.id.clone(),
                        attempt,
                        ok: false,
                        cancelled: false,
                        infra_busy: false,
                        summary: format!(
                            "子任务有效执行超时（{}秒，不含人工门禁挂起时长），已自动取消",
                            timeout_secs
                        ),
                        child_task_id: Some(child_id),
                    };
                }

                let wait_dur =
                    clock.next_wait(tokio::time::Instant::now(), CHILD_STATUS_FALLBACK_INTERVAL);
                tokio::select! {
                    res = status_rx.changed() => {
                        CHILD_STATUS_WAKEUPS.fetch_add(1, Ordering::Relaxed);
                        need_db_refresh = res.is_err();
                    }
                    _ = crate::wait_for_true(&mut cancel_rx) => {
                        CHILD_STATUS_WAKEUPS.fetch_add(1, Ordering::Relaxed);
                    }
                    _ = state.supervisor.clock.sleep(wait_dur) => {
                        CHILD_STATUS_WAKEUPS.fetch_add(1, Ordering::Relaxed);
                        need_db_refresh = true;
                    }
                }
            }
        })
    }
}
