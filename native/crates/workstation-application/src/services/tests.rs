use super::tx::GRAPH_IDEM_SCOPE;
use super::{DiffGraphQuery, InstanceGraphAppService, TemplateAppService};
use crate::error::AppError;
use crate::policy::ActorContext;
use crate::ports::TaskHeader;
use crate::test_support::{FakeClock, FakeTemplateGateway, FakeUnitOfWork, block_on};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use workstation_domain::planner::NodeRuntimeInfo;
use workstation_domain::{DomainError, GraphOp, WorkflowNodeSpec, WorkflowSpec};
use workstation_protocol::{
    ApplyGraphRequest, SaveLayoutRequest, TemplateInput, WorkflowMutateRequest,
};

fn make_node(id: &str) -> WorkflowNodeSpec {
    WorkflowNodeSpec {
        id: id.into(),
        title: format!("Node {id}"),
        kind: "command".into(),
        goal: None,
        cwd: None,
        driver_kind: None,
        isolation_mode: None,
        verify_commands: vec![],
        command: Some("echo ok".into()),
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

fn base_spec(graph_version: i64) -> WorkflowSpec {
    WorkflowSpec {
        name: Some("wf".into()),
        max_parallel: Some(2),
        graph_version,
        nodes: vec![make_node("a"), make_node("b")],
    }
}

fn seed_workflow_task(
    uow: &FakeUnitOfWork,
    task_id: &str,
    graph_version: i64,
    spec: Option<&WorkflowSpec>,
) {
    uow.with_state(|st| {
        st.tasks.insert(
            task_id.into(),
            TaskHeader {
                id: task_id.into(),
                mode: "workflow".into(),
                status: "waiting_gate".into(),
                objective: "test objective".into(),
                graph_version,
            },
        );
        if let Some(s) = spec {
            let s_json = serde_json::to_string(s).unwrap();
            st.specs.insert(task_id.into(), s_json);
            st.version_specs.insert(
                (task_id.into(), graph_version),
                serde_json::to_value(s).unwrap(),
            );
            let mut rows = HashMap::new();
            for n in &s.nodes {
                rows.insert(
                    n.id.clone(),
                    NodeRuntimeInfo {
                        status: "pending".into(),
                        attempt: 0,
                        summary: String::new(),
                        child_task_id: None,
                    },
                );
            }
            st.runtime_states.insert(task_id.into(), rows);
        }
    });
}

fn apply_req(task_id: &str, spec: WorkflowSpec) -> ApplyGraphRequest {
    ApplyGraphRequest {
        task_id: task_id.into(),
        spec,
        expected_graph_version: None,
        idempotency_key: None,
        actor: None,
        reason: None,
        layout: None,
        start: true,
        reset_done_node_ids: vec![],
        reset_changed_done: false,
        force_locked: false,
        cancel_node_ids: vec![],
        detach_removed: false,
    }
}

fn make_graph_service(
    now_ms: i64,
) -> (Arc<FakeUnitOfWork>, InstanceGraphAppService<FakeUnitOfWork>) {
    let uow = Arc::new(FakeUnitOfWork::new());
    let svc = InstanceGraphAppService::new(uow.clone(), Arc::new(FakeClock::new(now_ms)));
    (uow, svc)
}

#[test]
fn apply_spec_denies_force_locked_for_agent_and_remote_user_but_allows_local() {
    let (uow, svc) = make_graph_service(1_000);
    let mut locked_spec = base_spec(1);
    locked_spec.nodes[1].locked = Some(true);
    seed_workflow_task(&uow, "t-1", 1, Some(&locked_spec));

    let mut target = locked_spec.clone();
    target.nodes.retain(|n| n.id != "b");

    for actor_id in ["agent-1", "remote-mobile"] {
        let mut req = apply_req("t-1", target.clone());
        req.force_locked = true;
        let err =
            block_on(svc.apply_spec(req, &ActorContext::from_actor_id(actor_id))).unwrap_err();
        assert!(
            matches!(err, AppError::Domain(DomainError::PolicyDenied { .. })),
            "expected PolicyDenied for {actor_id}, got {err:?}"
        );
    }
    assert!(uow.snapshot().outbox_events.is_empty());

    let mut req = apply_req("t-1", target);
    req.force_locked = true;
    let out = block_on(svc.apply_spec(req, &ActorContext::from_actor_id("local-user")))
        .expect("local-user should be allowed to force_locked");
    assert_eq!(out.result["graphVersion"], json!(2));
    assert_eq!(out.result["applied"], json!(true));
}

#[test]
fn apply_spec_rejects_missing_task_and_non_workflow_mode() {
    let (uow, svc) = make_graph_service(1_000);
    let actor = ActorContext::from_actor_id("local-user");

    let err = block_on(svc.apply_spec(apply_req("missing", base_spec(1)), &actor)).unwrap_err();
    assert!(matches!(
        err,
        AppError::Domain(DomainError::NotFound { .. })
    ));

    uow.with_state(|st| {
        st.tasks.insert(
            "single-1".into(),
            TaskHeader {
                id: "single-1".into(),
                mode: "single".into(),
                status: "ready".into(),
                objective: "obj".into(),
                graph_version: 1,
            },
        );
    });
    let err = block_on(svc.apply_spec(apply_req("single-1", base_spec(1)), &actor)).unwrap_err();
    assert!(matches!(
        err,
        AppError::Domain(DomainError::InvalidInput { .. })
    ));
}

#[test]
fn apply_spec_rejects_version_conflict_and_rolls_back() {
    let (uow, svc) = make_graph_service(2_000);
    let spec = base_spec(3);
    seed_workflow_task(&uow, "t-cas", 3, Some(&spec));

    let mut target = spec.clone();
    target.nodes.push(make_node("c"));
    let mut req = apply_req("t-cas", target);
    req.expected_graph_version = Some(2);

    let err =
        block_on(svc.apply_spec(req, &ActorContext::from_actor_id("local-user"))).unwrap_err();
    assert_eq!(
        err,
        AppError::Domain(DomainError::VersionConflict {
            expected: 2,
            actual: 3,
        })
    );
    let snap = uow.snapshot();
    assert_eq!(snap.tasks["t-cas"].graph_version, 3);
    assert!(snap.outbox_events.is_empty());
    assert!(snap.inserted_versions.is_empty());
}

#[test]
fn apply_spec_idempotent_replay_backfills_missing_spec_and_layout() {
    let (uow, svc) = make_graph_service(3_000);
    let spec = base_spec(2);
    seed_workflow_task(&uow, "t-idem", 2, Some(&spec));
    uow.with_state(|st| {
        st.layouts.insert(
            "t-idem".into(),
            json!({ "a": { "x": 10, "y": 20 } }).to_string(),
        );
        // Stored snapshot missing both spec and layout
        st.idempotency.insert(
            (GRAPH_IDEM_SCOPE.into(), "t-idem".into(), "k-no-spec".into()),
            json!({ "graphVersion": 2, "previousVersion": 1 }).to_string(),
        );
        // Stored snapshot has spec but is missing layout
        st.idempotency.insert(
            (
                GRAPH_IDEM_SCOPE.into(),
                "t-idem".into(),
                "k-no-layout".into(),
            ),
            json!({
                "graphVersion": 2,
                "previousVersion": 1,
                "spec": serde_json::to_value(&spec).unwrap()
            })
            .to_string(),
        );
    });

    let actor = ActorContext::from_actor_id("local-user");

    let mut req1 = apply_req("t-idem", spec.clone());
    req1.idempotency_key = Some("k-no-spec".into());
    let out1 = block_on(svc.apply_spec(req1, &actor)).unwrap();
    assert_eq!(out1.result["idempotentReplay"], json!(true));
    assert_eq!(out1.result["taskId"], json!("t-idem"));
    assert_eq!(out1.result["parentShouldRun"], json!(false));
    assert_eq!(out1.result["shouldStartLoop"], json!(false));
    assert_eq!(out1.result["rewiredEdges"], json!([]));
    assert_eq!(out1.result["warnings"], json!([]));
    assert_eq!(out1.result["spec"]["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(out1.result["layout"], json!({ "a": { "x": 10, "y": 20 } }));
    assert!(!out1.should_spawn);

    let mut req2 = apply_req("t-idem", spec);
    req2.idempotency_key = Some("k-no-layout".into());
    let out2 = block_on(svc.apply_spec(req2, &actor)).unwrap();
    assert_eq!(out2.result["idempotentReplay"], json!(true));
    assert_eq!(out2.result["layout"], json!({ "a": { "x": 10, "y": 20 } }));
    assert!(uow.snapshot().outbox_events.is_empty());
}

#[test]
fn apply_spec_detects_noop_without_bumping_version_or_emitting_events() {
    let (uow, svc) = make_graph_service(4_000);
    let spec = base_spec(4);
    seed_workflow_task(&uow, "t-noop", 4, Some(&spec));
    uow.with_state(|st| {
        st.layouts.insert(
            "t-noop".into(),
            json!({ "a": { "x": 1, "y": 2 } }).to_string(),
        );
    });

    let mut req = apply_req("t-noop", spec);
    req.layout = Some(json!({ "a": { "x": 1, "y": 2 } }));
    let out = block_on(svc.apply_spec(req, &ActorContext::from_actor_id("local-user"))).unwrap();
    assert_eq!(out.result["noop"], json!(true));
    assert_eq!(out.result["graphVersion"], json!(4));
    assert_eq!(out.result["previousVersion"], json!(4));
    assert!(!out.should_spawn);

    let snap = uow.snapshot();
    assert_eq!(snap.tasks["t-noop"].graph_version, 4);
    assert!(snap.inserted_versions.is_empty());
    assert!(snap.outbox_events.is_empty());
}

#[test]
fn apply_spec_cancels_waiting_gates_prunes_history_and_handles_revive_vs_clear() {
    let (uow, svc) = make_graph_service(5_000);
    let spec = base_spec(105);
    seed_workflow_task(&uow, "t-gate", 105, Some(&spec));
    uow.with_state(|st| {
        st.runtime_states
            .get_mut("t-gate")
            .unwrap()
            .get_mut("b")
            .unwrap()
            .status = "waiting_gate".into();
        st.open_gates.insert(
            ("t-gate".into(), "b".into()),
            vec!["gate-1".into(), "gate-2".into()],
        );
    });

    // Remove waiting_gate node "b" and add node "c" with start=false -> clears waiting gate instead of reviving.
    let mut target = base_spec(105);
    target.nodes.retain(|n| n.id != "b");
    target.nodes.push(make_node("c"));
    let mut req = apply_req("t-gate", target.clone());
    req.start = false;
    req.reason = Some("remove gated node".into());

    let out = block_on(svc.apply_spec(req, &ActorContext::from_actor_id("local-user"))).unwrap();
    assert_eq!(out.result["graphVersion"], json!(106));
    assert_eq!(out.result["parentShouldRun"], json!(true));
    assert_eq!(out.result["shouldStartLoop"], json!(false));
    assert!(!out.should_spawn);

    let snap = uow.snapshot();
    assert_eq!(snap.pruned_history, vec![("t-gate".into(), 6, 5_000)]);
    assert!(snap.revived_tasks.is_empty());
    assert_eq!(snap.cleared_waiting_gates, vec!["t-gate".to_string()]);
    assert_eq!(snap.inserted_versions.len(), 1);
    assert_eq!(snap.inserted_versions[0].task_id, "t-gate");
    assert_eq!(snap.inserted_versions[0].graph_version, 106);
    assert_eq!(snap.inserted_versions[0].previous_version, 105);
    assert_eq!(snap.inserted_versions[0].actor, "local-user");
    assert_eq!(snap.inserted_versions[0].reason, "remove gated node");
    assert_eq!(snap.inserted_versions[0].now_ms, 5_000);

    let gate_events: Vec<_> = snap
        .outbox_events
        .iter()
        .filter(|e| e.kind == "gate_cancelled")
        .collect();
    assert_eq!(gate_events.len(), 2);
    assert_eq!(
        gate_events[0].payload,
        json!({ "gateId": "gate-1", "reason": "workflow_graph_mutation" })
    );
    assert_eq!(
        gate_events[1].payload,
        json!({ "gateId": "gate-2", "reason": "workflow_graph_mutation" })
    );
    assert!(
        snap.outbox_events
            .iter()
            .any(|e| e.kind == "workflow_graph_mutated")
    );

    // Now add node "d" with start=true -> revives task to ready.
    let mut target2 = target;
    target2.nodes.push(make_node("d"));
    let mut req2 = apply_req("t-gate", target2);
    req2.start = true;
    let out2 = block_on(svc.apply_spec(req2, &ActorContext::from_actor_id("local-user"))).unwrap();
    assert!(out2.should_spawn);
    assert_eq!(out2.result["shouldStartLoop"], json!(true));
    assert_eq!(uow.snapshot().revived_tasks, vec!["t-gate".to_string()]);
}

#[test]
fn mutate_rejects_empty_ops() {
    let (_uow, svc) = make_graph_service(1_000);
    let req = WorkflowMutateRequest {
        task_id: "t-1".into(),
        ops: vec![],
        expected_graph_version: Some(1),
        idempotency_key: None,
        actor: None,
        reason: None,
    };
    let err = block_on(svc.mutate(req, &ActorContext::from_actor_id("local-user"))).unwrap_err();
    assert!(matches!(
        err,
        AppError::Domain(DomainError::InvalidInput { .. })
    ));
}

#[test]
fn mutate_adds_node_revives_prunes_and_replays_idempotently() {
    let (uow, svc) = make_graph_service(9_000);
    let spec = base_spec(120);
    seed_workflow_task(&uow, "t-mut", 120, Some(&spec));
    let actor = ActorContext::from_actor_id("local-user");

    let req = WorkflowMutateRequest {
        task_id: "t-mut".into(),
        ops: vec![GraphOp::AddNode {
            node: Box::new(make_node("c")),
            insert_after: vec!["a".into()],
            before: vec![],
        }],
        expected_graph_version: Some(120),
        idempotency_key: Some("mut-idem-1".into()),
        actor: None,
        reason: Some("add step c".into()),
    };

    let out = block_on(svc.mutate(req.clone(), &actor)).unwrap();
    assert_eq!(out.result["graphVersion"], json!(121));
    assert_eq!(out.result["previousVersion"], json!(120));
    assert_eq!(out.result["idempotentReplay"], json!(false));
    assert!(out.should_spawn);

    let snap = uow.snapshot();
    assert_eq!(snap.revived_tasks, vec!["t-mut".to_string()]);
    assert_eq!(snap.pruned_history, vec![("t-mut".into(), 21, 9_000)]);
    assert_eq!(
        snap.inserted_versions[0].idem_key.as_deref(),
        Some("mut-idem-1")
    );
    assert_eq!(snap.outbox_events.len(), 1);
    assert_eq!(snap.outbox_events[0].kind, "workflow_graph_mutated");

    let replay = block_on(svc.mutate(req, &actor)).unwrap();
    assert_eq!(replay.result["idempotentReplay"], json!(true));
    assert_eq!(replay.result["graphVersion"], json!(121));
    assert!(!replay.should_spawn);
    assert_eq!(uow.snapshot().tasks["t-mut"].graph_version, 121);
}

#[test]
fn mutate_without_parent_should_run_clears_waiting_gate_and_cancels_open_gates() {
    let (uow, svc) = make_graph_service(10_000);
    let spec = base_spec(1);
    seed_workflow_task(&uow, "t-mut2", 1, Some(&spec));
    uow.with_state(|st| {
        st.runtime_states
            .get_mut("t-mut2")
            .unwrap()
            .get_mut("b")
            .unwrap()
            .status = "waiting_gate".into();
        st.open_gates
            .insert(("t-mut2".into(), "b".into()), vec!["g-99".into()]);
    });

    let req = WorkflowMutateRequest {
        task_id: "t-mut2".into(),
        ops: vec![GraphOp::CancelNode {
            node_id: "b".into(),
            remove: Some(false),
        }],
        expected_graph_version: Some(1),
        idempotency_key: None,
        actor: Some("desktop".into()),
        reason: Some("cancel gated node".into()),
    };

    let out = block_on(svc.mutate(req, &ActorContext::from_actor_id("desktop"))).unwrap();
    assert_eq!(out.result["graphVersion"], json!(2));
    assert!(!out.should_spawn);

    let snap = uow.snapshot();
    assert!(snap.revived_tasks.is_empty());
    assert_eq!(snap.cleared_waiting_gates, vec!["t-mut2".to_string()]);
    assert!(snap.outbox_events.iter().any(|e| {
        e.kind == "gate_cancelled"
            && e.payload == json!({ "gateId": "g-99", "reason": "workflow_graph_mutation" })
    }));
}

#[test]
fn diff_supports_direct_specs_and_requires_task_id_otherwise() {
    let (uow, svc) = make_graph_service(1_000);
    let b = base_spec(1);
    let mut t = base_spec(2);
    t.nodes.push(make_node("c"));

    let diff = block_on(svc.diff(DiffGraphQuery {
        task_id: None,
        base_spec: Some(b),
        target_spec: Some(t),
        base_graph_version: None,
        target_graph_version: None,
    }))
    .unwrap();
    assert_eq!(diff["addedNodes"], json!(["c"]));
    assert!(uow.snapshot().version_lookups.is_empty());

    let err = block_on(svc.diff(DiffGraphQuery {
        task_id: None,
        base_spec: None,
        target_spec: None,
        base_graph_version: None,
        target_graph_version: None,
    }))
    .unwrap_err();
    assert!(matches!(
        err,
        AppError::Domain(DomainError::InvalidInput { .. })
    ));
}

#[test]
fn diff_version_fallback_when_target_lt_or_eq_cur_gv() {
    let (uow, svc) = make_graph_service(1_000);
    let v1 = base_spec(1);
    let mut v2 = base_spec(2);
    v2.nodes.push(make_node("c"));
    let mut v3 = v2.clone();
    v3.graph_version = 3;
    v3.nodes.push(make_node("d"));

    seed_workflow_task(&uow, "t-diff", 3, Some(&v3));
    uow.with_state(|st| {
        st.version_specs
            .insert(("t-diff".into(), 1), serde_json::to_value(&v1).unwrap());
        st.version_specs
            .insert(("t-diff".into(), 2), serde_json::to_value(&v2).unwrap());
    });

    // target_gv == cur_gv (3) with base_gv omitted -> compares v2 vs v3
    let diff_cur = block_on(svc.diff(DiffGraphQuery {
        task_id: Some("t-diff".into()),
        base_spec: None,
        target_spec: None,
        base_graph_version: None,
        target_graph_version: None,
    }))
    .unwrap();
    assert_eq!(diff_cur["addedNodes"], json!(["d"]));

    // target_gv < cur_gv (2 < 3) with base_gv omitted -> base_gv falls back to target_gv (2)
    let diff_older = block_on(svc.diff(DiffGraphQuery {
        task_id: Some("t-diff".into()),
        base_spec: None,
        target_spec: None,
        base_graph_version: None,
        target_graph_version: Some(2),
    }))
    .unwrap();
    assert_eq!(diff_older["addedNodes"], json!([]));
    assert_eq!(diff_older["removedNodes"], json!([]));

    let lookups = uow.snapshot().version_lookups;
    assert_eq!(
        lookups,
        vec![
            ("t-diff".into(), 2, 3),
            ("t-diff".into(), 3, 3),
            ("t-diff".into(), 2, 3),
            ("t-diff".into(), 2, 3),
        ]
    );
}

#[test]
fn diff_errors_on_missing_snapshot_and_malformed_snapshot_json() {
    let (uow, svc) = make_graph_service(1_000);
    let v2 = base_spec(2);
    seed_workflow_task(&uow, "t-snap", 2, Some(&v2));

    // Base snapshot v1 missing
    let err = block_on(svc.diff(DiffGraphQuery {
        task_id: Some("t-snap".into()),
        base_spec: None,
        target_spec: None,
        base_graph_version: None,
        target_graph_version: Some(2),
    }))
    .unwrap_err();
    assert_eq!(
        err,
        AppError::Domain(DomainError::SnapshotNotFound {
            task_id: "t-snap".into(),
            graph_version: 1,
        })
    );

    // Target snapshot v99 missing
    uow.with_state(|st| {
        st.version_specs.insert(
            ("t-snap".into(), 1),
            serde_json::to_value(base_spec(1)).unwrap(),
        );
    });
    let err_target = block_on(svc.diff(DiffGraphQuery {
        task_id: Some("t-snap".into()),
        base_spec: None,
        target_spec: None,
        base_graph_version: Some(1),
        target_graph_version: Some(99),
    }))
    .unwrap_err();
    assert_eq!(
        err_target,
        AppError::Domain(DomainError::SnapshotNotFound {
            task_id: "t-snap".into(),
            graph_version: 99,
        })
    );

    // Malformed base snapshot JSON
    uow.with_state(|st| {
        st.version_specs
            .insert(("t-snap".into(), 1), json!({ "notAValidSpec": true }));
    });
    let err_bad_base = block_on(svc.diff(DiffGraphQuery {
        task_id: Some("t-snap".into()),
        base_spec: None,
        target_spec: None,
        base_graph_version: Some(1),
        target_graph_version: Some(2),
    }))
    .unwrap_err();
    assert!(matches!(
        err_bad_base,
        AppError::Domain(DomainError::InvalidInput { ref message, .. })
            if message.contains("baseSpec")
    ));

    // Malformed target snapshot JSON
    uow.with_state(|st| {
        st.version_specs.insert(
            ("t-snap".into(), 1),
            serde_json::to_value(base_spec(1)).unwrap(),
        );
        st.version_specs
            .insert(("t-snap".into(), 2), json!("broken"));
    });
    let err_bad_target = block_on(svc.diff(DiffGraphQuery {
        task_id: Some("t-snap".into()),
        base_spec: None,
        target_spec: None,
        base_graph_version: Some(1),
        target_graph_version: Some(2),
    }))
    .unwrap_err();
    assert!(matches!(
        err_bad_target,
        AppError::Domain(DomainError::InvalidInput { ref message, .. })
            if message.contains("targetSpec")
    ));
}

#[test]
fn template_service_forwards_create_template() {
    let gw = Arc::new(FakeTemplateGateway::new());
    let svc = TemplateAppService::new(gw.clone());
    let input = TemplateInput {
        name: Some("CI Pipeline".into()),
        ..Default::default()
    };
    let expected = serde_json::to_value(gw.create_response()).unwrap();
    let res = block_on(svc.create_template(input)).unwrap();
    assert_eq!(res, expected);
    let calls = gw.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "create_template");
    assert_eq!(calls[0].1.name.as_deref(), Some("CI Pipeline"));
}

#[test]
fn template_service_save_draft_and_publish_enforce_actor_force_policy() {
    let gw = Arc::new(FakeTemplateGateway::new());
    let svc = TemplateAppService::new(gw.clone());

    let forced_input = TemplateInput {
        id: Some("tpl-1".into()),
        force: Some(true),
        ..Default::default()
    };

    // Agent and RemoteUser denied when force=true
    for actor_id in ["agent-1", "remote-user"] {
        let actor = ActorContext::from_actor_id(actor_id);
        let err_save = block_on(svc.save_draft(forced_input.clone(), &actor)).unwrap_err();
        assert!(matches!(
            err_save,
            AppError::Domain(DomainError::PolicyDenied { .. })
        ));
        let err_pub = block_on(svc.publish_template(forced_input.clone(), &actor)).unwrap_err();
        assert!(matches!(
            err_pub,
            AppError::Domain(DomainError::PolicyDenied { .. })
        ));
    }
    assert!(
        gw.calls().is_empty(),
        "gateway must not be called on policy denial"
    );

    // Agent and RemoteUser allowed when force is false/None
    let non_forced = TemplateInput {
        id: Some("tpl-1".into()),
        force: Some(false),
        ..Default::default()
    };
    for actor_id in ["agent-1", "remote-user"] {
        let actor = ActorContext::from_actor_id(actor_id);
        block_on(svc.save_draft(non_forced.clone(), &actor)).unwrap();
        block_on(svc.publish_template(non_forced.clone(), &actor)).unwrap();
    }
    assert_eq!(gw.calls().len(), 4);

    // LocalUser, Rollback, System allowed when force=true
    for actor_id in ["local-user", "rollback", "system"] {
        let actor = ActorContext::from_actor_id(actor_id);
        block_on(svc.save_draft(forced_input.clone(), &actor)).unwrap();
        block_on(svc.publish_template(forced_input.clone(), &actor)).unwrap();
    }
    assert_eq!(gw.calls().len(), 10);
}

#[test]
fn template_service_rollback_validates_version_and_resolved_id() {
    let gw = Arc::new(FakeTemplateGateway::new());
    let svc = TemplateAppService::new(gw.clone());

    let missing_version = TemplateInput {
        template_id: Some("tpl-1".into()),
        version: None,
        ..Default::default()
    };
    let err_v = block_on(svc.rollback_template(missing_version)).unwrap_err();
    assert_eq!(
        err_v,
        AppError::Domain(DomainError::field_invalid("version", "version required"))
    );

    let missing_id = TemplateInput {
        id: Some("   ".into()),
        template_id: Some(" ".into()),
        version: Some(2),
        ..Default::default()
    };
    let err_id = block_on(svc.rollback_template(missing_id)).unwrap_err();
    assert_eq!(
        err_id,
        AppError::Domain(DomainError::field_invalid(
            "templateId",
            "templateId required"
        ))
    );
    assert!(gw.calls().is_empty());

    // Whitespace id falls back to trimmed template_id and forwards to gateway
    let valid = TemplateInput {
        id: Some("   ".into()),
        template_id: Some(" tpl-9 ".into()),
        version: Some(3),
        ..Default::default()
    };
    let expected = serde_json::to_value(gw.publish_response()).unwrap();
    let res = block_on(svc.rollback_template(valid)).unwrap();
    assert_eq!(res, expected);
    let calls = gw.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "rollback_template");
    assert_eq!(calls[0].1.version, Some(3));
    assert_eq!(calls[0].1.resolved_id().as_deref(), Some("tpl-9"));
}

#[test]
fn graph_service_save_layout_persists_and_guards_mode() {
    let (uow, svc) = make_graph_service(42_000);
    let spec = base_spec(3);
    seed_workflow_task(&uow, "wf-1", 3, Some(&spec));
    uow.with_state(|st| {
        st.tasks.insert(
            "auto-1".into(),
            TaskHeader {
                id: "auto-1".into(),
                mode: "autonomy".into(),
                status: "running".into(),
                objective: "autonomy".into(),
                graph_version: 1,
            },
        );
    });

    let ok = block_on(svc.save_layout(SaveLayoutRequest {
        task_id: "wf-1".into(),
        layout: json!({ "nodes": { "a": { "x": 10, "y": 20 } } }),
    }))
    .unwrap();
    assert!(ok.ok);
    assert_eq!(ok.saved_at, 42_000);
    assert_eq!(ok.graph_version, 3);
    uow.with_state(|st| {
        assert!(st.layouts.get("wf-1").unwrap().contains("\"x\":10"));
    });

    let non_wf = block_on(svc.save_layout(SaveLayoutRequest {
        task_id: "auto-1".into(),
        layout: json!({}),
    }))
    .unwrap_err();
    assert!(matches!(
        non_wf,
        AppError::Domain(DomainError::InvalidInput { .. })
    ));

    let missing = block_on(svc.save_layout(SaveLayoutRequest {
        task_id: "missing-1".into(),
        layout: json!({}),
    }))
    .unwrap_err();
    assert!(matches!(
        missing,
        AppError::Domain(DomainError::NotFound { .. })
    ));
}

#[test]
fn graph_service_get_version_with_diff_computes_diff_and_handles_missing() {
    let (uow, svc) = make_graph_service(1000);
    let v1 = base_spec(1);
    let mut v2 = base_spec(2);
    v2.nodes.push(make_node("c"));
    seed_workflow_task(&uow, "wf-2", 2, Some(&v2));
    uow.with_state(|st| {
        st.version_entries.insert(
            ("wf-2".into(), 1),
            json!({
                "taskId": "wf-2", "graphVersion": 1, "previousVersion": 1,
                "spec": serde_json::to_value(&v1).unwrap(),
                "actor": "local-user", "reason": "seed", "createdAt": 1
            }),
        );
    });

    let entry = block_on(svc.get_version_with_diff("wf-2", 1)).unwrap();
    assert_eq!(entry["graphVersion"], 1);
    let diff = &entry["diffWithCurrent"];
    assert!(diff.is_object(), "expected diffWithCurrent object");
    assert!(
        diff["addedNodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str() == Some("c")),
        "expected node c in addedNodes, got {diff}"
    );

    let missing = block_on(svc.get_version_with_diff("wf-2", 99)).unwrap_err();
    assert!(matches!(
        missing,
        AppError::Domain(DomainError::SnapshotNotFound {
            graph_version: 99,
            ..
        })
    ));
}
