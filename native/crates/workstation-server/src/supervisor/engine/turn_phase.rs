mod outcome;
mod prepare;

use super::super::helpers::short6;
use super::super::{Supervisor, TaskRuntime};
use super::PumpResult;
use crate::AppState;
use crate::drivers::DriverHandle;
use crate::types::*;
use crate::verify::ProtectedSnapshot;
use crate::workspace::PreparedWorkspace;
use outcome::HandlePumpedTurn;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use workstation_domain::TaskStatus;

pub(super) struct TurnContext {
    pub next_prompt: String,
    pub pending_attachments: Vec<PromptAttachment>,
    pub repair_evidence: Option<String>,
    pub prev_failed_tree: String,
    pub last_failed_sig: String,
    pub repeat_fail: i64,
    pub attempt: i64,
    pub in_planning: bool,
}

impl TurnContext {
    pub(super) fn from_task(
        task: &TaskRecord,
        first_prompt: Option<String>,
        first_attachments: Vec<PromptAttachment>,
    ) -> Self {
        Self {
            next_prompt: first_prompt.unwrap_or_else(|| task.objective.clone()),
            pending_attachments: first_attachments,
            repair_evidence: None,
            prev_failed_tree: String::new(),
            last_failed_sig: task.failure_sig.clone(),
            repeat_fail: task.repeat_fail_count,
            attempt: task.attempt,
            in_planning: false,
        }
    }
}

pub(super) struct CompletedTurn {
    pub run_id: String,
    pub attempt: i64,
    pub eff_cwd: String,
    pub base_tree: String,
    pub prot_snap: ProtectedSnapshot,
    pub handle: DriverHandle,
    pub pump_res: PumpResult,
}

pub(super) enum TurnStepOutcome {
    /// Retry immediately inside the turn loop (e.g. prompt rejected, driver died, interrupted for steer).
    ContinueTurn,
    /// Turn settled on a non-session task; proceed to independent verification.
    ReadyToVerify(Box<CompletedTurn>),
    /// Pause/exit the outer loop while keeping workspace binding (budget gate, infra gate, pause, rewind, session idle).
    ExitLoop,
    /// Task was cancelled; workspace and driver have already been released.
    ExitCancelled,
}

