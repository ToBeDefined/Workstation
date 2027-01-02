use super::actor_from_auth;
use super::need_scope;
use super::registry::{RpcCapabilityModule, RpcContext, RpcFuture};
use crate::hub::has_scope;
use crate::types::*;
use serde_json::Value;

pub(super) struct TaskCapability;

pub(super) static TASK_CAPABILITY: TaskCapability = TaskCapability;

const METHODS: &[&str] = &[
    "task.list",
    "task.search",
    "thread.list",
    "task.get",
    "turn.interrupt",
    "task.cancel",
    "task.pause",
    "task.resume",
    "task.retry",
    "task.checkpoints",
    "task.rewind",
    "task.fork",
    "task.archive",
    "task.delete",
    "prompt.submit",
    "gate.list",
    "gate.resolve",
    "context.preview",
    "context.events",
    "context.instructions",
    "context.commands",
    "events.history",
    "thread.switchDriver",
];

impl RpcCapabilityModule for TaskCapability {
    fn id(&self) -> &'static str {
        "task"
    }

    fn display_name(&self) -> &'static str {
        "Task & Gate Runtime"
    }

    fn description(&self) -> &'static str {
        "Task lifecycle, prompts, approval gates, checkpoints, and driver handoff"
    }

    fn required_scopes(&self) -> &'static [&'static str] {
        &["task:read", "task:submit", "gate:read", "gate:resolve"]
    }

    fn methods(&self) -> &'static [&'static str] {
        METHODS
    }

    fn dispatch<'a>(
        &'a self,
        ctx: &'a RpcContext<'a>,
        method: &'a str,
        params: Value,
    ) -> RpcFuture<'a> {
        Box::pin(async move {
            let state = ctx.state;
            let app_runtime = crate::app_runtime::RequestPorts::new(state);
            let auth = ctx.auth;
            let actor = actor_from_auth(auth);
            match method {
                "task.list" => {
                    need_scope(auth, "task:read")?;
                    app_runtime
                        .task_gate()
                        .task_list(params, &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "task.search" => {
                    need_scope(auth, "task:read")?;
                    let query = params
                        .get("query")
                        .or_else(|| params.get("q"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let limit = params.get("limit").and_then(Value::as_i64);
                    app_runtime
                        .task_gate()
                        .task_search(query, limit, &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "thread.list" => {
                    need_scope(auth, "task:read")?;
                    let tid = params
                        .get("taskId")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let limit = params.get("limit").and_then(Value::as_i64).unwrap_or(20);
                    app_runtime
                        .task_gate()
                        .thread_list(tid, limit)
                        .await
                        .map_err(RpcError::from)
                }

                "task.get" => {
                    need_scope(auth, "task:read")?;
                    let tid = req_task_id(&params)?;
                    app_runtime
                        .task_gate()
                        .task_get(tid, &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "turn.interrupt" => {
                    need_scope(auth, "task:submit")?;
                    let tid = req_task_id(&params)?;
                    app_runtime
                        .task_gate()
                        .turn_interrupt(tid)
                        .await
                        .map_err(RpcError::from)
                }

                "task.cancel" => {
                    need_scope(auth, "task:submit")?;
                    let tid = params
                        .get("taskId")
                        .and_then(Value::as_str)
                        .ok_or_else(|| RpcError::invalid("taskId required"))?;
                    app_runtime
                        .task_gate()
                        .task_cancel(tid)
                        .await
                        .map_err(RpcError::from)
                }

                "task.pause" => {
                    need_scope(auth, "task:submit")?;
                    let tid = req_task_id(&params)?;
                    app_runtime
                        .task_gate()
                        .task_pause(tid)
                        .await
                        .map_err(RpcError::from)
                }

                "task.resume" => {
                    need_scope(auth, "task:submit")?;
                    let tid = req_task_id(&params)?;
                    app_runtime
                        .task_gate()
                        .task_resume(tid)
                        .await
                        .map_err(RpcError::from)
                }

                "task.retry" => {
                    need_scope(auth, "task:submit")?;
                    let tid = req_task_id(&params)?;
                    app_runtime
                        .task_gate()
                        .task_retry(tid)
                        .await
                        .map_err(RpcError::from)
                }

                "task.checkpoints" => {
                    need_scope(auth, "task:read")?;
                    let tid = req_task_id(&params)?;
                    let limit = params.get("limit").and_then(Value::as_i64).unwrap_or(50);
                    app_runtime
                        .task_gate()
                        .task_checkpoints(tid, limit)
                        .await
                        .map_err(RpcError::from)
                }

                "task.rewind" => {
                    need_scope(auth, "task:submit")?;
                    let tid = req_task_id(&params)?;
                    let cid = params
                        .get("checkpointId")
                        .and_then(Value::as_str)
                        .ok_or_else(|| RpcError::invalid("checkpointId required"))?;
                    app_runtime
                        .task_gate()
                        .task_rewind(tid, cid)
                        .await
                        .map_err(RpcError::from)
                }

                "task.fork" => {
                    need_scope(auth, "task:submit")?;
                    let tid = req_task_id(&params)?;
                    let cid = req_checkpoint_id(&params)?;
                    let input = parse_fork_task_input(&params);
                    app_runtime
                        .task_gate()
                        .task_fork(tid, cid, input, &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "task.archive" => {
                    need_scope(auth, "task:submit")?;
                    let tid = req_task_id(&params)?;
                    let archived = params
                        .get("archived")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    let cleanup = parse_worktree_cleanup(&params);
                    app_runtime
                        .task_gate()
                        .task_archive(tid, archived, cleanup)
                        .await
                        .map_err(RpcError::from)
                }

                "task.delete" => {
                    need_scope(auth, "task:submit")?;
                    let tid = req_task_id(&params)?;
                    let cleanup = parse_worktree_cleanup(&params);
                    app_runtime
                        .task_gate()
                        .task_delete(tid, cleanup)
                        .await
                        .map_err(RpcError::from)
                }

                "prompt.submit" => {
                    need_scope(auth, "task:submit")?;
                    app_runtime
                        .task_gate()
                        .prompt_submit(params)
                        .await
                        .map_err(RpcError::from)
                }

                "gate.list" => {
                    need_scope(auth, "gate:read")?;
                    let limit = params.get("limit").and_then(Value::as_i64).unwrap_or(200);
                    let svc = &app_runtime.task_gate();
                    svc.gate_list(
                        opt_str(&params, "status"),
                        opt_str(&params, "taskId"),
                        limit,
                    )
                    .await
                    .map_err(RpcError::from)
                }

                "gate.resolve" => {
                    if !has_scope(&auth.scopes, auth.full, "gate:resolve") {
                        return Err(RpcError::forbidden("missing scope gate:resolve"));
                    }
                    let req = parse_gate_resolve_input(params)?;
                    app_runtime
                        .task_gate()
                        .gate_resolve(req, &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "context.preview" => {
                    need_scope(auth, "task:read")?;
                    let target = target_driver(&params).unwrap_or("omp-rpc");
                    let svc = &app_runtime.task_gate();
                    svc.context_preview(
                        opt_str(&params, "taskId"),
                        opt_str(&params, "threadId"),
                        target,
                    )
                    .await
                    .map_err(RpcError::from)
                }

                "context.events" | "events.history" => {
                    need_scope(auth, "task:read")?;
                    let q = parse_events_history_query(&params);
                    app_runtime
                        .task_gate()
                        .events_history(q, &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "context.instructions" => {
                    need_scope(auth, "task:read")?;
                    app_runtime
                        .task_gate()
                        .context_instructions(
                            opt_str(&params, "taskId"),
                            opt_str(&params, "threadId"),
                        )
                        .await
                        .map_err(RpcError::from)
                }

                "context.commands" => {
                    need_scope(auth, "task:read")?;
                    app_runtime
                        .task_gate()
                        .context_commands(opt_str(&params, "taskId"), opt_str(&params, "threadId"))
                        .await
                        .map_err(RpcError::from)
                }

                "thread.switchDriver" => {
                    need_scope(auth, "local:control")?;
                    let target = target_driver(&params)
                        .ok_or_else(|| RpcError::invalid("targetDriverKind required"))?;
                    let svc = &app_runtime.task_gate();
                    svc.thread_switch_driver(
                        opt_str(&params, "taskId"),
                        opt_str(&params, "threadId"),
                        target,
                        opt_str(&params, "driverCommand"),
                        &actor,
                    )
                    .await
                    .map_err(RpcError::from)
                }

                _ => Err(
                    RpcError::new("METHOD_NOT_FOUND", format!("unknown method '{}'", method))
                        .with_reason("method_not_found"),
                ),
            }
        })
    }
}

fn opt_str(params: &Value, key: &str) -> Option<String> {
    params.get(key).and_then(Value::as_str).map(str::to_string)
}

fn target_driver(params: &Value) -> Option<&str> {
    params
        .get("targetDriverKind")
        .or_else(|| params.get("targetDriver"))
        .and_then(Value::as_str)
}

fn parse_worktree_cleanup(params: &Value) -> workstation_application::WorktreeCleanupInput {
    workstation_application::WorktreeCleanupInput {
        force: params
            .get("force")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        keep_worktree: params
            .get("keepWorktree")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    }
}

fn req_task_id(params: &Value) -> RpcResult<&str> {
    params
        .get("taskId")
        .or_else(|| params.get("id"))
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::invalid("taskId required"))
}

fn req_checkpoint_id(params: &Value) -> RpcResult<&str> {
    params
        .get("checkpointId")
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::invalid("checkpointId required"))
}

fn parse_fork_task_input(params: &Value) -> workstation_application::ForkTaskInput {
    workstation_application::ForkTaskInput {
        title: opt_str(params, "title"),
        prompt: opt_str(params, "prompt"),
        driver_kind: opt_str(params, "driverKind"),
        authorize_local: false,
    }
}

fn parse_gate_resolve_input(params: Value) -> RpcResult<workstation_application::GateResolveInput> {
    let req: GateResolveRequest = serde_json::from_value(params)
        .map_err(|e| RpcError::invalid(format!("invalid gate.resolve params: {}", e)))?;
    Ok(workstation_application::GateResolveInput {
        gate_id: req.gate_id,
        choice: req.choice,
        note: req.note,
        expected_revision: req.expected_revision,
        idempotency_key: req.idempotency_key,
        action_digest: req.action_digest,
    })
}

fn parse_events_history_query(params: &Value) -> workstation_application::EventsHistoryQuery {
    workstation_application::EventsHistoryQuery {
        task_id: params
            .get("taskId")
            .and_then(Value::as_str)
            .map(str::to_string),
        thread_id: params
            .get("threadId")
            .and_then(Value::as_str)
            .map(str::to_string),
        after_seq: params
            .get("afterSeq")
            .or_else(|| params.get("after_seq"))
            .and_then(Value::as_i64)
            .unwrap_or(0),
        before_seq: params
            .get("beforeSeq")
            .or_else(|| params.get("before_seq"))
            .and_then(Value::as_i64)
            .filter(|&s| s > 0),
        tail: params.get("tail").and_then(Value::as_bool).unwrap_or(false),
        limit: params.get("limit").and_then(Value::as_i64).unwrap_or(200),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppState;
    use crate::server::registry::{local_test_auth, remote_test_auth};
    use crate::store::test_launch_req;
    use serde_json::json;

    #[tokio::test]
    async fn task_list_and_task_get_return_persisted_tasks_and_enforce_scope() {
        let (dir, state) = AppState::for_test().await;
        let (task, _) = state
            .store
            .create_task(&test_launch_req("rpc task test", dir.path()), "autonomy")
            .await
            .unwrap();

        let auth = local_test_auth();
        let ctx = RpcContext {
            state: &state,
            auth: &auth,
        };

        let listed = TASK_CAPABILITY
            .dispatch(&ctx, "task.list", json!({ "limit": 10 }))
            .await
            .unwrap();
        assert_eq!(listed["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(listed["tasks"][0]["id"], task.id);

        let mission = TASK_CAPABILITY
            .dispatch(&ctx, "task.get", json!({ "taskId": task.id }))
            .await
            .unwrap();
        assert_eq!(mission["task"]["id"], task.id);
        assert_eq!(mission["mode"], "autonomy");

        let denied_auth = remote_test_auth(&[]);
        let denied_ctx = RpcContext {
            state: &state,
            auth: &denied_auth,
        };
        let err = TASK_CAPABILITY
            .dispatch(&denied_ctx, "task.list", json!({}))
            .await
            .unwrap_err();
        assert_eq!(err.code, "POLICY_DENIED");

        // task.search returns matching tasks and enforces task:read scope.
        let searched = TASK_CAPABILITY
            .dispatch(
                &ctx,
                "task.search",
                json!({ "query": &task.title, "limit": 10 }),
            )
            .await
            .unwrap();
        assert_eq!(searched["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(searched["tasks"][0]["taskId"], task.id);

        let search_denied = TASK_CAPABILITY
            .dispatch(&denied_ctx, "task.search", json!({ "query": &task.title }))
            .await
            .unwrap_err();
        assert_eq!(search_denied.code, "POLICY_DENIED");
    }

    #[tokio::test]
    async fn task_methods_enforce_scopes_validation_not_found_and_happy_paths() {
        use crate::server::registry::{
            assert_missing_scopes_rejected, assert_rpc_err, dispatch_local, dispatch_remote,
        };

        let (dir, state) = AppState::for_test().await;

        // Table-driven missing scope checks across all 20 task methods.
        let scope_cases: Vec<(&str, Value, &[&str])> = vec![
            ("task.list", json!({}), &["gate:read"]),
            ("thread.list", json!({}), &["gate:read"]),
            ("task.get", json!({}), &["gate:read"]),
            ("turn.interrupt", json!({}), &["task:read"]),
            ("task.cancel", json!({}), &["task:read"]),
            ("task.pause", json!({}), &["task:read"]),
            ("task.resume", json!({}), &["task:read"]),
            ("task.retry", json!({}), &["task:read"]),
            ("task.checkpoints", json!({}), &["gate:read"]),
            ("task.rewind", json!({}), &["task:read"]),
            ("task.fork", json!({}), &["task:read"]),
            ("task.archive", json!({}), &["task:read"]),
            ("task.delete", json!({}), &["task:read"]),
            ("prompt.submit", json!({}), &["task:read"]),
            ("gate.list", json!({}), &["task:read"]),
            ("gate.resolve", json!({}), &["gate:read"]),
            ("context.preview", json!({}), &["gate:read"]),
            ("context.events", json!({}), &["gate:read"]),
            ("events.history", json!({}), &["gate:read"]),
            ("thread.switchDriver", json!({}), &["task:submit"]),
        ];
        assert_missing_scopes_rejected(&TASK_CAPABILITY, &state, &scope_cases).await;

        // Invalid parameters across parameter-validating methods.
        let invalid_cases = [
            ("task.get", json!({})),
            ("turn.interrupt", json!({})),
            ("task.cancel", json!({})),
            ("task.pause", json!({})),
            ("task.resume", json!({})),
            ("task.retry", json!({})),
            ("task.checkpoints", json!({})),
            ("task.rewind", json!({})),
            ("task.rewind", json!({ "taskId": "t1" })),
            ("task.fork", json!({})),
            ("task.fork", json!({ "taskId": "t1" })),
            ("task.archive", json!({})),
            ("task.delete", json!({})),
            ("prompt.submit", json!({})),
            ("gate.resolve", json!({})),
            ("thread.switchDriver", json!({})),
        ];
        for (method, params) in invalid_cases {
            let err = dispatch_local(&TASK_CAPABILITY, &state, method, params)
                .await
                .unwrap_err();
            assert_rpc_err(&err, "INVALID_INPUT", None);
        }

        // Missing entity error mapping.
        for (method, params) in [
            ("task.get", json!({ "taskId": "missing" })),
            ("turn.interrupt", json!({ "taskId": "missing" })),
            ("task.pause", json!({ "taskId": "missing" })),
            ("task.resume", json!({ "taskId": "missing" })),
            ("task.retry", json!({ "taskId": "missing" })),
            ("task.checkpoints", json!({ "taskId": "missing" })),
            (
                "task.rewind",
                json!({ "taskId": "missing", "checkpointId": "chk_1" }),
            ),
            (
                "task.fork",
                json!({ "taskId": "missing", "checkpointId": "chk_1" }),
            ),
            ("task.archive", json!({ "taskId": "missing" })),
            ("task.delete", json!({ "taskId": "missing" })),
            (
                "gate.resolve",
                json!({ "gateId": "missing_gate", "choice": "allow_once" }),
            ),
            ("context.preview", json!({ "taskId": "missing" })),
            (
                "thread.switchDriver",
                json!({ "taskId": "missing", "targetDriverKind": "omp-rpc" }),
            ),
        ] {
            let err = dispatch_local(&TASK_CAPABILITY, &state, method, params)
                .await
                .unwrap_err();
            assert_rpc_err(&err, "NOT_FOUND", None);
        }

        // Create a task and exercise SQLite-backed happy paths + remote guards.
        let (task, _) = state
            .store
            .create_task(&test_launch_req("task rpc happy", dir.path()), "autonomy")
            .await
            .unwrap();

        let threads = dispatch_local(&TASK_CAPABILITY, &state, "thread.list", json!({}))
            .await
            .unwrap();
        assert_eq!(threads["threads"].as_array().unwrap().len(), 1);
        let thread_by_id = dispatch_local(
            &TASK_CAPABILITY,
            &state,
            "thread.list",
            json!({ "taskId": task.id }),
        )
        .await
        .unwrap();
        assert_eq!(thread_by_id["threads"][0]["taskId"], task.id);

        let preview = dispatch_local(
            &TASK_CAPABILITY,
            &state,
            "context.preview",
            json!({ "taskId": task.id }),
        )
        .await
        .unwrap();
        assert_eq!(preview["taskId"], task.id);

        let ctx_events = dispatch_local(
            &TASK_CAPABILITY,
            &state,
            "context.events",
            json!({ "taskId": task.id, "limit": 10 }),
        )
        .await
        .unwrap();
        assert!(ctx_events["events"].is_array());

        let hist_events = dispatch_remote(
            &TASK_CAPABILITY,
            &state,
            &["task:read"],
            "events.history",
            json!({ "taskId": task.id, "tail": true, "limit": 10 }),
        )
        .await
        .unwrap();
        assert!(hist_events["events"].is_array());

        // Remote thread.switchDriver rejects driverCommand override.
        let switch_blocked = dispatch_remote(
            &TASK_CAPABILITY,
            &state,
            &["local:control"],
            "thread.switchDriver",
            json!({
                "taskId": task.id,
                "targetDriverKind": "omp-rpc",
                "driverCommand": "/tmp/evil"
            }),
        )
        .await
        .unwrap_err();
        assert_rpc_err(&switch_blocked, "POLICY_DENIED", Some("local_only"));

        // Gate list & remote gate.resolve step-up guard + local resolve.
        let (gate, _) = state
            .store
            .create_gate(
                Some(task.id.clone()),
                "permission",
                "Approve high risk",
                "summary",
                "high",
                &json!({ "kind": "permission" }),
                vec![GateChoice {
                    id: "allow_once".into(),
                    label: "Allow".into(),
                    rule_prefixes: Vec::new(),
                }],
                Some("allow_once".into()),
                json!({}),
                None,
            )
            .await
            .unwrap();

        let listed_gates = dispatch_local(
            &TASK_CAPABILITY,
            &state,
            "gate.list",
            json!({ "taskId": task.id }),
        )
        .await
        .unwrap();
        assert_eq!(listed_gates["gates"].as_array().unwrap().len(), 1);

        let remote_gate_err = dispatch_remote(
            &TASK_CAPABILITY,
            &state,
            &["gate:resolve"],
            "gate.resolve",
            json!({ "gateId": gate.id, "choice": "allow_once" }),
        )
        .await
        .unwrap_err();
        assert_rpc_err(&remote_gate_err, "POLICY_DENIED", Some("step_up_required"));

        let resolved = dispatch_local(
            &TASK_CAPABILITY,
            &state,
            "gate.resolve",
            json!({ "gateId": gate.id, "choice": "allow_once" }),
        )
        .await
        .unwrap();
        assert_eq!(resolved["status"], "resolved");

        // Lifecycle operations: cancel, archive, delete.
        let cancelled = dispatch_local(
            &TASK_CAPABILITY,
            &state,
            "task.cancel",
            json!({ "taskId": task.id }),
        )
        .await
        .unwrap();
        assert_eq!(cancelled["status"], "cancelled");

        let archived = dispatch_local(
            &TASK_CAPABILITY,
            &state,
            "task.archive",
            json!({ "taskId": task.id, "archived": true }),
        )
        .await
        .unwrap();
        assert_eq!(archived["archived"], true);

        let deleted = dispatch_local(
            &TASK_CAPABILITY,
            &state,
            "task.delete",
            json!({ "taskId": task.id }),
        )
        .await
        .unwrap();
        assert_eq!(deleted["deleted"], true);

        let unknown = dispatch_local(&TASK_CAPABILITY, &state, "task.unknown", json!({}))
            .await
            .unwrap_err();
        assert_rpc_err(&unknown, "METHOD_NOT_FOUND", Some("method_not_found"));
    }
}
