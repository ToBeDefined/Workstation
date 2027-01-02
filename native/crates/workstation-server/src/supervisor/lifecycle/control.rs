use super::*;

impl Supervisor {
    pub(crate) async fn retry_task(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        task_id: &str,
    ) -> RpcResult<TaskRecord> {
        let task = self.store_task(&state.store, task_id).await?;
        let next_max_attempts = supervisor_policy::plan_retry_transition(
            &task.id,
            &task.status,
            task.attempt,
            task.max_attempts,
        )
        .map_err(map_lifecycle_err)?;
        self.cancel_task_open_gates(state, task_id).await;
        let updated = state
            .store
            .transition_task_status_with_patch(
                task_id,
                TaskStatus::Ready,
                json!({
                    "activeRunId": Value::Null,
                    "failureSig": "",
                    "repeatFailCount": 0,
                    "maxAttempts": next_max_attempts,
                    "archivedAt": Value::Null,
                }),
                None,
            )
            .await?;
        state
            .store
            .record_task_event(
                task_id,
                None,
                "task_retried",
                json!({
                    "taskId": task_id,
                    "previousStatus": task.status,
                    "attempt": updated.attempt,
                    "maxAttempts": updated.max_attempts,
                }),
            )
            .await;
        self.ensure_loop_running(state.clone(), task_id, None)
            .await?;
        state.hub.publish_push(
            "overview",
            json!({ "reason": "task_retried", "taskId": task_id }),
        );
        Ok(updated)
    }

    pub(crate) async fn cancel_task(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
    ) -> RpcResult<TaskRecord> {
        let rt = self.get_or_create_rt(task_id).await;
        rt.clear_pending_restart();
        rt.flags.cancel_requested.store(true, Ordering::SeqCst);
        rt.set_cancel(true);
        rt.flags.turn_in_flight.store(false, Ordering::SeqCst);
        rt.wf_notify.notify_waiters();
        if let Some(h) = rt.driver.lock().await.take() {
            h.close();
        }
        self.cancel_task_open_gates(state, task_id).await;
        state
            .store
            .transition_task_status(task_id, TaskStatus::Cancelled, Some("task_cancelled"))
            .await?;
        let ws_opt = {
            let mut g = rt.workspace.lock();
            g.take()
        };
        if let Some(ws) = ws_opt {
            workspace::release_workspace(&state.store, &ws, task_id, false).await;
        }
        state.hub.publish_push(
            "overview",
            json!({ "reason": "task_cancelled", "taskId": task_id }),
        );
        state
            .store
            .get_task(task_id)
            .await?
            .ok_or_else(|| RpcError::not_found("task not found"))
    }

    pub(crate) async fn rewind_task(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        checkpoint_id: &str,
    ) -> RpcResult<Value> {
        let task = state
            .store
            .get_task(task_id)
            .await?
            .ok_or_else(|| RpcError::not_found("task not found"))?;
        let cp = state
            .store
            .get_checkpoint(checkpoint_id)
            .await?
            .ok_or_else(|| RpcError::not_found("checkpoint not found"))?;
        if cp.task_id != task_id {
            return Err(
                RpcError::invalid("checkpoint does not belong to the requested task")
                    .with_reason("checkpoint_task_mismatch"),
            );
        }
        let eff_cwd = std::path::PathBuf::from(&task.effective_cwd);
        if !crate::gitops::is_git_repo(&eff_cwd).await {
            return Err(
                RpcError::invalid("workspace is not a git repository").with_reason("not_git_repo")
            );
        }

        let rt = self.get_or_create_rt(task_id).await;
        if rt.flags.turn_in_flight.load(Ordering::SeqCst)
            || rt.flags.loop_running.load(Ordering::SeqCst)
        {
            rt.clear_pending_restart();
            rt.flags.rewind_requested.store(true, Ordering::SeqCst);
            rt.flags.interrupt_requested.store(true, Ordering::SeqCst);
            rt.set_cancel(true);
            rt.wf_notify.notify_waiters();
            {
                let guard = rt.driver.lock().await;
                if let Some(h) = guard.as_ref() {
                    let _ = h.interrupt().await;
                }
            }
            let deadline_ms = self.clock.monotonic_ms().saturating_add(15_000);
            while (rt.flags.turn_in_flight.load(Ordering::SeqCst)
                || rt.flags.loop_running.load(Ordering::SeqCst))
                && self.clock.monotonic_ms() < deadline_ms
            {
                self.clock.sleep(std::time::Duration::from_millis(50)).await;
            }
            if rt.flags.turn_in_flight.load(Ordering::SeqCst)
                || rt.flags.loop_running.load(Ordering::SeqCst)
            {
                rt.flags.rewind_requested.store(false, Ordering::SeqCst);
                rt.flags.interrupt_requested.store(false, Ordering::SeqCst);
                rt.set_cancel(false);
                return Err(RpcError::conflict(
                    "REWIND_BUSY",
                    "active turn did not stop before rewind timeout",
                ));
            }
        }
        rt.flags.rewind_requested.store(false, Ordering::SeqCst);
        rt.flags.interrupt_requested.store(false, Ordering::SeqCst);
        rt.set_cancel(false);

        let removed =
            crate::gitops::restore_checkpoint_snapshot(&eff_cwd, &self.home, task_id, &cp.tree_oid)
                .await?;
        let (restored_tree_hash, _) = verify::tree_hash_of(&eff_cwd).await;
        let updated_task = state
            .store
            .record_workspace_rewound(task_id, &cp, &restored_tree_hash, &removed)
            .await?;
        state.hub.publish_push(
            "overview",
            json!({ "reason": "workspace_rewound", "taskId": task_id, "checkpointId": cp.id }),
        );
        Ok(json!({
            "ok": true,
            "taskId": task_id,
            "checkpoint": cp,
            "treeHash": restored_tree_hash,
            "removedFiles": removed,
            "task": updated_task,
        }))
    }
}
