use super::TaskPatch;
use super::{BoxFuture, OutboxEvent, TemplateGateway};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use workstation_domain::{MobileVerifySpec, TaskStatus, WorkflowSpec};
use workstation_protocol::{
    ArchiveFilter, CapsuleInputs, CheckpointRecord, CreateGateInput, DecisionRecord, DeviceLease,
    EventEnvelope, GateRecord, GateResolveRequest, GraphVersionEntry, HypothesisRecord,
    LaunchRequest, LaunchTaskBundle, MissionSnapshot, OverviewSnapshot, PolicyRuleRecord, PoolSlot,
    PoolSlotReleaseCheck, PromptAttachment, QueuedSteerItem, RunRecord, TaskRecord,
    TaskSearchResponse, TemplateSeedOwned, VerificationRecord, VerifiedAuthToken, WorkUnitRecord,
    WorkflowArchiveTemplateResponse, WorkflowGraphSnapshot, WorkflowHistoryResponse,
    WorkflowNodesSnapshot, WorkflowTemplateDetailResponse, WorkflowTemplateListResponse,
    WorkflowTemplateVersionListResponse, WorkflowTemplateVersionResponse,
};

pub trait TaskRepository: Send + Sync {
    fn create_task(&self, req: LaunchRequest, mode: String) -> BoxFuture<'_, (TaskRecord, bool)>;
    #[allow(clippy::too_many_arguments)]
    fn record_task_forked(
        &self,
        task_id: &str,
        effective_cwd: &str,
        worktree_repo_root: &str,
        forked_from_task_id: &str,
        forked_from_checkpoint_id: &str,
        checkpoint_attempt: i64,
        tree_oid: &str,
    ) -> BoxFuture<'_, TaskRecord>;
    fn create_launched_task_bundle(
        &self,
        bundle: LaunchTaskBundle,
    ) -> BoxFuture<'_, (TaskRecord, bool)>;
    fn get_task(&self, id: &str) -> BoxFuture<'_, Option<TaskRecord>>;
    fn get_task_by_thread(&self, thread_id: &str) -> BoxFuture<'_, Option<TaskRecord>>;
    fn list_tasks(
        &self,
        status: Option<String>,
        archive_filter: ArchiveFilter,
        limit: i64,
        cursor_updated_at: Option<i64>,
        cursor_id: Option<String>,
    ) -> BoxFuture<'_, Vec<TaskRecord>>;
    fn transition_task_status(
        &self,
        id: &str,
        to: TaskStatus,
        emit_kind: Option<String>,
    ) -> BoxFuture<'_, TaskRecord>;
    fn transition_task_status_with_patch(
        &self,
        id: &str,
        to: TaskStatus,
        patch: TaskPatch,
        emit_kind: Option<String>,
    ) -> BoxFuture<'_, TaskRecord>;
    fn patch_task(&self, id: &str, patch: TaskPatch) -> BoxFuture<'_, TaskRecord>;
    fn insert_run(
        &self,
        id: &str,
        task_id: &str,
        attempt: i64,
        kind: &str,
        status: &str,
    ) -> BoxFuture<'_, RunRecord>;
    #[allow(clippy::too_many_arguments)]
    fn finish_run(
        &self,
        run_id: &str,
        status: &str,
        exit_code: Option<i64>,
        summary: &str,
        tree_hash: &str,
        failure_sig: &str,
        verify_status: Option<String>,
        cost_usd: f64,
        tokens: i64,
    ) -> BoxFuture<'_, ()>;
    fn task_total_tokens(&self, task_id: &str) -> BoxFuture<'_, i64>;
    fn recent_runs(&self, task_id: &str, limit: i64) -> BoxFuture<'_, Vec<RunRecord>>;
    fn upsert_hypothesis(
        &self,
        task_id: &str,
        id: &str,
        statement: &str,
        status: &str,
        evidence: &str,
    ) -> BoxFuture<'_, ()>;
    fn add_decision(&self, task_id: &str, title: &str, rationale: &str) -> BoxFuture<'_, ()>;
    fn upsert_work_unit(
        &self,
        task_id: &str,
        id: &str,
        title: &str,
        status: &str,
    ) -> BoxFuture<'_, ()>;
    fn upsert_work_units_batch(
        &self,
        task_id: &str,
        units: Vec<(String, String, String)>,
    ) -> BoxFuture<'_, ()>;
    fn save_verification(&self, v: VerificationRecord) -> BoxFuture<'_, ()>;
    fn list_verifications(
        &self,
        task_id: &str,
        limit: i64,
    ) -> BoxFuture<'_, Vec<VerificationRecord>>;
    fn set_task_pr_link(
        &self,
        task_id: &str,
        provider: &str,
        url: &str,
        number: Option<i64>,
        head_sha: Option<String>,
        ci_status: Option<String>,
    ) -> BoxFuture<'_, Option<TaskRecord>>;
    fn set_task_ci_status(
        &self,
        task_id: &str,
        ci_status: &str,
        head_sha: Option<String>,
    ) -> BoxFuture<'_, bool>;
    fn set_task_archived(&self, task_id: &str, archived: bool) -> BoxFuture<'_, TaskRecord>;
    fn archive_or_delete_task(&self, task_id: &str, delete: bool) -> BoxFuture<'_, ()>;
    fn list_hypotheses(&self, task_id: &str) -> BoxFuture<'_, Vec<HypothesisRecord>>;
    fn list_decisions(&self, task_id: &str) -> BoxFuture<'_, Vec<DecisionRecord>>;
    fn list_work_units(&self, task_id: &str) -> BoxFuture<'_, Vec<WorkUnitRecord>>;
    #[allow(clippy::too_many_arguments)]
    fn save_capsule(
        &self,
        task_id: &str,
        from_driver: &str,
        to_driver: &str,
        summary_md: &str,
        est_tokens: i64,
        omitted: i64,
        capsule: Value,
    ) -> BoxFuture<'_, String>;
    fn set_task_driver_kind(&self, task_id: &str, driver_kind: &str) -> BoxFuture<'_, ()>;
    fn get_overview_snapshot(
        &self,
        limit: i64,
        archive_filter: ArchiveFilter,
    ) -> BoxFuture<'_, OverviewSnapshot>;
    fn get_mission_snapshot(&self, task_id: &str) -> BoxFuture<'_, Option<MissionSnapshot>>;
    fn get_workflow_graph_snapshot(
        &self,
        task_id: &str,
    ) -> BoxFuture<'_, Option<WorkflowGraphSnapshot>>;
    fn get_workflow_nodes_snapshot(&self, task_id: &str) -> BoxFuture<'_, WorkflowNodesSnapshot>;
    fn get_capsule_inputs(&self, task_id: &str) -> BoxFuture<'_, CapsuleInputs>;
    fn recover_after_restart_tx(&self) -> BoxFuture<'_, Vec<(String, String, bool)>>;
}

