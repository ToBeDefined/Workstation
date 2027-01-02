use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use super::{ValidationIssue, WorkflowStats, WorkflowValidation};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowNodeSnapshotItem {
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
    pub verify_commands: Vec<String>,
    pub optional: bool,
    pub locked: bool,
    pub protected_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowNodesSnapshotResponse {
    pub nodes: Vec<WorkflowNodeSnapshotItem>,
    pub spec: Option<Value>,
    pub graph_version: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowMutationResponse {
    pub task_id: String,
    pub graph_version: i64,
    pub previous_version: i64,
    pub spec: Value,
    pub layout: Value,
    pub idempotent_replay: bool,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowTemplateSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub tags: Vec<String>,
    pub builtin: bool,
    pub head_version: i64,
    pub node_count: i64,
    pub has_draft: bool,
    pub archived: bool,
    pub use_count: i64,
    pub last_used_at: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowTemplateListResponse {
    pub templates: Vec<WorkflowTemplateSummary>,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowTemplateVersionMeta {
    pub version: i64,
    pub note: String,
    pub created_at: i64,
    pub node_count: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowTemplateDetail {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub tags: Vec<String>,
    pub builtin: bool,
    pub head_version: i64,
    pub published_spec: Value,
    pub layout: Value,
    pub draft: Value,
    pub has_draft: bool,
    pub archived: bool,
    pub use_count: i64,
    pub last_used_at: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowTemplateDetailResponse {
    pub template: WorkflowTemplateDetail,
    pub versions: Vec<WorkflowTemplateVersionMeta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowTemplateVersionListResponse {
    pub template_id: String,
    pub versions: Vec<WorkflowTemplateVersionMeta>,
    pub total: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowTemplateVersionResponse {
    pub template_id: String,
    pub version: i64,
    pub spec: Value,
    pub layout: Value,
    pub note: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowArchiveTemplateResponse {
    pub id: String,
    pub archived: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowValidateResponse {
    pub ok: bool,
    pub errors: Vec<ValidationIssue>,
    pub warnings: Vec<ValidationIssue>,
    pub hints: Vec<ValidationIssue>,
    pub stats: WorkflowStats,
    pub detected_commands: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowHistoryEntry {
    pub graph_version: i64,
    pub previous_version: i64,
    pub actor: String,
    pub reason: String,
    pub ops_count: i64,
    pub node_count: i64,
    pub created_at: i64,
    pub has_snapshot: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowHistoryResponse {
    pub task_id: String,
    pub current_graph_version: i64,
    pub versions: Vec<WorkflowHistoryEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateDraftSaveResponse {
    pub id: String,
    pub saved_at: i64,
    pub updated_at: i64,
    pub head_version: i64,
    pub has_draft: bool,
    pub draft: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplatePublishResponse {
    pub id: String,
    pub version: i64,
    pub head_version: i64,
    pub spec: Value,
    pub layout: Value,
    pub saved_at: i64,
    pub updated_at: i64,
    pub note: String,
    pub validation: WorkflowValidation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphVersionEntry {
    pub task_id: String,
    pub graph_version: i64,
    pub previous_version: i64,
    pub spec: Value,
    pub actor: String,
    pub reason: String,
    pub created_at: i64,
}
