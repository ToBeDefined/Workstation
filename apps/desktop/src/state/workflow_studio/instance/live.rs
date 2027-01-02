use super::*;

impl Store {
    pub fn studio_retry_live_node(&self, node_id: &str, include_downstream: bool) {
        let s = &self.wf_studio;
        let tid = s.instance_task_id.get();
        if tid.is_empty() || s.busy.get() {
            return;
        }
        s.busy.set(true);
        let mut params = json!({
            "taskId": tid,
            "ops": [{ "op": "retryNode", "nodeId": node_id, "includeDownstream": include_downstream }],
            "actor": "desktop-nsh-studio", "reason": "实例画布立即重跑节点",
            "idempotencyKey": format!("studio-live-retry-{}-{}", tid, now_ms()),
        });
        let gv = s.server_graph_version.get();
        if gv > 0 {
            params["expectedGraphVersion"] = json!(gv);
        }
        self.rpc_silent::<Value, _>("workflow.mutate", params, 20, move |st, res| {
            st.wf_studio.busy.set(false);
            match res {
                Ok(_) => {
                    st.set_notice("已提交节点重跑（立即作用于线上实例）", "ok");
                    st.studio_refresh_instance_runtime();
                    st.refresh_studio_graph_history();
                    st.refresh_ledger();
                }
                Err(e) => st.set_notice(format!("重跑失败: {}", e.message), "bad"),
            }
        });
    }

    pub fn studio_request_cancel_live_node(&self, node_id: &str) {
        let s = &self.wf_studio;
        let tid = s.instance_task_id.get();
        if tid.is_empty() || s.busy.get() || node_id.is_empty() {
            return;
        }
        let Some(row) = s.runtime_map.get().get(node_id).cloned() else {
            return;
        };
        if !matches!(row.status.as_str(), "running" | "queued") {
            return;
        }
        let title = s
            .nodes
            .get()
            .into_iter()
            .find(|n| n.id == node_id)
            .map(|n| n.title)
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| node_id.to_string());
        s.cancel_node_id.set(node_id.to_string());
        s.cancel_node_title.set(title);
        self.studio_open_modal_core(ModalKind::CancelLiveNode);
    }

    pub fn studio_confirm_cancel_live_node(&self) {
        let node_id = self.wf_studio.cancel_node_id.get();
        self.studio_close_modal_core(ModalKind::CancelLiveNode);
        if !node_id.is_empty() {
            self.studio_cancel_live_node(&node_id);
        }
    }

    pub fn studio_cancel_live_node(&self, node_id: &str) {
        let s = &self.wf_studio;
        let tid = s.instance_task_id.get();
        if tid.is_empty() || s.busy.get() {
            return;
        }
        s.busy.set(true);
        let mut params = json!({
            "taskId": tid,
            "ops": [{ "op": "cancelNode", "nodeId": node_id }],
            "actor": "desktop-nsh-studio", "reason": "实例画布立即取消节点（等待人工重跑）",
            "idempotencyKey": format!("studio-live-cancel-{}-{}", tid, now_ms()),
        });
        let gv = s.server_graph_version.get();
        if gv > 0 {
            params["expectedGraphVersion"] = json!(gv);
        }
        self.rpc_silent::<Value, _>("workflow.mutate", params, 20, move |st, res| {
            st.wf_studio.busy.set(false);
            match res {
                Ok(_) => {
                    st.set_notice(
                        "已取消该运行节点（节点进入已取消待恢复态，可随时重跑）",
                        "ok",
                    );
                    st.studio_refresh_instance_runtime();
                    st.refresh_ledger();
                }
                Err(e) => st.set_notice(format!("取消节点失败: {}", e.message), "bad"),
            }
        });
    }

    pub fn studio_save_instance_as_template(&self) {
        let tid = if self.wf_studio.mode.get() == "instance"
            && !self.wf_studio.instance_task_id.get().is_empty()
        {
            self.wf_studio.instance_task_id.get()
        } else {
            self.nav.selected_id.get()
        };
        if tid.is_empty() {
            self.set_notice("请先选择要另存为模板的任务", "warn");
            return;
        }
        self.rpc_silent::<GetGraphResp, _>(
            "workflow.getGraph",
            json!({ "taskId": tid }),
            15,
            move |st, res| match res {
                Ok(g) if g.supported => {
                    let s = &st.wf_studio;
                    let cur_nodes = s.nodes.get();
                    let (nodes, layout, name) = if s.mode.get() == "instance"
                        && s.instance_task_id.get() == tid
                        && !cur_nodes.is_empty()
                    {
                        let vp = s.viewport.get();
                        let pos_map = m::layout_value(
                            &s.positions.get(),
                            &cur_nodes,
                            vp.pan_x,
                            vp.pan_y,
                            vp.zoom,
                        );
                        (
                            cur_nodes,
                            pos_map,
                            format!(
                                "{} 模板",
                                if s.instance_task_title.get().is_empty() {
                                    "自定义工作流".into()
                                } else {
                                    s.instance_task_title.get()
                                }
                            ),
                        )
                    } else {
                        let ns = wf_nodes_to_studio_nodes(&g.nodes);
                        (
                            ns,
                            g.layout.clone(),
                            format!(
                                "工作流模板 {}",
                                crate::timeline::truncate_chars(&g.task_id, 10)
                            ),
                        )
                    };
                    st.load_doc_into_canvas(
                        nodes,
                        &layout,
                        name.clone(),
                        g.max_parallel.max(1).to_string(),
                        true,
                    );
                    let s = &st.wf_studio;
                    s.mode.set("template".into());
                    s.current_tpl_id.set(String::new());
                    s.current_tpl_builtin.set(false);
                    s.current_tpl_head_version.set(0);
                    s.current_tpl_updated_at.set(0);
                    s.published_spec.set(None);
                    s.loaded_from_draft.set(false);
                    s.left_tab.set("templates".into());
                    st.nav.active_tab.set("workflow_studio".to_string());
                    s.baseline_nodes.set(Vec::new());
                    s.baseline_name.set(String::new());
                    st.studio_sync_core_base_from_signals();
                    st.studio_open_save_as_modal();
                }
                Ok(_) => st.set_notice("该任务不是工作流模式，无法另存为工作流模板", "warn"),
                Err(e) => st.set_notice(format!("读取任务图失败: {}", e.message), "bad"),
            },
        );
    }
}
