use crate::state::*;
use workstation_desktop_core::{TaskCandidate, select_first_pending_gate_task};

impl Store {
    pub fn set_dock_badge(&self, count: usize) {
        self.infra.notifier.set_dock_badge(count);
    }

    pub(in super::super) fn enrich_notification_body(
        ov: &Overview,
        ev: &crate::store_logic::PushNotificationEvent,
    ) -> String {
        let gate_title = if !ev.gate_id.is_empty() {
            ov.open_gates
                .iter()
                .find(|g| g.id == ev.gate_id)
                .map(|g| g.title.as_str())
        } else {
            None
        };
        let mission_title = if !ev.task_id.is_empty() {
            ov.missions
                .iter()
                .find(|m| m.id == ev.task_id)
                .map(|m| m.title.as_str())
        } else {
            None
        };
        workstation_desktop_core::enrich_notification_body(
            &ev.reason,
            gate_title,
            mission_title,
            &ev.body,
        )
    }

    pub fn jump_to_first_pending_gate(&self) {
        let ov = self.nav.overview.get();
        let candidates: Vec<TaskCandidate> = ov
            .missions
            .iter()
            .map(|m| TaskCandidate {
                id: m.id.clone(),
                status: m.status.clone(),
                archived: m.archived_at.is_some(),
            })
            .collect();
        let open_gate_task_ids: Vec<Option<String>> =
            ov.open_gates.iter().map(|g| g.task_id.clone()).collect();
        if let Some(id) = select_first_pending_gate_task(&candidates, &open_gate_task_ids) {
            self.select_task(&id);
        }
    }

    pub fn open_gate_in_workspace(&self, task_id: &str, gate_id: &str) {
        if task_id.is_empty() {
            return;
        }
        self.select_task(task_id);
        self.gates.focused_gate_id.set(gate_id.to_string());
    }

    pub fn select_task(&self, task_id: &str) {
        if task_id.is_empty() {
            return;
        }
        self.mission.highlighted_event_seq.set(0);
        self.gates.focused_gate_id.set(String::new());
        self.nav.selected_id.set(task_id.to_string());
        self.nav.active_tab.set("task".to_string());
        self.mission.detail_tab.set("session".to_string());
        self.mission.stream_text.set(String::new());
        self.mission.stream_thought.set(String::new());
        self.capsule.capsule_md.set(String::new());
        self.capsule.capsule_meta.set(String::new());
        self.diff.diff_sel.set(0);
        self.diff.diff_files.set(Arc::new(Vec::new()));
        self.diff.diff_patch.set(Arc::new(String::new()));
        self.diff.diff_summary.set(String::new());
        self.diff.diff_error.set(String::new());
        self.infra.diff.reset();
        self.diff.diff_discard_target.set(String::new());
        self.diff.diff_discard_untracked.set(false);
        self.diff.diff_discard_hunk_header.set(String::new());
        self.diff.diff_discard_hunk_patch.set(String::new());
        self.diff.diff_review_confirm_clear.set(false);
        self.diff.diff_review_line_range.set(String::new());
        self.diff.diff_review_input.set(String::new());
        self.diff.diff_review_queue.set(Vec::new());
        self.diff.diff_apply_feedback.set(None);
        self.diff.workspace_path_menu_open.set(false);
        self.diff.code_path_menu_open.set(false);
        self.reset_draft_pr_state();
        self.mobile.mobile_runs.set(Vec::new());
        self.infra.reqs.shot.invalidate();
        self.mobile.mobile_sel_run.set(0);
        self.mobile.mobile_sel_shot.set(0);
        self.mobile.mobile_shot_uri.set(String::new());
        self.infra.screenshots.last_request.lock().unwrap().clear();
        self.mobile.mobile_runs_state.set(LoadState::Loading);
        let m = self.mission.ledger.get();
        if m.task.id != task_id {
            self.mission.ledger.set(Arc::new(Mission::default()));
        }
        self.mission.ledger_state.set(LoadState::Loading);
        self.infra.timeline.reset();
        self.mission.timeline_has_more.set(false);
        self.mission.timeline_oldest_seq.set(0);
        self.mission.timeline_loading_older.set(false);
        self.mission.timeline.set(Arc::new(Vec::new()));
        self.mission.timeline_state.set(LoadState::Loading);
        self.wf.wf_graph_nodes.set(Vec::new());
        self.wf.wf_graph_version.set(0);
        self.wf.wf_graph_error.set(String::new());
        self.wf.wf_graph_supported.set(false);
        self.subscribe_streams_if_needed();
        self.refresh_ledger();
        self.load_timeline();
        self.load_task_commands();
        if self.capsule.ctx_subtab.get() == "rules" {
            self.load_task_instructions();
        }
        if self.windows.diff_window_open.get() {
            self.load_diff();
        }
    }

