use super::*;
use serde_json::json;

struct DummyMission {
    id: String,
    status: String,
    updated_at: i64,
    attempt: i64,
}

impl SidebarMissionSortKey for DummyMission {
    fn sort_status(&self) -> &str {
        &self.status
    }
    fn sort_updated_at(&self) -> i64 {
        self.updated_at
    }
    fn sort_attempt(&self) -> i64 {
        self.attempt
    }
}

#[test]
fn push_reducer_routes_stream_by_channel_task_and_never_mixes_tasks() {
    let mut last_seq = 10;
    let out = reduce_push_batch(
        vec![
            (
                "workstation_stream:task_B".to_string(),
                json!({"kind": "text_delta", "text": "SHOULD_NOT_APPEAR"}),
            ),
            (
                "workstation_stream:task_A".to_string(),
                json!({"kind": "text_delta", "text": "你好"}),
            ),
            (
                "workstation_stream:task_A".to_string(),
                json!({"kind": "text_delta", "text": "世界"}),
            ),
        ],
        "task_A",
        &mut last_seq,
    );
    assert_eq!(out.text_delta, "你好世界");
    assert!(
        !out.dirty_mission,
        "streaming delta updates bubble without refetching timeline"
    );
}

#[test]
fn push_reducer_routes_hub_push_topic_task_stream_and_overview() {
    let mut last_seq = 0;
    let out = reduce_push_batch(
        vec![
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "task_stream:task_B", "kind": "text_delta", "text": "IGNORE"}),
            ),
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "task_stream:task_A", "kind": "text_delta", "text": "chunk1"}),
            ),
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "overview", "reason": "gate_opened"}),
            ),
        ],
        "task_A",
        &mut last_seq,
    );
    assert_eq!(out.text_delta, "chunk1");
    assert!(out.dirty_overview);
    assert!(!out.dirty_mission);
    assert_eq!(out.notifications.len(), 1);
    assert_eq!(out.notifications[0].reason, "gate_opened");
}

#[test]
fn push_reducer_extracts_notifications_with_matching_dedup_keys_across_channels() {
    let mut last_seq = 0;
    let out = reduce_push_batch(
        vec![
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "overview", "reason": "gate_opened", "gateId": "g_42"}),
            ),
            (
                "workstation_domain_events".to_string(),
                json!({"seq": 5, "type": "gate_opened", "taskId": "t_1", "payload": {"gate": {"id": "g_42", "title": "Allow push"}}}),
            ),
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "overview", "reason": "task_done", "taskId": "t_1"}),
            ),
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "overview", "reason": "stagnation", "taskId": "t_2"}),
            ),
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "overview", "reason": "budget", "taskId": "t_3"}),
            ),
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "overview", "reason": "verifying", "taskId": "t_4"}),
            ),
        ],
        "t_1",
        &mut last_seq,
    );
    let keys: Vec<&str> = out
        .notifications
        .iter()
        .map(|n| n.dedup_key.as_str())
        .collect();
    assert_eq!(
        keys,
        vec![
            "gate_opened:g_42",
            "gate_opened:g_42",
            "task_done:t_1",
            "stagnation:t_2",
            "budget:t_3",
        ]
    );
}

#[test]
fn persisted_agent_message_clears_live_stream_bubble_and_handles_type_or_kind() {
    let mut seq = 0;
    let catchup = reduce_push_batch(
        vec![(
            "workstation_domain_events".to_string(),
            json!({"seq": 99, "taskId": "task_A", "type": "agent_message"}),
        )],
        "task_A",
        &mut seq,
    );
    assert_eq!(seq, 99);
    assert!(catchup.clear_stream);
    assert!(catchup.dirty_overview && catchup.dirty_mission);

    let other_task = reduce_push_batch(
        vec![(
            "workstation_domain_events".to_string(),
            json!({"seq": 100, "taskId": "task_B", "kind": "agent_message"}),
        )],
        "task_A",
        &mut seq,
    );
    assert!(!other_task.clear_stream);
}

#[test]
fn stream_end_on_task_stream_clears_stream_and_respects_batch_order() {
    let mut seq = 0;
    let ended = reduce_push_batch(
        vec![
            (
                "workstation_stream:task_A".to_string(),
                json!({"kind": "text_delta", "text": "stale chunk"}),
            ),
            (
                "workstation_stream:task_A".to_string(),
                json!({"kind": "stream_end", "reason": "turn_settled"}),
            ),
        ],
        "task_A",
        &mut seq,
    );
    assert!(ended.clear_stream);
    assert!(ended.text_delta.is_empty());

    let next_turn = reduce_push_batch(
        vec![
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "task_stream:task_A", "kind": "stream_end", "reason": "turn_settled"}),
            ),
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "task_stream:task_A", "kind": "text_delta", "text": "fresh"}),
            ),
        ],
        "task_A",
        &mut seq,
    );
    assert!(next_turn.clear_stream);
    assert_eq!(next_turn.text_delta, "fresh");
}

