mod launch;
mod live;

use super::StudioRuntimeRow;
use super::helpers::{runtime_row_from_wf_node, wf_nodes_to_studio_nodes};
use crate::state::*;
use crate::studio_model as m;
use std::collections::{HashMap, HashSet};
use workstation_desktop_core::{
    ApplyImpactInput, ApplyModifiedNode, ApplyPrecheckError, ModalKind, StudioEvent, StudioIntent,
    analyze_apply_impact, check_apply_preconditions,
};

impl Store {
    // ---------- Instance graph actions ----------

    pub fn load_studio_instance(&self, task_id: &str) {
        if task_id.is_empty() {
            return;
        }
        let s = &self.wf_studio;
        s.mode.set("instance".into());
        s.instance_task_id.set(task_id.to_string());
        self.wf_studio.busy.set(true);
        let req_ticket = self.infra.reqs.studio.begin(format!("instance:{task_id}"));
        let tid = task_id.to_string();
        self.rpc_silent::<GetGraphResp, _>(
            "workflow.getGraph",
            json!({ "taskId": task_id }),
            20,
            move |st, res| {
                if !st.infra.reqs.studio.is_current(&req_ticket) {
                    return;
                }
                st.wf_studio.busy.set(false);
                let cur_target = if !st.wf_studio.instance_task_id.get().is_empty() {
                    st.wf_studio.instance_task_id.get()
                } else {
                    st.nav.selected_id.get()
                };
                match res {
                    Ok(g) => {
                        if g.task_id != cur_target && g.task_id != tid {
                            return;
                        }
                        st.apply_instance_graph_resp(&g, true);
                    }
                    Err(e) => st.set_notice(format!("加载实例工作流图失败: {}", e.message), "bad"),
                }
            },
        );
        self.refresh_studio_graph_history();
    }

    pub fn apply_instance_graph_resp(&self, g: &GetGraphResp, reset_view: bool) {
        let s = &self.wf_studio;
        s.mode.set("instance".into());
        s.instance_task_id.set(g.task_id.clone());
        let title = {
            let ov = self.nav.overview.get();
            ov.missions
                .iter()
                .find(|m| m.id == g.task_id)
                .map(|m| m.title.clone())
                .unwrap_or_else(|| g.task_id.clone())
        };
        s.instance_task_title.set(title);
        s.instance_cwd.set(g.cwd.clone());
        s.instance_verify.set(g.verify_commands.clone());
        s.instance_has_mobile.set(g.has_parent_mobile);
        s.instance_source_tpl_id
            .set(g.source_template_id.clone().unwrap_or_default());
        s.instance_source_tpl_ver
            .set(g.source_template_version.unwrap_or(0));
        s.instance_supported.set(g.supported);
        if !g.supported {
            self.infra.studio.history_seq.fetch_add(1, Ordering::SeqCst);
            s.graph_history.set(Vec::new());
            s.nodes.set(Vec::new());
            self.bump_studio_topology_and_cards();
            s.baseline_nodes.set(Vec::new());
            s.server_nodes_snapshot.set(Vec::new());
            s.positions.set(HashMap::new());
            s.graph_dirty.set(false);
            self.studio_reset_core_doc_from_signals(false);
            self.studio_set_banner_info(
                "当前任务不是 workflow 模式，没有动态工作流图。你可以从模板创建一个工作流任务。"
                    .into(),
            );
            return;
        }
        let nodes = wf_nodes_to_studio_nodes(&g.nodes);
        let map: HashMap<String, StudioRuntimeRow> = g
            .nodes
            .iter()
            .map(|n| {
                let id = workstation_desktop_core::instance_runtime_row_key(&n.node_id, &n.id);
                (id, runtime_row_from_wf_node(n))
            })
            .collect();
        s.runtime_map.set(map);
        s.base_graph_version.set(g.graph_version);
        s.server_graph_version.set(g.graph_version);
        let gname = workstation_desktop_core::instance_graph_display_name(&g.name, g.graph_version);
        let mp = workstation_desktop_core::instance_max_parallel_str(g.max_parallel);
        let layout = if g.layout.is_object()
            && g.layout
                .get("nodes")
                .and_then(Value::as_object)
                .map(|o| !o.is_empty())
                .unwrap_or(false)
        {
            g.layout.clone()
        } else {
            // Merge current positions if already viewing this task so refresh doesn't jump nodes.
            let cur_pos = s.positions.get();
            if g.task_id == s.instance_task_id.get() && !cur_pos.is_empty() && !reset_view {
                let vp = s.viewport.get();
                m::layout_value(&cur_pos, &nodes, vp.pan_x, vp.pan_y, vp.zoom)
            } else {
                json!({ "nodes": {} })
            }
        };
        if reset_view {
            self.load_doc_into_canvas(nodes.clone(), &layout, gname, mp, true);
        }
        if !reset_view {
            self.studio_apply_polled_remote_graph(g);
        }
        self.studio_recompute_local_validation();
    }

