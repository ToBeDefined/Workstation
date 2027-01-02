use crate::AppState;
use crate::capsule;
use crate::drivers;
use crate::supervisor::Supervisor;
use crate::supervisor::helpers::{executable_available, first_command_token};
use crate::types::*;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;

impl Supervisor {
    pub async fn switch_driver(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        task_id: &str,
        target_driver_kind: &str,
        driver_command: Option<String>,
        allow_custom_override: bool,
    ) -> RpcResult<Value> {
        if !allow_custom_override {
            if driver_command
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
            {
                return Err(RpcError::forbidden(
                    "custom driverCommand requires local UDS (auth.full)",
                )
                .with_reason("local_only"));
            }
            if !drivers::is_allowlisted_driver_kind(target_driver_kind) {
                return Err(RpcError::forbidden(format!(
                    "custom driverKind '{}' requires local UDS (auth.full)",
                    target_driver_kind
                ))
                .with_reason("local_only"));
            }
        }
        let task = state
            .store
            .get_task(task_id)
            .await?
            .ok_or_else(|| RpcError::not_found("task not found"))?;
        let is_acp = target_driver_kind.starts_with("acp");

        let resolved_cmd: Option<String> = if is_acp {
            if allow_custom_override {
                driver_command
                    .clone()
                    .or_else(|| {
                        self.driver_env_extra
                            .lock()
                            .unwrap()
                            .get(&format!("__task_acp:{}", task_id))
                            .cloned()
                    })
                    .or_else(|| {
                        target_driver_kind
                            .strip_prefix("acp:")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty() && s != "acp" && s != "acp-v1")
                    })
                    .or_else(|| Some("claude-code-acp".into()))
            } else {
                Some("claude-code-acp".into())
            }
        } else if allow_custom_override {
            driver_command
                .clone()
                .or_else(|| {
                    self.driver_env_extra
                        .lock()
                        .unwrap()
                        .get(&format!("__task_driver:{}", task_id))
                        .cloned()
                })
                .or_else(|| self.default_omp_bin.clone())
        } else {
            self.default_omp_bin.clone()
        };

        drivers::validate_driver_binary(
            target_driver_kind,
            resolved_cmd.as_deref(),
            self.default_omp_bin.as_deref(),
            allow_custom_override,
        )?;

        if let Some(c) = &resolved_cmd {
            let exe = first_command_token(c);
            if !executable_available(&exe) {
                return Err(RpcError::new("DRIVER_NOT_FOUND", format!("目标 Harness 可执行程序未找到：'{}'。请先安装该 Harness 或在 driverCommand 中指定正确的可执行命令；本次切换未修改原任务。", exe)).with_reason("driver_executable_not_found"));
            }
        }

        let cap = capsule::build_capsule(&state.store, &task, target_driver_kind).await;
        let rt = self.get_or_create_rt(task_id).await;
        if rt.flags.loop_running.load(Ordering::SeqCst)
            || rt.flags.turn_in_flight.load(Ordering::SeqCst)
        {
            rt.clear_pending_restart();
            rt.flags.cancel_requested.store(true, Ordering::SeqCst);
            rt.set_cancel(true);
            rt.wf_notify.notify_waiters();
            {
                if let Some(h) = rt.driver.lock().await.as_ref() {
                    let _ = h.interrupt().await;
                }
            }
            let deadline_ms = self.clock.monotonic_ms().saturating_add(10_000);
            while rt.flags.loop_running.load(Ordering::SeqCst)
                && self.clock.monotonic_ms() < deadline_ms
            {
                self.clock.sleep(std::time::Duration::from_millis(50)).await;
            }
            if rt.flags.loop_running.load(Ordering::SeqCst) {
                return Err(RpcError::conflict(
                    "SWITCH_BUSY",
                    "旧执行循环未能在 10 秒内停止，已放弃切换以避免两个循环并发执行；请稍候重试",
                ));
            }
        }
        if let Some(h) = rt.driver.lock().await.take() {
            h.close();
        }

        state
            .store
            .save_capsule(
                task_id,
                &task.driver_kind,
                target_driver_kind,
                &cap.summary_markdown,
                cap.estimated_tokens,
                cap.omitted_count,
                &cap.capsule,
            )
            .await
            .ok();
        state
            .store
            .add_decision(
                task_id,
                &format!("跨 Harness 切换到 {}", target_driver_kind),
                &format!(
                    "上下文胶囊估算 {} tokens，省略 {} 条历史事件",
                    cap.estimated_tokens, cap.omitted_count
                ),
            )
            .await
            .ok();

        if allow_custom_override {
            self.authorize_local_task(task_id);
            if let Some(cmd) = &driver_command {
                let key = if is_acp {
                    format!("__task_acp:{}", task_id)
                } else {
                    format!("__task_driver:{}", task_id)
                };
                self.driver_env_extra
                    .lock()
                    .unwrap()
                    .insert(key, cmd.clone());
            }
        }

        let new_driver_kind =
            workstation_application::supervisor_policy::resolve_switched_driver_kind(
                target_driver_kind,
                resolved_cmd.as_deref(),
                allow_custom_override,
            );
        state
            .store
            .transition_task_status_with_patch(
                task_id,
                workstation_domain::TaskStatus::Ready,
                json!({ "threadId": Value::Null, "activeRunId": Value::Null }),
                None,
            )
            .await
            .ok();
        state
            .store
            .set_task_driver_kind(task_id, &new_driver_kind)
            .await?;

        let first_prompt = if task.mode == "workflow" {
            None
        } else {
            Some(format!(
                "你刚通过上下文胶囊接手此任务（跨 Harness 交接）。以下是完整交接上下文，请直接接着推进剩余实现直至通过独立验收：\n\n{}",
                cap.summary_markdown
            ))
        };
        self.spawn_loop(state.clone(), task_id, first_prompt)
            .await
            .ok();
        state.hub.publish_push(
            "overview",
            json!({ "reason": "driver_switched", "taskId": task_id }),
        );
        Ok(
            json!({ "ok": true, "taskId": task_id, "targetDriverKind": target_driver_kind, "driverKind": new_driver_kind, "mode": task.mode, "estimatedTokens": cap.estimated_tokens }),
        )
    }
}
