use super::BoxFuture;
use crate::error::AppError;
use crate::policy::ActorContext;

pub use workstation_protocol::{
    AddPolicyRuleInput, AnalyzeCommandResponse, ArchiveFilter, CapabilityManifest,
    CreateTokenResponse, DeviceLease, DeviceListResponse, DoctorResponse, DriverListResponse,
    JwkParams, LaunchRequest, McpDeleteInput, McpDeleteResponse, McpListInput, McpListResponse,
    McpServerUpsertInput, McpUpsertResponse, MissionResponse, OverviewAttentionSummary,
    OverviewStats, PolicyRuleListResponse, PolicyRuleResponse, PoolSlotsResponse, RpcSchemaBundle,
    StepUpInput, SystemHealthResponse, SystemLaunchResponse, SystemLaunchReusedResponse,
    SystemOverviewResponse, SystemResourcesResponse, SystemResourcesSummary, VerifyRunResponse,
    WorktreePruneInput, WorktreePruneResponse, WorktreeRemoveByTaskResponse, WorktreeRemoveInput,
    WorktreeRemoveResponse,
};

#[derive(Debug, Clone)]
pub struct VerifyTaskInfo {
    pub id: String,
    pub effective_cwd: String,
    pub autonomy_profile: String,
    pub verify_commands: Vec<String>,
    pub protected_paths: Vec<String>,
}

pub trait SystemOpsPort: Send + Sync {
    fn health(&self, include_paths: bool) -> BoxFuture<'_, SystemHealthResponse>;
    fn schemas(&self) -> RpcSchemaBundle;
    fn capabilities(&self, include_binary_path: bool) -> BoxFuture<'_, CapabilityManifest>;
    fn launch(
        &self,
        req: LaunchRequest,
        actor: &ActorContext,
    ) -> BoxFuture<'_, SystemLaunchResponse>;
    fn overview(
        &self,
        limit: i64,
        archive_filter: ArchiveFilter,
        include_gates: bool,
    ) -> BoxFuture<'_, SystemOverviewResponse>;
    fn mission(&self, task_id: &str, include_gates: bool) -> BoxFuture<'_, MissionResponse>;
    fn resources(&self) -> BoxFuture<'_, SystemResourcesResponse>;
    fn new_subscription_id(&self) -> String;
    fn list_pool_slots(&self) -> BoxFuture<'_, PoolSlotsResponse>;
    fn import_pool_slots(
        &self,
        raw_paths: Vec<String>,
        labels: Vec<String>,
        reset_cmd: Option<String>,
        actor: &ActorContext,
    ) -> BoxFuture<'_, PoolSlotsResponse>;
    fn release_pool_slot(
        &self,
        slot_id: &str,
        task_id: &str,
        quarantine: bool,
    ) -> BoxFuture<'_, ()>;
    fn worktree_remove(&self, input: WorktreeRemoveInput) -> BoxFuture<'_, WorktreeRemoveResponse>;
    fn worktree_prune(&self, input: WorktreePruneInput) -> BoxFuture<'_, WorktreePruneResponse>;
    fn list_devices(&self) -> BoxFuture<'_, DeviceListResponse>;
    fn acquire_device(
        &self,
        device_id: &str,
        task_id: &str,
        ttl_ms: i64,
    ) -> BoxFuture<'_, DeviceLease>;
    fn release_device(&self, device_id: &str, task_id: &str) -> BoxFuture<'_, ()>;
    fn get_verify_task(&self, task_id: &str) -> BoxFuture<'_, Option<VerifyTaskInfo>>;
    fn check_remote_verify_commands(
        &self,
        commands: &[String],
        cwd: &str,
        autonomy_profile: &str,
    ) -> Result<(), AppError>;
    fn effective_verify_policy_profile(&self, task_id: &str, default_profile: &str) -> String;
    fn execute_verify(
        &self,
        task: &VerifyTaskInfo,
        policy_profile: &str,
    ) -> BoxFuture<'_, VerifyRunResponse>;
    fn analyze_command(
        &self,
        command: &str,
        cwd: &str,
        autonomy_profile: &str,
    ) -> BoxFuture<'_, AnalyzeCommandResponse>;
    fn list_policy_rules(
        &self,
        scope: Option<String>,
        workspace_root: Option<String>,
    ) -> BoxFuture<'_, PolicyRuleListResponse>;
    fn add_policy_rule(
        &self,
        input: AddPolicyRuleInput,
        created_by: &str,
    ) -> BoxFuture<'_, PolicyRuleResponse>;
    fn delete_policy_rule(&self, id: &str) -> BoxFuture<'_, ()>;
    fn list_drivers(&self, include_binary_path: bool) -> DriverListResponse;
    fn doctor(&self, include_paths: bool) -> BoxFuture<'_, DoctorResponse>;
    fn create_token(
        &self,
        principal_id: &str,
        scopes: Vec<String>,
        ttl_ms: Option<i64>,
        jwk: Option<JwkParams>,
        kind: &str,
    ) -> BoxFuture<'_, CreateTokenResponse>;
    fn step_up(
        &self,
        input: StepUpInput,
        actor: &ActorContext,
        peer: &str,
    ) -> BoxFuture<'_, CreateTokenResponse>;
    fn setting_get(&self, key: &str) -> BoxFuture<'_, Option<String>>;
    fn setting_set(&self, key: &str, value: &str) -> BoxFuture<'_, ()>;
    fn mcp_list(&self, input: McpListInput) -> BoxFuture<'_, McpListResponse>;
    fn mcp_upsert(
        &self,
        input: McpServerUpsertInput,
        actor: &ActorContext,
    ) -> BoxFuture<'_, McpUpsertResponse>;
    fn mcp_delete(
        &self,
        input: McpDeleteInput,
        actor: &ActorContext,
    ) -> BoxFuture<'_, McpDeleteResponse>;
}
