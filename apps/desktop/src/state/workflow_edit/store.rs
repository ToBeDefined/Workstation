use super::*;

impl Store {
    pub fn wf_active_nodes(&self) -> Vec<NodeViewDto> {
        if self.wf.wf_graph_supported.get() {
            self.wf.wf_graph_nodes.get()
        } else {
            self.mission.ledger.get().workflow_nodes.clone()
        }
    }

    pub fn refresh_workflow_graph(&self) {
        let tid = self.nav.selected_id.get();
        if tid.is_empty() {
            return;
        }
        let tid_check = tid.clone();
        let req_ticket = self.infra.reqs.wf_graph.begin(tid_check.clone());
        self.rpc_silent::<GetGraphResp, _>(
            "workflow.getGraph",
            json!({ "taskId": tid }),
            15,
            move |st, res| {
                if st.nav.selected_id.get() != tid_check || !st.infra.reqs.wf_graph.is_current(&req_ticket) {
                    return;
                }
                match res {
                    Ok(g) => {
                        st.wf.wf_graph_supported.set(g.supported);
                        st.wf.wf_graph_version.set(g.graph_version);
                        st.wf.wf_max_parallel.set(if g.max_parallel > 0 { g.max_parallel } else { 3 }.to_string());
                        st.wf.wf_graph_nodes.set(g.nodes);
                        st.wf.wf_graph_error.set(String::new());
                    }
                    Err(e) => {
                        st.wf.wf_graph_supported.set(false);
                        let msg_l = e.message.to_lowercase();
                        if e.code == "METHOD_NOT_FOUND" || msg_l.contains("method not found") || msg_l.contains("unknown method") {
                            st.wf.wf_graph_error.set("后台 workstation-server 版本较旧，暂不支持动态图 RPC（当前展示只读节点状态）。方便时运行 make install-local 重启后台服务即可解锁在线增删改。".to_string());
                        } else {
                            st.wf.wf_graph_error.set(format!("动态图信息暂不可用：{}（已展示只读节点状态）", e.message));
                        }
                    }
                }
            },
        );
    }

    fn wf_leaf_deps(&self, exclude_id: &str) -> String {
        let nodes: Vec<NodeViewDto> = self
            .wf_active_nodes()
            .into_iter()
            .filter(|n| n.node_id != exclude_id)
            .collect();
        if nodes.is_empty() {
            return String::new();
        }
        let depended: HashSet<&str> = nodes
            .iter()
            .flat_map(|n| n.depends_on.iter().map(|s| s.as_str()))
            .filter(|d| *d != exclude_id)
            .collect();
        let leaves: Vec<String> = nodes
            .iter()
            .filter(|n| !depended.contains(n.node_id.as_str()))
            .map(|n| n.node_id.clone())
            .collect();
        leaves.join(",")
    }

    pub fn open_wf_add_node(&self, preset: &str) {
        let deps = if preset == "root" {
            String::new()
        } else {
            self.wf_leaf_deps("")
        };
        self.wf.wf_edit_target_id.set(String::new());
        self.wf.wf_node_id.set(String::new());
        self.wf.wf_node_title.set(String::new());
        self.wf.wf_node_kind.set("command".to_string());
        self.wf.wf_node_goal.set(String::new());
        self.wf.wf_node_command.set(String::new());
        self.wf.wf_node_deps.set(deps);
        self.wf.wf_node_reset_rerun.set(false);
        self.wf.wf_busy.set(false);
        self.wf.wf_node_modal_open.set(true);
    }

