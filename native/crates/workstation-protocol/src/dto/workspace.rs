use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PoolSlot {
    pub id: String,
    pub root_path: String,
    pub label: String,
    pub state: String,
    pub holder_task_id: Option<String>,
    pub lease_expires_at: Option<i64>,
    pub project_mode: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeviceLease {
    pub device_id: String,
    pub platform: String,
    pub name: String,
    pub state: String,
    pub holder_task_id: Option<String>,
    pub lease_expires_at: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiffFileEntry {
    pub path: String,
    pub old_path: Option<String>,
    pub status: String,
    pub old_content: String,
    pub new_content: String,
    pub additions: i64,
    pub deletions: i64,
    #[serde(default)]
    pub staged: bool,
    #[serde(default)]
    pub unstaged: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepoBranchInfo {
    pub is_git_repo: bool,
    pub branch: Option<String>,
    pub detached: bool,
    pub default_target_branch: String,
    pub dirty_count: i64,
    pub staged_count: i64,
    pub unstaged_count: i64,
    pub ahead: i64,
    pub behind: i64,
    pub remote_name: Option<String>,
    pub remote_url: Option<String>,
    pub provider: String,
    pub repo_slug: Option<String>,
    pub suggested_branch: Option<String>,
}
#[derive(Debug, Clone)]
pub enum PoolSlotReleaseCheck {
    NotFound,
    NotLeased,
    WrongHolder,
    Transitioned {
        root_path: String,
        reset_cmd: Option<String>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MobileStepResult {
    pub index: usize,
    pub action: String,
    pub label: String,
    pub status: String, // passed | failed | skipped
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screenshot_path: Option<String>,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MobileRunResult {
    pub id: String,
    pub task_id: String,
    pub platform: String,
    pub device_id: String,
    pub status: String, // passed | failed | infra_busy
    pub passed: bool,
    pub summary: String,
    pub steps: Vec<MobileStepResult>,
    pub screenshots: Vec<String>,
    pub duration_ms: i64,
    pub created_at: i64,
}
