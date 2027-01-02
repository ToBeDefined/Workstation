pub mod capability;
pub mod dto;
pub mod error;
pub mod event;
pub mod patch;

pub use capability::{CapabilityDescriptor, CapabilityManifest, DriverDescriptor};
pub use dto::{
    AddPolicyRuleInput, AnalyzeCommandResponse, CreateTokenResponse, DeviceListResponse,
    DoctorCheckItem, DoctorResponse, DriverListItem, DriverListResponse, JwkParams, McpDeleteInput,
    McpDeleteResponse, McpListInput, McpListResponse, McpServerUpsertInput, McpServerViewItem,
    McpUpsertResponse, MobileArtifactResponse, MobileDeviceInfo, MobileDeviceListResponse,
    MobileRunEvidence, MobileRunListResponse, MobileToolPaths, MobileVerifyCompletedEvent,
    MobileVerifyPayload, OverviewAttentionItem, OverviewAttentionSummary,
    OverviewGateAttentionItem, OverviewMissionItem, OverviewStats, OverviewTaskAttentionItem,
    PolicyRuleListResponse, PolicyRuleResponse, PoolSlotsResponse, RpcSchemaBundle, StepUpInput,
    SystemHealthResponse, SystemLaunchResponse, SystemLaunchReusedResponse,
    SystemLaunchStartedResponse, SystemOverviewResponse, SystemResourcesResponse,
    SystemResourcesSummary, SystemWorktreeEntry, VerifyRunResponse, WorktreePruneInput,
    WorktreePruneResponse, WorktreeRemoveByPathResponse, WorktreeRemoveByTaskResponse,
    WorktreeRemoveInput, WorktreeRemoveResponse,
};
pub use dto::{
    ApplyGraphRequest, ArchiveFilter, ArchiveTaskResponse, CapsuleInputs, CheckpointRecord,
    CodeHostProjectItem, ContextCommandEntry, ContextCommandsResponse, ContextInstructionFile,
    ContextInstructionsResponse, ContextMcpServer, ContextPreviewResponse, CreateDraftPrParams,
    CreateDraftReviewResponse, CreateGateInput, DecisionRecord, DeviceLease, DiffFileEntry,
    GateChoice, GateRecord, GateResolveRequest, GetGraphResp, GetReviewResponse,
    GitHubPrListParams, GitHubPrQueryParams, GithubCreateReviewResponse, GithubListReviewsResponse,
    GithubReviewItem, GitlabConfigResponse, GitlabCreateReviewResponse, GitlabListReviewsResponse,
    GitlabReviewDetail, GitlabReviewSummary, GraphVersionEntry, HypothesisRecord, LaunchRequest,
    LaunchTaskBundle, LaunchWorkflowNodeSeed, ListProjectsResponse, ListReviewsResponse,
    MissionSnapshot, MobileRunResult, MobileStepResult, NodeViewDto, NodeViewRuntime,
    OverviewSnapshot, PolicyRuleRecord, PoolSlot, PoolSlotReleaseCheck, PromptAttachment,
    PromptSubmitParams, PromptSubmitResponse, QueuedSteerItem, RepoApplyToBaseParams,
    RepoApplyToBaseResponse, RepoBranchInfo, RepoCommitParams, RepoCommitResponse,
    RepoDiffFileParams, RepoDiffParams, RepoDiffResponse, RepoDiffSummary, RepoDiscardResponse,
    RepoFileParams, RepoFileResponse, RepoHunkParams, RepoPathActionResponse, RepoPushParams,
    RepoPushResponse, RepoStageParams, RepoTreeEntry, RepoTreeParams, RepoTreeResponse,
    ReviewCheckItem, ReviewChecksResponse, ReviewChecksSummary, ReviewCommentItem,
    ReviewCommentsResponse, ReviewDiffResponse, ReviewDiffSummary, RunRecord, SaveLayoutRequest,
    SaveLayoutResponse, SwitchDriverResponse, TaskListCursor, TaskListParams, TaskListResponse,
    TaskRecord, TaskSearchEventHit, TaskSearchResponse, TaskSearchTaskHit, TaskStatusResponse,
    TemplateInput, TemplateListQuery, TemplateSeedOwned, TestConnectionResponse, ThreadListItem,
    ThreadListResponse, ValidationIssue, VerificationRecord, VerifiedAuthToken, WorkUnitRecord,
    WorkflowArchiveTemplateResponse, WorkflowDiffRequest, WorkflowGraphSnapshot,
    WorkflowHistoryEntry, WorkflowHistoryResponse, WorkflowMutateRequest, WorkflowMutationResponse,
    WorkflowNodeSnapshotItem, WorkflowNodesSnapshot, WorkflowNodesSnapshotResponse, WorkflowStats,
    WorkflowTemplateDetail, WorkflowTemplateDetailResponse, WorkflowTemplateListResponse,
    WorkflowTemplateSummary, WorkflowTemplateVersionListResponse, WorkflowTemplateVersionMeta,
    WorkflowTemplateVersionResponse, WorkflowValidateRequest, WorkflowValidateResponse,
    WorkflowValidation, build_node_view_dto,
};
pub use dto::{
    DeleteTaskResponse, ForkTaskResponse, GateListResponse, InterruptTurnResponse,
    ListCheckpointsResponse, MissionBinding, MissionBudget, MissionPlanItem, MissionResponse,
    MissionSteerQueue, OverviewPushPayload, RewindTaskResponse,
};
pub use dto::{TemplateDraftSaveResponse, TemplatePublishResponse};
pub use error::WireErrorPayload;
pub use event::{EventEnvelope, OutboxPayload, TaskDonePayload};
pub use patch::{FieldPatch, double_option};
