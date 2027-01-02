mod pump;
mod turn_phase;
mod verify_phase;
mod workspace_phase;

use super::helpers::tracing_eprintln;
use super::{LoopGuard, Supervisor, TaskRuntime};
use crate::AppState;
use crate::types::*;
use crate::workspace;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use turn_phase::{TurnContext, TurnStepOutcome};
use verify_phase::VerifyStepOutcome;
use workstation_domain::TaskStatus;

impl Supervisor {
    pub(crate) async fn spawn_loop(
        self: &Arc<Self>,
        state: Arc<AppState>,
        task_id: &str,
        first_prompt: Option<String>,
    ) -> RpcResult<bool> {
        self.spawn_loop_with_attachments(state, task_id, first_prompt, Vec::new())
            .await
    }

    pub async fn spawn_loop_with_attachments(
        self: &Arc<Self>,
        state: Arc<AppState>,
        task_id: &str,
        first_prompt: Option<String>,
        first_attachments: Vec<PromptAttachment>,
    ) -> RpcResult<bool> {
        let rt = self.get_or_create_rt(task_id).await;
        {
            let mut lc = rt.loop_lifecycle.lock();
            if lc.running || rt.flags.loop_running.load(Ordering::SeqCst) {
                return Ok(false);
            }
            lc.running = true;
            lc.pending_restart = None;
            rt.flags.loop_running.store(true, Ordering::SeqCst);
        }
        self.spawn_loop_task(state, task_id, rt, first_prompt, first_attachments);
        Ok(true)
    }

    /// Ensures a task loop will process newly persisted work without losing
    /// reactivations during the window where an exiting loop has already left
    /// its inner loop (e.g. after persisting `done`/`failed`) but has not yet
    /// released `loop_running`.
    pub(crate) async fn ensure_loop_running(
        self: &Arc<Self>,
        state: Arc<AppState>,
        task_id: &str,
        first_prompt: Option<String>,
    ) -> RpcResult<bool> {
        let rt = self.get_or_create_rt(task_id).await;
        let spawn_prompt = {
            let mut lc = rt.loop_lifecycle.lock();
            if lc.running || rt.flags.loop_running.load(Ordering::SeqCst) {
                let (prev_prompt, prev_atts) =
                    lc.pending_restart.take().unwrap_or((None, Vec::new()));
                let merged_prompt = first_prompt.or(prev_prompt);
                lc.pending_restart = Some((merged_prompt, prev_atts));
                None
            } else {
                lc.running = true;
                lc.pending_restart = None;
                rt.flags.loop_running.store(true, Ordering::SeqCst);
                Some((first_prompt, Vec::new()))
            }
        };
        rt.wf_notify.notify_waiters();
        if let Some((prompt, atts)) = spawn_prompt {
            self.spawn_loop_task(state, task_id, rt, prompt, atts);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn spawn_loop_task(
        self: &Arc<Self>,
        state: Arc<AppState>,
        task_id: &str,
        rt: Arc<TaskRuntime>,
        first_prompt: Option<String>,
        first_attachments: Vec<PromptAttachment>,
    ) {
        rt.flags.cancel_requested.store(false, Ordering::SeqCst);
        rt.set_cancel(false);
        rt.flags.interrupt_requested.store(false, Ordering::SeqCst);
        rt.flags.pause_requested.store(false, Ordering::SeqCst);
        rt.flags.rewind_requested.store(false, Ordering::SeqCst);
        let s = self.clone();
        let tid = task_id.to_string();
        let rt_c = rt.clone();
        tokio::spawn(async move {
            let mut guard = LoopGuard {
                rt: rt.clone(),
                disarmed: false,
            };
            let mut next_prompt = first_prompt;
            let mut next_attachments = first_attachments;
            loop {
                if let Err(e) = s
                    .run_loop(
                        state.clone(),
                        tid.clone(),
                        rt_c.clone(),
                        next_prompt,
                        next_attachments,
                    )
                    .await
                {
                    let msg = e.to_string();
                    tracing_eprintln(&format!("task loop error: {}", msg));
                    if let Ok(Some(cur)) = state.store.get_task(&tid).await
                        && !matches!(cur.status.as_str(), "done" | "cancelled" | "paused")
                    {
                        state
                            .store
                            .transition_task_status_with_patch(
                                &tid,
                                TaskStatus::Failed,
                                json!({ "activeRunId": Value::Null }),
                                None,
                            )
                            .await
                            .ok();
                        state
                            .store
                            .record_task_event(&tid, None, "task_failed", json!({ "error": msg }))
                            .await;
                        state.hub.publish_push(
                            "overview",
                            json!({ "reason": "task_failed", "taskId": tid }),
                        );
                    }
                    let ws_opt = {
                        let mut g = rt_c.workspace.lock();
                        g.take()
                    };
                    if let Some(ws) = ws_opt {
                        workspace::release_workspace(&state.store, &ws, &tid, false).await;
                    }
                }

                let pending = {
                    let mut lc = rt_c.loop_lifecycle.lock();
                    if let Some(prompt_opt) = lc.pending_restart.take() {
                        Some(prompt_opt)
                    } else {
                        lc.running = false;
                        rt_c.flags.loop_running.store(false, Ordering::SeqCst);
                        guard.disarmed = true;
                        None
                    }
                };
                match pending {
                    Some((prompt_opt, atts)) => {
                        rt_c.flags.cancel_requested.store(false, Ordering::SeqCst);
                        rt_c.set_cancel(false);
                        rt_c.flags
                            .interrupt_requested
                            .store(false, Ordering::SeqCst);
                        rt_c.flags.pause_requested.store(false, Ordering::SeqCst);
                        rt_c.flags.rewind_requested.store(false, Ordering::SeqCst);
                        next_prompt = prompt_opt;
                        next_attachments = atts;
                    }
                    None => {
                        rt_c.status_tx.send_modify(|_| {});
                        break;
                    }
                }
            }
        });
    }

    async fn run_loop(
        &self,
        state: Arc<AppState>,
        task_id: String,
        rt: Arc<TaskRuntime>,
        first_prompt: Option<String>,
        first_attachments: Vec<PromptAttachment>,
    ) -> anyhow::Result<()> {
        let mut task = self.store_task(&state.store, &task_id).await?;
        let Some(ws_ref) = self
            .acquire_workspace(&state, &task_id, &rt, &mut task)
            .await?
        else {
            return Ok(());
        };

        // Lease renewal heartbeat while loop active
        let hb_stop = self.spawn_lease_heartbeat(&state, &task_id, &ws_ref);

        if task.mode == "workflow" {
            let wf_res = crate::workflow::run_workflow_loop(
                self,
                &state,
                &task_id,
                &rt,
                &ws_ref,
                first_prompt,
                state.clone(),
            )
            .await;
            hb_stop.store(true, Ordering::SeqCst);
            let final_st = state
                .store
                .get_task(&task_id)
                .await
                .ok()
                .flatten()
                .map(|t| t.status)
                .unwrap_or_default();
            if matches!(final_st.as_str(), "done" | "cancelled" | "failed")
                && !rt.has_pending_restart()
            {
                workspace::release_workspace(&state.store, &ws_ref, &task_id, final_st == "done")
                    .await;
                *rt.workspace.lock() = None;
            }
            return wf_res;
        }

        self.seed_initial_work_units(&state, &task_id).await;
        let mut ctx = TurnContext::from_task(&task, first_prompt, first_attachments);

        'outer: loop {
            if rt.flags.cancel_requested.load(Ordering::SeqCst) {
                state
                    .store
                    .transition_task_status(&task_id, TaskStatus::Cancelled, Some("task_cancelled"))
                    .await
                    .ok();
                break 'outer;
            }
            if rt.flags.rewind_requested.load(Ordering::SeqCst)
                || rt.flags.pause_requested.load(Ordering::SeqCst)
            {
                break 'outer;
            }

            'turn: loop {
                let completed_turn = match self
                    .execute_turn_step(&state, &task, &rt, &ws_ref, &mut ctx)
                    .await?
                {
                    TurnStepOutcome::ContinueTurn => continue 'turn,
                    TurnStepOutcome::ExitLoop => break 'outer,
                    TurnStepOutcome::ExitCancelled => {
                        hb_stop.store(true, Ordering::SeqCst);
                        return Ok(());
                    }
                    TurnStepOutcome::ReadyToVerify(turn) => *turn,
                };

                match self
                    .execute_verify_step(&state, &task, &rt, &ws_ref, &mut ctx, completed_turn)
                    .await?
                {
                    VerifyStepOutcome::ContinueRepair => break 'turn,
                    VerifyStepOutcome::ExitLoop | VerifyStepOutcome::ExitCancelled => {
                        hb_stop.store(true, Ordering::SeqCst);
                        return Ok(());
                    }
                }
            }
        }

        // Loop paused for human gate (stagnated / budget / pool_exhausted) or session idle:
        // keep workspace & slot binding in rt.workspace so resume continues on the same files.
        hb_stop.store(true, Ordering::SeqCst);
        Ok(())
    }

