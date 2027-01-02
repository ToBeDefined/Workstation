use super::*;
use crate::error::AppError;
use crate::policy::ActorContext;
use crate::ports::{
    BoxFuture, GateInfo, MobileArtifactResponse, MobileDeviceListResponse, MobileRunListResponse,
    MobileTaskContext, MobileVerifyExecResult, MobileVerifyPayload, TaskHeader, VerifyTaskInfo,
};
use crate::ports::{
    ForkTaskInput, GateResolveInput, MobileVerifyExecRequest, MobileVerifyPort,
    MobileVerifyRequest, SystemOpsPort, TaskGatePort, WorkflowPort, WorkflowRollbackRequest,
    WorktreeCleanupInput,
};
use crate::services::InstanceGraphAppService;
use crate::services::TemplateAppService;
use crate::test_support::{
    FakeBackgroundJobPort, FakeClock, FakeTemplateGateway, FakeUnitOfWork, block_on,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use workstation_domain::WorkflowSpec;
use workstation_domain::planner::NodeRuntimeInfo;
use workstation_domain::{DomainError, MobileVerifySpec, WorkflowNodeSpec};
use workstation_protocol::{
    ApplyGraphRequest, ContextCommandsResponse, ContextInstructionsResponse,
    ContextPreviewResponse, DeleteTaskResponse, EventEnvelope, ForkTaskResponse, GateListResponse,
    GateRecord, InterruptTurnResponse, ListCheckpointsResponse, MissionResponse,
    OverviewPushPayload, PromptSubmitParams, PromptSubmitResponse, RewindTaskResponse,
    SwitchDriverResponse, TaskListParams, TaskListResponse, TaskSearchResponse, TaskStatusResponse,
    TemplateListQuery, ThreadListResponse, WorkflowMutateRequest, WorkflowValidateRequest,
};

fn make_node(id: &str, kind: &str, cmd: Option<&str>) -> WorkflowNodeSpec {
    WorkflowNodeSpec {
        id: id.into(),
        title: format!("Node {id}"),
        kind: kind.into(),
        goal: Some("implement".into()),
        cwd: None,
        driver_kind: None,
        isolation_mode: None,
        verify_commands: vec![],
        command: cmd.map(str::to_string),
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

#[test]
fn instance_graph_rollback_enforces_remote_override_guards_and_applies_snapshot() {
    let uow = Arc::new(FakeUnitOfWork::new());
    let svc = InstanceGraphAppService::new(uow.clone(), Arc::new(FakeClock::new(10_000)));

    let v1_cmd_spec = WorkflowSpec {
        name: Some("wf".into()),
        max_parallel: Some(2),
        graph_version: 1,
        nodes: vec![make_node("a", "command", Some("echo pwn"))],
    };
    let v2_safe_spec = WorkflowSpec {
        name: Some("wf".into()),
        max_parallel: Some(2),
        graph_version: 2,
        nodes: vec![make_node("a", "agent", None), make_node("b", "agent", None)],
    };

    uow.with_state(|st| {
        st.tasks.insert(
            "t-rb".into(),
            TaskHeader {
                id: "t-rb".into(),
                mode: "workflow".into(),
                status: "done".into(),
                objective: "obj".into(),
                graph_version: 2,
            },
        );
        st.specs
            .insert("t-rb".into(), serde_json::to_string(&v2_safe_spec).unwrap());
        st.version_entries.insert(
            ("t-rb".into(), 1),
            json!({
                "taskId": "t-rb", "graphVersion": 1, "previousVersion": 1,
                "spec": serde_json::to_value(&v1_cmd_spec).unwrap(),
                "actor": "local-user", "reason": "seed", "createdAt": 1
            }),
        );
        let mut rows = HashMap::new();
        rows.insert(
            "a".into(),
            NodeRuntimeInfo {
                status: "done".into(),
                attempt: 1,
                summary: "ok".into(),
                child_task_id: None,
            },
        );
        rows.insert(
            "b".into(),
            NodeRuntimeInfo {
                status: "done".into(),
                attempt: 1,
                summary: "ok".into(),
                child_task_id: None,
            },
        );
        st.runtime_states.insert("t-rb".into(), rows);
    });

    let remote_actor =
        ActorContext::from_transport("remote-user", false, vec!["task:submit".into()]);
    let err = block_on(svc.rollback(
        WorkflowRollbackRequest {
            task_id: "t-rb".into(),
            target_graph_version: 1,
            expected_graph_version: Some(2),
            start: true,
            reset_done_node_ids: vec![],
            force_locked: false,
        },
        &remote_actor,
    ))
    .unwrap_err();
    assert_eq!(err.rpc_code(), "POLICY_DENIED");
    assert_eq!(err.reason_code(), Some("local_only"));

    // Remote forceLocked is also rejected.
    let force_err = block_on(svc.rollback(
        WorkflowRollbackRequest {
            task_id: "t-rb".into(),
            target_graph_version: 1,
            expected_graph_version: Some(2),
            start: true,
            reset_done_node_ids: vec![],
            force_locked: true,
        },
        &remote_actor,
    ))
    .unwrap_err();
    assert!(matches!(
        force_err,
        AppError::Domain(DomainError::PolicyDenied { .. })
    ));

    // Local user succeeds and records a new graph version with actor="rollback".
    let local_actor = ActorContext::from_transport("local-uds", true, vec!["local:all".into()]);
    let out = block_on(svc.rollback(
        WorkflowRollbackRequest {
            task_id: "t-rb".into(),
            target_graph_version: 1,
            expected_graph_version: Some(2),
            start: false,
            reset_done_node_ids: vec![],
            force_locked: false,
        },
        &local_actor,
    ))
    .expect("local rollback should succeed");
    assert_eq!(out.result["graphVersion"], json!(3));
    assert_eq!(out.result["previousVersion"], json!(2));
    let snap = uow.snapshot();
    assert_eq!(snap.inserted_versions.last().unwrap().actor, "rollback");
}

use workstation_protocol::{
    GetGraphResp, WorkflowArchiveTemplateResponse, WorkflowHistoryResponse,
    WorkflowMutationResponse, WorkflowNodesSnapshotResponse, WorkflowTemplateDetailResponse,
    WorkflowTemplateListResponse, WorkflowTemplateVersionListResponse,
    WorkflowTemplateVersionResponse, WorkflowValidateResponse,
};

fn fake_mutation_response() -> WorkflowMutationResponse {
    serde_json::from_value(json!({
        "taskId": "wf-1",
        "graphVersion": 2,
        "previousVersion": 1,
        "spec": { "name": "wf", "maxParallel": 1, "graphVersion": 2, "nodes": [] },
        "layout": {},
        "idempotentReplay": false
    }))
    .unwrap()
}

struct FakeWorkflowPort {
    graphs: Mutex<HashMap<String, GetGraphResp>>,
}

impl WorkflowPort for FakeWorkflowPort {
    fn get_nodes_snapshot(&self, _task_id: &str) -> BoxFuture<'_, WorkflowNodesSnapshotResponse> {
        Box::pin(std::future::ready(Ok(serde_json::from_value(
            json!({ "nodes": [], "spec": null, "graphVersion": 1 }),
        )
        .unwrap())))
    }
    fn get_graph(&self, task_id: &str) -> BoxFuture<'_, GetGraphResp> {
        let res = self
            .graphs
            .lock()
            .unwrap()
            .get(task_id)
            .cloned()
            .ok_or_else(|| AppError::not_found("task not found"));
        Box::pin(std::future::ready(res))
    }
    fn mutate_workflow(
        &self,
        _req: WorkflowMutateRequest,
    ) -> BoxFuture<'_, WorkflowMutationResponse> {
        Box::pin(std::future::ready(Ok(fake_mutation_response())))
    }
    fn apply_workflow_spec(
        &self,
        _req: ApplyGraphRequest,
    ) -> BoxFuture<'_, WorkflowMutationResponse> {
        Box::pin(std::future::ready(Ok(fake_mutation_response())))
    }
    fn rollback_workflow(
        &self,
        _req: WorkflowRollbackRequest,
        _actor: &ActorContext,
    ) -> BoxFuture<'_, WorkflowMutationResponse> {
        Box::pin(std::future::ready(Ok(fake_mutation_response())))
    }
    fn list_templates(
        &self,
        _query: TemplateListQuery,
    ) -> BoxFuture<'_, WorkflowTemplateListResponse> {
        Box::pin(std::future::ready(Ok(serde_json::from_value(
            json!({ "templates": [], "total": 0 }),
        )
        .unwrap())))
    }
    fn get_template(&self, _id: &str) -> BoxFuture<'_, Option<WorkflowTemplateDetailResponse>> {
        Box::pin(std::future::ready(Ok(None)))
    }
    fn list_template_versions(
        &self,
        _template_id: &str,
        _limit: i64,
        _offset: i64,
    ) -> BoxFuture<'_, WorkflowTemplateVersionListResponse> {
        Box::pin(std::future::ready(Ok(serde_json::from_value(
            json!({ "templateId": "tpl-1", "versions": [], "total": 0 }),
        )
        .unwrap())))
    }
    fn get_template_version(
        &self,
        _template_id: &str,
        _version: i64,
    ) -> BoxFuture<'_, Option<WorkflowTemplateVersionResponse>> {
        Box::pin(std::future::ready(Ok(None)))
    }
    fn duplicate_template(
        &self,
        _id: &str,
        _name: Option<String>,
        _version: Option<i64>,
    ) -> BoxFuture<'_, WorkflowTemplateDetailResponse> {
        Box::pin(std::future::ready(Err(AppError::not_found(
            "template not found",
        ))))
    }
    fn archive_template(
        &self,
        _id: &str,
        _archived: bool,
    ) -> BoxFuture<'_, WorkflowArchiveTemplateResponse> {
        Box::pin(std::future::ready(Ok(WorkflowArchiveTemplateResponse {
            id: "tpl-1".into(),
            archived: false,
        })))
    }
    fn validate_workflow(
        &self,
        _req: WorkflowValidateRequest,
        _actor: &ActorContext,
    ) -> BoxFuture<'_, WorkflowValidateResponse> {
        Box::pin(std::future::ready(Ok(serde_json::from_value(json!({
            "ok": true,
            "errors": [],
            "warnings": [],
            "hints": [],
            "stats": {
                "nodeCount": 0, "edgeCount": 0, "layerCount": 0,
                "criticalPathLength": 0, "components": 0, "maxParallel": 0,
                "estimatedTimeoutSec": 0
            },
            "detectedCommands": []
        }))
        .unwrap())))
    }
    fn list_history(&self, _task_id: &str, _limit: i64) -> BoxFuture<'_, WorkflowHistoryResponse> {
        Box::pin(std::future::ready(Ok(serde_json::from_value(
            json!({ "taskId": "wf-1", "currentGraphVersion": 1, "versions": [] }),
        )
        .unwrap())))
    }
}

