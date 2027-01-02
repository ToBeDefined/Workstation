pub mod domain_services;
pub mod driver_policy;
pub mod error;
pub mod mobile_policy;
pub mod policy;
pub mod ports;
pub mod security_policy;
pub mod services;
pub mod supervisor_policy;
#[cfg(test)]
pub(crate) mod test_support;
pub mod workflow_policy;

pub use domain_services::{
    GitOpsAppService, MobileVerifyAppService, SystemOpsAppService, TaskGateAppService,
    WorkflowAppService,
};
pub use driver_policy::{
    ALLOWED_ACP_BINARIES, DriverPolicyError, extract_assistant_text, has_sensitive_dir_component,
    is_allowlisted_driver_kind, sanitize_driver_env, validate_driver_binary_policy,
    validate_relative_subpath,
};
pub use error::AppError;
pub use mobile_policy::validate_mobile_spec;
pub use policy::{
    ActorContext, ActorKind, GraphMutationPolicy, PolicyDecision, action_digest, autonomy_rank,
    canonical_json, classify_analysis, evaluate_shell, evaluate_shell_with_analysis,
    evaluate_shell_with_rules, extract_rule_specs_from_command, gate_choices_for,
    invocation_matches_rule, matches_persistent_allowlist, parse_command_prefix_rule, risk_rank,
    sha256_hex, validate_policy_rule_spec, validate_pool_reset_command,
};
pub use ports::{
    AddPolicyRuleInput, AnalyzeCommandResponse, ArchiveFilter, CapabilityManifest,
    CreateTokenResponse, DeviceLease, DeviceListResponse, DoctorResponse, DriverListResponse,
    JwkParams, LaunchRequest, McpDeleteInput, McpDeleteResponse, McpListInput, McpListResponse,
    McpServerUpsertInput, McpUpsertResponse, PolicyRuleListResponse, PolicyRuleResponse,
    PoolSlotsResponse, RpcSchemaBundle, StepUpInput, SystemHealthResponse, SystemLaunchResponse,
    SystemOverviewResponse, SystemResourcesResponse, VerifyRunResponse, WorktreePruneInput,
    WorktreePruneResponse, WorktreeRemoveInput, WorktreeRemoveResponse,
};
pub use ports::{
    ArchiveTaskResponse, ContextCommandsResponse, ContextInstructionsResponse,
    ContextPreviewResponse, DeleteTaskResponse, ForkTaskResponse, GateListResponse,
    InterruptTurnResponse, ListCheckpointsResponse, MissionResponse, OverviewPushPayload,
    PromptSubmitParams, PromptSubmitResponse, RewindTaskResponse, SwitchDriverResponse,
    TaskListParams, TaskListResponse, TaskStatusResponse, ThreadListResponse,
};
pub use ports::{
    AuthRepository, BackgroundJob, BackgroundJobPort, BoxFuture, CheckpointRepository, Clock,
    CodeHostCapabilities, CodeHostPort, CodeHostProjectItem, CodeHostRegistry, CodeHostTarget,
    CommandOutcome, CreateDraftPrParams, CreateDraftReviewRequest, CreateDraftReviewResponse,
    DiffFileEntry, EngineControlPort, EventBroadcaster, EventRepository, EventsHistoryQuery,
    ForkTaskInput, GateInfo, GateRepository, GateResolveInput, GetReviewResponse,
    GitHubPrListParams, GitHubPrQueryParams, GitOpsPort, GithubCreateReviewResponse,
    GithubListReviewsResponse, GithubReviewItem, GitlabConfigResponse, GitlabCreateReviewResponse,
    GitlabListReviewsResponse, GitlabReviewDetail, GitlabReviewSummary, GraphVersionInsert,
    IdempotencyRepository, LeaseRepository, ListProjectsResponse, ListReviewsResponse,
    MaintenanceRepository, MetaRepository, MobileArtifactResponse, MobileClock,
    MobileCommandRunner, MobileDeviceLeaseStore, MobileDeviceListResponse, MobileEnv,
    MobileRunListResponse, MobileRunPersistence, MobileShellRunner, MobileStore, MobileTaskContext,
    MobileToolBins, MobileVerifyExecRequest, MobileVerifyExecResult, MobileVerifyPayload,
    MobileVerifyPort, MobileVerifyRequest, OutboxEvent, PolicyRuleRepository, PortFuture,
    RepoApplyToBaseParams, RepoApplyToBaseResponse, RepoBranchInfo, RepoCommitParams,
    RepoCommitResponse, RepoDiffFileParams, RepoDiffParams, RepoDiffResponse, RepoDiffSummary,
    RepoDiscardResponse, RepoFileParams, RepoFileResponse, RepoHunkParams, RepoPathActionResponse,
    RepoPushParams, RepoPushResponse, RepoStageParams, RepoTreeEntry, RepoTreeParams,
    RepoTreeResponse, ReviewCheckItem, ReviewChecksResponse, ReviewChecksSummary,
    ReviewCommentItem, ReviewCommentsResponse, ReviewDiffResponse, ReviewDiffSummary,
    SystemOpsPort, TaskGatePort, TaskHeader, TaskRepository, TemplateGateway, TemplateRepository,
    TestConnectionResponse, ToolRawOutput, ToolTextOutput, UnitOfWork, UnitOfWorkFn, UnitOfWorkTx,
    VerifyTaskInfo, WorkflowPort, WorkflowRepository, WorkflowRollbackRequest,
    WorktreeCleanupInput,
};
pub use security_policy::{
    PolicyViolation, authorize_gate_resolution, check_writable_setting_key, event_visible_to_flags,
    is_readable_setting_key, is_writable_setting_key, reject_remote_driver_overrides,
    reject_remote_mobile_build_override, reject_remote_pool_reset_cmd,
    reject_remote_workflow_mutate_overrides, reject_remote_workflow_node_overrides,
    reject_remote_workflow_spec_overrides, validate_gate_resolution_input,
};
pub use services::{
    ApplyGraphOutcome, DiffGraphQuery, InstanceGraphAppService, TemplateAppService,
};
