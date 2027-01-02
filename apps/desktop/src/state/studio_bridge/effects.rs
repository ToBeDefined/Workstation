use super::ApplyEffectArgs;
use crate::state::{Store, now_ms};
use crate::studio_model as m;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use workstation_desktop_core::{
    ApplyAckOk, DocSnapshot, DraftAckOk, Effect, StudioEvent, WireFailure,
    spec_value_from_snapshot, studio_nodes_vec, to_domain_node,
};
use workstation_domain::WorkflowNodeSpec;

impl Store {
    pub(super) fn studio_exec_effects(&self, effects: Vec<Effect>, window_id: &str) {
        for eff in effects {
            match eff {
                Effect::PushUndoSnapshot => {}
                Effect::ScheduleAutosave { after_ms } => {
                    let now = now_ms();
                    self.infra
                        .studio
                        .autosave_due_ms
                        .store(now + after_ms.max(0) as u64, Ordering::SeqCst);
                }
                Effect::ScheduleLayoutSave { after_ms } => {
                    let now = now_ms();
                    self.infra
                        .studio
                        .layout_due_ms
                        .store(now + after_ms.max(0) as u64, Ordering::SeqCst);
                }
                Effect::ShowNotice { text, tone } => {
                    self.set_notice(text, &tone);
                }
                Effect::RefreshTemplates => {
                    self.refresh_studio_templates();
                }
                Effect::RefreshInstanceRuntime => {
                    self.studio_refresh_instance_runtime();
                }
                Effect::RefreshInstanceAfterApply {
                    start,
                    graph_version,
                    noop,
                } => {
                    if noop {
                        self.set_notice("画布与线上图一致，无图版本变更", "info");
                        self.studio_refresh_instance_runtime();
                    } else {
                        self.studio_refresh_instance_runtime();
                        self.refresh_studio_graph_history();
                        self.refresh_ledger();
                        self.refresh_overview();
                        self.set_notice(
                            if start {
                                format!(
                                    "已原子应用到任务实例（图 v{}），待执行节点自动进入调度",
                                    graph_version
                                )
                            } else {
                                format!(
                                    "图定义已保存到任务（图 v{}），未自动唤醒暂停/终态任务",
                                    graph_version
                                )
                            },
                            "ok",
                        );
                    }
                }
                Effect::SaveDraftRpc {
                    request_id,
                    sent_snapshot,
                    force,
                    silent,
                    expected_updated_at,
                    ..
                } => {
                    self.studio_run_draft_save_effect(
                        request_id,
                        sent_snapshot,
                        force,
                        silent,
                        expected_updated_at,
                        window_id,
                    );
                }
                Effect::LayoutSaveRpc {
                    request_id,
                    sent_snapshot,
                    ..
                } => {
                    self.studio_run_layout_save_effect(request_id, sent_snapshot, window_id);
                }
                Effect::ApplySpecRpc {
                    request_id,
                    task_id,
                    sent_snapshot,
                    start,
                    opts,
                    expected_graph_version,
                    ..
                } => {
                    self.studio_run_apply_effect(ApplyEffectArgs {
                        request_id,
                        task_id,
                        snap: sent_snapshot,
                        start,
                        opts,
                        expected_graph_version,
                        window_id,
                    });
                }
                Effect::FetchRemoteGraph {
                    task_id,
                    owner_window_id,
                    ..
                } => {
                    self.studio_run_fetch_remote_for_merge(task_id, owner_window_id, window_id);
                }
            }
        }
    }

    fn studio_run_draft_save_effect(
        &self,
        request_id: u64,
        snap: DocSnapshot,
        force: bool,
        _silent: bool,
        expected_updated_at: i64,
        window_id: &str,
    ) {
        let s = &self.wf_studio;
        let id = s.current_tpl_id.get();
        if id.is_empty() || s.current_tpl_builtin.get() {
            let win = window_id.to_string();
            self.studio_dispatch(
                StudioEvent::DraftSaveAck {
                    request_id,
                    result: Err(WireFailure::new("ABORTED", "模板未打开，已取消草稿保存")),
                },
                &win,
            );
            return;
        }
        let fallback_name = s.current_tpl_name.get();
        let vp = s.viewport.get();
        let mut params = json!({
            "id": id,
            "spec": spec_value_from_snapshot(&snap, &fallback_name),
            "layout": m::layout_value(&snap.positions, &studio_nodes_vec(&snap), vp.pan_x, vp.pan_y, vp.zoom),
            "name": s.current_tpl_name.get(),
            "description": s.current_tpl_desc.get(),
            "category": s.current_tpl_category.get(),
            "tags": crate::state::workflow_studio::parse_tags_text(&s.current_tpl_tags.get()),
            "force": force,
        });
        let upd = if expected_updated_at > 0 {
            expected_updated_at
        } else {
            s.current_tpl_updated_at.get()
        };
        if upd > 0 && !force {
            params["expectedUpdatedAt"] = json!(upd);
        }
        s.busy.set(true);
        let win = window_id.to_string();
        self.rpc_silent::<Value, _>("workflow.saveDraft", params, 20, move |st, res| {
            let result = match res {
                Ok(v) => {
                    let saved_at = v
                        .get("updatedAt")
                        .and_then(Value::as_i64)
                        .unwrap_or_else(|| now_ms() as i64);
                    Ok(DraftAckOk {
                        updated_at: saved_at,
                    })
                }
                Err(e) => Err(WireFailure::new(e.code, e.message)
                    .with_details(Some(*e.details).filter(|d| !d.is_null()))),
            };
            let ok_draft = result.is_ok();
            st.studio_dispatch(StudioEvent::DraftSaveAck { request_id, result }, &win);
            if ok_draft {
                st.wf_studio.loaded_from_draft.set(true);
            }
        });
    }