/// Read projection used by approval follow-ups. Driver-specific payloads stay
/// in storage. No secret input or prefill contents are exposed here.
#[derive(Default, PartialEq, Eq, Debug)]
pub struct GateContext {
    pub node_id: Option<String>,
    pub reason: Option<String>,
    pub is_secret: bool,
    pub has_prefill: bool,
    pub workflow_budget: bool,
    pub ui_request_id: Option<String>,
    pub choices: HashMap<String, GateOption>,
}

#[derive(PartialEq, Eq, Debug)]
pub struct GateOption {
    pub is_allow: bool,
    pub kind: String,
    pub option_id: Option<String>,
}

pub trait GateRepository: Send + Sync {
    fn create_gate(&self, input: CreateGateInput) -> BoxFuture<'_, (GateRecord, bool, bool)>;
    fn resolve_gate_with_transition(
        &self,
        req: GateResolveRequest,
    ) -> BoxFuture<'_, (GateRecord, bool)>;
    fn cancel_gate_from_driver(&self, gate_id: &str) -> BoxFuture<'_, Option<GateRecord>>;
    fn get_gate_note(&self, gate_id: &str) -> BoxFuture<'_, Option<String>>;
    fn get_gate(&self, gate_id: &str) -> BoxFuture<'_, Option<GateRecord>>;
    fn get_gate_context(&self, gate_id: &str) -> BoxFuture<'_, GateContext>;
    fn list_gates(
        &self,
        status: Option<String>,
        task_id: Option<String>,
        limit: i64,
    ) -> BoxFuture<'_, Vec<GateRecord>>;
    fn enqueue_steer_with_attachments(
        &self,
        task_id: &str,
        text: &str,
        mode: &str,
        attachments: Vec<PromptAttachment>,
    ) -> BoxFuture<'_, String>;
    fn drain_queued_steer_items(
        &self,
        task_id: &str,
        limit: i64,
    ) -> BoxFuture<'_, Vec<QueuedSteerItem>>;
    fn peek_queued_steer_items(
        &self,
        task_id: &str,
        limit: i64,
    ) -> BoxFuture<'_, Vec<QueuedSteerItem>>;
    fn consume_steer_ids(&self, ids: Vec<String>) -> BoxFuture<'_, usize>;
    fn mark_gates_consumed(&self, ids: Vec<String>) -> BoxFuture<'_, ()>;
    fn list_unconsumed_resolved_gates(
        &self,
        task_id: &str,
        kinds: Vec<String>,
    ) -> BoxFuture<'_, Vec<(GateRecord, Value)>>;
    fn open_workflow_gate_node_ids(&self, task_id: &str) -> BoxFuture<'_, HashSet<String>>;
    fn has_open_gates(&self, task_id: &str) -> BoxFuture<'_, bool>;
    fn last_workflow_budget_gate_base(&self, task_id: &str) -> BoxFuture<'_, Option<f64>>;
    fn cancel_open_workflow_gates(&self, task_id: &str, reason: &str) -> BoxFuture<'_, usize>;
    fn queued_steer_count(&self, task_id: &str) -> BoxFuture<'_, i64>;
}

