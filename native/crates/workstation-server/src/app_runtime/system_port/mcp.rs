use crate::AppState;
use crate::app_runtime::app_err_from_rpc;
use crate::types::RpcError;
use serde_json::json;
use std::sync::Arc;
use workstation_application::{ActorContext, AppError, BoxFuture};
use workstation_protocol::{
    McpDeleteInput, McpDeleteResponse, McpListInput, McpListResponse, McpServerUpsertInput,
    McpServerViewItem, McpUpsertResponse,
};

impl From<crate::mcp::McpServerView> for McpServerViewItem {
    fn from(v: crate::mcp::McpServerView) -> Self {
        Self {
            id: v.id,
            name: v.name,
            transport: v.transport,
            enabled: v.enabled,
            workspace_root: v.workspace_root,
            command: v.command,
            args: v.args,
            env: v.env,
            url: v.url,
            headers: v.headers,
            has_secrets: v.has_secrets,
            secret_count: v.secret_count,
            created_at: v.created_at,
            updated_at: v.updated_at,
        }
    }
}

impl From<McpServerUpsertInput> for crate::mcp::McpServerUpsertInput {
    fn from(i: McpServerUpsertInput) -> Self {
        Self {
            id: i.id,
            name: i.name,
            transport: i.transport,
            enabled: i.enabled,
            workspace_root: i.workspace_root,
            command: i.command,
            args: i.args,
            env: i.env,
            url: i.url,
            headers: i.headers,
        }
    }
}

pub(super) fn mcp_list<'a>(
    state: &'a Arc<AppState>,
    input: McpListInput,
) -> BoxFuture<'a, McpListResponse> {
    Box::pin(async move {
        let ws_filter = input.workspace_root.as_deref();
        let enabled_only = input.enabled_only;
        let raw = state.store.list_mcp_servers_raw().await;
        let servers: Vec<McpServerViewItem> = raw
            .iter()
            .filter(|r| !enabled_only || r.enabled)
            .filter(|r| ws_filter.map(|ws| r.matches_workspace(ws)).unwrap_or(true))
            .map(|r| r.redacted_view().into())
            .collect();
        Ok(McpListResponse { servers })
    })
}

pub(super) fn mcp_upsert<'a>(
    state: &'a Arc<AppState>,
    input: McpServerUpsertInput,
    actor: &ActorContext,
) -> BoxFuture<'a, McpUpsertResponse> {
    let actor = actor.clone();
    Box::pin(async move {
        let input: crate::mcp::McpServerUpsertInput = input.into();

        workstation_application::security_policy::reject_remote_mcp_stdio(
            &actor,
            &input.transport,
            input.command.as_deref(),
        )?;

        let mut servers = state.store.list_mcp_servers_raw().await;
        let existing_idx = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|id| servers.iter().position(|s| s.id == id))
            .or_else(|| {
                let trimmed_name = input.name.trim();
                servers
                    .iter()
                    .position(|s| s.name.eq_ignore_ascii_case(trimmed_name))
            });

        if let Some(idx) = existing_idx {
            let existing = &servers[idx];
            workstation_application::security_policy::reject_remote_mcp_stdio(
                &actor,
                &existing.transport,
                existing.command.as_deref(),
            )?;
        }

        if !actor.has_scope("local:control") {
            return Err(AppError::forbidden_with_reason(
                "missing required scope 'local:control'",
                "scope_missing",
            ));
        }

        let existing_ref = existing_idx.map(|i| &servers[i]);
        let record =
            crate::mcp::validate_and_build_record(input, existing_ref).map_err(app_err_from_rpc)?;

        if servers
            .iter()
            .enumerate()
            .any(|(i, s)| Some(i) != existing_idx && s.name.eq_ignore_ascii_case(&record.name))
        {
            return Err(app_err_from_rpc(RpcError::conflict(
                "MCP_NAME_CONFLICT",
                format!("MCP server named '{}' already exists", record.name),
            )));
        }

        let view = record.redacted_view().into();
        if let Some(idx) = existing_idx {
            servers[idx] = record;
        } else {
            servers.push(record);
        }
        state
            .store
            .save_mcp_servers_raw(&servers)
            .await
            .map_err(app_err_from_rpc)?;
        state
            .hub
            .publish_push("overview", json!({ "reason": "mcp_servers_changed" }));

        let views: Vec<McpServerViewItem> =
            servers.iter().map(|s| s.redacted_view().into()).collect();
        Ok(McpUpsertResponse {
            server: view,
            servers: views,
        })
    })
}

pub(super) fn mcp_delete<'a>(
    state: &'a Arc<AppState>,
    input: McpDeleteInput,
    actor: &ActorContext,
) -> BoxFuture<'a, McpDeleteResponse> {
    let actor = actor.clone();
    Box::pin(async move {
        let target = input.target.as_str();

        let mut servers = state.store.list_mcp_servers_raw().await;
        let idx = servers
            .iter()
            .position(|s| s.id == target || s.name.eq_ignore_ascii_case(target))
            .ok_or_else(|| AppError::not_found(format!("MCP server '{}' not found", target)))?;

        workstation_application::security_policy::reject_remote_mcp_stdio(
            &actor,
            &servers[idx].transport,
            servers[idx].command.as_deref(),
        )?;

        if !actor.has_scope("local:control") {
            return Err(AppError::forbidden_with_reason(
                "missing required scope 'local:control'",
                "scope_missing",
            ));
        }

        let removed = servers.remove(idx);
        state
            .store
            .save_mcp_servers_raw(&servers)
            .await
            .map_err(app_err_from_rpc)?;
        state
            .hub
            .publish_push("overview", json!({ "reason": "mcp_servers_changed" }));

        Ok(McpDeleteResponse {
            ok: true,
            deleted: true,
            id: removed.id,
            name: removed.name,
        })
    })
}
