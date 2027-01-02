use super::BoxFuture;
use workstation_protocol::{EventEnvelope, GateRecord};

pub use workstation_protocol::{
    ArchiveTaskResponse, ContextCommandsResponse, ContextInstructionsResponse,
    ContextPreviewResponse, DeleteTaskResponse, ForkTaskResponse, GateListResponse,
    InterruptTurnResponse, ListCheckpointsResponse, MissionResponse, OverviewPushPayload,
    PromptSubmitParams, PromptSubmitResponse, RewindTaskResponse, SwitchDriverResponse,
    TaskListParams, TaskListResponse, TaskSearchResponse, TaskStatusResponse, ThreadListResponse,
};

#[derive(Debug, Clone)]
pub struct GateInfo {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub risk_class: String,
    pub is_secret: Option<bool>,
    pub prefill: Option<String>,
}

#[derive(Debug, Clone)]
pub struct GateResolveInput {
    pub gate_id: String,
    pub choice: String,
    pub note: Option<String>,
    pub expected_revision: Option<i64>,
    pub idempotency_key: Option<String>,
    pub action_digest: Option<String>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct WorktreeCleanupInput {
    pub force: bool,
    pub keep_worktree: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ForkTaskInput {
    pub title: Option<String>,
    pub prompt: Option<String>,
    pub driver_kind: Option<String>,
    pub authorize_local: bool,
}

pub trait TaskGatePort: Send + Sync {
    fn list_tasks(
        &self,
        params: TaskListParams,
        include_gates: bool,
    ) -> BoxFuture<'_, TaskListResponse>;
    fn search_tasks_and_events(
        &self,
        query: String,
        limit: Option<i64>,
        include_gates: bool,
        include_evidence: bool,
    ) -> BoxFuture<'_, TaskSearchResponse>;
    fn list_threads(
        &self,
        task_id: Option<String>,
        limit: i64,
    ) -> BoxFuture<'_, ThreadListResponse>;
    fn get_mission(&self, task_id: &str, include_gates: bool) -> BoxFuture<'_, MissionResponse>;
    fn interrupt_turn(&self, task_id: &str) -> BoxFuture<'_, InterruptTurnResponse>;
    fn cancel_task(&self, task_id: &str) -> BoxFuture<'_, TaskStatusResponse>;
    fn pause_task(&self, task_id: &str) -> BoxFuture<'_, TaskStatusResponse>;
    fn resume_task(&self, task_id: &str) -> BoxFuture<'_, TaskStatusResponse>;
    fn retry_task(&self, task_id: &str) -> BoxFuture<'_, TaskStatusResponse>;
    fn list_checkpoints(&self, task_id: &str, limit: i64)
    -> BoxFuture<'_, ListCheckpointsResponse>;
    fn rewind_task(&self, task_id: &str, checkpoint_id: &str) -> BoxFuture<'_, RewindTaskResponse>;
    fn fork_task(
        &self,
        task_id: &str,
        checkpoint_id: &str,
        input: ForkTaskInput,
    ) -> BoxFuture<'_, ForkTaskResponse>;
    fn archive_task(
        &self,
        task_id: &str,
        archived: bool,
        cleanup: WorktreeCleanupInput,
    ) -> BoxFuture<'_, ArchiveTaskResponse>;
    fn delete_task(
        &self,
        task_id: &str,
        cleanup: WorktreeCleanupInput,
    ) -> BoxFuture<'_, DeleteTaskResponse>;
    fn submit_prompt(&self, params: PromptSubmitParams) -> BoxFuture<'_, PromptSubmitResponse>;
    fn list_gates(
        &self,
        status: Option<String>,
        task_id: Option<String>,
        limit: i64,
    ) -> BoxFuture<'_, GateListResponse>;
    fn get_gate(&self, gate_id: &str) -> BoxFuture<'_, Option<GateInfo>>;
    fn store_ephemeral_secret_input(&self, gate_id: &str, note: String);
    fn take_ephemeral_secret_input(&self, gate_id: &str);
    fn resolve_gate_with_transition(
        &self,
        req: &GateResolveInput,
    ) -> BoxFuture<'_, (GateRecord, bool)>;
    fn handle_gate_resolved_followup(
        &self,
        gate: GateRecord,
        transitioned: bool,
    ) -> BoxFuture<'_, ()>;
    fn publish_overview_push(&self, payload: OverviewPushPayload);
    fn preview_context(
        &self,
        task_id: Option<String>,
        thread_id: Option<String>,
        target_driver: &str,
    ) -> BoxFuture<'_, ContextPreviewResponse>;
    fn context_instructions(
        &self,
        task_id: Option<String>,
        thread_id: Option<String>,
    ) -> BoxFuture<'_, ContextInstructionsResponse>;
    fn context_commands(
        &self,
        task_id: Option<String>,
        thread_id: Option<String>,
    ) -> BoxFuture<'_, ContextCommandsResponse>;
    fn resolve_task_id_by_thread(&self, thread_id: &str) -> BoxFuture<'_, Option<String>>;
    fn recent_events_page(
        &self,
        task_id: Option<String>,
        before: Option<i64>,
        limit: i64,
    ) -> BoxFuture<'_, (Vec<EventEnvelope>, bool)>;
    fn events_after_page(
        &self,
        task_id: Option<String>,
        after: i64,
        limit: i64,
    ) -> BoxFuture<'_, (Vec<EventEnvelope>, bool)>;
    fn events_after(
        &self,
        task_id: Option<String>,
        after: i64,
        limit: i64,
    ) -> BoxFuture<'_, Vec<EventEnvelope>>;
    fn switch_driver(
        &self,
        task_id: Option<String>,
        thread_id: Option<String>,
        target_driver: &str,
        driver_command: Option<String>,
        allow_full: bool,
    ) -> BoxFuture<'_, SwitchDriverResponse>;
}
