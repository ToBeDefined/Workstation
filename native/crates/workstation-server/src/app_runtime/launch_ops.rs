use super::{app_err_from_rpc, auth_from_actor};
use crate::AppState;
use crate::server::ConnAuth;
use crate::types::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use workstation_application::{ActorContext, AppError};

pub(crate) fn build_capability_manifest(
    state: &AppState,
    include_binary_path: bool,
) -> workstation_protocol::CapabilityManifest {
    let mut drivers_list = crate::supervisor::AgentDriverRegistry::default_registry()
        .describe_drivers(state.config.omp_bin.as_deref());
    if !include_binary_path {
        for d in &mut drivers_list {
            d.binary_path = None;
        }
    }
    workstation_protocol::CapabilityManifest {
        schema_version: 1,
        engine: "rust-workstation-server".into(),
        server_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: 1,
        capabilities: crate::server::RpcRouter::default_router().capability_descriptors(),
        drivers: drivers_list,
    }
}

pub(super) fn list_drivers_payload(
    state: &AppState,
    include_binary_path: bool,
) -> workstation_protocol::DriverListResponse {
    let drivers_list = crate::supervisor::AgentDriverRegistry::default_registry()
        .describe_drivers(state.config.omp_bin.as_deref())
        .into_iter()
        .map(|d| {
            let kind = if d.id == "acp" {
                d.aliases.first().cloned().unwrap_or_else(|| d.id.clone())
            } else {
                d.id.clone()
            };
            workstation_protocol::DriverListItem {
                kind,
                id: d.id,
                label: d.label,
                available: d.available,
                capabilities: d.capabilities,
                supports_custom_command: d.supports_custom_command,
                binary_path: if include_binary_path {
                    d.binary_path
                } else {
                    None
                },
            }
        })
        .collect();
    workstation_protocol::DriverListResponse {
        drivers: drivers_list,
    }
}

pub(crate) fn doctor_payload(
    omp_path: Option<String>,
    git_ok: bool,
    socket_path: &Path,
    include_paths: bool,
) -> Value {
    let omp_ok = omp_path.is_some();
    let mut omp_check = json!({ "name": "omp_binary", "ok": omp_ok });
    let mut socket_check = json!({ "name": "socket", "ok": true });
    if include_paths {
        if let Some(map) = omp_check.as_object_mut() {
            map.insert("path".into(), json!(omp_path.unwrap_or_default()));
        }
        if let Some(map) = socket_check.as_object_mut() {
            map.insert("path".into(), json!(socket_path));
        }
    }
    json!({
        "ok": omp_ok && git_ok,
        "checks": [
            { "name": "sqlite_wal", "ok": true },
            { "name": "git", "ok": git_ok },
            omp_check,
            socket_check,
        ]
    })
}

pub(super) async fn resolve_pool_import_paths(
    state: &AppState,
    auth: &ConnAuth,
    raw_paths: &[String],
) -> RpcResult<Vec<String>> {
    let mut existing_by_canon = std::collections::HashMap::<PathBuf, String>::new();
    for slot in state.store.list_pool_slots().await {
        if let Ok(existing_canon) = tokio::fs::canonicalize(&slot.root_path).await {
            existing_by_canon
                .entry(existing_canon)
                .or_insert(slot.root_path);
        }
    }
    let mut paths = Vec::with_capacity(raw_paths.len());
    for p in raw_paths {
        let canon = crate::workspace::resolve_allowed_workspace_root(state, auth, p).await?;
        let chosen = if let Some(existing_root) = existing_by_canon.get(&canon) {
            existing_root.clone()
        } else {
            let stored = if auth.full {
                p.trim().to_string()
            } else {
                canon.to_string_lossy().into_owned()
            };
            existing_by_canon.insert(canon, stored.clone());
            stored
        };
        paths.push(chosen);
    }
    Ok(paths)
}