    pub fn studio_refresh_instance_runtime(&self) {
        let s = &self.wf_studio;
        if s.mode.get() != "instance" {
            return;
        }
        let tid = s.instance_task_id.get();
        if tid.is_empty() {
            return;
        }
        let my_seq = self.infra.studio.rt_seq.fetch_add(1, Ordering::SeqCst) + 1;
        self.rpc_silent::<GetGraphResp, _>(
            "workflow.getGraph",
            json!({ "taskId": tid }),
            15,
            move |st, res| {
                if st.infra.studio.rt_seq.load(Ordering::SeqCst) != my_seq {
                    return;
                }
                if let Ok(g) = res {
                    if st.wf_studio.instance_task_id.get() != g.task_id
                        || st.wf_studio.mode.get() != "instance"
                    {
                        return;
                    }
                    st.apply_instance_graph_resp(&g, false);
                }
            },
        );
    }

    pub fn refresh_studio_graph_history(&self) {
        let tid = self.wf_studio.instance_task_id.get();
        if tid.is_empty() {
            return;
        }
        let my_seq = self.infra.studio.history_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let tid_c = tid.clone();
        self.rpc_silent::<GraphHistoryResp, _>(
            "workflow.history",
            json!({ "taskId": tid, "limit": 30 }),
            15,
            move |st, res| {
                if st.infra.studio.history_seq.load(Ordering::SeqCst) != my_seq
                    || st.wf_studio.instance_task_id.get() != tid_c
                {
                    return;
                }
                if let Ok(r) = res {
                    st.wf_studio.graph_history.set(r.versions);
                }
            },
        );
    }

    pub fn studio_request_apply_instance(&self, start: bool) {
        self.flush_studio_local_validation_if_pending();
        let s = &self.wf_studio;
        let validation = s.validation.get();
        if let Err(err) = check_apply_preconditions(
            &s.instance_task_id.get(),
            start,
            validation.ok,
            validation.errors.len(),
        ) {
            if matches!(err, ApplyPrecheckError::ValidationFailed { .. }) {
                self.studio_select_right_tab("check");
            }
            self.set_notice(err.notice_message(), "warn");
            return;
        }

        let cur_nodes = s.nodes.get();
        let server_nodes = s.server_nodes_snapshot.get();
        let diff = m::compute_local_diff(&server_nodes, &cur_nodes);
        let runtime = s.runtime_map.get();

        let locked_node_ids: HashSet<String> = server_nodes
            .iter()
            .filter(|n| n.is_locked_flag())
            .map(|n| n.id.clone())
            .collect();
        let runtime_statuses: HashMap<String, String> = runtime
            .iter()
            .map(|(id, row)| (id.clone(), row.status.clone()))
            .collect();
        let modified: Vec<ApplyModifiedNode> = diff
            .modified
            .iter()
            .map(|mnode| {
                let base_n = server_nodes.iter().find(|n| n.id == mnode.id);
                let cur_n = cur_nodes.iter().find(|n| n.id == mnode.id);
                let exec_params_changed = match (base_n, cur_n) {
                    (Some(b), Some(c)) => m::exec_params_changed(b, c),
                    _ => false,
                };
                ApplyModifiedNode {
                    id: mnode.id.clone(),
                    exec_params_changed,
                    depends_on_changed: mnode.fields.iter().any(|f| f == "dependsOn"),
                }
            })
            .collect();

        let impact = analyze_apply_impact(&ApplyImpactInput {
            removed_nodes: diff.removed_nodes.clone(),
            removed_edges_count: diff.removed_edges.len(),
            modified,
            locked_node_ids,
            runtime_statuses,
            diff_summary_text: diff.summary_text(),
            diff_detail_lines: diff.detail_lines(),
        });

        if !impact.needs_confirm {
            self.studio_do_apply_instance(start, true, false, false);
            return;
        }

        s.apply_summary_text.set(impact.summary_text);
        s.apply_pending_start.set(start);
        s.apply_reset_changed_done.set(true);
        s.apply_reset_downstream.set(false);
        s.busy.set(false);
        self.studio_open_modal_core(ModalKind::ApplyConfirm);
    }

    pub fn studio_confirm_apply_modal(&self) {
        let s = &self.wf_studio;
        let start = s.apply_pending_start.get();
        let rcd = s.apply_reset_changed_done.get();
        let rds = s.apply_reset_downstream.get();
        self.studio_do_apply_instance(start, rcd, rds, true);
    }

