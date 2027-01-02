use crate::state::*;
use workstation_desktop_core::{TaskCandidate, select_auto_task, should_clear_stream};

mod lifecycle;
mod selection;

impl Store {
    pub fn refresh_all(&self) {
        self.refresh_overview();
        if !self.nav.selected_id.get().is_empty() {
            self.refresh_ledger();
            self.load_timeline();
            if self.is_diff_surface_visible() {
                self.load_diff();
            }
        }
        match self.nav.active_tab.get().as_str() {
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

    pub fn refresh_overview(&self) {
        if self.nav.overview.get_untracked().missions.is_empty()
            && !self.nav.overview_state.get_untracked().is_loading()
        {
            self.nav.overview_state.set(LoadState::Loading);
        }
        let tgen = self.infra.transport_gen.load(Ordering::SeqCst);
        let params = if self.nav.task_filter.get_untracked() == "archived" {
            json!({"limit": 100, "includeArchived": true})
        } else {
            json!({"limit": 100})
        };
        self.rpc_silent::<Overview, _>("workstation.overview", params, 15, move |st, res| {
            if st.infra.transport_gen.load(Ordering::SeqCst) != tgen {
                return;
            }
            match res {
                Ok(ov) => {
                    if !st.conn.connected.get_untracked() {
                        st.set_connection_state(
                            workstation_desktop_core::ConnectionState::Connected,
                        );
                    }
                    if !st.conn.last_conn_error.get_untracked().is_empty() {
                        st.conn.last_conn_error.set(String::new());
                    }
                    st.infra.dirty_overview.store(false, Ordering::SeqCst);
                    let open_gates = ov.stats.open_gates.max(0) as usize;
                    let candidates: Vec<TaskCandidate> = ov
                        .missions
                        .iter()
                        .map(|m| TaskCandidate {
                            id: m.id.clone(),
                            status: m.status.clone(),
                            archived: m.archived_at.is_some(),
                        })
                        .collect();
                    let is_empty = ov.missions.is_empty();
                    let next_state = if is_empty {
                        LoadState::Empty
                    } else {
                        LoadState::Ready(())
                    };
                    if *st.nav.overview.get_untracked() != ov {
                        st.nav.overview.set(Arc::new(ov));
                    }
                    if st.nav.overview_state.get_untracked() != next_state {
                        st.nav.overview_state.set(next_state);
                    }
                    st.set_dock_badge(open_gates);
                    if let Some(pick_id) = select_auto_task(
                        &candidates,
                        &st.nav.selected_id.get_untracked(),
                        &st.nav.active_tab.get_untracked(),
                        &st.nav.task_filter.get_untracked(),
                    ) {
                        st.select_task(&pick_id);
                    }
                }
                Err(e) => {
                    st.set_connection_state(
                        workstation_desktop_core::ConnectionState::Disconnected,
                    );
                    st.set_dock_badge(0);
                    let existing_err = st.conn.last_conn_error.get_untracked();
                    let transport_err = st
                        .transport()
                        .and_then(|tr| tr.last_error())
                        .filter(|s| !s.is_empty())
                        .map(|s| crate::ui_copy::format_connection_error(&s));
                    let overview_empty = st.nav.overview.get_untracked().missions.is_empty();
                    let res = workstation_desktop_core::resolve_overview_error(
                        &e.to_string(),
                        e.is_generic_disconnect(),
                        transport_err.as_deref(),
                        &existing_err,
                        overview_empty,
                    );
                    if st.conn.last_conn_error.get_untracked() != res.display_error {
                        st.conn.last_conn_error.set(res.display_error.clone());
                    }
                    if overview_empty {
                        st.nav
                            .overview_state
                            .set(LoadState::Error(res.display_error.clone()));
                        if res.show_notice {
                            st.set_notice(
                                format!("连接 Server 失败: {}", res.display_error),
                                "bad",
                            );
                        }
                    }
                }
            }
        });
    }

    pub fn set_task_filter(&self, filter: &str) {
        self.nav.task_filter.set(filter.to_string());
        self.refresh_overview();
    }

    pub fn refresh_ledger(&self) {
        let tid = self.nav.selected_id.get_untracked();
        if tid.is_empty() {
            return;
        }
        if self.mission.ledger.get_untracked().task.id != tid
            && !self.mission.ledger_state.get_untracked().is_loading()
        {
            self.mission.ledger_state.set(LoadState::Loading);
        }
        let tid_check = tid.clone();
        let req_ticket = self.infra.reqs.mission.begin(tid_check.clone());
        let cached_is_wf = self
            .nav
            .overview
            .get_untracked()
            .missions
            .iter()
            .any(|m| m.id == tid && m.mode == "workflow");
        let should_load_graph = self.capsule.ctx_subtab.get_untracked() == "dag"
            || self.wf.wf_graph_supported.get_untracked()
            || self.wf.wf_graph_nodes.get_untracked().is_empty();
        let prefetched_wf_graph = cached_is_wf && should_load_graph;
        if prefetched_wf_graph {
            self.refresh_workflow_graph();
        }
        self.rpc_silent::<Mission, _>(
            "workstation.mission",
            json!({"taskId": tid}),
            15,
            move |st, res| {
                if st.nav.selected_id.get_untracked() != tid_check
                    || !st.infra.reqs.mission.is_current(&req_ticket)
                {
                    return;
                }
                match res {
                    Ok(m) => {
                        let is_wf = m.mode == "workflow";
                        if should_clear_stream(&m.task.status, m.steer_queue.turn_in_flight) {
                            if !st.mission.stream_text.get_untracked().is_empty() {
                                st.mission.stream_text.set(String::new());
                            }
                            if !st.mission.stream_thought.get_untracked().is_empty() {
                                st.mission.stream_thought.set(String::new());
                            }
                        }
                        let mobile_empty = m.mobile_runs.is_empty();
                        let next_mobile_state = if mobile_empty {
                            LoadState::Empty
                        } else {
                            LoadState::Ready(())
                        };
                        if st.mobile.mobile_runs.get_untracked() != m.mobile_runs {
                            st.mobile.mobile_runs.set(m.mobile_runs.clone());
                        }
                        st.reconcile_mobile_selection(false, &m.mobile_runs);
                        if st.mobile.mobile_runs_state.get_untracked() != next_mobile_state {
                            st.mobile.mobile_runs_state.set(next_mobile_state);
                        }
                        if *st.mission.ledger.get_untracked() != m {
                            st.mission.ledger.set(Arc::new(m));
                        }
                        if st.mission.ledger_state.get_untracked() != LoadState::Ready(()) {
                            st.mission.ledger_state.set(LoadState::Ready(()));
                        }
                        st.infra.dirty_mission.store(false, Ordering::SeqCst);
                        if is_wf {
                            if !prefetched_wf_graph
                                && (st.capsule.ctx_subtab.get_untracked() == "dag"
                                    || st.wf.wf_graph_supported.get_untracked()
                                    || st.wf.wf_graph_nodes.get_untracked().is_empty())
                            {
                                st.refresh_workflow_graph();
                            }
                        } else {
                            if st.wf.wf_graph_supported.get_untracked() {
                                st.wf.wf_graph_supported.set(false);
                            }
                            if !st.wf.wf_graph_nodes.get_untracked().is_empty() {
                                st.wf.wf_graph_nodes.set(Vec::new());
                            }
                            if prefetched_wf_graph {
                                st.infra.reqs.wf_graph.invalidate();
                                if !st.wf.wf_graph_error.get_untracked().is_empty() {
                                    st.wf.wf_graph_error.set(String::new());
                                }
                            }
                        }
                    }
                    Err(e) => {
                        st.mission.ledger_state.set(LoadState::Error(e.to_string()));
                    }
                }
            },
        );
    }

    pub fn load_timeline(&self) {
        let tid = self.nav.selected_id.get();
        if tid.is_empty() {
            return;
        }
        if self.mission.timeline.get().is_empty() {
            self.mission.timeline_state.set(LoadState::Loading);
        }
        let tid_check = tid.clone();
        let after_seq = self.infra.timeline.latest_seq.load(Ordering::SeqCst);
        let is_incremental = after_seq > 0;
        let params = if is_incremental {
            json!({"taskId": tid, "afterSeq": after_seq, "limit": 200})
        } else {
            json!({"taskId": tid, "limit": 160, "tail": true})
        };
        let req_ticket = self.infra.reqs.timeline.begin(tid_check.clone());
        self.rpc_silent::<Value, _>("context.events", params, 15, move |st, res| {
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
                    let prev_latest = st.infra.timeline.latest_seq.load(Ordering::SeqCst);
                    let (should_clear, new_latest) =
                        check_newer_stream_terminal_event(&events, prev_latest);
                    if new_latest > prev_latest {
                        st.infra
                            .timeline
                            .latest_seq
                            .store(new_latest, Ordering::SeqCst);
                    }
                    if should_clear {
                        if !st.mission.stream_text.get().is_empty() {
                            st.mission.stream_text.set(String::new());
                        }
                        if !st.mission.stream_thought.get().is_empty() {
                            st.mission.stream_thought.set(String::new());
                        }
                    }

                    if is_incremental {
                        let fresh_events: Vec<Value> = events
                            .into_iter()
                            .filter(|ev| {
                                let sq = ev.get("seq").and_then(Value::as_i64).unwrap_or(0);
                                sq == 0 || sq > prev_latest
                            })
                            .collect();
                        if fresh_events.is_empty() {
                            let is_empty = st.mission.timeline.get().is_empty();
                            st.mission.timeline_state.set(if is_empty {
                                LoadState::Empty
                            } else {
                                LoadState::Ready(())
                            });
                            return;
                        }
                        let mut is_empty = false;
                        st.mission.timeline.update(|arc_items| {
                            let items = Arc::make_mut(arc_items);
                            let mut open_tools = st.infra.timeline.open_tools.lock().unwrap();
                            let mut fallback_seq =
                                st.infra.timeline.fallback_seq.load(Ordering::SeqCst);
                            append_timeline_events_arc(
                                items,
                                &mut open_tools,
                                &mut fallback_seq,
                                fresh_events.iter(),
                                None,
                            );
                            st.infra
                                .timeline
                                .fallback_seq
                                .store(fallback_seq, Ordering::SeqCst);
                            is_empty = items.is_empty();
                        });
                        {
                            let mut raw = st.infra.timeline.raw_events.lock().unwrap();
                            raw.insert_batch(fresh_events);
                        }
                        st.mission.timeline_state.set(if is_empty {
                            LoadState::Empty
                        } else {
                            LoadState::Ready(())
                        });
                    } else {
                        let incoming_min = min_event_seq(&events);
                        let (built, open_tools, fallback_seq, oldest_seq, update_has_more) = {
                            let mut raw = st.infra.timeline.raw_events.lock().unwrap();
                            let prev_min = raw.min_seq();
                            raw.insert_batch(events);
                            let merged_min = raw.min_seq().unwrap_or(0);
                            let should_update_has_more = match (prev_min, incoming_min) {
                                (None, _) => true,
                                (Some(pm), Some(im)) => im <= pm,
                                (Some(_), None) => false,
                            };
                            let (items, tools, fb_seq) =
                                build_timeline_arc_with_open_tools(raw.iter());
                            (items, tools, fb_seq, merged_min, should_update_has_more)
                        };
                        *st.infra.timeline.open_tools.lock().unwrap() = open_tools;
                        st.infra
                            .timeline
                            .fallback_seq
                            .store(fallback_seq, Ordering::SeqCst);
                        st.mission.timeline_oldest_seq.set(oldest_seq);
                        if update_has_more {
                            st.mission.timeline_has_more.set(has_more);
                        }
                        let is_empty = built.is_empty();
                        st.mission.timeline.set(Arc::new(built));
                        st.mission.timeline_state.set(if is_empty {
                            LoadState::Empty
                        } else {
                            LoadState::Ready(())
                        });
                    }
                }
                Err(e) => {
                    st.mission
                        .timeline_state
                        .set(LoadState::Error(e.to_string()));
                }
            }
        });
    }

