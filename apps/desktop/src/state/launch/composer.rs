use super::*;

impl Store {
    pub fn reset_composer_draft(&self) {
        self.launch.launch_goal.set(String::new());
        self.launch.launch_verify.set(String::new());
        self.launch.launch_protected.set(String::new());
        self.launch.launch_mode.set("autonomy".to_string());
        self.launch.launch_plan_mode.set(false);
        self.launch.launch_tpl_choice.set(String::new());
        self.launch.launch_iso.set("auto".to_string());
        self.launch.launch_auto.set("A2".to_string());
        self.launch.launch_driver.set("omp-rpc".to_string());
        self.launch.launch_acp_cmd.set(String::new());
        self.apply_driver_defaults_to_composer("omp-rpc");
        self.launch.launch_max_attempts.set("4".to_string());
        self.launch.launch_budget.set(String::new());
        self.launch.launch_mobile_on.set(false);
        self.launch.launch_mobile_plat.set("ios".to_string());
        self.launch.launch_mobile_assert.set(String::new());
        self.launch.composer_advanced_open.set(false);
        self.clear_attachments(workstation_desktop_core::ComposerTarget::NewTask);
    }

    pub fn build_composer_launch_params(&self, goal: &str) -> Value {
        let draft = ComposerLaunchDraft {
            goal: goal.to_string(),
            mode: self.launch.launch_mode.get(),
            plan_mode: self.launch.launch_plan_mode.get(),
            cwd: self.launch.launch_cwd.get(),
            verify: self.launch.launch_verify.get(),
            protected: self.launch.launch_protected.get(),
            tpl_choice: self.launch.launch_tpl_choice.get(),
            iso: self.launch.launch_iso.get(),
            auto: self.launch.launch_auto.get(),
            driver: self.launch.launch_driver.get(),
            acp_cmd: self.launch.launch_acp_cmd.get(),
            model: self.launch.launch_model.get(),
            reasoning_effort: self.launch.launch_reasoning_effort.get(),
            max_attempts: self.launch.launch_max_attempts.get(),
            budget: self.launch.launch_budget.get(),
            mobile_on: self.launch.launch_mobile_on.get(),
            mobile_plat: self.launch.launch_mobile_plat.get(),
            mobile_assert: self.launch.launch_mobile_assert.get(),
            attachments: self.launch.launch_attachments.get(),
        };
        build_composer_launch_params(&draft, format!("nsh-{}", now_ms()))
    }

    pub fn build_omni_launch_params(&self, goal: &str) -> Value {
        let draft = OmniLaunchDraft {
            goal: goal.to_string(),
            mode: self.omni.omni_mode.get(),
            cwd: self.launch.launch_cwd.get(),
            attachments: self.omni.omni_attachments.get(),
        };
        build_omni_launch_params(&draft, format!("nsh-{}", now_ms()))
    }

    pub fn launch_from_composer(&self) {
        let goal = self.launch.launch_goal.get().trim().to_string();
        if goal.is_empty() {
            self.set_notice("请先输入任务目标（Goal）", "bad");
            return;
        }
        if self.launch.launch_busy.get() {
            return;
        }
        let cwd = self.launch.launch_cwd.get().trim().to_string();
        if !cwd.is_empty() {
            self.record_recent_repo(&cwd);
        }
        self.launch.launch_busy.set(true);
        let params = self.build_composer_launch_params(&goal);
        self.rpc_silent::<LaunchResult, _>("workstation.launch", params, 30, |st, res| {
            st.launch.launch_busy.set(false);
            match res {
                Ok(r) => {
                    st.launch.composer_open.set(false);
                    st.reset_composer_draft();
                    st.omni.omni_open.set(false);
                    st.select_task(&r.task_id);
                    st.set_notice(
                        format!("任务已启动：{}（进入 Super-agent 自主闭环）", r.task_id),
                        "ok",
                    );
                }
                Err(e) => st.set_notice(format!("发起失败: {e}"), "bad"),
            }
        });
    }