#[test]
fn sidebar_sort_puts_pending_gates_first_then_active_then_ready_then_done() {
    let mk = |id: &str, status: &str, updated: i64| DummyMission {
        id: id.to_string(),
        status: status.to_string(),
        updated_at: updated,
        attempt: 0,
    };
    let input = vec![
        mk("done1", "done", 900),
        mk("ready1", "ready", 500),
        mk("run1", "running", 100),
        mk("gate1", "waiting_gate", 50),
        mk("gate2", "waiting_gate", 200),
    ];
    let sorted: Vec<String> = sort_missions_for_sidebar(input)
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(sorted, vec!["gate2", "gate1", "run1", "ready1", "done1"]);
}

#[test]
fn hundred_stream_deltas_trigger_zero_dirty_flags() {
    let mut seq = 10;
    let mut batch = Vec::new();
    for i in 0..50 {
        batch.push((
            "workstation_stream:task_A".to_string(),
            json!({"kind": "text_delta", "text": format!("t{i}")}),
        ));
        batch.push((
                "workstation_hub_push".to_string(),
                json!({"_topic": "task_stream:task_A", "kind": "thought_delta", "text": format!("think{i}")}),
            ));
    }
    let out = reduce_push_batch(batch, "task_A", &mut seq);
    assert!(!out.text_delta.is_empty());
    assert!(!out.thought_delta.is_empty());
    assert!(!out.dirty_overview);
    assert!(!out.dirty_mission);
    assert!(!out.dirty_timeline);
    assert!(!out.dirty_resources);
}

#[test]
fn push_reducer_accumulates_thought_delta_on_both_channels_and_clears_on_turn_settled_and_agent_message()
 {
    let mut seq = 0;
    let accumulated = reduce_push_batch(
        vec![
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "task_stream:task_B", "kind": "thought_delta", "text": "IGNORE_OTHER"}),
            ),
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "task_stream:task_A", "kind": "thought_delta", "text": "step 1; "}),
            ),
            (
                "workstation_stream:task_A".to_string(),
                json!({"kind": "thought_delta", "text": "step 2"}),
            ),
        ],
        "task_A",
        &mut seq,
    );
    assert_eq!(accumulated.thought_delta, "step 1; step 2");
    assert!(!accumulated.clear_stream);
    assert!(!accumulated.dirty_timeline);

    // turn_settled clears accumulated thought_delta
    let settled = reduce_push_batch(
        vec![
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "task_stream:task_A", "kind": "thought_delta", "text": "stale"}),
            ),
            (
                "workstation_hub_push".to_string(),
                json!({"_topic": "task_stream:task_A", "kind": "turn_settled"}),
            ),
        ],
        "task_A",
        &mut seq,
    );
    assert!(settled.clear_stream);
    assert!(settled.thought_delta.is_empty());

    // agent_message domain event clears accumulated thought_delta
    let finalized = reduce_push_batch(
        vec![
            (
                "workstation_stream:task_A".to_string(),
                json!({"kind": "thought_delta", "text": "thinking before reply"}),
            ),
            (
                "workstation_domain_events".to_string(),
                json!({"seq": 42, "taskId": "task_A", "type": "agent_message"}),
            ),
        ],
        "task_A",
        &mut seq,
    );
    assert!(finalized.clear_stream);
    assert!(finalized.thought_delta.is_empty());
}

#[test]
fn append_bounded_thought_enforces_byte_limit_on_utf8_boundaries() {
    let mut buf = String::new();
    // Multi-byte UTF-8 characters (3 bytes each)
    for _ in 0..10 {
        append_bounded_thought(&mut buf, "思考过程", 16);
        assert!(buf.len() <= 16, "buffer exceeded max_bytes: {}", buf.len());
    }
    assert!(buf.ends_with("思考过程"));

    // Exact 32 KiB bound check
    let mut big = String::new();
    let chunk = "x".repeat(5_000);
    for _ in 0..10 {
        append_bounded_thought(&mut big, &chunk, STREAM_THOUGHT_MAX_BYTES);
    }
    assert_eq!(big.len(), STREAM_THOUGHT_MAX_BYTES);
}

