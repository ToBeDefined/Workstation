use crate::AppState;
use crate::supervisor::Supervisor;
use crate::types::*;
use std::sync::Arc;

mod budget_verify;
mod interrupted;
mod plan;

impl Supervisor {
    pub(crate) async fn handle_gate_resolved_followup(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        gate: &GateRecord,
    ) {
        self.notify_gate_resolved(gate.clone());
        let Some(tid) = &gate.task_id else { return };
        let choice = gate.choice.as_deref().unwrap_or("");
        let cur_status = state
            .store
            .get_task(tid)
            .await
            .ok()
            .flatten()
            .map(|t| t.status)
            .unwrap_or_default();
        if cur_status == "cancelled" && gate.kind != "permission" {
            return;
        }
        match gate.kind.as_str() {
            "stagnation" => self.followup_stagnation(state, tid, choice).await,
            "budget" => self.followup_budget(state, tid, gate, choice).await,
            "verify_required" => {
                self.followup_verify_required(state, tid, gate, choice)
                    .await
            }
            "plan_approval" => self.followup_plan_approval(state, gate, tid, choice).await,
            "interrupted" => self.followup_interrupted(state, tid, choice).await,
            "workflow_node_failed" => {
                self.followup_workflow_node_failed(state, tid, gate, choice, &cur_status)
                    .await
            }
            "workflow_approval" => {
                self.followup_workflow_approval(state, tid, choice, &cur_status)
                    .await
            }
            "infra_paused" | "pool_exhausted" | "device_busy" => {
                self.followup_infra_retry(state, tid, choice).await
            }
            _ => {}
        }
    }
}
