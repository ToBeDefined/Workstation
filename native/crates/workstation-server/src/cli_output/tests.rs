use super::*;

#[test]
fn bridge_unavailable_formats_human_and_json_with_hints() {
    let sock = Path::new("/tmp/missing-ws.sock");
    let rpc_err = RpcError::new(
        "BRIDGE_UNAVAILABLE",
        "connect /tmp/missing-ws.sock failed: No such file or directory",
    );
    let err = CliError::bridge_unavailable(sock, &rpc_err);
    assert_eq!(err.exit_code, EXIT_CONNECT);

    let human = format_error(&err, false);
    assert!(human.contains("BRIDGE_UNAVAILABLE"));
    assert!(human.contains("/tmp/missing-ws.sock"));
    assert!(human.contains("make install-local"));
    assert!(human.contains("bash scripts/run-demo.sh"));
    assert!(human.contains("--socket <path>"));

    let json_str = format_error(&err, true);
    let parsed: Value = serde_json::from_str(&json_str).unwrap();
    assert_eq!(parsed["ok"], false);
    assert_eq!(parsed["code"], "BRIDGE_UNAVAILABLE");
    assert!(
        parsed["message"]
            .as_str()
            .unwrap()
            .contains("/tmp/missing-ws.sock")
    );
    assert!(
        parsed["hint"]
            .as_str()
            .unwrap()
            .contains("make install-local")
    );
}

#[test]
fn format_success_handles_human_and_json_modes() {
    let payload = json!({
        "ok": true,
        "branch": "feat/cli",
        "shortSha": "abc1234",
        "committedFiles": 2,
        "message": "Add CLI commands"
    });
    let human = format_success("repo.commit", &payload, false);
    assert!(human.contains("abc1234"));
    assert!(human.contains("feat/cli"));
    assert!(human.contains("2 file(s)"));

    let json_out = format_success("repo.commit", &payload, true);
    let parsed: Value = serde_json::from_str(&json_out).unwrap();
    assert_eq!(parsed["shortSha"], "abc1234");
}

#[test]
fn format_error_includes_reason_code_when_present() {
    let rpc_err = RpcError::new("INVALID_INPUT", "taskId required").with_reason("missing_id");
    let err = CliError::rpc(&rpc_err);
    assert_eq!(err.exit_code, EXIT_RPC);

    let human = format_error(&err, false);
    assert!(human.contains("INVALID_INPUT"));
    assert!(human.contains("missing_id"));

    let parsed: Value = serde_json::from_str(&format_error(&err, true)).unwrap();
    assert_eq!(parsed["ok"], false);
    assert_eq!(parsed["code"], "INVALID_INPUT");
    assert_eq!(parsed["reasonCode"], "missing_id");
    assert!(parsed["hint"].is_string());
}

#[test]
fn cli_error_validation_and_rpc_hints_cover_known_codes() {
    let val_err = CliError::validation("MISSING_ARG", "task id required", "Pass --task <id>");
    assert_eq!(val_err.exit_code, EXIT_USAGE);
    assert!(format_error(&val_err, false).contains("Pass --task <id>"));

    let sock = Path::new("/tmp/ws.sock");
    let empty_code_err = RpcError::new("", "connection refused");
    let bridge_err = CliError::bridge_unavailable(sock, &empty_code_err);
    assert_eq!(bridge_err.code, "BRIDGE_UNAVAILABLE");
    assert!(bridge_err.message.contains("/tmp/ws.sock"));

    for (code, expected_hint) in [
        ("NOT_FOUND", "workstation list"),
        ("FORBIDDEN", "permissions"),
        ("INVALID_PARAMS", "--help"),
        ("TIMEOUT", "did not respond"),
        ("BRIDGE_EXIT", "connection to workstation-server closed"),
        ("", "workstation doctor"),
    ] {
        let err = CliError::rpc(&RpcError::new(code, "boom"));
        assert_eq!(err.exit_code, EXIT_RPC);
        assert!(
            err.hint.contains(expected_hint),
            "code={code} hint={}",
            err.hint
        );
    }
}

