use super::*;

impl Store {
    pub fn studio_open_launch_modal(&self) {
        self.flush_studio_local_validation_if_pending();
        let s = &self.wf_studio;
        let v = s.validation.get();
        if !v.ok {
            self.studio_select_right_tab("check");
            self.set_notice(
                format!("预检存在 {} 个错误，请先修复再新建任务", v.errors.len()),
                "warn",
            );
            return;
        }
        if s.launch_cwd.get().trim().is_empty() {
            let cwd = if s.mode.get() == "instance" && !s.instance_cwd.get().is_empty() {
                s.instance_cwd.get()
            } else {
                self.launch.launch_cwd.get()
            };
            s.launch_cwd.set(cwd);
        }
        if s.launch_verify.get().trim().is_empty() && !s.instance_verify.get().is_empty() {
            s.launch_verify.set(s.instance_verify.get().join("\n"));
        }
        s.busy.set(false);
        self.studio_open_modal_core(ModalKind::Launch);
    }

    pub fn studio_confirm_launch(&self) {
        self.flush_studio_local_validation_if_pending();
        let s = &self.wf_studio;
        if s.busy.get() {
            return;
        }
        let goal = s.launch_goal.get().trim().to_string();
        if goal.is_empty() {
            self.set_notice("请填写任务总目标（会注入到 {{goal}} 变量）", "warn");
            return;
        }
        if !s.validation.get().ok {
            self.studio_close_modal_core(ModalKind::Launch);
            self.studio_select_right_tab("check");
            self.set_notice("图预检存在错误，请先修复", "warn");
            return;
        }
        s.busy.set(true);
        let vc = m::split_commands_text(&s.launch_verify.get());
        let mut params = json!({
            "goal": goal, "mode": "workflow",
            "workflowSpec": self.build_studio_spec_value(),
            "workflowLayout": self.build_studio_layout_value(),
            "driverKind": if s.launch_driver.get().trim().is_empty() { "omp-rpc".to_string() } else { s.launch_driver.get().trim().to_string() },
            "isolationMode": if s.launch_iso.get().trim().is_empty() { "in-place".to_string() } else { s.launch_iso.get() },
            "autonomyProfile": s.launch_auto.get(),
            "autoStart": s.launch_autostart.get(),
            "idempotencyKey": format!("studio-launch-{}", now_ms()),
        });
        let cwd = s.launch_cwd.get().trim().to_string();
        if !cwd.is_empty() {
            params["cwd"] = json!(cwd);
        }
        if !vc.is_empty() {
            params["verifyCommands"] = json!(vc);
        }
        if let Ok(b) = s.launch_budget.get().trim().parse::<f64>()
            && b > 0.0
        {
            params["budgetUsd"] = json!(b);
        }
        if s.mode.get() == "template" && !s.current_tpl_id.get().is_empty() {
            params["templateId"] = json!(s.current_tpl_id.get());
            if s.current_tpl_head_version.get() > 0 {
                params["templateVersion"] = json!(s.current_tpl_head_version.get());
            }
        }
        self.rpc_silent::<Value, _>("workstation.launch", params, 30, move |st, res| {
            st.wf_studio.busy.set(false);
            match res {
                Ok(v) => {
                    let tid = v
                        .get("taskId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if tid.is_empty() {
                        st.set_notice("启动响应缺少 taskId", "bad");
                        return;
                    }
                    st.studio_close_modal_core(ModalKind::Launch);
                    st.refresh_studio_templates();
                    st.select_task(&tid);
                    st.mission.detail_tab.set("context".to_string());
                    st.capsule.ctx_subtab.set("dag".to_string());
                    let auto = v.get("started").and_then(Value::as_bool).unwrap_or(false);
                    st.set_notice(
                        format!(
                            "已用当前编排图创建工作流任务 {}（{}）",
                            tid,
                            if auto {
                                "已进入自主执行"
                            } else {
                                "已创建待启动"
                            }
                        ),
                        "ok",
                    );
                    st.refresh_overview();
                    st.refresh_ledger();
                }
                Err(e) => st.set_notice(format!("从图新建任务失败: {}", e.message), "bad"),
            }
        });
    }

    pub fn studio_run_server_preflight_now(&self) {
        self.send_server_preflight_rpc(true);
    }

