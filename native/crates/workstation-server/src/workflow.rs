//! Declarative multi-node DAG workflow engine.
//! Runs as a dedicated Supervisor loop branch for mode="workflow": the parent task orchestrates
//! child agent tasks (with isolated workspaces & existing self-repair loops), shell command nodes
//! and mobile verification nodes in topological order with bounded parallelism.

mod executor;
mod gates;
mod handlers;
mod loop_runner;
mod scheduler;
mod spec_cache;

#[cfg(test)]
use crate::AppState;
#[cfg(test)]
use crate::supervisor::Supervisor;
#[cfg(test)]
use crate::workspace::PreparedWorkspace;
pub use loop_runner::run_workflow_loop;
#[cfg(test)]
use serde_json::Value;
#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::Ordering;

#[cfg(test)]
use executor::resolve_node_cwd;
pub use executor::{
    ActiveTimeoutClock, NodeExecutionFuture, NodeExecutionRequest, NodeOutcome, ParentContext,
    WorkflowNodeExecutor, WorkflowWakeupStats, reset_wakeup_stats, wakeup_stats,
};

pub use workstation_domain::{WorkflowNodeSpec, WorkflowSpec, default_graph_version};

pub use workstation_domain::{builtin_workflow, builtin_workflow_with_verify};

pub(crate) fn node_from_json(v: serde_json::Value) -> WorkflowNodeSpec {
    serde_json::from_value(v).unwrap_or_else(|_| WorkflowNodeSpec {
        id: "n".into(),
        title: "节点".into(),
        kind: "command".into(),
        goal: None,
        cwd: None,
        driver_kind: None,
        isolation_mode: None,
        verify_commands: Vec::new(),
        command: None,
        mobile: None,
        depends_on: Vec::new(),
        optional: None,
        timeout_sec: None,
        autonomy_profile: None,
        protected_paths: Vec::new(),
        locked: None,
        origin: None,
        notes: None,
        auto_retry: None,
        on_failure: None,
    })
}

pub use workstation_domain::{topo_layers, validate_dag};

pub use workstation_application::workflow_policy::{
    interpolate_text, merge_workflow_nodes_dtos, merge_workflow_nodes_with_children,
    node_kind_label,
};

