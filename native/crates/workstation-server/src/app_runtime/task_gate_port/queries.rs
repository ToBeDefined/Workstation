use super::super::app_err_from_rpc;
use super::decode_dto;
use crate::AppState;
use std::path::Path;
use std::sync::Arc;
use workstation_application::{
    AppError, BoxFuture, GateListResponse, ListCheckpointsResponse, MissionResponse,
    TaskListParams, TaskListResponse, ThreadListResponse,
};
use workstation_protocol::{
    GateRecord, TaskListCursor, TaskRecord, TaskSearchResponse, ThreadListItem,
};

pub(super) fn list_tasks(
    state: &Arc<AppState>,
    params: TaskListParams,
    include_gates: bool,
) -> BoxFuture<'static, TaskListResponse> {
    let state = state.clone();
    Box::pin(async move {
        let tasks = state
            .store
            .list_tasks_with_archive(
                params.status,
                params.archive_filter,
                params.limit,
                params.cursor_updated_at,
                params.cursor_id,
            )
            .await
            .map_err(app_err_from_rpc)?;
        let next_cursor = tasks.last().map(|t| TaskListCursor {
            cursor_updated_at: t.updated_at,
            cursor_id: t.id.clone(),
        });
        let open_gates: Vec<GateRecord> = if include_gates {
            state
                .store
                .list_gates(Some("open".into()), None, 200)
                .await
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let seq_max = tasks.iter().map(|t| t.last_seq).max().unwrap_or(0);
        Ok(TaskListResponse {
            tasks,
            gates: open_gates,
            next_cursor,
            seq: seq_max,
            version: seq_max,
        })
    })
}

pub(super) fn search_tasks_and_events(
    state: &Arc<AppState>,
    query: String,
    limit: Option<i64>,
    include_gates: bool,
    include_evidence: bool,
) -> BoxFuture<'static, TaskSearchResponse> {
    let state = state.clone();
    Box::pin(async move {
        state
            .store
            .search_tasks_and_events(query, limit, include_gates, include_evidence)
            .await
            .map_err(app_err_from_rpc)
    })
}

pub(super) fn list_threads(
    state: &Arc<AppState>,
    task_id: Option<String>,
    limit: i64,
) -> BoxFuture<'static, ThreadListResponse> {
    let state = state.clone();
    Box::pin(async move {
        let mut threads = Vec::new();
        if let Some(tid) = task_id {
            if let Some(t) = state.store.get_task(&tid).await.map_err(app_err_from_rpc)? {
                threads.push(thread_item(&t));
            }
        } else {
            let ts = state
                .store
                .list_tasks(None, limit, None, None)
                .await
                .unwrap_or_default();
            for t in &ts {
                threads.push(thread_item(t));
            }
        }
        Ok(ThreadListResponse { threads })
    })
}

fn thread_item(t: &TaskRecord) -> ThreadListItem {
    let id = t.thread_id.clone().unwrap_or_else(|| t.id.clone());
    ThreadListItem {
        id: id.clone(),
        thread_id: id,
        task_id: t.id.clone(),
        driver_kind: t.driver_kind.clone(),
        status: t.status.clone(),
        title: t.title.clone(),
    }
}

pub(super) fn get_mission(
    state: &Arc<AppState>,
    task_id: &str,
    include_gates: bool,
) -> BoxFuture<'static, MissionResponse> {
    let state = state.clone();
    let tid = task_id.to_string();
    Box::pin(async move {
        let value = crate::read_model::build_mission(&state, &tid, include_gates)
            .await
            .map_err(app_err_from_rpc)?;
        decode_dto(value)
    })
}

pub(super) fn list_checkpoints(
    state: &Arc<AppState>,
    task_id: &str,
    limit: i64,
) -> BoxFuture<'static, ListCheckpointsResponse> {
    let state = state.clone();
    let tid = task_id.to_string();
    Box::pin(async move {
        let task = state
            .store
            .get_task(&tid)
            .await
            .map_err(app_err_from_rpc)?
            .ok_or_else(|| AppError::not_found("task not found"))?;
        let checkpoints = state
            .store
            .list_checkpoints(&task.id, limit)
            .await
            .map_err(app_err_from_rpc)?;
        let is_git_repo = crate::gitops::is_git_repo(Path::new(&task.effective_cwd)).await;
        Ok(ListCheckpointsResponse {
            task_id: task.id,
            is_git_repo,
            checkpoints,
        })
    })
}

pub(super) fn list_gates(
    state: &Arc<AppState>,
    status: Option<String>,
    task_id: Option<String>,
    limit: i64,
) -> BoxFuture<'static, GateListResponse> {
    let state = state.clone();
    Box::pin(async move {
        let gates = state
            .store
            .list_gates(status, task_id, limit)
            .await
            .map_err(app_err_from_rpc)?;
        Ok(GateListResponse { gates })
    })
}
