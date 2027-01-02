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

fn sample_pool_slot() -> Value {
    json!({
        "id": "s-1", "rootPath": "/repo", "label": "main", "state": "leased",
        "holderTaskId": "t-1", "leaseExpiresAt": null, "projectMode": "worktree"
    })
}

fn sample_device() -> Value {
    json!({
        "deviceId": "dev-1", "platform": "ios", "name": "iPhone", "state": "available",
        "holderTaskId": null, "leaseExpiresAt": null
    })
}

fn sample_policy_rule() -> Value {
    json!({
        "id": "r-1", "scope": "global", "workspaceRoot": "", "program": "git",
        "prefixTokens": ["status"], "maxRiskClass": "medium", "createdAt": 10, "createdBy": "user"
    })
}

fn sample_mcp_view() -> Value {
    json!({
        "id": "m-1", "name": "srv", "transport": "stdio", "enabled": true,
        "args": ["--flag"], "env": {}, "headers": {"X": "1"}, "hasSecrets": true,
        "secretCount": 1, "createdAt": 1, "updatedAt": 2
    })
}

#[test]
fn health_and_schema_bundle_roundtrip_optional_paths_and_raw_db() {
    assert_roundtrip::<SystemHealthResponse>(&json!({
        "ok": true, "engine": "rust-workstation-server", "version": "1.0.0", "pid": 42,
        "protocolVersion": 1, "uptimeMs": 100, "connectedClients": 3, "db": {}
    }));
    assert_roundtrip::<SystemHealthResponse>(&json!({
        "ok": true, "engine": "rust-workstation-server", "version": "1.0.0", "pid": 42,
        "protocolVersion": 1, "uptimeMs": 100, "connectedClients": 3,
        "db": {"eventsMaxSeq": 1, "maxTaskEventSeq": 2, "openGates": 0, "activeTasks": 1, "dbFileBytes": 4096},
        "socketPath": "/tmp/ws.sock", "home": "/tmp/home"
    }));
    assert_roundtrip::<RpcSchemaBundle>(&json!({
        "taskRecord": {"type": "object", "properties": {"id": {"type": "string"}}},
        "extra": null
    }));
}

#[test]
fn launch_variants_roundtrip_exact_shapes() {
    assert_roundtrip::<SystemLaunchResponse>(&json!({
        "taskId": "t-1", "mode": "autonomy", "status": "running", "reused": true,
        "started": true, "threadId": null, "verifyCommands": ["cargo test"], "graphVersion": 0
    }));
    assert_roundtrip::<SystemLaunchResponse>(&json!({
        "taskId": "t-2", "mode": "workflow", "status": "queued", "reused": false,
        "started": false, "threadId": "th-1", "verifyCommands": [], "graphVersion": 1,
        "sourceTemplateId": null, "sourceTemplateVersion": null, "preflight": null
    }));
    assert_roundtrip::<SystemLaunchResponse>(&json!({
        "taskId": "t-3", "mode": "workflow", "status": "running", "reused": false,
        "started": true, "threadId": "th-2", "verifyCommands": [], "graphVersion": 1,
        "sourceTemplateId": "tpl-1", "sourceTemplateVersion": 3,
        "preflight": {"valid": true, "issues": []}
    }));
}