#[test]
fn format_success_covers_core_and_lifecycle_methods() {
    let doctor = format_success(
        "doctor",
        &json!({
            "ok": false,
            "checks": [
                {"name": "db", "status": "ok", "detail": "ready"},
                {"id": "git", "ok": false},
                {"check": "other"}
            ]
        }),
        false,
    );
    assert!(doctor.contains("ISSUES DETECTED"));
    assert!(doctor.contains("[ok] db: ready"));
    assert!(doctor.contains("[fail] git"));
    assert!(doctor.contains("[unknown] other"));

    let overview = format_success(
        "workstation.overview",
        &json!({
            "missions": [
                {"task": {"id": "t1", "status": "running", "title": "Fix bug"}},
                {"id": "t2", "status": "idle"}
            ],
            "openGates": [{"id": "g1"}]
        }),
        false,
    );
    assert!(overview.contains("2 task(s), 1 open gate(s)"));
    assert!(overview.contains("Fix bug"));

    assert_eq!(
        format_success("task.list", &json!({"tasks": []}), false),
        "No tasks found."
    );
    let task_list = format_success(
        "task.list",
        &json!({"tasks": [{"id": "t1", "status": "done", "goal": "Ship it"}, {"id": "t2", "status": "idle"}]}),
        false,
    );
    assert!(task_list.contains("Tasks (2):"));

    let mission = format_success(
        "workstation.mission",
        &json!({"task": {"id": "t1", "status": "running", "mode": "workflow", "title": "Build", "effectiveCwd": "/tmp"}, "gates": [{"id": "g1"}]}),
        false,
    );
    assert!(mission.contains("Task: t1"));
    assert!(mission.contains("Gates: 1"));

    let launch = format_success(
        "workstation.launch",
        &json!({"taskId": "t9", "mode": "autonomy", "status": "running"}),
        false,
    );
    assert!(launch.contains("Launched task t9"));

    for (method, verb) in [
        ("task.pause", "Paused"),
        ("task.resume", "Resumed"),
        ("task.retry", "Retrying"),
        ("task.cancel", "Cancelled"),
        ("turn.interrupt", "Interrupted"),
    ] {
        let out = format_success(method, &json!({"taskId": "t1", "status": "ok"}), false);
        assert!(out.starts_with(verb), "method={method} out={out}");
    }

    assert!(
        format_success(
            "task.archive",
            &json!({"taskId": "t1", "archived": true}),
            false
        )
        .contains("Archived task t1")
    );
    assert!(
        format_success(
            "task.archive",
            &json!({"taskId": "t1", "archived": false}),
            false
        )
        .contains("Restored task t1")
    );
    assert_eq!(
        format_success("task.delete", &json!({"taskId": "t1"}), false),
        "Deleted task t1"
    );

    let verify_ok = format_success("verify.run", &json!({"status": "passed"}), false);
    assert_eq!(verify_ok, "Verification: passed");
    let verify_fail = format_success(
        "verify.run",
        &json!({"status": "failed", "summary": "lint", "protectedViolations": ["a"]}),
        false,
    );
    assert!(verify_fail.contains("Protected path violations: 1"));

    assert!(
        format_success(
            "prompt.submit",
            &json!({"taskId": "t1", "delivery": "queued"}),
            false
        )
        .contains("queued")
    );
}

