use serde_json::{Value, json};
use std::sync::Arc;
use workstation_application::{ActorContext, AppError, EventBroadcaster, InstanceGraphAppService};
use workstation_domain::{DomainError, WorkflowNodeSpec, WorkflowSpec};
use workstation_infrastructure::{Db, SqliteUnitOfWork};
use workstation_protocol::{
    ApplyGraphRequest, EventEnvelope, TaskDonePayload, WireErrorPayload, WorkflowMutateRequest,
};
use workstation_server::store::Store;

struct HubBus(Arc<workstation_server::hub::Hub>);
impl EventBroadcaster for HubBus {
    fn broadcast(&self, ev: &EventEnvelope) {
        self.0.publish_event(ev.clone());
    }
}

async fn setup_workflow_store() -> (
    tempfile::TempDir,
    Store,
    Arc<workstation_server::hub::Hub>,
    String,
) {
    let tmp = tempfile::tempdir().unwrap();
    let db = Db::open(&tmp.path().join("workstation.db")).await.unwrap();
    let hub = Arc::new(workstation_server::hub::Hub::new());
    let store = Store::new(db, hub.clone());
    let req = workstation_server::types::LaunchRequest {
        goal: "契约测试".into(),
        title: Some("契约测试".into()),
        mode: Some("workflow".into()),
        cwd: None,
        driver_kind: None,
        isolation_mode: None,
        autonomy_profile: None,
        verify_commands: vec![],
        protected_paths: vec![],
        acceptance_contract: None,
        budget_usd: None,
        max_attempts: None,
        idempotency_key: None,
        auto_start: false,
        parent_task_id: None,
        pool_slot_id: None,
        driver_command: None,
        model: None,
        reasoning_effort: None,
        mobile: None,
        workflow_spec: None,
        template_id: None,
        mcp_servers: vec![],
        template_version: None,
        workflow_layout: None,
        plan_mode: false,
        attachments: vec![],
    };
    let (task, _) = store.create_task(&req, "workflow").await.unwrap();
    let spec = base_spec();
    store
        .set_task_workflow_spec(&task.id, &serde_json::to_string(&spec).unwrap())
        .await
        .unwrap();
    for n in &spec.nodes {
        store
            .upsert_workflow_node(
                &task.id,
                &n.id,
                &n.title,
                &n.kind,
                "pending",
                None,
                "",
                Some(0),
            )
            .await
            .unwrap();
    }
    store
        .record_initial_workflow_graph_version(&task.id, &spec, "test", "init")
        .await
        .unwrap();
    (tmp, store, hub, task.id)
}

fn node(id: &str) -> WorkflowNodeSpec {
    WorkflowNodeSpec {
        id: id.into(),
        title: format!("节点 {}", id),
        kind: "command".into(),
        goal: None,
        cwd: None,
        driver_kind: None,
        isolation_mode: None,
        verify_commands: vec![],
        command: Some("echo hi".into()),
        mobile: None,
        depends_on: vec![],
        optional: None,
        timeout_sec: Some(60),
        autonomy_profile: None,
        protected_paths: vec![],
        locked: None,
        origin: None,
        notes: None,
        auto_retry: None,
        on_failure: None,
    }
}

fn base_spec() -> WorkflowSpec {
    WorkflowSpec {
        name: Some("contract".into()),
        max_parallel: Some(2),
        graph_version: 1,
        nodes: vec![node("a"), node("b")],
    }
}

fn make_service(
    store: &Store,
    hub: &Arc<workstation_server::hub::Hub>,
) -> InstanceGraphAppService<SqliteUnitOfWork> {
    let uow = SqliteUnitOfWork::new(store.db.clone(), Arc::new(HubBus(hub.clone())));
    InstanceGraphAppService::new(uow, Arc::new(workstation_infrastructure::SystemClock))
}

