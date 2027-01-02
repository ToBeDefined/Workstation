use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use workstation_server::auth::AuthManager;
use workstation_server::db::Db;
use workstation_server::gitlab::GitlabClient;
use workstation_server::hub::Hub;
use workstation_server::read_model::build_workflow_graph;
use workstation_server::server::{ConnAuth, invoke_method};
use workstation_server::store::Store;
use workstation_server::supervisor::Supervisor;
use workstation_server::types::{LaunchRequest, RpcError, RpcResult, now_ms};
use workstation_server::{AppState, ServerConfig};

async fn make_test_state(dir: &std::path::Path) -> Arc<AppState> {
    let db = Db::open(&dir.join("workflow_graph_snapshot.db"))
        .await
        .unwrap();
    let hub = Arc::new(Hub::new());
    let store = Store::new(db, hub.clone());
    let auth = AuthManager::load_or_init(store.clone(), dir);
    let supervisor = Arc::new(Supervisor::new(dir.to_path_buf(), None));
    let cfg = ServerConfig {
        home: dir.to_path_buf(),
        socket_path: dir.join("workstation.sock"),
        ..Default::default()
    };
    let (shutdown_tx, _) = tokio::sync::watch::channel(false);
    let workspace_roots_cache = workstation_server::workspace::WorkspaceRootsCache::new(&cfg);
    let gitlab = GitlabClient::from_env();
    let workspace_roots_cache = Arc::new(workspace_roots_cache);
    Arc::new(AppState {
        app_runtime: Arc::new(workstation_server::app_runtime::AppRuntime::new(
            &cfg,
            &gitlab,
            workspace_roots_cache.clone(),
            store.clone(),
        )),
        config: cfg,
        store,
        hub,
        supervisor,
        gitlab,
        auth,
        workspace_roots_cache,
        started_at: now_ms(),
        shutdown_tx,
    })
}

fn local_auth() -> ConnAuth {
    ConnAuth {
        scopes: vec!["task:read".into(), "task:submit".into()],
        full: true,
        principal: "test-local".into(),
        peer: "uds".into(),
    }
}

