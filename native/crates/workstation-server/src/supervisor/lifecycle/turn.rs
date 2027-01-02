use super::*;

impl Supervisor {
    pub(crate) async fn submit_prompt(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        req: &PromptSubmitRequest,
    ) -> RpcResult<Value> {
        if req.text.trim().is_empty() && req.attachments.is_empty() {
            return Err(RpcError::invalid(
                "prompt text or attachments must not be empty",
            ));
        }
        let task_opt = if let Some(tid) = &req.task_id {
            state.store.get_task(tid).await?
        } else if let Some(th) = &req.thread_id {
            state.store.get_task_by_thread(th).await?
        } else {
            None
        };
        let Some(task) = task_opt else {
            return Err(RpcError::not_found("task not found for prompt.submit"));
        };
        if !req.attachments.is_empty() {
            crate::attachments::validate_attachments(
                std::path::Path::new(&task.effective_cwd),
                &state.config.home,
                &req.attachments,
            )?;
        }
        let att_summary = crate::attachments::summarize_attachments_for_event(&req.attachments);
        let task_id = task.id.clone();
        if task.mode == "workflow" {
            let rows = state.store.list_workflow_nodes(&task_id).await;
            let mut forwarded = 0usize;
            for r in &rows {
                if r.get("status").and_then(Value::as_str) != Some("running") {
                    continue;
                }
                if let Some(cid) = r.get("childTaskId").and_then(Value::as_str) {
                    let sub = PromptSubmitRequest {
                        task_id: Some(cid.to_string()),
                        run_id: None,
                        thread_id: None,
                        text: req.text.clone(),
                        mode: req.mode.clone(),
                        attachments: req.attachments.clone(),
                    };
                    if Box::pin(self.submit_prompt(state, &sub)).await.is_ok() {
                        forwarded += 1;
                    }
                }
            }
            let rt = self.get_or_create_rt(&task_id).await;
            let loop_running_now = rt.flags.loop_running.load(Ordering::SeqCst);
            state
                .store
                .record_task_event(
                    &task_id,
                    None,
                    "workflow_user_prompt",
                    json!({
                        "text": truncate_chars(&req.text, 2000),
                        "forwardedCount": forwarded,
                        "loopRunning": loop_running_now,
                        "attachments": att_summary,
                    }),
                )
                .await;
            if forwarded > 0 {
                return Ok(
                    json!({ "localPromptId": new_id("lp"), "status": "forwarded", "taskId": task_id, "forwardedCount": forwarded }),
                );
            }
            if loop_running_now {
                state
                    .store
                    .enqueue_steer_with_attachments(
                        &task_id,
                        &req.text,
                        "workflow",
                        &req.attachments,
                    )
                    .await
                    .ok();
                rt.wf_notify.notify_waiters();
                return Ok(
                    json!({ "localPromptId": new_id("lp"), "status": "queued_for_next_node", "taskId": task_id }),
                );
            }
            return Err(RpcError::invalid(
                "工作流当前未在运行且没有正在执行的子任务可接收插话。文本已记录在任务时间线（未丢弃、未触发全量重跑）；请在 DAG 面板使用「重跑」或「添加节点」恢复执行。",
            ));
        }
        let rt = self.get_or_create_rt(&task_id).await;
        let loop_running = rt.flags.loop_running.load(Ordering::SeqCst);
        let in_flight = rt.flags.turn_in_flight.load(Ordering::SeqCst);

        if loop_running || in_flight {
            match req.mode.as_str() {
                "interrupt" => {
                    // Store interrupt instruction with marker so outer turn loop consumes it first after abort settles.
                    let marker_text = format!("__INTERRUPT__{}", req.text);
                    let sid = state
                        .store
                        .enqueue_steer_with_attachments(
                            &task_id,
                            &marker_text,
                            "interrupt",
                            &req.attachments,
                        )
                        .await?;
                    rt.flags.interrupt_requested.store(true, Ordering::SeqCst);
                    {
                        let guard = rt.driver.lock().await;
                        if let Some(h) = guard.as_ref() {
                            let _ = h.interrupt().await;
                        }
                    }
                    state
                        .store
                        .record_prompt_queued(&task_id, &sid, "interrupt", &req.text, att_summary)
                        .await;
                    return Ok(
                        json!({ "localPromptId": sid, "status": "interrupting", "taskId": task_id }),
                    );
                }
                "steer" => {
                    if in_flight {
                        let resolved = crate::attachments::resolve_attachments(
                            std::path::Path::new(&task.effective_cwd),
                            &state.config.home,
                            &req.attachments,
                        )
                        .await?;
                        let active_tx = rt.active_driver_tx.lock().clone();
                        let steered = if let Some(cmd_tx) = active_tx {
                            matches!(
                                crate::drivers::DriverHandle::send_steer_via_tx(
                                    &cmd_tx, &req.text, resolved
                                )
                                .await,
                                Ok(true)
                            )
                        } else {
                            let hguard = rt.driver.lock().await;
                            if let Some(h) = hguard.as_ref() {
                                matches!(
                                    h.steer_with_attachments(&req.text, resolved).await,
                                    Ok(true)
                                )
                            } else {
                                false
                            }
                        };
                        if steered {
                            state
                                .store
                                .record_prompt_sent(&task_id, true, &req.text, att_summary)
                                .await;
                            return Ok(
                                json!({ "localPromptId": new_id("lp"), "status": "steered", "taskId": task_id }),
                            );
                        }
                    }
                    let sid = state
                        .store
                        .enqueue_steer_with_attachments(
                            &task_id,
                            &req.text,
                            "steer",
                            &req.attachments,
                        )
                        .await?;
                    state
                        .store
                        .record_prompt_queued(&task_id, &sid, "steer", &req.text, att_summary)
                        .await;
                    return Ok(
                        json!({ "localPromptId": sid, "status": "queued", "taskId": task_id }),
                    );
                }
                _ => {
                    let sid = state
                        .store
                        .enqueue_steer_with_attachments(
                            &task_id,
                            &req.text,
                            "auto",
                            &req.attachments,
                        )
                        .await?;
                    state
                        .store
                        .record_prompt_queued(&task_id, &sid, "auto", &req.text, att_summary)
                        .await;
                    return Ok(
                        json!({ "localPromptId": sid, "status": "queued", "taskId": task_id }),
                    );
                }
            }
        }

        // Idle/done/stagnated task: reset failure loop guard and run new turn on existing session
        rt.flags.loop_running.store(false, Ordering::SeqCst);
        state
            .store
            .transition_task_status_with_patch(
                &task_id,
                TaskStatus::Ready,
                json!({ "repeatFailCount": 0, "failureSig": "" }),
                None,
            )
            .await
            .ok();
        state
            .store
            .record_prompt_submitted(&task_id, &req.text, &req.attachments)
            .await;
        self.spawn_loop_with_attachments(
            state.clone(),
            &task_id,
            Some(req.text.clone()),
            req.attachments.clone(),
        )
        .await?;
        Ok(json!({ "localPromptId": new_id("lp"), "status": "accepted", "taskId": task_id }))
    }