#[test]
fn domain_error_maps_to_rpc_with_structured_details_and_safe_retryable() {
    let de = DomainError::VersionConflict {
        expected: 3,
        actual: 5,
    };
    let rpc = workstation_server::types::RpcError::from(de);
    assert_eq!(rpc.code, "VERSION_CONFLICT");
    assert!(!rpc.retryable);
    assert_eq!(rpc.details.as_deref().unwrap()["expected"], json!(3));
    assert_eq!(rpc.details.as_deref().unwrap()["actual"], json!(5));
    let v = rpc.to_value();
    assert_eq!(v["domainCode"], json!("VERSION_CONFLICT"));
    assert_eq!(v["details"]["actual"], json!(5));
    let frame = workstation_server::ndjson::response_err_rpc(&json!(7), &rpc);
    assert_eq!(frame["id"], json!(7));
    assert_eq!(frame["error"]["details"]["expected"], json!(3));

    let internal = workstation_server::types::RpcError::internal("unexpected bug");
    assert!(
        !internal.retryable,
        "internal errors must NOT default to retryable=true"
    );

    let val_err = DomainError::invalid("命令不能为空");
    let we = WireErrorPayload::from_domain(&val_err);
    assert_eq!(we.code, "INVALID_INPUT");
    assert!(!we.retryable);
    assert_eq!(we.to_value()["details"]["code"], json!("INVALID_INPUT"));

    let busy = DomainError::StorageBusy { backoff_ms: 150 };
    assert!(busy.retryable());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn update_node_field_patch_clears_timeout_and_mobile() {
    let mut n = node("m");
    n.kind = "mobile".into();
    n.timeout_sec = Some(300);
    n.mobile = Some(workstation_domain::MobileVerifySpec {
        platform: "ios".into(),
        ..Default::default()
    });
    let spec = WorkflowSpec {
        name: Some("m".into()),
        max_parallel: Some(1),
        graph_version: 1,
        nodes: vec![n],
    };
    let cur: std::collections::HashMap<String, workstation_domain::planner::NodeRuntimeInfo> =
        std::collections::HashMap::new();

    // 1. explicit null clears timeoutSec
    let op1: workstation_domain::GraphOp = serde_json::from_value(json!({
        "op": "updateNode", "nodeId": "m", "patch": { "timeoutSec": null, "mobile": null }
    }))
    .unwrap();
    let p1 = workstation_domain::planner::plan_graph_mutation(&spec, &cur, &[op1]).unwrap();
    assert_eq!(
        p1.next_spec.nodes[0].timeout_sec, None,
        "explicit null timeoutSec must clear to None"
    );
    assert!(
        p1.next_spec.nodes[0].mobile.is_none(),
        "null mobile must clear to None"
    );

    // 2. tagged FieldPatch forms also work and Keep is not a mutation
    let mut n2 = node("m");
    n2.timeout_sec = Some(120);
    let spec2 = WorkflowSpec {
        name: Some("m".into()),
        max_parallel: Some(1),
        graph_version: 2,
        nodes: vec![n2],
    };
    let op_keep: workstation_domain::GraphOp = serde_json::from_value(json!({
        "op": "updateNode", "nodeId": "m", "patch": { "timeoutSec": { "op": "keep" } }
    }))
    .unwrap();
    let pk = workstation_domain::planner::plan_graph_mutation(&spec2, &cur, &[op_keep]).unwrap();
    assert_eq!(pk.next_spec.nodes[0].timeout_sec, Some(120));

    let op_clear: workstation_domain::GraphOp = serde_json::from_value(json!({
        "op": "updateNode", "nodeId": "m", "patch": { "timeoutSec": { "op": "clear" } }
    }))
    .unwrap();
    let pc = workstation_domain::planner::plan_graph_mutation(&spec2, &cur, &[op_clear]).unwrap();
    assert_eq!(pc.next_spec.nodes[0].timeout_sec, None);

    let op_set: workstation_domain::GraphOp = serde_json::from_value(json!({
        "op": "updateNode", "nodeId": "m", "patch": { "timeoutSec": { "op": "set", "value": 240 } }
    }))
    .unwrap();
    let ps = workstation_domain::planner::plan_graph_mutation(&spec2, &cur, &[op_set]).unwrap();
    assert_eq!(ps.next_spec.nodes[0].timeout_sec, Some(240));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uow_outbox_broadcasts_after_commit_and_envelope_has_schema_version() {
    let (_tmp, store, hub, tid) = setup_workflow_store().await;
    let mut rx = hub.event_tx.subscribe();
    let svc = make_service(&store, &hub);

    // No-op mutation emits zero events and bumps no version.
    let noop_out = svc
        .mutate(
            WorkflowMutateRequest {
                task_id: tid.clone(),
                ops: vec![],
                expected_graph_version: Some(1),
                idempotency_key: None,
                actor: Some("local-user".into()),
                reason: Some("empty".into()),
            },
            &ActorContext::from_actor_id("local-user"),
        )
        .await;
    assert!(noop_out.is_err(), "empty ops rejected as InvalidInput");

    let ok_out = svc
        .mutate(
            WorkflowMutateRequest {
                task_id: tid.clone(),
                ops: vec![serde_json::from_value(
                    json!({ "op": "updateNode", "nodeId": "a", "patch": { "timeoutSec": null } }),
                )
                .unwrap()],
                expected_graph_version: Some(1),
                idempotency_key: Some("uow-1".into()),
                actor: Some("local-user".into()),
                reason: Some("clear timeout".into()),
            },
            &ActorContext::from_actor_id("local-user"),
        )
        .await
        .unwrap();
    assert_eq!(ok_out.result["graphVersion"], json!(2));

    // Outbox event is both persisted in DB and broadcast after commit with schemaVersion=1.
    let ev: std::sync::Arc<EventEnvelope> =
        tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
    assert_eq!(ev.kind, "workflow_graph_mutated");
    assert_eq!(ev.schema_version, 1);
    let ev_json = serde_json::to_value(ev.as_ref()).unwrap();
    assert_eq!(ev_json["schemaVersion"], json!(1));

    let app_err = svc
        .mutate(
            WorkflowMutateRequest {
                task_id: tid.clone(),
                ops: vec![serde_json::from_value(
                    json!({ "op": "updateNode", "nodeId": "a", "patch": { "timeoutSec": 300 } }),
                )
                .unwrap()],
                expected_graph_version: Some(1),
                idempotency_key: Some("uow-cas".into()),
                actor: Some("local-user".into()),
                reason: Some("stale CAS".into()),
            },
            &ActorContext::from_actor_id("local-user"),
        )
        .await
        .unwrap_err();
    if let AppError::Domain(d) = &app_err {
        assert!(!d.retryable());
        assert_eq!(d.details_value()["expected"], json!(1));
        assert_eq!(d.details_value()["actual"], json!(2));
    } else {
        panic!("expected DomainError::VersionConflict");
    }

    // CAS conflict rollback must NOT emit a workflow_graph_mutated event.
    let no_ev = tokio::time::timeout(std::time::Duration::from_millis(150), rx.recv()).await;
    assert!(
        no_ev.is_err(),
        "rolled back transaction must not broadcast outbox events"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idempotency_table_survives_100_version_snapshot_pruning() {
    let (_tmp, store, hub, tid) = setup_workflow_store().await;
    let svc = make_service(&store, &hub);
    let actor = ActorContext::from_actor_id("local-user");

    let first = svc.mutate(WorkflowMutateRequest {
        task_id: tid.clone(),
        ops: vec![serde_json::from_value(json!({ "op": "addNode", "node": { "id": "first_extra", "title": "first", "kind": "command", "command": "true" } })).unwrap()],
        expected_graph_version: Some(1), idempotency_key: Some("durable-idem-1".into()),
        actor: Some("local-user".into()), reason: None,
    }, &actor).await.unwrap();
    assert_eq!(first.result["graphVersion"], json!(2));

    // Perform 110 more distinct mutations to push v2 out of the 100-version retention window.
    for i in 0..110 {
        let out = svc.mutate(WorkflowMutateRequest {
            task_id: tid.clone(),
            ops: vec![serde_json::from_value(json!({ "op": "updateNode", "nodeId": "a", "patch": { "notes": format!("rev-{}", i) } })).unwrap()],
            expected_graph_version: None, idempotency_key: None,
            actor: Some("local-user".into()), reason: None,
        }, &actor).await.unwrap();
        assert!(!out.result["idempotentReplay"].as_bool().unwrap());
    }

    let versions = store.list_workflow_graph_history(&tid, 200).await.unwrap();
    assert!(
        versions.versions.len() <= 100,
        "history snapshot rows pruned to <=100, got {}",
        versions.versions.len()
    );

    // Replaying the original idempotency key MUST still return idempotentReplay=true and NOT create a new version.
    let before_gv = store.get_workflow_graph_version(&tid).await;
    let replay = svc.mutate(WorkflowMutateRequest {
        task_id: tid.clone(),
        ops: vec![serde_json::from_value(json!({ "op": "addNode", "node": { "id": "first_extra", "title": "first", "kind": "command", "command": "true" } })).unwrap()],
        expected_graph_version: Some(999), idempotency_key: Some("durable-idem-1".into()),
        actor: Some("local-user".into()), reason: None,
    }, &actor).await.unwrap();
    assert_eq!(replay.result["idempotentReplay"], json!(true));
    assert_eq!(replay.result["graphVersion"], json!(2));
    assert_eq!(
        store.get_workflow_graph_version(&tid).await,
        before_gv,
        "late replay after snapshot pruning must be a pure replay without new version"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn app_service_agent_force_policy_and_task_done_payload_shape() {
    let (_tmp, store, hub, tid) = setup_workflow_store().await;
    let svc = make_service(&store, &hub);
    let agent = ActorContext::from_actor_id("agent-omp");
    let err = svc
        .apply_spec(
            ApplyGraphRequest {
                task_id: tid.clone(),
                spec: base_spec(),
                expected_graph_version: Some(1),
                idempotency_key: None,
                actor: Some("agent-omp".into()),
                reason: None,
                layout: None,
                start: false,
                reset_done_node_ids: vec![],
                reset_changed_done: false,
                force_locked: true,
                cancel_node_ids: vec![],
                detach_removed: false,
            },
            &agent,
        )
        .await
        .expect_err("agent forceLocked must be denied");
    match err {
        AppError::Domain(DomainError::PolicyDenied { .. }) => {}
        other => panic!("expected PolicyDenied, got {:?}", other),
    }

    store
        .append_task_done(
            &tid,
            None,
            TaskDonePayload::new("已完成")
                .with_graph_version(3)
                .with_tree_hash("abc123"),
        )
        .await
        .unwrap();
    let evs = store.recent_events(&tid, 50).await;
    let td = evs
        .iter()
        .find(|e| e.kind == "task_done")
        .expect("task_done event exists");
    assert_eq!(td.schema_version, 1);
    let p = &td.payload;
    assert_eq!(p["summary"], json!("已完成"));
    assert_eq!(p["graphVersion"], json!(3));
    assert_eq!(p["treeHash"], json!("abc123"));
    assert!(p.get("verificationKind").is_none());
    let schemas = workstation_server::types::export_json_schemas();
    for key in [
        "domainError",
        "taskDonePayload",
        "fieldPatchTimeoutSec",
        "templateInput",
        "getGraphResp",
        "applyGraphRequest",
        "workflowDiffRequest",
        "mergeConflict",
        "capabilityManifest",
        "capabilityDescriptor",
        "driverDescriptor",
    ] {
        assert!(
            schemas.get(key).map(|v| !v.is_null()).unwrap_or(false),
            "missing schema {}",
            key
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn system_capabilities_rpc_reports_modules_and_drivers_over_uds() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixStream;

    let tmp = tempfile::tempdir().unwrap();
    let fake_omp = tmp.path().join("fake-omp");
    std::fs::write(&fake_omp, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake_omp, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    let sock = tmp.path().join("workstation.sock");
    let cfg = workstation_server::ServerConfig {
        home: tmp.path().to_path_buf(),
        socket_path: sock.clone(),
        omp_bin: Some(fake_omp.to_string_lossy().into_owned()),
        wss_bind: None,
        wss_plain_loopback: false,
        remote_enabled: false,
        tls_cert: None,
        tls_key: None,
        public_base_url: None,
        totp_secret_hex: None,
        allowed_workspace_roots: vec![],
        xcrun_bin: None,
        adb_bin: None,
        baguette_bin: None,
        ..Default::default()
    };
    let handle = workstation_server::server::start_server(cfg).await.unwrap();

    let stream = UnixStream::connect(&sock).await.unwrap();
    let (r, mut w) = tokio::io::split(stream);
    let mut lines = BufReader::new(r).lines();

    let req = json!({ "id": "cap-1", "method": "system.capabilities", "params": {} });
    w.write_all(format!("{}\n", req).as_bytes()).await.unwrap();
    let line = lines.next_line().await.unwrap().unwrap();
    let resp: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(resp["id"], json!("cap-1"));
    assert!(resp.get("error").is_none(), "unexpected error: {resp}");

    let manifest: workstation_protocol::CapabilityManifest =
        serde_json::from_value(resp["result"].clone()).expect("decode CapabilityManifest");
    assert_eq!(manifest.schema_version, 1);
    assert_eq!(manifest.protocol_version, 1);
    assert_eq!(manifest.engine, "rust-workstation-server");
    for cap in ["system", "task", "workflow", "mobile", "gitops"] {
        assert!(manifest.has_capability(cap), "missing capability {cap}");
    }
    assert!(manifest.supports_method("system.capabilities"));
    assert!(manifest.supports_method("workflow.applySpec"));
    assert!(manifest.supports_method("driver.list"));

    let omp = manifest.driver("omp-rpc").expect("omp-rpc driver");
    assert!(omp.available);
    assert_eq!(
        omp.binary_path.as_deref(),
        Some(fake_omp.to_string_lossy().as_ref())
    );
    let acp = manifest.driver("acp-v1").expect("acp alias lookup");
    assert_eq!(acp.id, "acp");
    assert!(acp.available);

    // Also verify driver.list stays backwards-compatible and registry-backed
    let req2 = json!({ "id": "drv-1", "method": "driver.list", "params": {} });
    w.write_all(format!("{}\n", req2).as_bytes()).await.unwrap();
    let line2 = lines.next_line().await.unwrap().unwrap();
    let resp2: Value = serde_json::from_str(&line2).unwrap();
    let drivers = resp2["result"]["drivers"].as_array().unwrap();
    assert_eq!(drivers.len(), 2);
    assert_eq!(drivers[0]["kind"], json!("omp-rpc"));
    assert_eq!(drivers[0]["available"], json!(true));
    assert_eq!(drivers[1]["kind"], json!("acp-v1"));

    handle.shutdown().await;
}

#[test]
fn server_rpc_adapters_are_thin_and_delegate_to_app_runtime() {
    let server_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/server");
    let dispatch_files = [
        "workflow.rs",
        "task.rs",
        "mobile.rs",
        "system.rs",
        "gitops.rs",
    ];

    for file in dispatch_files {
        let path = server_dir.join(file);
        let src = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {}", path.display(), e));
        let prod = src.split("#[cfg(test)]").next().unwrap_or(&src);

        assert!(
            !prod.contains("state.store"),
            "{} non-test code must not access state.store directly",
            file
        );
        assert!(
            !prod.contains("tokio::spawn"),
            "{} non-test code must not call tokio::spawn directly",
            file
        );

        let lines: Vec<&str> = prod.lines().collect();
        let match_idx = lines
            .iter()
            .position(|l| l.trim().starts_with("match method {"))
            .unwrap_or_else(|| panic!("{} missing `match method {{` block", file));

        let mut i = match_idx + 1;
        let mut arm_count = 0usize;
        let mut depth: i32 = 1;
        while i < lines.len() && depth > 0 {
            let trimmed = lines[i].trim();
            if depth == 1 && trimmed.starts_with('"') && trimmed.contains("=>") {
                arm_count += 1;
                let arm_header = trimmed;
                let mut non_empty = 0usize;
                let mut arm_body = String::new();
                loop {
                    let cur = lines[i].trim();
                    if !cur.is_empty() {
                        non_empty += 1;
                    }
                    arm_body.push_str(cur);
                    arm_body.push('\n');
                    for ch in cur.chars() {
                        match ch {
                            '{' => depth += 1,
                            '}' => depth -= 1,
                            _ => {}
                        }
                    }
                    let ends_arm = depth == 1 && (cur.ends_with(',') || cur.ends_with('}'));
                    i += 1;
                    if ends_arm || i >= lines.len() || depth == 0 {
                        break;
                    }
                }
                assert!(
                    non_empty <= 18,
                    "{} arm `{}` has {} non-empty lines (max 18)",
                    file,
                    arm_header,
                    non_empty
                );
                assert!(
                    arm_body.contains("app_runtime"),
                    "{} arm `{}` must delegate to state.app_runtime",
                    file,
                    arm_header
                );
            } else {
                for ch in trimmed.chars() {
                    match ch {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                }
                i += 1;
            }
        }
        assert!(
            arm_count > 0,
            "{} must have at least one RPC method arm",
            file
        );
    }

    fn collect_rs_sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        if dir.is_dir() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    collect_rs_sources(&path, out);
                } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
                    && path.file_name().and_then(|n| n.to_str()) != Some("tests.rs")
                {
                    out.push(path);
                }
            }
        }
    }
    let mut bridge_files = vec![server_dir.join("bridge_subscriptions.rs")];
    collect_rs_sources(&server_dir.join("bridge_subscriptions"), &mut bridge_files);
    bridge_files.sort();
    let mut bridge_prod = String::new();
    for path in &bridge_files {
        let src = std::fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("failed to read {}: {}", path.display(), e));
        bridge_prod.push_str(src.split("#[cfg(test)]").next().unwrap_or(&src));
        bridge_prod.push('\n');
    }
    assert!(
        !bridge_prod.contains("state.store"),
        "bridge_subscriptions.rs non-test code must not access state.store directly"
    );
    assert!(
        !bridge_prod.contains("tokio::spawn"),
        "bridge_subscriptions.rs non-test code must not call tokio::spawn directly"
    );
    assert!(
        bridge_prod.contains("app_runtime"),
        "bridge_subscriptions.rs must delegate snapshot/replay queries to state.app_runtime"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn workflow_rollback_rejects_unauthorized_remote_overrides_and_allows_local() {
    let (_tmp, store, hub, tid) = setup_workflow_store().await;
    let svc = make_service(&store, &hub);
    let local = ActorContext::from_transport("local-user", true, vec!["local:all".into()]);
    let remote = ActorContext::from_transport("remote-user", false, vec!["task:submit".into()]);

    // v1 has `command` nodes (`a` and `b`). Apply a safe v2 with only an `agent` node.
    let mut safe_node = node("safe_agent");
    safe_node.kind = "agent".into();
    safe_node.command = None;
    safe_node.goal = Some("summarize repo".into());
    let v2_spec = WorkflowSpec {
        name: Some("safe-v2".into()),
        max_parallel: Some(1),
        graph_version: 2,
        nodes: vec![safe_node],
    };
    let applied = svc
        .apply_spec(
            ApplyGraphRequest {
                task_id: tid.clone(),
                spec: v2_spec,
                expected_graph_version: Some(1),
                idempotency_key: Some("apply-safe-v2".into()),
                actor: Some("local-user".into()),
                reason: Some("move to safe agent node".into()),
                layout: None,
                start: false,
                reset_done_node_ids: vec![],
                reset_changed_done: false,
                force_locked: false,
                cancel_node_ids: vec![],
                detach_removed: false,
            },
            &local,
        )
        .await
        .unwrap();
    assert_eq!(applied.result["graphVersion"], json!(2));

    // Remote actor must NOT be able to roll back to v1 because v1 contains `command` nodes.
    let err = svc
        .rollback(
            workstation_application::WorkflowRollbackRequest {
                task_id: tid.clone(),
                target_graph_version: 1,
                expected_graph_version: Some(2),
                start: false,
                reset_done_node_ids: vec![],
                force_locked: false,
            },
            &remote,
        )
        .await
        .expect_err("remote rollback to command-node snapshot must be denied");
    assert_eq!(err.rpc_code(), "POLICY_DENIED");
    assert_eq!(err.reason_code(), Some("local_only"));
    assert_eq!(
        store.get_workflow_graph_version(&tid).await,
        2,
        "denied remote rollback must not advance graphVersion"
    );

    // Local actor CAN roll back to v1.
    let rolled = svc
        .rollback(
            workstation_application::WorkflowRollbackRequest {
                task_id: tid.clone(),
                target_graph_version: 1,
                expected_graph_version: Some(2),
                start: false,
                reset_done_node_ids: vec![],
                force_locked: false,
            },
            &local,
        )
        .await
        .unwrap();
    assert_eq!(rolled.result["graphVersion"], json!(3));
    assert_eq!(store.get_workflow_graph_version(&tid).await, 3);
}
