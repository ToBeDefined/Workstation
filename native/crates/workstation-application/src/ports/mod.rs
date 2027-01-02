pub use task_patch::TaskPatch;
mod task_patch;
use crate::error::AppError;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use workstation_domain::planner::{NodeRowWrite, NodeRuntimeInfo};
use workstation_protocol::EventEnvelope;
pub use workstation_protocol::{
    GraphVersionEntry, OutboxPayload, TemplateDraftSaveResponse, TemplateInput,
    TemplatePublishResponse, WorkflowTemplateDetailResponse,
};

mod code_host;
mod gitops;
mod mobile;
mod mobile_verify;
mod repositories;
mod services;
mod system;
mod task_gate;
mod workflow;

pub use code_host::*;
pub use gitops::*;
pub use mobile::*;
pub use mobile_verify::*;
pub use repositories::*;
pub use services::*;
pub use system::*;
pub use task_gate::*;
pub use workflow::*;

pub trait Clock: Send + Sync {
    fn now_ms(&self) -> i64;
}

pub trait EventBroadcaster: Send + Sync {
    fn broadcast(&self, ev: &EventEnvelope);
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskHeader {
    pub id: String,
    pub mode: String,
    pub status: String,
    pub objective: String,
    pub graph_version: i64,
}

#[derive(Debug, Clone)]
pub struct OutboxEvent {
    pub task_id: Option<String>,
    pub run_id: Option<String>,
    pub kind: String,
    pub payload: OutboxPayload,
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, AppError>> + Send + 'a>>;

pub trait UnitOfWorkTx {
    fn idempotency_lookup(
        &mut self,
        scope: &str,
        task_id: &str,
        key: &str,
    ) -> Result<Option<String>, AppError>;
    fn idempotency_record(
        &mut self,
        scope: &str,
        task_id: &str,
        key: &str,
        response_json: &str,
        now_ms: i64,
    ) -> Result<(), AppError>;

    fn task_header(&mut self, task_id: &str) -> Result<Option<TaskHeader>, AppError>;
    fn load_spec_and_layout(
        &mut self,
        task_id: &str,
    ) -> Result<(Option<String>, Option<String>), AppError>;
    fn graph_version_spec(
        &mut self,
        task_id: &str,
        graph_version: i64,
        current_version: i64,
    ) -> Result<Option<String>, AppError>;
    fn graph_version_entry(
        &mut self,
        task_id: &str,
        graph_version: i64,
    ) -> Result<Option<GraphVersionEntry>, AppError>;
    fn runtime_states(
        &mut self,
        task_id: &str,
    ) -> Result<HashMap<String, NodeRuntimeInfo>, AppError>;

    fn save_layout(
        &mut self,
        task_id: &str,
        layout_json: &str,
        now_ms: i64,
    ) -> Result<(), AppError>;
    fn save_graph_spec(
        &mut self,
        task_id: &str,
        spec_json: &str,
        layout_json: Option<&str>,
        next_version: i64,
        now_ms: i64,
    ) -> Result<(), AppError>;
    fn write_node_rows(
        &mut self,
        task_id: &str,
        writes: &[NodeRowWrite],
        now_ms: i64,
    ) -> Result<(), AppError>;
    fn cancel_open_gates_for_nodes(
        &mut self,
        task_id: &str,
        node_ids: &[String],
        now_ms: i64,
    ) -> Result<Vec<String>, AppError>;
    fn prune_graph_history(
        &mut self,
        task_id: &str,
        keep_from_version: i64,
        now_ms: i64,
    ) -> Result<(), AppError>;
    fn insert_graph_version(&mut self, record: GraphVersionInsert<'_>) -> Result<(), AppError>;
    fn revive_task_to_ready(&mut self, task_id: &str) -> Result<(), AppError>;
    fn clear_waiting_gate_if_no_open_gates(&mut self, task_id: &str) -> Result<(), AppError>;
}

pub struct GraphVersionInsert<'a> {
    pub task_id: &'a str,
    pub graph_version: i64,
    pub previous_version: i64,
    pub spec_json: &'a str,
    pub ops_json: &'a str,
    pub actor: &'a str,
    pub reason: &'a str,
    pub idem_key: Option<&'a str>,
    pub now_ms: i64,
}

pub type UnitOfWorkFn<T> = Box<
    dyn FnOnce(&mut dyn UnitOfWorkTx, &mut Vec<OutboxEvent>) -> Result<T, AppError>
        + Send
        + 'static,
>;

pub trait UnitOfWork: Send + Sync {
    fn run<T: Send + 'static>(
        &self,
        work: UnitOfWorkFn<T>,
    ) -> Pin<Box<dyn Future<Output = Result<T, AppError>> + Send>>;
}

pub trait IdempotencyRepository: Send + Sync {
    fn prune_expired(&self, cutoff_ms: i64) -> BoxFuture<'_, u64>;
}

pub trait TemplateGateway: Send + Sync {
    fn create_template(
        &self,
        input: TemplateInput,
    ) -> BoxFuture<'_, WorkflowTemplateDetailResponse>;
    fn save_draft(&self, input: TemplateInput) -> BoxFuture<'_, TemplateDraftSaveResponse>;
    fn publish_template(&self, input: TemplateInput) -> BoxFuture<'_, TemplatePublishResponse>;
    fn rollback_template(&self, input: TemplateInput) -> BoxFuture<'_, TemplatePublishResponse>;
}

pub trait EngineControlPort: Send + Sync {
    fn notify_graph_changed(&self, task_id: &str);
}
