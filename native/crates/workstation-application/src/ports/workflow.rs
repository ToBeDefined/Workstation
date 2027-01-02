use super::BoxFuture;
use crate::policy::ActorContext;

pub use workstation_protocol::{
    ApplyGraphRequest, GetGraphResp, TemplateListQuery, WorkflowArchiveTemplateResponse,
    WorkflowHistoryResponse, WorkflowMutateRequest, WorkflowMutationResponse,
    WorkflowNodesSnapshotResponse, WorkflowTemplateDetailResponse, WorkflowTemplateListResponse,
    WorkflowTemplateVersionListResponse, WorkflowTemplateVersionResponse, WorkflowValidateRequest,
    WorkflowValidateResponse,
};

#[derive(Debug, Clone)]
pub struct WorkflowRollbackRequest {
    pub task_id: String,
    pub target_graph_version: i64,
    pub expected_graph_version: Option<i64>,
    pub start: bool,
    pub reset_done_node_ids: Vec<String>,
    pub force_locked: bool,
}

pub trait WorkflowPort: Send + Sync {
    fn get_nodes_snapshot(&self, task_id: &str) -> BoxFuture<'_, WorkflowNodesSnapshotResponse>;
    fn get_graph(&self, task_id: &str) -> BoxFuture<'_, GetGraphResp>;
    fn mutate_workflow(
        &self,
        req: WorkflowMutateRequest,
    ) -> BoxFuture<'_, WorkflowMutationResponse>;
    fn apply_workflow_spec(
        &self,
        req: ApplyGraphRequest,
    ) -> BoxFuture<'_, WorkflowMutationResponse>;
    fn rollback_workflow(
        &self,
        req: WorkflowRollbackRequest,
        actor: &ActorContext,
    ) -> BoxFuture<'_, WorkflowMutationResponse>;
    fn list_templates(
        &self,
        query: TemplateListQuery,
    ) -> BoxFuture<'_, WorkflowTemplateListResponse>;
    fn get_template(&self, id: &str) -> BoxFuture<'_, Option<WorkflowTemplateDetailResponse>>;
    fn list_template_versions(
        &self,
        template_id: &str,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, WorkflowTemplateVersionListResponse>;
    fn get_template_version(
        &self,
        template_id: &str,
        version: i64,
    ) -> BoxFuture<'_, Option<WorkflowTemplateVersionResponse>>;
    fn duplicate_template(
        &self,
        id: &str,
        name: Option<String>,
        version: Option<i64>,
    ) -> BoxFuture<'_, WorkflowTemplateDetailResponse>;
    fn archive_template(
        &self,
        id: &str,
        archived: bool,
    ) -> BoxFuture<'_, WorkflowArchiveTemplateResponse>;
    fn validate_workflow(
        &self,
        req: WorkflowValidateRequest,
        actor: &ActorContext,
    ) -> BoxFuture<'_, WorkflowValidateResponse>;
    fn list_history(&self, task_id: &str, limit: i64) -> BoxFuture<'_, WorkflowHistoryResponse>;
}
