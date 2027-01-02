use super::phase_text_for_task;
use crate::AppState;
use crate::store::MissionSnapshot;
use crate::types::*;
use serde_json::{Value, json};

pub async fn build_mission(
    state: &AppState,
    task_id: &str,
    include_gates: bool,
) -> RpcResult<Value> {
    let snap = state
        .store
        .get_mission_snapshot(task_id)
        .await?
        .ok_or_else(|| RpcError::not_found("task not found"))?;
    let in_flight = state.supervisor.is_turn_in_flight(task_id).await;
    let is_git_repo =
        crate::gitops::is_git_repo(std::path::Path::new(&snap.task.effective_cwd)).await;
    Ok(build_mission_from_snapshot(
        snap,
        in_flight,
        is_git_repo,
        include_gates,
        now_ms(),
    ))
}

pub(crate) fn build_mission_from_snapshot(
    snap: MissionSnapshot,
    in_flight: bool,
    is_git_repo: bool,
    include_gates: bool,
    ts: i64,
) -> Value {
    let task = snap.task;
    let hyps = snap.hypotheses;
    let decs = snap.decisions;
    let wus = snap.work_units;
    let vers = snap.verifications;
    let mut runs = snap.runs;
    let open_gates_arr: Vec<Value> = if include_gates {
        snap.open_gates
            .iter()
            .map(|g| serde_json::to_value(g).unwrap_or(Value::Null))
            .collect()
    } else {
        Vec::new()
    };
    let child_open_gates = if include_gates {
        snap.child_open_gates
    } else {
        Vec::new()
    };

    let vers_json: Vec<Value> = vers.iter().map(|v| {
        json!({
            "id": v.id, "taskId": v.task_id, "runId": v.run_id, "attempt": v.attempt, "status": v.status,
            "commands": v.commands, "treeHash": v.tree_hash, "baselineTreeHash": v.baseline_tree_hash,
            "protectedViolations": v.protected_violations, "logDigest": v.log_digest,
            "logArtifactId": v.log_artifact_id, "createdAt": v.created_at,
            "verification": {
                "status": v.status, "treeHash": v.tree_hash,
                "summary": v.log_digest.get("summary").and_then(Value::as_str).unwrap_or(""),
                "protectedViolations": v.protected_violations,
            }
        })
    }).collect();

    if let Some(first) = runs.first_mut()
        && let Some(v0) = vers.first()
    {
        first.verification = Some(json!({ "status": v0.status, "treeHash": v0.tree_hash }));
    }

    let runs_json: Vec<Value> = runs
        .iter()
        .map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
        .collect();
    let plan: Vec<Value> = wus
        .iter()
        .rev()
        .map(|w| json!({ "id": w.id, "title": w.title, "status": w.status }))
        .collect();
    let queued_count = snap.queued_steer_count;
    let checkpoints = snap.checkpoints;

    let run_tokens_sum: i64 = runs.iter().map(|r| r.tokens.max(0)).sum();
    let total_tokens = snap.total_tokens.max(run_tokens_sum);
    let cost_known = snap.cost_known || task.spent_usd > 0.0;

    json!({
        "task": task,
        "mode": task.mode,
        "phaseText": phase_text_for_task(&task.status, task.plan_phase.as_deref()),
        "isGitRepo": is_git_repo,
        "checkpoints": checkpoints,
        "openGates": open_gates_arr,
        "childOpenGates": child_open_gates,
        "hypotheses": hyps,
        "decisions": decs,
        "workUnits": wus,
        "verifications": vers_json,
        "plan": plan,
        "runs": runs_json,
        "recentRuns": runs_json,
        "activeRunId": task.active_run_id,
        "budget": {
            "budgetUsd": task.budget_usd,
            "spentUsd": task.spent_usd,
            "attempt": task.attempt,
            "maxAttempts": task.max_attempts,
            "totalTokens": total_tokens,
            "costKnown": cost_known,
            "contextUsed": snap.context_used,
            "contextSize": snap.context_size,
        },
        "bindings": task.thread_id.as_ref().map(|th| json!([{ "threadId": th, "driverKind": task.driver_kind }])).unwrap_or_else(|| json!([])),
        "steerQueue": { "queuedCount": queued_count, "turnInFlight": in_flight },
        "workflowNodes": snap.workflow_nodes,
        "mobileRuns": snap.mobile_runs,
        "ts": ts,
    })
}

pub async fn build_workflow_graph(state: &AppState, task_id: &str) -> RpcResult<Value> {
    let snap = state
        .store
        .get_workflow_graph_snapshot(task_id)
        .await?
        .ok_or_else(|| RpcError::not_found("task not found"))?;
    let task = snap.task;
    let gv = snap.graph_version;
    if task.mode != "workflow" {
        let resp = workstation_protocol::GetGraphResp {
            task_id: task_id.to_string(),
            mode: task.mode,
            supported: false,
            graph_version: gv,
            max_parallel: 0,
            name: String::new(),
            verify_commands: vec![],
            cwd: String::new(),
            has_parent_mobile: false,
            spec: None,
            layout: json!({}),
            source_template_id: None,
            source_template_version: None,
            layers: vec![],
            nodes: vec![],
        };
        return serde_json::to_value(resp)
            .map_err(|e| RpcError::internal(format!("getGraph 序列化失败: {}", e)));
    }
    let spec_val = snap.workflow_spec.unwrap_or_else(|| {
        serde_json::to_value(crate::workflow::builtin_workflow_with_verify(
            &task.objective,
            None,
            &task.verify_commands,
        ))
        .unwrap_or(Value::Null)
    });
    let mut spec: crate::workflow::WorkflowSpec = serde_json::from_value(spec_val)
        .map_err(|e| RpcError::internal(format!("workflowSpec parse failed: {}", e)))?;
    spec.graph_version = gv;
    let dto_nodes = crate::workflow::merge_workflow_nodes_dtos(
        &spec,
        &snap.runtime_nodes,
        &snap.child_runtime_map,
    );
    let has_layout_nodes = snap
        .raw_layout
        .get("nodes")
        .and_then(Value::as_object)
        .map(|m| !m.is_empty())
        .unwrap_or(false);
    let layout = if has_layout_nodes {
        crate::workflow_templates::complete_layout(Some(&snap.raw_layout), &spec)
    } else {
        crate::workflow_templates::complete_layout(None, &spec)
    };
    let layers = crate::workflow::topo_layers(&spec);
    let max_parallel = spec.max_parallel.unwrap_or(3);
    let name = spec.name.clone().unwrap_or_default();
    let resp = workstation_protocol::GetGraphResp {
        task_id: task_id.to_string(),
        mode: task.mode,
        supported: true,
        graph_version: gv,
        max_parallel,
        name,
        verify_commands: task.verify_commands,
        cwd: task.effective_cwd,
        has_parent_mobile: snap.has_parent_mobile,
        spec: Some(spec),
        layout,
        source_template_id: snap.source_template_id,
        source_template_version: snap.source_template_version,
        layers,
        nodes: dto_nodes,
    };
    serde_json::to_value(resp)
        .map_err(|e| RpcError::internal(format!("getGraph 序列化失败: {}", e)))
}
