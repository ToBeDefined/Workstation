use super::TurnContext;
use crate::AppState;
use crate::drivers::DriverHandle;
use crate::supervisor::{Supervisor, TaskRuntime};
use crate::types::*;
use crate::verify::{self, ProtectedSnapshot};
use crate::workspace::PreparedWorkspace;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use workstation_application::supervisor_policy;
use workstation_domain::TaskStatus;

impl Supervisor {
    pub(super) async fn prepare_turn(
        &self,
        state: &Arc<AppState>,
        task: &TaskRecord,
        rt: &Arc<TaskRuntime>,
        ctx: &mut TurnContext,
    ) -> Option<(String, Vec<PromptAttachment>, TaskStatus)> {
        let task_id = &task.id;

        if rt.flags.cancel_requested.load(Ordering::SeqCst) {
            state
                .store
                .transition_task_status(task_id, TaskStatus::Cancelled, Some("task_cancelled"))
                .await
                .ok();
            return None;
        }
        if rt.flags.rewind_requested.load(Ordering::SeqCst)
            || rt.flags.pause_requested.load(Ordering::SeqCst)
        {
            return None;
        }

        let steer_items = state
            .store
            .drain_queued_steer_items(task_id, 30)
            .await
            .unwrap_or_default();
        let mut interrupt_attachments: Vec<PromptAttachment> = Vec::new();
        let mut normal_attachments: Vec<PromptAttachment> = Vec::new();
        let mut steers_pairs: Vec<(String, String)> = Vec::with_capacity(steer_items.len());
        for item in steer_items {
            if item.text.starts_with("__INTERRUPT__") {
                interrupt_attachments.extend(item.attachments);
                steers_pairs.push((item.id, item.text));
            } else {
                normal_attachments.extend(item.attachments);
                if !item.text.trim().is_empty() {
                    steers_pairs.push((item.id, item.text));
                }
            }
        }
        let (interrupt_texts, normal_texts) = supervisor_policy::partition_steers(steers_pairs);
        let mut turn_attachments = std::mem::take(&mut ctx.pending_attachments);
        if !interrupt_texts.is_empty() || !interrupt_attachments.is_empty() {
            turn_attachments = interrupt_attachments;
        } else if !normal_attachments.is_empty() {
            turn_attachments.extend(normal_attachments);
        }

        let cur_task_snap = state.store.get_task(task_id).await.ok().flatten();
        let in_planning = cur_task_snap.as_ref().is_some_and(|t| {
            supervisor_policy::is_in_planning_phase(t.plan_mode, t.plan_phase.as_deref())
        });
        ctx.in_planning = in_planning;

        if !in_planning
            && ctx.attempt > 0
            && normal_texts.is_empty()
            && let Some(max_a) = state.max_attempts(&state.store, task_id).await
            && ctx.attempt >= max_a
        {
            state
                .store
                .transition_task_status(task_id, TaskStatus::BudgetExhausted, None)
                .await
                .ok();
            state
                .store
                .create_gate(
                    Some(task_id.clone()),
                    "budget",
                    "自动修复轮次已达上限",
                    &format!(
                        "已连续尝试 {} 轮仍未通过验收，是否追加预算轮次或终止？",
                        ctx.attempt
                    ),
                    "medium",
                    &json!({ "kind": "max_attempts", "attempt": ctx.attempt }),
                    vec![
                        GateChoice {
                            id: "continue_more".into(),
                            label: "追加轮次继续自修复".into(),
                            rule_prefixes: Vec::new(),
                        },
                        GateChoice {
                            id: "abort".into(),
                            label: "终止任务".into(),
                            rule_prefixes: Vec::new(),
                        },
                    ],
                    Some("abort".into()),
                    json!({}),
                    None,
                )
                .await
                .ok();
            state
                .hub
                .publish_push("overview", json!({ "reason": "budget" }));
            return None;
        }

        ctx.attempt += 1;
        let attempt = ctx.attempt;
        let active_status = if in_planning || attempt <= 1 {
            TaskStatus::Running
        } else {
            TaskStatus::Repairing
        };
        state
            .store
            .transition_task_status_with_patch(
                task_id,
                active_status,
                json!({ "attempt": attempt, "activeRunId": Value::Null }),
                None,
            )
            .await
            .ok();

        // Build prompt for this turn
        let raw_prompt_text = supervisor_policy::build_turn_prompt(
            &task.objective,
            &ctx.next_prompt,
            &interrupt_texts,
            &normal_texts,
            ctx.repair_evidence.as_deref(),
        );
        let prompt_text = if in_planning
            && !raw_prompt_text.starts_with("[只读规划模式 / READ-ONLY PLAN MODE]")
        {
            supervisor_policy::build_plan_mode_prompt(&raw_prompt_text, None)
        } else {
            raw_prompt_text
        };
        Some((prompt_text, turn_attachments, active_status))
    }

