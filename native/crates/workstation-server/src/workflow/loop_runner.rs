use super::executor::WORKFLOW_LOOP_TICKS;
use super::gates::{GateProcessOutcome, maybe_open_budget_gate, process_resolved_gates};
use super::scheduler::{
    CompletionCheck, DrainOutcome, RunningNode, drain_and_apply_outcomes,
    handle_workflow_cancellation, schedule_ready_nodes, try_complete_workflow,
};
use super::spec_cache::{build_parent_context, initialize_workflow_run, refresh_cached_spec};
use super::{NodeOutcome, WorkflowNodeExecutor, WorkflowNodeSpec, WorkflowSpec};
use crate::AppState;
use crate::supervisor::Supervisor;
use crate::workspace::PreparedWorkspace;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::mpsc;
use workstation_application::workflow_policy::compute_parent_workflow_task_status;

const WORKFLOW_LOOP_FALLBACK_INTERVAL: Duration = Duration::from_secs(30);

pub async fn run_workflow_loop(
    sup: &Supervisor,
    state: &Arc<AppState>,
    task_id: &str,
    rt: &Arc<crate::supervisor::TaskRuntime>,
    ws_ref: &PreparedWorkspace,
    first_prompt: Option<String>,
    executor: Arc<dyn WorkflowNodeExecutor>,
) -> anyhow::Result<()> {
    let clock = sup.clock.clone();
    let base_cwd = ws_ref.effective_cwd.clone();
    let Some((task, parent_mobile, initial_spec, initial_gv)) =
        initialize_workflow_run(state, task_id, &base_cwd, first_prompt.as_deref()).await?
    else {
        return Ok(());
    };

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<NodeOutcome>();
    let mut running: HashMap<String, RunningNode> = HashMap::new();
    rt.node_cancels.lock().clear();

    let mut cached_graph_version: i64 = initial_gv;
    let mut cached_spec: WorkflowSpec = initial_spec;
    let mut cached_spec_by_id: HashMap<String, WorkflowNodeSpec> = cached_spec
        .nodes
        .iter()
        .map(|n| (n.id.clone(), n.clone()))
        .collect();
    let mut pending_outcome: Option<NodeOutcome> = None;
    let mut loop_cancel_rx = rt.cancel_tx.subscribe();

    'wf_loop: loop {
        WORKFLOW_LOOP_TICKS.fetch_add(1, Ordering::Relaxed);
        let notified = rt.wf_notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        rt.clear_pending_restart();

        if rt.flags.cancel_requested.load(Ordering::SeqCst)
            || rt.cancel_signal.load(Ordering::SeqCst)
        {
            handle_workflow_cancellation(state, task_id, rt).await;
            return Ok(());
        }

        if !refresh_cached_spec(
            state,
            task_id,
            &mut cached_graph_version,
            &mut cached_spec,
            &mut cached_spec_by_id,
        )
        .await
        {
            return Ok(());
        }
        let spec = &cached_spec;
        let spec_by_id = &cached_spec_by_id;

        // Insert DB rows for newly added spec nodes without touching existing statuses.
        let (mut rows, mut rows_dirty) = ensure_spec_node_rows(state, task_id, spec).await;

        if matches!(
            drain_and_apply_outcomes(
                state,
                task_id,
                spec,
                spec_by_id,
                rt,
                &mut running,
                &mut pending_outcome,
                &mut out_rx,
                &mut rows,
                &mut rows_dirty,
            )
            .await,
            DrainOutcome::TerminatedFailed
        ) {
            return Ok(());
        }

        match process_resolved_gates(
            state,
            task_id,
            spec,
            spec_by_id,
            rt,
            &mut rows,
            &mut rows_dirty,
        )
        .await
        {
            GateProcessOutcome::Continue => {}
            GateProcessOutcome::AbortRequested => continue 'wf_loop,
            GateProcessOutcome::TerminatedFailed => return Ok(()),
        }

        // Aggregate child spend onto parent task cost ledger.
        let child_spent = state.store.sum_child_spent(task_id).await;
        let parent_task_now = state.store.get_task(task_id).await.ok().flatten();
        if let Some(pt) = &parent_task_now
            && (pt.spent_usd - child_spent).abs() > 1e-9
        {
            state
                .store
                .patch_task(task_id, json!({ "spentUsd": child_spent }))
                .await
                .ok();
        }

        if rows_dirty {
            rows = state.store.list_workflow_nodes(task_id).await;
            rows_dirty = false;
        }
        let mut status_map: HashMap<String, (String, i64)> = rows
            .iter()
            .map(|r| {
                let id = r
                    .get("nodeId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let st = r
                    .get("status")
                    .and_then(Value::as_str)
                    .unwrap_or("pending")
                    .to_string();
                let att = r.get("attempt").and_then(Value::as_i64).unwrap_or(0);
                (id, (st, att))
            })
            .collect();

        let open_parent_gates = state
            .store
            .list_gates(Some("open".into()), Some(task_id.to_string()), 200)
            .await
            .unwrap_or_default();
        if let Some(pt) = &parent_task_now
            && let Some(next_status) =
                compute_parent_workflow_task_status(&pt.status, !open_parent_gates.is_empty())
        {
            state
                .store
                .transition_task_status(task_id, next_status, None)
                .await
                .ok();
        }

        let max_parallel = match spec.max_parallel {
            Some(mp) => mp.clamp(1, 16),
            None => state
                .store
                .meta_get("workflow.maxParallel")
                .await
                .and_then(|s| s.trim().trim_matches('"').parse::<usize>().ok())
                .unwrap_or(3)
                .clamp(1, 16),
        };
        let (budget_exceeded, mut created_open_gate) = maybe_open_budget_gate(
            state,
            task_id,
            parent_task_now.as_ref(),
            child_spent,
            &open_parent_gates,
        )
        .await;

        // Peek queued directives WITHOUT consuming them in DB. Only mark consumed once an agent node
        // is actually spawned with the directive text/attachments embedded in its prompt.
        let queued_steer = state.store.peek_queued_steer_items(task_id, 20).await;
        let mut directives_lines: Vec<String> = Vec::new();
        let mut queued_attachments: Vec<crate::types::PromptAttachment> = Vec::new();
        let mut queued_steer_ids: Vec<String> = Vec::new();
        for item in &queued_steer {
            let has_text = !item.text.trim().is_empty();
            let has_atts = !item.attachments.is_empty();
            if has_text || has_atts {
                if has_text {
                    directives_lines.push(item.text.trim().to_string());
                }
                if has_atts {
                    queued_attachments.extend(item.attachments.clone());
                }
                queued_steer_ids.push(item.id.clone());
            }
        }
        let directives_md = directives_lines.join("\n\n");
        let mut delivered_steer_ids: Vec<String> = Vec::new();

        let pctx = build_parent_context(
            parent_task_now.as_ref(),
            &parent_mobile,
            &task.objective,
            &base_cwd,
        );

        if !budget_exceeded {
            created_open_gate |= schedule_ready_nodes(
                state,
                task_id,
                spec,
                rt,
                &executor,
                &out_tx,
                &base_cwd,
                &pctx,
                max_parallel,
                &rows,
                &mut rows_dirty,
                &mut status_map,
                &mut running,
                &directives_md,
                &queued_attachments,
                &queued_steer_ids,
                &mut delivered_steer_ids,
            )
            .await;
        }

        if !delivered_steer_ids.is_empty() {
            state
                .store
                .consume_steer_ids(&delivered_steer_ids)
                .await
                .ok();
        }

        if rows_dirty {
            rows = state.store.list_workflow_nodes(task_id).await;
        }
        let has_open_now = !open_parent_gates.is_empty() || created_open_gate;
        match try_complete_workflow(
            state,
            task_id,
            spec,
            &rows,
            running.len(),
            has_open_now,
            cached_graph_version,
            rt,
        )
        .await
        {
            CompletionCheck::Completed => return Ok(()),
            CompletionCheck::NeedsReloop => continue 'wf_loop,
            CompletionCheck::InProgress => {}
        }

        tokio::select! {
            maybe_out = out_rx.recv() => {
                if let Some(out) = maybe_out {
                    pending_outcome = Some(out);
                }
            }
            _ = &mut notified => {}
            _ = crate::wait_for_true(&mut loop_cancel_rx) => {}
            _ = clock.sleep(WORKFLOW_LOOP_FALLBACK_INTERVAL) => {}
        }
    }
}

pub(super) async fn ensure_spec_node_rows(
    state: &Arc<AppState>,
    task_id: &str,
    spec: &WorkflowSpec,
) -> (Vec<Value>, bool) {
    let rows = state.store.list_workflow_nodes(task_id).await;
    let mut dirty = false;
    for n in &spec.nodes {
        if !rows
            .iter()
            .any(|r| r.get("nodeId").and_then(Value::as_str) == Some(n.id.as_str()))
        {
            state
                .store
                .upsert_workflow_node(
                    task_id,
                    &n.id,
                    &n.title,
                    &n.kind,
                    "pending",
                    None,
                    "",
                    Some(0),
                )
                .await
                .ok();
            dirty = true;
        }
    }
    (rows, dirty)
}
