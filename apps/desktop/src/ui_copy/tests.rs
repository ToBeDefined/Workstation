use super::*;
use crate::rpc::RpcError;
use crate::types::GateChoice;
use crate::ui_kit::BtnKind;

fn choice(id: &str, label: &str) -> GateChoice {
    GateChoice {
        id: id.into(),
        label: label.into(),
        rule_prefixes: Vec::new(),
    }
}

#[test]
fn high_risk_gate_splits_single_use_and_deny_from_broad_auto_allow() {
    let choices = vec![
        choice("allow_once", "批准一次"),
        choice("allow_for_task", "本任务内同类自动允许"),
        choice("allow_always", "始终允许"),
        choice("deny", "拒绝"),
    ];
    let groups = partition_gate_choices("high", &choices, Some("allow_for_task"));

    assert_eq!(groups.immediate.len(), 2);
    assert_eq!(groups.immediate[0].id, "allow_once");
    assert_eq!(groups.immediate[0].kind, BtnKind::Primary);
    assert_eq!(groups.immediate[1].id, "deny");
    assert_eq!(groups.immediate[1].kind, BtnKind::Danger);

    assert_eq!(groups.disclosure.len(), 2);
    assert_eq!(groups.disclosure[0].id, "allow_for_task");
    assert_eq!(groups.disclosure[0].kind, BtnKind::Secondary);
    assert!(groups.disclosure[0].scope_hint.is_some());
    assert_eq!(groups.disclosure[1].id, "allow_always");
    assert_eq!(groups.disclosure[1].kind, BtnKind::Secondary);
}

#[test]
fn critical_risk_gate_never_highlights_broad_auto_allow_as_primary() {
    let choices = vec![
        choice("allow_for_task", ""),
        choice("allow_once", ""),
        choice("reject_once", ""),
    ];
    let groups = partition_gate_choices("critical", &choices, Some("allow_for_task"));

    assert_eq!(groups.immediate.len(), 2);
    assert_eq!(groups.immediate[0].id, "allow_once");
    assert_eq!(groups.immediate[0].label, "批准一次");
    assert_eq!(groups.immediate[0].kind, BtnKind::Primary);
    assert_eq!(groups.immediate[1].id, "reject_once");
    assert_eq!(groups.immediate[1].label, "拒绝");
    assert_eq!(groups.immediate[1].kind, BtnKind::Danger);

    assert_eq!(groups.disclosure.len(), 1);
    assert_eq!(groups.disclosure[0].id, "allow_for_task");
    assert_eq!(groups.disclosure[0].label, "本任务内同类自动允许");
    assert_eq!(groups.disclosure[0].kind, BtnKind::Secondary);
}

#[test]
fn medium_risk_gate_keeps_broad_choice_secondary_not_primary() {
    let choices = vec![
        choice("allow_for_task", "本任务内同类自动允许"),
        choice("allow_once", "批准一次"),
        choice("deny", "拒绝"),
    ];
    let groups = partition_gate_choices("medium", &choices, None);

    assert!(groups.disclosure.is_empty());
    assert_eq!(groups.immediate[0].id, "allow_once");
    assert_eq!(groups.immediate[0].kind, BtnKind::Primary);
    let broad = groups
        .immediate
        .iter()
        .find(|c| c.id == "allow_for_task")
        .unwrap();
    assert_eq!(broad.kind, BtnKind::Secondary);
}

#[test]
fn gate_choice_label_prefers_localized_server_label_and_falls_back_on_raw_enum() {
    assert_eq!(gate_choice_label("allow_once", None), "批准一次");
    assert_eq!(
        gate_choice_label("allow_once", Some("allow_once")),
        "批准一次"
    );
    assert_eq!(
        gate_choice_label("allow_once", Some("仅本次放行")),
        "仅本次放行"
    );
    assert_eq!(
        gate_choice_label("allow_for_task", None),
        "本任务内同类自动允许"
    );
    assert_eq!(gate_choice_label("deny", None), "拒绝");
    assert_eq!(
        format_gate_resolved_toast("allow_once", None),
        "门禁已裁决（批准一次）"
    );
    assert_eq!(
        format_gate_resolved_timeline("allow_once", Some("仅本次批准")),
        "选择：仅本次批准"
    );
}

