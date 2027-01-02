use super::*;
use serde::Serialize;
use serde_json::{Value, json};

fn assert_roundtrip<T>(value: &Value)
where
    T: serde::de::DeserializeOwned + Serialize,
{
    let decoded: T = serde_json::from_value(value.clone()).expect("sample must deserialize");
    let encoded = serde_json::to_value(decoded).expect("decoded must serialize");
    assert_eq!(&encoded, value);
}

fn sample_task() -> TaskRecord {
    TaskRecord {
        id: "t-1".into(),
        title: "Build feature".into(),
        objective: "Build feature".into(),
        status: "running".into(),
        mode: "autonomy".into(),
        driver_kind: "omp-rpc".into(),
        cwd: "/repo".into(),
        effective_cwd: "/repo/wt".into(),
        workspace_mode: "worktree".into(),
        isolation_mode: "worktree".into(),
        autonomy_profile: "A2".into(),
        verify_commands: vec!["cargo test".into()],
        protected_paths: vec![],
        budget_usd: Some(25.0),
        spent_usd: 1.5,
        attempt: 1,
        max_attempts: 3,
        thread_id: Some("th-1".into()),
        active_run_id: Some("run-1".into()),
        pool_slot_id: None,
        parent_task_id: None,
        last_seq: 42,
        created_at: 100,
        updated_at: 200,
        failure_sig: String::new(),
        repeat_fail_count: 0,
        archived_at: None,
        model: Some("test-model".into()),
        reasoning_effort: None,
        plan_mode: false,
        plan_phase: Some("execute".into()),
        worktree_repo_root: Some("/repo".into()),
        worktree_path: Some("/repo/wt".into()),
        pr_provider: None,
        pr_url: None,
        pr_number: None,
        pr_head_sha: None,
        ci_status: None,
        forked_from_task_id: None,
        forked_from_checkpoint_id: None,
    }
}

fn sample_gate() -> GateRecord {
    GateRecord {
        id: "g-1".into(),
        task_id: Some("t-1".into()),
        kind: "permission".into(),
        status: "open".into(),
        title: "Allow command".into(),
        summary: "Run cargo test".into(),
        risk_class: "low".into(),
        action_digest: "digest".into(),
        choices: vec![GateChoice::new("allow_once", "Allow")],
        recommended: Some("allow_once".into()),
        revision: 1,
        choice: None,
        created_at: 150,
        resolved_at: None,
        is_secret: None,
        prefill: None,
        multiline: Some(true),
    }
}

#[test]
fn task_list_params_match_lenient_rpc_extraction_and_archive_filter() {
    let p = TaskListParams::from_rpc_params(&json!({
        "limit": "bad", "status": 7, "cursorUpdatedAt": 123, "cursorId": "t-1",
        "archivedOnly": null, "archived": true
    }));
    assert_eq!(p.limit, 50);
    assert_eq!(p.status, None);
    assert_eq!(p.cursor_updated_at, Some(123));
    assert_eq!(p.cursor_id.as_deref(), Some("t-1"));
    assert_eq!(p.archive_filter, ArchiveFilter::ActiveOnly);

    let p2 = TaskListParams::from_rpc_params(&json!({
        "limit": 10, "archived": true
    }));
    assert_eq!(p2.limit, 10);
    assert_eq!(p2.archive_filter, ArchiveFilter::ArchivedOnly);

    let p3 = TaskListParams::from_rpc_params(&json!({ "includeArchived": true }));
    assert_eq!(p3.archive_filter, ArchiveFilter::IncludeAll);
}

