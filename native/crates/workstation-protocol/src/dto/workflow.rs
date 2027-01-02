use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use workstation_domain::{GraphOp, MobileVerifySpec, WorkflowNodeSpec, WorkflowSpec};

use super::default_true;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeViewRuntime {
    pub status: String,
    pub child_task_id: Option<String>,
    pub child_status: Option<String>,
    pub child_open_gates: i64,
    pub blocked_by_child_gate: bool,
    pub attempt: i64,
    pub summary: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct NodeViewDto {
    pub node_id: String,
    pub id: String,
    pub title: String,
    pub kind: String,
    pub kind_label: String,
    pub status: String,
    pub child_task_id: Option<String>,
    pub child_status: Option<String>,
    pub child_open_gates: i64,
    pub blocked_by_child_gate: bool,
    pub attempt: i64,
    pub summary: String,
    pub updated_at: i64,
    pub depends_on: Vec<String>,
    pub goal: Option<String>,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub verify_commands: Vec<String>,
    pub optional: bool,
    pub timeout_sec: Option<u64>,
    pub locked: bool,
    pub origin: Option<String>,
    pub driver_kind: Option<String>,
    pub isolation_mode: Option<String>,
    pub autonomy_profile: Option<String>,
    pub protected_paths: Vec<String>,
    pub mobile: Option<MobileVerifySpec>,
    pub notes: Option<String>,
    pub auto_retry: Option<u32>,
    pub on_failure: Option<String>,
}

pub fn build_node_view_dto(
    n: &WorkflowNodeSpec,
    kind_label: &str,
    rt: NodeViewRuntime,
) -> NodeViewDto {
    NodeViewDto {
        node_id: n.id.clone(),
        id: n.id.clone(),
        title: n.title.clone(),
        kind: n.kind.clone(),
        kind_label: kind_label.to_string(),
        status: rt.status,
        child_task_id: rt.child_task_id,
        child_status: rt.child_status,
        child_open_gates: rt.child_open_gates,
        blocked_by_child_gate: rt.blocked_by_child_gate,
        attempt: rt.attempt,
        summary: rt.summary,
        updated_at: rt.updated_at,
        depends_on: n.depends_on.clone(),
        goal: n.goal.clone(),
        command: n.command.clone(),
        cwd: n.cwd.clone(),
        verify_commands: n.verify_commands.clone(),
        optional: n.optional.unwrap_or(false),
        timeout_sec: n.timeout_sec,
        locked: n.locked.unwrap_or(false),
        origin: n.origin.clone(),
        driver_kind: n.driver_kind.clone(),
        isolation_mode: n.isolation_mode.clone(),
        autonomy_profile: n.autonomy_profile.clone(),
        protected_paths: n.protected_paths.clone(),
        mobile: n.mobile.clone(),
        notes: n.notes.clone(),
        auto_retry: n.auto_retry,
        on_failure: n.on_failure.clone(),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GetGraphResp {
    pub task_id: String,
    pub mode: String,
    pub supported: bool,
    pub graph_version: i64,
    pub max_parallel: usize,
    pub name: String,
    pub verify_commands: Vec<String>,
    pub cwd: String,
    pub has_parent_mobile: bool,
    pub spec: Option<WorkflowSpec>,
    pub layout: Value,
    pub source_template_id: Option<String>,
    pub source_template_version: Option<i64>,
    pub layers: Vec<Vec<String>>,
    pub nodes: Vec<NodeViewDto>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApplyGraphRequest {
    #[serde(alias = "id")]
    pub task_id: String,
    pub spec: WorkflowSpec,
    #[serde(default)]
    pub expected_graph_version: Option<i64>,
    #[serde(default)]
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub layout: Option<Value>,
    #[serde(default = "default_true")]
    pub start: bool,
    #[serde(default)]
    pub reset_done_node_ids: Vec<String>,
    #[serde(default)]
    pub reset_changed_done: bool,
    #[serde(default)]
    pub force_locked: bool,
    #[serde(default)]
    pub cancel_node_ids: Vec<String>,
    #[serde(default)]
    pub detach_removed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowMutateRequest {
    #[serde(alias = "id")]
    pub task_id: String,
    #[serde(default)]
    pub ops: Vec<GraphOp>,
    #[serde(default)]
    pub expected_graph_version: Option<i64>,
    #[serde(default)]
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowValidateRequest {
    pub spec: WorkflowSpec,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub verify_commands: Option<Vec<String>>,
    #[serde(default)]
    pub has_parent_mobile: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SaveLayoutRequest {
    pub task_id: String,
    pub layout: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SaveLayoutResponse {
    pub ok: bool,
    pub saved_at: i64,
    pub graph_version: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateListQuery {
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub include_archived: bool,
    #[serde(default = "default_tpl_limit")]
    pub limit: i64,
    #[serde(default)]
    pub offset: i64,
}

fn default_tpl_limit() -> i64 {
    50
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TemplateInput {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub template_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub spec: Option<WorkflowSpec>,
    #[serde(default)]
    pub layout: Option<Value>,
    #[serde(default)]
    pub publish: Option<bool>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub expected_updated_at: Option<i64>,
    #[serde(default)]
    pub expected_head_version: Option<i64>,
    #[serde(default)]
    pub force: Option<bool>,
    #[serde(default)]
    pub version: Option<i64>,
    #[serde(default)]
    pub archived: Option<bool>,
}

impl TemplateInput {
    pub fn resolved_id(&self) -> Option<String> {
        self.id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.template_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .map(str::to_string)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDiffRequest {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub base_spec: Option<WorkflowSpec>,
    #[serde(default)]
    pub target_spec: Option<WorkflowSpec>,
    #[serde(default)]
    pub base_graph_version: Option<i64>,
    #[serde(default)]
    pub target_graph_version: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ValidationIssue {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowStats {
    pub node_count: usize,
    pub edge_count: usize,
    pub layer_count: usize,
    pub critical_path_length: usize,
    pub components: usize,
    pub max_parallel: usize,
    pub estimated_timeout_sec: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowValidation {
    pub ok: bool,
    pub errors: Vec<ValidationIssue>,
    pub warnings: Vec<ValidationIssue>,
    pub hints: Vec<ValidationIssue>,
    pub stats: WorkflowStats,
}