    fn studio_do_apply_instance(
        &self,
        start: bool,
        reset_changed_done: bool,
        reset_downstream: bool,
        confirmed: bool,
    ) {
        self.flush_studio_local_validation_if_pending();
        let s = &self.wf_studio;
        let busy_applying = {
            self.wf_studio
                .studio_core
                .lock()
                .map(|c| c.apply_saving())
                .unwrap_or(false)
        };
        if busy_applying {
            return;
        }
        let tid = s.instance_task_id.get();
        if tid.is_empty() {
            return;
        }

        let cur_nodes = s.nodes.get();
        let server_nodes = s.server_nodes_snapshot.get();
        let diff = m::compute_local_diff(&server_nodes, &cur_nodes);
        let runtime = s.runtime_map.get();
        let is_done_rt = |id: &str| -> bool {
            runtime
                .get(id)
                .map(|r| matches!(r.status.as_str(), "done" | "skipped"))
                .unwrap_or(false)
        };

        let mut reset_ids: Vec<String> = Vec::new();
        if confirmed || reset_changed_done {
            for mnode in &diff.modified {
                let b = server_nodes.iter().find(|n| n.id == mnode.id);
                let c = cur_nodes.iter().find(|n| n.id == mnode.id);
                let exec_ch = match (b, c) {
                    (Some(bn), Some(cn)) => m::exec_params_changed(bn, cn),
                    _ => false,
                };
                if is_done_rt(&mnode.id) && ((exec_ch && reset_changed_done) || reset_downstream) {
                    reset_ids.push(mnode.id.clone());
                }
            }
        }
        if confirmed && reset_downstream {
            for mnode in &diff.modified {
                for d in m::downstream_closure_local(&cur_nodes, &mnode.id) {
                    if is_done_rt(&d) && !reset_ids.contains(&d) {
                        reset_ids.push(d);
                    }
                }
            }
        }
        reset_ids = m::dedup_strings(&reset_ids);

        let mut cancel_ids: Vec<String> = Vec::new();
        if confirmed {
            for id in diff
                .removed_nodes
                .iter()
                .map(|s| s.as_str())
                .chain(diff.modified.iter().map(|m| m.id.as_str()))
            {
                if runtime
                    .get(id)
                    .map(|r| r.status == "running")
                    .unwrap_or(false)
                    && !cancel_ids.iter().any(|x| x == id)
                {
                    cancel_ids.push(id.to_string());
                }
            }
        }

        let opts = workstation_domain::planner::ApplySpecOptions {
            reset_done_ids: reset_ids,
            reset_changed_done,
            force_locked: confirmed,
            cancel_node_ids: cancel_ids,
            detach_removed: false,
        };
        let win = self.studio_window_hint();
        self.studio_dispatch(
            StudioEvent::Intent(StudioIntent::Apply { start, opts }),
            &win,
        );
    }

    pub fn studio_rebase_to_latest_server(&self) {
        let win = self.studio_window_hint();
        self.studio_rebase_to_latest_server_in_window(&win);
    }

    pub fn studio_request_discard_local_edits(&self) {
        let tid = self.wf_studio.instance_task_id.get();
        if tid.is_empty() {
            return;
        }
        self.wf_studio.graph_dirty.set(false);
        self.wf_studio.draft_dirty.set(false);
        self.load_studio_instance(&tid);
    }

    pub fn studio_compare_graph_version(&self, gv: i64) {
        let tid = self.wf_studio.instance_task_id.get();
        if tid.is_empty() {
            return;
        }
        self.rpc_silent::<Value, _>(
            "workflow.getVersion",
            json!({ "taskId": tid, "graphVersion": gv }),
            15,
            move |st, res| match res {
                Ok(v) => {
                    let spec = v.get("spec").cloned().unwrap_or(Value::Null);
                    let hist_nodes: Vec<m::StudioNodeSpec> = spec
                        .get("nodes")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| {
                                    serde_json::from_value::<m::StudioNodeSpec>(x.clone()).ok()
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    let diff = m::compute_local_diff(&hist_nodes, &st.wf_studio.nodes.get());
                    st.wf_studio.history_diff_title.set(format!(
                        "图 v{} → 当前画布（{}）",
                        gv,
                        diff.summary_text()
                    ));
                    st.wf_studio.history_diff_lines.set(diff.detail_lines());
                }
                Err(e) => st.set_notice(format!("读取图版本失败: {}", e.message), "bad"),
            },
        );
    }

    pub fn studio_rollback_graph_version(&self, gv: i64) {
        let s = &self.wf_studio;
        let tid = s.instance_task_id.get();
        if tid.is_empty() || s.busy.get() {
            return;
        }
        s.busy.set(true);
        self.rpc_silent::<Value, _>(
            "workflow.rollback",
            json!({
                "taskId": tid, "targetGraphVersion": gv, "expectedGraphVersion": s.base_graph_version.get(),
                "start": false,
            }),
            20,
            move |st, res| {
                st.wf_studio.busy.set(false);
                match res {
                    Ok(v) => {
                        let ngv = v.get("graphVersion").and_then(Value::as_i64).unwrap_or(0);
                        st.set_notice(format!("已回滚到图 v{} 的拓扑并生成新图版本 v{}（未自动触发重跑，可检查后再运行）", gv, ngv), "ok");
                        st.load_studio_instance(&st.wf_studio.instance_task_id.get());
                    }
                    Err(e) => {
                        if e.code == "VERSION_CONFLICT" {
                            st.set_notice("图版本已变化导致回滚冲突，请刷新历史后重试", "warn");
                        } else {
                            st.set_notice(format!("回滚失败: {}", e.message), "bad");
                        }
                    }
                }
            },
        );
    }
}