#[test]
fn overview_roundtrips_both_attention_kinds_and_null_optionals() {
    assert_roundtrip::<SystemOverviewResponse>(&json!({
        "attention": {
            "total": 2,
            "items": [
                {
                    "id": "att_g1", "kind": "gate", "severity": "high", "title": "Approve",
                    "summary": "sum", "gateId": "g1", "taskId": null, "actionDigest": "dg",
                    "revision": 1, "choices": [{"id": "yes", "label": "Yes"}], "riskClass": "high",
                    "createdAt": 123
                },
                {
                    "id": "att_task_t1", "kind": "stagnation", "severity": "high",
                    "title": "停滞", "summary": "当前状态", "taskId": "t1"
                }
            ]
        },
        "missions": [{
            "id": "t1", "taskId": "t1", "title": "Title", "objective": "Obj", "status": "running",
            "mode": "autonomy", "driverKind": "omp-rpc", "model": null, "reasoningEffort": "low",
            "autonomyProfile": "A2", "spentUsd": 0.0, "costKnown": false, "attempt": 1,
            "maxAttempts": 3, "updatedAt": 20, "createdAt": 10, "archivedAt": null,
            "prProvider": null, "prUrl": "https://pr", "prNumber": null, "prHeadSha": null,
            "ciStatus": null, "cwd": "/r", "effectiveCwd": "/r", "poolSlotId": null,
            "threadId": null, "planMode": false, "planPhase": null, "phaseText": "运行中"
        }],
        "openGates": [],
        "stats": {"activeTasks": 1, "openGates": 0, "doneTasks": 0, "failedTasks": 0, "attentionCount": 0},
        "ts": 999
    }));
}

#[test]
fn resources_and_pool_and_device_dtos_roundtrip() {
    assert_roundtrip::<SystemResourcesResponse>(&json!({
        "poolSlots": [sample_pool_slot()],
        "devices": [sample_device()],
        "worktrees": [{
            "path": "/wt/1", "repoRoot": null, "taskId": null, "taskTitle": null,
            "taskStatus": null, "orphan": true, "exists": true, "dirtyCount": 1,
            "untrackedCount": 0, "aheadOfRepoHead": 0, "clean": false, "branch": null,
            "detached": false
        }],
        "summary": {
            "poolTotal": 1, "poolLeased": 1, "devicesTotal": 1, "worktreesTotal": 1,
            "worktreesDirty": 1, "worktreesOrphan": 1
        }
    }));
    assert_roundtrip::<PoolSlotsResponse>(&json!({ "slots": [sample_pool_slot()] }));
    assert_roundtrip::<DeviceListResponse>(&json!({ "devices": [sample_device()] }));
    assert_roundtrip::<DeviceLease>(&sample_device());
}

#[test]
fn worktree_verify_policy_driver_doctor_and_token_dtos_roundtrip() {
    assert_roundtrip::<WorktreeRemoveResponse>(&json!({
        "ok": true, "taskId": "t-1", "cleanup": {"skipped": true, "reason": "no_worktree"}
    }));
    assert_roundtrip::<WorktreeRemoveResponse>(&json!({
        "ok": true, "path": "/wt/1", "repoRoot": "/r", "removed": true, "pruned": true,
        "alreadyMissing": false
    }));
    assert_roundtrip::<WorktreePruneResponse>(&json!({
        "ok": true, "prunedRepos": ["/r"], "clearedTasks": []
    }));
    assert_roundtrip::<VerifyRunResponse>(&json!({
        "status": "passed", "summary": "ok", "treeHash": "abc", "signatureHash": "sig",
        "protectedViolations": []
    }));
    assert_roundtrip::<AnalyzeCommandResponse>(&json!({
        "allowedWithoutGate": false, "riskClass": "high", "reason": "why",
        "actionDigest": "dg", "matchedRule": true
    }));
    assert_roundtrip::<PolicyRuleListResponse>(&json!({ "rules": [sample_policy_rule()] }));
    assert_roundtrip::<PolicyRuleResponse>(&json!({ "rule": sample_policy_rule() }));
    assert_roundtrip::<DriverListResponse>(&json!({
        "drivers": [
            {
                "kind": "omp-rpc", "id": "omp-rpc", "label": "OMP", "available": true,
                "capabilities": ["streaming"], "supportsCustomCommand": true, "binaryPath": "/bin/omp"
            },
            {
                "kind": "acp-v1", "id": "acp", "label": "ACP", "available": false,
                "capabilities": [], "supportsCustomCommand": true
            }
        ]
    }));
    assert_roundtrip::<DoctorResponse>(&json!({
        "ok": true,
        "checks": [
            {"name": "sqlite_wal", "ok": true},
            {"name": "omp_binary", "ok": true, "path": "/bin/omp"}
        ]
    }));
    assert_roundtrip::<CreateTokenResponse>(&json!({
        "token": "workstation_x", "tokenType": "Bearer", "principalId": "p", "scopes": ["a"],
        "expiresAt": null
    }));
    assert_roundtrip::<CreateTokenResponse>(&json!({
        "token": "workstation_y", "tokenType": "DPoP", "principalId": "p", "scopes": [],
        "expiresAt": 12345
    }));
}

