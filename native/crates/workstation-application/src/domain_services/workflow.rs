use crate::error::AppError;
use crate::policy::ActorContext;
use crate::ports::{WorkflowPort, WorkflowRollbackRequest};
use crate::security_policy::{
    reject_remote_workflow_mutate_overrides, reject_remote_workflow_spec_overrides,
};
use crate::services::TemplateAppService;
use serde_json::Value;
use std::sync::Arc;
use workstation_domain::WorkflowSpec;
use workstation_protocol::{
    ApplyGraphRequest, TemplateInput, TemplateListQuery, WorkflowMutateRequest,
    WorkflowValidateRequest,
};

macro_rules! encode_response {
    ($value:expr $(,)?) => {
        serde_json::to_value($value)
            .map_err(|e| AppError::internal(format!("workflow response serialize failed: {}", e)))
    };
}

pub struct WorkflowAppService<'a> {
    port: &'a dyn WorkflowPort,
    templates: Arc<TemplateAppService>,
}

impl<'a> WorkflowAppService<'a> {
    pub fn new(port: &'a dyn WorkflowPort, templates: Arc<TemplateAppService>) -> Self {
        Self { port, templates }
    }

    pub async fn nodes(&self, task_id: &str) -> Result<Value, AppError> {
        encode_response!(self.port.get_nodes_snapshot(task_id).await?)
    }

    pub async fn get_graph(&self, task_id: &str) -> Result<Value, AppError> {
        encode_response!(self.port.get_graph(task_id).await?)
    }

    pub async fn mutate(
        &self,
        mut req: WorkflowMutateRequest,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        reject_remote_workflow_mutate_overrides(actor, &req)?;
        if actor.is_remote() {
            req.actor = Some(actor.actor_id.clone());
        }
        encode_response!(self.port.mutate_workflow(req).await?)
    }

    pub async fn list_templates(&self, query: TemplateListQuery) -> Result<Value, AppError> {
        encode_response!(self.port.list_templates(query).await?)
    }

    pub async fn get_template(&self, id: &str) -> Result<Value, AppError> {
        let detail = self
            .port
            .get_template(id)
            .await?
            .ok_or_else(|| AppError::not_found(format!("模板不存在: {}", id)))?;
        encode_response!(detail)
    }

    pub async fn create_template(
        &self,
        input: TemplateInput,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        if let Some(sp) = input.spec.as_ref() {
            reject_remote_workflow_spec_overrides(actor, sp)?;
        }
        self.templates.create_template(input).await
    }

    pub async fn save_draft(
        &self,
        input: TemplateInput,
        requested_actor: Option<&str>,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        if let Some(sp) = input.spec.as_ref() {
            reject_remote_workflow_spec_overrides(actor, sp)?;
        }
        let effective = actor.with_requested_actor(requested_actor);
        self.templates.save_draft(input, &effective).await
    }

    pub async fn publish_template(
        &self,
        input: TemplateInput,
        requested_actor: Option<&str>,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        if let Some(sp) = input.spec.as_ref() {
            reject_remote_workflow_spec_overrides(actor, sp)?;
        }
        let effective = actor.with_requested_actor(requested_actor);
        self.templates.publish_template(input, &effective).await
    }

    pub async fn list_template_versions(
        &self,
        template_id: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Value, AppError> {
        encode_response!(
            self.port
                .list_template_versions(template_id, limit, offset)
                .await?,
        )
    }

    pub async fn get_template_version(
        &self,
        template_id: &str,
        version: i64,
    ) -> Result<Value, AppError> {
        let detail = self
            .port
            .get_template_version(template_id, version)
            .await?
            .ok_or_else(|| AppError::not_found(format!("模板版本 v{} 不存在", version)))?;
        encode_response!(detail)
    }

    pub async fn rollback_template(
        &self,
        input: TemplateInput,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        if actor.is_remote()
            && let (Some(tid), Some(ver)) = (input.resolved_id(), input.version)
            && let Some(v) = self.port.get_template_version(&tid, ver).await?
        {
            let spec: WorkflowSpec = serde_json::from_value(v.spec).map_err(|e| {
                AppError::internal(format!("stored template version parse failed: {}", e))
            })?;
            reject_remote_workflow_spec_overrides(actor, &spec)?;
        }
        self.templates.rollback_template(input).await
    }

    pub async fn duplicate_template(
        &self,
        id: &str,
        name: Option<String>,
        version: Option<i64>,
    ) -> Result<Value, AppError> {
        encode_response!(self.port.duplicate_template(id, name, version).await?)
    }

    pub async fn archive_template(&self, id: &str, archived: bool) -> Result<Value, AppError> {
        encode_response!(self.port.archive_template(id, archived).await?)
    }

    pub async fn validate(
        &self,
        req: WorkflowValidateRequest,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        encode_response!(self.port.validate_workflow(req, actor).await?)
    }

    pub async fn history(&self, task_id: &str, limit: i64) -> Result<Value, AppError> {
        encode_response!(self.port.list_history(task_id, limit).await?)
    }

    pub async fn apply_spec(
        &self,
        mut req: ApplyGraphRequest,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        reject_remote_workflow_spec_overrides(actor, &req.spec)?;
        if actor.is_remote() {
            req.actor = Some(actor.actor_id.clone());
        }
        encode_response!(self.port.apply_workflow_spec(req).await?)
    }

    pub async fn rollback(
        &self,
        req: WorkflowRollbackRequest,
        actor: &ActorContext,
    ) -> Result<Value, AppError> {
        encode_response!(self.port.rollback_workflow(req, actor).await?)
    }
}