#[test]
fn unselected_task_domain_events_never_dirty_selected_mission_or_timeline() {
    let mut seq = 0;
    let out = reduce_push_batch(
        vec![
            (
                "workstation_domain_events".to_string(),
                json!({"seq": 21, "taskId": "task_B", "type": "tool_started"}),
            ),
            (
                "workstation_domain_events".to_string(),
                json!({"seq": 22, "taskId": "task_B", "type": "task_done"}),
            ),
        ],
        "task_A",
        &mut seq,
    );
    assert_eq!(seq, 22);
    assert!(
        out.dirty_overview,
        "task_done for task_B updates sidebar overview"
    );
    assert!(!out.dirty_mission, "task_B must not dirty task_A mission");
    assert!(!out.dirty_timeline, "task_B must not dirty task_A timeline");
    assert!(!out.dirty_resources);
}

#[test]
fn tool_events_for_selected_task_dirty_timeline_only_and_pool_events_dirty_resources() {
    let mut seq = 0;
    let tool_out = reduce_push_batch(
        vec![(
            "workstation_domain_events".to_string(),
            json!({"seq": 31, "taskId": "task_A", "type": "tool_started"}),
        )],
        "task_A",
        &mut seq,
    );
    assert!(tool_out.dirty_timeline);
    assert!(!tool_out.dirty_mission);
    assert!(!tool_out.dirty_overview);
    assert!(!tool_out.dirty_resources);

    let pool_out = reduce_push_batch(
        vec![(
            "workstation_hub_push".to_string(),
            json!({"_topic": "overview", "reason": "device_busy"}),
        )],
        "task_A",
        &mut seq,
    );
    assert!(pool_out.dirty_resources);
    assert!(!pool_out.dirty_overview);
    assert!(!pool_out.dirty_mission);
    assert!(!pool_out.dirty_timeline);
}

#[test]
fn structured_lifecycle_events_update_outcome() {
    let mut seq = 0;
    let out = reduce_push_batch(
        vec![
            (
                "workstation_nsh_lifecycle".to_string(),
                json!({"kind": "connecting"}),
            ),
            (
                "workstation_nsh_lifecycle".to_string(),
                json!({"kind": "connected", "scopes": ["task:read", "gate:resolve"]}),
            ),
        ],
        "task_A",
        &mut seq,
    );
    assert!(out.opened);
    assert_eq!(out.status_conn, Some(true));
    assert!(out.dirty_overview && out.dirty_mission && out.dirty_timeline);
    assert_eq!(
        out.lifecycle_events,
        vec![
            ConnectionEvent::Connecting,
            ConnectionEvent::Connected {
                scopes: vec!["task:read".to_string(), "gate:resolve".to_string()],
            },
        ]
    );
}

#[test]
fn mod_enter_action_prioritizes_open_modals_over_steer() {
    assert_eq!(
        resolve_mod_enter_action(true, true, "task", true),
        EnterAction::OmniLaunch
    );
    assert_eq!(
        resolve_mod_enter_action(false, true, "task", true),
        EnterAction::ComposerLaunch
    );
    assert_eq!(
        resolve_mod_enter_action(false, false, "task", true),
        EnterAction::SteerSubmit
    );
    assert_eq!(
        resolve_mod_enter_action(false, false, "settings", true),
        EnterAction::None
    );
    assert_eq!(
        resolve_mod_enter_action(false, false, "task", false),
        EnterAction::None
    );
}