    pub fn load_older_timeline(&self) {
        let tid = self.nav.selected_id.get();
        let before_seq = self.mission.timeline_oldest_seq.get();
        if tid.is_empty()
            || before_seq <= 0
            || self.mission.timeline_loading_older.get()
            || !self.mission.timeline_has_more.get()
        {
            return;
        }
        let tid_check = tid.clone();
        self.mission.timeline_loading_older.set(true);
        self.rpc_silent::<Value, _>(
            "context.events",
            json!({"taskId": tid, "beforeSeq": before_seq, "limit": 160}),
            15,
            move |st, res| {
                if st.nav.selected_id.get() != tid_check {
                    return;
                }
                st.mission.timeline_loading_older.set(false);
                match res {
                    Ok(v) => {
                        let older_events: Vec<Value> =
                            serde_json::from_value(v.get("events").cloned().unwrap_or(json!([])))
                                .unwrap_or_default();
                        let has_more = !older_events.is_empty()
                            && v.get("hasMore").and_then(Value::as_bool).unwrap_or(false);
                        let (built, open_tools, fallback_seq, oldest_seq) = {
                            let mut raw = st.infra.timeline.raw_events.lock().unwrap();
                            raw.insert_batch(older_events);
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
                        st.mission.timeline.set(Arc::new(built));
                    }
                    Err(e) => {
                        st.set_notice(format!("加载更早事件失败: {e}"), "bad");
                    }
                }
            },
        );
    }
}
