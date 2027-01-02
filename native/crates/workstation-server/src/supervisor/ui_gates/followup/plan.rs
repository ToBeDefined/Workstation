use crate::AppState;
use crate::supervisor::Supervisor;
use crate::supervisor::helpers::short6;
use crate::types::*;
use serde_json::{Value, json};
use std::sync::Arc;
use workstation_application::supervisor_policy;
use workstation_domain::TaskStatus;

impl Supervisor {
    pub(super) async fn followup_plan_approval(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        gate: &GateRecord,
        tid: &str,
        choice: &str,
    ) {
        let t_opt = state.store.get_task(tid).await.ok().flatten();
        let objective = t_opt
            .as_ref()
            .map(|t| t.objective.clone())
            .unwrap_or_default();
        if choice == "approve_implement" {
            let next_max = t_opt
                .as_ref()
                .map(|t| t.max_attempts.max(t.attempt + 4).clamp(1, 50))
                .unwrap_or(4);
            state
                .store
                .transition_task_status_with_patch(
                    tid,
                    TaskStatus::Ready,
                    json!({
                        "planPhase": "implementing",
                        "activeRunId": Value::Null,
                        "maxAttempts": next_max,
                    }),
                    None,
                )
                .await
                .ok();
            state
                .store
                .upsert_work_unit(tid, &format!("wu_{}_0", short6(tid)), "理解与设计", "done")
                .await
                .ok();
            state
                .store
                .upsert_work_unit(tid, &format!("wu_{}_1", short6(tid)), "代码实现", "running")
                .await
                .ok();
            self.emit_task_event(state, tid, "plan_approved", json!({ "gateId": gate.id }))
                .await;
            state.hub.publish_push(
                "overview",
                json!({ "reason": "plan_approved", "taskId": tid }),
            );
            let impl_prompt = supervisor_policy::build_plan_approved_prompt(&objective);
            self.ensure_loop_running(state.clone(), tid, Some(impl_prompt))
                .await
                .ok();
        } else if choice == "revise_plan" {
            let note = state
                .store
                .get_gate_note(&gate.id)
                .await
                .unwrap_or_default();
            let fb = if note.trim().is_empty() {
                "请重新审视代码库并完善分步执行计划。"
            } else {
                note.trim()
            };
            state
                .store
                .transition_task_status_with_patch(
                    tid,
                    TaskStatus::Ready,
                    json!({
                        "planPhase": "planning",
                        "activeRunId": Value::Null,
                    }),
                    None,
                )
                .await
                .ok();
            state
                .store
                .upsert_work_unit(
                    tid,
                    &format!("wu_{}_0", short6(tid)),
                    "理解与设计",
                    "running",
                )
                .await
                .ok();
            self.emit_task_event(
                state,
                tid,
                "plan_revision_requested",
                json!({ "gateId": gate.id, "feedback": fb }),
            )
            .await;
            state.hub.publish_push(
                "overview",
                json!({ "reason": "plan_revision_requested", "taskId": tid }),
            );
            let rev_prompt = supervisor_policy::build_plan_mode_prompt(&objective, Some(fb));
            self.ensure_loop_running(state.clone(), tid, Some(rev_prompt))
                .await
                .ok();
        } else if choice == "abort" {
            self.cancel_task(state, tid).await.ok();
        }
    }

    pub(super) async fn followup_stagnation(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        tid: &str,
        choice: &str,
    ) {
        if choice == "retry_new_direction" {
            let ma = state
                .store
                .get_task(tid)
                .await
                .ok()
                .flatten()
                .map(|t| {
                    supervisor_policy::compute_stagnation_retry_max_attempts(
                        t.attempt,
                        t.max_attempts,
                    )
                })
                .unwrap_or(20);
            state
                .store
                .transition_task_status_with_patch(
                    tid,
                    TaskStatus::Ready,
                    json!({ "repeatFailCount": 0, "maxAttempts": ma }),
                    None,
                )
                .await
                .ok();
            self.ensure_loop_running(
                state.clone(),
                tid,
                Some("人工已审阅停滞现场并批准换方向继续。请彻底放弃此前已证伪的实现思路，分析根因后采用不同方案修复，直到通过 Core 独立验收。".into()),
            )
            .await
            .ok();
        } else if choice == "abort" {
            self.cancel_task(state, tid).await.ok();
        }
    }
}