pub trait LeaseRepository: Send + Sync {
    fn import_pool_slots(
        &self,
        paths: Vec<String>,
        labels: Vec<String>,
        reset_cmd: Option<String>,
    ) -> BoxFuture<'_, Vec<PoolSlot>>;
    fn list_pool_slots(&self) -> BoxFuture<'_, Vec<PoolSlot>>;
    fn list_registered_workspace_roots(&self) -> BoxFuture<'_, Vec<String>>;
    fn acquire_pool_slot(
        &self,
        task_id: &str,
        preferred_id: Option<String>,
        ttl_ms: i64,
    ) -> BoxFuture<'_, PoolSlot>;
    fn begin_release_pool_slot(
        &self,
        slot_id: &str,
        task_id: &str,
    ) -> BoxFuture<'_, PoolSlotReleaseCheck>;
    fn finish_release_pool_slot(&self, slot_id: &str, final_state: &str) -> BoxFuture<'_, ()>;
    fn acquire_writer_lease(
        &self,
        scope: &str,
        task_id: &str,
        ttl_ms: i64,
    ) -> BoxFuture<'_, Option<String>>;
    fn release_writer_lease(&self, scope: &str, task_id: &str) -> BoxFuture<'_, ()>;
    fn renew_workspace_lease(
        &self,
        scope: &str,
        holder: &str,
        task_id: &str,
        pool_slot_id: Option<String>,
        expires_at: i64,
    ) -> BoxFuture<'_, ()>;
    fn upsert_devices(&self, devices: Vec<DeviceLease>) -> BoxFuture<'_, Vec<DeviceLease>>;
    fn list_devices(&self) -> BoxFuture<'_, Vec<DeviceLease>>;
    fn acquire_device(
        &self,
        device_id: &str,
        task_id: &str,
        ttl_ms: i64,
    ) -> BoxFuture<'_, (DeviceLease, bool)>;
    fn release_device(&self, device_id: &str, task_id: &str) -> BoxFuture<'_, ()>;
    fn reconcile_leases(&self) -> BoxFuture<'_, i64>;
}

