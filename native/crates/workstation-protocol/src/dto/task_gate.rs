use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    ArchiveFilter, CheckpointRecord, DecisionRecord, GateRecord, HypothesisRecord,
    PromptAttachment, RunRecord, TaskRecord, WorkUnitRecord,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskListParams {
    pub limit: i64,
    pub status: Option<String>,
    pub cursor_updated_at: Option<i64>,
    pub cursor_id: Option<String>,
    pub archive_filter: ArchiveFilter,
}

impl TaskListParams {
    pub fn from_rpc_params(params: &Value) -> Self {
        Self {
            limit: params.get("limit").and_then(Value::as_i64).unwrap_or(50),
            status: params
                .get("status")
                .and_then(Value::as_str)
                .map(str::to_string),
            cursor_updated_at: params.get("cursorUpdatedAt").and_then(Value::as_i64),
            cursor_id: params
                .get("cursorId")
                .and_then(Value::as_str)
                .map(str::to_string),
            archive_filter: ArchiveFilter::from_rpc_params(params),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskListCursor {
    pub cursor_updated_at: i64,
    pub cursor_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskListResponse {
    pub tasks: Vec<TaskRecord>,
    pub gates: Vec<GateRecord>,
    pub next_cursor: Option<TaskListCursor>,
    pub seq: i64,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadListItem {
    pub id: String,
    pub thread_id: String,
    pub task_id: String,
    pub driver_kind: String,
    pub status: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadListResponse {
    pub threads: Vec<ThreadListItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionBudget {
    pub budget_usd: Option<f64>,
    pub spent_usd: f64,
    pub attempt: i64,
    pub max_attempts: i64,
    pub total_tokens: i64,
    pub cost_known: bool,
    pub context_used: Option<i64>,
    pub context_size: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionBinding {
    pub thread_id: String,
    pub driver_kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionPlanItem {
    pub id: String,
    pub title: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionSteerQueue {
    pub queued_count: i64,
    pub turn_in_flight: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissionResponse {
    pub task: TaskRecord,
    pub mode: String,
    pub phase_text: String,
    pub is_git_repo: bool,
    pub checkpoints: Vec<CheckpointRecord>,
    pub open_gates: Vec<GateRecord>,
    pub child_open_gates: Vec<GateRecord>,
    pub hypotheses: Vec<HypothesisRecord>,
    pub decisions: Vec<DecisionRecord>,
    pub work_units: Vec<WorkUnitRecord>,
    pub verifications: Vec<Value>,
    pub plan: Vec<MissionPlanItem>,
    pub runs: Vec<RunRecord>,
    pub recent_runs: Vec<RunRecord>,
    pub active_run_id: Option<String>,
    pub budget: MissionBudget,
    pub bindings: Vec<MissionBinding>,
    pub steer_queue: MissionSteerQueue,
    pub workflow_nodes: Vec<Value>,
    pub mobile_runs: Vec<Value>,
    pub ts: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InterruptTurnResponse {
    pub ok: bool,
    pub task: TaskRecord,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskStatusResponse {
    pub task: TaskRecord,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListCheckpointsResponse {
    pub task_id: String,
    pub is_git_repo: bool,
    pub checkpoints: Vec<CheckpointRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RewindTaskResponse {
    pub ok: bool,
    pub task_id: String,
    pub checkpoint: CheckpointRecord,
    pub tree_hash: String,
    pub removed_files: Vec<String>,
    pub task: TaskRecord,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForkTaskResponse {
    pub ok: bool,
    pub task: TaskRecord,
    pub forked_from_task_id: String,
    pub forked_from_checkpoint_id: String,
    pub worktree_path: String,
    pub started: bool,
    pub estimated_tokens: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveTaskResponse {
    pub ok: bool,
    pub task_id: String,
    pub archived: bool,
    pub archived_at: Option<i64>,
    pub status: String,
    pub task: TaskRecord,
    pub worktree_cleanup: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTaskResponse {
    pub ok: bool,
    pub task_id: String,
    pub deleted: bool,
    pub worktree_cleanup: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptSubmitParams {
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
    pub text: String,
    #[serde(default = "default_prompt_submit_mode")]
    pub mode: String,
    #[serde(default)]
    pub attachments: Vec<PromptAttachment>,
}

fn default_prompt_submit_mode() -> String {
    "auto".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptSubmitResponse {
    pub local_prompt_id: String,
    pub status: String,
    pub task_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forwarded_count: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GateListResponse {
    pub gates: Vec<GateRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewPushPayload {
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextPreviewResponse {
    pub thread_id: String,
    pub task_id: String,
    pub from_driver: String,
    pub target_driver_kind: String,
    pub estimated_tokens: i64,
    #[serde(rename = "estimated_tokens")]
    pub estimated_tokens_compat: i64,
    pub omitted_count: i64,
    #[serde(rename = "omitted_count")]
    pub omitted_count_compat: i64,
    pub summary_markdown: String,
    pub capsule: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextInstructionFile {
    pub relative_path: String,
    pub kind: String,
    pub size_bytes: u64,
    pub truncated: bool,
    pub preview: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextMcpServer {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<String>,
    pub target: String,
    pub secret_count: usize,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextInstructionsResponse {
    pub task_id: String,
    pub effective_cwd: String,
    pub files: Vec<ContextInstructionFile>,
    pub mcp_servers: Vec<ContextMcpServer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextCommandEntry {
    pub name: String,
    pub command: String,
    pub description: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextCommandsResponse {
    pub task_id: String,
    pub effective_cwd: String,
    pub driver_kind: String,
    pub commands: Vec<ContextCommandEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchDriverResponse {
    pub ok: bool,
    pub task_id: String,
    pub target_driver_kind: String,
    pub driver_kind: String,
    pub mode: String,
    pub estimated_tokens: i64,
}