#[test]
fn mr_state_and_risk_class_lookups_return_chinese_labels() {
    assert_eq!(mr_state_label("opened"), "进行中");
    assert_eq!(mr_state_label("merged"), "已合并");
    assert_eq!(mr_state_label("closed"), "已关闭");
    assert_eq!(mr_state_label("locked"), "已锁定");

    assert_eq!(risk_class_label("high"), "高风险操作");
    assert_eq!(risk_class_label("critical"), "严重风险操作");
    assert_eq!(risk_class_label("medium"), "中风险操作");
    assert_eq!(risk_class_label("low"), "低风险操作");
}

#[test]
fn format_rpc_error_maps_all_transport_codes_to_chinese() {
    use serde_json::json;

    let e_decode = RpcError::transport(
        "DECODE_ERROR",
        "RESPONSE_DECODE_FAILED",
        json!({"method": "system.health", "error": "eof"}),
    );
    assert_eq!(
        format_rpc_error(&e_decode),
        "system.health 响应解析失败: eof"
    );

    let e_closed = RpcError::transport("CLOSED", "CLIENT_CLOSED", serde_json::Value::Null);
    assert_eq!(format_rpc_error(&e_closed), "客户端已关闭");

    let e_worker = RpcError::transport("CLOSED", "WSS_WORKER_EXITED", serde_json::Value::Null);
    assert_eq!(format_rpc_error(&e_worker), "WSS 工作线程已退出");

    let e_uds = RpcError::transport(
        "BRIDGE_UNAVAILABLE",
        "UDS_NOT_CONNECTED",
        json!({"socket": "/tmp/ws.sock"}),
    );
    assert_eq!(
        format_rpc_error(&e_uds),
        "无法连接 Core Server (/tmp/ws.sock)"
    );

    let e_timeout =
        RpcError::transport("TIMEOUT", "REQUEST_TIMEOUT", json!({"method": "task.list"}));
    assert_eq!(format_rpc_error(&e_timeout), "请求 task.list 超时");

    let e_scheme = RpcError::transport("INVALID_URL", "INVALID_WS_SCHEME", serde_json::Value::Null);
    assert_eq!(
        format_rpc_error(&e_scheme),
        "地址必须以 wss:// 或 ws:// 开头"
    );

    let e_htu = RpcError::transport("INVALID_URL", "INVALID_DPOP_HTU", serde_json::Value::Null);
    assert_eq!(
        format_rpc_error(&e_htu),
        "无法从连接地址推导合法的 DPoP htu"
    );

    let e_step_up = RpcError::transport(
        "STEP_UP_FAILED",
        "EMPTY_STEP_UP_TOKEN",
        serde_json::Value::Null,
    );
    assert_eq!(format_rpc_error(&e_step_up), "auth.stepUp 返回空 token");

    let e_disc = RpcError::transport("DISCONNECTED", "WSS_DISCONNECTED", serde_json::Value::Null);
    assert_eq!(format_rpc_error(&e_disc), "WSS 连接已断开");

    assert_eq!(transport_kind_label("uds"), "本地 UDS");
    assert_eq!(transport_kind_label("wss"), "远程 WSS");
    assert_eq!(
        format_connection_error("TLS_KEY_CONFIG_ERROR"),
        "TLS/DPoP 密钥配置错误（敏感内容已隐藏）"
    );
    assert_eq!(
        format_connection_error("CA_PEM_PARSE_ERROR: bad pem"),
        "解析 CA PEM 失败: bad pem"
    );
    assert_eq!(
        format_connection_error("INVALID_CA_CERT: bad der"),
        "无效 CA 证书: bad der"
    );
    assert_eq!(
        format_connection_error("UDS_CONNECT_FAILED (/tmp/a.sock): refused"),
        "UDS 连接失败 (/tmp/a.sock): refused"
    );
}