#[test]
fn task_list_thread_and_search_dtos_roundtrip_exactly() {
    assert_roundtrip::<TaskListResponse>(&json!({
        "tasks": [sample_task()], "gates": [sample_gate()],
        "nextCursor": null, "seq": 42, "version": 42
    }));
    assert_roundtrip::<TaskListResponse>(&json!({
        "tasks": [sample_task()], "gates": [],
        "nextCursor": { "cursorUpdatedAt": 200, "cursorId": "t-1" },
        "seq": 42, "version": 42
    }));
    assert_roundtrip::<TaskSearchResponse>(&json!({
        "query": "build",
        "tasks": [{
            "taskId": "t-1", "title": "Build", "objective": "obj",
            "status": "running", "cwd": "/repo", "updatedAt": 200, "snippet": ""
        }],
        "events": []
    }));
    assert_roundtrip::<ThreadListResponse>(&json!({
        "threads": [{
            "id": "th-1", "threadId": "th-1", "taskId": "t-1",
            "driverKind": "omp-rpc", "status": "running", "title": "Build"
        }]
    }));
}

#[test]
fn mission_dto_roundtrips_nulls_and_nested_raw_json() {
    let task = sample_task();
    assert_eq!(
        serde_json::to_value(&task).unwrap()["planPhase"],
        json!("execute")
    );
    assert_roundtrip::<MissionResponse>(&json!({
        "task": task,
        "mode": "autonomy",
        "phaseText": "Executing",
        "isGitRepo": true,
        "checkpoints": [],
        "openGates": [sample_gate()],
        "childOpenGates": [],
        "hypotheses": [],
        "decisions": [],
        "workUnits": [],
        "verifications": [{ "id": "v1", "logDigest": { "summary": "ok" }, "verification": { "status": "passed" } }],
        "plan": [{ "id": "wu-1", "title": "Step", "status": "todo" }],
        "runs": [],
        "recentRuns": [],
        "activeRunId": null,
        "budget": {
            "budgetUsd": 25.0, "spentUsd": 1.5, "attempt": 1, "maxAttempts": 3,
            "totalTokens": 500, "costKnown": true, "contextUsed": null, "contextSize": null
        },
        "bindings": [{ "threadId": "th-1", "driverKind": "omp-rpc" }],
        "steerQueue": { "queuedCount": 0, "turnInFlight": true },
        "workflowNodes": [{ "nodeId": "n1", "status": "running" }],
        "mobileRuns": [],
        "ts": 999
    }));
}

#[test]
fn lifecycle_and_gate_dtos_roundtrip_exactly() {
    let task = serde_json::to_value(sample_task()).unwrap();
    let cp = json!({
        "id": "cp-1", "taskId": "t-1", "runId": "run-1", "attempt": 1,
        "treeOid": "oid", "treeHash": "hash", "refName": "refs/ws/1", "createdAt": 100
    });
    assert_roundtrip::<InterruptTurnResponse>(&json!({
        "ok": true, "task": task, "status": "paused"
    }));
    assert_roundtrip::<TaskStatusResponse>(&json!({
        "task": task, "status": "cancelled"
    }));
    assert_roundtrip::<ListCheckpointsResponse>(&json!({
        "taskId": "t-1", "isGitRepo": false, "checkpoints": [cp]
    }));
    assert_roundtrip::<RewindTaskResponse>(&json!({
        "ok": true, "taskId": "t-1", "checkpoint": cp, "treeHash": "hash",
        "removedFiles": ["a.rs"], "task": task
    }));
    assert_roundtrip::<ForkTaskResponse>(&json!({
        "ok": true, "task": task, "forkedFromTaskId": "t-1",
        "forkedFromCheckpointId": "cp-1", "worktreePath": "/repo/wt-2",
        "started": false, "estimatedTokens": 120
    }));
    assert_roundtrip::<ArchiveTaskResponse>(&json!({
        "ok": true, "taskId": "t-1", "archived": false, "archivedAt": null,
        "status": "running", "task": task, "worktreeCleanup": { "skipped": true }
    }));
    assert_roundtrip::<DeleteTaskResponse>(&json!({
        "ok": true, "taskId": "t-1", "deleted": true,
        "worktreeCleanup": { "removed": true, "reason": null }
    }));
    assert_roundtrip::<GateListResponse>(&json!({ "gates": [sample_gate()] }));
}