#[test]
fn mcp_dtos_roundtrip_and_upsert_input_matches_defaults_and_struct_name() {
    assert_roundtrip::<McpListResponse>(&json!({ "servers": [sample_mcp_view()] }));
    assert_roundtrip::<McpUpsertResponse>(&json!({
        "server": sample_mcp_view(), "servers": [sample_mcp_view()]
    }));
    assert_roundtrip::<McpDeleteResponse>(&json!({
        "ok": true, "deleted": true, "id": "m-1", "name": "srv"
    }));

    let input: McpServerUpsertInput =
        serde_json::from_value(json!({"name": "srv", "transport": "stdio"})).unwrap();
    assert!(input.enabled);
    assert_eq!(input.args, Vec::<String>::new());

    let err = serde_json::from_value::<McpServerUpsertInput>(json!(null)).unwrap_err();
    assert!(err.to_string().contains("struct McpServerUpsertInput"));
}

#[test]
fn lenient_param_extraction_preserves_non_strict_field_handling() {
    let rm = WorktreeRemoveInput::from_rpc_params(&json!({
        "taskId": 123, "id": "t-id", "path": " /wt ", "worktreePath": "/other",
        "force": "yes", "repoRoot": "  "
    }));
    assert_eq!(rm.task_id, None);
    assert_eq!(rm.path.as_deref(), Some(" /wt "));
    assert!(!rm.force);
    assert_eq!(rm.repo_root, None);

    let rm_null_key = WorktreeRemoveInput::from_rpc_params(&json!({
        "taskId": null, "id": "fallback"
    }));
    assert_eq!(rm_null_key.task_id, None);

    let pr = WorktreePruneInput::from_rpc_params(&json!({"repoRoot": 42}));
    assert_eq!(pr.repo_root, None);

    let rule = AddPolicyRuleInput::from_rpc_params(&json!({
        "workspaceRoot": " /ws ", "scope": 7, "maxRiskClass": null,
        "commandPrefix": " git status ", "program": "git", "prefixTokens": ["a", 1, "b"]
    }));
    assert_eq!(rule.workspace_root.as_deref(), Some("/ws"));
    assert_eq!(rule.scope, None);
    assert_eq!(rule.max_risk_class, None);
    assert_eq!(rule.command_prefix.as_deref(), Some(" git status "));
    assert_eq!(rule.prefix_tokens, vec!["a", "b"]);

    let mcp_list = McpListInput::from_rpc_params(&json!({
        "workspaceRoot": "  ", "enabledOnly": "true"
    }));
    assert_eq!(mcp_list.workspace_root, None);
    assert!(!mcp_list.enabled_only);

    let mcp_del = McpDeleteInput::from_rpc_params(&json!({"id": null, "serverId": "s-1"}));
    assert!(mcp_del.is_none());
    let mcp_del_ok = McpDeleteInput::from_rpc_params(&json!({"serverId": " s-1 "})).unwrap();
    assert_eq!(mcp_del_ok.target, "s-1");

    let step = StepUpInput::from_rpc_params(&json!({"totpCode": 12345, "jwk": null}));
    assert_eq!(step.totp_code, "");
    let jwk = step.jwk.unwrap();
    assert_eq!(jwk.crv, None);
    assert_eq!(jwk.x, None);

    let jwk_obj = JwkParams::from_rpc_value(&json!({"crv": "Ed25519", "x": "abc", "kty": "OKP"}));
    assert_eq!(jwk_obj.crv.as_deref(), Some("Ed25519"));
    assert_eq!(jwk_obj.x.as_deref(), Some("abc"));
    let thumb_json = jwk_obj.to_rpc_value();
    assert_eq!(thumb_json["x"], "abc");
}