/// Legacy pre-batching `workflow.getGraph` implementation using the 7 sequential standalone `Store`
/// read methods, used as the baseline reference for equivalence, read-count, and latency checks.
async fn legacy_workflow_get_graph(state: &AppState, tid: &str) -> RpcResult<Value> {
    let task = state
        .store
        .get_task(tid)
        .await?
        .ok_or_else(|| RpcError::not_found("task not found"))?;
    let gv = state.store.get_workflow_graph_version(tid).await;
    if task.mode != "workflow" {
        let resp = workstation_protocol::GetGraphResp {
            task_id: tid.to_string(),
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
    let spec_val = state.store.get_workflow_spec(tid).await.unwrap_or_else(|| {
        serde_json::to_value(workstation_server::workflow::builtin_workflow_with_verify(
            &task.objective,
            None,
            &task.verify_commands,
        ))
        .unwrap_or(Value::Null)
    });
    let mut spec: workstation_server::workflow::WorkflowSpec = serde_json::from_value(spec_val)
        .map_err(|e| RpcError::internal(format!("workflowSpec parse failed: {}", e)))?;
    spec.graph_version = gv;
    let runtime_rows = state.store.list_workflow_nodes(tid).await;
    let child_map = state.store.child_runtime_map(tid).await;
    let dto_nodes =
        workstation_server::workflow::merge_workflow_nodes_dtos(&spec, &runtime_rows, &child_map);
    let (raw_layout, src_tpl_id, src_tpl_ver) =
        state.store.get_workflow_layout_and_origin(tid).await;
    let has_layout_nodes = raw_layout
        .get("nodes")
        .and_then(Value::as_object)
        .map(|m| !m.is_empty())
        .unwrap_or(false);
    let layout = if has_layout_nodes {
        workstation_server::workflow_templates::complete_layout(Some(&raw_layout), &spec)
    } else {
        workstation_server::workflow_templates::complete_layout(None, &spec)
    };
    let layers = workstation_server::workflow::topo_layers(&spec);
    let max_parallel = spec.max_parallel.unwrap_or(3);
    let name = spec.name.clone().unwrap_or_default();
    let has_mobile = state.store.get_task_mobile_spec(tid).await.is_some();
    let resp = workstation_protocol::GetGraphResp {
        task_id: tid.to_string(),
        mode: task.mode,
        supported: true,
        graph_version: gv,
        max_parallel,
        name,
        verify_commands: task.verify_commands,
        cwd: task.effective_cwd,
        has_parent_mobile: has_mobile,
        spec: Some(spec),
        layout,
        source_template_id: src_tpl_id,
        source_template_version: src_tpl_ver,
        layers,
        nodes: dto_nodes,
    };
    serde_json::to_value(resp)
        .map_err(|e| RpcError::internal(format!("getGraph 序列化失败: {}", e)))
}

/// Legacy pre-batching `workflow.nodes` implementation using 3 sequential standalone `Store` reads.
async fn legacy_workflow_nodes(state: &AppState, tid: &str) -> Value {
    let gv = state.store.get_workflow_graph_version(tid).await;
    json!({
        "nodes": state.store.list_workflow_nodes(tid).await,
        "spec": state.store.get_workflow_spec(tid).await,
        "graphVersion": gv,
    })
}

fn make_launch_req(
    goal: String,
    title: Option<String>,
    mode: Option<&str>,
    verify_commands: Vec<String>,
    parent_task_id: Option<String>,
) -> LaunchRequest {
    serde_json::from_value(json!({
        "goal": goal,
        "title": title,
        "mode": mode,
        "verifyCommands": verify_commands,
        "parentTaskId": parent_task_id,
    }))
    .unwrap()
}

async fn seed_workflow_task(
    state: &Arc<AppState>,
    node_count: usize,
    with_specs: bool,
    with_custom_layout: bool,
    mobile_spec_json: Option<&str>,
    graph_version: i64,
) -> String {
    let req = make_launch_req(
        format!("Seeded workflow with {} nodes", node_count),
        Some(format!("Workflow {}", node_count)),
        Some("workflow"),
        vec!["cargo test".into()],
        None,
    );
    let (parent, _) = state.store.create_task(&req, "workflow").await.unwrap();
    let tid = parent.id.clone();

    if graph_version > 1 {
        let auth = local_auth();
        for step in 1..graph_version {
            let mp = if step % 2 == 0 { 3 } else { 2 };
            invoke_method(
                state,
                "workflow.mutate",
                json!({ "taskId": tid, "ops": [{ "op": "setMaxParallel", "maxParallel": mp }] }),
                &auth,
            )
            .await
            .unwrap();
        }
    }

    if with_specs {
        let mut spec_nodes = Vec::with_capacity(node_count);
        let mut layout_nodes = serde_json::Map::new();
        for i in 0..node_count {
            let nid = format!("node_{:02}", i);
            let deps = if i == 0 {
                vec![]
            } else {
                vec![format!("node_{:02}", i - 1)]
            };
            spec_nodes.push(json!({
                "id": nid,
                "title": format!("Step {}", i),
                "kind": if i % 4 == 3 { "verify" } else { "implement" },
                "goal": format!("Complete step {}", i),
                "dependsOn": deps,
            }));
            if with_custom_layout {
                layout_nodes.insert(
                    format!("node_{:02}", i),
                    json!({ "x": (i as f64) * 240.0, "y": ((i % 3) as f64) * 120.0 }),
                );
            }
        }
        let spec_json = json!({
            "name": "Seeded DAG",
            "maxParallel": 4,
            "graphVersion": graph_version,
            "nodes": spec_nodes,
        })
        .to_string();
        state
            .store
            .set_task_workflow_spec(&tid, &spec_json)
            .await
            .unwrap();

        let layout = if with_custom_layout {
            Some(json!({ "nodes": Value::Object(layout_nodes) }))
        } else {
            None
        };
        state
            .store
            .set_task_workflow_origin_and_layout(&tid, Some("tpl_seed"), Some(3), layout.as_ref())
            .await
            .unwrap();

        if let Some(ms) = mobile_spec_json {
            state.store.set_task_mobile_spec(&tid, ms).await.unwrap();
        }
    }

    for i in 0..node_count {
        let child_req = make_launch_req(
            format!("Child task {}", i),
            Some(format!("Child {}", i)),
            Some("single"),
            vec![],
            Some(tid.clone()),
        );
        let (child, _) = state.store.create_task(&child_req, "single").await.unwrap();
        let status = match i % 3 {
            0 => {
                state
                    .store
                    .transition_task_status(
                        &child.id,
                        workstation_domain::TaskStatus::Running,
                        None,
                    )
                    .await
                    .unwrap();
                state
                    .store
                    .transition_task_status(
                        &child.id,
                        workstation_domain::TaskStatus::Verifying,
                        None,
                    )
                    .await
                    .unwrap();
                state
                    .store
                    .transition_task_status(&child.id, workstation_domain::TaskStatus::Done, None)
                    .await
                    .unwrap();
                "done"
            }
            1 => {
                state
                    .store
                    .transition_task_status(
                        &child.id,
                        workstation_domain::TaskStatus::Running,
                        None,
                    )
                    .await
                    .unwrap();
                "running"
            }
            _ => {
                state
                    .store
                    .transition_task_status(
                        &child.id,
                        workstation_domain::TaskStatus::WaitingGate,
                        None,
                    )
                    .await
                    .unwrap();
                state
                    .store
                    .create_gate(
                        Some(child.id.clone()),
                        "permission",
                        "Approve step",
                        "Needs review",
                        "medium",
                        &json!({ "dig": child.id }),
                        vec![
                            workstation_server::types::GateChoice {
                                id: "approve".into(),
                                label: "approve".into(),
                                rule_prefixes: Vec::new(),
                            },
                            workstation_server::types::GateChoice {
                                id: "reject".into(),
                                label: "reject".into(),
                                rule_prefixes: Vec::new(),
                            },
                        ],
                        None,
                        json!({}),
                        None,
                    )
                    .await
                    .unwrap();
                "waiting_gate"
            }
        };

        state
            .store
            .upsert_workflow_node(
                &tid,
                &format!("node_{:02}", i),
                &format!("Step {}", i),
                if i % 4 == 3 { "verify" } else { "implement" },
                status,
                Some(&child.id),
                &format!("Summary for node {}", i),
                Some(1),
            )
            .await
            .unwrap();
    }

    tid
}

fn percentile(sorted: &[Duration], pct: f64) -> Duration {
    assert!(!sorted.is_empty());
    let idx = (((sorted.len() - 1) as f64) * pct).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

#[tokio::test]
async fn workflow_graph_and_nodes_snapshots_match_legacy_field_by_field_output() {
    let dir = tempfile::tempdir().unwrap();
    let state = make_test_state(dir.path()).await;
    let auth = local_auth();

    // 1. Workflow task with full task_specs, custom layout, origin, valid mobile_spec_json, nodes, and child tasks.
    let valid_mobile = json!({ "platform": "ios", "scheme": "App" }).to_string();
    let wf_full = seed_workflow_task(&state, 4, true, true, Some(&valid_mobile), 5).await;
    let legacy_full = legacy_workflow_get_graph(&state, &wf_full).await.unwrap();
    let batched_full = build_workflow_graph(&state, &wf_full).await.unwrap();
    let rpc_full = invoke_method(
        &state,
        "workflow.getGraph",
        json!({ "taskId": wf_full }),
        &auth,
    )
    .await
    .unwrap();
    assert_eq!(batched_full, legacy_full);
    assert_eq!(rpc_full, legacy_full);
    assert_eq!(batched_full["supported"], json!(true));
    assert_eq!(batched_full["graphVersion"], json!(5));
    assert_eq!(batched_full["hasParentMobile"], json!(true));
    assert_eq!(batched_full["sourceTemplateId"], json!("tpl_seed"));
    assert_eq!(batched_full["sourceTemplateVersion"], json!(3));

    // `workflow.nodes` equivalence for seeded workflow task.
    let legacy_nodes = legacy_workflow_nodes(&state, &wf_full).await;
    let rpc_nodes = invoke_method(
        &state,
        "workflow.nodes",
        json!({ "taskId": wf_full }),
        &auth,
    )
    .await
    .unwrap();
    assert_eq!(rpc_nodes, legacy_nodes);

    // 2. Workflow task with task_specs, empty layout, and INVALID mobile_spec_json -> hasParentMobile == false.
    let wf_invalid_mobile =
        seed_workflow_task(&state, 3, true, false, Some("{\"invalid\":true}"), 2).await;
    let legacy_inv = legacy_workflow_get_graph(&state, &wf_invalid_mobile)
        .await
        .unwrap();
    let batched_inv = build_workflow_graph(&state, &wf_invalid_mobile)
        .await
        .unwrap();
    assert_eq!(batched_inv, legacy_inv);
    assert_eq!(batched_inv["hasParentMobile"], json!(false));

    // 3. Workflow task WITHOUT task_specs row -> builtin workflow spec fallback and completed layout.
    let wf_no_specs = seed_workflow_task(&state, 0, false, false, None, 1).await;
    let legacy_no_specs = legacy_workflow_get_graph(&state, &wf_no_specs)
        .await
        .unwrap();
    let batched_no_specs = build_workflow_graph(&state, &wf_no_specs).await.unwrap();
    assert_eq!(batched_no_specs, legacy_no_specs);
    assert_eq!(batched_no_specs["supported"], json!(true));
    assert_eq!(batched_no_specs["hasParentMobile"], json!(false));
    assert_eq!(batched_no_specs["graphVersion"], json!(1));

    // 4. Non-workflow task -> supported == false, skips workflow table queries.
    let single_req = make_launch_req(
        "Standard single task".into(),
        Some("Single".into()),
        Some("single"),
        vec![],
        None,
    );
    let (single_task, _) = state
        .store
        .create_task(&single_req, "single")
        .await
        .unwrap();
    let legacy_single = legacy_workflow_get_graph(&state, &single_task.id)
        .await
        .unwrap();
    let batched_single = build_workflow_graph(&state, &single_task.id).await.unwrap();
    assert_eq!(batched_single, legacy_single);
    assert_eq!(batched_single["supported"], json!(false));
    assert_eq!(batched_single["mode"], json!("single"));

    // 5. Missing task -> Store returns Ok(None), RPC returns not_found, workflow.nodes returns default.
    assert!(
        state
            .store
            .get_workflow_graph_snapshot("task_does_not_exist")
            .await
            .unwrap()
            .is_none()
    );
    let err = build_workflow_graph(&state, "task_does_not_exist")
        .await
        .unwrap_err();
    assert_eq!(err.code, "NOT_FOUND");

    let legacy_missing_nodes = legacy_workflow_nodes(&state, "task_does_not_exist").await;
    let rpc_missing_nodes = invoke_method(
        &state,
        "workflow.nodes",
        json!({ "taskId": "task_does_not_exist" }),
        &auth,
    )
    .await
    .unwrap();
    assert_eq!(rpc_missing_nodes, legacy_missing_nodes);
    assert_eq!(rpc_missing_nodes["graphVersion"], json!(1));
}

#[tokio::test]
async fn workflow_graph_and_nodes_reduce_db_read_calls_to_one() {
    let dir = tempfile::tempdir().unwrap();
    let state = make_test_state(dir.path()).await;
    let auth = local_auth();

    let valid_mobile =
        json!({ "platform": "android", "packageName": "com.example.app" }).to_string();
    let wf_id = seed_workflow_task(&state, 5, true, true, Some(&valid_mobile), 3).await;

    // Baseline workflow.getGraph: 7 Db::read calls
    let before = state.store.db.read_count();
    let legacy_val = legacy_workflow_get_graph(&state, &wf_id).await.unwrap();
    let legacy_reads = state.store.db.read_count() - before;
    assert_eq!(
        legacy_reads, 7,
        "baseline workflow.getGraph should issue 7 Db::read calls"
    );

    // Post-fix workflow.getGraph via RPC: 1 Db::read call
    let before = state.store.db.read_count();
    let rpc_val = invoke_method(
        &state,
        "workflow.getGraph",
        json!({ "taskId": wf_id }),
        &auth,
    )
    .await
    .unwrap();
    let batched_reads = state.store.db.read_count() - before;
    assert_eq!(
        batched_reads, 1,
        "batched workflow.getGraph must issue exactly 1 Db::read call"
    );
    assert_eq!(rpc_val, legacy_val);

    // Baseline workflow.nodes: 3 Db::read calls
    let before = state.store.db.read_count();
    let legacy_nodes_val = legacy_workflow_nodes(&state, &wf_id).await;
    let legacy_node_reads = state.store.db.read_count() - before;
    assert_eq!(
        legacy_node_reads, 3,
        "baseline workflow.nodes should issue 3 Db::read calls"
    );

    // Post-fix workflow.nodes via RPC: 1 Db::read call
    let before = state.store.db.read_count();
    let rpc_nodes_val = invoke_method(&state, "workflow.nodes", json!({ "taskId": wf_id }), &auth)
        .await
        .unwrap();
    let batched_node_reads = state.store.db.read_count() - before;
    assert_eq!(
        batched_node_reads, 1,
        "batched workflow.nodes must issue exactly 1 Db::read call"
    );
    assert_eq!(rpc_nodes_val, legacy_nodes_val);

    // Non-workflow task: drops from 2 Db::read calls to 1 Db::read call
    let single_req = make_launch_req(
        "Non-workflow task".into(),
        None,
        Some("single"),
        vec![],
        None,
    );
    let (single, _) = state
        .store
        .create_task(&single_req, "single")
        .await
        .unwrap();
    let before = state.store.db.read_count();
    let _ = legacy_workflow_get_graph(&state, &single.id).await.unwrap();
    let legacy_single_reads = state.store.db.read_count() - before;
    assert_eq!(legacy_single_reads, 2);

    let before = state.store.db.read_count();
    let _ = invoke_method(
        &state,
        "workflow.getGraph",
        json!({ "taskId": single.id }),
        &auth,
    )
    .await
    .unwrap();
    let batched_single_reads = state.store.db.read_count() - before;
    assert_eq!(batched_single_reads, 1);
}

#[tokio::test]
async fn workflow_graph_concurrent_load_benchmark_records_baseline_vs_batched_latency() {
    let dir = tempfile::tempdir().unwrap();
    let state = make_test_state(dir.path()).await;

    let valid_mobile = json!({ "platform": "ios", "scheme": "BenchApp" }).to_string();
    let wf_id = seed_workflow_task(&state, 20, true, true, Some(&valid_mobile), 7).await;

    const CONCURRENCY: usize = 16;
    const TOTAL_REQUESTS: usize = 200;

    // Warm up read pool connections
    let expected = build_workflow_graph(&state, &wf_id).await.unwrap();
    assert_eq!(expected["nodes"].as_array().map(Vec::len), Some(20));

    async fn run_load(
        state: &Arc<AppState>,
        wf_id: &str,
        batched: bool,
    ) -> (Vec<Duration>, u64, Duration) {
        let sem = Arc::new(tokio::sync::Semaphore::new(CONCURRENCY));
        let start_reads = state.store.db.read_count();
        let wall_start = Instant::now();
        let mut handles = Vec::with_capacity(TOTAL_REQUESTS);
        for _ in 0..TOTAL_REQUESTS {
            let permit = sem.clone().acquire_owned().await.unwrap();
            let st = state.clone();
            let tid = wf_id.to_string();
            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let t0 = Instant::now();
                let val = if batched {
                    build_workflow_graph(&st, &tid).await.unwrap()
                } else {
                    legacy_workflow_get_graph(&st, &tid).await.unwrap()
                };
                (t0.elapsed(), val)
            }));
        }
        let mut latencies = Vec::with_capacity(TOTAL_REQUESTS);
        for h in handles {
            let (dur, val) = h.await.unwrap();
            assert_eq!(val["nodes"].as_array().map(Vec::len), Some(20));
            latencies.push(dur);
        }
        let wall = wall_start.elapsed();
        let total_reads = state.store.db.read_count() - start_reads;
        latencies.sort();
        (latencies, total_reads, wall)
    }

    let (base_lats, base_reads, base_wall) = run_load(&state, &wf_id, false).await;
    let (post_lats, post_reads, post_wall) = run_load(&state, &wf_id, true).await;

    let base_p50 = percentile(&base_lats, 0.50);
    let base_p95 = percentile(&base_lats, 0.95);
    let post_p50 = percentile(&post_lats, 0.50);
    let post_p95 = percentile(&post_lats, 0.95);

    eprintln!(
        "[workflow.getGraph bench 16-way x 200 reqs, 20 nodes + 20 children]\n  baseline (7 Db::read/req): reads={} wall={:?} p50={:?} p95={:?}\n  batched  (1 Db::read/req): reads={} wall={:?} p50={:?} p95={:?}",
        base_reads, base_wall, base_p50, base_p95, post_reads, post_wall, post_p50, post_p95,
    );

    assert_eq!(base_reads, (TOTAL_REQUESTS * 7) as u64);
    assert_eq!(post_reads, TOTAL_REQUESTS as u64);
    assert!(
        post_p50 < base_p50,
        "expected batched p50 ({:?}) to be lower than baseline p50 ({:?})",
        post_p50,
        base_p50
    );
    // Allow runner-jitter headroom on tail latency (p95): shared CI runners (especially macOS)
    // can experience transient scheduling spikes that inflate p95 even when batched p50 is ~2x
    // faster, while this upper bound still guards against genuine tail-latency regressions.
    let max_post_p95 = base_p95 * 2 + Duration::from_millis(50);
    assert!(
        post_p95 <= max_post_p95,
        "expected batched p95 ({:?}) to stay within jitter-tolerant bound {:?} (baseline p95 {:?})",
        post_p95,
        max_post_p95,
        base_p95
    );
}