#[test]
fn workflow_app_service_get_graph_returns_graph_and_propagates_not_found() {
    let mut map = HashMap::new();
    map.insert(
        "wf-1".into(),
        serde_json::from_value(json!({
            "taskId": "wf-1", "mode": "workflow", "supported": true, "graphVersion": 2,
            "maxParallel": 1, "name": "wf", "verifyCommands": [], "cwd": "/tmp",
            "hasParentMobile": false, "spec": null, "layout": {},
            "sourceTemplateId": null, "sourceTemplateVersion": null,
            "layers": [], "nodes": []
        }))
        .unwrap(),
    );
    let port = FakeWorkflowPort {
        graphs: Mutex::new(map),
    };
    let svc = WorkflowAppService::new(
        &port,
        Arc::new(TemplateAppService::new(
            Arc::new(FakeTemplateGateway::new()),
        )),
    );

    let graph = block_on(svc.get_graph("wf-1")).unwrap();
    assert_eq!(graph["supported"], json!(true));
    assert_eq!(graph["graphVersion"], json!(2));

    let err = block_on(svc.get_graph("missing")).unwrap_err();
    assert_eq!(err.rpc_code(), "NOT_FOUND");
}

struct FakeMobilePort {
    tasks: Mutex<HashMap<String, MobileTaskContext>>,
    executed: Mutex<Vec<MobileVerifyExecRequest>>,
    adhoc_done: Mutex<Vec<(String, bool)>>,
}