    pub fn launch_omni(&self) {
        let goal = self.omni.omni_goal.get().trim().to_string();
        if goal.is_empty() {
            self.set_notice("请填写任务目标后再快速派发", "warn");
            return;
        }
        if self.launch.launch_busy.get() {
            return;
        }
        let cwd = self.launch.launch_cwd.get().trim().to_string();
        if !cwd.is_empty() {
            self.record_recent_repo(&cwd);
        }
        self.launch.launch_busy.set(true);
        let params = self.build_omni_launch_params(&goal);
        let warroom = self.omni.omni_warroom.get();
        self.rpc_silent::<LaunchResult, _>("workstation.launch", params, 30, move |st, res| {
            st.launch.launch_busy.set(false);
            match res {
                Ok(r) => {
                    st.omni.omni_open.set(false);
                    st.omni.omni_dispatch_mode.set(false);
                    st.omni.omni_query.set(String::new());
                    st.omni.omni_goal.set(String::new());
                    st.clear_attachments(workstation_desktop_core::ComposerTarget::Omni);
                    st.select_task(&r.task_id);
                    if warroom {
                        st.set_notice(
                            format!(
                                "已派发 {}；可在终端执行 workstation omni-warroom {} 开启 Tern 作战室",
                                r.task_id, r.task_id
                            ),
                            "ok",
                        );
                    } else {
                        st.set_notice(format!("已派发任务 {}", r.task_id), "ok");
                    }
                }
                Err(e) => st.set_notice(format!("派发失败: {e}"), "bad"),
            }
        });
    }

    pub fn open_omni_palette(&self) {
        self.launch.composer_open.set(false);
        self.conn.shortcuts_modal_open.set(false);
        self.omni.omni_dispatch_mode.set(false);
        self.omni.omni_query.set(String::new());
        self.omni.omni_selected_idx.set(0);
        self.omni.omni_remote_tasks.set(Vec::new());
        self.omni.omni_remote_events.set(Vec::new());
        self.omni.omni_searching.set(false);
        self.infra.omni.search_due_ms.store(0, Ordering::SeqCst);
        self.infra.omni.last_sent_query.lock().unwrap().clear();
        self.omni.omni_open.set(true);
    }

    pub fn close_omni_palette(&self) {
        self.omni.omni_open.set(false);
        self.omni.omni_dispatch_mode.set(false);
        self.omni.omni_searching.set(false);
        self.infra.omni.search_due_ms.store(0, Ordering::SeqCst);
    }

    pub fn enter_omni_dispatch_mode(&self, prefill: &str) {
        self.omni.omni_searching.set(false);
        self.infra.omni.search_due_ms.store(0, Ordering::SeqCst);
        if !prefill.trim().is_empty() {
            self.omni.omni_goal.set(prefill.trim().to_string());
        }
        if self.launch.launch_cwd.get().is_empty() {
            let cwd = self.mission.ledger.get().task.effective_cwd.clone();
            if !cwd.is_empty() {
                self.launch.launch_cwd.set(cwd);
            }
        }
        self.omni.omni_dispatch_mode.set(true);
    }

    pub fn exit_omni_dispatch_mode(&self) {
        self.omni.omni_dispatch_mode.set(false);
    }

    pub fn set_omni_query(&self, query: String) {
        self.omni.omni_query.set(query.clone());
        self.omni.omni_selected_idx.set(0);
        let trimmed = query.trim();
        if trimmed.is_empty() {
            self.infra.omni.search_due_ms.store(0, Ordering::SeqCst);
            self.infra.omni.last_sent_query.lock().unwrap().clear();
            self.omni.omni_remote_tasks.set(Vec::new());
            self.omni.omni_remote_events.set(Vec::new());
            self.omni.omni_searching.set(false);
        } else {
            self.infra
                .omni
                .search_due_ms
                .store(now_ms().saturating_add(150), Ordering::SeqCst);
        }
    }

