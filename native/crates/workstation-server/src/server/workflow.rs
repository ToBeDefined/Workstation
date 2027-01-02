use super::actor_from_auth;
use super::need_scope;
use super::registry::{RpcCapabilityModule, RpcContext, RpcFuture};
use crate::types::*;
use serde_json::Value;

pub(super) struct WorkflowCapability;

pub(super) static WORKFLOW_CAPABILITY: WorkflowCapability = WorkflowCapability;

const METHODS: &[&str] = &[
    "workflow.nodes",
    "workflow.getGraph",
    "workflow.mutate",
    "workflow.listTemplates",
    "workflow.getTemplate",
    "workflow.createTemplate",
    "workflow.saveDraft",
    "workflow.publishTemplate",
    "workflow.listTemplateVersions",
    "workflow.getTemplateVersion",
    "workflow.rollbackTemplate",
    "workflow.duplicateTemplate",
    "workflow.archiveTemplate",
    "workflow.validate",
    "workflow.diff",
    "workflow.saveLayout",
    "workflow.history",
    "workflow.getVersion",
    "workflow.applySpec",
    "workflow.rollback",
];

impl RpcCapabilityModule for WorkflowCapability {
    fn id(&self) -> &'static str {
        "workflow"
    }

    fn display_name(&self) -> &'static str {
        "Workflow Orchestration"
    }

    fn description(&self) -> &'static str {
        "DAG workflow graph inspection, mutations, templates, validation, and rollback"
    }

    fn required_scopes(&self) -> &'static [&'static str] {
        &["task:read", "task:submit"]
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
                "workflow.nodes" => {
                    need_scope(auth, "task:read")?;
                    let tid = req_str(&params, "taskId", "taskId required")?;
                    app_runtime
                        .workflow()
                        .nodes(tid)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.getGraph" => {
                    need_scope(auth, "task:read")?;
                    let tid = req_str(&params, "taskId", "taskId required")?;
                    app_runtime
                        .workflow()
                        .get_graph(tid)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.mutate" => {
                    need_scope(auth, "task:submit")?;
                    let req: workstation_protocol::WorkflowMutateRequest =
                        serde_json::from_value(params).map_err(|e| {
                            RpcError::invalid(format!("workflow.mutate ops 参数格式错误: {}", e))
                        })?;
                    app_runtime
                        .workflow()
                        .mutate(req, &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.listTemplates" => {
                    need_scope(auth, "task:read")?;
                    let q: workstation_protocol::TemplateListQuery = serde_json::from_value(params)
                        .map_err(|e| {
                            RpcError::invalid(format!("listTemplates 参数格式错误: {}", e))
                        })?;
                    app_runtime
                        .workflow()
                        .list_templates(q)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.getTemplate" => {
                    need_scope(auth, "task:read")?;
                    let id = req_str_alt(&params, "id", "templateId", "模板 id required")?;
                    app_runtime
                        .workflow()
                        .get_template(id)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.createTemplate" => {
                    need_scope(auth, "task:submit")?;
                    let input: workstation_protocol::TemplateInput = serde_json::from_value(params)
                        .map_err(|e| {
                            RpcError::invalid(format!("createTemplate 参数格式错误: {}", e))
                        })?;
                    app_runtime
                        .workflow()
                        .create_template(input, &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.saveDraft" => {
                    need_scope(auth, "task:submit")?;
                    let req_actor = params
                        .get("actor")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let input: workstation_protocol::TemplateInput = serde_json::from_value(params)
                        .map_err(|e| RpcError::invalid(format!("saveDraft 参数格式错误: {e}")))?;
                    app_runtime
                        .workflow()
                        .save_draft(input, req_actor.as_deref(), &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.publishTemplate" => {
                    need_scope(auth, "task:submit")?;
                    let req_actor = params
                        .get("actor")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let input: workstation_protocol::TemplateInput = serde_json::from_value(params)
                        .map_err(|e| {
                            RpcError::invalid(format!("publishTemplate 参数格式错误: {e}"))
                        })?;
                    app_runtime
                        .workflow()
                        .publish_template(input, req_actor.as_deref(), &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.listTemplateVersions" => {
                    need_scope(auth, "task:read")?;
                    let tid = req_str_alt(&params, "templateId", "id", "templateId required")?;
                    let limit = params.get("limit").and_then(Value::as_i64).unwrap_or(30);
                    let offset = params.get("offset").and_then(Value::as_i64).unwrap_or(0);
                    app_runtime
                        .workflow()
                        .list_template_versions(tid, limit, offset)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.getTemplateVersion" => {
                    need_scope(auth, "task:read")?;
                    let tid = req_str_alt(&params, "templateId", "id", "templateId required")?;
                    let ver = params
                        .get("version")
                        .and_then(Value::as_i64)
                        .ok_or_else(|| RpcError::invalid("version required"))?;
                    app_runtime
                        .workflow()
                        .get_template_version(tid, ver)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.rollbackTemplate" => {
                    need_scope(auth, "task:submit")?;
                    let tid = req_str_alt(&params, "templateId", "id", "templateId required")?;
                    let ver = params.get("version").and_then(Value::as_i64);
                    let input = parse_rollback_template_input(tid, ver, &params);
                    app_runtime
                        .workflow()
                        .rollback_template(input, &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.duplicateTemplate" => {
                    need_scope(auth, "task:submit")?;
                    let id = req_str_alt(&params, "id", "templateId", "id required")?;
                    let name = params
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let ver = params.get("version").and_then(Value::as_i64);
                    app_runtime
                        .workflow()
                        .duplicate_template(id, name, ver)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.archiveTemplate" => {
                    need_scope(auth, "task:submit")?;
                    let id = req_str_alt(&params, "id", "templateId", "id required")?;
                    let archived = params
                        .get("archived")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    app_runtime
                        .workflow()
                        .archive_template(id, archived)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.validate" => {
                    need_scope(auth, "task:read")?;
                    let req: workstation_protocol::WorkflowValidateRequest =
                        serde_json::from_value(params)
                            .map_err(|e| RpcError::invalid(format!("spec 格式错误: {}", e)))?;
                    app_runtime
                        .workflow()
                        .validate(req, &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.diff" => {
                    need_scope(auth, "task:read")?;
                    let q = parse_diff_query(params)?;
                    state
                        .app_runtime
                        .graph
                        .diff(q)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.saveLayout" => {
                    need_scope(auth, "task:submit")?;
                    let req: workstation_protocol::SaveLayoutRequest =
                        serde_json::from_value(params).map_err(|e| {
                            RpcError::invalid(format!("layout 参数格式错误: {}", e))
                        })?;
                    let resp = state
                        .app_runtime
                        .graph
                        .save_layout(req)
                        .await
                        .map_err(RpcError::from)?;
                    serde_json::to_value(resp).map_err(|e| RpcError::internal(e.to_string()))
                }

                "workflow.history" => {
                    need_scope(auth, "task:read")?;
                    let tid = req_str(&params, "taskId", "taskId required")?;
                    let limit = params.get("limit").and_then(Value::as_i64).unwrap_or(30);
                    app_runtime
                        .workflow()
                        .history(tid, limit)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.getVersion" => {
                    need_scope(auth, "task:read")?;
                    let tid = req_str(&params, "taskId", "taskId required")?;
                    let gv = params
                        .get("graphVersion")
                        .or_else(|| params.get("version"))
                        .and_then(Value::as_i64)
                        .ok_or_else(|| RpcError::invalid("graphVersion required"))?;
                    state
                        .app_runtime
                        .graph
                        .get_version_with_diff(tid, gv)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.applySpec" => {
                    need_scope(auth, "task:submit")?;
                    let cmd: workstation_protocol::ApplyGraphRequest =
                        serde_json::from_value(params).map_err(|e| {
                            RpcError::invalid(format!("applySpec 参数格式错误: {}", e))
                        })?;
                    app_runtime
                        .workflow()
                        .apply_spec(cmd, &actor)
                        .await
                        .map_err(RpcError::from)
                }

                "workflow.rollback" => {
                    need_scope(auth, "task:submit")?;
                    let req = parse_rollback_request(&params)?;
                    app_runtime
                        .workflow()
                        .rollback(req, &actor)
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

fn req_str<'a>(params: &'a Value, key: &str, msg: &str) -> RpcResult<&'a str> {
    params
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::invalid(msg))
}

fn req_str_alt<'a>(params: &'a Value, primary: &str, alt: &str, msg: &str) -> RpcResult<&'a str> {
    params
        .get(primary)
        .or_else(|| params.get(alt))
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::invalid(msg))
}

fn parse_diff_query(params: Value) -> RpcResult<workstation_application::DiffGraphQuery> {
    let req: workstation_protocol::WorkflowDiffRequest = serde_json::from_value(params)
        .map_err(|e| RpcError::invalid(format!("diff 参数格式错误: {}", e)))?;
    Ok(workstation_application::DiffGraphQuery {
        task_id: req.task_id,
        base_spec: req.base_spec,
        target_spec: req.target_spec,
        base_graph_version: req.base_graph_version,
        target_graph_version: req.target_graph_version,
    })
}

fn parse_rollback_template_input(
    tid: &str,
    version: Option<i64>,
    params: &Value,
) -> workstation_protocol::TemplateInput {
    workstation_protocol::TemplateInput {
        id: Some(tid.to_string()),
        version,
        note: params
            .get("note")
            .and_then(Value::as_str)
            .map(str::to_string),
        expected_head_version: params.get("expectedHeadVersion").and_then(Value::as_i64),
        ..Default::default()
    }
}

fn parse_rollback_request(
    params: &Value,
) -> RpcResult<workstation_application::WorkflowRollbackRequest> {
    let task_id = req_str(params, "taskId", "taskId required")?.to_string();
    let target_graph_version = params
        .get("targetGraphVersion")
        .or_else(|| params.get("version"))
        .and_then(Value::as_i64)
        .ok_or_else(|| RpcError::invalid("targetGraphVersion required"))?;
    let reset_done_node_ids = params
        .get("resetDoneNodeIds")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Ok(workstation_application::WorkflowRollbackRequest {
        task_id,
        target_graph_version,
        expected_graph_version: params.get("expectedGraphVersion").and_then(Value::as_i64),
        start: params.get("start").and_then(Value::as_bool).unwrap_or(true),
        reset_done_node_ids,
        force_locked: params
            .get("forceLocked")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppState;
    use crate::server::registry::{local_test_auth, remote_test_auth};
    use crate::store::test_launch_req;
    use serde_json::json;

    #[tokio::test]
    async fn workflow_get_graph_and_remote_mutate_rejection_work_in_isolation() {
        let (dir, state) = AppState::for_test().await;
        let (wf_task, _) = state
            .store
            .create_task(&test_launch_req("wf rpc test", dir.path()), "workflow")
            .await
            .unwrap();
        let (auto_task, _) = state
            .store
            .create_task(&test_launch_req("autonomy task", dir.path()), "autonomy")
            .await
            .unwrap();

        let local_auth = local_test_auth();
        let local_ctx = RpcContext {
            state: &state,
            auth: &local_auth,
        };

        let non_wf = WORKFLOW_CAPABILITY
            .dispatch(
                &local_ctx,
                "workflow.getGraph",
                json!({ "taskId": auto_task.id }),
            )
            .await
            .unwrap();
        assert_eq!(non_wf["supported"], false);

        let wf_graph = WORKFLOW_CAPABILITY
            .dispatch(
                &local_ctx,
                "workflow.getGraph",
                json!({ "taskId": wf_task.id }),
            )
            .await
            .unwrap();
        assert_eq!(wf_graph["supported"], true);
        assert_eq!(wf_graph["taskId"], wf_task.id);
        assert!(!wf_graph["nodes"].as_array().unwrap().is_empty());

        // Remote session attempting command override via workflow.mutate is blocked.
        let remote_auth = remote_test_auth(&["task:submit"]);
        let remote_ctx = RpcContext {
            state: &state,
            auth: &remote_auth,
        };
        let err = WORKFLOW_CAPABILITY
            .dispatch(
                &remote_ctx,
                "workflow.mutate",
                json!({
                    "taskId": wf_task.id,
                    "expectedGraphVersion": 1,
                    "ops": [{
                        "op": "addNode",
                        "node": {
                            "id": "cmd_override",
                            "title": "Shell",
                            "kind": "command",
                            "command": "echo pwn"
                        }
                    }]
                }),
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, "POLICY_DENIED");
        assert_eq!(err.reason_code.as_deref(), Some("local_only"));
    }

    #[tokio::test]
    async fn workflow_methods_enforce_scopes_validation_remote_guards_and_happy_paths() {
        use crate::server::registry::{
            assert_missing_scopes_rejected, assert_rpc_err, dispatch_local, dispatch_remote,
        };

        let (dir, state) = AppState::for_test().await;

        // Table-driven missing scope checks across all 20 workflow methods.
        let scope_cases: Vec<(&str, Value, &[&str])> = vec![
            ("workflow.nodes", json!({}), &["gate:read"]),
            ("workflow.getGraph", json!({}), &["gate:read"]),
            ("workflow.mutate", json!({}), &["task:read"]),
            ("workflow.listTemplates", json!({}), &["gate:read"]),
            ("workflow.getTemplate", json!({}), &["gate:read"]),
            ("workflow.createTemplate", json!({}), &["task:read"]),
            ("workflow.saveDraft", json!({}), &["task:read"]),
            ("workflow.publishTemplate", json!({}), &["task:read"]),
            ("workflow.listTemplateVersions", json!({}), &["gate:read"]),
            ("workflow.getTemplateVersion", json!({}), &["gate:read"]),
            ("workflow.rollbackTemplate", json!({}), &["task:read"]),
            ("workflow.duplicateTemplate", json!({}), &["task:read"]),
            ("workflow.archiveTemplate", json!({}), &["task:read"]),
            ("workflow.validate", json!({}), &["gate:read"]),
            ("workflow.diff", json!({}), &["gate:read"]),
            ("workflow.saveLayout", json!({}), &["task:read"]),
            ("workflow.history", json!({}), &["gate:read"]),
            ("workflow.getVersion", json!({}), &["gate:read"]),
            ("workflow.applySpec", json!({}), &["task:read"]),
            ("workflow.rollback", json!({}), &["task:read"]),
        ];
        assert_missing_scopes_rejected(&WORKFLOW_CAPABILITY, &state, &scope_cases).await;

        // Invalid parameters across parameter-validating methods.
        let invalid_cases = [
            ("workflow.nodes", json!({})),
            ("workflow.getGraph", json!({})),
            ("workflow.mutate", json!({})),
            ("workflow.getTemplate", json!({})),
            ("workflow.listTemplateVersions", json!({})),
            ("workflow.getTemplateVersion", json!({})),
            ("workflow.getTemplateVersion", json!({ "templateId": "x" })),
            ("workflow.rollbackTemplate", json!({})),
            ("workflow.duplicateTemplate", json!({})),
            ("workflow.archiveTemplate", json!({})),
            ("workflow.validate", json!({})),
            ("workflow.saveLayout", json!({ "layout": {} })),
            ("workflow.history", json!({})),
            ("workflow.getVersion", json!({})),
            ("workflow.getVersion", json!({ "taskId": "t1" })),
            ("workflow.applySpec", json!({})),
            ("workflow.rollback", json!({})),
            ("workflow.rollback", json!({ "taskId": "t1" })),
        ];
        for (method, params) in invalid_cases {
            let err = dispatch_local(&WORKFLOW_CAPABILITY, &state, method, params)
                .await
                .unwrap_err();
            assert_rpc_err(&err, "INVALID_INPUT", None);
        }

        // Missing entity error mapping.
        for (method, params) in [
            ("workflow.getTemplate", json!({ "id": "missing_tpl" })),
            (
                "workflow.getTemplateVersion",
                json!({ "templateId": "missing_tpl", "version": 1 }),
            ),
            (
                "workflow.rollback",
                json!({ "taskId": "missing_task", "targetGraphVersion": 1 }),
            ),
        ] {
            let err = dispatch_local(&WORKFLOW_CAPABILITY, &state, method, params)
                .await
                .unwrap_err();
            assert_rpc_err(&err, "NOT_FOUND", None);
        }

        // Full SQLite-backed template lifecycle happy path + remote rollbackTemplate guard.
        let safe_spec = json!({
            "name": "Safe Template",
            "nodes": [{ "id": "a", "title": "Plan", "kind": "agent", "prompt": "plan" }]
        });
        let cmd_spec = json!({
            "name": "Cmd Template",
            "nodes": [{ "id": "c", "title": "Run", "kind": "command", "command": "echo hi" }]
        });

        let created = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.createTemplate",
            json!({ "name": "My Tpl", "category": "dev", "spec": cmd_spec }),
        )
        .await
        .unwrap();
        let tpl_id = created["template"]["id"]
            .as_str()
            .or_else(|| created["id"].as_str())
            .expect("template id")
            .to_string();

        let listed = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.listTemplates",
            json!({}),
        )
        .await
        .unwrap();
        assert!(!listed["templates"].as_array().unwrap().is_empty());

        let fetched = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.getTemplate",
            json!({ "id": tpl_id }),
        )
        .await
        .unwrap();
        assert_eq!(
            fetched["template"]["id"]
                .as_str()
                .or_else(|| fetched["id"].as_str()),
            Some(tpl_id.as_str())
        );

        let _draft = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.saveDraft",
            json!({ "id": tpl_id, "name": "My Tpl v2", "spec": safe_spec }),
        )
        .await
        .unwrap();

        let _pub = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.publishTemplate",
            json!({ "id": tpl_id, "name": "My Tpl v2", "spec": safe_spec }),
        )
        .await
        .unwrap();

        let versions = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.listTemplateVersions",
            json!({ "templateId": tpl_id }),
        )
        .await
        .unwrap();
        assert!(versions["versions"].as_array().unwrap().len() >= 2);

        let v1 = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.getTemplateVersion",
            json!({ "templateId": tpl_id, "version": 1 }),
        )
        .await
        .unwrap();
        assert_eq!(v1["version"], 1);

        // Remote rollbackTemplate to v1 (which has a command node) is blocked as local_only.
        let remote_rb_tpl = dispatch_remote(
            &WORKFLOW_CAPABILITY,
            &state,
            &["task:submit"],
            "workflow.rollbackTemplate",
            json!({ "templateId": tpl_id, "version": 1 }),
        )
        .await
        .unwrap_err();
        assert_rpc_err(&remote_rb_tpl, "POLICY_DENIED", Some("local_only"));

        let _rb_tpl = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.rollbackTemplate",
            json!({ "templateId": tpl_id, "version": 1 }),
        )
        .await
        .unwrap();

        let dup = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.duplicateTemplate",
            json!({ "id": tpl_id, "name": "Dup Tpl" }),
        )
        .await
        .unwrap();
        assert!(dup["template"]["id"].is_string() || dup["id"].is_string());

        let arch = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.archiveTemplate",
            json!({ "id": tpl_id, "archived": true }),
        )
        .await
        .unwrap();
        assert_eq!(arch["archived"], true);

        // Workflow instance graph happy paths: nodes, validate, diff, saveLayout, history, getVersion, applySpec, rollback.
        let (wf_task, _) = state
            .store
            .create_task(&test_launch_req("wf ops", dir.path()), "workflow")
            .await
            .unwrap();
        let initial_spec: crate::workflow::WorkflowSpec =
            serde_json::from_value(cmd_spec.clone()).unwrap();
        state
            .store
            .set_task_workflow_spec(&wf_task.id, &cmd_spec.to_string())
            .await
            .unwrap();
        state
            .store
            .record_initial_workflow_graph_version(&wf_task.id, &initial_spec, "launch", "init")
            .await
            .unwrap();

        let nodes = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.nodes",
            json!({ "taskId": wf_task.id }),
        )
        .await
        .unwrap();
        assert_eq!(nodes["graphVersion"], 1);

        let validated = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.validate",
            json!({ "spec": safe_spec }),
        )
        .await
        .unwrap();
        assert!(validated.get("ok").is_some() || validated.get("errors").is_some());

        let diffed = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.diff",
            json!({ "baseSpec": cmd_spec, "targetSpec": safe_spec }),
        )
        .await
        .unwrap();
        assert!(diffed.is_object());

        let layout = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.saveLayout",
            json!({ "taskId": wf_task.id, "layout": { "nodes": {} } }),
        )
        .await
        .unwrap();
        assert!(layout.is_object());

        let hist = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.history",
            json!({ "taskId": wf_task.id }),
        )
        .await
        .unwrap();
        assert_eq!(hist["versions"].as_array().unwrap().len(), 1);

        let gv1 = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.getVersion",
            json!({ "taskId": wf_task.id, "graphVersion": 1 }),
        )
        .await
        .unwrap();
        assert_eq!(
            gv1["graphVersion"]
                .as_i64()
                .or_else(|| gv1["version"]["graphVersion"].as_i64())
                .or_else(|| gv1["version"]["version"].as_i64()),
            Some(1)
        );

        // Remote applySpec with command node is rejected as local_only.
        let remote_apply = dispatch_remote(
            &WORKFLOW_CAPABILITY,
            &state,
            &["task:submit"],
            "workflow.applySpec",
            json!({ "taskId": wf_task.id, "spec": cmd_spec, "start": false }),
        )
        .await
        .unwrap_err();
        assert_rpc_err(&remote_apply, "POLICY_DENIED", Some("local_only"));

        let applied = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.applySpec",
            json!({ "taskId": wf_task.id, "spec": safe_spec, "start": false }),
        )
        .await
        .unwrap();
        assert_eq!(applied["graphVersion"], 2);

        // Remote rollback to v1 (command node) is rejected as local_only.
        let remote_rb = dispatch_remote(
            &WORKFLOW_CAPABILITY,
            &state,
            &["task:submit"],
            "workflow.rollback",
            json!({ "taskId": wf_task.id, "targetGraphVersion": 1, "start": false }),
        )
        .await
        .unwrap_err();
        assert_rpc_err(&remote_rb, "POLICY_DENIED", Some("local_only"));

        let rolled = dispatch_local(
            &WORKFLOW_CAPABILITY,
            &state,
            "workflow.rollback",
            json!({ "taskId": wf_task.id, "targetGraphVersion": 1, "start": false }),
        )
        .await
        .unwrap();
        assert_eq!(rolled["graphVersion"], 3);

        let unknown = dispatch_local(&WORKFLOW_CAPABILITY, &state, "workflow.unknown", json!({}))
            .await
            .unwrap_err();
        assert_rpc_err(&unknown, "METHOD_NOT_FOUND", Some("method_not_found"));
    }
}