#[test]
fn format_success_covers_gates_repo_pool_device_and_workflow() {
    assert_eq!(
        format_success("gate.list", &json!({"gates": []}), false),
        "No approval gates found."
    );
    let gates = format_success(
        "gate.list",
        &json!({"gates": [{"id": "g1", "status": "open", "taskId": "t1", "title": "Approve"}]}),
        false,
    );
    assert!(gates.contains("Gates (1):"));
    assert!(
        format_success(
            "gate.resolve",
            &json!({"gate": {"id": "g1", "resolvedChoice": "approve"}}),
            false
        )
        .contains("Resolved gate g1 (choice: approve)")
    );

    assert_eq!(
        format_success("repo.diff", &json!({"files": [], "patch": ""}), false),
        "Working tree clean."
    );
    let diff = format_success(
        "repo.diff",
        &json!({"files": [{"path": "a.rs", "status": "M"}], "patch": "@@ -1 +1 @@"}),
        false,
    );
    assert!(diff.contains("Changed files (1):"));
    assert!(diff.contains("@@ -1 +1 @@"));

    assert_eq!(
        format_success("repo.stage", &json!({"path": "a.rs"}), false),
        "Staged a.rs"
    );
    assert_eq!(
        format_success("repo.unstage", &json!({}), false),
        "Unstaged changes."
    );
    assert_eq!(
        format_success("repo.discard", &json!({"path": "b.rs"}), false),
        "Discarded b.rs"
    );

    assert_eq!(
        format_success(
            "repo.push",
            &json!({"remote": "origin", "branch": "main"}),
            false
        ),
        "Pushed main to origin"
    );
    assert!(
        format_success(
            "repo.push",
            &json!({"remote": "origin", "branch": "feat", "upstream": "origin/feat"}),
            false
        )
        .contains("upstream: origin/feat")
    );

    assert!(
        format_success(
            "github.createDraftPr",
            &json!({"number": 42, "title": "Feat", "url": "https://example/42"}),
            false
        )
        .contains("#42: Feat")
    );
    assert!(
        format_success(
            "github.createDraftPr",
            &json!({"number": 43, "url": "https://example/43"}),
            false
        )
        .contains("#43: https://example/43")
    );
    assert!(
        format_success(
            "github.createDraftPr",
            &json!({"title": "Draft", "url": "https://example/new"}),
            false
        )
        .contains("Draft (https://example/new)")
    );
    assert!(
        format_success(
            "github.createDraftPr",
            &json!({"url": "https://example/new"}),
            false
        )
        .contains("Created draft PR: https://example/new")
    );

    assert_eq!(
        format_success("pool.list", &json!({"slots": []}), false),
        "No workspace pool slots configured."
    );
    assert!(
        format_success(
            "pool.list",
            &json!({"slots": [{"path": "/ws/1", "status": "idle"}]}),
            false
        )
        .contains("Workspace pool (1):")
    );
    assert_eq!(
        format_success("pool.import", &json!({"count": 3}), false),
        "Imported 3 workspace pool slot(s)."
    );

    assert_eq!(
        format_success("device.list", &json!({"devices": []}), false),
        "No devices found."
    );
    assert!(
        format_success(
            "device.list",
            &json!({"devices": [{"id": "d1", "name": "iPhone", "state": "booted"}]}),
            false
        )
        .contains("Devices (1):")
    );

    assert_eq!(
        format_success("workflow.listTemplates", &json!({"templates": []}), false),
        "No workflow templates found."
    );
    assert!(
        format_success(
            "workflow.listTemplates",
            &json!({"templates": [{"id": "tpl-1", "name": "iOS"}]}),
            false
        )
        .contains("Workflow templates (1):")
    );
    assert!(
            format_success(
                "workflow.getGraph",
                &json!({"graphVersion": 2, "nodes": [{"id": "n1", "status": "done", "title": "Build"}]}),
                false
            )
            .contains("Workflow graph v2 (1 node(s)):")
        );
    assert!(
        format_success(
            "workflow.validate",
            &json!({"ok": false, "errors": ["bad"], "warnings": []}),
            false
        )
        .contains("FAILED (1 error(s), 0 warning(s))")
    );
    assert!(format_success("workflow.other", &json!({"ok": true}), false).contains("\"ok\": true"));
    assert!(format_success("unknown.method", &json!({"x": 1}), false).contains("\"x\": 1"));
    assert_eq!(truncate("line1\nline2", 5), "line1...");
}
