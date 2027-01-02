use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use workstation_domain::{MobileVerifySpec, WorkflowSpec};

use super::default_true;
use super::gate::GateRecord;
use super::task::{
    CheckpointRecord, DecisionRecord, HypothesisRecord, PromptAttachment, RunRecord, TaskRecord,
    VerificationRecord, WorkUnitRecord,
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
    pub goal: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub driver_kind: Option<String>,
    #[serde(default)]
    pub isolation_mode: Option<String>,
    #[serde(default)]
    pub autonomy_profile: Option<String>,
    #[serde(default)]
    pub verify_commands: Vec<String>,
    #[serde(default)]
    pub protected_paths: Vec<String>,
    #[serde(default)]
    pub acceptance_contract: Option<Value>,
    #[serde(default)]
    pub budget_usd: Option<f64>,
    #[serde(default)]
    pub max_attempts: Option<i64>,
    #[serde(default)]
    pub idempotency_key: Option<String>,
    #[serde(default = "default_true")]
    pub auto_start: bool,
    #[serde(default)]
    pub parent_task_id: Option<String>,
    #[serde(default)]
    pub pool_slot_id: Option<String>,
    #[serde(default)]
    pub driver_command: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub mobile: Option<MobileVerifySpec>,
    #[serde(default)]
    pub workflow_spec: Option<Value>,
    #[serde(default)]
    pub template_id: Option<String>,
    #[serde(default)]
    pub mcp_servers: Vec<Value>,
    #[serde(default)]
    pub template_version: Option<i64>,
    #[serde(default)]
    pub workflow_layout: Option<Value>,
    #[serde(default)]
    pub plan_mode: bool,
    #[serde(default)]
    pub attachments: Vec<PromptAttachment>,
}
#[derive(Debug, Clone)]
pub struct OverviewSnapshot {
    pub tasks: Vec<TaskRecord>,
    pub open_gates: Vec<GateRecord>,
    pub cost_known_tasks: std::collections::HashSet<String>,
}

#[derive(Debug, Clone)]
pub struct MissionSnapshot {
    pub task: TaskRecord,
    pub hypotheses: Vec<HypothesisRecord>,
    pub decisions: Vec<DecisionRecord>,
    pub work_units: Vec<WorkUnitRecord>,
    pub verifications: Vec<VerificationRecord>,
    pub runs: Vec<RunRecord>,
    pub open_gates: Vec<GateRecord>,
    pub queued_steer_count: i64,
    pub checkpoints: Vec<CheckpointRecord>,
    pub child_open_gates: Vec<GateRecord>,
    pub workflow_nodes: Vec<Value>,
    pub mobile_runs: Vec<Value>,
    pub total_tokens: i64,
    pub cost_known: bool,
    pub context_used: Option<i64>,
    pub context_size: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct WorkflowGraphSnapshot {
    pub task: TaskRecord,
    pub graph_version: i64,
    pub workflow_spec: Option<Value>,
    pub runtime_nodes: Vec<Value>,
    pub child_runtime_map: std::collections::HashMap<String, (String, i64)>,
    pub raw_layout: Value,
    pub source_template_id: Option<String>,
    pub source_template_version: Option<i64>,
    pub has_parent_mobile: bool,
}

#[derive(Debug, Clone)]
pub struct WorkflowNodesSnapshot {
    pub nodes: Vec<Value>,
    pub spec: Option<Value>,
    pub graph_version: i64,
}

#[derive(Debug, Clone)]
pub struct CapsuleInputs {
    pub hypotheses: Vec<HypothesisRecord>,
    pub decisions: Vec<DecisionRecord>,
    pub work_units: Vec<WorkUnitRecord>,
    pub verifications: Vec<VerificationRecord>,
    pub runs: Vec<RunRecord>,
    pub event_count: i64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedAuthToken {
    pub scopes: Vec<String>,
    pub principal_id: String,
    pub jwk_thumbprint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TemplateSeedOwned {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub tags: Vec<String>,
    pub spec: WorkflowSpec,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct LaunchWorkflowNodeSeed {
    pub node_id: String,
    pub title: String,
    pub kind: String,
}

#[derive(Debug, Clone)]
pub struct LaunchTaskBundle {
    pub req: LaunchRequest,
    pub mode: String,
    pub origin: String,
    pub mobile_spec_json: Option<String>,
    pub workflow_spec_json: Option<String>,
    pub source_template_id: Option<String>,
    pub source_template_version: Option<i64>,
    pub layout_json: Option<String>,
    pub workflow_nodes: Vec<LaunchWorkflowNodeSeed>,
    pub initial_graph_version_spec_json: Option<String>,
    pub initial_graph_version_actor: Option<String>,
    pub initial_graph_version_reason: Option<String>,
    pub touch_template_id: Option<String>,
    pub work_units: Vec<(String, String, String)>,
}