    pub fn tick_omni_search(&self) {
        if !self.omni.omni_open.get_untracked() || self.omni.omni_dispatch_mode.get_untracked() {
            return;
        }
        let due = self.infra.omni.search_due_ms.load(Ordering::SeqCst);
        if due == 0 || now_ms() < due {
            return;
        }
        self.infra.omni.search_due_ms.store(0, Ordering::SeqCst);
        let query = self.omni.omni_query.get_untracked().trim().to_string();
        if query.is_empty() {
            self.omni.omni_remote_tasks.set(Vec::new());
            self.omni.omni_remote_events.set(Vec::new());
            self.omni.omni_searching.set(false);
            return;
        }
        {
            let mut last = self.infra.omni.last_sent_query.lock().unwrap();
            if *last == query {
                return;
            }
            *last = query.clone();
        }
        let req_ticket = self.infra.reqs.omni_search.begin(query.clone());
        self.omni.omni_searching.set(true);
        self.rpc_silent::<TaskSearchResponse, _>(
            "task.search",
            json!({"query": query, "limit": 20}),
            10,
            move |st, res| {
                if !st.infra.reqs.omni_search.is_current(&req_ticket) {
                    return;
                }
                st.omni.omni_searching.set(false);
                match res {
                    Ok(resp) => {
                        st.omni.omni_remote_tasks.set(resp.tasks);
                        st.omni.omni_remote_events.set(resp.events);
                    }
                    Err(_) => {
                        st.omni.omni_remote_tasks.set(Vec::new());
                        st.omni.omni_remote_events.set(Vec::new());
                    }
                }
            },
        );
    }

    pub fn palette_items(&self) -> Vec<crate::store_logic::PaletteItem> {
        let q = self.omni.omni_query.get();
        let ov = self.nav.overview.get();
        let remote_tasks = self.omni.omni_remote_tasks.get();
        let remote_events = self.omni.omni_remote_events.get();
        crate::store_logic::build_palette_items(&q, &ov.missions, &remote_tasks, &remote_events)
    }

    pub fn move_omni_selection(&self, delta: isize) {
        let len = self.palette_items().len();
        let cur = self.omni.omni_selected_idx.get();
        let next = crate::store_logic::step_palette_selection(cur, delta, len);
        self.omni.omni_selected_idx.set(next);
    }

    pub fn execute_selected_palette_item(&self) {
        let items = self.palette_items();
        if items.is_empty() {
            return;
        }
        let idx = crate::store_logic::clamp_palette_selection(
            self.omni.omni_selected_idx.get(),
            items.len(),
        );
        self.execute_palette_action(items[idx].action.clone());
    }

    pub fn execute_palette_action(&self, action: crate::store_logic::PaletteAction) {
        use crate::store_logic::PaletteAction;
        match action {
            PaletteAction::QuickDispatch(prefill) => {
                self.enter_omni_dispatch_mode(&prefill);
            }
            PaletteAction::NewTaskComposer => {
                self.close_omni_palette();
                self.open_composer();
            }
            PaletteAction::ToggleSidebar => {
                self.close_omni_palette();
                self.nav.sidebar_open.update(|v| *v = !*v);
            }
            PaletteAction::FocusSidebarSearch => {
                self.close_omni_palette();
                self.focus_sidebar_search();
            }
            PaletteAction::OpenThemePicker => {
                self.close_omni_palette();
                self.conn.theme_modal_open.set(true);
            }
            PaletteAction::OpenShortcuts => {
                self.close_omni_palette();
                self.open_shortcuts_modal();
            }
            PaletteAction::SwitchView(tab) => {
                self.close_omni_palette();
                self.set_tab(&tab);
            }
            PaletteAction::SelectTask(task_id) => {
                self.close_omni_palette();
                self.select_task(&task_id);
            }
            PaletteAction::JumpToEvent { task_id, seq } => {
                self.close_omni_palette();
                self.select_task_at_seq(&task_id, seq);
            }
        }
    }

    pub fn open_shortcuts_modal(&self) {
        self.conn.shortcuts_modal_open.set(true);
    }

    pub fn close_shortcuts_modal(&self) {
        self.conn.shortcuts_modal_open.set(false);
    }

    pub fn toggle_shortcuts_modal(&self) {
        self.conn.shortcuts_modal_open.update(|v| *v = !*v);
    }

    pub fn focus_sidebar_search(&self) {
        self.nav.sidebar_open.set(true);
        if self.nav.active_tab.get() == "workflow_studio" {
            self.set_tab("task");
        }
        self.nav
            .sidebar_search_focus_seq
            .update(|seq| *seq = seq.saturating_add(1));
    }
}