impl MobileVerifyPort for FakeMobilePort {
    fn list_devices(
        &self,
        _platform: Option<String>,
        _include_full: bool,
    ) -> BoxFuture<'_, MobileDeviceListResponse> {
        Box::pin(std::future::ready(Ok(MobileDeviceListResponse::default())))
    }
    fn list_runs(
        &self,
        _task_id: Option<String>,
        _limit: i64,
    ) -> BoxFuture<'_, MobileRunListResponse> {
        Box::pin(std::future::ready(Ok(MobileRunListResponse::default())))
    }
    fn read_artifact(&self, _path: &str) -> BoxFuture<'_, MobileArtifactResponse> {
        Box::pin(std::future::ready(Ok(MobileArtifactResponse::default())))
    }
    fn boot_device(&self, _device_key: &str) -> BoxFuture<'_, bool> {
        Box::pin(std::future::ready(Ok(true)))
    }
    fn shutdown_device(&self, _device_key: &str) -> BoxFuture<'_, bool> {
        Box::pin(std::future::ready(Ok(true)))
    }
    fn get_task_mobile_context(&self, task_id: &str) -> BoxFuture<'_, Option<MobileTaskContext>> {
        let ctx = self.tasks.lock().unwrap().get(task_id).cloned();
        Box::pin(std::future::ready(Ok(ctx)))
    }
    fn resolve_verify_cwd(
        &self,
        explicit_cwd: Option<String>,
        task_effective_cwd: Option<String>,
        _actor: &ActorContext,
    ) -> BoxFuture<'_, String> {
        let cwd = explicit_cwd
            .or(task_effective_cwd)
            .unwrap_or_else(|| "/tmp/ws".into());
        Box::pin(std::future::ready(Ok(cwd)))
    }
    fn validate_mobile_spec(&self, _spec: &MobileVerifySpec) -> Result<(), AppError> {
        Ok(())
    }
    fn check_remote_build_command(
        &self,
        cmd: &str,
        _cwd: &str,
        _autonomy_profile: &str,
    ) -> Result<(), AppError> {
        if cmd.contains("rm -rf") {
            return Err(AppError::forbidden_with_reason(
                "blocked",
                "command_policy_denied",
            ));
        }
        Ok(())
    }
    fn run_mobile_verify(
        &self,
        req: MobileVerifyExecRequest,
    ) -> BoxFuture<'_, MobileVerifyExecResult> {
        self.executed.lock().unwrap().push(req);
        Box::pin(std::future::ready(Ok(MobileVerifyExecResult {
            passed: true,
            payload: MobileVerifyPayload {
                platform: "ios".into(),
                passed: true,
                ..Default::default()
            },
        })))
    }
    fn record_mobile_adhoc_done(&self, task_id: &str, passed: bool) -> BoxFuture<'_, ()> {
        self.adhoc_done
            .lock()
            .unwrap()
            .push((task_id.to_string(), passed));
        Box::pin(std::future::ready(Ok(())))
    }
    fn new_adhoc_task_id(&self) -> String {
        "adhoc_test123456".into()
    }
}