#[test]
fn prompt_submit_params_and_response_match_original_serde_behavior() {
    let sample = json!({
        "taskId": "t-1", "runId": null, "threadId": "th-1",
        "text": "hello", "mode": "steer",
        "attachments": [{ "type": "file", "path": "src/lib.rs", "name": "lib.rs" }]
    });
    assert_roundtrip::<PromptSubmitParams>(&sample);
    assert_roundtrip::<PromptSubmitParams>(&json!({
        "taskId": null, "runId": null, "threadId": null,
        "text": "hello", "mode": "auto", "attachments": []
    }));

    let minimal: PromptSubmitParams = serde_json::from_value(json!({ "text": "hi" })).unwrap();
    assert_eq!(minimal.mode, "auto");
    assert!(minimal.attachments.is_empty());
    assert_eq!(minimal.task_id, None);

    let missing_err = serde_json::from_value::<PromptSubmitParams>(json!({})).unwrap_err();
    assert_eq!(missing_err.to_string(), "missing field `text`");
    let null_text_err =
        serde_json::from_value::<PromptSubmitParams>(json!({ "text": null })).unwrap_err();
    assert!(null_text_err.to_string().contains("invalid type: null"));

    assert_roundtrip::<PromptSubmitResponse>(&json!({
        "localPromptId": "lp_1", "status": "accepted", "taskId": "t-1"
    }));
    assert_roundtrip::<PromptSubmitResponse>(&json!({
        "localPromptId": "lp_2", "status": "forwarded", "taskId": "t-1", "forwardedCount": 2
    }));
}

#[test]
fn context_overview_and_switch_dtos_roundtrip_exactly() {
    assert_roundtrip::<OverviewPushPayload>(&json!({ "reason": "gate_resolved", "gateId": "g-1" }));
    assert_roundtrip::<OverviewPushPayload>(&json!({ "reason": "pool_changed" }));
    assert_roundtrip::<ContextPreviewResponse>(&json!({
        "threadId": "th-1", "taskId": "t-1", "fromDriver": "omp-rpc", "targetDriverKind": "acp-v1",
        "estimatedTokens": 100, "estimated_tokens": 100, "omittedCount": 2, "omitted_count": 2,
        "summaryMarkdown": "# Summary", "capsule": { "messages": [], "freeform": { "k": 1 } }
    }));
    assert_roundtrip::<ContextInstructionsResponse>(&json!({
        "taskId": "t-1", "effectiveCwd": "/repo",
        "files": [{
            "relativePath": "AGENTS.md", "kind": "instructions", "sizeBytes": 120,
            "truncated": false, "preview": "rules"
        }],
        "mcpServers": [
            {
                "id": "m1", "name": "srv", "transport": "stdio", "enabled": true,
                "workspaceRoot": "/repo", "target": "cmd", "secretCount": 0, "source": "registry"
            },
            {
                "id": "m2", "name": "srv2", "transport": "acp", "enabled": true,
                "target": "cmd2", "secretCount": 1, "source": "session"
            }
        ]
    }));
    assert_roundtrip::<ContextCommandsResponse>(&json!({
        "taskId": "t-1", "effectiveCwd": "/repo", "driverKind": "omp-rpc",
        "commands": [
            { "name": "review", "command": "/review", "description": "Review", "source": "workspace", "relativePath": ".claude/commands/review.md", "template": "tpl" },
            { "name": "test", "command": "/test", "description": "Test", "source": "builtin" }
        ]
    }));
    assert_roundtrip::<SwitchDriverResponse>(&json!({
        "ok": true, "taskId": "t-1", "targetDriverKind": "omp-rpc",
        "driverKind": "omp-rpc", "mode": "autonomy", "estimatedTokens": 640
    }));
}