impl Supervisor {
    pub(super) async fn execute_turn_step(
        &self,
        state: &Arc<AppState>,
        task: &TaskRecord,
        rt: &Arc<TaskRuntime>,
        ws_ref: &PreparedWorkspace,
        ctx: &mut TurnContext,
    ) -> anyhow::Result<TurnStepOutcome> {
        let task_id = &task.id;
        let Some((prompt_text, mut turn_attachments, active_status)) =
            self.prepare_turn(state, task, rt, ctx).await
        else {
            return Ok(TurnStepOutcome::ExitLoop);
        };
        let attempt = ctx.attempt;
        let in_planning = ctx.in_planning;
        let Some((eff_cwd, base_tree, prot_snap, run_id, mut handle)) = self
            .start_turn_run(state, task, rt, ws_ref, active_status, attempt)
            .await?
        else {
            return Ok(TurnStepOutcome::ExitLoop);
        };

        if !handle.thread_id.is_empty()
            && task.thread_id.as_deref() != Some(handle.thread_id.as_str())
        {
            state
                .store
                .patch_task(task_id, json!({ "threadId": handle.thread_id }))
                .await
                .ok();
        }

        let native_pid = new_id("omp_p");
        let resolved_attachments = if turn_attachments.is_empty() {
            Vec::new()
        } else {
            crate::attachments::rebase_attachments_for_worktree(
                std::path::Path::new(&task.cwd),
                std::path::Path::new(&eff_cwd),
                &mut turn_attachments,
            );
            match crate::attachments::resolve_attachments(
                std::path::Path::new(&eff_cwd),
                &state.config.home,
                &turn_attachments,
            )
            .await
            {
                Ok(r) => r,
                Err(e) => {
                    state
                        .store
                        .record_attachment_error(task_id, &run_id, &e.message)
                        .await;
                    Vec::new()
                }
            }
        };
        *rt.active_driver_tx.lock() = Some(handle.cmd_sender());
        if let Err(e) = handle
            .prompt_with_attachments(&native_pid, &prompt_text, resolved_attachments)
            .await
        {
            *rt.active_driver_tx.lock() = None;
            rt.driver.lock().await.take();
            state
                .store
                .finish_run(
                    &run_id,
                    "failed",
                    Some(1),
                    &e.message,
                    &base_tree,
                    "prompt_rejected",
                    None,
                    0.0,
                    0,
                )
                .await
                .ok();
            ctx.repair_evidence = Some(format!(
                "上一轮 prompt 发送失败：{}，请检查环境后重试。",
                e.message
            ));
            self.clock
                .sleep(std::time::Duration::from_millis(1000))
                .await;
            return Ok(TurnStepOutcome::ContinueTurn);
        }

        rt.flags.turn_in_flight.store(true, Ordering::SeqCst);
        if in_planning {
            state
                .store
                .upsert_work_unit(
                    task_id,
                    &format!("wu_{}_0", short6(task_id)),
                    "理解与设计",
                    "running",
                )
                .await
                .ok();
        } else {
            state
                .store
                .upsert_work_unit(
                    task_id,
                    &format!("wu_{}_0", short6(task_id)),
                    "理解与设计",
                    "done",
                )
                .await
                .ok();
            state
                .store
                .upsert_work_unit(
                    task_id,
                    &format!("wu_{}_1", short6(task_id)),
                    "代码实现",
                    "running",
                )
                .await
                .ok();
        }

        let pump_res = self
            .pump_turn(state, task_id, &run_id, &mut handle, rt)
            .await;
        rt.flags.turn_in_flight.store(false, Ordering::SeqCst);
        *rt.active_driver_tx.lock() = None;

        let (handle, pump_res) = match self
            .handle_pumped_turn(HandlePumpedTurn {
                state,
                task,
                rt,
                ws_ref,
                ctx,
                handle,
                pump_res,
                base_tree: &base_tree,
                run_id: &run_id,
            })
            .await
        {
            Ok(done) => done,
            Err(outcome) => return Ok(outcome),
        };

        if ctx.in_planning {
            state
                .store
                .transition_task_status_with_patch(
                    task_id,
                    TaskStatus::WaitingGate,
                    json!({
                        "planPhase": "awaiting_plan_approval",
                        "activeRunId": Value::Null,
                    }),
                    None,
                )
                .await
                .ok();
            let plan_summary = if pump_res.last_text.trim().is_empty() {
                "当前仅完成代码库只读分析，尚未对工作区文件进行任何修改。请审阅计划后选择「批准并开始实现」或「修改计划」。".to_string()
            } else {
                format!(
                    "当前仅完成代码库只读分析，尚未对工作区文件进行任何修改。\n\n{}",
                    truncate_chars(&pump_res.last_text, 1200)
                )
            };
            *rt.driver.lock().await = Some(handle);
            let _ = state
                .store
                .create_gate(
                    Some(task_id.clone()),
                    "plan_approval",
                    "只读计划已生成 · 等待确认后开始修改文件",
                    &plan_summary,
                    "medium",
                    &json!({ "kind": "plan_approval", "attempt": attempt }),
                    vec![
                        GateChoice::new("approve_implement", "批准并开始实现"),
                        GateChoice::new("revise_plan", "修改计划"),
                    ],
                    Some("approve_implement".into()),
                    json!({ "attempt": attempt }),
                    Some(format!("plan-approval:{}:a{}", task_id, attempt)),
                )
                .await
                .ok();
            state.hub.publish_push(
                "overview",
                json!({ "reason": "plan_approval", "taskId": task_id }),
            );
            return Ok(TurnStepOutcome::ExitLoop);
        }

        if task.mode == "session" {
            state
                .store
                .transition_task_status_with_patch(
                    task_id,
                    TaskStatus::Ready,
                    json!({ "activeRunId": Value::Null }),
                    None,
                )
                .await
                .ok();
            state.hub.publish_push(
                "overview",
                json!({ "reason": "session_idle", "taskId": task_id }),
            );
            *rt.driver.lock().await = Some(handle);
            return Ok(TurnStepOutcome::ExitLoop);
        }

        Ok(TurnStepOutcome::ReadyToVerify(Box::new(CompletedTurn {
            run_id,
            attempt,
            eff_cwd,
            base_tree,
            prot_snap,
            handle,
            pump_res,
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::test_support::{create_test_task, make_test_state_with};

    #[tokio::test]
    async fn execute_turn_step_opens_budget_gate_when_max_attempts_reached() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        state
            .store
            .patch_task(&task.id, json!({ "maxAttempts": 2 }))
            .await
            .unwrap();
        let rt = supervisor.get_or_create_rt(&task.id).await;
        let ws = PreparedWorkspace {
            workspace_mode: "in_place".into(),
            effective_cwd: ws_dir.to_string_lossy().into_owned(),
            pool_slot_id: None,
            worktree_repo_root: None,
            worktree_path: None,
            writer_scope: "in_place".into(),
            lease_holder: task.id.clone(),
            family_shared: false,
        };
        let mut ctx = TurnContext::from_task(&task, None, Vec::new());
        ctx.attempt = 2;

        let outcome = supervisor
            .execute_turn_step(&state, &task, &rt, &ws, &mut ctx)
            .await
            .unwrap();
        assert!(matches!(outcome, TurnStepOutcome::ExitLoop));
        let updated = state.store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(updated.status, "budget_exhausted");
        let gates = state
            .store
            .list_gates(Some("open".into()), Some(task.id.clone()), 10)
            .await
            .unwrap();
        assert!(gates.iter().any(|g| g.kind == "budget"));
    }
}