#[test]
fn mobile_verify_uses_background_job_port_and_enforces_remote_build_guard() {
    let port = Arc::new(FakeMobilePort {
        tasks: Mutex::new(HashMap::new()),
        executed: Mutex::new(Vec::new()),
        adhoc_done: Mutex::new(Vec::new()),
    });
    let jobs = Arc::new(FakeBackgroundJobPort::new());
    let svc = MobileVerifyAppService::new(port.clone(), jobs.clone());

    let local = ActorContext::from_transport("local-uds", true, vec!["local:all".into()]);
    let remote = ActorContext::from_transport("remote-user", false, vec!["task:submit".into()]);

    // Remote inline buildCommand is rejected before spawning any job.
    let bad_spec = MobileVerifySpec {
        platform: "ios".into(),
        build_command: Some("xcodebuild test".into()),
        ..Default::default()
    };
    let err = block_on(svc.verify(
        MobileVerifyRequest {
            task_id: None,
            inline_spec: Some(bad_spec),
            explicit_cwd: None,
            background: true,
        },
        &remote,
    ))
    .unwrap_err();
    assert_eq!(err.rpc_code(), "POLICY_DENIED");
    assert_eq!(err.reason_code(), Some("local_only"));
    assert!(jobs.scheduled_names().is_empty());

    // Local background verify schedules job deterministically through BackgroundJobPort.
    let safe_spec = MobileVerifySpec {
        platform: "ios".into(),
        ..Default::default()
    };
    let resp = block_on(svc.verify(
        MobileVerifyRequest {
            task_id: None,
            inline_spec: Some(safe_spec),
            explicit_cwd: Some("/tmp/app".into()),
            background: true,
        },
        &local,
    ))
    .unwrap();
    assert_eq!(resp["started"], json!(true));
    assert_eq!(resp["taskId"], json!("adhoc_test123456"));
    assert_eq!(jobs.scheduled_names(), vec!["mobile.verify"]);
    assert!(port.executed.lock().unwrap().is_empty());

    // Running queued background jobs executes verification with elevated A3 profile and records completion.
    jobs.run_all();
    let execs = port.executed.lock().unwrap();
    assert_eq!(execs.len(), 1);
    assert_eq!(execs[0].policy_profile, "A3");
    assert_eq!(
        *port.adhoc_done.lock().unwrap(),
        vec![("adhoc_test123456".to_string(), true)]
    );
}

struct FakeTaskGatePort {
    gates: Mutex<HashMap<String, GateInfo>>,
    secrets: Mutex<HashMap<String, String>>,
    followups: Mutex<Vec<(String, bool)>>,
    pushes: Mutex<Vec<Value>>,
    fail_resolve: Mutex<bool>,
}

