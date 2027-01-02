use super::*;

pub fn export_json_schemas() -> Value {
    let mut map = serde_json::Map::new();
    let mut add = |key: &str, schema: schemars::Schema| {
        map.insert(
            key.to_string(),
            serde_json::to_value(schema).unwrap_or(Value::Null),
        );
    };
    add("taskRecord", schemars::schema_for!(TaskRecord));
    add("runRecord", schemars::schema_for!(RunRecord));
    add("hypothesisRecord", schemars::schema_for!(HypothesisRecord));
    add("decisionRecord", schemars::schema_for!(DecisionRecord));
    add("workUnitRecord", schemars::schema_for!(WorkUnitRecord));
    add(
        "verificationRecord",
        schemars::schema_for!(VerificationRecord),
    );
    add("gateRecord", schemars::schema_for!(GateRecord));
    add("policyRuleRecord", schemars::schema_for!(PolicyRuleRecord));
    add(
        "mcpServerView",
        schemars::schema_for!(crate::mcp::McpServerView),
    );
    add(
        "mcpServerSummary",
        schemars::schema_for!(crate::mcp::McpServerSummary),
    );
    add(
        "instructionFileEntry",
        schemars::schema_for!(crate::mcp::InstructionFileEntry),
    );
    add(
        "slashCommandEntry",
        schemars::schema_for!(crate::mcp::SlashCommandEntry),
    );
    add("poolSlot", schemars::schema_for!(PoolSlot));
    add("deviceLease", schemars::schema_for!(DeviceLease));
    add("worktreeEntry", schemars::schema_for!(WorktreeEntry));
    add("eventEnvelope", schemars::schema_for!(EventEnvelope));
    add("diffFileEntry", schemars::schema_for!(DiffFileEntry));
    add("repoBranchInfo", schemars::schema_for!(RepoBranchInfo));
    add(
        "repoCommitRequest",
        schemars::schema_for!(RepoCommitRequest),
    );
    add(
        "repoCommitResponse",
        schemars::schema_for!(RepoCommitResponse),
    );
    add("repoPushRequest", schemars::schema_for!(RepoPushRequest));
    add("repoPushResponse", schemars::schema_for!(RepoPushResponse));
    add(
        "repoApplyToBaseRequest",
        schemars::schema_for!(RepoApplyToBaseRequest),
    );
    add(
        "repoApplyToBaseResponse",
        schemars::schema_for!(RepoApplyToBaseResponse),
    );
    add(
        "githubCreateDraftPrRequest",
        schemars::schema_for!(GithubCreateDraftPrRequest),
    );
    add(
        "githubCreateDraftPrResponse",
        schemars::schema_for!(GithubCreateDraftPrResponse),
    );
    add("capsulePreview", schemars::schema_for!(CapsulePreview));
    add("launchRequest", schemars::schema_for!(LaunchRequest));
    add(
        "promptSubmitRequest",
        schemars::schema_for!(PromptSubmitRequest),
    );
    add(
        "gateResolveRequest",
        schemars::schema_for!(GateResolveRequest),
    );
    add(
        "mobileStep",
        schemars::schema_for!(workstation_domain::MobileStep),
    );
    add(
        "mobileVerifySpec",
        schemars::schema_for!(workstation_domain::MobileVerifySpec),
    );
    add(
        "mobileRunResult",
        schemars::schema_for!(workstation_protocol::MobileRunResult),
    );
    add(
        "workflowNodeSpec",
        schemars::schema_for!(crate::workflow::WorkflowNodeSpec),
    );
    add(
        "workflowSpec",
        schemars::schema_for!(crate::workflow::WorkflowSpec),
    );
    add(
        "workflowGraphOp",
        schemars::schema_for!(crate::workflow_edit::GraphOp),
    );
    add(
        "workflowValidation",
        schemars::schema_for!(crate::workflow_validate::WorkflowValidation),
    );
    add(
        "validationIssue",
        schemars::schema_for!(crate::workflow_validate::ValidationIssue),
    );
    add(
        "workflowStats",
        schemars::schema_for!(crate::workflow_validate::WorkflowStats),
    );
    add(
        "domainError",
        schemars::schema_for!(workstation_domain::DomainError),
    );
    add(
        "wireErrorPayload",
        schemars::schema_for!(workstation_protocol::WireErrorPayload),
    );
    add(
        "taskDonePayload",
        schemars::schema_for!(workstation_protocol::TaskDonePayload),
    );
    add(
        "fieldPatchTimeoutSec",
        schemars::schema_for!(workstation_protocol::FieldPatch<u64>),
    );
    add(
        "templateInput",
        schemars::schema_for!(workstation_protocol::TemplateInput),
    );
    add(
        "nodeViewDto",
        schemars::schema_for!(workstation_protocol::NodeViewDto),
    );
    add(
        "getGraphResp",
        schemars::schema_for!(workstation_protocol::GetGraphResp),
    );
    add(
        "applyGraphRequest",
        schemars::schema_for!(workstation_protocol::ApplyGraphRequest),
    );
    add(
        "workflowMutateRequest",
        schemars::schema_for!(workstation_protocol::WorkflowMutateRequest),
    );
    add(
        "workflowValidateRequest",
        schemars::schema_for!(workstation_protocol::WorkflowValidateRequest),
    );
    add(
        "workflowDiffRequest",
        schemars::schema_for!(workstation_protocol::WorkflowDiffRequest),
    );
    add(
        "saveLayoutRequest",
        schemars::schema_for!(workstation_protocol::SaveLayoutRequest),
    );
    add(
        "saveLayoutResponse",
        schemars::schema_for!(workstation_protocol::SaveLayoutResponse),
    );
    add(
        "templateListQuery",
        schemars::schema_for!(workstation_protocol::TemplateListQuery),
    );
    add(
        "mergeConflict",
        schemars::schema_for!(workstation_domain::MergeConflict),
    );
    add(
        "capabilityManifest",
        schemars::schema_for!(workstation_protocol::CapabilityManifest),
    );
    add(
        "capabilityDescriptor",
        schemars::schema_for!(workstation_protocol::CapabilityDescriptor),
    );
    add(
        "driverDescriptor",
        schemars::schema_for!(workstation_protocol::DriverDescriptor),
    );
    Value::Object(map)
}
