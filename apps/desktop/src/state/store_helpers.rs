use super::*;

impl Store {
    pub fn conn(&self) -> &ConnectionThemeStore {
        &self.conn
    }

    pub fn nav(&self) -> &NavigationStore {
        &self.nav
    }

    pub fn mission(&self) -> &MissionStore {
        &self.mission
    }

    pub fn gates(&self) -> &GatesRewindStore {
        &self.gates
    }

    pub fn wf(&self) -> &WorkflowGraphStore {
        &self.wf
    }

    pub fn diff(&self) -> &DiffReviewStore {
        &self.diff
    }

    pub fn pool(&self) -> &ResourcesPoolStore {
        &self.pool
    }

    pub fn mobile(&self) -> &MobileStore {
        &self.mobile
    }

    pub fn capsule(&self) -> &ContextCapsuleStore {
        &self.capsule
    }

    pub fn launch(&self) -> &LaunchComposerStore {
        &self.launch
    }

    pub fn omni(&self) -> &OmniboxStore {
        &self.omni
    }

    pub fn mr(&self) -> &GitLabMrStore {
        &self.mr
    }

    pub fn code(&self) -> &CodeBrowserStore {
        &self.code
    }

    pub fn settings(&self) -> &SettingsAuthStore {
        &self.settings
    }

    pub fn windows(&self) -> &WindowControlsStore {
        &self.windows
    }

    pub fn set_plan_revise_open(&self, open: bool) {
        self.gates.plan_revise_open.set(open);
    }

    pub fn set_connection_state(&self, state: workstation_desktop_core::ConnectionState) {
        self.conn.conn_state.set(state);
        self.conn
            .connected
            .set(state == workstation_desktop_core::ConnectionState::Connected);
    }

    pub fn effective_connection_state(&self) -> workstation_desktop_core::ConnectionState {
        if self.conn.connected.get() {
            workstation_desktop_core::ConnectionState::Connected
        } else if self.conn.conn_state.get()
            == workstation_desktop_core::ConnectionState::Connecting
        {
            workstation_desktop_core::ConnectionState::Connecting
        } else {
            workstation_desktop_core::ConnectionState::Disconnected
        }
    }

    pub fn is_connected(&self) -> bool {
        self.conn.connected.get()
    }

    pub fn active_tab_id(&self) -> String {
        self.nav.active_tab.get()
    }

    pub fn selected_task_id(&self) -> String {
        self.nav.selected_id.get()
    }

    pub fn current_theme_id(&self) -> String {
        self.conn.theme_id.get()
    }

    pub fn current_overview(&self) -> Arc<Overview> {
        self.nav.overview.get()
    }

    pub fn current_ledger(&self) -> Arc<Mission> {
        self.mission.ledger.get()
    }

    pub fn effective_tab(&self) -> String {
        workstation_desktop_core::resolve_effective_tab(
            &self.nav.active_tab.get(),
            &self.nav.selected_id.get(),
        )
    }

    pub fn set_notice(&self, msg: impl Into<String>, tone: &str) {
        self.conn.notice.set(msg.into());
        self.conn.notice_tone.set(tone.to_string());
        let ttl = workstation_desktop_core::toast_ttl_ms(tone);
        self.infra
            .toast_expire_ms
            .store(now_ms() + ttl, Ordering::SeqCst);
        self.conn.toast_visible.set(true);
    }

    pub fn dismiss_toast(&self) {
        self.infra.toast_expire_ms.store(0, Ordering::SeqCst);
        self.conn.toast_visible.set(false);
    }

    pub(super) fn mark_dirty(&self, mission: bool) {
        self.mark_dirty_scoped(true, mission, mission, false);
    }

    pub(super) fn mark_dirty_scoped(
        &self,
        overview: bool,
        mission: bool,
        timeline: bool,
        resources: bool,
    ) {
        if !(overview || mission || timeline || resources) {
            return;
        }
        if overview {
            self.infra.dirty_overview.store(true, Ordering::SeqCst);
        }
        if mission {
            self.infra.dirty_mission.store(true, Ordering::SeqCst);
        }
        if timeline {
            self.infra.dirty_timeline.store(true, Ordering::SeqCst);
        }
        if resources {
            self.infra.dirty_resources.store(true, Ordering::SeqCst);
        }
        let now = now_ms();
        let _ =
            self.infra
                .first_dirty_ms
                .compare_exchange(0, now, Ordering::SeqCst, Ordering::SeqCst);
        self.infra.last_dirty_ms.store(now, Ordering::SeqCst);
    }

    #[doc(hidden)]
    pub fn set_dev_diagnostics_for_test(&self, enabled: bool) {
        self.settings.dev_diagnostics.set(enabled);
    }

    #[doc(hidden)]
    pub fn set_connection_for_test(
        &self,
        conn_mode: Option<&str>,
        connected: Option<bool>,
        last_conn_error: Option<&str>,
    ) {
        if let Some(mode) = conn_mode {
            self.conn.conn_mode.set(mode.to_string());
        }
        if let Some(c) = connected {
            self.conn.connected.set(c);
        }
        if let Some(err) = last_conn_error {
            self.conn.last_conn_error.set(err.to_string());
        }
    }

    #[doc(hidden)]
    pub fn set_conn_endpoint_for_test(&self, endpoint: &str) {
        self.conn.conn_endpoint.set(endpoint.to_string());
    }

    #[doc(hidden)]
    pub fn set_mobile_shot_uri_for_test(&self, uri: &str) {
        self.mobile.mobile_shot_uri.set(uri.to_string());
    }

    #[doc(hidden)]
    pub fn set_modal_open_for_test(&self, modal: &str, open: bool) {
        match modal {
            "mr_draft" => self.mr.mr_draft_open.set(open),
            "step_up" => self.settings.step_up_open.set(open),
            "shot_zoom" => self.mobile.shot_zoom_open.set(open),
            _ => {}
        }
    }

    #[doc(hidden)]
    pub fn set_selected_id_for_test(&self, id: &str) {
        self.nav.selected_id.set(id.to_string());
    }

    #[doc(hidden)]
    pub fn set_diff_mutating_for_test(&self, mutating: bool) {
        self.diff.diff_mutating.set(mutating);
    }

    #[doc(hidden)]
    pub fn set_ledger_state_for_test(&self, state: LoadState<()>) {
        self.mission.ledger_state.set(state);
    }

    #[doc(hidden)]
    pub fn set_step_up_error_for_test(&self, err: &str) {
        self.settings.step_up_error.set(err.to_string());
    }

    #[doc(hidden)]
    pub fn set_policy_rule_status_for_test(&self, status: &str) {
        self.settings.policy_rule_status.set(status.to_string());
    }
}
