use super::{ApplyGraphOutcome, DiffGraphQuery, InstanceGraphAppService, truncate_str};
use crate::error::AppError;
use crate::policy::{ActorContext, GraphMutationPolicy};
use crate::ports::{UnitOfWork, WorkflowRollbackRequest};
use crate::security_policy::reject_remote_workflow_spec_overrides;
use crate::workflow_policy::complete_layout;
use serde_json::{Value, json};
use workstation_domain::planner::diff_workflow_specs;
use workstation_domain::{DomainError, WorkflowSpec};
use workstation_protocol::{ApplyGraphRequest, SaveLayoutRequest, SaveLayoutResponse};

impl<U: UnitOfWork> InstanceGraphAppService<U> {
    pub async fn rollback(
        &self,
        req: WorkflowRollbackRequest,
        actor: &ActorContext,
    ) -> Result<ApplyGraphOutcome, AppError> {
        let policy = GraphMutationPolicy::for_actor(actor);
        if req.force_locked && !policy.allow_force_locked {
            return Err(DomainError::PolicyDenied {
                rule: "当前调用方无权使用 forceLocked 绕过 locked 关键锚点保护".to_string(),
            }
            .into());
        }
        let task_id = req.task_id.clone();
        let target_gv = req.target_graph_version;
        let (spec, cur_layout) = self
            .uow
            .run(Box::new(move |tx, _events| {
                let entry = tx
                    .graph_version_entry(&task_id, target_gv)?
                    .ok_or_else(|| {
                        AppError::not_found(format!("图版本 v{} 快照不存在", target_gv))
                    })?;
                let spec: WorkflowSpec = serde_json::from_value(entry.spec)
                    .map_err(|e| AppError::internal(format!("历史快照 spec 解析失败: {}", e)))?;
                let (_, layout_js) = tx.load_spec_and_layout(&task_id)?;
                let cur_layout = layout_js
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                    .unwrap_or_else(|| json!({}));
                Ok((spec, cur_layout))
            }))
            .await?;

        reject_remote_workflow_spec_overrides(actor, &spec)?;
        let layout = complete_layout(Some(&cur_layout), &spec);
        let apply_req = ApplyGraphRequest {
            task_id: req.task_id,
            spec,
            expected_graph_version: req.expected_graph_version,
            idempotency_key: None,
            actor: Some("rollback".to_string()),
            reason: Some(format!("回滚到图 v{}（生成新版本）", target_gv)),
            layout: Some(layout),
            start: req.start,
            reset_done_node_ids: req.reset_done_node_ids,
            reset_changed_done: false,
            force_locked: req.force_locked,
            cancel_node_ids: Vec::new(),
            detach_removed: false,
        };
        self.apply_spec(apply_req, actor).await
    }

    pub async fn diff(&self, q: DiffGraphQuery) -> Result<Value, AppError> {
        if let (Some(b), Some(t)) = (q.base_spec.clone(), q.target_spec.clone()) {
            return Ok(diff_workflow_specs(&b, &t));
        }
        let task_id = q
            .task_id
            .clone()
            .ok_or_else(|| DomainError::invalid("taskId or (baseSpec,targetSpec) required"))?;
        self.uow
            .run(Box::new(move |tx, _events| {
                let cur_gv = tx
                    .task_header(&task_id)?
                    .map(|h| h.graph_version)
                    .unwrap_or(1);
                let target_gv = q.target_graph_version.unwrap_or(cur_gv);
                let base_gv = q.base_graph_version.unwrap_or_else(|| {
                    if target_gv < cur_gv {
                        target_gv
                    } else {
                        (target_gv - 1).max(1)
                    }
                });
                let base_v = tx
                    .graph_version_spec(&task_id, base_gv, cur_gv)?
                    .ok_or_else(|| DomainError::SnapshotNotFound {
                        task_id: task_id.clone(),
                        graph_version: base_gv,
                    })?;
                let target_v = tx
                    .graph_version_spec(&task_id, target_gv, cur_gv)?
                    .ok_or_else(|| DomainError::SnapshotNotFound {
                        task_id: task_id.clone(),
                        graph_version: target_gv,
                    })?;
                let b: WorkflowSpec = serde_json::from_str(&base_v)
                    .map_err(|e| DomainError::invalid(format!("baseSpec 格式错误: {}", e)))?;
                let t: WorkflowSpec = serde_json::from_str(&target_v)
                    .map_err(|e| DomainError::invalid(format!("targetSpec 格式错误: {}", e)))?;
                Ok(diff_workflow_specs(&b, &t))
            }))
            .await
    }

    pub async fn save_layout(
        &self,
        req: SaveLayoutRequest,
    ) -> Result<SaveLayoutResponse, AppError> {
        let now_ms = self.clock.now_ms();
        let task_id = req.task_id;
        let layout_json = truncate_str(&req.layout.to_string(), 256 * 1024);
        self.uow
            .run(Box::new(move |tx, _events| {
                let header = tx
                    .task_header(&task_id)?
                    .ok_or_else(|| DomainError::not_found("任务", &task_id))?;
                if header.mode != "workflow" {
                    return Err(
                        DomainError::invalid("只有 mode=workflow 的任务支持保存 DAG 布局").into(),
                    );
                }
                tx.save_layout(&task_id, &layout_json, now_ms)?;
                Ok(SaveLayoutResponse {
                    ok: true,
                    saved_at: now_ms,
                    graph_version: header.graph_version,
                })
            }))
            .await
    }

    pub async fn get_version_with_diff(
        &self,
        task_id: &str,
        graph_version: i64,
    ) -> Result<Value, AppError> {
        let tid = task_id.to_string();
        self.uow
            .run(Box::new(move |tx, _events| {
                let entry = tx
                    .graph_version_entry(&tid, graph_version)?
                    .ok_or_else(|| DomainError::SnapshotNotFound {
                        task_id: tid.clone(),
                        graph_version,
                    })?;
                let (cur_spec_json, _) = tx.load_spec_and_layout(&tid)?;
                let diff_cur = if let Some(cur_sv) = cur_spec_json
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok())
                {
                    match (
                        serde_json::from_value::<WorkflowSpec>(entry.spec.clone()),
                        serde_json::from_value::<WorkflowSpec>(cur_sv),
                    ) {
                        (Ok(hs), Ok(cs)) => diff_workflow_specs(&hs, &cs),
                        _ => Value::Null,
                    }
                } else {
                    Value::Null
                };
                let mut entry_value = serde_json::to_value(entry).map_err(|e| {
                    AppError::internal(format!("graph version serialize failed: {}", e))
                })?;
                if let Some(obj) = entry_value.as_object_mut() {
                    obj.insert("diffWithCurrent".into(), diff_cur);
                }
                Ok(entry_value)
            }))
            .await
    }
}