    pub(super) async fn cancel_task_open_gates(&self, state: &Arc<AppState>, task_id: &str) {
        let open = state
            .store
            .list_gates(Some("open".into()), Some(task_id.to_string()), 200)
            .await
            .unwrap_or_default();
        for g in open {
            if let Ok(Some(cg)) = state.store.cancel_gate_from_driver(&g.id).await {
                self.notify_gate_resolved(cg);
            }
        }
    }
}

struct PumpResult {
    outcome: PumpOutcome,
    last_text: String,
    tokens: i64,
    input_tokens: i64,
    output_tokens: i64,
    reasoning_tokens: i64,
    cache_read_tokens: i64,
    cache_write_tokens: i64,
    cost_usd: f64,
    cost_known: bool,
    context_used: Option<i64>,
    context_size: Option<i64>,
}

enum PumpOutcome {
    Settled {
        status: String,
        error: Option<String>,
    },
    DriverDied {
        reason: String,
    },
    Cancelled,
    Interrupted,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::{AgentEvent, DriverCmd, DriverHandle};
    use crate::supervisor::AgentDriverRegistry;
    use crate::supervisor::clock::test_support::FakeClock;
    use crate::supervisor::test_support::{
        FakeAgentDriver, create_test_task, make_test_state_with,
    };
    use std::sync::atomic::AtomicUsize;
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn run_loop_retries_after_prompt_error_and_settles() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let prompt_calls = Arc::new(AtomicUsize::new(0));
        let prompt_calls_c = prompt_calls.clone();
        let fake = Arc::new(FakeAgentDriver::new(
            "omp-rpc",
            move |_spec, mut cmd_rx, ev_tx| {
                let calls = prompt_calls_c.clone();
                tokio::spawn(async move {
                    while let Some(cmd) = cmd_rx.recv().await {
                        match cmd {
                            DriverCmd::Prompt { reply, .. } => {
                                let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                                if n == 1 {
                                    let _ = reply.send(Err(RpcError::internal("transient error")));
                                    break;
                                } else {
                                    let _ = reply.send(Ok(json!({ "ok": true })));
                                    let _ = ev_tx.send(AgentEvent::AssistantMessage {
                                        text: "done".into(),
                                        tokens: 10,
                                        cost_usd: 0.01,
                                    });
                                    let _ = ev_tx.send(AgentEvent::TurnSettled {
                                        status: "completed".into(),
                                        error: None,
                                        prompt_id: None,
                                    });
                                }
                            }
                            DriverCmd::Close => break,
                            _ => {}
                        }
                    }
                });
            },
        ));