impl TaskGatePort for FakeTaskGatePort {
    fn list_tasks(
        &self,
        _params: TaskListParams,
        _include_gates: bool,
    ) -> BoxFuture<'_, TaskListResponse> {
        Box::pin(std::future::ready(Ok(TaskListResponse {
            tasks: Vec::new(),
            gates: Vec::new(),
            next_cursor: None,
            seq: 0,
            version: 0,
        })))
    }
    fn search_tasks_and_events(
        &self,
        _query: String,
        _limit: Option<i64>,
        _include_gates: bool,
        _include_evidence: bool,
    ) -> BoxFuture<'_, TaskSearchResponse> {
        Box::pin(std::future::ready(Ok(TaskSearchResponse {
            query: String::new(),
            tasks: Vec::new(),
            events: Vec::new(),
        })))
    }
    fn list_threads(
        &self,
        _task_id: Option<String>,
        _limit: i64,
    ) -> BoxFuture<'_, ThreadListResponse> {
        Box::pin(std::future::ready(Ok(ThreadListResponse {
            threads: Vec::new(),
        })))
    }
    fn get_mission(&self, _task_id: &str, _include_gates: bool) -> BoxFuture<'_, MissionResponse> {
        Box::pin(std::future::ready(Ok(fake_mission())))
    }
    fn interrupt_turn(&self, _task_id: &str) -> BoxFuture<'_, InterruptTurnResponse> {
        Box::pin(std::future::ready(Ok(InterruptTurnResponse {
            ok: true,
            task: Default::default(),
            status: String::new(),
        })))
    }
    fn cancel_task(&self, _task_id: &str) -> BoxFuture<'_, TaskStatusResponse> {
        Box::pin(std::future::ready(Ok(fake_task_status())))
    }
    fn pause_task(&self, _task_id: &str) -> BoxFuture<'_, TaskStatusResponse> {
        Box::pin(std::future::ready(Ok(fake_task_status())))
    }
    fn resume_task(&self, _task_id: &str) -> BoxFuture<'_, TaskStatusResponse> {
        Box::pin(std::future::ready(Ok(fake_task_status())))
    }
    fn retry_task(&self, _task_id: &str) -> BoxFuture<'_, TaskStatusResponse> {
        Box::pin(std::future::ready(Ok(fake_task_status())))
    }
    fn list_checkpoints(
        &self,
        _task_id: &str,
        _limit: i64,
    ) -> BoxFuture<'_, ListCheckpointsResponse> {
        Box::pin(std::future::ready(Ok(ListCheckpointsResponse {
            task_id: String::new(),
            is_git_repo: false,
            checkpoints: Vec::new(),
        })))
    }
    fn rewind_task(
        &self,
        _task_id: &str,
        _checkpoint_id: &str,
    ) -> BoxFuture<'_, RewindTaskResponse> {
        Box::pin(std::future::ready(Ok(RewindTaskResponse {
            ok: true,
            task_id: String::new(),
            checkpoint: Default::default(),
            tree_hash: String::new(),
            removed_files: Vec::new(),
            task: Default::default(),
        })))
    }
    fn fork_task(
        &self,
        _task_id: &str,
        _checkpoint_id: &str,
        _input: ForkTaskInput,
    ) -> BoxFuture<'_, ForkTaskResponse> {
        Box::pin(std::future::ready(Ok(ForkTaskResponse {
            ok: true,
            task: Default::default(),
            forked_from_task_id: String::new(),
            forked_from_checkpoint_id: String::new(),
            worktree_path: String::new(),
            started: false,
            estimated_tokens: 0,
        })))
    }
    fn archive_task(
        &self,
        _task_id: &str,
        _archived: bool,
        _cleanup: WorktreeCleanupInput,
    ) -> BoxFuture<'_, workstation_protocol::ArchiveTaskResponse> {
        Box::pin(std::future::ready(Ok(
            workstation_protocol::ArchiveTaskResponse {
                ok: true,
                task_id: String::new(),
                archived: false,
                archived_at: None,
                status: String::new(),
                task: Default::default(),
                worktree_cleanup: json!({ "skipped": true }),
            },
        )))
    }
    fn delete_task(
        &self,
        _task_id: &str,
        _cleanup: WorktreeCleanupInput,
    ) -> BoxFuture<'_, DeleteTaskResponse> {
        Box::pin(std::future::ready(Ok(DeleteTaskResponse {
            ok: true,
            task_id: String::new(),
            deleted: true,
            worktree_cleanup: json!({ "skipped": true }),
        })))
    }
    fn submit_prompt(&self, _params: PromptSubmitParams) -> BoxFuture<'_, PromptSubmitResponse> {
        Box::pin(std::future::ready(Ok(PromptSubmitResponse {
            local_prompt_id: "lp_test".into(),
            status: "accepted".into(),
            task_id: "t".into(),
            forwarded_count: None,
        })))
    }
    fn list_gates(
        &self,
        _status: Option<String>,
        _task_id: Option<String>,
        _limit: i64,
    ) -> BoxFuture<'_, GateListResponse> {
        Box::pin(std::future::ready(Ok(GateListResponse {
            gates: Vec::new(),
        })))
    }
    fn get_gate(&self, gate_id: &str) -> BoxFuture<'_, Option<GateInfo>> {
        let g = self.gates.lock().unwrap().get(gate_id).cloned();
        Box::pin(std::future::ready(Ok(g)))
    }
    fn store_ephemeral_secret_input(&self, gate_id: &str, note: String) {
        self.secrets
            .lock()
            .unwrap()
            .insert(gate_id.to_string(), note);
    }
    fn take_ephemeral_secret_input(&self, gate_id: &str) {
        self.secrets.lock().unwrap().remove(gate_id);
    }
    fn resolve_gate_with_transition(
        &self,
        req: &GateResolveInput,
    ) -> BoxFuture<'_, (GateRecord, bool)> {
        if *self.fail_resolve.lock().unwrap() {
            return Box::pin(std::future::ready(Err(AppError::internal("db conflict"))));
        }
        let updated = GateRecord {
            id: req.gate_id.clone(),
            status: "resolved".into(),
            choice: Some(req.choice.clone()),
            revision: 2,
            ..Default::default()
        };
        Box::pin(std::future::ready(Ok((updated, true))))
    }
    fn handle_gate_resolved_followup(
        &self,
        gate: GateRecord,
        transitioned: bool,
    ) -> BoxFuture<'_, ()> {
        self.followups.lock().unwrap().push((gate.id, transitioned));
        Box::pin(std::future::ready(Ok(())))
    }
    fn publish_overview_push(&self, payload: OverviewPushPayload) {
        self.pushes
            .lock()
            .unwrap()
            .push(serde_json::to_value(payload).unwrap());
    }
    fn preview_context(
        &self,
        _task_id: Option<String>,
        _thread_id: Option<String>,
        _target_driver: &str,
    ) -> BoxFuture<'_, ContextPreviewResponse> {
        Box::pin(std::future::ready(Ok(ContextPreviewResponse {
            thread_id: String::new(),
            task_id: String::new(),
            from_driver: String::new(),
            target_driver_kind: String::new(),
            estimated_tokens: 0,
            estimated_tokens_compat: 0,
            omitted_count: 0,
            omitted_count_compat: 0,
            summary_markdown: String::new(),
            capsule: json!({}),
        })))
    }
    fn context_instructions(
        &self,
        _task_id: Option<String>,
        _thread_id: Option<String>,
    ) -> BoxFuture<'_, ContextInstructionsResponse> {
        Box::pin(std::future::ready(Ok(ContextInstructionsResponse {
            task_id: String::new(),
            effective_cwd: String::new(),
            files: Vec::new(),
            mcp_servers: Vec::new(),
        })))
    }
    fn context_commands(
        &self,
        _task_id: Option<String>,
        _thread_id: Option<String>,
    ) -> BoxFuture<'_, ContextCommandsResponse> {
        Box::pin(std::future::ready(Ok(ContextCommandsResponse {
            task_id: String::new(),
            effective_cwd: String::new(),
            driver_kind: String::new(),
            commands: Vec::new(),
        })))
    }
    fn resolve_task_id_by_thread(&self, _thread_id: &str) -> BoxFuture<'_, Option<String>> {
        Box::pin(std::future::ready(Ok(None)))
    }
    fn recent_events_page(
        &self,
        _task_id: Option<String>,
        _before: Option<i64>,
        _limit: i64,
    ) -> BoxFuture<'_, (Vec<EventEnvelope>, bool)> {
        Box::pin(std::future::ready(Ok((Vec::new(), false))))
    }
    fn events_after_page(
        &self,
        _task_id: Option<String>,
        _after: i64,
        _limit: i64,
    ) -> BoxFuture<'_, (Vec<EventEnvelope>, bool)> {
        Box::pin(std::future::ready(Ok((Vec::new(), false))))
    }
    fn events_after(
        &self,
        _task_id: Option<String>,
        _after: i64,
        _limit: i64,
    ) -> BoxFuture<'_, Vec<EventEnvelope>> {
        Box::pin(std::future::ready(Ok(Vec::new())))
    }
    fn switch_driver(
        &self,
        _task_id: Option<String>,
        _thread_id: Option<String>,
        _target_driver: &str,
        _driver_command: Option<String>,
        _allow_full: bool,
    ) -> BoxFuture<'_, SwitchDriverResponse> {
        Box::pin(std::future::ready(Ok(SwitchDriverResponse {
            ok: true,
            task_id: String::new(),
            target_driver_kind: String::new(),
            driver_kind: String::new(),
            mode: String::new(),
            estimated_tokens: 0,
        })))
    }
}