    pub fn open_wf_edit_node(&self, node_id: &str) {
        let Some(n) = self
            .wf_active_nodes()
            .into_iter()
            .find(|n| n.node_id == node_id)
        else {
            self.set_notice("未找到该节点，请先刷新工作流图", "warn");
            return;
        };
        self.wf.wf_edit_target_id.set(n.node_id.clone());
        self.wf.wf_node_id.set(n.node_id.clone());
        self.wf.wf_node_title.set(n.title.clone());
        self.wf.wf_node_kind.set(if n.kind.is_empty() {
            "command".to_string()
        } else {
            n.kind.clone()
        });
        self.wf.wf_node_goal.set(n.goal.clone().unwrap_or_default());
        self.wf
            .wf_node_command
            .set(n.command.clone().unwrap_or_default());
        self.wf.wf_node_deps.set(n.depends_on.join(","));
        self.wf
            .wf_node_reset_rerun
            .set(matches!(n.status.as_str(), "failed" | "cancelled"));
        self.wf.wf_busy.set(false);
        self.wf.wf_node_modal_open.set(true);
    }

    pub fn toggle_wf_draft_dep(&self, dep_id: &str) {
        if dep_id == self.wf.wf_edit_target_id.get() {
            return;
        }
        let next = toggle_dep_in_list(&self.wf.wf_node_deps.get(), dep_id);
        self.wf.wf_node_deps.set(next);
    }

    pub fn wf_draft_deps_preset(&self, preset: &str) {
        if preset == "root" {
            self.wf.wf_node_deps.set(String::new());
        } else {
            self.wf
                .wf_node_deps
                .set(self.wf_leaf_deps(&self.wf.wf_edit_target_id.get()));
        }
    }

    pub fn save_wf_node(&self) {
        if self.wf.wf_busy.get() {
            return;
        }
        let tid = self.nav.selected_id.get();
        if tid.is_empty() {
            self.set_notice("请先选择工作流任务", "warn");
            return;
        }
        let title = self.wf.wf_node_title.get().trim().to_string();
        if title.is_empty() {
            self.set_notice("请填写节点标题", "warn");
            return;
        }
        let kind = self.wf.wf_node_kind.get();
        let kind = if kind.is_empty() {
            "command".to_string()
        } else {
            kind
        };
        if !matches!(kind.as_str(), "command" | "agent" | "mobile") {
            self.set_notice("节点类型必须是 command / agent / mobile", "warn");
            return;
        }
        let goal = self.wf.wf_node_goal.get().trim().to_string();
        let command = self.wf.wf_node_command.get().trim().to_string();
        let deps = parse_dep_list(&self.wf.wf_node_deps.get());
        if deps.iter().any(|d| d == &self.wf.wf_edit_target_id.get()) {
            self.set_notice("节点不能依赖自身", "bad");
            return;
        }

        let edit_id = self.wf.wf_edit_target_id.get();
        let mut ops: Vec<Value> = Vec::new();
        if edit_id.is_empty() {
            let new_id = self.wf.wf_node_id.get().trim().to_string();
            let node_json = json!({
                "id": new_id,
                "title": title,
                "kind": kind,
                "goal": if goal.is_empty() { Value::Null } else { json!(goal) },
                "command": if command.is_empty() { Value::Null } else { json!(command) },
                "dependsOn": deps,
                "verifyCommands": [],
            });
            ops.push(
                json!({ "op": "addNode", "node": node_json, "insertAfter": deps, "before": [] }),
            );
        } else {
            let orig = self
                .wf_active_nodes()
                .into_iter()
                .find(|n| n.node_id == edit_id);
            let orig_status = orig
                .as_ref()
                .map(|n| n.status.as_str())
                .unwrap_or("pending")
                .to_string();
            let orig_deps = orig
                .as_ref()
                .map(|n| n.depends_on.clone())
                .unwrap_or_default();
            let is_done_like = matches!(orig_status.as_str(), "done" | "skipped");
            let reset_rerun = self.wf.wf_node_reset_rerun.get();
            if is_done_like && !reset_rerun {
                self.set_notice("该节点已完成；修改参数或依赖请勾选「保存后立即重跑」，或关闭弹窗后直接点击「重跑」", "warn");
                return;
            }
            ops.push(json!({
                "op": "updateNode",
                "nodeId": edit_id,
                "patch": { "title": title, "kind": kind, "goal": goal, "command": command },
                "resetToPending": reset_rerun,
            }));
            if !deps_eq_unordered(&deps, &orig_deps) {
                ops.push(json!({ "op": "setDependencies", "nodeId": edit_id, "dependsOn": deps }));
            }
            if reset_rerun {
                ops.push(
                    json!({ "op": "retryNode", "nodeId": edit_id, "includeDownstream": false }),
                );
            }
        }

        let mut params = json!({
            "taskId": tid,
            "ops": ops,
            "actor": "desktop-nsh",
            "reason": if edit_id.is_empty() { "桌面添加工作流节点" } else { "桌面编辑工作流节点" },
            "idempotencyKey": format!("ui-save-{}-{}", tid, now_ms()),
        });
        let gv = self.wf.wf_graph_version.get();
        if gv > 0 {
            params["expectedGraphVersion"] = json!(gv);
        }

        self.wf.wf_busy.set(true);
        self.rpc_silent::<Value, _>("workflow.mutate", params, 20, move |st, res| {
            st.wf.wf_busy.set(false);
            match res {
                Ok(v) => {
                    st.wf.wf_node_modal_open.set(false);
                    let ver = v.get("graphVersion").and_then(Value::as_i64).unwrap_or(0);
                    let rewired = v.get("rewiredEdges").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
                    let warn0 = v
                        .get("warnings")
                        .and_then(Value::as_array)
                        .and_then(|a| a.first())
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let mut msg = format!("工作流节点已保存（图 v{}）", ver);
                    if rewired > 0 {
                        msg.push_str(&format!(" · 自动接线 {} 处", rewired));
                    }
                    if !warn0.is_empty() {
                        msg.push_str(&format!(" · 提示：{}", crate::timeline::truncate_chars(warn0, 80)));
                    }
                    st.set_notice(msg, "ok");
                    st.refresh_workflow_graph();
                    st.refresh_ledger();
                    st.refresh_overview();
                }
                Err(e) => {
                    if e.code == "VERSION_CONFLICT" {
                        st.refresh_workflow_graph();
                        st.set_notice("图已被其他窗口或操作更新（版本冲突），你的草稿已保留并已拉取最新图；请确认后再次点击保存", "warn");
                    } else {
                        st.set_notice(format!("保存节点失败: {} {}", e.code, e.message), "bad");
                    }
                }
            }
        });
    }

