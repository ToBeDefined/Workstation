use super::*;
use serde_json::Value;
use serde_json::json;
use workstation_domain::WorkflowNodeSpec;

fn sample_node(id: &str) -> WorkflowNodeSpec {
    WorkflowNodeSpec {
        id: id.into(),
        title: "Build".into(),
        kind: "command".into(),
        goal: Some("compile crate".into()),
        cwd: Some("/workspace".into()),
        driver_kind: Some("omp-rpc".into()),
        isolation_mode: Some("worktree".into()),
        verify_commands: vec!["cargo test".into()],
        command: Some("cargo build".into()),
        mobile: None,
        depends_on: vec!["init".into()],
        optional: None,
        timeout_sec: Some(120),
        autonomy_profile: Some("balanced".into()),
        protected_paths: vec!["Cargo.lock".into()],
        locked: None,
        origin: Some("user".into()),
        notes: Some("note".into()),
        auto_retry: Some(2),
        on_failure: Some("gate".into()),
    }
}

#[test]
fn apply_graph_request_supports_id_alias_and_default_start_true() {
    let raw = json!({
        "id": "task-42",
        "spec": {
            "nodes": [
                { "id": "n1", "title": "Step 1", "kind": "command", "command": "echo ok" }
            ]
        }
    });
    let req: ApplyGraphRequest = serde_json::from_value(raw).unwrap();
    assert_eq!(req.task_id, "task-42");
    assert!(req.start);
    assert!(!req.reset_changed_done);
    assert!(!req.force_locked);
    assert!(!req.detach_removed);
    assert!(req.reset_done_node_ids.is_empty());
    assert!(req.cancel_node_ids.is_empty());
    assert_eq!(req.expected_graph_version, None);

    let serialized = serde_json::to_value(&req).unwrap();
    assert_eq!(serialized["taskId"], json!("task-42"));
    assert_eq!(serialized["start"], json!(true));

    let with_task_id: ApplyGraphRequest = serde_json::from_value(json!({
        "taskId": "task-99",
        "spec": { "nodes": [] },
        "start": false,
        "forceLocked": true,
        "expectedGraphVersion": 3
    }))
    .unwrap();
    assert_eq!(with_task_id.task_id, "task-99");
    assert!(!with_task_id.start);
    assert!(with_task_id.force_locked);
    assert_eq!(with_task_id.expected_graph_version, Some(3));
}

#[test]
fn workflow_mutate_request_supports_id_alias_and_defaults() {
    let req: WorkflowMutateRequest = serde_json::from_value(json!({
        "id": "task-7",
        "expectedGraphVersion": 2,
        "idempotencyKey": "idem-1"
    }))
    .unwrap();
    assert_eq!(req.task_id, "task-7");
    assert!(req.ops.is_empty());
    assert_eq!(req.expected_graph_version, Some(2));
    assert_eq!(req.idempotency_key.as_deref(), Some("idem-1"));

    let serialized = serde_json::to_value(&req).unwrap();
    assert_eq!(serialized["taskId"], json!("task-7"));
    assert_eq!(serialized["expectedGraphVersion"], json!(2));
    assert_eq!(serialized["idempotencyKey"], json!("idem-1"));
}

#[test]
fn template_list_query_defaults_limit_to_fifty() {
    let query: TemplateListQuery = serde_json::from_value(json!({})).unwrap();
    assert_eq!(query.category, None);
    assert_eq!(query.query, None);
    assert!(!query.include_archived);
    assert_eq!(query.limit, 50);
    assert_eq!(query.offset, 0);
}

#[test]
fn build_node_view_dto_maps_spec_and_runtime_with_bool_defaults() {
    let mut node = sample_node("build");
    let rt = NodeViewRuntime {
        status: "running".into(),
        child_task_id: Some("child-1".into()),
        child_status: Some("waiting_gate".into()),
        child_open_gates: 2,
        blocked_by_child_gate: true,
        attempt: 3,
        summary: "running tests".into(),
        updated_at: 1_700_000_000,
    };
    let dto = build_node_view_dto(&node, "Command", rt);
    assert_eq!(dto.node_id, "build");
    assert_eq!(dto.id, "build");
    assert_eq!(dto.title, "Build");
    assert_eq!(dto.kind, "command");
    assert_eq!(dto.kind_label, "Command");
    assert_eq!(dto.status, "running");
    assert_eq!(dto.child_task_id.as_deref(), Some("child-1"));
    assert_eq!(dto.child_status.as_deref(), Some("waiting_gate"));
    assert_eq!(dto.child_open_gates, 2);
    assert!(dto.blocked_by_child_gate);
    assert_eq!(dto.attempt, 3);
    assert_eq!(dto.summary, "running tests");
    assert_eq!(dto.updated_at, 1_700_000_000);
    assert_eq!(dto.depends_on, vec!["init"]);
    assert!(!dto.optional);
    assert!(!dto.locked);
    assert_eq!(dto.timeout_sec, Some(120));
    assert_eq!(dto.auto_retry, Some(2));
    assert_eq!(dto.on_failure.as_deref(), Some("gate"));

    node.optional = Some(true);
    node.locked = Some(true);
    let dto2 = build_node_view_dto(
        &node,
        "Command",
        NodeViewRuntime {
            status: "done".into(),
            child_task_id: None,
            child_status: None,
            child_open_gates: 0,
            blocked_by_child_gate: false,
            attempt: 1,
            summary: String::new(),
            updated_at: 10,
        },
    );
    assert!(dto2.optional);
    assert!(dto2.locked);
}