    async fn stop_loop_for_pause(&self, rt: &Arc<crate::supervisor::TaskRuntime>) {
        rt.clear_pending_restart();
        rt.flags.pause_requested.store(true, Ordering::SeqCst);
        rt.flags.interrupt_requested.store(true, Ordering::SeqCst);
        rt.set_cancel(true);
        rt.wf_notify.notify_waiters();
        {
            let guard = rt.driver.lock().await;
            if let Some(h) = guard.as_ref() {
                let _ = h.interrupt().await;
            }
        }
        let deadline_ms = self.clock.monotonic_ms().saturating_add(5_000);
        while (rt.flags.turn_in_flight.load(Ordering::SeqCst)
            || rt.flags.loop_running.load(Ordering::SeqCst))
            && self.clock.monotonic_ms() < deadline_ms
        {
            self.clock.sleep(std::time::Duration::from_millis(50)).await;
        }
        rt.flags.turn_in_flight.store(false, Ordering::SeqCst);
        rt.flags.pause_requested.store(false, Ordering::SeqCst);
        rt.flags.interrupt_requested.store(false, Ordering::SeqCst);
        rt.set_cancel(false);
    }

    pub(crate) async fn interrupt_turn(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
    ) -> RpcResult<TaskRecord> {
        let task = self.store_task(&state.store, task_id).await?;
        let rt = self.get_or_create_rt(task_id).await;
        self.stop_loop_for_pause(&rt).await;
        let target_status = pause_target_task_status(&task.mode);
        let updated = if matches!(task.status.as_str(), "done" | "failed" | "cancelled") {
            self.store_task(&state.store, task_id).await?
        } else {
            state
                .store
                .transition_task_status(task_id, target_status, Some("turn_interrupted"))
                .await?
        };
        state.hub.publish_push(
            "overview",
            json!({ "reason": "turn_interrupted", "taskId": task_id, "status": updated.status }),
        );
        Ok(updated)
    }

    pub(crate) async fn pause_task(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
    ) -> RpcResult<TaskRecord> {
        let task = self.store_task(&state.store, task_id).await?;
        supervisor_policy::validate_pause_transition(&task.id, &task.status)
            .map_err(map_lifecycle_err)?;
        let rt = self.get_or_create_rt(task_id).await;
        self.stop_loop_for_pause(&rt).await;
        let updated = state
            .store
            .transition_task_status(task_id, TaskStatus::Paused, Some("task_paused"))
            .await?;
        state.hub.publish_push(
            "overview",
            json!({ "reason": "task_paused", "taskId": task_id }),
        );
        Ok(updated)
    }

    pub(crate) async fn resume_task(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        task_id: &str,
    ) -> RpcResult<TaskRecord> {
        let task = self.store_task(&state.store, task_id).await?;
        supervisor_policy::validate_resume_transition(&task.id, &task.status)
            .map_err(map_lifecycle_err)?;
        let updated = state
            .store
            .transition_task_status(task_id, TaskStatus::Ready, Some("task_resumed"))
            .await?;
        self.ensure_loop_running(state.clone(), task_id, None)
            .await?;
        state.hub.publish_push(
            "overview",
            json!({ "reason": "task_resumed", "taskId": task_id }),
        );
        Ok(updated)
    }
}