pub trait WorkflowRepository: Send + Sync {
    fn child_runtime_map(&self, parent_id: &str) -> BoxFuture<'_, HashMap<String, (String, i64)>>;
    fn set_task_mobile_spec(&self, task_id: &str, spec_json: &str) -> BoxFuture<'_, ()>;
    fn get_task_mobile_spec(&self, task_id: &str) -> BoxFuture<'_, Option<MobileVerifySpec>>;
    fn set_task_workflow_spec(&self, task_id: &str, spec_json: &str) -> BoxFuture<'_, ()>;
    fn get_workflow_spec(&self, task_id: &str) -> BoxFuture<'_, Option<Value>>;
    #[allow(clippy::too_many_arguments)]
    fn insert_mobile_run(
        &self,
        id: &str,
        task_id: &str,
        platform: &str,
        device_id: &str,
        status: &str,
        summary: &str,
        evidence: Value,
    ) -> BoxFuture<'_, ()>;
    fn list_mobile_runs(&self, task_id: Option<String>, limit: i64) -> BoxFuture<'_, Vec<Value>>;
    #[allow(clippy::too_many_arguments)]
    fn upsert_workflow_node(
        &self,
        parent_id: &str,
        node_id: &str,
        title: &str,
        kind: &str,
        status: &str,
        child_task_id: Option<String>,
        summary: &str,
        attempt: Option<i64>,
    ) -> BoxFuture<'_, ()>;
    #[allow(clippy::too_many_arguments)]
    fn complete_workflow_node_ok(
        &self,
        parent_id: &str,
        node_id: &str,
        title: &str,
        kind: &str,
        child_task_id: Option<String>,
        summary: &str,
        attempt: i64,
    ) -> BoxFuture<'_, Vec<Value>>;
    #[allow(clippy::too_many_arguments)]
    fn create_workflow_child_task(
        &self,
        req: LaunchRequest,
        parent_id: &str,
        node_id: &str,
        node_title: &str,
        node_kind: &str,
        attempt: i64,
        mark_local_trusted: bool,
    ) -> BoxFuture<'_, (TaskRecord, bool)>;
    fn list_workflow_nodes(&self, parent_id: &str) -> BoxFuture<'_, Vec<Value>>;
    fn list_child_open_gates(&self, parent_id: &str) -> BoxFuture<'_, Vec<GateRecord>>;
    fn sum_child_spent(&self, parent_id: &str) -> BoxFuture<'_, f64>;
    fn list_child_paused_tasks(&self, parent_id: &str) -> BoxFuture<'_, Vec<String>>;
    fn get_workflow_graph_version(&self, task_id: &str) -> BoxFuture<'_, i64>;
    fn save_workflow_layout(&self, task_id: &str, layout: Value) -> BoxFuture<'_, i64>;
    fn get_workflow_layout_and_origin(
        &self,
        task_id: &str,
    ) -> BoxFuture<'_, (Value, Option<String>, Option<i64>)>;
    fn set_task_workflow_origin_and_layout(
        &self,
        task_id: &str,
        template_id: Option<String>,
        template_version: Option<i64>,
        layout: Option<Value>,
    ) -> BoxFuture<'_, ()>;
}

pub trait CheckpointRepository: Send + Sync {
    fn insert_checkpoint(&self, cp: CheckpointRecord) -> BoxFuture<'_, CheckpointRecord>;
    fn list_checkpoints(&self, task_id: &str, limit: i64) -> BoxFuture<'_, Vec<CheckpointRecord>>;
    fn get_checkpoint(&self, checkpoint_id: &str) -> BoxFuture<'_, Option<CheckpointRecord>>;
    fn prune_old_checkpoints(
        &self,
        task_id: &str,
        keep: usize,
    ) -> BoxFuture<'_, Vec<CheckpointRecord>>;
    fn delete_task_checkpoints(&self, task_id: &str) -> BoxFuture<'_, Vec<CheckpointRecord>>;
    fn record_workspace_rewound(
        &self,
        task_id: &str,
        cp: CheckpointRecord,
        restored_tree_hash: &str,
        removed_files: Vec<String>,
    ) -> BoxFuture<'_, TaskRecord>;
}

pub trait EventRepository: Send + Sync {
    fn append_events_batch(
        &self,
        events: Vec<OutboxEvent>,
        broadcast: bool,
    ) -> BoxFuture<'_, Vec<EventEnvelope>>;
    fn events_after_page(
        &self,
        task_id: Option<String>,
        after_seq: i64,
        limit: i64,
    ) -> BoxFuture<'_, (Vec<EventEnvelope>, bool)>;
    fn recent_events_page(
        &self,
        task_id: Option<String>,
        before_seq: Option<i64>,
        limit: i64,
    ) -> BoxFuture<'_, (Vec<EventEnvelope>, bool)>;
    fn last_agent_message(&self, task_id: &str) -> BoxFuture<'_, Option<String>>;
    fn search_tasks_and_events(
        &self,
        query: String,
        limit: Option<i64>,
        include_gates: bool,
        include_evidence: bool,
    ) -> BoxFuture<'_, TaskSearchResponse>;
}