#[test]
fn policy_error_and_gitlab_token_source_map_to_localized_chinese() {
    assert_eq!(
        policy_add_rule_error_message("policy_prefix_bare_program", "raw"),
        "命令前缀需包含子命令，例如 cargo test 或 pnpm lint"
    );
    assert!(policy_add_rule_error_message("policy_prefix_flag_only", "raw").contains("参数标志"));
    assert!(policy_add_rule_error_message("policy_prefix_compound", "raw").contains("组合"));
    assert_eq!(gitlab_token_source_label("db"), "本机已保存配置");
    assert_eq!(gitlab_token_source_label("env"), "环境变量");
    assert_eq!(gitlab_token_source_label("none"), "未配置");
}

#[test]
fn allow_workspace_choice_routes_to_disclosure_with_rule_prefixes() {
    let choices = vec![
        choice("allow_once", "批准一次"),
        GateChoice {
            id: "allow_workspace".into(),
            label: "当前工程内自动允许".into(),
            rule_prefixes: vec!["cargo test".into()],
        },
        choice("deny", "拒绝"),
    ];
    let groups = partition_gate_choices("medium", &choices, None);
    assert_eq!(groups.immediate.len(), 2);
    assert_eq!(groups.disclosure.len(), 1);
    assert_eq!(groups.disclosure[0].id, "allow_workspace");
    assert_eq!(groups.disclosure[0].rule_prefixes, vec!["cargo test"]);
}

#[test]
fn format_verify_run_notice_returns_plain_chinese_without_raw_enums() {
    let cases = [
        ("passed", "", "验证已通过", "ok"),
        (
            "passed",
            "  all 12 tests ok ",
            "验证已通过：all 12 tests ok",
            "ok",
        ),
        ("none_configured", "", "未配置独立验证命令", "warn"),
        ("cancelled", "", "验证已取消", "warn"),
        ("cancelled", "用户中断", "验证已取消：用户中断", "warn"),
        ("failed", "", "验证未通过", "bad"),
        (
            "failed",
            "2 tests failed",
            "验证未通过：2 tests failed",
            "bad",
        ),
        ("unexpected_status", "", "验证未通过（未知结果）", "bad"),
        (
            "unexpected_status",
            "超时退出",
            "验证未通过：超时退出",
            "bad",
        ),
    ];

    for (status, summary, expected_msg, expected_tone) in cases {
        let (msg, tone) = format_verify_run_notice(status, summary);
        assert_eq!(msg, expected_msg);
        assert_eq!(tone, expected_tone);
        assert!(!msg.contains("passed"));
        assert!(!msg.contains("none_configured"));
        assert!(!msg.contains("cancelled"));
        assert!(!msg.contains("unexpected_status"));
    }
}

#[test]
fn studio_validation_code_labels_are_localized_chinese() {
    for (code, expected) in [
        ("empty_graph", "空工作流"),
        ("invalid_max_parallel", "并发上限无效"),
        ("duplicate_node_id", "节点标识重复"),
        ("cycle_dependency", "循环依赖"),
        ("command_missing_command", "缺少执行命令"),
        ("unknown_future_code", "校验提示"),
    ] {
        assert_eq!(studio_validation_code_label(code), expected);
    }
}