pub(super) async fn execute_workstation_launch(
    state: &Arc<AppState>,
    mut req: LaunchRequest,
    actor: &ActorContext,
) -> Result<Value, AppError> {
    let auth = auth_from_actor(actor);
    if req.goal.trim().is_empty() {
        return Err(AppError::invalid("goal must not be empty"));
    }
    let mode = req.mode.clone().unwrap_or_else(|| "autonomy".into());
    if !matches!(mode.as_str(), "autonomy" | "workflow" | "session") {
        return Err(AppError::invalid(format!("unknown launch mode '{}'", mode)));
    }
    workstation_application::security_policy::reject_remote_driver_overrides(
        actor,
        req.driver_kind.as_deref(),
        req.driver_command.as_deref(),
    )?;
    if !actor.is_local_full() && !req.verify_commands.is_empty() {
        return Err(AppError::forbidden_with_reason(
            "custom verifyCommands are not allowed on remote sessions (requires local UDS auth.full)",
            "local_only",
        ));
    }
    if let Some(ms) = &req.mobile {
        workstation_application::security_policy::reject_remote_mobile_build_override(actor, ms)?;
    }
    if !actor.is_local_full() {
        for entry in &req.mcp_servers {
            if crate::mcp::is_stdio_acp_entry(entry) {
                return Err(AppError::forbidden_with_reason(
                    "stdio mcpServers overrides are not allowed on remote sessions (requires local UDS auth.full)",
                    "local_only",
                ));
            }
        }
    }
    let raw_cwd = req
        .cwd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(".");
    let canon_cwd = crate::workspace::resolve_allowed_workspace_root(state, &auth, raw_cwd)
        .await
        .map_err(app_err_from_rpc)?;
    if !req.attachments.is_empty() {
        crate::attachments::validate_attachments(&canon_cwd, &state.config.home, &req.attachments)
            .map_err(app_err_from_rpc)?;
    }
    req.cwd = Some(canon_cwd.to_string_lossy().into_owned());
    if req.isolation_mode.is_none() {
        req.isolation_mode = Some("auto".into());
    }
    if req.autonomy_profile.is_none() {
        req.autonomy_profile = Some("A2".into());
    }
    if req.driver_kind.is_none() {
        req.driver_kind = Some("omp-rpc".into());
    }

    // Auto-detect verify commands if empty for non-session modes, caching the result
    // so workflow preflight validation does not probe the workspace a second time.
    let mut cached_detected_verify: Option<Vec<String>> = None;
    if req.verify_commands.is_empty()
        && mode != "session"
        && let Some(cwd) = &req.cwd
    {
        let detected = crate::verify::detect_verify_commands_async(Path::new(cwd)).await;
        if !detected.is_empty() {
            req.verify_commands = detected.clone();
        }
        cached_detected_verify = Some(detected);
    }
    let cwd_for_prot = req.cwd.as_deref().unwrap_or(".");
    for sp in
        crate::verify::extract_script_protected_paths(&req.verify_commands, Path::new(cwd_for_prot))
    {
        let already = req.protected_paths.iter().any(|existing| {
            let mut norm = existing.as_str();
            while let Some(rest) = norm.strip_prefix("./") {
                norm = rest;
            }
            norm == sp
        });
        if !already {
            req.protected_paths.push(sp);
        }
    }

    let mut src_tpl_id: Option<String> = None;
    let mut src_tpl_ver: Option<i64> = None;
    let mut parsed_workflow_spec: Option<crate::workflow::WorkflowSpec> = None;
    if mode == "workflow" {
        let mut ws: crate::workflow::WorkflowSpec = if let Some(v) = &req.workflow_spec {
            src_tpl_id = req
                .template_id
                .clone()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            src_tpl_ver = req.template_version;
            let sp = serde_json::from_value(v.clone())
                .map_err(|e| AppError::invalid(format!("workflowSpec 格式错误: {}", e)))?;
            workstation_application::security_policy::reject_remote_workflow_spec_overrides(
                actor, &sp,
            )?;
            sp
        } else if let Some(tid) = req
            .template_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let (sp, ver) = state
                .store
                .resolve_workflow_template_spec(tid, req.template_version)
                .await
                .map_err(app_err_from_rpc)?;
            workstation_application::security_policy::reject_remote_workflow_spec_overrides(
                actor, &sp,
            )?;
            src_tpl_id = Some(tid.to_string());
            src_tpl_ver = Some(ver);
            sp
        } else {
            crate::workflow::builtin_workflow_with_verify(
                &req.goal,
                req.mobile.clone(),
                &req.verify_commands,
            )
        };
        ws.graph_version = 1;
        if let Err(e) = crate::workflow::validate_dag(&ws) {
            return Err(AppError::invalid(e));
        }
        req.workflow_spec = Some(serde_json::to_value(&ws).unwrap_or(Value::Null));
        parsed_workflow_spec = Some(ws);
    }

    let mobile_spec_json = req
        .mobile
        .as_ref()
        .map(|ms| serde_json::to_string(ms).unwrap_or_default());
    let workflow_spec_json = req.workflow_spec.as_ref().map(|ws| ws.to_string());
    let (
        layout_json,
        workflow_nodes,
        initial_graph_version_spec_json,
        initial_graph_version_actor,
        initial_graph_version_reason,
    ) = if mode == "workflow"
        && let Some(wspec) = parsed_workflow_spec.as_ref()
    {
        let init_layout =
            crate::workflow_templates::complete_layout(req.workflow_layout.as_ref(), wspec);
        let nodes = wspec
            .nodes
            .iter()
            .map(|n| crate::store::LaunchWorkflowNodeSeed {
                node_id: n.id.clone(),
                title: n.title.clone(),
                kind: n.kind.clone(),
            })
            .collect();
        let gv_spec_json =
            serde_json::to_string(wspec).map_err(|e| AppError::internal(e.to_string()))?;
        let gv_reason = if src_tpl_id.is_some() {
            "从模板/蓝图实例化初始图"
        } else {
            "初始工作流拓扑"
        };
        (
            Some(init_layout.to_string()),
            nodes,
            Some(gv_spec_json),
            Some("launch".to_string()),
            Some(gv_reason.to_string()),
        )
    } else {
        (None, Vec::new(), None, None, None)
    };

    let work_units = if mode != "session" {
        req.acceptance_contract
            .as_ref()
            .and_then(|c| c.get("criteria"))
            .and_then(Value::as_array)
            .map(|crit| {
                crit.iter()
                    .take(10)
                    .enumerate()
                    .map(|(i, c)| {
                        let title = c
                            .get("description")
                            .or_else(|| c.get("title"))
                            .and_then(Value::as_str)
                            .unwrap_or("验收标准")
                            .to_string();
                        (format!("wu_crit_{}", i), title, "pending".to_string())
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let origin = if actor.is_local_full() {
        "local"
    } else {
        "remote"
    }
    .to_string();
    let bundle = crate::store::LaunchTaskBundle {
        req: req.clone(),
        mode: mode.clone(),
        origin,
        mobile_spec_json,
        workflow_spec_json,
        source_template_id: if mode == "workflow" {
            src_tpl_id.clone()
        } else {
            None
        },
        source_template_version: if mode == "workflow" {
            src_tpl_ver
        } else {
            None
        },
        layout_json,
        workflow_nodes,
        initial_graph_version_spec_json,
        initial_graph_version_actor,
        initial_graph_version_reason,
        touch_template_id: if mode == "workflow" {
            src_tpl_id.clone()
        } else {
            None
        },
        work_units,
    };

    let (task, reused) = state
        .store
        .create_launched_task_bundle(bundle)
        .await
        .map_err(app_err_from_rpc)?;
    if reused {
        let in_flight = state.supervisor.is_turn_in_flight(&task.id).await;
        let mut started = false;
        if req.auto_start && !in_flight && !matches!(task.status.as_str(), "done" | "cancelled") {
            started = state
                .supervisor
                .spawn_loop(state.clone(), &task.id, Some(task.objective.clone()))
                .await
                .map_err(app_err_from_rpc)?;
        }
        let real_gv = state.store.get_workflow_graph_version(&task.id).await;
        return Ok(json!({
            "taskId": task.id, "mode": task.mode, "status": task.status, "reused": true,
            "started": started || in_flight, "threadId": task.thread_id,
            "verifyCommands": task.verify_commands, "graphVersion": real_gv,
        }));
    }
    if !req.mcp_servers.is_empty() {
        state
            .store
            .set_task_mcp_servers(&task.id, &req.mcp_servers)
            .await
            .map_err(app_err_from_rpc)?;
    }

    let mut launch_preflight = Value::Null;
    if mode == "workflow"
        && let Some(wspec) = parsed_workflow_spec.as_ref()
    {
        let detected = match cached_detected_verify {
            Some(d) => d,
            None => match req.cwd.as_deref() {
                Some(c) => crate::verify::detect_verify_commands_async(Path::new(c)).await,
                None => Vec::new(),
            },
        };
        launch_preflight = serde_json::to_value(crate::workflow_validate::validate_workflow_spec(
            wspec,
            &crate::workflow_validate::ValidateContext {
                mode: "instance".into(),
                base_cwd: req.cwd.clone(),
                verify_commands: req.verify_commands.clone(),
                detected_commands: detected,
                has_parent_mobile: req.mobile.is_some()
                    || wspec.nodes.iter().any(|n| n.mobile.is_some()),
            },
        ))
        .unwrap_or(Value::Null);
    }

    if actor.is_local_full() {
        state.supervisor.authorize_local_task(&task.id);
        if let Some(cmd) = &req.driver_command {
            let key = if task.driver_kind.starts_with("acp") {
                format!("__task_acp:{}", task.id)
            } else {
                format!("__task_driver:{}", task.id)
            };
            state
                .supervisor
                .driver_env_extra
                .lock()
                .unwrap()
                .insert(key, cmd.clone());
        }
    }
    let mut started = false;
    if !req.attachments.is_empty() {
        state
            .store
            .record_prompt_submitted(&task.id, &req.goal, &req.attachments)
            .await;
    }
    if req.auto_start {
        if mode == "workflow" && !req.attachments.is_empty() {
            state
                .store
                .enqueue_steer_with_attachments(&task.id, "", "workflow", &req.attachments)
                .await
                .ok();
        }
        let launched = state
            .supervisor
            .spawn_loop_with_attachments(
                state.clone(),
                &task.id,
                Some(req.goal.clone()),
                req.attachments.clone(),
            )
            .await
            .map_err(app_err_from_rpc)?;
        started = launched || state.supervisor.is_turn_in_flight(&task.id).await;
    } else if !req.attachments.is_empty() {
        state
            .store
            .enqueue_steer_with_attachments(&task.id, "", "launch", &req.attachments)
            .await
            .ok();
    }
    Ok(json!({
        "taskId": task.id, "mode": mode, "status": if req.auto_start { "running" } else { task.status.as_str() },
        "reused": reused, "started": started, "threadId": task.thread_id,
        "verifyCommands": req.verify_commands,
        "graphVersion": if mode == "workflow" { 1 } else { state.store.get_workflow_graph_version(&task.id).await },
        "sourceTemplateId": src_tpl_id, "sourceTemplateVersion": src_tpl_ver,
        "preflight": launch_preflight,
    }))
}