        let registry = Arc::new(AgentDriverRegistry::new(fake.clone()));
        let clock = Arc::new(FakeClock::instant_sleep(1_000));
        let supervisor = Arc::new(Supervisor::with_registry_and_clock(
            dir.path().to_path_buf(),
            None,
            registry,
            clock.clone(),
        ));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "session", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        supervisor
            .run_loop(
                state.clone(),
                task.id.clone(),
                rt,
                Some("hello".into()),
                Vec::new(),
            )
            .await
            .unwrap();

        assert_eq!(prompt_calls.load(Ordering::SeqCst), 2);
        assert_eq!(fake.spawn_count.load(Ordering::SeqCst), 2);
        let updated = state.store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(updated.status, "ready");
        assert!(
            clock
                .recorded_sleeps()
                .contains(&std::time::Duration::from_millis(1000))
        );
    }

    #[tokio::test]
    async fn run_loop_cancels_mid_turn_and_persists_cancelled_status() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
        let started_slot = Arc::new(parking_lot::Mutex::new(Some(started_tx)));
        let started_slot_c = started_slot.clone();

        let fake = Arc::new(FakeAgentDriver::new(
            "omp-rpc",
            move |_spec, mut cmd_rx, _ev_tx| {
                let slot = started_slot_c.clone();
                tokio::spawn(async move {
                    while let Some(cmd) = cmd_rx.recv().await {
                        match cmd {
                            DriverCmd::Prompt { reply, .. } => {
                                let _ = reply.send(Ok(json!({ "ok": true })));
                                if let Some(tx) = slot.lock().take() {
                                    let _ = tx.send(());
                                }
                            }
                            DriverCmd::Interrupt { reply } => {
                                let _ = reply.send(Ok(()));
                            }
                            DriverCmd::Close => break,
                            _ => {}
                        }
                    }
                });
            },
        ));

        let registry = Arc::new(AgentDriverRegistry::new(fake));
        let clock = Arc::new(FakeClock::instant_sleep(1_000));
        let supervisor = Arc::new(Supervisor::with_registry_and_clock(
            dir.path().to_path_buf(),
            None,
            registry,
            clock,
        ));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "session", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        let sup_c = supervisor.clone();
        let st_c = state.clone();
        let tid_c = task.id.clone();
        let rt_c = rt.clone();
        let loop_handle = tokio::spawn(async move {
            sup_c
                .run_loop(st_c, tid_c, rt_c, Some("long turn".into()), Vec::new())
                .await
        });

        started_rx.await.unwrap();
        rt.flags.cancel_requested.store(true, Ordering::SeqCst);

        loop_handle.await.unwrap().unwrap();
        let updated = state.store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(updated.status, "cancelled");
    }

    #[tokio::test]
    async fn pump_turn_interrupt_timeout_returns_interrupted_fast() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let clock = Arc::new(FakeClock::auto_advance(1_000));
        let supervisor =
            Arc::new(Supervisor::new(dir.path().to_path_buf(), None).with_clock(clock.clone()));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;
        rt.flags.pause_requested.store(true, Ordering::SeqCst);

        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
        let (_ev_tx, ev_rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                if let DriverCmd::Interrupt { reply } = cmd {
                    let _ = reply.send(Ok(()));
                }
            }
        });

        let mut handle = DriverHandle {
            tx: cmd_tx,
            events: ev_rx,
            pgid: 0,
            thread_id: "t1".into(),
            driver_kind: "omp-rpc".into(),
            closing: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };

        let res = supervisor
            .pump_turn(&state, &task.id, "run_1", &mut handle, &rt)
            .await;
        assert!(matches!(res.outcome, PumpOutcome::Interrupted));
        assert!(!clock.recorded_sleeps().is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ensure_loop_running_restarts_workflow_across_rapid_done_to_mutate_windows() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "workflow", &ws_dir, "omp-rpc").await;
        supervisor.authorize_local_task(&task.id);

        let initial_spec = json!({
            "name": "rapid-reactivate",
            "nodes": [
                { "id": "n0", "title": "N0", "kind": "command", "command": "echo n0 >> run.log" }
            ]
        });
        state
            .store
            .set_task_workflow_spec(&task.id, &initial_spec.to_string())
            .await
            .unwrap();
        supervisor
            .ensure_loop_running(state.clone(), &task.id, None)
            .await
            .unwrap();

        let wait_done = |st: Arc<AppState>, tid: String, target_node: String| async move {
            let dl = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
            loop {
                let t_done = st
                    .store
                    .get_task(&tid)
                    .await
                    .unwrap()
                    .map(|t| t.status == "done")
                    .unwrap_or(false);
                let n_done = st
                    .store
                    .list_workflow_nodes(&tid)
                    .await
                    .iter()
                    .find(|n| n.get("nodeId").and_then(Value::as_str) == Some(target_node.as_str()))
                    .and_then(|n| n.get("status").and_then(Value::as_str))
                    == Some("done");
                if t_done && n_done {
                    return;
                }
                assert!(
                    tokio::time::Instant::now() < dl,
                    "timed out waiting for node {target_node} and task {tid} to reach done"
                );
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        };

        wait_done(state.clone(), task.id.clone(), "n0".into()).await;

        // Immediately append 12 nodes back-to-back as soon as `done` is visible in SQLite,
        // exercising the exact window where the prior loop has persisted `done` but may not
        // yet have finished workspace cleanup and released `loop_running`.
        for i in 1..=12 {
            let prev = format!("n{}", i - 1);
            let nid = format!("n{}", i);
            let op: crate::workflow_edit::GraphOp = serde_json::from_value(json!({
                "op": "addNode",
                "node": {
                    "id": nid,
                    "title": format!("N{}", i),
                    "kind": "command",
                    "command": format!("echo {} >> run.log", nid)
                },
                "insertAfter": [prev]
            }))
            .unwrap();
            let res = supervisor
                .mutate_workflow_request(
                    &state,
                    workstation_protocol::WorkflowMutateRequest {
                        task_id: task.id.clone(),
                        ops: vec![op],
                        expected_graph_version: None,
                        idempotency_key: None,
                        actor: Some("test".to_string()),
                        reason: Some("rapid append".to_string()),
                    },
                )
                .await
                .unwrap();
            assert_eq!(res["parentShouldRun"], true);
            wait_done(state.clone(), task.id.clone(), nid).await;
        }

        let log = std::fs::read_to_string(ws_dir.join("run.log")).unwrap();
        let lines: Vec<&str> = log.lines().collect();
        assert_eq!(lines.len(), 13, "each node n0..=n12 must run exactly once");
        for (i, line) in lines.iter().enumerate() {
            assert_eq!(*line, format!("n{}", i));
        }
    }

    #[tokio::test]
    async fn cancel_task_clears_pending_restart_flag() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "workflow", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        {
            let mut lc = rt.loop_lifecycle.lock();
            lc.running = true;
            rt.flags.loop_running.store(true, Ordering::SeqCst);
        }

        let spawned = supervisor
            .ensure_loop_running(state.clone(), &task.id, None)
            .await
            .unwrap();
        assert!(!spawned, "must queue pending restart while loop is active");
        assert!(rt.has_pending_restart());

        supervisor.cancel_task(&state, &task.id).await.unwrap();
        assert!(
            !rt.has_pending_restart(),
            "cancel_task must clear pending_restart to prevent spurious relaunch"
        );
    }

    #[tokio::test]
    async fn run_loop_queues_and_times_out_when_workspace_lease_busy() {
        use crate::supervisor::test_support::make_supervisor_with_driver_and_clock;

        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let fake = Arc::new(FakeAgentDriver::new("omp-rpc", |_spec, _cmd_rx, _ev_tx| {}));
        let clock = Arc::new(FakeClock::auto_advance(1_000));
        let supervisor = make_supervisor_with_driver_and_clock(dir.path(), fake, clock.clone());
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;

        let holder = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let waiter = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;

        // Hold the in-place workspace lease with `holder`.
        let _prepared = workspace::prepare_workspace(&state.store, &holder, dir.path())
            .await
            .unwrap();

        let rt = supervisor.get_or_create_rt(&waiter.id).await;
        let err = supervisor
            .run_loop(state.clone(), waiter.id.clone(), rt, None, Vec::new())
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("workspace lease wait timed out"),
            "unexpected error: {}",
            err
        );

        let updated = state.store.get_task(&waiter.id).await.unwrap().unwrap();
        assert_eq!(updated.status, "queued_lease");
        let events = state.store.recent_events(&waiter.id, 50).await;
        assert!(
            events.iter().any(|e| e.kind == "workspace_lease_queued"),
            "expected workspace_lease_queued event"
        );
        assert!(clock.recorded_sleeps().len() >= 600);
    }

    #[tokio::test]
    async fn run_loop_applies_steer_and_interrupt_precedence() {
        use crate::supervisor::test_support::make_supervisor_with_driver_and_clock;

        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let captured_prompts = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let captured_c = captured_prompts.clone();
        let fake = Arc::new(FakeAgentDriver::new(
            "omp-rpc",
            move |_spec, mut cmd_rx, ev_tx| {
                let cap = captured_c.clone();
                tokio::spawn(async move {
                    while let Some(cmd) = cmd_rx.recv().await {
                        match cmd {
                            DriverCmd::Prompt { text, reply, .. } => {
                                cap.lock().push(text);
                                let _ = reply.send(Ok(json!({ "ok": true })));
                                let _ = ev_tx.send(AgentEvent::TurnSettled {
                                    status: "completed".into(),
                                    error: None,
                                    prompt_id: None,
                                });
                            }
                            DriverCmd::Close => break,
                            _ => {}
                        }
                    }
                });
            },
        ));

        let clock = Arc::new(FakeClock::instant_sleep(1_000));
        let supervisor = make_supervisor_with_driver_and_clock(dir.path(), fake, clock);
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "session", &ws_dir, "omp-rpc").await;

        state
            .store
            .enqueue_steer(&task.id, "normal follow-up guidance", "user")
            .await
            .unwrap();
        state
            .store
            .enqueue_steer(&task.id, "__INTERRUPT__urgent redirect", "user")
            .await
            .unwrap();

        let rt = supervisor.get_or_create_rt(&task.id).await;
        supervisor
            .run_loop(
                state.clone(),
                task.id.clone(),
                rt.clone(),
                Some("initial".into()),
                Vec::new(),
            )
            .await
            .unwrap();

        // Second run with only a normal steer queued verifies normal steer delivery.
        state
            .store
            .enqueue_steer(&task.id, "only normal follow-up", "user")
            .await
            .unwrap();
        supervisor
            .run_loop(
                state.clone(),
                task.id.clone(),
                rt,
                Some("second".into()),
                Vec::new(),
            )
            .await
            .unwrap();

        let prompts = captured_prompts.lock().clone();
        assert_eq!(prompts.len(), 2);
        assert!(
            prompts[0].contains("urgent redirect"),
            "interrupt steer should be delivered: {}",
            prompts[0]
        );
        assert!(
            !prompts[0].contains("normal follow-up guidance"),
            "interrupt steer should supersede normal steers: {}",
            prompts[0]
        );
        assert!(
            prompts[1].contains("only normal follow-up"),
            "normal steer should be delivered when no interrupt is queued: {}",
            prompts[1]
        );
    }

    #[tokio::test]
    async fn run_loop_opens_budget_gate_when_max_attempts_reached() {
        use crate::supervisor::test_support::{
            create_test_task_with, make_supervisor_with_driver_and_clock,
        };

        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let fake = Arc::new(FakeAgentDriver::new("omp-rpc", |_spec, _cmd_rx, _ev_tx| {}));
        let clock = Arc::new(FakeClock::instant_sleep(1_000));
        let supervisor = make_supervisor_with_driver_and_clock(dir.path(), fake.clone(), clock);
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task_with(
            &state,
            json!({
                "mode": "task",
                "cwd": ws_dir.to_string_lossy(),
                "driverKind": "omp-rpc",
                "maxAttempts": 2
            }),
        )
        .await;
        state
            .store
            .patch_task(&task.id, json!({ "attempt": 2 }))
            .await
            .unwrap();

        let rt = supervisor.get_or_create_rt(&task.id).await;
        supervisor
            .run_loop(state.clone(), task.id.clone(), rt, None, Vec::new())
            .await
            .unwrap();

        assert_eq!(
            fake.spawn_count.load(Ordering::SeqCst),
            0,
            "driver must not spawn once attempt budget is exhausted"
        );
        let updated = state.store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(updated.status, "budget_exhausted");
        let gates = state
            .store
            .list_gates(Some("open".into()), Some(task.id.clone()), 10)
            .await
            .unwrap();
        assert!(gates.iter().any(|g| g.kind == "budget"));
    }

    #[tokio::test]
    async fn run_loop_recovers_from_driver_crash_and_retries() {
        use crate::supervisor::test_support::make_supervisor_with_driver_and_clock;

        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let attempt_num = Arc::new(AtomicUsize::new(0));
        let attempt_c = attempt_num.clone();
        let fake = Arc::new(FakeAgentDriver::new(
            "omp-rpc",
            move |_spec, mut cmd_rx, ev_tx| {
                let n = attempt_c.fetch_add(1, Ordering::SeqCst) + 1;
                tokio::spawn(async move {
                    while let Some(cmd) = cmd_rx.recv().await {
                        match cmd {
                            DriverCmd::Prompt { reply, .. } => {
                                let _ = reply.send(Ok(json!({ "ok": true })));
                                if n == 1 {
                                    let _ = ev_tx.send(AgentEvent::Exited {
                                        code: 137,
                                        stderr_tail: "killed".into(),
                                    });
                                    break;
                                } else {
                                    let _ = ev_tx.send(AgentEvent::TurnSettled {
                                        status: "completed".into(),
                                        error: None,
                                        prompt_id: None,
                                    });
                                }
                            }
                            DriverCmd::Close => break,
                            _ => {}
                        }
                    }
                });
            },
        ));

        let clock = Arc::new(FakeClock::instant_sleep(1_000));
        let supervisor = make_supervisor_with_driver_and_clock(dir.path(), fake.clone(), clock);
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "session", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;

        supervisor
            .run_loop(
                state.clone(),
                task.id.clone(),
                rt,
                Some("recover".into()),
                Vec::new(),
            )
            .await
            .unwrap();

        assert_eq!(fake.spawn_count.load(Ordering::SeqCst), 2);
        let updated = state.store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(updated.status, "ready");
        let runs = state.store.recent_runs(&task.id, 10).await.unwrap();
        assert!(runs.iter().any(|r| r.failure_sig == "driver_exited"));
    }

    #[tokio::test]
    async fn run_loop_handles_pause_and_rewind_flags_cleanly() {
        use crate::supervisor::test_support::make_supervisor_with_driver_and_clock;

        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let fake = Arc::new(FakeAgentDriver::new(
            "omp-rpc",
            move |_spec, mut cmd_rx, ev_tx| {
                tokio::spawn(async move {
                    while let Some(cmd) = cmd_rx.recv().await {
                        match cmd {
                            DriverCmd::Prompt { reply, .. } => {
                                let _ = reply.send(Ok(json!({ "ok": true })));
                                let _ = ev_tx.send(AgentEvent::TurnSettled {
                                    status: "completed".into(),
                                    error: None,
                                    prompt_id: None,
                                });
                            }
                            DriverCmd::Close => break,
                            _ => {}
                        }
                    }
                });
            },
        ));
        let clock = Arc::new(FakeClock::instant_sleep(1_000));
        let supervisor = make_supervisor_with_driver_and_clock(dir.path(), fake, clock);
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;

        // 1. Pause requested before workspace acquisition exits cleanly with paused status.
        let t_pause = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt_pause = supervisor.get_or_create_rt(&t_pause.id).await;
        rt_pause.flags.pause_requested.store(true, Ordering::SeqCst);
        supervisor
            .run_loop(
                state.clone(),
                t_pause.id.clone(),
                rt_pause.clone(),
                None,
                Vec::new(),
            )
            .await
            .unwrap();
        assert_eq!(
            state
                .store
                .get_task(&t_pause.id)
                .await
                .unwrap()
                .unwrap()
                .status,
            "paused"
        );
        assert!(!rt_pause.flags.pause_requested.load(Ordering::SeqCst));

        // 2. Rewind requested after workspace acquisition exits cleanly before spawning driver.
        let t_rewind = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt_rewind = supervisor.get_or_create_rt(&t_rewind.id).await;
        rt_rewind
            .flags
            .rewind_requested
            .store(true, Ordering::SeqCst);
        supervisor
            .run_loop(
                state.clone(),
                t_rewind.id.clone(),
                rt_rewind.clone(),
                None,
                Vec::new(),
            )
            .await
            .unwrap();
        assert!(rt_rewind.workspace.lock().is_some());
    }

    #[tokio::test]
    async fn run_loop_opens_stagnation_gate_on_repeated_verification_failure() {
        use crate::supervisor::test_support::{
            create_test_task_with, make_supervisor_with_driver_and_clock,
        };

        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();
        std::fs::write(ws_dir.join("main.txt"), "unchanged\n").unwrap();

        let fake = Arc::new(FakeAgentDriver::new(
            "omp-rpc",
            move |_spec, mut cmd_rx, ev_tx| {
                tokio::spawn(async move {
                    while let Some(cmd) = cmd_rx.recv().await {
                        match cmd {
                            DriverCmd::Prompt { reply, .. } => {
                                let _ = reply.send(Ok(json!({ "ok": true })));
                                let _ = ev_tx.send(AgentEvent::TurnSettled {
                                    status: "completed".into(),
                                    error: None,
                                    prompt_id: None,
                                });
                            }
                            DriverCmd::Close => break,
                            _ => {}
                        }
                    }
                });
            },
        ));
        let clock = Arc::new(FakeClock::instant_sleep(1_000));
        let supervisor = make_supervisor_with_driver_and_clock(dir.path(), fake, clock);
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task_with(
            &state,
            json!({
                "mode": "task",
                "cwd": ws_dir.to_string_lossy(),
                "driverKind": "omp-rpc",
                "maxAttempts": 5,
                "verifyCommands": ["false"]
            }),
        )
        .await;
        supervisor.authorize_local_task(&task.id);

        let rt = supervisor.get_or_create_rt(&task.id).await;
        supervisor
            .run_loop(state.clone(), task.id.clone(), rt, None, Vec::new())
            .await
            .unwrap();

        let updated = state.store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(updated.status, "stagnated");
        let gates = state
            .store
            .list_gates(Some("open".into()), Some(task.id.clone()), 10)
            .await
            .unwrap();
        assert!(gates.iter().any(|g| g.kind == "stagnation"));
    }

    #[tokio::test]
    async fn plan_mode_blocks_writes_and_mutating_shell_then_revises_and_approves() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();
        let target_file = ws_dir.join("hello.txt");

        let prompts_seen = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let prompts_seen_c = prompts_seen.clone();
        let acp_errors = Arc::new(parking_lot::Mutex::new(Vec::<(Value, i64, String)>::new()));
        let acp_errors_c = acp_errors.clone();
        let acp_results = Arc::new(parking_lot::Mutex::new(Vec::<(Value, Value)>::new()));
        let acp_results_c = acp_results.clone();
        let ui_replies = Arc::new(parking_lot::Mutex::new(Vec::<(String, Value)>::new()));
        let ui_replies_c = ui_replies.clone();
        let target_file_c = target_file.clone();

        let fake = Arc::new(FakeAgentDriver::new(
            "omp-rpc",
            move |_spec, mut cmd_rx, ev_tx| {
                let prompts = prompts_seen_c.clone();
                let acp_errs = acp_errors_c.clone();
                let acp_res = acp_results_c.clone();
                let ui_rep = ui_replies_c.clone();
                let tf = target_file_c.clone();
                tokio::spawn(async move {
                    let mut turn = 0usize;
                    let mut turn1_replies = 0usize;
                    while let Some(cmd) = cmd_rx.recv().await {
                        match cmd {
                            DriverCmd::Prompt { text, reply, .. } => {
                                turn += 1;
                                prompts.lock().push(text);
                                let _ = reply.send(Ok(json!({ "ok": true })));
                                if turn == 1 {
                                    // 1) Attempt acp_fs_write during planning -> must be rejected with -32001.
                                    let _ = ev_tx.send(AgentEvent::UiRequest {
                                        id: "w1".into(),
                                        method: "acp_fs_write".into(),
                                        params: json!({
                                            "rawId": 101,
                                            "path": tf.to_string_lossy().to_string(),
                                            "content": "should not be written"
                                        }),
                                    });
                                    // 2) Attempt mutating shell via acp_permission -> must be rejected even under A3.
                                    let _ = ev_tx.send(AgentEvent::UiRequest {
                                        id: "p1".into(),
                                        method: "acp_permission".into(),
                                        params: json!({
                                            "rawId": 102,
                                            "acp": {
                                                "toolCall": {
                                                    "title": "Run shell command",
                                                    "rawInput": { "command": "touch evil.txt" }
                                                },
                                                "options": [
                                                    { "optionId": "allow_once", "kind": "allow_once", "name": "Allow" },
                                                    { "optionId": "reject_once", "kind": "reject_once", "name": "Deny" }
                                                ]
                                            }
                                        }),
                                    });
                                    // 3) Attempt read-only shell via omp-rpc confirm -> must be allowed!
                                    let _ = ev_tx.send(AgentEvent::UiRequest {
                                        id: "ro1".into(),
                                        method: "confirm".into(),
                                        params: json!({
                                            "title": "Run command",
                                            "message": "git status",
                                            "command": "git status"
                                        }),
                                    });
                                    // 4) Attempt mutating shell via omp-rpc confirm -> must be rejected!
                                    let _ = ev_tx.send(AgentEvent::UiRequest {
                                        id: "mut1".into(),
                                        method: "confirm".into(),
                                        params: json!({
                                            "title": "Run command",
                                            "message": "rm -rf tmp",
                                            "command": "rm -rf tmp"
                                        }),
                                    });
                                } else if turn == 2 {
                                    // Revision turn: writes must still be blocked!
                                    let _ = ev_tx.send(AgentEvent::UiRequest {
                                        id: "w2".into(),
                                        method: "acp_fs_write".into(),
                                        params: json!({
                                            "rawId": 201,
                                            "path": tf.to_string_lossy().to_string(),
                                            "content": "still blocked during revision"
                                        }),
                                    });
                                } else {
                                    // Turn 3 (implementing): acp_fs_write must now succeed and write to disk!
                                    let _ = ev_tx.send(AgentEvent::UiRequest {
                                        id: "w3".into(),
                                        method: "acp_fs_write".into(),
                                        params: json!({
                                            "rawId": 301,
                                            "path": tf.to_string_lossy().to_string(),
                                            "content": "approved implementation!"
                                        }),
                                    });
                                }
                            }
                            DriverCmd::ReplyAcpError { id, code, message } => {
                                acp_errs.lock().push((id.clone(), code, message));
                                if turn == 1 {
                                    turn1_replies += 1;
                                } else if turn == 2 && id == json!(201) {
                                    let _ = ev_tx.send(AgentEvent::AssistantMessage {
                                        text: "Revised plan ready.".into(),
                                        tokens: 15,
                                        cost_usd: 0.01,
                                    });
                                    let _ = ev_tx.send(AgentEvent::TurnSettled {
                                        status: "completed".into(),
                                        error: None,
                                        prompt_id: None,
                                    });
                                }
                            }
                            DriverCmd::ReplyAcp { id, result } => {
                                acp_res.lock().push((id.clone(), result));
                                if turn == 1 {
                                    turn1_replies += 1;
                                } else if turn >= 3 && id == json!(301) {
                                    let _ = ev_tx.send(AgentEvent::AssistantMessage {
                                        text: "Implemented hello.txt.".into(),
                                        tokens: 25,
                                        cost_usd: 0.01,
                                    });
                                    let _ = ev_tx.send(AgentEvent::TurnSettled {
                                        status: "completed".into(),
                                        error: None,
                                        prompt_id: None,
                                    });
                                }
                            }
                            DriverCmd::ReplyUi { id, payload } => {
                                ui_rep.lock().push((id, payload));
                                if turn == 1 {
                                    turn1_replies += 1;
                                }
                            }
                            DriverCmd::Close => break,
                            _ => {}
                        }
                        if turn == 1 && turn1_replies == 4 {
                            turn1_replies = 99;
                            let _ = ev_tx.send(AgentEvent::PlanUpdated {
                                items: json!([
                                    { "content": "Inspect architecture", "status": "completed" },
                                    { "content": "Implement hello.txt", "status": "pending" },
                                ]),
                            });
                            let _ = ev_tx.send(AgentEvent::AssistantMessage {
                                text: "Draft plan ready.".into(),
                                tokens: 20,
                                cost_usd: 0.01,
                            });
                            let _ = ev_tx.send(AgentEvent::TurnSettled {
                                status: "completed".into(),
                                error: None,
                                prompt_id: None,
                            });
                        }
                    }
                });
            },
        ));

        let registry = Arc::new(AgentDriverRegistry::new(fake.clone()));
        let clock = Arc::new(FakeClock::instant_sleep(100));
        let supervisor = Arc::new(Supervisor::with_registry_and_clock(
            dir.path().to_path_buf(),
            None,
            registry,
            clock,
        ));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;

        let (task, _) = state
            .store
            .create_task(
                &crate::types::LaunchRequest {
                    goal: "Create hello.txt safely".into(),
                    title: None,
                    mode: Some("autonomy".into()),
                    cwd: Some(ws_dir.to_string_lossy().to_string()),
                    driver_kind: Some("omp-rpc".into()),
                    isolation_mode: Some("none".into()),
                    autonomy_profile: Some("A3".into()),
                    verify_commands: vec![],
                    protected_paths: vec![],
                    acceptance_contract: None,
                    budget_usd: None,
                    max_attempts: Some(4),
                    idempotency_key: None,
                    auto_start: true,
                    parent_task_id: None,
                    pool_slot_id: None,
                    driver_command: None,
                    mobile: None,
                    workflow_spec: None,
                    template_id: None,
                    mcp_servers: vec![],
                    template_version: None,
                    workflow_layout: None,
                    plan_mode: true,
                    model: None,
                    reasoning_effort: None,
                    attachments: vec![],
                },
                &ws_dir.to_string_lossy(),
            )
            .await
            .unwrap();
        assert!(task.plan_mode);
        assert_eq!(task.plan_phase.as_deref(), Some("planning"));

        let rt = supervisor.get_or_create_rt(&task.id).await;
        supervisor
            .run_loop(state.clone(), task.id.clone(), rt.clone(), None, Vec::new())
            .await
            .unwrap();

        // After planning turn 1 settles:
        // - file must NOT exist on disk
        assert!(
            !target_file.exists(),
            "file must not be written during planning"
        );
        // - acp_fs_write received -32001 error
        assert!(
            acp_errors
                .lock()
                .iter()
                .any(|(id, code, _)| *id == json!(101) && *code == -32001),
            "acp_fs_write must be rejected with -32001 during planning"
        );
        // - acp_permission for `touch evil.txt` was rejected (reject_once) even under A3
        assert!(
            acp_results.lock().iter().any(|(id, res)| {
                *id == json!(102) && res.pointer("/outcome/optionId") == Some(&json!("reject_once"))
            }),
            "mutating acp_permission must be rejected during planning"
        );
        // - omp-rpc read-only `git status` was allowed; mutating `rm -rf tmp` was denied
        {
            let replies = ui_replies.lock();
            assert!(
                replies
                    .iter()
                    .any(|(id, p)| id == "ro1" && p.get("confirmed") == Some(&json!(true))),
                "read-only command `git status` must be allowed during planning"
            );
            assert!(
                replies
                    .iter()
                    .any(|(id, p)| id == "mut1" && p.get("confirmed") == Some(&json!(false))),
                "mutating command `rm -rf tmp` must be rejected during planning"
            );
        }

        // Task paused at awaiting_plan_approval with open plan_approval gate
        let after_p1 = state.store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(after_p1.status, "waiting_gate");
        assert_eq!(
            after_p1.plan_phase.as_deref(),
            Some("awaiting_plan_approval")
        );
        let gates = state
            .store
            .list_gates(Some("open".into()), Some(task.id.clone()), 20)
            .await
            .unwrap();
        let plan_gate = gates
            .iter()
            .find(|g| g.kind == "plan_approval")
            .expect("plan_approval gate must be open");
        assert!(
            plan_gate
                .choices
                .iter()
                .any(|c| c.id == "approve_implement")
        );
        assert!(plan_gate.choices.iter().any(|c| c.id == "revise_plan"));

        // Resolve with revise_plan + feedback -> runs second read-only planning turn
        let resolved_rev = state
            .store
            .resolve_gate(&crate::types::GateResolveRequest {
                gate_id: plan_gate.id.clone(),
                choice: "revise_plan".into(),
                note: Some("Add error handling".into()),
                expected_revision: Some(plan_gate.revision),
                action_digest: Some(plan_gate.action_digest.clone()),
                idempotency_key: None,
            })
            .await
            .unwrap();
        supervisor
            .handle_gate_resolved_followup(&state, &resolved_rev)
            .await;

        // Wait for revision turn to settle, re-open plan_approval gate, and exit loop
        let mut plan_gate2 = None;
        for _ in 0..200 {
            let t = state.store.get_task(&task.id).await.unwrap().unwrap();
            let gates2 = state
                .store
                .list_gates(Some("open".into()), Some(task.id.clone()), 20)
                .await
                .unwrap();
            let open_plan_gate = gates2.into_iter().find(|g| g.kind == "plan_approval");
            if t.status == "waiting_gate"
                && t.plan_phase.as_deref() == Some("awaiting_plan_approval")
                && prompts_seen.lock().len() >= 2
                && !rt.loop_lifecycle.lock().running
                && let Some(g) = open_plan_gate
            {
                plan_gate2 = Some(g);
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert!(
            !target_file.exists(),
            "file must still not be written during revision"
        );
        assert!(
            acp_errors
                .lock()
                .iter()
                .any(|(id, code, _)| *id == json!(201) && *code == -32001),
            "acp_fs_write must remain blocked during revision turn"
        );
        assert!(
            prompts_seen.lock()[1].contains("Add error handling"),
            "revision feedback must be injected into second planning prompt"
        );

        let plan_gate2 = plan_gate2.expect("revised plan_approval gate must be open");

        // Resolve with approve_implement -> lifts write barrier and runs implementation turn
        let resolved_app = state
            .store
            .resolve_gate(&crate::types::GateResolveRequest {
                gate_id: plan_gate2.id.clone(),
                choice: "approve_implement".into(),
                note: None,
                expected_revision: Some(plan_gate2.revision),
                action_digest: Some(plan_gate2.action_digest.clone()),
                idempotency_key: None,
            })
            .await
            .unwrap();
        supervisor
            .handle_gate_resolved_followup(&state, &resolved_app)
            .await;

        // Wait for implementation turn to write hello.txt
        for _ in 0..200 {
            if target_file.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }

        let final_task = state.store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(final_task.plan_phase.as_deref(), Some("implementing"));
        assert_eq!(
            std::fs::read_to_string(&target_file).unwrap(),
            "approved implementation!"
        );
        assert_eq!(
            fake.spawn_count.load(Ordering::SeqCst),
            1,
            "driver session must be reused across planning, revision, and implementation"
        );
    }

    #[tokio::test]
    async fn non_plan_mode_task_executes_without_plan_approval_gate() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let fake = Arc::new(FakeAgentDriver::new(
            "omp-rpc",
            move |_spec, mut cmd_rx, ev_tx| {
                tokio::spawn(async move {
                    while let Some(cmd) = cmd_rx.recv().await {
                        match cmd {
                            DriverCmd::Prompt { reply, .. } => {
                                let _ = reply.send(Ok(json!({ "ok": true })));
                                let _ = ev_tx.send(AgentEvent::AssistantMessage {
                                    text: "done immediately".into(),
                                    tokens: 10,
                                    cost_usd: 0.01,
                                });
                                let _ = ev_tx.send(AgentEvent::TurnSettled {
                                    status: "completed".into(),
                                    error: None,
                                    prompt_id: None,
                                });
                            }
                            DriverCmd::Close => break,
                            _ => {}
                        }
                    }
                });
            },
        ));

        let registry = Arc::new(AgentDriverRegistry::new(fake));
        let clock = Arc::new(FakeClock::instant_sleep(100));
        let supervisor = Arc::new(Supervisor::with_registry_and_clock(
            dir.path().to_path_buf(),
            None,
            registry,
            clock,
        ));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "session", &ws_dir, "omp-rpc").await;
        assert!(!task.plan_mode);
        assert_eq!(task.plan_phase, None);

        let rt = supervisor.get_or_create_rt(&task.id).await;
        supervisor
            .run_loop(
                state.clone(),
                task.id.clone(),
                rt,
                Some("hi".into()),
                Vec::new(),
            )
            .await
            .unwrap();

        let gates = state
            .store
            .list_gates(None, Some(task.id.clone()), 20)
            .await
            .unwrap();
        assert!(
            gates.iter().all(|g| g.kind != "plan_approval"),
            "non-plan-mode tasks must never open a plan_approval gate"
        );
    }
}
