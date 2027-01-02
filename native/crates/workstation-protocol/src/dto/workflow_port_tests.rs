use super::*;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use workstation_domain::{WorkflowNodeSpec, WorkflowSpec};

fn canonical_spec_json() -> Value {
    serde_json::to_value(WorkflowSpec {
        name: Some("delivery".into()),
        max_parallel: Some(3),
        graph_version: 2,
        nodes: vec![WorkflowNodeSpec {
            id: "impl".into(),
            title: "Implement".into(),
            kind: "agent".into(),
            goal: Some("build feature".into()),
            cwd: None,
            driver_kind: None,
            isolation_mode: None,
            verify_commands: vec!["cargo test".into()],
            command: None,
            mobile: None,
            depends_on: vec![],
            optional: None,
            timeout_sec: Some(600),
            autonomy_profile: None,
            protected_paths: vec![],
            locked: None,
            origin: Some("user".into()),
            notes: None,
            auto_retry: Some(1),
            on_failure: None,
        }],
    })
    .unwrap()
}

fn assert_roundtrip<T>(sample: Value)
where
    T: DeserializeOwned + Serialize,
{
    let decoded: T = serde_json::from_value(sample.clone()).unwrap();
    let encoded = serde_json::to_value(decoded).unwrap();
    assert_eq!(encoded, sample);
}

fn layout_sample() -> Value {
    json!({
        "nodes": { "impl": { "x": 120.0, "y": 80.0 } },
        "zoom": 1.0
    })
}

fn version_meta_json() -> Value {
    json!({
        "version": 2,
        "note": "release candidate",
        "createdAt": 1_700_000_010_000i64,
        "nodeCount": 1
    })
}

fn detail_json(published_spec: Value, draft: Value) -> Value {
    let has_draft = !draft.is_null();
    json!({
        "template": {
            "id": "wft-1",
            "name": "Delivery",
            "description": "Two-stage delivery",
            "category": "delivery",
            "tags": ["通用", "ci"],
            "builtin": false,
            "headVersion": 2,
            "publishedSpec": published_spec,
            "layout": layout_sample(),
            "draft": draft,
            "hasDraft": has_draft,
            "archived": false,
            "useCount": 4,
            "lastUsedAt": 1_700_000_020_000i64,
            "createdAt": 1_700_000_000_000i64,
            "updatedAt": 1_700_000_020_000i64
        },
        "versions": [version_meta_json()]
    })
}

#[test]
fn nodes_snapshot_roundtrips_null_and_populated_spec() {
    let item = json!({
        "nodeId": "impl", "id": "impl", "title": "Implement", "kind": "agent",
        "kindLabel": "Agent", "status": "running", "childTaskId": "task-child-1",
        "childStatus": null, "childOpenGates": 0, "blockedByChildGate": false,
        "attempt": 1, "summary": "working", "updatedAt": 100,
        "dependsOn": [], "verifyCommands": [], "optional": false, "locked": false,
        "protectedPaths": []
    });
    assert_roundtrip::<WorkflowNodesSnapshotResponse>(json!({
        "nodes": [item], "spec": null, "graphVersion": 0
    }));
    assert_roundtrip::<WorkflowNodesSnapshotResponse>(json!({
        "nodes": [], "spec": canonical_spec_json(), "graphVersion": 3
    }));
}

#[test]
fn get_graph_response_roundtrips_supported_and_unsupported() {
    assert_roundtrip::<GetGraphResp>(json!({
        "taskId": "task-1", "mode": "autonomy", "supported": false, "graphVersion": 1,
        "maxParallel": 0, "name": "", "verifyCommands": [], "cwd": "", "hasParentMobile": false,
        "spec": null, "layout": {}, "sourceTemplateId": null, "sourceTemplateVersion": null,
        "layers": [], "nodes": []
    }));
    assert_roundtrip::<GetGraphResp>(json!({
        "taskId": "task-2", "mode": "workflow", "supported": true, "graphVersion": 2,
        "maxParallel": 3, "name": "delivery", "verifyCommands": ["cargo test"], "cwd": "/repo",
        "hasParentMobile": false, "spec": canonical_spec_json(), "layout": layout_sample(),
        "sourceTemplateId": "wft-1", "sourceTemplateVersion": 2,
        "layers": [["impl"]], "nodes": []
    }));
}

#[test]
fn mutation_response_roundtrips_optional_and_null_extra_keys() {
    let mut replay = json!({
        "taskId": "wf-1", "graphVersion": 5, "previousVersion": 4,
        "spec": canonical_spec_json(), "layout": layout_sample(),
        "idempotentReplay": true
    });
    assert_roundtrip::<WorkflowMutationResponse>(replay.clone());

    if let Some(obj) = replay.as_object_mut() {
        obj.insert("parentShouldRun".into(), json!(false));
        obj.insert("shouldStartLoop".into(), json!(false));
        obj.insert("rewiredEdges".into(), json!([]));
        obj.insert("warnings".into(), json!([]));
        obj.insert("noop".into(), json!(true));
        obj.insert("diff".into(), Value::Null);
        obj.insert("applied".into(), json!(true));
        obj.insert(
            "mutation".into(),
            json!({ "graphVersion": 5, "opsCount": 1 }),
        );
        obj.insert("nodes".into(), json!([]));
        obj.insert("preflight".into(), json!({ "ok": true }));
        obj.insert("cancelRunningNodeIds".into(), json!(["a", "b"]));
    }
    assert_roundtrip::<WorkflowMutationResponse>(replay);
}

