use super::tx::{GraphTxArgs, PlannedTx};
use super::{ApplyGraphOutcome, InstanceGraphAppService};
use crate::error::AppError;
use crate::policy::{ActorContext, GraphMutationPolicy};
use crate::ports::{Clock, UnitOfWork};
use crate::security_policy::{
    reject_remote_workflow_mutate_overrides, reject_remote_workflow_spec_overrides,
};
use serde_json::{Value, json};
use std::sync::Arc;
use workstation_domain::DomainError;
use workstation_domain::planner::{ApplySpecOptions, plan_apply_spec, plan_graph_mutation};
use workstation_protocol::{ApplyGraphRequest, WorkflowMutateRequest};

impl<U: UnitOfWork> InstanceGraphAppService<U> {
    pub fn new(uow: Arc<U>, clock: Arc<dyn Clock>) -> Self {
        Self { uow, clock }
    }

    pub async fn apply_spec(
        &self,
        req: ApplyGraphRequest,
        actor: &ActorContext,
    ) -> Result<ApplyGraphOutcome, AppError> {
        let policy = GraphMutationPolicy::for_actor(actor);
        if req.force_locked && !policy.allow_force_locked {
            return Err(DomainError::PolicyDenied {
                rule: "当前调用方无权使用 forceLocked 绕过 locked 关键锚点保护".to_string(),
            }
            .into());
        }
        reject_remote_workflow_spec_overrides(actor, &req.spec)?;
        let opts = ApplySpecOptions {
            reset_done_ids: req.reset_done_node_ids.clone(),
            reset_changed_done: req.reset_changed_done,
            force_locked: req.force_locked,
            cancel_node_ids: req.cancel_node_ids.clone(),
            detach_removed: req.detach_removed,
        };
        let target = req.spec.clone();
        let layout = req.layout.clone();
        let reason = req
            .reason
            .clone()
            .unwrap_or_else(|| "在线编排画布应用".to_string());
        let actor_id = req.actor.clone().unwrap_or_else(|| actor.actor_id.clone());
        self.run_graph_tx(GraphTxArgs {
            task_id: req.task_id,
            expected_gv: req.expected_graph_version,
            idem_key: req.idempotency_key,
            actor: actor_id,
            reason,
            revive: req.start,
            default_reason: "在线编排画布应用".to_string(),
            plan_fn: Box::new(move |cur_spec, cur_rows, _cur_gv| {
                let (plan, diff) = plan_apply_spec(cur_spec, cur_rows, &target, &opts)?;
                let diff_summary = diff.get("summary").cloned().unwrap_or(Value::Null);
                let ops_json = json!([{ "op": "applySpec", "summary": diff_summary }]);
                Ok(PlannedTx {
                    plan,
                    ops_json,
                    layout: layout.clone(),
                    extra_result: Some(json!({ "diff": diff, "applied": true })),
                })
            }),
        })
        .await
    }

    pub async fn mutate(
        &self,
        req: WorkflowMutateRequest,
        actor: &ActorContext,
    ) -> Result<ApplyGraphOutcome, AppError> {
        if req.ops.is_empty() {
            return Err(DomainError::invalid("workflow.mutate ops 不能为空").into());
        }
        reject_remote_workflow_mutate_overrides(actor, &req)?;
        let reason = req.reason.clone().unwrap_or_default();
        let actor_id = req.actor.clone().unwrap_or_else(|| actor.actor_id.clone());
        let ops_for_plan = req.ops.clone();
        self.run_graph_tx(GraphTxArgs {
            task_id: req.task_id,
            expected_gv: req.expected_graph_version,
            idem_key: req.idempotency_key,
            actor: actor_id,
            reason,
            revive: true,
            default_reason: "".to_string(),
            plan_fn: Box::new(move |cur_spec, cur_rows, _cur_gv| {
                let plan = plan_graph_mutation(cur_spec, cur_rows, &ops_for_plan)?;
                let ops_summary: Vec<Value> = ops_for_plan
                    .iter()
                    .map(|o| serde_json::to_value(o).unwrap_or(Value::Null))
                    .collect();
                Ok(PlannedTx {
                    plan,
                    ops_json: Value::Array(ops_summary),
                    layout: None,
                    extra_result: None,
                })
            }),
        })
        .await
    }
}