    pub fn request_wf_remove(&self, node_id: &str) {
        let nodes = self.wf_active_nodes();
        let Some(target) = nodes.iter().find(|n| n.node_id == node_id) else {
            self.set_notice("未找到要移除的节点，请刷新后重试", "warn");
            return;
        };
        let mut preview = remove_bypass_preview(&nodes, node_id);
        if target.locked {
            preview = format!(
                "注意：该节点标记为 locked 关键锚点，本次将强制移除。\n{}",
                preview
            );
        }
        self.wf.wf_remove_target_id.set(node_id.to_string());
        self.wf.wf_remove_preview.set(preview);
        self.wf.wf_busy.set(false);
        self.wf.wf_remove_open.set(true);
    }

    pub fn cancel_wf_remove(&self) {
        self.wf.wf_remove_open.set(false);
    }

    pub fn confirm_wf_remove(&self) {
        if self.wf.wf_busy.get() {
            return;
        }
        let tid = self.nav.selected_id.get();
        let target = self.wf.wf_remove_target_id.get();
        if tid.is_empty() || target.is_empty() {
            return;
        }
        let mut params = json!({
            "taskId": tid,
            "ops": [{ "op": "removeNode", "nodeId": target, "rewire": "bypass", "force": true }],
            "actor": "desktop-nsh",
            "reason": "桌面移除工作流节点（bypass 接线）",
            "idempotencyKey": format!("ui-rm-{}-{}-{}", tid, target, now_ms()),
        });
        let gv = self.wf.wf_graph_version.get();
        if gv > 0 {
            params["expectedGraphVersion"] = json!(gv);
        }
        self.wf.wf_busy.set(true);
        self.rpc_silent::<Value, _>("workflow.mutate", params, 20, move |st, res| {
            st.wf.wf_busy.set(false);
            match res {
                Ok(v) => {
                    st.wf.wf_remove_open.set(false);
                    let ver = v.get("graphVersion").and_then(Value::as_i64).unwrap_or(0);
                    st.set_notice(
                        format!("节点已移除，下游已按 bypass 自动接线（图 v{}）", ver),
                        "ok",
                    );
                    st.refresh_workflow_graph();
                    st.refresh_ledger();
                    st.refresh_overview();
                }
                Err(e) => {
                    if e.code == "VERSION_CONFLICT" {
                        st.refresh_workflow_graph();
                        st.set_notice("图版本已变化，已为你刷新最新图；请重新确认移除", "warn");
                    } else {
                        st.set_notice(format!("移除节点失败: {} {}", e.code, e.message), "bad");
                    }
                }
            }
        });
    }