#[test]
fn template_list_and_version_lists_roundtrip() {
    assert_roundtrip::<WorkflowTemplateListResponse>(json!({
        "templates": [{
            "id": "wft-1", "name": "Delivery", "description": "desc", "category": "delivery",
            "tags": ["a"], "builtin": false, "headVersion": 2, "nodeCount": 1, "hasDraft": true,
            "archived": false, "useCount": 0, "lastUsedAt": 10, "createdAt": 5, "updatedAt": 11
        }],
        "total": 1
    }));
    assert_roundtrip::<WorkflowTemplateListResponse>(json!({ "templates": [], "total": 0 }));
    assert_roundtrip::<WorkflowTemplateVersionListResponse>(json!({
        "templateId": "wft-1", "versions": [version_meta_json()], "total": 1
    }));
    assert_roundtrip::<WorkflowTemplateVersionMeta>(version_meta_json());
}

#[test]
fn template_detail_and_draft_distinguish_omitted_or_null_fields() {
    let draft = json!({
        "spec": canonical_spec_json(),
        "layout": layout_sample(),
        "name": "Draft delivery",
        "description": "draft desc",
        "category": "delivery",
        "tags": ["draft"],
        "baseVersion": 2,
        "savedAt": 1_700_000_030_000i64
    });
    assert_roundtrip::<WorkflowTemplateDetailResponse>(detail_json(Value::Null, draft));
    assert_roundtrip::<WorkflowTemplateDetailResponse>(detail_json(
        canonical_spec_json(),
        Value::Null,
    ));
}

#[test]
fn template_version_archive_and_validation_roundtrip() {
    assert_roundtrip_version();
    assert_roundtrip::<WorkflowArchiveTemplateResponse>(json!({ "id": "wft-1", "archived": true }));
    assert_roundtrip::<WorkflowValidateResponse>(json!({
        "ok": false,
        "errors": [{ "code": "E_CWD", "message": "missing cwd" }],
        "warnings": [{ "code": "W_TIMEOUT", "nodeId": "impl", "message": "long timeout" }],
        "hints": [],
        "stats": {
            "nodeCount": 1, "edgeCount": 0, "layerCount": 1, "criticalPathLength": 1,
            "components": 1, "maxParallel": 1, "estimatedTimeoutSec": 600
        },
        "detectedCommands": ["cargo test"]
    }));
}

fn assert_roundtrip_version() {
    assert_roundtrip::<WorkflowTemplateVersionResponse>(json!({
        "templateId": "wft-1", "version": 3, "spec": canonical_spec_json(),
        "layout": layout_sample(), "note": "published", "createdAt": 1_700_000_050_000i64
    }));
}

#[test]
fn template_gateway_and_repository_dtos_roundtrip_realistic_shapes() {
    assert_roundtrip::<WorkflowTemplateListResponse>(json!({
        "templates": [{
            "id": "wft-1", "name": "Delivery", "description": "", "category": "delivery",
            "tags": ["ci"], "builtin": false, "headVersion": 2, "nodeCount": 3,
            "hasDraft": true, "archived": false, "useCount": 0, "lastUsedAt": 0,
            "createdAt": 100, "updatedAt": 200
        }],
        "total": 1
    }));
    assert_roundtrip::<WorkflowTemplateListResponse>(json!({ "templates": [], "total": 0 }));
    assert_roundtrip::<TemplateDraftSaveResponse>(json!({
        "id": "wft-1", "savedAt": 123, "updatedAt": 123, "headVersion": 0,
        "hasDraft": true,
        "draft": {
            "spec": canonical_spec_json(), "layout": layout_sample(), "name": "Draft",
            "description": "", "category": "custom", "tags": [], "baseVersion": 0, "savedAt": 123
        }
    }));
    assert_roundtrip::<TemplatePublishResponse>(json!({
        "id": "wft-1", "version": 3, "headVersion": 3, "spec": canonical_spec_json(),
        "layout": layout_sample(), "savedAt": 456, "updatedAt": 456, "note": "发布版本 v3",
        "validation": {
            "ok": true, "errors": [], "warnings": [], "hints": [],
            "stats": {
                "nodeCount": 1, "edgeCount": 0, "layerCount": 1, "criticalPathLength": 1,
                "components": 1, "maxParallel": 1, "estimatedTimeoutSec": 600
            }
        }
    }));
    assert_roundtrip::<WorkflowTemplateVersionListResponse>(json!({
        "templateId": "wft-1", "versions": [version_meta_json()], "total": 1
    }));
    assert_roundtrip::<GraphVersionEntry>(json!({
        "taskId": "wf-1", "graphVersion": 7, "previousVersion": 6,
        "spec": canonical_spec_json(), "actor": "local-user", "reason": "edit",
        "createdAt": 1_700_000_070_000i64
    }));
    assert_roundtrip::<GraphVersionEntry>(json!({
        "taskId": "wf-1", "graphVersion": 1, "previousVersion": 1, "spec": null,
        "actor": "", "reason": "", "createdAt": 0
    }));
}

#[test]
fn history_response_roundtrips_entries_and_empty_list() {
    assert_roundtrip::<WorkflowHistoryResponse>(json!({
        "taskId": "wf-1", "currentGraphVersion": 4,
        "versions": [{
            "graphVersion": 4, "previousVersion": 3, "actor": "local-user",
            "reason": "applySpec", "opsCount": 2, "nodeCount": 3,
            "createdAt": 1_700_000_060_000i64, "hasSnapshot": true
        }]
    }));
    assert_roundtrip::<WorkflowHistoryResponse>(json!({
        "taskId": "wf-1", "currentGraphVersion": 1, "versions": []
    }));
}
