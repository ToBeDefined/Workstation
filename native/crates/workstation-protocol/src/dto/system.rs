use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

use super::{DeviceLease, GateChoice, GateRecord, PolicyRuleRecord, PoolSlot};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemHealthResponse {
    pub ok: bool,
    pub engine: String,
    pub version: String,
    pub pid: u32,
    pub protocol_version: i64,
    pub uptime_ms: i64,
    pub connected_clients: usize,
    pub db: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub socket_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RpcSchemaBundle(pub BTreeMap<String, Value>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SystemLaunchReusedResponse {
    pub task_id: String,
    pub mode: String,
    pub status: String,
    pub reused: bool,
    pub started: bool,
    pub thread_id: Option<String>,
    pub verify_commands: Vec<String>,
    pub graph_version: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SystemLaunchStartedResponse {
    pub task_id: String,
    pub mode: String,
    pub status: String,
    pub reused: bool,
    pub started: bool,
    pub thread_id: Option<String>,
    pub verify_commands: Vec<String>,
    pub graph_version: i64,
    pub source_template_id: Option<String>,
    pub source_template_version: Option<i64>,
    pub preflight: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SystemLaunchResponse {
    Started(SystemLaunchStartedResponse),
    Reused(SystemLaunchReusedResponse),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OverviewGateAttentionItem {
    pub id: String,
    pub kind: String,
    pub severity: String,
    pub title: String,
    pub summary: String,
    pub gate_id: String,
    pub task_id: Option<String>,
    pub action_digest: String,
    pub revision: i64,
    pub choices: Vec<GateChoice>,
    pub risk_class: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OverviewTaskAttentionItem {
    pub id: String,
    pub kind: String,
    pub severity: String,
    pub title: String,
    pub summary: String,
    pub task_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OverviewAttentionItem {
    Gate(OverviewGateAttentionItem),
    Task(OverviewTaskAttentionItem),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewAttentionSummary {
    pub total: usize,
    pub items: Vec<OverviewAttentionItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewMissionItem {
    pub id: String,
    pub task_id: String,
    pub title: String,
    pub objective: String,
    pub status: String,
    pub mode: String,
    pub driver_kind: String,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub autonomy_profile: String,
    pub spent_usd: f64,
    pub cost_known: bool,
    pub attempt: i64,
    pub max_attempts: i64,
    pub updated_at: i64,
    pub created_at: i64,
    pub archived_at: Option<i64>,
    pub pr_provider: Option<String>,
    pub pr_url: Option<String>,
    pub pr_number: Option<i64>,
    pub pr_head_sha: Option<String>,
    pub ci_status: Option<String>,
    pub cwd: String,
    pub effective_cwd: String,
    pub pool_slot_id: Option<String>,
    pub thread_id: Option<String>,
    pub plan_mode: bool,
    pub plan_phase: Option<String>,
    pub phase_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverviewStats {
    pub active_tasks: i64,
    pub open_gates: i64,
    pub done_tasks: i64,
    pub failed_tasks: i64,
    pub attention_count: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemOverviewResponse {
    pub attention: OverviewAttentionSummary,
    pub missions: Vec<OverviewMissionItem>,
    pub open_gates: Vec<GateRecord>,
    pub stats: OverviewStats,
    pub ts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemWorktreeEntry {
    pub path: String,
    pub repo_root: Option<String>,
    pub task_id: Option<String>,
    pub task_title: Option<String>,
    pub task_status: Option<String>,
    pub orphan: bool,
    pub exists: bool,
    pub dirty_count: i64,
    pub untracked_count: i64,
    pub ahead_of_repo_head: i64,
    pub clean: bool,
    pub branch: Option<String>,
    pub detached: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemResourcesSummary {
    pub pool_total: usize,
    pub pool_leased: usize,
    pub devices_total: usize,
    pub worktrees_total: usize,
    pub worktrees_dirty: usize,
    pub worktrees_orphan: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemResourcesResponse {
    pub pool_slots: Vec<PoolSlot>,
    pub devices: Vec<DeviceLease>,
    pub worktrees: Vec<SystemWorktreeEntry>,
    pub summary: SystemResourcesSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolSlotsResponse {
    pub slots: Vec<PoolSlot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceListResponse {
    pub devices: Vec<DeviceLease>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeRemoveByTaskResponse {
    pub ok: bool,
    pub task_id: String,
    pub cleanup: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeRemoveByPathResponse {
    pub ok: bool,
    pub path: String,
    pub repo_root: String,
    pub removed: bool,
    pub pruned: bool,
    pub already_missing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WorktreeRemoveResponse {
    ByTask(WorktreeRemoveByTaskResponse),
    ByPath(WorktreeRemoveByPathResponse),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreePruneResponse {
    pub ok: bool,
    pub pruned_repos: Vec<String>,
    pub cleared_tasks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyRunResponse {
    pub status: String,
    pub summary: String,
    pub tree_hash: String,
    pub signature_hash: String,
    pub protected_violations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzeCommandResponse {
    pub allowed_without_gate: bool,
    pub risk_class: String,
    pub reason: String,
    pub action_digest: String,
    pub matched_rule: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyRuleListResponse {
    pub rules: Vec<PolicyRuleRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyRuleResponse {
    pub rule: PolicyRuleRecord,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverListItem {
    pub kind: String,
    pub id: String,
    pub label: String,
    pub available: bool,
    pub capabilities: Vec<String>,
    pub supports_custom_command: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverListResponse {
    pub drivers: Vec<DriverListItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorCheckItem {
    pub name: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoctorResponse {
    pub ok: bool,
    pub checks: Vec<DoctorCheckItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTokenResponse {
    pub token: String,
    pub token_type: String,
    pub principal_id: String,
    pub scopes: Vec<String>,
    pub expires_at: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JwkParams {
    pub crv: Option<String>,
    pub x: Option<String>,
}

impl JwkParams {
    pub fn from_rpc_value(value: &Value) -> Self {
        Self {
            crv: value.get("crv").and_then(Value::as_str).map(str::to_string),
            x: value.get("x").and_then(Value::as_str).map(str::to_string),
        }
    }

    pub fn to_rpc_value(&self) -> Value {
        json!({ "crv": self.crv, "x": self.x })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorktreeRemoveInput {
    pub task_id: Option<String>,
    pub path: Option<String>,
    pub force: bool,
    pub repo_root: Option<String>,
}

impl WorktreeRemoveInput {
    pub fn from_rpc_params(params: &Value) -> Self {
        Self {
            task_id: params
                .get("taskId")
                .or_else(|| params.get("id"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string),
            path: params
                .get("path")
                .or_else(|| params.get("worktreePath"))
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string),
            force: params
                .get("force")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            repo_root: params
                .get("repoRoot")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorktreePruneInput {
    pub repo_root: Option<String>,
}

impl WorktreePruneInput {
    pub fn from_rpc_params(params: &Value) -> Self {
        Self {
            repo_root: params
                .get("repoRoot")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_string),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddPolicyRuleInput {
    pub workspace_root: Option<String>,
    pub scope: Option<String>,
    pub max_risk_class: Option<String>,
    pub command_prefix: Option<String>,
    pub program: Option<String>,
    pub prefix_tokens: Vec<String>,
}

impl AddPolicyRuleInput {
    pub fn from_rpc_params(params: &Value) -> Self {
        Self {
            workspace_root: params
                .get("workspaceRoot")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            scope: params
                .get("scope")
                .and_then(Value::as_str)
                .map(str::to_string),
            max_risk_class: params
                .get("maxRiskClass")
                .and_then(Value::as_str)
                .map(str::to_string),
            command_prefix: params
                .get("commandPrefix")
                .and_then(Value::as_str)
                .map(str::to_string),
            program: params
                .get("program")
                .and_then(Value::as_str)
                .map(str::to_string),
            prefix_tokens: params
                .get("prefixTokens")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepUpInput {
    pub totp_code: String,
    pub jwk: Option<JwkParams>,
}

impl StepUpInput {
    pub fn from_rpc_params(params: &Value) -> Self {
        Self {
            totp_code: params
                .get("totpCode")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            jwk: params.get("jwk").map(JwkParams::from_rpc_value),
        }
    }
}
