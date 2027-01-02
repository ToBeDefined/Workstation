use serde_json::Value;
use workstation_application::{
    AppError, ArchiveTaskResponse, BoxFuture, ContextCommandsResponse, ContextInstructionsResponse,
    ContextPreviewResponse, DeleteTaskResponse, ForkTaskInput, ForkTaskResponse, GateInfo,
    GateListResponse, GateResolveInput, InterruptTurnResponse, ListCheckpointsResponse,
    MissionResponse, OverviewPushPayload, PromptSubmitParams, PromptSubmitResponse,
    RewindTaskResponse, SwitchDriverResponse, TaskGatePort, TaskListParams, TaskListResponse,
    TaskStatusResponse, ThreadListResponse, WorktreeCleanupInput,
};
use workstation_protocol::{EventEnvelope, GateRecord, TaskSearchResponse};

mod context;
mod events;
mod gates;
mod lifecycle;
mod queries;

pub(super) fn decode_dto<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, AppError> {
    serde_json::from_value(value).map_err(|e| AppError::internal(e.to_string()))
}

impl TaskGatePort for super::RequestPorts<'_> {
    fn list_tasks(
        &self,
        params: TaskListParams,
        include_gates: bool,
    ) -> BoxFuture<'_, TaskListResponse> {
        queries::list_tasks(self.state, params, include_gates)
    }

    fn search_tasks_and_events(
        &self,
        query: String,
        limit: Option<i64>,
        include_gates: bool,
        include_evidence: bool,
    ) -> BoxFuture<'_, TaskSearchResponse> {
        queries::search_tasks_and_events(self.state, query, limit, include_gates, include_evidence)
    }

    fn list_threads(
        &self,
        task_id: Option<String>,
        limit: i64,
    ) -> BoxFuture<'_, ThreadListResponse> {
        queries::list_threads(self.state, task_id, limit)
    }

    fn get_mission(&self, task_id: &str, include_gates: bool) -> BoxFuture<'_, MissionResponse> {
        queries::get_mission(self.state, task_id, include_gates)
    }

    fn interrupt_turn(&self, task_id: &str) -> BoxFuture<'_, InterruptTurnResponse> {
        lifecycle::interrupt_turn(self.state, task_id)
    }

    fn cancel_task(&self, task_id: &str) -> BoxFuture<'_, TaskStatusResponse> {
        lifecycle::cancel_task(self.state, task_id)
    }

    fn pause_task(&self, task_id: &str) -> BoxFuture<'_, TaskStatusResponse> {
        lifecycle::pause_task(self.state, task_id)
    }

    fn resume_task(&self, task_id: &str) -> BoxFuture<'_, TaskStatusResponse> {
        lifecycle::resume_task(self.state, task_id)
    }

    fn retry_task(&self, task_id: &str) -> BoxFuture<'_, TaskStatusResponse> {
        lifecycle::retry_task(self.state, task_id)
    }

    fn list_checkpoints(
        &self,
        task_id: &str,
        limit: i64,
    ) -> BoxFuture<'_, ListCheckpointsResponse> {
        queries::list_checkpoints(self.state, task_id, limit)
    }

    fn rewind_task(&self, task_id: &str, checkpoint_id: &str) -> BoxFuture<'_, RewindTaskResponse> {
        lifecycle::rewind_task(self.state, task_id, checkpoint_id)
    }

    fn fork_task(
        &self,
        task_id: &str,
        checkpoint_id: &str,
        input: ForkTaskInput,
    ) -> BoxFuture<'_, ForkTaskResponse> {
        lifecycle::fork_task(self.state, task_id, checkpoint_id, input)
    }

    fn archive_task(
        &self,
        task_id: &str,
        archived: bool,
        cleanup: WorktreeCleanupInput,
    ) -> BoxFuture<'_, ArchiveTaskResponse> {
        lifecycle::archive_task(self.state, task_id, archived, cleanup)
    }

    fn delete_task(
        &self,
        task_id: &str,
        cleanup: WorktreeCleanupInput,
    ) -> BoxFuture<'_, DeleteTaskResponse> {
        lifecycle::delete_task(self.state, task_id, cleanup)
    }

    fn submit_prompt(&self, params: PromptSubmitParams) -> BoxFuture<'_, PromptSubmitResponse> {
        lifecycle::submit_prompt(self.state, params)
    }

    fn list_gates(
        &self,
        status: Option<String>,
        task_id: Option<String>,
        limit: i64,
    ) -> BoxFuture<'_, GateListResponse> {
        queries::list_gates(self.state, status, task_id, limit)
    }

    fn get_gate(&self, gate_id: &str) -> BoxFuture<'_, Option<GateInfo>> {
        gates::get_gate(self.state, gate_id)
    }

    fn store_ephemeral_secret_input(&self, gate_id: &str, note: String) {
        self.state
            .supervisor
            .store_ephemeral_secret_input(gate_id, note);
    }

    fn take_ephemeral_secret_input(&self, gate_id: &str) {
        let _ = self.state.supervisor.take_ephemeral_secret_input(gate_id);
    }

    fn resolve_gate_with_transition(
        &self,
        req: &GateResolveInput,
    ) -> BoxFuture<'_, (GateRecord, bool)> {
        gates::resolve_gate_with_transition(self.state, req)
    }

    fn handle_gate_resolved_followup(
        &self,
        gate: GateRecord,
        transitioned: bool,
    ) -> BoxFuture<'_, ()> {
        gates::handle_gate_resolved_followup(self.state, gate, transitioned)
    }

    fn publish_overview_push(&self, payload: OverviewPushPayload) {
        if let Ok(value) = serde_json::to_value(payload) {
            self.state.hub.publish_push("overview", value);
        }
    }

    fn preview_context(
        &self,
        task_id: Option<String>,
        thread_id: Option<String>,
        target_driver: &str,
    ) -> BoxFuture<'_, ContextPreviewResponse> {
        context::preview_context(self.state, task_id, thread_id, target_driver)
    }

    fn context_instructions(
        &self,
        task_id: Option<String>,
        thread_id: Option<String>,
    ) -> BoxFuture<'_, ContextInstructionsResponse> {
        context::context_instructions(self.state, task_id, thread_id)
    }

    fn context_commands(
        &self,
        task_id: Option<String>,
        thread_id: Option<String>,
    ) -> BoxFuture<'_, ContextCommandsResponse> {
        context::context_commands(self.state, task_id, thread_id)
    }

    fn resolve_task_id_by_thread(&self, thread_id: &str) -> BoxFuture<'_, Option<String>> {
        let state = self.state;
        let th = thread_id.to_string();
        Box::pin(async move {
            if let Ok(Some(t)) = state.store.get_task_by_thread(&th).await {
                return Ok(Some(t.id));
            }
            if let Ok(Some(t)) = state.store.get_task(&th).await {
                return Ok(Some(t.id));
            }
            Ok(None)
        })
    }

    fn recent_events_page(
        &self,
        task_id: Option<String>,
        before: Option<i64>,
        limit: i64,
    ) -> BoxFuture<'_, (Vec<EventEnvelope>, bool)> {
        events::recent_events_page(self.state, task_id, before, limit)
    }

    fn events_after_page(
        &self,
        task_id: Option<String>,
        after: i64,
        limit: i64,
    ) -> BoxFuture<'_, (Vec<EventEnvelope>, bool)> {
        events::events_after_page(self.state, task_id, after, limit)
    }

    fn events_after(
        &self,
        task_id: Option<String>,
        after: i64,
        limit: i64,
    ) -> BoxFuture<'_, Vec<EventEnvelope>> {
        events::events_after(self.state, task_id, after, limit)
    }

    fn switch_driver(
        &self,
        task_id: Option<String>,
        thread_id: Option<String>,
        target_driver: &str,
        driver_command: Option<String>,
        allow_full: bool,
    ) -> BoxFuture<'_, SwitchDriverResponse> {
        context::switch_driver(
            self.state,
            task_id,
            thread_id,
            target_driver,
            driver_command,
            allow_full,
        )
    }
}