    pub(super) async fn start_turn_run(
        &self,
        state: &Arc<AppState>,
        task: &TaskRecord,
        rt: &Arc<TaskRuntime>,
        ws_ref: &PreparedWorkspace,
        active_status: TaskStatus,
        attempt: i64,
    ) -> anyhow::Result<Option<(String, String, ProtectedSnapshot, String, DriverHandle)>> {
        let task_id = &task.id;
        let eff_cwd = state
            .store
            .get_task(task_id)
            .await
            .ok()
            .flatten()
            .map(|t| t.effective_cwd)
            .unwrap_or_else(|| ws_ref.effective_cwd.clone());
        let (base_tree, _) = verify::tree_hash_of(std::path::Path::new(&eff_cwd)).await;
        let cur_prot = self
            .store_task(&state.store, task_id)
            .await
            .map(|t| t.protected_paths)
            .unwrap_or_else(|_| task.protected_paths.clone());
        let prot_snap =
            verify::snapshot_protected_async(std::path::Path::new(&eff_cwd), &cur_prot).await;

        let run_id = new_id("run");
        state
            .store
            .insert_run(&run_id, task_id, attempt, "agent_turn", "running")
            .await
            .ok();
        if let Ok(Some((tree_oid, ref_name))) = crate::gitops::create_checkpoint_snapshot(
            std::path::Path::new(&eff_cwd),
            &self.home,
            task_id,
            &run_id,
        )
        .await
        {
            let cp = CheckpointRecord {
                id: new_id("chk"),
                task_id: task_id.clone(),
                run_id: run_id.clone(),
                attempt,
                tree_oid,
                tree_hash: base_tree.clone(),
                ref_name,
                created_at: now_ms(),
            };
            if state.store.insert_checkpoint(&cp).await.is_ok() {
                let keep = self
                    .checkpoint_retention_limit
                    .load(Ordering::SeqCst)
                    .max(1);
                if let Ok(pruned) = state.store.prune_old_checkpoints(task_id, keep).await {
                    let refs: Vec<&str> = pruned.iter().map(|old| old.ref_name.as_str()).collect();
                    crate::gitops::delete_checkpoint_refs(std::path::Path::new(&eff_cwd), &refs)
                        .await;
                }
            }
        }
        state
            .store
            .transition_task_status_with_patch(
                task_id,
                active_status,
                json!({ "activeRunId": run_id }),
                None,
            )
            .await
            .ok();
        state.hub.publish_push(
            "overview",
            json!({ "reason": "turn_started", "taskId": task_id }),
        );

        // Ensure live driver
        let task_for_driver = self.store_task(&state.store, task_id).await?;
        let mcp_servers = self
            .resolve_mcp_servers_for_task(&state.store, &task_for_driver)
            .await;
        let handle = match self
            .ensure_driver_with_mcp(&task_for_driver, rt, mcp_servers)
            .await
        {
            Ok(h) => h,
            Err(e) => {
                state
                    .store
                    .finish_run(
                        &run_id,
                        "failed",
                        Some(1),
                        &e.message,
                        &base_tree,
                        "driver_spawn_failed",
                        None,
                        0.0,
                        0,
                    )
                    .await
                    .ok();
                state
                    .store
                    .create_gate(
                        Some(task_id.clone()),
                        "infra_paused",
                        "Agent 进程启动失败",
                        &e.message,
                        "high",
                        &json!({ "kind": "infra", "error": e.message }),
                        vec![
                            GateChoice {
                                id: "retry_launch".into(),
                                label: "重试启动".into(),
                                rule_prefixes: Vec::new(),
                            },
                            GateChoice {
                                id: "abort".into(),
                                label: "终止任务".into(),
                                rule_prefixes: Vec::new(),
                            },
                        ],
                        Some("retry_launch".into()),
                        json!({}),
                        None,
                    )
                    .await
                    .ok();
                state
                    .hub
                    .publish_push("overview", json!({ "reason": "infra_paused" }));
                return Ok(None);
            }
        };
        Ok(Some((eff_cwd, base_tree, prot_snap, run_id, handle)))
    }
}
