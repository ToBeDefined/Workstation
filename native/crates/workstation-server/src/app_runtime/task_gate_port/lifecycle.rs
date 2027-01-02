use super::super::app_err_from_rpc;
use super::decode_dto;
use crate::AppState;
use std::sync::Arc;
use workstation_application::{
    ArchiveTaskResponse, BoxFuture, DeleteTaskResponse, ForkTaskInput, ForkTaskResponse,
    InterruptTurnResponse, PromptSubmitParams, PromptSubmitResponse, RewindTaskResponse,
    TaskStatusResponse, WorktreeCleanupInput,
};
use workstation_protocol::TaskRecord;

pub(super) fn interrupt_turn(
    state: &Arc<AppState>,
    task_id: &str,
) -> BoxFuture<'static, InterruptTurnResponse> {
    let state = state.clone();
    let tid = task_id.to_string();
    Box::pin(async move {
        let t = state
            .supervisor
            .interrupt_turn(&state, &tid)
            .await
            .map_err(app_err_from_rpc)?;
        Ok(InterruptTurnResponse {
            status: t.status.clone(),
            task: t,
            ok: true,
        })
    })
}

macro_rules! status_action {
    ($name:ident, $method:ident) => {
        pub(super) fn $name(
            state: &Arc<AppState>,
            task_id: &str,
        ) -> BoxFuture<'static, TaskStatusResponse> {
            let state = state.clone();
            let tid = task_id.to_string();
            Box::pin(async move {
                let t: TaskRecord = state
                    .supervisor
                    .$method(&state, &tid)
                    .await
                    .map_err(app_err_from_rpc)?;
                Ok(TaskStatusResponse {
                    status: t.status.clone(),
                    task: t,
                })
            })
        }
    };
}

status_action!(cancel_task, cancel_task);
status_action!(pause_task, pause_task);
status_action!(resume_task, resume_task);
status_action!(retry_task, retry_task);

pub(super) fn rewind_task(
    state: &Arc<AppState>,
    task_id: &str,
    checkpoint_id: &str,
) -> BoxFuture<'static, RewindTaskResponse> {
    let state = state.clone();
    let tid = task_id.to_string();
    let cid = checkpoint_id.to_string();
    Box::pin(async move {
        let value = state
            .supervisor
            .rewind_task(&state, &tid, &cid)
            .await
            .map_err(app_err_from_rpc)?;
        decode_dto(value)
    })
}

pub(super) fn fork_task(
    state: &Arc<AppState>,
    task_id: &str,
    checkpoint_id: &str,
    input: ForkTaskInput,
) -> BoxFuture<'static, ForkTaskResponse> {
    let state = state.clone();
    let tid = task_id.to_string();
    let cid = checkpoint_id.to_string();
    Box::pin(async move {
        let value = state
            .supervisor
            .fork_task(
                &state,
                &tid,
                &cid,
                crate::supervisor::ForkTaskOptions {
                    title: input.title,
                    prompt: input.prompt,
                    driver_kind: input.driver_kind,
                    authorize_local: input.authorize_local,
                },
            )
            .await
            .map_err(app_err_from_rpc)?;
        decode_dto(value)
    })
}

fn cleanup_opts(cleanup: WorktreeCleanupInput) -> crate::supervisor::WorktreeCleanupOptions {
    crate::supervisor::WorktreeCleanupOptions {
        force: cleanup.force,
        keep_worktree: cleanup.keep_worktree,
    }
}

pub(super) fn archive_task(
    state: &Arc<AppState>,
    task_id: &str,
    archived: bool,
    cleanup: WorktreeCleanupInput,
) -> BoxFuture<'static, ArchiveTaskResponse> {
    let state = state.clone();
    let tid = task_id.to_string();
    Box::pin(async move {
        let value = state
            .supervisor
            .archive_task(&state, &tid, archived, cleanup_opts(cleanup))
            .await
            .map_err(app_err_from_rpc)?;
        decode_dto(value)
    })
}

pub(super) fn delete_task(
    state: &Arc<AppState>,
    task_id: &str,
    cleanup: WorktreeCleanupInput,
) -> BoxFuture<'static, DeleteTaskResponse> {
    let state = state.clone();
    let tid = task_id.to_string();
    Box::pin(async move {
        let value = state
            .supervisor
            .delete_task(&state, &tid, cleanup_opts(cleanup))
            .await
            .map_err(app_err_from_rpc)?;
        decode_dto(value)
    })
}

pub(super) fn submit_prompt(
    state: &Arc<AppState>,
    params: PromptSubmitParams,
) -> BoxFuture<'static, PromptSubmitResponse> {
    let state = state.clone();
    let req = crate::types::PromptSubmitRequest {
        task_id: params.task_id,
        run_id: params.run_id,
        thread_id: params.thread_id,
        text: params.text,
        mode: params.mode,
        attachments: params.attachments,
    };
    Box::pin(async move {
        let value = state
            .supervisor
            .submit_prompt(&state, &req)
            .await
            .map_err(app_err_from_rpc)?;
        decode_dto(value)
    })
}