    pub fn select_task_at_seq(&self, task_id: &str, target_seq: i64) {
        if task_id.is_empty() {
            return;
        }
        self.select_task(task_id);
        if target_seq <= 0 {
            return;
        }
        self.mission.highlighted_event_seq.set(target_seq);
        let tid_check = task_id.to_string();
        let req_ticket = self.infra.reqs.timeline.begin(tid_check.clone());
        let before_seq = target_seq.saturating_add(80);
        self.mission.timeline_state.set(LoadState::Loading);
        self.rpc_silent::<Value, _>(
            "context.events",
            json!({"taskId": task_id, "beforeSeq": before_seq, "limit": 160}),
            15,
            move |st, res| {
                if st.nav.selected_id.get() != tid_check
                    || !st.infra.reqs.timeline.is_current(&req_ticket)
                {
                    return;
                }
                match res {
                    Ok(v) => {
                        let events: Vec<Value> =
                            serde_json::from_value(v.get("events").cloned().unwrap_or(json!([])))
                                .unwrap_or_default();
                        let has_more = v.get("hasMore").and_then(Value::as_bool).unwrap_or(false);
                        let max_seq = events
                            .iter()
                            .filter_map(|ev| ev.get("seq").and_then(Value::as_i64))
                            .max()
                            .unwrap_or(0);
                        st.infra
                            .timeline
                            .latest_seq
                            .store(max_seq, Ordering::SeqCst);
                        let (built, open_tools, fallback_seq, oldest_seq) = {
                            let mut raw = st.infra.timeline.raw_events.lock().unwrap();
                            raw.clear();
                            raw.insert_batch(events);
                            let merged_min = raw.min_seq().unwrap_or(0);
                            let (items, tools, fb_seq) =
                                build_timeline_arc_with_open_tools(raw.iter());
                            (items, tools, fb_seq, merged_min)
                        };
                        *st.infra.timeline.open_tools.lock().unwrap() = open_tools;
                        st.infra
                            .timeline
                            .fallback_seq
                            .store(fallback_seq, Ordering::SeqCst);
                        st.mission.timeline_oldest_seq.set(oldest_seq);
                        st.mission.timeline_has_more.set(has_more);
                        let is_empty = built.is_empty();
                        st.mission.timeline.set(Arc::new(built));
                        st.mission.timeline_state.set(if is_empty {
                            LoadState::Empty
                        } else {
                            LoadState::Ready(())
                        });
                    }
                    Err(e) => {
                        st.mission
                            .timeline_state
                            .set(LoadState::Error(e.to_string()));
                    }
                }
            },
        );
    }

    pub fn load_task_instructions(&self) {
        let tid = self.nav.selected_id.get();
        if tid.is_empty() {
            self.capsule
                .task_instructions
                .set(TaskInstructionsResp::default());
            self.capsule.task_instructions_error.set(String::new());
            return;
        }
        self.capsule.task_instructions_loading.set(true);
        self.capsule.task_instructions_error.set(String::new());
        self.rpc_silent::<TaskInstructionsResp, _>(
            "context.instructions",
            json!({ "taskId": tid }),
            15,
            |st, res| {
                st.capsule.task_instructions_loading.set(false);
                match res {
                    Ok(resp) => {
                        st.capsule.task_instructions.set(resp);
                    }
                    Err(e) => {
                        st.capsule
                            .task_instructions_error
                            .set(format!("加载项目指令与 MCP 失败: {e}"));
                    }
                }
            },
        );
    }

    pub fn load_task_commands(&self) {
        let tid = self.nav.selected_id.get();
        if tid.is_empty() {
            self.mission.task_commands.set(Vec::new());
            return;
        }
        self.rpc_silent::<TaskCommandsResp, _>(
            "context.commands",
            json!({ "taskId": tid }),
            15,
            |st, res| {
                if let Ok(resp) = res {
                    st.mission.task_commands.set(resp.commands);
                }
            },
        );
    }
    pub fn set_tab(&self, tab: &str) {
        if self.nav.active_tab.get() != tab {
            self.dismiss_toast();
        }
        if tab == "workflow_studio" {
            if self.supports_feature(workstation_desktop_core::DesktopFeature::WorkflowStudio) {
                self.studio_open_template_mode();
            } else {
                self.nav.active_tab.set(tab.to_string());
            }
            return;
        }
        self.nav.active_tab.set(tab.to_string());
        match tab {
            "task" => {
                self.refresh_overview();
                if !self.nav.selected_id.get().is_empty() {
                    self.refresh_ledger();
                    self.load_timeline();
                    if self.is_diff_surface_visible() {
                        self.load_diff();
                    }
                }
            }
            "board" => self.refresh_overview(),
            "pool" => {
                self.refresh_resources();
                if self.supports_feature(workstation_desktop_core::DesktopFeature::MobileVerify) {
                    self.load_mobile_devices();
                    self.load_recent_mobile_runs();
                }
            }
            "mr" => {
                if self.supports_feature(workstation_desktop_core::DesktopFeature::Mr) {
                    self.load_gitlab_config_and_mrs();
                }
            }
            "code" => {
                if self.supports_feature(workstation_desktop_core::DesktopFeature::Code) {
                    self.ensure_code_loaded();
                }
            }
            "settings" => {
                self.load_gitlab_settings();
                self.load_policy_rules();
                self.load_mcp_servers();
            }
            _ => {}
        }
    }

    pub fn open_term_window(&self) {
        self.windows.term_window_open.set(true);
    }

    pub fn set_detail_tab(&self, tab: &str) {
        self.mission.detail_tab.set(tab.to_string());
        match tab {
            "changes" => self.load_diff(),
            "verify" => {
                if self.supports_feature(workstation_desktop_core::DesktopFeature::MobileVerify) {
                    self.load_mobile_runs_task();
                    self.load_mobile_devices();
                }
            }
            "session" => {
                self.refresh_ledger();
                self.load_timeline();
            }
            _ => {}
        }
    }
}
