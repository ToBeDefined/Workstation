use super::super::app_err_from_rpc;
use super::decode_dto;
use crate::AppState;
use std::sync::Arc;
use workstation_application::{
    AppError, BoxFuture, ContextCommandsResponse, ContextInstructionsResponse,
    ContextPreviewResponse, SwitchDriverResponse,
};
use workstation_protocol::{
    ContextCommandEntry, ContextInstructionFile, ContextMcpServer, TaskRecord,
};

async fn resolve_task_for_context_ids(
    state: &Arc<AppState>,
    task_id: Option<&str>,
    thread_id: Option<&str>,
) -> Result<TaskRecord, AppError> {
    if let Some(tid) = task_id {
        return state
            .store
            .get_task(tid)
            .await
            .map_err(app_err_from_rpc)?
            .ok_or_else(|| AppError::not_found("task not found"));
    }
    if let Some(th) = thread_id {
        if let Some(t) = state
            .store
            .get_task_by_thread(th)
            .await
            .map_err(app_err_from_rpc)?
        {
            return Ok(t);
        }
        if let Some(t) = state.store.get_task(th).await.map_err(app_err_from_rpc)? {
            return Ok(t);
        }
    }
    Err(AppError::not_found(
        "task/thread not found for context operation",
    ))
}

pub(super) fn preview_context<'a>(
    state: &'a Arc<AppState>,
    task_id: Option<String>,
    thread_id: Option<String>,
    target_driver: &str,
) -> BoxFuture<'a, ContextPreviewResponse> {
    let target = target_driver.to_string();
    Box::pin(async move {
        let task =
            resolve_task_for_context_ids(state, task_id.as_deref(), thread_id.as_deref()).await?;
        let cap = crate::capsule::build_capsule(&state.store, &task, &target).await;
        Ok(ContextPreviewResponse {
            thread_id: task.thread_id.unwrap_or_else(|| task.id.clone()),
            task_id: task.id,
            from_driver: task.driver_kind,
            target_driver_kind: target,
            estimated_tokens: cap.estimated_tokens,
            estimated_tokens_compat: cap.estimated_tokens,
            omitted_count: cap.omitted_count,
            omitted_count_compat: cap.omitted_count,
            summary_markdown: cap.summary_markdown,
            capsule: cap.capsule,
        })
    })
}

pub(super) fn context_instructions<'a>(
    state: &'a Arc<AppState>,
    task_id: Option<String>,
    thread_id: Option<String>,
) -> BoxFuture<'a, ContextInstructionsResponse> {
    Box::pin(async move {
        let task =
            resolve_task_for_context_ids(state, task_id.as_deref(), thread_id.as_deref()).await?;
        let cwd = task.effective_cwd.clone();
        let files = tokio::task::spawn_blocking(move || crate::mcp::discover_instructions(&cwd))
            .await
            .map_err(|e| AppError::internal(e.to_string()))?;
        let registry = state.store.list_mcp_servers_raw().await;
        let overrides = state.store.get_task_mcp_servers(&task.id).await;
        let allow_custom = state.supervisor.is_local_trusted(&task.id);

        let mut mcp_servers: Vec<crate::mcp::McpServerSummary> = registry
            .iter()
            .filter(|r| r.enabled && r.matches_workspace(&task.effective_cwd))
            .map(|r| r.summary("registry"))
            .collect();
        for (idx, entry) in overrides.iter().enumerate() {
            if !allow_custom && crate::mcp::is_stdio_acp_entry(entry) {
                continue;
            }
            let summary = crate::mcp::summarize_acp_entry(entry, idx, "session");
            if let Some(existing) = mcp_servers.iter_mut().find(|s| s.name == summary.name) {
                *existing = summary;
            } else {
                mcp_servers.push(summary);
            }
        }

        Ok(ContextInstructionsResponse {
            task_id: task.id,
            effective_cwd: task.effective_cwd,
            files: files
                .into_iter()
                .map(|f| ContextInstructionFile {
                    relative_path: f.relative_path,
                    kind: f.kind,
                    size_bytes: f.size_bytes,
                    truncated: f.truncated,
                    preview: f.preview,
                })
                .collect(),
            mcp_servers: mcp_servers
                .into_iter()
                .map(|s| ContextMcpServer {
                    id: s.id,
                    name: s.name,
                    transport: s.transport,
                    enabled: s.enabled,
                    workspace_root: s.workspace_root,
                    target: s.target,
                    secret_count: s.secret_count,
                    source: s.source,
                })
                .collect(),
        })
    })
}

pub(super) fn context_commands<'a>(
    state: &'a Arc<AppState>,
    task_id: Option<String>,
    thread_id: Option<String>,
) -> BoxFuture<'a, ContextCommandsResponse> {
    Box::pin(async move {
        let task =
            resolve_task_for_context_ids(state, task_id.as_deref(), thread_id.as_deref()).await?;
        let cwd = task.effective_cwd.clone();
        let driver_kind = task.driver_kind.clone();
        let commands =
            tokio::task::spawn_blocking(move || crate::mcp::discover_commands(&cwd, &driver_kind))
                .await
                .map_err(|e| AppError::internal(e.to_string()))?;
        Ok(ContextCommandsResponse {
            task_id: task.id,
            effective_cwd: task.effective_cwd,
            driver_kind: task.driver_kind,
            commands: commands
                .into_iter()
                .map(|c| ContextCommandEntry {
                    name: c.name,
                    command: c.command,
                    description: c.description,
                    source: c.source,
                    relative_path: c.relative_path,
                    template: c.template,
                })
                .collect(),
        })
    })
}

pub(super) fn switch_driver<'a>(
    state: &'a Arc<AppState>,
    task_id: Option<String>,
    thread_id: Option<String>,
    target_driver: &str,
    driver_command: Option<String>,
    allow_full: bool,
) -> BoxFuture<'a, SwitchDriverResponse> {
    let target = target_driver.to_string();
    Box::pin(async move {
        let task =
            resolve_task_for_context_ids(state, task_id.as_deref(), thread_id.as_deref()).await?;
        let value = state
            .supervisor
            .switch_driver(state, &task.id, &target, driver_command, allow_full)
            .await
            .map_err(app_err_from_rpc)?;
        decode_dto(value)
    })
}