fn fake_task_status() -> TaskStatusResponse {
    TaskStatusResponse {
        task: Default::default(),
        status: String::new(),
    }
}

fn fake_mission() -> MissionResponse {
    MissionResponse {
        task: Default::default(),
        mode: String::new(),
        phase_text: String::new(),
        is_git_repo: false,
        checkpoints: Vec::new(),
        open_gates: Vec::new(),
        child_open_gates: Vec::new(),
        hypotheses: Vec::new(),
        decisions: Vec::new(),
        work_units: Vec::new(),
        verifications: Vec::new(),
        plan: Vec::new(),
        runs: Vec::new(),
        recent_runs: Vec::new(),
        active_run_id: None,
        budget: workstation_protocol::MissionBudget {
            budget_usd: None,
            spent_usd: 0.0,
            attempt: 0,
            max_attempts: 0,
            total_tokens: 0,
            cost_known: false,
            context_used: None,
            context_size: None,
        },
        bindings: Vec::new(),
        steer_queue: workstation_protocol::MissionSteerQueue {
            queued_count: 0,
            turn_in_flight: false,
        },
        workflow_nodes: Vec::new(),
        mobile_runs: Vec::new(),
        ts: 0,
    }
}

#[test]
fn gate_resolve_enforces_step_up_and_cleans_up_ephemeral_secrets_on_failure() {
    let mut gates = HashMap::new();
    gates.insert(
        "g-high".into(),
        GateInfo {
            id: "g-high".into(),
            kind: "permission".into(),
            status: "open".into(),
            risk_class: "high".into(),
            is_secret: None,
            prefill: None,
        },
    );
    gates.insert(
        "g-secret".into(),
        GateInfo {
            id: "g-secret".into(),
            kind: "input_request".into(),
            status: "open".into(),
            risk_class: "low".into(),
            is_secret: Some(true),
            prefill: None,
        },
    );
    let port = Arc::new(FakeTaskGatePort {
        gates: Mutex::new(gates),
        secrets: Mutex::new(HashMap::new()),
        followups: Mutex::new(Vec::new()),
        pushes: Mutex::new(Vec::new()),
        fail_resolve: Mutex::new(false),
    });
    let svc = TaskGateAppService::new(port.as_ref());

    let remote_basic = ActorContext::from_transport("remote", false, vec!["gate:resolve".into()]);
    let err = block_on(svc.gate_resolve(
        GateResolveInput {
            gate_id: "g-high".into(),
            choice: "allow_once".into(),
            note: None,
            expected_revision: None,
            idempotency_key: None,
            action_digest: None,
        },
        &remote_basic,
    ))
    .unwrap_err();
    assert_eq!(err.rpc_code(), "POLICY_DENIED");
    assert_eq!(err.reason_code(), Some("step_up_required"));

    // Elevated remote actor succeeds, invokes followup, and publishes overview push.
    let remote_elevated = ActorContext::from_transport(
        "remote",
        false,
        vec!["gate:resolve".into(), "gate:resolve:elevated".into()],
    );
    let ok = block_on(svc.gate_resolve(
        GateResolveInput {
            gate_id: "g-high".into(),
            choice: "allow_once".into(),
            note: None,
            expected_revision: None,
            idempotency_key: None,
            action_digest: None,
        },
        &remote_elevated,
    ))
    .unwrap();
    assert_eq!(ok["gateId"], json!("g-high"));
    assert_eq!(ok["status"], json!("resolved"));
    assert_eq!(
        *port.followups.lock().unwrap(),
        vec![("g-high".to_string(), true)]
    );
    assert_eq!(port.pushes.lock().unwrap().len(), 1);

    // Secret input failure cleans up ephemeral secret storage.
    *port.fail_resolve.lock().unwrap() = true;
    let _ = block_on(svc.gate_resolve(
        GateResolveInput {
            gate_id: "g-secret".into(),
            choice: "submit".into(),
            note: Some("super-secret-token".into()),
            expected_revision: None,
            idempotency_key: None,
            action_digest: None,
        },
        &remote_basic,
    ))
    .unwrap_err();
    assert!(port.secrets.lock().unwrap().is_empty());
}

struct FakeSystemOpsPort {
    tasks: Mutex<HashMap<String, VerifyTaskInfo>>,
    profiles_used: Mutex<Vec<String>>,
}