    fn studio_run_layout_save_effect(&self, request_id: u64, snap: DocSnapshot, window_id: &str) {
        let s = &self.wf_studio;
        let tid = self.lock_studio_core().doc_key.clone();
        let tid = if tid.is_empty() {
            s.instance_task_id.get()
        } else {
            tid
        };
        if tid.is_empty() {
            self.studio_dispatch(
                StudioEvent::LayoutSaveAck {
                    request_id,
                    ok: false,
                },
                window_id,
            );
            return;
        }
        let vp = s.viewport.get();
        let layout = m::layout_value(
            &snap.positions,
            &studio_nodes_vec(&snap),
            vp.pan_x,
            vp.pan_y,
            vp.zoom,
        );
        let win = window_id.to_string();
        self.rpc_silent::<Value, _>(
            "workflow.saveLayout",
            json!({ "taskId": tid, "layout": layout }),
            10,
            move |st, res| {
                let ok = res.is_ok();
                st.studio_dispatch(StudioEvent::LayoutSaveAck { request_id, ok }, &win);
            },
        );
    }

    fn studio_run_apply_effect(&self, args: ApplyEffectArgs<'_>) {
        let ApplyEffectArgs {
            request_id,
            task_id,
            snap,
            start,
            opts,
            expected_graph_version,
            window_id,
        } = args;
        let s = &self.wf_studio;
        let fallback_name = if s.graph_name.get().trim().is_empty() {
            s.instance_task_title.get()
        } else {
            s.graph_name.get()
        };
        let spec_json = spec_value_from_snapshot(&snap, &fallback_name);
        let vp = s.viewport.get();
        let layout = m::layout_value(
            &snap.positions,
            &studio_nodes_vec(&snap),
            vp.pan_x,
            vp.pan_y,
            vp.zoom,
        );
        let params = json!({
            "taskId": task_id,
            "spec": spec_json,
            "layout": layout,
            "expectedGraphVersion": expected_graph_version,
            "resetDoneNodeIds": opts.reset_done_ids,
            "resetChangedDone": opts.reset_changed_done,
            "forceLocked": opts.force_locked,
            "cancelNodeIds": opts.cancel_node_ids,
            "start": start,
            "idempotencyKey": format!("studio-apply-{}-{}", task_id, request_id),
            "actor": "desktop-nsh-studio",
            "reason": if start { "编排画布应用并运行" } else { "编排画布仅保存图" },
        });
        s.busy.set(true);
        let win = window_id.to_string();
        self.rpc_silent::<Value, _>("workflow.applySpec", params, 30, move |st, res| {
            let result = match res {
                Ok(v) => {
                    let gv = v.get("graphVersion").and_then(Value::as_i64).unwrap_or(0);
                    let noop = v.get("noop").and_then(Value::as_bool).unwrap_or(false);
                    let (nodes, name, mp) =
                        match serde_json::from_value::<workstation_domain::WorkflowSpec>(
                            v.get("spec").cloned().unwrap_or(Value::Null),
                        ) {
                            Ok(sp) => (sp.nodes, sp.name.unwrap_or_default(), sp.max_parallel),
                            Err(_) => (snap.nodes.clone(), snap.name.clone(), snap.max_parallel),
                        };
                    Ok(ApplyAckOk {
                        graph_version: gv,
                        noop,
                        nodes,
                        name,
                        max_parallel: mp,
                    })
                }
                Err(e) => Err(WireFailure::new(e.code, e.message)
                    .with_details(Some(*e.details).filter(|d| !d.is_null()))),
            };
            st.studio_dispatch(StudioEvent::ApplyCompleted { request_id, result }, &win);
        });
    }

    fn studio_run_fetch_remote_for_merge(
        &self,
        task_id: String,
        merge_owner_window: String,
        window_id: &str,
    ) {
        let win_cb = window_id.to_string();
        self.rpc_silent::<crate::types::GetGraphResp, _>(
            "workflow.getGraph",
            json!({ "taskId": task_id }),
            15,
            move |st, res| {
                if st.wf_studio.mode.get() == "instance"
                    && st.wf_studio.instance_task_id.get() != task_id
                {
                    return;
                }
                match res {
                    Ok(g) => {
                        let studio_nodes: Vec<m::StudioNodeSpec> = g
                            .nodes
                            .iter()
                            .map(m::studio_node_from_workflow_node)
                            .collect();
                        let nodes: Vec<WorkflowNodeSpec> =
                            studio_nodes.iter().map(to_domain_node).collect();
                        let pos = m::positions_from_layout(&studio_nodes, &g.layout);
                        let mp = if g.max_parallel > 0 {
                            g.max_parallel
                        } else {
                            3
                        };
                        let name = if g.name.trim().is_empty() {
                            st.wf_studio.graph_name.get()
                        } else {
                            g.name.clone()
                        };
                        let remote = DocSnapshot {
                            nodes,
                            positions: pos,
                            name,
                            max_parallel: Some(mp),
                            graph_version: g.graph_version.max(1),
                            updated_at: now_ms() as i64,
                        };
                        st.studio_dispatch(
                            StudioEvent::RemoteGraphFetched {
                                remote,
                                owner_window_id: merge_owner_window,
                            },
                            &win_cb,
                        );
                    }
                    Err(e) => {
                        st.studio_dispatch(
                            StudioEvent::RemoteGraphFetchFailed { message: e.message },
                            &win_cb,
                        );
                    }
                }
            },
        );
    }

    // ---------- Called by WorkflowStudioState / Store methods ----------
}
