mod graph;
mod query;
mod template;
mod tx;

#[cfg(test)]
mod tests;

pub use template::TemplateAppService;

use crate::ports::{Clock, UnitOfWork};
use serde_json::Value;
use std::sync::Arc;
use workstation_domain::WorkflowSpec;

#[derive(Debug)]
pub struct ApplyGraphOutcome {
    pub result: Value,
    pub cancel_child_task_ids: Vec<String>,
    pub should_spawn: bool,
}

pub struct DiffGraphQuery {
    pub task_id: Option<String>,
    pub base_spec: Option<WorkflowSpec>,
    pub target_spec: Option<WorkflowSpec>,
    pub base_graph_version: Option<i64>,
    pub target_graph_version: Option<i64>,
}

pub struct InstanceGraphAppService<U: UnitOfWork> {
    pub uow: Arc<U>,
    pub clock: Arc<dyn Clock>,
}

fn truncate_str(s: &str, max: usize) -> String {
    workstation_domain::model::truncate_chars(s, max).to_string()
}