    fn send_server_preflight_rpc(&self, show_feedback: bool) {
        let s = &self.wf_studio;
        if self.infra.studio.val_inflight.load(Ordering::SeqCst) {
            return;
        }
        self.infra.studio.val_inflight.store(true, Ordering::SeqCst);
        self.infra.studio.val_dirty.store(false, Ordering::SeqCst);
        self.infra
            .studio
            .last_val_req_ms
            .store(now_ms(), Ordering::SeqCst);
        let doc_epoch = self.infra.studio.doc_epoch.load(Ordering::SeqCst);
        let mode = if s.mode.get() == "instance" {
            "instance"
        } else {
            "template"
        };
        let cwd = if s.mode.get() == "instance" {
            s.instance_cwd.get()
        } else {
            s.launch_cwd.get()
        };
        let verify = if s.mode.get() == "instance" {
            s.instance_verify.get()
        } else {
            Vec::new()
        };
        let spec = self.build_studio_spec_value();
        self.rpc_silent::<Value, _>(
            "workflow.validate",
            json!({ "spec": spec, "mode": mode, "cwd": cwd, "verifyCommands": verify, "hasParentMobile": s.instance_has_mobile.get() }),
            15,
            move |st, res| {
                st.infra.studio.val_inflight.store(false, Ordering::SeqCst);
                if let Ok(v) = res {
                    if let Some(arr) = v.get("detectedCommands").and_then(Value::as_array) {
                        let cmds: Vec<String> = arr.iter().filter_map(Value::as_str).map(|s| s.to_string()).collect();
                        if st.wf_studio.detected_commands.get() != cmds {
                            st.wf_studio.detected_commands.set(cmds);
                            st.studio_recompute_local_validation();
                        }
                    }
                    // Apply server cross-check only if document has not changed since request.
                    if doc_epoch == st.infra.studio.doc_epoch.load(Ordering::SeqCst)
                        && let Ok(parsed) = serde_json::from_value::<WorkflowValidation>(v)
                    {
                        st.set_studio_validation(parsed);
                    }
                    if show_feedback { st.set_notice("服务端预检已完成（含目录验收命令探测）", "ok"); }
                } else if show_feedback {
                    st.set_notice("服务端预检暂不可用（后台版本可能较旧），当前展示本地预检结果", "warn");
                }
            },
        );
    }

    /// Driven every ~110ms from Store::engine_tick.
    pub fn tick_workflow_studio(&self) {
        let s = &self.wf_studio;
        let active = self.nav.active_tab.get() == "workflow_studio" || s.window_open.get();
        if !active {
            return;
        }
        let now = now_ms();
        let dragging = self.infra.studio.drag.lock().unwrap().is_some();

        // 0. Debounced local preflight validation for lightweight inspector text edits.
        let local_val_due = self.infra.studio.local_val_due_ms.load(Ordering::SeqCst);
        if !dragging && local_val_due > 0 && now >= local_val_due {
            self.infra
                .studio
                .local_val_due_ms
                .store(0, Ordering::SeqCst);
            self.studio_recompute_local_validation();
        }

        // 1. Debounced template draft autosave (never touches builtin or unpublished in-memory id).
        let autosave_due = self.infra.studio.autosave_due_ms.load(Ordering::SeqCst);
        if !dragging && autosave_due > 0 && now >= autosave_due {
            if s.mode.get() == "template"
                && !s.current_tpl_builtin.get()
                && !s.current_tpl_id.get().is_empty()
                && s.draft_dirty.get()
                && self.studio_can_autosave_now()
            {
                self.infra.studio.autosave_due_ms.store(0, Ordering::SeqCst);
                self.save_studio_draft_now(true);
            } else if !s.draft_dirty.get() {
                self.infra.studio.autosave_due_ms.store(0, Ordering::SeqCst);
            }
        }

        // 2. Debounced instance layout save (never bumps graph_version).
        let layout_due = self.infra.studio.layout_due_ms.load(Ordering::SeqCst);
        if !dragging && layout_due > 0 && now >= layout_due {
            self.infra.studio.layout_due_ms.store(0, Ordering::SeqCst);
            if s.mode.get() == "instance" && !s.instance_task_id.get().is_empty() {
                self.studio_dispatch(StudioEvent::Intent(StudioIntent::SaveLayout), "main");
            } else {
                s.layout_dirty.set(false);
            }
        }

        // 3. Debounced authoritative server preflight cross-check.
        if self.infra.studio.val_dirty.load(Ordering::SeqCst)
            && now.saturating_sub(self.infra.studio.last_val_edit_ms.load(Ordering::SeqCst)) >= 750
            && now.saturating_sub(self.infra.studio.last_val_req_ms.load(Ordering::SeqCst)) >= 1200
        {
            self.send_server_preflight_rpc(false);
        }

        // 4. Periodic instance runtime overlay poll (updates statuses without clobbering local edits).
        if s.mode.get() == "instance"
            && !s.instance_task_id.get().is_empty()
            && now.saturating_sub(self.infra.studio.last_poll_ms.load(Ordering::SeqCst)) >= 2500
        {
            self.infra.studio.last_poll_ms.store(now, Ordering::SeqCst);
            self.studio_refresh_instance_runtime();
            self.refresh_studio_graph_history();
        }
    }
}