pub use workstation_domain::downstream_closure;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::test_support::{create_test_task, make_test_state_with};
    use std::sync::atomic::AtomicBool;

    #[test]
    fn resolve_node_cwd_confines_paths_inside_base_cwd() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("workspace");
        let sub = base.join("packages/api");
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, base.join("escape_link")).unwrap();

        let base_str = base.to_string_lossy();
        let canon_base = std::fs::canonicalize(&base).unwrap();
        let canon_sub = std::fs::canonicalize(&sub).unwrap();

        assert_eq!(resolve_node_cwd(None, &base_str).unwrap(), canon_base);
        assert_eq!(
            resolve_node_cwd(Some("packages/api"), &base_str).unwrap(),
            canon_sub
        );
        assert_eq!(
            resolve_node_cwd(Some(sub.to_str().unwrap()), &base_str).unwrap(),
            canon_sub
        );

        assert!(resolve_node_cwd(Some("../outside"), &base_str).is_err());
        assert!(resolve_node_cwd(Some("/"), &base_str).is_err());
        assert!(resolve_node_cwd(Some(outside.to_str().unwrap()), &base_str).is_err());

        #[cfg(unix)]
        assert!(resolve_node_cwd(Some("escape_link"), &base_str).is_err());
    }

    type ScriptedFn = Box<dyn Fn(NodeExecutionRequest) -> NodeExecutionFuture + Send + Sync>;

    struct FakeNodeExecutor {
        handler: ScriptedFn,
    }

    impl FakeNodeExecutor {
        fn new<F>(f: F) -> Arc<Self>
        where
            F: Fn(NodeExecutionRequest) -> NodeExecutionFuture + Send + Sync + 'static,
        {
            Arc::new(Self {
                handler: Box::new(f),
            })
        }
    }

    impl WorkflowNodeExecutor for FakeNodeExecutor {
        fn execute_node(self: Arc<Self>, req: NodeExecutionRequest) -> NodeExecutionFuture {
            (self.handler)(req)
        }
    }

    fn make_node(id: &str, depends_on: Vec<&str>) -> WorkflowNodeSpec {
        WorkflowNodeSpec {
            id: id.into(),
            title: format!("Node {}", id),
            kind: "command".into(),
            goal: None,
            cwd: None,
            driver_kind: None,
            isolation_mode: None,
            verify_commands: Vec::new(),
            command: Some("echo noop".into()),
            mobile: None,
            depends_on: depends_on.into_iter().map(String::from).collect(),
            optional: None,
            timeout_sec: None,
            autonomy_profile: None,
            protected_paths: Vec::new(),
            locked: None,
            origin: None,
            notes: None,
            auto_retry: None,
            on_failure: None,
        }
    }

    async fn setup_workflow(
        nodes: Vec<WorkflowNodeSpec>,
    ) -> (
        tempfile::TempDir,
        Arc<AppState>,
        String,
        Arc<crate::supervisor::TaskRuntime>,
        PreparedWorkspace,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();
        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "workflow", &ws_dir, "omp-rpc").await;

        let spec = WorkflowSpec {
            name: Some("unit-test-dag".into()),
            max_parallel: Some(2),
            nodes,
            graph_version: 1,
        };
        state
            .store
            .set_task_workflow_spec(&task.id, &serde_json::to_string(&spec).unwrap())
            .await
            .unwrap();

        let rt = supervisor.get_or_create_rt(&task.id).await;
        let ws = PreparedWorkspace {
            workspace_mode: "in_place".into(),
            effective_cwd: ws_dir.to_string_lossy().into_owned(),
            pool_slot_id: None,
            worktree_repo_root: None,
            worktree_path: None,
            writer_scope: "in_place".into(),
            lease_holder: task.id.clone(),
            family_shared: false,
        };
        (dir, state, task.id, rt, ws)
    }

    #[tokio::test]
    async fn run_workflow_loop_executes_topological_dag_with_fake_executor() {
        let nodes = vec![make_node("a", vec![]), make_node("b", vec!["a"])];
        let (_dir, state, task_id, rt, ws) = setup_workflow(nodes).await;

        let order = Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let order_c = order.clone();
        let exec = FakeNodeExecutor::new(move |req| {
            let order_c = order_c.clone();
            Box::pin(async move {
                order_c.lock().push(req.node.id.clone());
                NodeOutcome {
                    node_id: req.node.id,
                    attempt: req.attempt,
                    ok: true,
                    cancelled: false,
                    infra_busy: false,
                    summary: "ok".into(),
                    child_task_id: None,
                }
            })
        });

        run_workflow_loop(&state.supervisor, &state, &task_id, &rt, &ws, None, exec)
            .await
            .unwrap();

        assert_eq!(*order.lock(), vec!["a".to_string(), "b".to_string()]);
        let task = state.store.get_task(&task_id).await.unwrap().unwrap();
        assert_eq!(task.status, "done");
    }

    #[tokio::test]
    async fn run_workflow_loop_auto_retry_retries_and_succeeds() {
        let mut a = make_node("a", vec![]);
        a.auto_retry = Some(1);
        let b = make_node("b", vec!["a"]);
        let (_dir, state, task_id, rt, ws) = setup_workflow(vec![a, b]).await;

        let attempts = Arc::new(parking_lot::Mutex::new(Vec::<(String, i64)>::new()));
        let attempts_c = attempts.clone();
        let exec = FakeNodeExecutor::new(move |req| {
            let attempts_c = attempts_c.clone();
            Box::pin(async move {
                attempts_c.lock().push((req.node.id.clone(), req.attempt));
                let ok = !(req.node.id == "a" && req.attempt == 1);
                NodeOutcome {
                    node_id: req.node.id,
                    attempt: req.attempt,
                    ok,
                    cancelled: false,
                    infra_busy: false,
                    summary: if ok { "passed".into() } else { "flaky".into() },
                    child_task_id: None,
                }
            })
        });

        run_workflow_loop(&state.supervisor, &state, &task_id, &rt, &ws, None, exec)
            .await
            .unwrap();

        assert_eq!(
            *attempts.lock(),
            vec![("a".into(), 1), ("a".into(), 2), ("b".into(), 1)]
        );
        let task = state.store.get_task(&task_id).await.unwrap().unwrap();
        assert_eq!(task.status, "done");
    }

    #[tokio::test]
    async fn run_workflow_loop_on_failure_skip_continues_downstream() {
        let mut a = make_node("a", vec![]);
        a.on_failure = Some("skip".into());
        let b = make_node("b", vec!["a"]);
        let (_dir, state, task_id, rt, ws) = setup_workflow(vec![a, b]).await;

        let exec = FakeNodeExecutor::new(move |req| {
            Box::pin(async move {
                let ok = req.node.id != "a";
                NodeOutcome {
                    node_id: req.node.id,
                    attempt: req.attempt,
                    ok,
                    cancelled: false,
                    infra_busy: false,
                    summary: if ok { "ok".into() } else { "failed a".into() },
                    child_task_id: None,
                }
            })
        });

        run_workflow_loop(&state.supervisor, &state, &task_id, &rt, &ws, None, exec)
            .await
            .unwrap();

        let rows = state.store.list_workflow_nodes(&task_id).await;
        let status_of = |id: &str| {
            rows.iter()
                .find(|r| r.get("nodeId").and_then(Value::as_str) == Some(id))
                .and_then(|r| r.get("status").and_then(Value::as_str))
                .unwrap_or("")
                .to_string()
        };
        assert_eq!(status_of("a"), "skipped");
        assert_eq!(status_of("b"), "done");
        let task = state.store.get_task(&task_id).await.unwrap().unwrap();
        assert_eq!(task.status, "done");
    }

    #[tokio::test]
    async fn run_workflow_loop_on_failure_fail_terminates_workflow() {
        let mut a = make_node("a", vec![]);
        a.on_failure = Some("fail".into());
        let b = make_node("b", vec!["a"]);
        let (_dir, state, task_id, rt, ws) = setup_workflow(vec![a, b]).await;

        let ran_b = Arc::new(AtomicBool::new(false));
        let ran_b_c = ran_b.clone();
        let exec = FakeNodeExecutor::new(move |req| {
            let ran_b_c = ran_b_c.clone();
            Box::pin(async move {
                if req.node.id == "b" {
                    ran_b_c.store(true, Ordering::SeqCst);
                }
                NodeOutcome {
                    node_id: req.node.id,
                    attempt: req.attempt,
                    ok: false,
                    cancelled: false,
                    infra_busy: false,
                    summary: "hard failure".into(),
                    child_task_id: None,
                }
            })
        });

        run_workflow_loop(&state.supervisor, &state, &task_id, &rt, &ws, None, exec)
            .await
            .unwrap();

        assert!(!ran_b.load(Ordering::SeqCst));
        let task = state.store.get_task(&task_id).await.unwrap().unwrap();
        assert_eq!(task.status, "failed");
    }

    async fn wait_for_overview_reason(
        push_rx: &mut tokio::sync::broadcast::Receiver<Arc<(String, Value)>>,
        task_id: &str,
        reason: &str,
    ) {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                match push_rx.recv().await {
                    Ok(item)
                        if item.0 == "overview"
                            && item.1.get("reason").and_then(Value::as_str) == Some(reason)
                            && item.1.get("taskId").and_then(Value::as_str) == Some(task_id) =>
                    {
                        return;
                    }
                    Ok(_) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        panic!("hub push channel closed while waiting for {reason}");
                    }
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for overview push reason={reason}"));
    }

    #[tokio::test]
    async fn run_workflow_loop_on_failure_gate_opens_gate_and_waits() {
        let mut a = make_node("a", vec![]);
        a.on_failure = Some("gate".into());
        let (_dir, state, task_id, rt, ws) = setup_workflow(vec![a]).await;
        let mut push_rx = state.hub.push_tx.subscribe();

        let exec = FakeNodeExecutor::new(move |req| {
            Box::pin(async move {
                NodeOutcome {
                    node_id: req.node.id,
                    attempt: req.attempt,
                    ok: false,
                    cancelled: false,
                    infra_busy: false,
                    summary: "needs human decision".into(),
                    child_task_id: None,
                }
            })
        });

        let st_c = state.clone();
        let tid_c = task_id.clone();
        let rt_c = rt.clone();
        let ws_c = ws.clone();
        let loop_handle = tokio::spawn(async move {
            run_workflow_loop(&st_c.supervisor, &st_c, &tid_c, &rt_c, &ws_c, None, exec).await
        });

        // Wait for the event-driven overview push emitted once the gate is opened.
        wait_for_overview_reason(&mut push_rx, &task_id, "workflow_node_failed").await;

        let gates = state
            .store
            .list_gates(Some("open".into()), Some(task_id.clone()), 10)
            .await
            .unwrap();
        let gate = gates
            .into_iter()
            .find(|g| g.kind == "workflow_node_failed")
            .expect("expected open workflow_node_failed gate");
        assert_eq!(gate.kind, "workflow_node_failed");

        let rows = state.store.list_workflow_nodes(&task_id).await;
        let a_status = rows
            .iter()
            .find(|r| r.get("nodeId").and_then(Value::as_str) == Some("a"))
            .and_then(|r| r.get("status").and_then(Value::as_str))
            .unwrap_or("");
        assert_eq!(a_status, "waiting_gate");

        // Cancel workflow so the loop exits cleanly via event-driven wakeup.
        rt.flags.cancel_requested.store(true, Ordering::SeqCst);
        rt.set_cancel(true);
        rt.wf_notify.notify_waiters();
        tokio::time::timeout(std::time::Duration::from_secs(10), loop_handle)
            .await
            .expect("timed out waiting for workflow loop to exit after cancel")
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn run_workflow_loop_approval_gate_sets_waiting_gate_before_gate_visible() {
        let mut ap = make_node("ap", vec![]);
        ap.kind = "gate".into();
        ap.command = None;
        let (_dir, state, task_id, rt, ws) = setup_workflow(vec![ap]).await;
        let mut push_rx = state.hub.push_tx.subscribe();

        let exec = FakeNodeExecutor::new(move |req| {
            Box::pin(async move {
                panic!(
                    "approval gate node {} should not invoke executor",
                    req.node.id
                );
            })
        });

        let st_c = state.clone();
        let tid_c = task_id.clone();
        let rt_c = rt.clone();
        let ws_c = ws.clone();
        let loop_handle = tokio::spawn(async move {
            run_workflow_loop(&st_c.supervisor, &st_c, &tid_c, &rt_c, &ws_c, None, exec).await
        });

        wait_for_overview_reason(&mut push_rx, &task_id, "workflow_approval_gate").await;

        let gates = state
            .store
            .list_gates(Some("open".into()), Some(task_id.clone()), 10)
            .await
            .unwrap();
        assert!(
            gates.iter().any(|g| g.kind == "workflow_approval"),
            "expected open workflow_approval gate"
        );

        let rows = state.store.list_workflow_nodes(&task_id).await;
        let ap_status = rows
            .iter()
            .find(|r| r.get("nodeId").and_then(Value::as_str) == Some("ap"))
            .and_then(|r| r.get("status").and_then(Value::as_str))
            .unwrap_or("");
        assert_eq!(ap_status, "waiting_gate");

        rt.flags.cancel_requested.store(true, Ordering::SeqCst);
        rt.set_cancel(true);
        rt.wf_notify.notify_waiters();
        tokio::time::timeout(std::time::Duration::from_secs(10), loop_handle)
            .await
            .expect("timed out waiting for workflow loop to exit after cancel")
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn run_workflow_loop_cancellation_propagates_to_executor() {
        let nodes = vec![make_node("a", vec![])];
        let (_dir, state, task_id, rt, ws) = setup_workflow(nodes).await;

        let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
        let started_slot = Arc::new(parking_lot::Mutex::new(Some(started_tx)));
        let (cancelled_tx, cancelled_rx) = tokio::sync::oneshot::channel::<()>();
        let cancelled_slot = Arc::new(parking_lot::Mutex::new(Some(cancelled_tx)));
        let observed_cancel = Arc::new(AtomicBool::new(false));
        let observed_cancel_c = observed_cancel.clone();

        let exec = FakeNodeExecutor::new(move |mut req| {
            let slot = started_slot.clone();
            let cancel_done_slot = cancelled_slot.clone();
            let observed = observed_cancel_c.clone();
            Box::pin(async move {
                if let Some(tx) = slot.lock().take() {
                    let _ = tx.send(());
                }
                crate::wait_for_true(&mut req.cancel_rx).await;
                observed.store(req.cancel.load(Ordering::SeqCst), Ordering::SeqCst);
                if let Some(tx) = cancel_done_slot.lock().take() {
                    let _ = tx.send(());
                }
                NodeOutcome {
                    node_id: req.node.id,
                    attempt: req.attempt,
                    ok: false,
                    cancelled: true,
                    infra_busy: false,
                    summary: "cancelled".into(),
                    child_task_id: None,
                }
            })
        });

        let st_c = state.clone();
        let tid_c = task_id.clone();
        let rt_c = rt.clone();
        let ws_c = ws.clone();
        let loop_handle = tokio::spawn(async move {
            run_workflow_loop(&st_c.supervisor, &st_c, &tid_c, &rt_c, &ws_c, None, exec).await
        });

        tokio::time::timeout(std::time::Duration::from_secs(10), started_rx)
            .await
            .expect("timed out waiting for node executor to start")
            .unwrap();
        rt.flags.cancel_requested.store(true, Ordering::SeqCst);
        rt.set_cancel(true);
        rt.wf_notify.notify_waiters();

        tokio::time::timeout(std::time::Duration::from_secs(10), loop_handle)
            .await
            .expect("timed out waiting for workflow loop to cancel")
            .unwrap()
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(10), cancelled_rx)
            .await
            .expect("timed out waiting for executor to observe cancellation")
            .unwrap();
        assert!(observed_cancel.load(Ordering::SeqCst));
        let task = state.store.get_task(&task_id).await.unwrap().unwrap();
        assert_eq!(task.status, "cancelled");
    }
}