pub trait PolicyRuleRepository: Send + Sync {
    fn list_policy_rules(
        &self,
        scope: Option<String>,
        workspace_root: Option<String>,
    ) -> BoxFuture<'_, Vec<PolicyRuleRecord>>;
    fn list_active_policy_rules_for_workspace(
        &self,
        workspace_root: &str,
    ) -> BoxFuture<'_, Vec<PolicyRuleRecord>>;
    #[allow(clippy::too_many_arguments)]
    fn upsert_policy_rule(
        &self,
        scope: &str,
        workspace_root: &str,
        program: &str,
        prefix_tokens: Vec<String>,
        max_risk_class: &str,
        created_by: &str,
    ) -> BoxFuture<'_, PolicyRuleRecord>;
    fn delete_policy_rule(&self, id: &str) -> BoxFuture<'_, usize>;
}

pub trait TemplateRepository: TemplateGateway + Send + Sync {
    fn seed_builtin_templates(&self, seeds: Vec<TemplateSeedOwned>) -> BoxFuture<'_, usize>;
    fn list_templates(
        &self,
        category: Option<String>,
        query: Option<String>,
        include_archived: bool,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, WorkflowTemplateListResponse>;
    fn get_template(&self, id: &str) -> BoxFuture<'_, Option<WorkflowTemplateDetailResponse>>;
    fn list_template_versions(
        &self,
        template_id: &str,
        limit: i64,
        offset: i64,
    ) -> BoxFuture<'_, WorkflowTemplateVersionListResponse>;
    fn get_template_version(
        &self,
        template_id: &str,
        version: i64,
    ) -> BoxFuture<'_, Option<WorkflowTemplateVersionResponse>>;
    fn archive_template(
        &self,
        id: &str,
        archived: bool,
    ) -> BoxFuture<'_, WorkflowArchiveTemplateResponse>;
    fn resolve_workflow_template_spec(
        &self,
        template_id: &str,
        version: Option<i64>,
    ) -> BoxFuture<'_, (WorkflowSpec, i64)>;
    fn touch_template_used(&self, template_id: &str) -> BoxFuture<'_, ()>;
    fn record_initial_workflow_graph_version(
        &self,
        task_id: &str,
        spec: WorkflowSpec,
        actor: &str,
        reason: &str,
    ) -> BoxFuture<'_, ()>;
    fn list_workflow_graph_history(
        &self,
        task_id: &str,
        limit: i64,
    ) -> BoxFuture<'_, WorkflowHistoryResponse>;
    fn get_workflow_graph_version_entry(
        &self,
        task_id: &str,
        graph_version: i64,
    ) -> BoxFuture<'_, Option<GraphVersionEntry>>;
}

pub trait AuthRepository: Send + Sync {
    fn insert_token(
        &self,
        token_hash: &str,
        principal_id: &str,
        scopes: Vec<String>,
        kind: &str,
        expires_at: Option<i64>,
        jwk_thumbprint: Option<String>,
    ) -> BoxFuture<'_, ()>;
    fn verify_token(&self, token_hash: &str) -> BoxFuture<'_, Option<VerifiedAuthToken>>;
    fn record_dpop_jti(&self, jti: &str) -> BoxFuture<'_, bool>;
    fn record_totp_counter(&self, scope_key: &str, counter: i64) -> BoxFuture<'_, bool>;
}

pub trait MetaRepository: Send + Sync {
    fn meta_get(&self, key: &str) -> BoxFuture<'_, Option<String>>;
    fn meta_set(&self, key: &str, value: &str) -> BoxFuture<'_, ()>;
    fn list_local_trusted_task_ids(&self) -> BoxFuture<'_, Vec<String>>;
}

pub trait MaintenanceRepository: Send + Sync {
    fn sweep_storage(&self, max_events_per_task: i64) -> BoxFuture<'_, (u64, Vec<PathBuf>)>;
    fn db_stats(&self) -> BoxFuture<'_, Value>;
}