#[test]
fn escape_action_respects_modal_precedence_and_studio_fallback() {
    assert_eq!(
        resolve_escape_action(ShellModalState::default()),
        EscapeAction::None
    );
    assert!(!ShellModalState::default().has_blocking_modal());

    let mut state = ShellModalState {
        cancel_modal_open: true,
        shortcuts_modal_open: true,
        theme_modal_open: true,
        omni_open: true,
        composer_open: true,
        step_up_open: true,
        mr_draft_open: true,
        shot_zoom_open: true,
        wf_node_modal_open: true,
        wf_remove_open: true,
        rewind_modal_open: true,
        fork_modal_open: true,
        diff_discard_open: true,
        workflow_studio_active: true,
        studio_blocking_modal: true,
    };

    assert_eq!(
        resolve_escape_action(state),
        EscapeAction::DismissCancelModal
    );
    state.cancel_modal_open = false;
    assert_eq!(
        resolve_escape_action(state),
        EscapeAction::CloseShortcutsModal
    );
    state.shortcuts_modal_open = false;
    assert_eq!(resolve_escape_action(state), EscapeAction::CloseThemeModal);
    state.theme_modal_open = false;
    assert_eq!(resolve_escape_action(state), EscapeAction::CloseOmni);
    state.omni_open = false;
    assert_eq!(resolve_escape_action(state), EscapeAction::CloseComposer);
    state.composer_open = false;
    assert_eq!(resolve_escape_action(state), EscapeAction::CloseStepUp);
    state.step_up_open = false;
    assert_eq!(resolve_escape_action(state), EscapeAction::CloseMrDraft);
    state.mr_draft_open = false;
    assert_eq!(resolve_escape_action(state), EscapeAction::CloseShotZoom);
    state.shot_zoom_open = false;
    assert_eq!(resolve_escape_action(state), EscapeAction::CloseWfNodeModal);
    state.wf_node_modal_open = false;
    assert_eq!(resolve_escape_action(state), EscapeAction::CancelWfRemove);
    state.wf_remove_open = false;
    assert_eq!(resolve_escape_action(state), EscapeAction::CancelRewind);
    state.rewind_modal_open = false;
    assert_eq!(resolve_escape_action(state), EscapeAction::CancelFork);
    state.fork_modal_open = false;
    assert_eq!(
        resolve_escape_action(state),
        EscapeAction::CancelDiscardDiffFile
    );
    state.diff_discard_open = false;
    assert_eq!(resolve_escape_action(state), EscapeAction::WorkflowStudio);
    state.studio_blocking_modal = false;
    assert!(!state.has_blocking_modal());
    assert_eq!(resolve_escape_action(state), EscapeAction::WorkflowStudio);
    state.workflow_studio_active = false;
    assert_eq!(resolve_escape_action(state), EscapeAction::None);
}

#[test]
fn every_blocking_modal_has_an_escape_dismissal_action() {
    let cases: [(&str, ShellModalState, EscapeAction); 14] = [
        (
            "cancel_modal_open",
            ShellModalState {
                cancel_modal_open: true,
                ..Default::default()
            },
            EscapeAction::DismissCancelModal,
        ),
        (
            "theme_modal_open",
            ShellModalState {
                theme_modal_open: true,
                ..Default::default()
            },
            EscapeAction::CloseThemeModal,
        ),
        (
            "omni_open",
            ShellModalState {
                omni_open: true,
                ..Default::default()
            },
            EscapeAction::CloseOmni,
        ),
        (
            "composer_open",
            ShellModalState {
                composer_open: true,
                ..Default::default()
            },
            EscapeAction::CloseComposer,
        ),
        (
            "step_up_open",
            ShellModalState {
                step_up_open: true,
                ..Default::default()
            },
            EscapeAction::CloseStepUp,
        ),
        (
            "mr_draft_open",
            ShellModalState {
                mr_draft_open: true,
                ..Default::default()
            },
            EscapeAction::CloseMrDraft,
        ),
        (
            "shot_zoom_open",
            ShellModalState {
                shot_zoom_open: true,
                ..Default::default()
            },
            EscapeAction::CloseShotZoom,
        ),
        (
            "wf_node_modal_open",
            ShellModalState {
                wf_node_modal_open: true,
                ..Default::default()
            },
            EscapeAction::CloseWfNodeModal,
        ),
        (
            "wf_remove_open",
            ShellModalState {
                wf_remove_open: true,
                ..Default::default()
            },
            EscapeAction::CancelWfRemove,
        ),
        (
            "rewind_modal_open",
            ShellModalState {
                rewind_modal_open: true,
                ..Default::default()
            },
            EscapeAction::CancelRewind,
        ),
        (
            "fork_modal_open",
            ShellModalState {
                fork_modal_open: true,
                ..Default::default()
            },
            EscapeAction::CancelFork,
        ),
        (
            "diff_discard_open",
            ShellModalState {
                diff_discard_open: true,
                ..Default::default()
            },
            EscapeAction::CancelDiscardDiffFile,
        ),
        (
            "studio_blocking_modal",
            ShellModalState {
                studio_blocking_modal: true,
                ..Default::default()
            },
            EscapeAction::WorkflowStudio,
        ),
        (
            "shortcuts_modal_open",
            ShellModalState {
                shortcuts_modal_open: true,
                ..Default::default()
            },
            EscapeAction::CloseShortcutsModal,
        ),
    ];

    for (name, state, expected) in cases {
        assert!(
            state.has_blocking_modal(),
            "{name} must block mod+enter steer submission"
        );
        let action = resolve_escape_action(state);
        assert_ne!(
            action,
            EscapeAction::None,
            "{name} blocks mod+enter so it must also have an Escape dismissal action"
        );
        assert_eq!(action, expected, "{name} resolved to unexpected action");
    }
}

