use super::*;
mod poll;

impl Store {
    pub fn start_engine_loops(&self) {
        self.start_intervals_only();
        self.connect_local_with_persist(&self.local_socket_path(), false);
    }

    pub fn start_engine_loops_with(&self, transport: Arc<dyn RpcTransport>) {
        self.start_intervals_only();
        self.infra.transport_gen.fetch_add(1, Ordering::SeqCst);
        self.reset_push_health();
        self.close_active_transports();
        self.infra.transport.lock().unwrap().replace(transport);
        self.set_connection_state(workstation_desktop_core::ConnectionState::Connected);
        self.conn.last_conn_error.set(String::new());
        self.infra
            .last_dirty_ms
            .store(now_ms().saturating_sub(1000), Ordering::SeqCst);
        self.subscribe_streams_if_needed();
        self.refresh_capabilities();
        self.refresh_all();
    }

    pub fn refresh_capabilities(&self) {
        let epoch = self.infra.conn_epoch.load(Ordering::SeqCst);
        self.conn.capabilities.update(|cap| {
            workstation_desktop_core::reduce_capabilities(
                cap,
                workstation_desktop_core::CapabilityEvent::FetchStarted { epoch },
            );
        });
        self.rpc_silent::<CapabilityManifest, _>(
            "system.capabilities",
            json!({}),
            8,
            move |st, res| {
                let mut succeeded = false;
                st.conn.capabilities.update(|cap| match res {
                    Ok(manifest) => {
                        succeeded = true;
                        workstation_desktop_core::reduce_capabilities(
                            cap,
                            workstation_desktop_core::CapabilityEvent::FetchSucceeded {
                                epoch,
                                manifest,
                            },
                        );
                    }
                    Err(e) => {
                        workstation_desktop_core::reduce_capabilities(
                            cap,
                            workstation_desktop_core::CapabilityEvent::FetchFailed {
                                epoch,
                                code: e.code,
                                message: e.message,
                            },
                        );
                    }
                });
                if succeeded {
                    st.reconcile_driver_selections();
                }
            },
        );
    }

    pub fn reconcile_driver_selections(&self) {
        let cap = self.conn.capabilities.get_untracked();
        let launch_opts = cap.driver_options(false);
        let next_launch =
            cap.resolve_selected_driver(&self.launch.launch_driver.get_untracked(), &launch_opts);
        if self.launch.launch_driver.get_untracked() != next_launch {
            self.launch.launch_driver.set(next_launch);
        }
        let capsule_opts = cap.driver_options(true);
        let next_capsule = cap
            .resolve_selected_driver(&self.capsule.capsule_driver.get_untracked(), &capsule_opts);
        if self.capsule.capsule_driver.get_untracked() != next_capsule {
            self.capsule.capsule_driver.set(next_capsule);
        }
        let studio_launch_opts = cap.studio_driver_options(false);
        let next_studio_launch = cap.resolve_selected_driver(
            &self.wf_studio.launch_driver.get_untracked(),
            &studio_launch_opts,
        );
        if self.wf_studio.launch_driver.get_untracked() != next_studio_launch {
            self.wf_studio.launch_driver.set(next_studio_launch);
        }
        let studio_node_opts = cap.studio_driver_options(true);
        let next_studio_node = cap.resolve_selected_driver(
            &self.wf_studio.sel_driver_kind.get_untracked(),
            &studio_node_opts,
        );
        if self.wf_studio.sel_driver_kind.get_untracked() != next_studio_node {
            self.wf_studio.sel_driver_kind.set(next_studio_node);
        }
    }

    pub fn has_capability(&self, capability_id: &str) -> bool {
        self.conn.capabilities.get().has_capability(capability_id)
    }

    pub fn supports_feature(&self, feature: workstation_desktop_core::DesktopFeature) -> bool {
        self.conn.capabilities.get().supports_feature(feature)
    }

    pub fn driver_options(&self, compact: bool) -> Vec<workstation_desktop_core::DriverOption> {
        self.conn.capabilities.get().driver_options(compact)
    }