impl SystemOpsPort for FakeSystemOpsPort {
    fn health(&self, _include_paths: bool) -> BoxFuture<'_, crate::ports::SystemHealthResponse> {
        Box::pin(std::future::ready(Ok(crate::ports::SystemHealthResponse {
            ok: true,
            engine: "test".into(),
            version: "0".into(),
            pid: 1,
            protocol_version: 1,
            uptime_ms: 0,
            connected_clients: 0,
            db: json!({}),
            socket_path: None,
            home: None,
        })))
    }
    fn schemas(&self) -> crate::ports::RpcSchemaBundle {
        Default::default()
    }
    fn capabilities(
        &self,
        _include_binary_path: bool,
    ) -> BoxFuture<'_, crate::ports::CapabilityManifest> {
        Box::pin(std::future::ready(Ok(crate::ports::CapabilityManifest {
            schema_version: 1,
            engine: "test".into(),
            server_version: "0".into(),
            protocol_version: 1,
            capabilities: Vec::new(),
            drivers: Vec::new(),
        })))
    }
    fn launch(
        &self,
        _req: crate::ports::LaunchRequest,
        _actor: &ActorContext,
    ) -> BoxFuture<'_, crate::ports::SystemLaunchResponse> {
        Box::pin(std::future::ready(Ok(
            crate::ports::SystemLaunchResponse::Reused(crate::ports::SystemLaunchReusedResponse {
                task_id: "t-1".into(),
                mode: "autonomy".into(),
                status: "running".into(),
                reused: false,
                started: true,
                thread_id: None,
                verify_commands: Vec::new(),
                graph_version: 1,
            }),
        )))
    }
    fn overview(
        &self,
        _limit: i64,
        _archive_filter: crate::ports::ArchiveFilter,
        _include_gates: bool,
    ) -> BoxFuture<'_, crate::ports::SystemOverviewResponse> {
        Box::pin(std::future::ready(Ok(
            crate::ports::SystemOverviewResponse {
                attention: crate::ports::OverviewAttentionSummary {
                    total: 0,
                    items: Vec::new(),
                },
                missions: Vec::new(),
                open_gates: Vec::new(),
                stats: crate::ports::OverviewStats {
                    active_tasks: 0,
                    open_gates: 0,
                    done_tasks: 0,
                    failed_tasks: 0,
                    attention_count: 0,
                },
                ts: 0,
            },
        )))
    }
    fn mission(&self, _task_id: &str, _include_gates: bool) -> BoxFuture<'_, MissionResponse> {
        Box::pin(std::future::ready(Ok(fake_mission())))
    }
    fn resources(&self) -> BoxFuture<'_, crate::ports::SystemResourcesResponse> {
        Box::pin(std::future::ready(Ok(
            crate::ports::SystemResourcesResponse {
                pool_slots: Vec::new(),
                devices: Vec::new(),
                worktrees: Vec::new(),
                summary: crate::ports::SystemResourcesSummary {
                    pool_total: 0,
                    pool_leased: 0,
                    devices_total: 0,
                    worktrees_total: 0,
                    worktrees_dirty: 0,
                    worktrees_orphan: 0,
                },
            },
        )))
    }
    fn new_subscription_id(&self) -> String {
        "sub-1".into()
    }
    fn list_pool_slots(&self) -> BoxFuture<'_, crate::ports::PoolSlotsResponse> {
        Box::pin(std::future::ready(Ok(crate::ports::PoolSlotsResponse {
            slots: Vec::new(),
        })))
    }
    fn import_pool_slots(
        &self,
        _raw_paths: Vec<String>,
        _labels: Vec<String>,
        _reset_cmd: Option<String>,
        _actor: &ActorContext,
    ) -> BoxFuture<'_, crate::ports::PoolSlotsResponse> {
        Box::pin(std::future::ready(Ok(crate::ports::PoolSlotsResponse {
            slots: Vec::new(),
        })))
    }
    fn release_pool_slot(
        &self,
        _slot_id: &str,
        _task_id: &str,
        _quarantine: bool,
    ) -> BoxFuture<'_, ()> {
        Box::pin(std::future::ready(Ok(())))
    }
    fn worktree_remove(
        &self,
        _input: crate::ports::WorktreeRemoveInput,
    ) -> BoxFuture<'_, crate::ports::WorktreeRemoveResponse> {
        Box::pin(std::future::ready(Ok(
            crate::ports::WorktreeRemoveResponse::ByTask(
                crate::ports::WorktreeRemoveByTaskResponse {
                    ok: true,
                    task_id: "t-1".into(),
                    cleanup: Value::Null,
                },
            ),
        )))
    }
    fn worktree_prune(
        &self,
        _input: crate::ports::WorktreePruneInput,
    ) -> BoxFuture<'_, crate::ports::WorktreePruneResponse> {
        Box::pin(std::future::ready(Ok(
            crate::ports::WorktreePruneResponse {
                ok: true,
                pruned_repos: Vec::new(),
                cleared_tasks: Vec::new(),
            },
        )))
    }
    fn list_devices(&self) -> BoxFuture<'_, crate::ports::DeviceListResponse> {
        Box::pin(std::future::ready(Ok(crate::ports::DeviceListResponse {
            devices: Vec::new(),
        })))
    }
    fn acquire_device(
        &self,
        _device_id: &str,
        _task_id: &str,
        _ttl_ms: i64,
    ) -> BoxFuture<'_, crate::ports::DeviceLease> {
        Box::pin(std::future::ready(Ok(crate::ports::DeviceLease::default())))
    }
    fn release_device(&self, _device_id: &str, _task_id: &str) -> BoxFuture<'_, ()> {
        Box::pin(std::future::ready(Ok(())))
    }
    fn get_verify_task(&self, task_id: &str) -> BoxFuture<'_, Option<VerifyTaskInfo>> {
        let t = self.tasks.lock().unwrap().get(task_id).cloned();
        Box::pin(std::future::ready(Ok(t)))
    }
    fn check_remote_verify_commands(
        &self,
        commands: &[String],
        _cwd: &str,
        _autonomy_profile: &str,
    ) -> Result<(), AppError> {
        if commands.iter().any(|c| c.contains("rm -rf")) {
            return Err(AppError::forbidden_with_reason(
                "dangerous verify command",
                "command_policy_denied",
            ));
        }
        Ok(())
    }
    fn effective_verify_policy_profile(&self, _task_id: &str, _default_profile: &str) -> String {
        "A3".into()
    }
    fn execute_verify(
        &self,
        _task: &VerifyTaskInfo,
        policy_profile: &str,
    ) -> BoxFuture<'_, crate::ports::VerifyRunResponse> {
        self.profiles_used
            .lock()
            .unwrap()
            .push(policy_profile.to_string());
        Box::pin(std::future::ready(Ok(crate::ports::VerifyRunResponse {
            status: "passed".into(),
            summary: "all green".into(),
            tree_hash: "abc".into(),
            signature_hash: "sig".into(),
            protected_violations: Vec::new(),
        })))
    }
    fn analyze_command(
        &self,
        _command: &str,
        _cwd: &str,
        _autonomy_profile: &str,
    ) -> BoxFuture<'_, crate::ports::AnalyzeCommandResponse> {
        Box::pin(std::future::ready(Ok(
            crate::ports::AnalyzeCommandResponse {
                allowed_without_gate: true,
                risk_class: String::new(),
                reason: String::new(),
                action_digest: String::new(),
                matched_rule: false,
            },
        )))
    }
    fn list_policy_rules(
        &self,
        _scope: Option<String>,
        _workspace_root: Option<String>,
    ) -> BoxFuture<'_, crate::ports::PolicyRuleListResponse> {
        Box::pin(std::future::ready(Ok(
            crate::ports::PolicyRuleListResponse { rules: Vec::new() },
        )))
    }
    fn add_policy_rule(
        &self,
        _input: crate::ports::AddPolicyRuleInput,
        _created_by: &str,
    ) -> BoxFuture<'_, crate::ports::PolicyRuleResponse> {
        Box::pin(std::future::pending())
    }
    fn delete_policy_rule(&self, _id: &str) -> BoxFuture<'_, ()> {
        Box::pin(std::future::ready(Ok(())))
    }
    fn list_drivers(&self, _include_binary_path: bool) -> crate::ports::DriverListResponse {
        crate::ports::DriverListResponse {
            drivers: Vec::new(),
        }
    }
    fn doctor(&self, _include_paths: bool) -> BoxFuture<'_, crate::ports::DoctorResponse> {
        Box::pin(std::future::ready(Ok(crate::ports::DoctorResponse {
            ok: true,
            checks: Vec::new(),
        })))
    }
    fn create_token(
        &self,
        _principal_id: &str,
        _scopes: Vec<String>,
        _ttl_ms: Option<i64>,
        _jwk: Option<crate::ports::JwkParams>,
        _kind: &str,
    ) -> BoxFuture<'_, crate::ports::CreateTokenResponse> {
        Box::pin(std::future::pending())
    }
    fn step_up(
        &self,
        _input: crate::ports::StepUpInput,
        _actor: &ActorContext,
        _peer: &str,
    ) -> BoxFuture<'_, crate::ports::CreateTokenResponse> {
        Box::pin(std::future::pending())
    }
    fn setting_get(&self, _key: &str) -> BoxFuture<'_, Option<String>> {
        Box::pin(std::future::ready(Ok(None)))
    }
    fn setting_set(&self, _key: &str, _value: &str) -> BoxFuture<'_, ()> {
        Box::pin(std::future::ready(Ok(())))
    }
    fn mcp_list(
        &self,
        _input: crate::ports::McpListInput,
    ) -> BoxFuture<'_, crate::ports::McpListResponse> {
        Box::pin(std::future::ready(Ok(crate::ports::McpListResponse {
            servers: Vec::new(),
        })))
    }
    fn mcp_upsert(
        &self,
        _input: crate::ports::McpServerUpsertInput,
        _actor: &ActorContext,
    ) -> BoxFuture<'_, crate::ports::McpUpsertResponse> {
        Box::pin(std::future::pending())
    }
    fn mcp_delete(
        &self,
        _input: crate::ports::McpDeleteInput,
        _actor: &ActorContext,
    ) -> BoxFuture<'_, crate::ports::McpDeleteResponse> {
        Box::pin(std::future::pending())
    }
}

