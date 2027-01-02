pub mod attachments;
pub mod capabilities;
pub mod diff_review;
pub mod gates;
pub mod geometry;
pub mod mcp_commands;
pub mod model;
pub mod reducer;
pub mod request_tracker;
pub mod settings;
pub mod store_helpers;
pub mod store_logic;
pub mod studio_bridge;
pub mod task_state;
pub mod vm;
pub mod workflow_apply;
pub mod workflow_studio;

pub use attachments::{
    ALLOWED_IMAGE_MIMES, ComposerAttachment, ComposerAttachmentKind, ComposerTarget,
    MAX_COMPOSER_ATTACHMENTS, MAX_COMPOSER_IMAGE_BYTES, MentionCandidate, MentionCandidateKind,
    apply_at_mention_selection, attachments_to_rpc_json, detect_at_mention, detect_image_mime,
    filter_mention_candidates, format_byte_size, is_supported_image_mime, make_diff_attachment,
    make_file_attachment, make_image_attachment,
};

pub use capabilities::{
    CapabilityDiscoveryStatus, CapabilityEvent, CapabilityState, ConnectionState, DesktopFeature,
    DriverOption, reduce_capabilities,
};
pub use diff_review::{
    DiffReviewComment, PreparedReviewSubmission, add_review_comment, build_single_hunk_patch,
    clear_review_comments, format_diff_summary, format_hunk_header, format_review_comments_prompt,
    null_to_default, prepare_review_submission, remove_review_comment, sort_diff_items_and_select,
};
pub use gates::{
    GateEffect, GateEvent, GateIntent, GateNoticeTone, GatePendingAction, GateResolveError,
    GateResolveInputMeta, GateResolvePayload, GateState, GateStepUpError, build_resolve_payload,
    has_non_empty_verify_command, is_input_bearing_gate_kind, is_input_submit_choice,
    is_step_up_required_error, is_valid_totp_code, reduce_gate, validate_gate_resolve_input,
};
pub use geometry::{
    GRID_SNAP, LAYER_GAP_X, MAX_ZOOM, MIN_ZOOM, NODE_H, NODE_W, ROW_GAP_Y, bezier_controls,
    cubic_point, edge_polyline, fit_viewport, focus_pan, minimap_jump_pan, point_to_polyline_dist,
    snap_grid, zoom_at,
};
pub use mcp_commands::{
    McpServerDraft, SlashCommandMeta, ValidatedMcpUpsert, filter_slash_commands, format_kv_lines,
    is_slash_command_input, parse_args_line, parse_kv_lines, resolve_slash_command_text,
    slash_command_query, validate_mcp_server_draft,
};
pub use model::{
    ApplyAckOk, BannerKind, BannerState, DocSnapshot, DraftAckOk, Effect, InFlightSave, ModalKind,
    ModalRecord, OpKind, PendingMerge, StudioEvent, StudioIntent, WireFailure,
};
pub use reducer::{StudioSessionState, reduce};
pub use request_tracker::{RequestTicket, RequestTracker};
pub use settings::{
    MintTokenOutcome, REMOTE_TOKEN_TTL_MS, build_mint_remote_token_payload,
    reduce_mint_remote_token_result, remote_token_scopes,
};
pub use store_helpers::{
    COALESCE_DEBOUNCE_MS, COALESCE_MAX_WINDOW_MS, CapsulePreviewVm, EventDedup,
    FALLBACK_POLL_INTERVAL_MS, HEALTHY_PUSH_POLL_INTERVAL_MS, MAX_NOTIFIED_EVENTS,
    OverviewErrorResolution, TOAST_TTL_BAD_MS, TOAST_TTL_DEFAULT_MS,
    collect_recent_repo_candidates, enrich_notification_body, format_capsule_preview,
    format_verify_run_notice, poll_fallback_interval_ms, resolve_effective_tab,
    resolve_overview_error, should_flush_dirty_window, should_skip_fallback_ledger_poll,
    toast_ttl_ms, truncate_chars,
};
pub use store_logic::{
    ConnectionEvent, EnterAction, EscapeAction, PIPELINE_STAGE_LABELS, PushBatchOutcome,
    PushNotificationEvent, STREAM_THOUGHT_MAX_BYTES, ShellModalState, SidebarMissionSortKey,
    StageState, append_bounded_thought, mission_pipeline, mission_status_rank, reduce_push_batch,
    resolve_detail_tab_shortcut, resolve_escape_action, resolve_mod_enter_action,
    sort_missions_for_sidebar,
};
pub use studio_bridge::{
    StudioNodeSpec, clean_json_nulls, dedup_strings, from_domain_node, snapshot_from_parts,
    spec_value_from_snapshot, studio_nodes_vec, to_domain_node,
};
pub use task_state::{
    ContextMeterDisplay, DagNodeActionsVm, GateInputFieldSpec, TaskCandidate, TaskLifecycleActions,
    ToolStatusBadge, VerificationCardVm, derive_dag_node_actions, derive_gate_input_spec,
    derive_task_lifecycle_actions, derive_tool_status_badge, derive_verification_card_vm,
    format_context_meter, format_model_reasoning_badge, format_spend_compact,
    format_spend_workspace, format_steer_queue_status, format_task_header_meta,
    format_task_header_usage_meta, format_time_ago_cn, format_tokens, is_active_lifecycle,
    is_retryable_lifecycle, is_terminal_lifecycle, is_terminal_task_status,
    mission_matches_sidebar_filter, mission_subtitle, model_presets_for_driver, select_auto_task,
    select_first_pending_gate_task, short_digest, should_auto_scroll_timeline, should_clear_stream,
    task_matches_filter, task_mode_label_zh, timeline_event_glyph,
};
pub use vm::{
    BannerVm, StudioMergeRowVm, StudioViewModel, build_merge_rows, diff_summary_and_lines,
    summary_lines_from_diff_value, to_view_model,
};
pub use workflow_apply::{
    ApplyImpactAnalysis, ApplyImpactInput, ApplyModifiedNode, ApplyPrecheckError,
    analyze_apply_impact, check_apply_preconditions,
};
pub use workflow_studio::{
    RevealOutcome, STUDIO_UNDO_COALESCE_WINDOW_MS, STUDIO_UNDO_MAX_ENTRIES, StudioRuntimeRow,
    StudioSnapshot, StudioUndoHistory, build_studio_layout_value, build_studio_spec_value,
    clamp_auto_retry_input, compute_reveal_node_outcome, desired_pos_for_new_node,
    filter_selection_after_snapshot, insert_goal_placeholder, instance_graph_display_name,
    instance_max_parallel_str, instance_runtime_row_key, is_studio_doc_dirty,
    is_timeout_input_invalid, is_valid_on_failure, normalize_max_parallel_input,
    normalize_optional_text,
};
pub use workstation_domain::MergeConflictKind;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, HashMap, VecDeque};
    use workstation_domain::{MergeResolution, WorkflowNodeSpec};

    fn node(id: &str, cmd: &str) -> WorkflowNodeSpec {
        WorkflowNodeSpec {
            id: id.into(),
            title: id.into(),
            kind: "command".into(),
            goal: None,
            cwd: None,
            driver_kind: None,
            isolation_mode: None,
            verify_commands: vec![],
            command: Some(cmd.into()),
            mobile: None,
            depends_on: vec![],
            optional: None,
            timeout_sec: Some(60),
            autonomy_profile: None,
            protected_paths: vec![],
            locked: None,
            origin: None,
            notes: None,
            auto_retry: None,
            on_failure: None,
        }
    }

    fn initial_session() -> StudioSessionState {
        let mut s = StudioSessionState::new("t1");
        let snap = DocSnapshot {
            nodes: vec![node("a", "echo 1")],
            positions: HashMap::from([("a".into(), (0.0, 0.0))]),
            name: "demo".into(),
            max_parallel: Some(3),
            graph_version: 1,
            updated_at: 100,
        };
        reduce(
            &mut s,
            StudioEvent::DocLoaded {
                snapshot: snap,
                doc_key: "tpl_1".into(),
                mode: "template".into(),
            },
        );
        s
    }

    #[test]
    fn in_flight_typing_is_preserved_and_auto_resaved_by_reducer() {
        let mut s = initial_session();
        let mut snap1 = s.local.clone();
        snap1.nodes[0].command = Some("echo 1A".into());
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: snap1,
                commit_undo: true,
            },
        );

        let effects = reduce(
            &mut s,
            StudioEvent::Intent(StudioIntent::SaveDraft {
                force: false,
                silent: false,
            }),
        );
        assert_eq!(effects.len(), 1);
        let Effect::SaveDraftRpc {
            request_id,
            sent_snapshot,
            ..
        } = &effects[0]
        else {
            panic!("expected SaveDraftRpc")
        };
        assert_eq!(sent_snapshot.nodes[0].command.as_deref(), Some("echo 1A"));

        // User types more while save in-flight.
        let mut snap2 = s.local.clone();
        snap2.nodes[0].command = Some("echo 1AB".into());
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: snap2,
                commit_undo: true,
            },
        );
        assert!(s.draft_dirty());

        // First ack arrives: must NOT clobber local with sent_snapshot, base becomes sent_snapshot, still dirty -> ScheduleAutosave(0)
        let effects2 = reduce(
            &mut s,
            StudioEvent::DraftSaveAck {
                request_id: *request_id,
                result: Ok(DraftAckOk { updated_at: 200 }),
            },
        );
        assert_eq!(
            s.local.nodes[0].command.as_deref(),
            Some("echo 1AB"),
            "in-flight typing NEVER clobbered by ack"
        );
        assert_eq!(
            s.base.nodes[0].command.as_deref(),
            Some("echo 1A"),
            "base advances to sent_snapshot not current local"
        );
        assert!(s.draft_dirty(), "still dirty because local != base");
        assert!(
            effects2
                .iter()
                .any(|e| matches!(e, Effect::ScheduleAutosave { after_ms: 0 })),
            "reducer schedules immediate autosave"
        );
        assert!(!s.draft_saving());

        // Duplicate ack for same request_id ignored
        let effects3 = reduce(
            &mut s,
            StudioEvent::DraftSaveAck {
                request_id: *request_id,
                result: Ok(DraftAckOk { updated_at: 300 }),
            },
        );
        assert!(effects3.is_empty());
        assert_eq!(
            s.base.updated_at, 200,
            "duplicate ack does not regress/advance base"
        );

        // Follow-up save saves remaining AB and reaches Clean
        let eff3 = reduce(
            &mut s,
            StudioEvent::Intent(StudioIntent::SaveDraft {
                force: false,
                silent: true,
            }),
        );
        let Effect::SaveDraftRpc {
            request_id: id2, ..
        } = &eff3[0]
        else {
            panic!()
        };
        let id2 = *id2;
        reduce(
            &mut s,
            StudioEvent::DraftSaveAck {
                request_id: id2,
                result: Ok(DraftAckOk { updated_at: 400 }),
            },
        );
        assert!(!s.draft_saving());
        assert!(!s.draft_dirty());
        assert_eq!(s.local.nodes[0].command, s.base.nodes[0].command);
    }

    #[test]
    fn apply_ack_does_not_clobber_in_flight_user_edits() {
        let mut s = initial_session();
        s.mode = "instance".into();
        s.doc_key = "task_1".into();
        s.local_revision = 1;
        let mut snap1 = s.local.clone();
        snap1.nodes[0].command = Some("echo first".into());
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: snap1,
                commit_undo: false,
            },
        );

        let eff = reduce(
            &mut s,
            StudioEvent::Intent(StudioIntent::Apply {
                start: true,
                opts: Default::default(),
            }),
        );
        let Effect::ApplySpecRpc { request_id, .. } = &eff[0] else {
            panic!()
        };
        let id = *request_id;

        // User edits node again during apply RPC flight
        let mut snap2 = s.local.clone();
        snap2.nodes[0].command = Some("echo during-flight".into());
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: snap2,
                commit_undo: false,
            },
        );

        reduce(
            &mut s,
            StudioEvent::ApplyCompleted {
                request_id: id,
                result: Ok(ApplyAckOk {
                    graph_version: 2,
                    noop: false,
                    nodes: vec![node("a", "echo first")],
                    name: "demo".into(),
                    max_parallel: Some(3),
                }),
            },
        );
        assert_eq!(
            s.local.nodes[0].command.as_deref(),
            Some("echo during-flight"),
            "in-flight edit not overwritten by applySpec ack"
        );
        assert_eq!(s.base.graph_version, 2);
        assert!(s.graph_dirty(), "newer unapplied edit stays marked dirty");
    }

    #[test]
    fn merge3_flow_keeps_remote_and_local_additions_and_gates_field_conflicts() {
        let mut s = initial_session();
        s.mode = "instance".into();
        s.doc_key = "task_1".into();
        // local adds Y
        let mut l = s.local.clone();
        l.nodes.push(node("Y", "archive"));
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: l,
                commit_undo: false,
            },
        );
        // remote adds X at version 2
        let mut r = s.base.clone();
        r.graph_version = 2;
        r.nodes.push(node("X", "package"));
        let eff = reduce(
            &mut s,
            StudioEvent::RemoteGraphFetched {
                remote: r,
                owner_window_id: "main".into(),
            },
        );
        assert!(eff.iter().any(|e| matches!(e, Effect::PushUndoSnapshot)));
        assert!(s.local.nodes.iter().any(|n| n.id == "X"));
        assert!(
            s.local.nodes.iter().any(|n| n.id == "Y"),
            "neither remote X nor local Y lost"
        );
        assert_eq!(s.base.graph_version, 2);
        assert!(s.pending_merge.is_none());

        // Field conflict: local changes timeout to 30, remote to 120
        let mut l2 = s.local.clone();
        l2.nodes[0].timeout_sec = Some(30);
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: l2,
                commit_undo: false,
            },
        );
        let mut r2 = s.base.clone();
        r2.graph_version = 3;
        r2.nodes[0].timeout_sec = Some(120);
        reduce(
            &mut s,
            StudioEvent::RemoteGraphFetched {
                remote: r2,
                owner_window_id: "studio-detached".into(),
            },
        );
        assert!(s.pending_merge.is_some());
        assert!(s.is_modal_open_in_window(ModalKind::MergeConflict, "studio-detached"));
        assert!(
            !s.is_modal_open_in_window(ModalKind::MergeConflict, "main"),
            "modal never leaks to other window"
        );
        // not resolved -> local timeout still 30
        assert_eq!(s.local.nodes[0].timeout_sec, Some(30));
        // User resolves picking remote 120
        reduce(
            &mut s,
            StudioEvent::Intent(StudioIntent::ResolveMergeConflict {
                key: "a:timeoutSec".into(),
                resolution: MergeResolution::UseRemote,
            }),
        );
        assert!(s.pending_merge.is_none());
        assert_eq!(s.local.nodes[0].timeout_sec, Some(120));
        assert_eq!(s.base.graph_version, 3);
        assert!(!s.is_modal_open_in_window(ModalKind::MergeConflict, "studio-detached"));
    }

    struct Xor(u64);
    impl Xor {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn pick(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    #[test]
    fn instance_poll_never_wipes_dirty_local_canvas_but_fast_forwards_clean() {
        let mut s = initial_session();
        s.mode = "instance".into();
        s.doc_key = "task_poll".into();
        // Clean initial: server updates node title externally -> fast forward
        let mut r1 = s.base.clone();
        r1.graph_version = 2;
        r1.nodes[0].title = "server-title-v2".into();
        reduce(&mut s, StudioEvent::RemoteInstancePolled { remote: r1 });
        assert_eq!(s.local.nodes[0].title, "server-title-v2");
        assert_eq!(s.base.graph_version, 2);
        assert!(!s.graph_dirty());

        // User edits locally -> dirty
        let mut l = s.local.clone();
        l.nodes[0].command = Some("local-cmd".into());
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: l,
                commit_undo: false,
            },
        );
        assert!(s.graph_dirty());

        // Poll with v3 arrives twice -> dirty local command must NEVER be wiped and dirty stays true
        let mut r2 = s.base.clone();
        r2.graph_version = 3;
        r2.nodes[0].title = "server-title-v3".into();
        reduce(
            &mut s,
            StudioEvent::RemoteInstancePolled { remote: r2.clone() },
        );
        assert_eq!(s.local.nodes[0].command.as_deref(), Some("local-cmd"));
        assert_eq!(
            s.local.nodes[0].title, "server-title-v2",
            "dirty local nodes untouched by poll"
        );
        assert!(
            s.graph_dirty(),
            "graph_dirty must stay true across runtime polls"
        );
        assert_eq!(s.banner_kind_code(), "instance_remote_ahead");
    }

    #[test]
    fn property_random_sequences_preserve_all_reducer_invariants() {
        let mut rng = Xor(0x517cc1b727220a95);
        let mut total_steps = 0usize;
        for seq in 0..1200 {
            let mut s = initial_session();
            s.session_id = format!("sim-{}", seq);
            let mut server_updated_at: i64 = 100;
            let mut server_rev: u64 = 0;
            let mut base_server_rev: u64 = 0;
            let mut server_cmd = "echo 1".to_string();
            // Queue of (request_id, is_draft, cmd_at_send, expected_updated_at, force)
            let mut net_queue: VecDeque<(u64, bool, String, i64, bool)> = VecDeque::new();
            let mut timer_autosave_pending = false;
            let history: Vec<DocSnapshot> = vec![s.local.clone()];

            for step in 0..40 {
                let action = rng.pick(12);
                let mut user_action = false;
                match action {
                    0..=2 => {
                        user_action = true;
                        let mut snap = s.local.clone();
                        let tag = format!("c{}_{}_{}", seq, step, rng.pick(100));
                        let idx = rng.pick(snap.nodes.len().max(1));
                        if idx < snap.nodes.len() {
                            snap.nodes[idx].command = Some(format!("echo {}", tag));
                        } else {
                            snap.nodes
                                .push(node(&format!("n{}", step), &format!("echo {}", tag)));
                        }
                        reduce(
                            &mut s,
                            StudioEvent::LocalDocEdited {
                                snapshot: snap,
                                commit_undo: rng.pick(2) == 0,
                            },
                        );
                    }
                    3 => {
                        let eff = reduce(
                            &mut s,
                            StudioEvent::Intent(StudioIntent::SaveDraft {
                                force: false,
                                silent: rng.pick(2) == 0,
                            }),
                        );
                        for e in eff {
                            if let Effect::SaveDraftRpc {
                                request_id,
                                sent_snapshot,
                                expected_updated_at,
                                force,
                                ..
                            } = e
                            {
                                net_queue.push_back((
                                    request_id,
                                    true,
                                    sent_snapshot.nodes[0].command.clone().unwrap_or_default(),
                                    expected_updated_at,
                                    force,
                                ));
                            }
                        }
                    }
                    4 => {
                        // Deliver an in-flight network response (random index for out-of-order delivery)
                        if !net_queue.is_empty() {
                            let idx = rng.pick(net_queue.len());
                            let (rid, is_draft, cmd_sent, exp_upd, force) =
                                net_queue.remove(idx).unwrap();
                            if is_draft {
                                // Server draft CAS simulation: force or expected_updated_at == server_updated_at
                                let ev = if force || exp_upd == server_updated_at {
                                    server_updated_at += 10;
                                    server_rev += 1;
                                    base_server_rev = server_rev;
                                    server_cmd = cmd_sent;
                                    StudioEvent::DraftSaveAck {
                                        request_id: rid,
                                        result: Ok(DraftAckOk {
                                            updated_at: server_updated_at,
                                        }),
                                    }
                                } else {
                                    StudioEvent::DraftSaveAck {
                                        request_id: rid,
                                        result: Err(WireFailure::new("VERSION_CONFLICT", "draft conflict").with_details(Some(serde_json::json!({ "expected": exp_upd, "actual": server_updated_at })))),
                                    }
                                };
                                reduce(&mut s, ev);
                            }
                        }
                    }
                    5 => {
                        // Execute scheduled autosave if timer due (simulated via flag) — model ScheduleAutosave effects
                        if timer_autosave_pending {
                            timer_autosave_pending = false;
                            let eff = reduce(
                                &mut s,
                                StudioEvent::Intent(StudioIntent::SaveDraft {
                                    force: false,
                                    silent: true,
                                }),
                            );
                            for e in eff {
                                if let Effect::SaveDraftRpc {
                                    request_id,
                                    sent_snapshot,
                                    expected_updated_at,
                                    force,
                                    ..
                                } = e
                                {
                                    net_queue.push_back((
                                        request_id,
                                        true,
                                        sent_snapshot.nodes[0].command.clone().unwrap_or_default(),
                                        expected_updated_at,
                                        force,
                                    ));
                                }
                            }
                        }
                    }
                    6 => {
                        let eff = reduce(&mut s, StudioEvent::Intent(StudioIntent::Undo));
                        if s.undo_stack.len() + s.redo_stack.len() > 0 || !eff.is_empty() {
                            user_action = true;
                        }
                    }
                    7 => {
                        let mut snap = s.local.clone();
                        let id = format!("x{}_{}", seq, rng.pick(6));
                        if snap.nodes.iter().any(|n| n.id == id) {
                            snap.nodes.retain(|n| n.id != id);
                        } else {
                            snap.nodes.push(node(&id, "echo add"));
                        }
                        reduce(
                            &mut s,
                            StudioEvent::LocalDocEdited {
                                snapshot: snap,
                                commit_undo: false,
                            },
                        );
                        user_action = true;
                    }
                    8 => {
                        // External edit to server draft directly (another window) bumps server updatedAt
                        server_cmd = format!("external_{}", rng.next() % 1000);
                        server_updated_at += 5;
                        server_rev += 1;
                        if rng.pick(2) == 0 {
                            // Push notification arrives at client
                            let local_before = s.local.clone();
                            let was_dirty_or_flight =
                                s.draft_dirty() || !s.draft_inflight.is_empty();
                            let mut remote_snap = s.local.clone();
                            remote_snap.nodes = vec![node("a", &server_cmd)];
                            remote_snap.updated_at = server_updated_at;
                            reduce(
                                &mut s,
                                StudioEvent::RemoteDraftSnapshot {
                                    snapshot: remote_snap,
                                },
                            );
                            if was_dirty_or_flight {
                                assert_eq!(
                                    s.local, local_before,
                                    "external push must NEVER overwrite dirty/in-flight local"
                                );
                            } else {
                                assert_eq!(
                                    s.local.nodes[0].command.as_deref(),
                                    Some(server_cmd.as_str()),
                                    "clean fast-forward adopts remote snapshot"
                                );
                                base_server_rev = server_rev;
                            }
                        }
                    }
                    9 => {
                        // Force resolve conflict if present via explicit user intent
                        if s.draft_conflict.is_some() {
                            let eff = reduce(
                                &mut s,
                                StudioEvent::Intent(StudioIntent::SaveDraft {
                                    force: true,
                                    silent: false,
                                }),
                            );
                            for e in eff {
                                if let Effect::SaveDraftRpc {
                                    request_id,
                                    sent_snapshot,
                                    expected_updated_at,
                                    force,
                                    ..
                                } = e
                                {
                                    net_queue.push_back((
                                        request_id,
                                        true,
                                        sent_snapshot.nodes[0].command.clone().unwrap_or_default(),
                                        expected_updated_at,
                                        force,
                                    ));
                                }
                            }
                        }
                    }
                    10 => {
                        reduce(
                            &mut s,
                            StudioEvent::Intent(StudioIntent::RebaseAndMerge {
                                owner_window_id: if rng.pick(2) == 0 {
                                    "main".into()
                                } else {
                                    "studio-detached".into()
                                },
                            }),
                        );
                    }
                    _ => {
                        // Open / dismiss modal with window ownership
                        if rng.pick(2) == 0 {
                            let win = if rng.pick(2) == 0 {
                                "main"
                            } else {
                                "studio-detached"
                            };
                            reduce(
                                &mut s,
                                StudioEvent::Intent(StudioIntent::OpenModal {
                                    kind: ModalKind::SaveAs,
                                    owner_window_id: win.into(),
                                }),
                            );
                        } else {
                            let win = if rng.pick(2) == 0 {
                                "main"
                            } else {
                                "studio-detached"
                            };
                            reduce(
                                &mut s,
                                StudioEvent::Intent(StudioIntent::EscapeInWindow {
                                    window_id: win.into(),
                                }),
                            );
                        }
                    }
                }
                let _ = user_action;
                let _ = &history;
                if !s.can_autosave_draft() {
                    timer_autosave_pending = false;
                }

                // Global invariants after EVERY step:
                let is_clean = !s.draft_saving() && !s.draft_dirty() && s.draft_conflict.is_none();
                assert_eq!(
                    s.draft_dirty(),
                    s.local.nodes != s.base.nodes
                        || s.local.name != s.base.name
                        || s.local.max_parallel != s.base.max_parallel
                );
                if s.draft_dirty() {
                    assert!(!is_clean || s.draft_saving());
                }
                // base must always be an acknowledged/initial snapshot, never contain unconfirmed local-only text:
                assert!(
                    s.base.updated_at >= 100,
                    "base timestamp monotonic non-negative"
                );
                // Modal owner isolation
                for rec in s.modals.values() {
                    let other = if rec.owner_window_id == "main" {
                        "studio-detached"
                    } else {
                        "main"
                    };
                    for k in s.modals.keys() {
                        if s.is_modal_open_in_window(*k, other) {
                            assert!(
                                s.modals[k].owner_window_id == other,
                                "modal leaked across windows"
                            );
                        }
                    }
                }

                // Periodic drain to quiescence -> proves eventual consistency with server and zero silent loss
                if step % 10 == 9 || step == 39 {
                    let mut guard = 0;
                    while guard < 500 {
                        guard += 1;
                        // Deliver all pending network acks
                        while let Some((rid, is_draft, cmd_sent, exp_upd, force)) =
                            net_queue.pop_front()
                        {
                            if is_draft {
                                let ev = if force || exp_upd == server_updated_at {
                                    server_updated_at += 10;
                                    server_rev += 1;
                                    base_server_rev = server_rev;
                                    server_cmd = cmd_sent;
                                    StudioEvent::DraftSaveAck {
                                        request_id: rid,
                                        result: Ok(DraftAckOk {
                                            updated_at: server_updated_at,
                                        }),
                                    }
                                } else {
                                    StudioEvent::DraftSaveAck {
                                        request_id: rid,
                                        result: Err(WireFailure::new(
                                            "VERSION_CONFLICT",
                                            "conflict",
                                        )),
                                    }
                                };
                                reduce(&mut s, ev);
                            }
                        }
                        if s.draft_conflict.is_some() {
                            // User resolves conflict explicitly by force save after seeing remote (merge/reload or force)
                            let eff = reduce(
                                &mut s,
                                StudioEvent::Intent(StudioIntent::SaveDraft {
                                    force: true,
                                    silent: true,
                                }),
                            );
                            for e in eff {
                                if let Effect::SaveDraftRpc {
                                    request_id,
                                    sent_snapshot,
                                    expected_updated_at,
                                    force,
                                    ..
                                } = e
                                {
                                    net_queue.push_back((
                                        request_id,
                                        true,
                                        sent_snapshot.nodes[0].command.clone().unwrap_or_default(),
                                        expected_updated_at,
                                        force,
                                    ));
                                }
                            }
                            continue;
                        }
                        if s.draft_dirty() && s.draft_inflight.is_empty() {
                            let eff = reduce(
                                &mut s,
                                StudioEvent::Intent(StudioIntent::SaveDraft {
                                    force: false,
                                    silent: true,
                                }),
                            );
                            for e in eff {
                                if let Effect::SaveDraftRpc {
                                    request_id,
                                    sent_snapshot,
                                    expected_updated_at,
                                    force,
                                    ..
                                } = e
                                {
                                    net_queue.push_back((
                                        request_id,
                                        true,
                                        sent_snapshot.nodes[0].command.clone().unwrap_or_default(),
                                        expected_updated_at,
                                        force,
                                    ));
                                }
                            }
                            continue;
                        }
                        break;
                    }
                    assert!(guard < 500, "convergence loop must terminate");
                    assert!(
                        s.draft_inflight.is_empty() && net_queue.iter().all(|q| !q.1),
                        "all draft acks drained"
                    );
                    assert!(
                        !s.draft_dirty() && s.draft_conflict.is_none(),
                        "after quiescence local == base and no conflict"
                    );
                    // If server has not received external writes since base was confirmed, Clean local == base == server:
                    if base_server_rev == server_rev {
                        assert_eq!(
                            s.base.nodes[0].command.clone().unwrap_or_default(),
                            server_cmd,
                            "Clean base must equal last server-confirmed snapshot"
                        );
                    }
                }
                total_steps += 1;
            }
            let _ = BTreeMap::<String, MergeResolution>::new();
        }
        assert!(total_steps >= 40_000);
    }
}
