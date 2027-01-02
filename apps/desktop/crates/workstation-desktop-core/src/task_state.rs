mod format;
mod selection;
mod vm;

pub use format::{
    ContextMeterDisplay, format_context_meter, format_model_reasoning_badge, format_spend_compact,
    format_spend_workspace, format_steer_queue_status, format_task_header_meta,
    format_task_header_usage_meta, format_time_ago_cn, format_tokens, mission_subtitle,
    model_presets_for_driver, short_digest, task_mode_label_zh,
};
pub use selection::{
    TaskCandidate, is_terminal_task_status, mission_matches_sidebar_filter, select_auto_task,
    select_first_pending_gate_task, should_clear_stream, task_matches_filter,
};
pub use vm::{
    DagNodeActionsVm, GateInputFieldSpec, TaskLifecycleActions, ToolStatusBadge,
    VerificationCardVm, derive_dag_node_actions, derive_gate_input_spec,
    derive_task_lifecycle_actions, derive_tool_status_badge, derive_verification_card_vm,
    is_active_lifecycle, is_retryable_lifecycle, is_terminal_lifecycle,
    should_auto_scroll_timeline, timeline_event_glyph,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_filter_matches_expected_statuses() {
        for s in ["running", "repairing", "verifying", "waiting_gate", "ready"] {
            assert!(
                task_matches_filter(s, "active"),
                "expected active to match {s}"
            );
        }
        for s in ["done", "failed", "cancelled", "paused"] {
            assert!(
                !task_matches_filter(s, "active"),
                "expected active not to match {s}"
            );
        }
    }

    #[test]
    fn other_filters_and_terminal_status() {
        assert!(task_matches_filter("waiting_gate", "waiting_gate"));
        assert!(!task_matches_filter("running", "waiting_gate"));
        assert!(task_matches_filter("done", "done"));
        assert!(task_matches_filter("failed", "failed"));
        assert!(task_matches_filter("cancelled", "failed"));
        assert!(task_matches_filter("canceled", "failed"));
        assert!(task_matches_filter("anything", "all"));

        assert!(is_terminal_task_status("done"));
        assert!(is_terminal_task_status("failed"));
        assert!(is_terminal_task_status("cancelled"));
        assert!(!is_terminal_task_status("running"));
        assert!(!is_terminal_task_status("paused"));
        assert!(!is_terminal_task_status("waiting_gate"));
    }

    fn cand(id: &str, status: &str, archived: bool) -> TaskCandidate {
        TaskCandidate {
            id: id.into(),
            status: status.into(),
            archived,
        }
    }

    #[test]
    fn select_auto_task_preserves_existing_selection_or_non_task_tab() {
        let missions = vec![cand("t1", "done", false), cand("t2", "running", false)];
        assert_eq!(select_auto_task(&missions, "t1", "task", "all"), None);
        // Missing selection on another tab does not auto-switch
        assert_eq!(
            select_auto_task(&missions, "missing", "settings", "all"),
            None
        );
        // Empty selection on another tab (e.g. fresh launch before overview RPC completes)
        // must not auto-switch back to task tab
        assert_eq!(select_auto_task(&missions, "", "settings", "all"), None);
        // Missing selection on task tab re-selects highest-priority active task
        assert_eq!(
            select_auto_task(&missions, "missing", "task", "all"),
            Some("t2".into())
        );
    }

    #[test]
    fn select_auto_task_prioritizes_active_statuses_and_respects_archived_filter() {
        let missions = vec![
            cand("t_done", "done", false),
            cand("t_arch_run", "running", true),
            cand("t_gate", "waiting_gate", false),
        ];
        assert_eq!(
            select_auto_task(&missions, "", "task", "active"),
            Some("t_gate".into())
        );
        assert_eq!(
            select_auto_task(&missions, "", "task", "archived"),
            Some("t_arch_run".into())
        );

        // Fallback to first matching archive flag, then first overall
        let only_done = vec![cand("t_arch", "done", true), cand("t_act", "done", false)];
        assert_eq!(
            select_auto_task(&only_done, "", "task", "active"),
            Some("t_act".into())
        );
        let only_archived = vec![cand("t_arch", "done", true)];
        assert_eq!(
            select_auto_task(&only_archived, "", "task", "active"),
            Some("t_arch".into())
        );
        assert_eq!(select_auto_task(&[], "", "task", "active"), None);
    }

    #[test]
    fn select_first_pending_gate_task_prefers_waiting_gate_mission_then_open_gates() {
        let missions = vec![
            cand("t1", "running", false),
            cand("t2", "waiting_gate", false),
        ];
        assert_eq!(
            select_first_pending_gate_task(&missions, &[Some("t3".into())]),
            Some("t2".into())
        );

        let no_waiting = vec![cand("t1", "running", false)];
        assert_eq!(
            select_first_pending_gate_task(
                &no_waiting,
                &[None, Some("".into()), Some("t9".into())]
            ),
            Some("t9".into())
        );
        assert_eq!(select_first_pending_gate_task(&no_waiting, &[None]), None);
    }

    #[test]
    fn should_clear_stream_handles_terminal_active_and_turn_in_flight() {
        for status in [
            "done",
            "succeeded",
            "completed",
            "failed",
            "cancelled",
            "canceled",
            "paused",
            "stagnated",
        ] {
            assert!(
                should_clear_stream(status, true),
                "terminal status {status} should always clear stream"
            );
            assert!(should_clear_stream(status, false));
        }

        for status in ["running", "repairing", "verifying"] {
            assert!(!should_clear_stream(status, false));
            assert!(!should_clear_stream(status, true));
        }

        // Non-streaming non-terminal status clears only when turn_in_flight is false
        assert!(should_clear_stream("waiting_gate", false));
        assert!(!should_clear_stream("waiting_gate", true));

        // Empty status does not clear
        assert!(!should_clear_stream("", false));
    }

    #[test]
    fn mission_matches_sidebar_filter_covers_search_and_archive() {
        assert!(mission_matches_sidebar_filter(
            "Build iOS App",
            "Run tests",
            "/repo/ios",
            "running",
            false,
            "ios",
            "active"
        ));
        assert!(!mission_matches_sidebar_filter(
            "Build iOS App",
            "Run tests",
            "/repo/ios",
            "running",
            true,
            "ios",
            "active"
        ));
        assert!(mission_matches_sidebar_filter(
            "Build iOS App",
            "Run tests",
            "/repo/ios",
            "done",
            true,
            "tests",
            "archived"
        ));
        assert!(!mission_matches_sidebar_filter(
            "Build iOS App",
            "Run tests",
            "/repo/ios",
            "done",
            false,
            "nonexistent",
            "all"
        ));
    }

    #[test]
    fn format_time_ago_cn_buckets_seconds_minutes_hours_days() {
        let base = 1_700_000_000_000_i64;
        assert_eq!(format_time_ago_cn(base, base + 5_000), "刚刚");
        assert_eq!(format_time_ago_cn(base, base - 30_000), "刚刚");
        assert_eq!(format_time_ago_cn(base, base - 120_000), "2 分钟前");
        assert_eq!(format_time_ago_cn(base, base - 7_200_000), "2 小时前");
        assert_eq!(format_time_ago_cn(base, base - 172_800_000), "2 天前");
    }

    #[test]
    fn mission_subtitle_prefers_informative_phase_else_objective() {
        assert_eq!(
            mission_subtitle("执行独立验证阶段", "obj", "运行中", 4, 48),
            "执行独立验证阶段"
        );
        // Same as status label -> falls back to objective
        assert_eq!(
            mission_subtitle("运行中", "Refactor store", "运行中", 2, 48),
            "Refactor store"
        );
        // Too short phase -> falls back to objective and truncates
        assert_eq!(mission_subtitle("ok", "1234567890", "完成", 4, 5), "12345…");
    }

    #[test]
    fn derive_task_lifecycle_actions_covers_all_states() {
        let active = derive_task_lifecycle_actions("running", false, false);
        assert!(active.can_interrupt_and_pause);
        assert!(active.can_cancel);
        assert!(!active.can_resume);
        assert!(!active.can_retry);
        assert!(!active.can_verify);
        assert!(!active.can_archive);
        assert!(!active.can_restore);

        let paused = derive_task_lifecycle_actions("paused", false, false);
        assert!(!paused.can_interrupt_and_pause);
        assert!(paused.can_resume);
        assert!(paused.can_verify);
        assert!(paused.can_cancel);
        assert!(!paused.can_archive);

        let failed = derive_task_lifecycle_actions("failed", false, false);
        assert!(failed.can_retry);
        assert!(failed.can_verify);
        assert!(failed.can_archive);
        assert!(!failed.can_cancel);

        let archived = derive_task_lifecycle_actions("done", true, false);
        assert!(archived.can_restore);
        assert!(!archived.can_archive);
        assert!(archived.can_verify);

        // Turn in flight makes even done task active
        let in_flight = derive_task_lifecycle_actions("done", false, true);
        assert!(in_flight.is_active);
        assert!(in_flight.can_interrupt_and_pause);
        assert!(!in_flight.can_archive);
    }

    #[test]
    fn header_and_steer_and_digest_formatters() {
        assert_eq!(task_mode_label_zh("autonomy"), "自主闭环");
        assert_eq!(task_mode_label_zh("workflow"), "工作流 DAG");
        assert_eq!(task_mode_label_zh("session"), "会话模式");
        assert_eq!(task_mode_label_zh("custom"), "custom");

        assert_eq!(
            format_task_header_meta(2, 4, 0.125, Some(5.0), "worktree", 3),
            "尝试 2/4 · $0.125 / $5.00 · 隔离 worktree · 队列 3"
        );
        assert_eq!(
            format_task_header_meta(1, 3, 0.0, None, "in-place", 0),
            "尝试 1/3 · $0.000 · 隔离 in-place · 队列 0"
        );

        assert_eq!(
            format_steer_queue_status(true, 2),
            "Turn 进行中 · 队列 2 条"
        );
        assert_eq!(
            format_steer_queue_status(false, 0),
            "会话空闲 · 发送将开启新轮次"
        );

        assert_eq!(short_digest(""), "无摘要");
        assert_eq!(short_digest("abcdef0123456789"), "abcdef012345");
    }

    #[test]
    fn usage_spend_tokens_and_context_meter_formatters() {
        assert_eq!(format_tokens(0), "0 tok");
        assert_eq!(format_tokens(850), "850 tok");
        assert_eq!(format_tokens(12_340), "12.3k tok");
        assert_eq!(format_tokens(1_250_000), "1.25M tok");

        assert_eq!(
            format_spend_workspace(0.125, Some(5.0), true),
            "$0.125 / $5.00"
        );
        assert_eq!(format_spend_workspace(0.0, None, true), "$0.000");
        assert_eq!(format_spend_workspace(0.0, None, false), "N/A");
        assert_eq!(format_spend_workspace(0.0, Some(2.5), false), "N/A / $2.50");

        assert_eq!(format_spend_compact(0.125, true, 2), "$0.12");
        assert_eq!(format_spend_compact(0.125, true, 3), "$0.125");
        assert_eq!(format_spend_compact(0.0, false, 2), "—");
        assert_eq!(format_spend_compact(0.0, false, 3), "—");

        assert_eq!(
            format_task_header_usage_meta(2, 4, 0.125, Some(5.0), true, 12_500, "worktree", 1),
            "尝试 2/4 · $0.125 / $5.00 · 12.5k tok · 隔离 worktree · 队列 1"
        );
        assert_eq!(
            format_task_header_usage_meta(1, 3, 0.0, None, false, 420, "in-place", 0),
            "尝试 1/3 · N/A · 420 tok · 隔离 in-place · 队列 0"
        );

        assert_eq!(format_context_meter(None, Some(200_000)), None);
        assert_eq!(format_context_meter(Some(1000), None), None);
        assert_eq!(format_context_meter(Some(1000), Some(0)), None);

        let normal = format_context_meter(Some(53_000), Some(200_000)).unwrap();
        assert_eq!(normal.label, "上下文 53.0k / 200.0k (27%)");
        assert_eq!(normal.percent, 27);
        assert!(!normal.is_warning);

        let warn_exact = format_context_meter(Some(160_000), Some(200_000)).unwrap();
        assert_eq!(warn_exact.label, "上下文 160.0k / 200.0k (80%)");
        assert_eq!(warn_exact.percent, 80);
        assert!(warn_exact.is_warning);

        let warn_high = format_context_meter(Some(184_000), Some(200_000)).unwrap();
        assert_eq!(warn_high.percent, 92);
        assert!(warn_high.is_warning);
    }

    #[test]
    fn derive_gate_input_spec_handles_verify_secret_multiline_and_prefill() {
        let vr = derive_gate_input_spec("verify_required", None, None, None);
        assert!(vr.is_multiline);
        assert!(!vr.is_secret);
        assert_eq!(vr.label, "补充验收命令");
        assert_eq!(vr.height, 54.0);

        let secret = derive_gate_input_spec("input_request", Some(true), Some(true), Some("x"));
        assert!(secret.is_secret);
        assert!(!secret.is_multiline);
        assert!(!secret.use_prefill);
        assert_eq!(secret.height, 36.0);

        let multi = derive_gate_input_spec("input_request", Some(false), Some(true), Some("hi"));
        assert!(!multi.is_secret);
        assert!(multi.is_multiline);
        assert!(multi.use_prefill);
        assert_eq!(multi.placeholder, "输入回复文本（留空则使用预填内容）");
        assert_eq!(multi.height, 72.0);
    }

    #[test]
    fn timeline_glyph_tool_badge_scroll_dag_and_verification_vms() {
        assert_eq!(timeline_event_glyph("done", "ok"), "✓");
        assert_eq!(timeline_event_glyph("rewind", "info"), "↺");
        assert_eq!(timeline_event_glyph("verify", "ok"), "✓");
        assert_eq!(timeline_event_glyph("verify", "bad"), "✕");
        assert_eq!(timeline_event_glyph("error", "bad"), "!");
        assert_eq!(timeline_event_glyph("gate", "warn"), "◆");
        assert_eq!(timeline_event_glyph("other", "info"), "•");

        let running = derive_tool_status_badge("running", "tool");
        assert_eq!((running.label, running.tone), ("运行中", "accent"));
        let failed = derive_tool_status_badge("done", "tool_err");
        assert_eq!((failed.label, failed.tone), ("失败", "bad"));
        let ok = derive_tool_status_badge("done", "tool");
        assert_eq!((ok.label, ok.tone), ("完成", "ok"));

        assert!(should_auto_scroll_timeline("t1", 10, 5, "t2", 1, 1));
        assert!(should_auto_scroll_timeline("t1", 10, 5, "t1", 11, 6));
        assert!(!should_auto_scroll_timeline("t1", 10, 5, "t1", 10, 6));

        let dag_running = derive_dag_node_actions("running", true, true);
        assert!(dag_running.can_steer_child);
        assert!(!dag_running.can_edit);
        assert!(!dag_running.can_retry);
        assert!(!dag_running.can_remove);

        let dag_failed = derive_dag_node_actions("failed", true, false);
        assert!(!dag_failed.can_steer_child);
        assert!(dag_failed.can_edit);
        assert!(dag_failed.can_retry);
        assert!(dag_failed.can_remove);

        let v_pass = derive_verification_card_vm(
            2,
            "passed",
            "",
            "",
            &["cargo fmt".into(), "cargo test".into()],
        );
        assert!(v_pass.passed);
        assert_eq!(v_pass.title, "第 2 次验收 · 通过");
        assert_eq!(v_pass.summary, "passed");
        assert_eq!(v_pass.commands_joined, "cargo fmt && cargo test");

        let plan_gate_spec = derive_gate_input_spec("plan_approval", None, None, None);
        assert!(!plan_gate_spec.is_secret);
        assert!(plan_gate_spec.is_multiline);
        assert!(plan_gate_spec.label.contains("修改计划"));
    }

    #[test]
    fn model_reasoning_badge_and_presets() {
        assert_eq!(format_model_reasoning_badge(None, None), None);
        assert_eq!(
            format_model_reasoning_badge(Some(""), Some("default")),
            None
        );
        assert_eq!(
            format_model_reasoning_badge(Some("gpt-5.3-codex"), Some("high")),
            Some("gpt-5.3-codex · high".to_string())
        );
        assert_eq!(
            format_model_reasoning_badge(Some("sonnet"), Some("default")),
            Some("sonnet".to_string())
        );
        assert_eq!(
            format_model_reasoning_badge(None, Some("medium")),
            Some("thinking:medium".to_string())
        );

        let codex = model_presets_for_driver("codex-acp");
        assert_eq!(codex[0].0, "");
        assert!(codex.iter().any(|(id, _)| id == "gpt-5.3-codex"));
        let claude = model_presets_for_driver("claude-code-acp");
        assert!(claude.iter().any(|(id, _)| id == "sonnet"));
        let omp = model_presets_for_driver("omp-rpc");
        assert!(
            omp.iter()
                .any(|(id, _)| id == "anthropic/claude-sonnet-4-5")
        );
    }
}