#[test]
fn verify_run_enforces_remote_policy_and_selects_profile_by_actor() {
    let mut tasks = HashMap::new();
    tasks.insert(
        "t-risky".into(),
        VerifyTaskInfo {
            id: "t-risky".into(),
            effective_cwd: "/tmp/repo".into(),
            autonomy_profile: "A2".into(),
            verify_commands: vec!["rm -rf /tmp/x".into()],
            protected_paths: vec![],
        },
    );
    tasks.insert(
        "t-safe".into(),
        VerifyTaskInfo {
            id: "t-safe".into(),
            effective_cwd: "/tmp/repo".into(),
            autonomy_profile: "A2".into(),
            verify_commands: vec!["git status".into()],
            protected_paths: vec![],
        },
    );
    let port = Arc::new(FakeSystemOpsPort {
        tasks: Mutex::new(tasks),
        profiles_used: Mutex::new(Vec::new()),
    });
    let svc = SystemOpsAppService::new(port.as_ref());

    let remote = ActorContext::from_transport("remote", false, vec!["task:submit".into()]);
    let local = ActorContext::from_transport("local", true, vec!["local:all".into()]);

    let err = block_on(svc.verify_run("t-risky", &remote)).unwrap_err();
    assert_eq!(err.rpc_code(), "POLICY_DENIED");
    assert_eq!(err.reason_code(), Some("command_policy_denied"));

    let r_remote = block_on(svc.verify_run("t-safe", &remote)).unwrap();
    assert_eq!(r_remote["status"], json!("passed"));
    let r_local = block_on(svc.verify_run("t-safe", &local)).unwrap();
    assert_eq!(r_local["status"], json!("passed"));

    assert_eq!(
        *port.profiles_used.lock().unwrap(),
        vec!["A2".to_string(), "A3".to_string()]
    );
}