    pub fn retry_wf_node(&self, node_id: &str, include_downstream: bool) {
        let tid = self.nav.selected_id.get();
        if tid.is_empty() || self.wf.wf_busy.get() {
            return;
        }
        let mut params = json!({
            "taskId": tid,
            "ops": [{ "op": "retryNode", "nodeId": node_id, "includeDownstream": include_downstream }],
            "actor": "desktop-nsh",
            "reason": "桌面重跑工作流节点",
            "idempotencyKey": format!("ui-retry-{}-{}-{}", tid, node_id, now_ms()),
        });
        let gv = self.wf.wf_graph_version.get();
        if gv > 0 {
            params["expectedGraphVersion"] = json!(gv);
        }
        self.wf.wf_busy.set(true);
        self.rpc_silent::<Value, _>("workflow.mutate", params, 20, move |st, res| {
            st.wf.wf_busy.set(false);
            match res {
                Ok(v) => {
                    let ver = v.get("graphVersion").and_then(Value::as_i64).unwrap_or(0);
                    st.set_notice(
                        format!("已提交节点重跑（图 v{}），仅调度受影响节点", ver),
                        "ok",
                    );
                    st.refresh_workflow_graph();
                    st.refresh_ledger();
                    st.refresh_overview();
                }
                Err(e) => {
                    if e.code == "VERSION_CONFLICT" {
                        st.refresh_workflow_graph();
                    }
                    st.set_notice(format!("重跑提交失败: {} {}", e.code, e.message), "bad");
                }
            }
        });
    }

    pub fn set_wf_max_parallel(&self, val: &str) {
        let Ok(mp) = val.parse::<usize>() else { return };
        if !(1..=16).contains(&mp) || self.wf.wf_busy.get() {
            return;
        }
        let tid = self.nav.selected_id.get();
        if tid.is_empty() {
            return;
        }
        self.wf.wf_max_parallel.set(mp.to_string());
        let mut params = json!({
            "taskId": tid,
            "ops": [{ "op": "setMaxParallel", "maxParallel": mp }],
            "actor": "desktop-nsh",
            "reason": "桌面调整工作流并发上限",
        });
        let gv = self.wf.wf_graph_version.get();
        if gv > 0 {
            params["expectedGraphVersion"] = json!(gv);
        }
        self.rpc_silent::<Value, _>("workflow.mutate", params, 15, move |st, res| {
            match res {
                Ok(_) => st.set_notice(format!("工作流最大并发已调整为 {}", mp), "ok"),
                Err(e) => st.set_notice(format!("调整并发失败: {}", e.message), "bad"),
            }
            st.refresh_workflow_graph();
        });
    }
}