#[test]
fn template_input_resolved_id_trims_and_falls_back_past_whitespace_id() {
    let fallback = TemplateInput {
        id: Some("   ".into()),
        template_id: Some(" tpl-1 ".into()),
        ..Default::default()
    };
    assert_eq!(fallback.resolved_id().as_deref(), Some("tpl-1"));

    let primary = TemplateInput {
        id: Some("  id-primary  ".into()),
        template_id: Some("tpl-secondary".into()),
        ..Default::default()
    };
    assert_eq!(primary.resolved_id().as_deref(), Some("id-primary"));

    let both_blank = TemplateInput {
        id: Some(" \t\n ".into()),
        template_id: Some("   ".into()),
        ..Default::default()
    };
    assert_eq!(both_blank.resolved_id(), None);

    let none = TemplateInput::default();
    assert_eq!(none.resolved_id(), None);
}

#[test]
fn promoted_records_round_trip_reject_missing_required_and_preserve_nulls() {
    let diff: DiffFileEntry = serde_json::from_value(json!({
        "path": "src/new.rs",
        "oldPath": null,
        "status": "added",
        "oldContent": "",
        "newContent": "fn main() {}",
        "additions": 1,
        "deletions": 0
    }))
    .unwrap();
    assert_eq!(diff.old_path, None);
    assert!(!diff.staged);
    assert!(!diff.unstaged);
    let diff_rt: DiffFileEntry =
        serde_json::from_value(serde_json::to_value(&diff).unwrap()).unwrap();
    assert_eq!(diff_rt, diff);

    // Missing required field must be rejected instead of silently defaulted
    let missing_path = serde_json::from_value::<DiffFileEntry>(json!({
        "oldPath": null,
        "status": "modified",
        "oldContent": "",
        "newContent": "",
        "additions": 0,
        "deletions": 0
    }));
    assert!(missing_path.is_err());

    // Unexpected null on required String field must be rejected
    let null_path = serde_json::from_value::<DiffFileEntry>(json!({
        "path": null,
        "oldPath": null,
        "status": "modified",
        "oldContent": "",
        "newContent": "",
        "additions": 0,
        "deletions": 0
    }));
    assert!(null_path.is_err());

    let ver: VerificationRecord = serde_json::from_value(json!({
        "id": "ver_1",
        "taskId": "task_1",
        "runId": null,
        "attempt": 2,
        "status": "passed",
        "commands": ["cargo test"],
        "treeHash": "abc123",
        "baselineTreeHash": "def456",
        "protectedViolations": [],
        "logDigest": { "summary": "ok" },
        "logArtifactId": null,
        "createdAt": 1700000000
    }))
    .unwrap();
    assert_eq!(ver.run_id, None);
    assert_eq!(ver.log_artifact_id, None);
    assert_eq!(ver.baseline_tree_hash, "def456");
    assert!(
        serde_json::from_value::<VerificationRecord>(json!({
            "id": "ver_1",
            "attempt": 1,
            "status": "passed"
        }))
        .is_err()
    );

    let gate: GateRecord = serde_json::from_value(json!({
        "id": "gate_1",
        "taskId": null,
        "kind": "permission",
        "status": "open",
        "title": "Approve",
        "summary": "Run command",
        "riskClass": "medium",
        "actionDigest": "sha256:abc",
        "choices": [{ "id": "allow", "label": "Allow" }],
        "recommended": null,
        "revision": 1,
        "choice": null,
        "createdAt": 100,
        "resolvedAt": null
    }))
    .unwrap();
    assert_eq!(gate.task_id, None);
    assert_eq!(gate.resolved_at, None);
    assert_eq!(gate.is_secret, None);

    let slot: PoolSlot = serde_json::from_value(json!({
        "id": "slot_1",
        "rootPath": "/tmp/ws",
        "label": "slot-a",
        "state": "idle",
        "holderTaskId": null,
        "leaseExpiresAt": null,
        "projectMode": "git"
    }))
    .unwrap();
    assert_eq!(slot.holder_task_id, None);
    assert_eq!(slot.lease_expires_at, None);

    let lease: DeviceLease = serde_json::from_value(json!({
        "deviceId": "dev_1",
        "platform": "ios",
        "name": "iPhone 16",
        "state": "free",
        "holderTaskId": null,
        "leaseExpiresAt": null
    }))
    .unwrap();
    assert_eq!(lease.lease_expires_at, None);

    let rule = PolicyRuleRecord {
        program: "cargo".into(),
        prefix_tokens: vec!["test".into(), "--workspace".into()],
        ..Default::default()
    };
    assert_eq!(rule.command_prefix_display(), "cargo test --workspace");
    let bare_rule = PolicyRuleRecord {
        program: "git".into(),
        ..Default::default()
    };
    assert_eq!(bare_rule.command_prefix_display(), "git");

    // NodeViewDto rejects null on required fields and preserves Option<String> childStatus
    assert!(
        serde_json::from_value::<NodeViewDto>(json!({
            "nodeId": "n1",
            "title": null,
            "childStatus": null
        }))
        .is_err()
    );
    let node = build_node_view_dto(
        &sample_node("n1"),
        "Command",
        NodeViewRuntime {
            status: "pending".into(),
            child_task_id: None,
            child_status: None,
            child_open_gates: 0,
            blocked_by_child_gate: false,
            attempt: 0,
            summary: String::new(),
            updated_at: 42,
        },
    );
    let node_val = serde_json::to_value(&node).unwrap();
    assert_eq!(node_val["childStatus"], Value::Null);
    let node_rt: NodeViewDto = serde_json::from_value(node_val).unwrap();
    assert_eq!(node_rt.child_status, None);
    assert_eq!(node_rt, node);

    let hyp = HypothesisRecord {
        id: "hyp_1".into(),
        task_id: "task_1".into(),
        statement: "Cache key collision".into(),
        status: "open".into(),
        evidence: "logs".into(),
        created_at: 100,
        updated_at: 200,
    };
    let hyp_rt: HypothesisRecord =
        serde_json::from_value(serde_json::to_value(&hyp).unwrap()).unwrap();
    assert_eq!(hyp_rt, hyp);
    assert_eq!(HypothesisRecord::default().id, "");

    let dec = DecisionRecord {
        id: "dec_1".into(),
        task_id: "task_1".into(),
        title: "Promote DTOs".into(),
        rationale: "Single wire contract".into(),
        created_at: 150,
    };
    let dec_rt: DecisionRecord =
        serde_json::from_value(serde_json::to_value(&dec).unwrap()).unwrap();
    assert_eq!(dec_rt, dec);
    assert_eq!(DecisionRecord::default().title, "");

    let wu = WorkUnitRecord {
        id: "wu_1".into(),
        task_id: "task_1".into(),
        title: "Update views".into(),
        status: "done".into(),
        updated_at: 300,
    };
    let wu_rt: WorkUnitRecord = serde_json::from_value(serde_json::to_value(&wu).unwrap()).unwrap();
    assert_eq!(wu_rt, wu);
    assert_eq!(WorkUnitRecord::default().status, "");

    let branch: RepoBranchInfo = serde_json::from_value(json!({
        "isGitRepo": true,
        "branch": "main",
        "detached": false,
        "defaultTargetBranch": "main",
        "dirtyCount": 0,
        "stagedCount": 0,
        "unstagedCount": 0,
        "ahead": 1,
        "behind": 0,
        "remoteName": "origin",
        "remoteUrl": null,
        "provider": "github",
        "repoSlug": "ToBeDefined/Workstation",
        "suggestedBranch": null
    }))
    .unwrap();
    assert_eq!(branch.remote_url, None);
    let branch_rt: RepoBranchInfo =
        serde_json::from_value(serde_json::to_value(&branch).unwrap()).unwrap();
    assert_eq!(branch_rt, branch);
    assert!(!RepoBranchInfo::default().is_git_repo);

    let graph = GetGraphResp {
        task_id: "task_1".into(),
        mode: "dag".into(),
        supported: true,
        graph_version: 2,
        max_parallel: 4,
        name: "Main".into(),
        nodes: vec![node],
        ..Default::default()
    };
    let graph_rt: GetGraphResp =
        serde_json::from_value(serde_json::to_value(&graph).unwrap()).unwrap();
    assert_eq!(graph_rt, graph);
    assert_eq!(GetGraphResp::default().max_parallel, 0);
    assert_eq!(NodeViewDto::default().node_id, "");
    assert_eq!(VerificationRecord::default().attempt, 0);
    assert_eq!(GateRecord::default().revision, 0);
    assert_eq!(PoolSlot::default().id, "");
    assert_eq!(DeviceLease::default().device_id, "");
    assert_eq!(DiffFileEntry::default().path, "");
}

#[test]
fn gate_choice_builders_and_rule_prefixes_serde_roundtrip() {
    let plain = GateChoice::new("allow_once", "批准一次");
    assert_eq!(plain.id, "allow_once");
    assert_eq!(plain.label, "批准一次");
    assert!(plain.rule_prefixes.is_empty());

    let plain_json = serde_json::to_value(&plain).unwrap();
    assert!(plain_json.get("rulePrefixes").is_none());

    let with_prefixes = GateChoice::new("allow_workspace", "当前工作区始终允许")
        .with_rule_prefixes(vec!["cargo test".into()]);
    let with_json = serde_json::to_value(&with_prefixes).unwrap();
    assert_eq!(with_json["rulePrefixes"], json!(["cargo test"]));

    let decoded: GateChoice = serde_json::from_value(with_json).unwrap();
    assert_eq!(decoded, with_prefixes);
}
