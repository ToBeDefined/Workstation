use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointRecord {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub task_id: String,
    #[serde(default)]
    pub run_id: String,
    #[serde(default)]
    pub attempt: i64,
    #[serde(default)]
    pub tree_oid: String,
    #[serde(default)]
    pub tree_hash: String,
    #[serde(default)]
    pub ref_name: String,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TaskRecord {
    pub id: String,
    pub title: String,
    pub objective: String,
    pub status: String,
    pub mode: String,
    pub driver_kind: String,
    pub cwd: String,
    pub effective_cwd: String,
    pub workspace_mode: String,
    pub isolation_mode: String,
    pub autonomy_profile: String,
    pub verify_commands: Vec<String>,
    pub protected_paths: Vec<String>,
    pub budget_usd: Option<f64>,
    pub spent_usd: f64,
    pub attempt: i64,
    pub max_attempts: i64,
    pub thread_id: Option<String>,
    pub active_run_id: Option<String>,
    pub pool_slot_id: Option<String>,
    pub parent_task_id: Option<String>,
    pub last_seq: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub failure_sig: String,
    pub repeat_fail_count: i64,
    #[serde(default)]
    pub archived_at: Option<i64>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub plan_mode: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_phase: Option<String>,
    #[serde(default)]
    pub worktree_repo_root: Option<String>,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub pr_provider: Option<String>,
    #[serde(default)]
    pub pr_url: Option<String>,
    #[serde(default)]
    pub pr_number: Option<i64>,
    #[serde(default)]
    pub pr_head_sha: Option<String>,
    #[serde(default)]
    pub ci_status: Option<String>,
    #[serde(default)]
    pub forked_from_task_id: Option<String>,
    #[serde(default)]
    pub forked_from_checkpoint_id: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TaskSearchTaskHit {
    pub task_id: String,
    pub title: String,
    pub objective: String,
    pub status: String,
    pub cwd: String,
    pub updated_at: i64,
    #[serde(default)]
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TaskSearchEventHit {
    pub task_id: String,
    #[serde(default)]
    pub task_title: String,
    pub seq: i64,
    #[serde(default)]
    pub task_seq: i64,
    pub kind: String,
    pub ts: i64,
    pub snippet: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TaskSearchResponse {
    pub query: String,
    #[serde(default)]
    pub tasks: Vec<TaskSearchTaskHit>,
    #[serde(default)]
    pub events: Vec<TaskSearchEventHit>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    pub id: String,
    pub task_id: String,
    pub attempt: i64,
    pub kind: String,
    pub status: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub exit_code: Option<i64>,
    pub failure_sig: String,
    pub verify_status: Option<String>,
    pub tree_hash: String,
    pub cost_usd: f64,
    pub tokens: i64,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verification: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PromptAttachment {
    #[serde(rename_all = "camelCase")]
    File {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uri: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mime_type: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        content: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Diff {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        patch: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Image {
        data: String,
        mime_type: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        byte_size: Option<usize>,
    },
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct HypothesisRecord {
    pub id: String,
    pub task_id: String,
    pub statement: String,
    pub status: String,
    pub evidence: String,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DecisionRecord {
    pub id: String,
    pub task_id: String,
    pub title: String,
    pub rationale: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct WorkUnitRecord {
    pub id: String,
    pub task_id: String,
    pub title: String,
    pub status: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct VerificationRecord {
    pub id: String,
    pub task_id: String,
    pub run_id: Option<String>,
    pub attempt: i64,
    pub status: String,
    pub commands: Vec<String>,
    pub tree_hash: String,
    pub baseline_tree_hash: String,
    pub protected_violations: Vec<String>,
    pub log_digest: Value,
    pub log_artifact_id: Option<String>,
    pub created_at: i64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedSteerItem {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<PromptAttachment>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFilter {
    ActiveOnly,
    IncludeAll,
    ArchivedOnly,
}

impl ArchiveFilter {
    pub fn from_rpc_params(params: &Value) -> Self {
        if params
            .get("archivedOnly")
            .or_else(|| params.get("archived"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            Self::ArchivedOnly
        } else if params
            .get("includeArchived")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            Self::IncludeAll
        } else {
            Self::ActiveOnly
        }
    }
}