#[test]
fn studio_copy_constants_contain_no_raw_schema_keys_or_protocol_jargon() {
    let all_copy = [
        STUDIO_FIELD_TPL_SEARCH,
        STUDIO_FIELD_GRAPH_NAME,
        STUDIO_FIELD_MAX_PARALLEL,
        STUDIO_FIELD_NODE_TITLE,
        STUDIO_FIELD_NODE_ID,
        STUDIO_FIELD_NODE_ID_HINT,
        STUDIO_FIELD_NODE_KIND,
        STUDIO_FIELD_NODE_CWD,
        STUDIO_FIELD_NODE_TIMEOUT,
        STUDIO_FIELD_PROTECTED_PATHS,
        STUDIO_FIELD_NODE_GOAL,
        STUDIO_FIELD_NODE_NOTES,
        STUDIO_FIELD_VERIFY_COMMANDS,
        STUDIO_FIELD_DRIVER,
        STUDIO_FIELD_DRIVER_CUSTOM,
        STUDIO_FIELD_DRIVER_PLACEHOLDER,
        STUDIO_FIELD_AUTONOMY,
        STUDIO_FIELD_COMMAND,
        STUDIO_FIELD_FALLBACK_VERIFY,
        STUDIO_FIELD_FALLBACK_VERIFY_PLACEHOLDER,
        STUDIO_FIELD_COMMAND_ORDER_HINT,
        STUDIO_FIELD_MOBILE_PLATFORM,
        STUDIO_FIELD_MOBILE_ID_ANDROID,
        STUDIO_FIELD_MOBILE_ID_IOS,
        STUDIO_FIELD_MOBILE_ID_PLACEHOLDER,
        STUDIO_FIELD_MOBILE_BUILD,
        STUDIO_FIELD_MOBILE_STEPS,
        STUDIO_FIELD_GATE_GOAL,
        STUDIO_FIELD_GATE_HINT,
        STUDIO_FIELD_AUTO_RETRY,
        STUDIO_FIELD_ON_FAILURE,
        STUDIO_FIELD_ON_FAILURE_HINT,
        STUDIO_TOGGLE_OPTIONAL,
        STUDIO_MODAL_SAVE_CATEGORY,
        STUDIO_MODAL_SAVE_DESC,
        STUDIO_MODAL_SAVE_TAGS,
        STUDIO_MODAL_PUBLISH_NOTE,
        STUDIO_MODAL_LAUNCH_SUBTITLE,
        STUDIO_MODAL_LAUNCH_GOAL,
        STUDIO_MODAL_LAUNCH_CWD,
        STUDIO_MODAL_LAUNCH_VERIFY,
        STUDIO_MODAL_APPLY_SUBTITLE,
        STUDIO_MODAL_MERGE_SUBTITLE,
        STUDIO_DIAG_FOOTER_HINT,
    ];
    let banned = [
        "maxParallel",
        "nodeId",
        "timeoutSec",
        "protectedPaths",
        "verifyCommands",
        "verify_commands",
        "mobile_app_id",
        "mobile_build_command",
        "mobile_steps",
        "autoRetry",
        "onFailure",
        "approval_gate",
        "command.trim",
        "workflow.applySpec",
        "baseGraphVersion",
        "merge3",
        "expectedGraphVersion",
    ];
    for copy in all_copy {
        for token in banned {
            assert!(
                !copy.contains(token),
                "studio copy {copy:?} must not contain raw schema/protocol token {token:?}"
            );
        }
    }
}

#[test]
fn format_gate_summary_strips_raw_risk_and_digest_clutter() {
    let raw =
        "风险等级 high · 推送到远程仓库属于外部可见动作，需要人工裁决 · 动作指纹 sha256:2e69f39";
    assert_eq!(
        format_gate_summary(raw, "high"),
        "推送到远程仓库属于外部可见动作，需要人工裁决"
    );
    assert_eq!(
        format_gate_summary("xcodebuild test -scheme Pay", "high"),
        "xcodebuild test -scheme Pay"
    );
    assert_eq!(
        format_gate_summary("风险等级 high · 动作指纹 sha256:abcdef", "high"),
        "该操作属于高风险动作，需要人工确认。"
    );
}
