use serde_json::json;
use std::sync::Arc;
use workstation_server::auth::AuthManager;
use workstation_server::capsule::build_capsule;
use workstation_server::db::Db;
use workstation_server::gitlab::GitlabClient;
use workstation_server::hub::Hub;
use workstation_server::read_model::{build_mission, build_overview};
use workstation_server::store::Store;
use workstation_server::supervisor::Supervisor;
use workstation_server::types::{
    GateChoice, GateResolveRequest, LaunchRequest, VerificationRecord, now_ms,
};
use workstation_server::{AppState, ServerConfig};

async fn make_test_state(dir: &std::path::Path) -> Arc<AppState> {
    let db = Db::open(&dir.join("test.db")).await.unwrap();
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

#[tokio::test]
async fn batched_snapshots_match_individual_queries_and_filter_open_gates_in_sql() {
    let dir = tempfile::tempdir().unwrap();
    let state = make_test_state(dir.path()).await;
    let store = &state.store;

    let req: LaunchRequest = serde_json::from_value(json!({
        "goal": "snapshot parity test",
        "cwd": dir.path().to_string_lossy().to_string(),
    }))
    .unwrap();
    let (task, _) = store.create_task(&req, "autonomy").await.unwrap();

    // Populate hypotheses, decisions, work units, runs, verifications, steer items, mobile runs.
    store
        .upsert_hypothesis(
            &task.id,
            "hyp_1",
            "try approach A",
            "rejected",
            "failed test",
        )
        .await
        .unwrap();
    store
        .upsert_hypothesis(
            &task.id,
            "hyp_2",
            "try approach B",
            "supported",
            "passed test",
        )
        .await
        .unwrap();
    store
        .add_decision(&task.id, "Use WAL", "Allows concurrent readers")
        .await
        .unwrap();
    store
        .upsert_work_unit(&task.id, "wu_1", "Implement read pool", "done")
        .await
        .unwrap();
    store
        .insert_run("run_1", &task.id, 1, "agent", "done")
        .await
        .unwrap();
    store
        .finish_run(
            "run_1",
            "done",
            Some(0),
            "completed run",
            "tree1",
            "",
            Some("passed"),
            0.12,
            0,
        )
        .await
        .unwrap();
    store
        .save_verification(&VerificationRecord {
            id: "ver_1".into(),
            task_id: task.id.clone(),
            run_id: Some("run_1".into()),
            attempt: 1,
            status: "passed".into(),
            commands: vec!["cargo test".into()],
            tree_hash: "tree1".into(),
            baseline_tree_hash: "base0".into(),
            protected_violations: vec![],
            log_digest: json!({ "summary": "all green" }),
            log_artifact_id: None,
            created_at: now_ms(),
        })
        .await
        .unwrap();
    store
        .enqueue_steer(&task.id, "focus on perf", "next")
        .await
        .unwrap();
    store
        .insert_mobile_run(
            "mrun_1",
            &task.id,
            "ios",
            "sim-1",
            "passed",
            "ok",
            &json!({ "id": "mrun_1", "status": "passed" }),
        )
        .await
        .unwrap();

    // Create 1 open gate FIRST, then 105 resolved gates AFTER it.
    // With the old Rust-side filter over `LIMIT 100`, the older open gate would have been hidden!
    // With SQL-side `WHERE status = 'open'`, it MUST still be returned.
    let (open_gate, _) = store
        .create_gate(
            Some(task.id.clone()),
            "permission",
            "Approve deploy",
            "needs approval",
            "high",
            &json!({ "op": "deploy" }),
            vec![GateChoice {
                id: "approve".into(),
                label: "Approve".into(),
                rule_prefixes: Vec::new(),
            }],
            Some("approve".into()),
            json!({}),
            None,
        )
        .await
        .unwrap();

    for i in 0..105 {
        let (g, _) = store
            .create_gate(
                Some(task.id.clone()),
                "permission",
                &format!("Old gate {}", i),
                "summary",
                "low",
                &json!({ "i": i }),
                vec![GateChoice {
                    id: "ok".into(),
                    label: "OK".into(),
                    rule_prefixes: Vec::new(),
                }],
                Some("ok".into()),
                json!({}),
                None,
            )
            .await
            .unwrap();
        store
            .resolve_gate(&GateResolveRequest {
                gate_id: g.id,
                choice: "ok".into(),
                note: None,
                expected_revision: None,
                action_digest: None,
                idempotency_key: None,
            })
            .await
            .unwrap();
    }

    // Verify build_mission snapshot matches individual queries + SQL open-gate filter.
    let mission = build_mission(&state, &task.id, true).await.unwrap();
    assert_eq!(mission["task"]["id"], task.id);
    assert_eq!(mission["hypotheses"].as_array().unwrap().len(), 2);
    assert_eq!(mission["decisions"].as_array().unwrap().len(), 1);
    assert_eq!(mission["workUnits"].as_array().unwrap().len(), 1);
    assert_eq!(mission["verifications"].as_array().unwrap().len(), 1);
    assert_eq!(mission["runs"].as_array().unwrap().len(), 1);
    assert_eq!(mission["runs"][0]["verification"]["status"], "passed");
    assert_eq!(mission["steerQueue"]["queuedCount"], 1);
    assert_eq!(mission["mobileRuns"].as_array().unwrap().len(), 1);
    let open_gates = mission["openGates"].as_array().unwrap();
    assert_eq!(open_gates.len(), 1);
    assert_eq!(open_gates[0]["id"], open_gate.id);

    // Verify build_overview snapshot returns task and open gate.
    let overview = build_overview(&state, 50, true).await;
    assert_eq!(overview["missions"].as_array().unwrap().len(), 1);
    assert_eq!(overview["openGates"].as_array().unwrap().len(), 1);
    assert_eq!(overview["openGates"][0]["id"], open_gate.id);

    // Verify build_capsule omitted_count cap at 500 matches events_after(..., 0, 500).
    // Insert 550 events for this task in one transaction so total > 500.
    let batch: Vec<workstation_application::OutboxEvent> = (1..=550)
        .map(|_| workstation_application::OutboxEvent {
            task_id: Some(task.id.clone()),
            run_id: None,
            kind: "agent_message".into(),
            payload: json!({}).into(),
        })
        .collect();
    store.append_events_batch(batch, false).await.unwrap();

    let cap = build_capsule(store, &task, "acp-v1").await;
    // 500 capped events - 40 kept = 460 omitted
    assert_eq!(cap.omitted_count, 460);
    assert_eq!(cap.capsule["omittedCount"], 460);
    assert_eq!(
        cap.capsule["rejectedHypotheses"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        cap.capsule["supportedHypotheses"].as_array().unwrap().len(),
        1
    );

    state.store.db.close().await;
}