    pub fn studio_driver_options(
        &self,
        include_inherit: bool,
    ) -> Vec<workstation_desktop_core::DriverOption> {
        self.conn
            .capabilities
            .get()
            .studio_driver_options(include_inherit)
    }

    fn start_intervals_only(&self) {
        if self.infra.intervals_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let st = self.clone();
        set_interval(Duration::from_millis(110), move || {
            st.engine_tick();
        });
    }

    fn engine_tick(&self) {
        self.tick_pushes();
        self.tick_refresh_coalescer();
        self.tick_poll_fallback();
        self.tick_workflow_studio();
        self.tick_omni_search();
        self.tick_mr_poll();
    }

    pub fn tick_pushes(&self) {
        let current_gen = self.infra.transport_gen.load(Ordering::SeqCst);
        let mut events: Vec<(String, Value)> = Vec::new();
        {
            let rx = self.infra.tagged_push_rx.lock().unwrap();
            for (ev_gen, ch, data) in rx.try_iter().take(1000) {
                if ev_gen == current_gen {
                    events.push((ch, data));
                }
            }
        }
        {
            let rx = self.infra.push_rx.lock().unwrap();
            events.extend(rx.try_iter().take(1000));
        }
        if events.is_empty() {
            return;
        }
        let sel = self.nav.selected_id.get();
        let out = {
            let mut seq_guard = self.infra.last_seen_seq.lock().unwrap();
            crate::store_logic::reduce_push_batch(events, &sel, &mut seq_guard)
        };

        for lc in out.lifecycle_events {
            match lc {
                ConnectionEvent::Connecting => {
                    if !self.conn.connected.get() {
                        self.set_connection_state(
                            workstation_desktop_core::ConnectionState::Connecting,
                        );
                    }
                    if self.conn.conn_mode.get() == "wss" && !self.conn.connected.get() {
                        self.conn
                            .active_scopes
                            .set("正在完成 DPoP 鉴权…".to_string());
                    }
                }
                ConnectionEvent::Connected { scopes } => {
                    let was_connected = self.conn.connected.get();
                    self.set_connection_state(workstation_desktop_core::ConnectionState::Connected);
                    self.conn.last_conn_error.set(String::new());
                    let mode = self.conn.conn_mode.get();
                    if mode == "wss" {
                        self.conn.active_scopes.set(if scopes.is_empty() {
                            "已鉴权（服务器未返回 scope 列表）".to_string()
                        } else {
                            scopes.join(", ")
                        });
                    } else {
                        self.conn
                            .active_scopes
                            .set("本机全权 (local UDS)".to_string());
                    }
                    let should_notify = self
                        .infra
                        .pending_connect_notice
                        .swap(false, Ordering::SeqCst);
                    if should_notify || !was_connected {
                        if mode == "wss" {
                            self.set_notice("远程 WSS 已连接并完成 DPoP 设备绑定鉴权", "ok");
                        } else if should_notify {
                            self.set_notice("已连接到本地 UDS 服务", "ok");
                        }
                    }
                }
                ConnectionEvent::Failed { error } => {
                    self.reset_push_health();
                    self.set_connection_state(
                        workstation_desktop_core::ConnectionState::Disconnected,
                    );
                    let error = crate::ui_copy::format_connection_error(&error);
                    let prev_err = self.conn.last_conn_error.get();
                    self.conn.last_conn_error.set(error.clone());
                    let mode = self.conn.conn_mode.get();
                    if mode == "wss" {
                        self.conn.active_scopes.set(format!("连接失败: {error}"));
                    }
                    let had_pending = self
                        .infra
                        .pending_connect_notice
                        .swap(false, Ordering::SeqCst);
                    if had_pending || prev_err != error {
                        if mode == "wss" {
                            self.set_notice(format!("远程连接失败: {error}"), "bad");
                        } else if had_pending {
                            self.set_notice(format!("本地连接失败: {error}"), "bad");
                        }
                    }
                }
                ConnectionEvent::Disconnected { reason } => {
                    self.reset_push_health();
                    self.set_connection_state(
                        workstation_desktop_core::ConnectionState::Disconnected,
                    );
                    self.set_dock_badge(0);
                    if let Some(r) = reason
                        && !r.is_empty()
                        && self.conn.last_conn_error.get().is_empty()
                    {
                        self.conn
                            .last_conn_error
                            .set(crate::ui_copy::format_connection_error(&r));
                    }
                }
            }
        }

        if let Some(err) = out.conn_error {
            self.conn
                .last_conn_error
                .set(crate::ui_copy::format_connection_error(&err));
        }
        if let Some(next_state) = out.conn_state {
            self.set_connection_state(next_state);
            if next_state == workstation_desktop_core::ConnectionState::Connected {
                self.conn.last_conn_error.set(String::new());
            } else if next_state == workstation_desktop_core::ConnectionState::Disconnected {
                self.reset_push_health();
                self.set_dock_badge(0);
            }
        } else if let Some(conn) = out.status_conn {
            self.set_connection_state(if conn {
                workstation_desktop_core::ConnectionState::Connected
            } else {
                workstation_desktop_core::ConnectionState::Disconnected
            });
            if conn {
                self.conn.last_conn_error.set(String::new());
            } else {
                self.reset_push_health();
                self.set_dock_badge(0);
            }
        }
        if !out.notifications.is_empty() {
            let ov = self.nav.overview.get();
            for ev in out.notifications {
                let should_send = self
                    .infra
                    .notified_events
                    .lock()
                    .unwrap()
                    .insert_if_new(&ev.dedup_key);
                if should_send {
                    let body = Self::enrich_notification_body(&ov, &ev);
                    self.infra
                        .notifier
                        .notify(&ev.title, &body, ev.sound.as_deref());
                }
            }
        }
        if out.clear_stream {
            self.mission.stream_text.set(String::new());
            self.mission.stream_thought.set(String::new());
        }
        if !out.text_delta.is_empty() {
            self.mission
                .stream_text
                .update(|s| s.push_str(&out.text_delta));
        }
        if !out.thought_delta.is_empty() {
            self.mission.stream_thought.update(|s| {
                crate::store_logic::append_bounded_thought(
                    s,
                    &out.thought_delta,
                    crate::store_logic::STREAM_THOUGHT_MAX_BYTES,
                );
            });
        }
        if let Some(usage) = out.live_usage {
            self.mission.ledger.update(|m_arc| {
                let m = Arc::make_mut(m_arc);
                if let Some(toks) = usage.total_tokens {
                    m.budget.total_tokens = toks.max(0);
                }
                if usage.cost_known {
                    m.budget.cost_known = true;
                    if let Some(spent) = usage.spent_usd {
                        m.budget.spent_usd = spent;
                        m.task.spent_usd = m.task.spent_usd.max(spent);
                    }
                }
                if usage.context_used.is_some() {
                    m.budget.context_used = usage.context_used;
                }
                if usage.context_size.is_some() {
                    m.budget.context_size = usage.context_size;
                }
            });
        }
        if out.opened {
            self.set_connection_state(workstation_desktop_core::ConnectionState::Connected);
            let epoch = self.infra.conn_epoch.fetch_add(1, Ordering::SeqCst) + 1;
            self.reset_push_health();
            self.conn.capabilities.update(|cap| {
                workstation_desktop_core::reduce_capabilities(
                    cap,
                    workstation_desktop_core::CapabilityEvent::ConnectionReset { epoch },
                );
            });
            self.infra.stream_sub_keys.lock().unwrap().clear();
            // Reset incremental timeline cursor on connection open/reconnect so next refresh does a full tail snapshot.
            self.infra.timeline.reset();
            self.infra.last_poll_ms.store(now_ms(), Ordering::SeqCst);
            self.subscribe_streams_if_needed();
            self.refresh_capabilities();
        }
        if out.dirty_overview || out.dirty_mission || out.dirty_timeline || out.dirty_resources {
            self.mark_dirty_scoped(
                out.dirty_overview,
                out.dirty_mission,
                out.dirty_timeline,
                out.dirty_resources,
            );
        }
    }
}