#[test]
fn detail_tab_shortcut_resolves_1_to_5_and_respects_context_and_modals() {
    let clear = ShellModalState::default();
    assert_eq!(
        resolve_detail_tab_shortcut("1", "task", true, clear),
        Some("session")
    );
    assert_eq!(
        resolve_detail_tab_shortcut("2", "task", true, clear),
        Some("changes")
    );
    assert_eq!(
        resolve_detail_tab_shortcut("3", "task", true, clear),
        Some("verify")
    );
    assert_eq!(
        resolve_detail_tab_shortcut("4", "task", true, clear),
        Some("context")
    );
    assert_eq!(
        resolve_detail_tab_shortcut("5", "task", true, clear),
        Some("terminal")
    );
    assert_eq!(resolve_detail_tab_shortcut("6", "task", true, clear), None);
    assert_eq!(resolve_detail_tab_shortcut("1", "board", true, clear), None);
    assert_eq!(resolve_detail_tab_shortcut("1", "task", false, clear), None);

    let blocked = ShellModalState {
        shortcuts_modal_open: true,
        ..Default::default()
    };
    assert_eq!(
        resolve_detail_tab_shortcut("2", "task", true, blocked),
        None
    );
}

#[test]
fn pipeline_done_completes_all_stages() {
    assert_eq!(
        mission_pipeline("done", ""),
        [
            StageState::Done,
            StageState::Done,
            StageState::Done,
            StageState::Done
        ]
    );
}

#[test]
fn pipeline_running_and_repair_and_verify_stages() {
    assert_eq!(
        mission_pipeline("running", "正在编码实现 SwiftUI 页面"),
        [
            StageState::Done,
            StageState::Active,
            StageState::Pending,
            StageState::Pending
        ]
    );
    assert_eq!(
        mission_pipeline("verifying", "运行独立验收"),
        [
            StageState::Done,
            StageState::Done,
            StageState::Active,
            StageState::Pending
        ]
    );
    assert_eq!(
        mission_pipeline("repairing", "自修复第 2 轮"),
        [
            StageState::Done,
            StageState::Active,
            StageState::Pending,
            StageState::Pending
        ]
    );
}

#[test]
fn pipeline_gate_delivery_and_verify_block_at_right_node() {
    let push_gate = mission_pipeline("waiting_gate", "允许推送 git push origin release/v2.4");
    assert_eq!(push_gate[3], StageState::Blocked);
    assert_eq!(push_gate[2], StageState::Done);

    let test_gate = mission_pipeline("waiting_gate", "xcodebuild test -scheme Pay");
    assert_eq!(test_gate[2], StageState::Blocked);
    assert_eq!(test_gate[1], StageState::Done);
}

#[test]
fn pipeline_failed_marks_failed_node_and_queued_all_pending() {
    let failed = mission_pipeline("failed", "独立验证未通过 ./verify.sh");
    assert_eq!(failed[2], StageState::Failed);
    assert_eq!(failed[1], StageState::Done);
    assert_eq!(
        mission_pipeline("queued", ""),
        [
            StageState::Pending,
            StageState::Pending,
            StageState::Pending,
            StageState::Pending
        ]
    );
}

#[test]
fn push_reducer_captures_live_usage_update_for_selected_task() {
    let mut seq = 0;
    let out = reduce_push_batch(
        vec![
            (
                "workstation_hub_push".into(),
                serde_json::json!({
                    "_topic": "task_stream:task_OTHER",
                    "kind": "usage_update",
                    "totalTokens": 99999,
                    "spentUsd": 9.99,
                    "costKnown": true,
                    "contextUsed": 50000,
                    "contextSize": 200000
                }),
            ),
            (
                "workstation_hub_push".into(),
                serde_json::json!({
                    "_topic": "task_stream:task_A",
                    "kind": "usage_update",
                    "totalTokens": 12400,
                    "spentUsd": 0.145,
                    "costKnown": true,
                    "contextUsed": 164000,
                    "contextSize": 200000
                }),
            ),
        ],
        "task_A",
        &mut seq,
    );
    let usage = out
        .live_usage
        .expect("live_usage captured for selected task");
    assert_eq!(usage.total_tokens, Some(12400));
    assert_eq!(usage.spent_usd, Some(0.145));
    assert!(usage.cost_known);
    assert_eq!(usage.context_used, Some(164000));
    assert_eq!(usage.context_size, Some(200000));
}
