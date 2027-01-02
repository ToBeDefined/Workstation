mod navigation;

use super::StudioDragState;
use crate::state::*;
use crate::studio_model as m;
use workstation_desktop_core::{
    ModalKind, RevealOutcome, compute_reveal_node_outcome, desired_pos_for_new_node,
};

impl Store {
    pub(super) fn studio_desired_pos_for_new(&self, anchor_ids: &[String]) -> (f64, f64) {
        let s = &self.wf_studio;
        let vp = s.viewport.get();
        desired_pos_for_new_node(
            &s.positions.get(),
            anchor_ids,
            vp.pan_x,
            vp.pan_y,
            vp.zoom,
            s.viewport_w.get(),
            s.viewport_h.get(),
        )
    }

    pub(super) fn reveal_node_on_canvas(&self, gx: f64, gy: f64) {
        let s = &self.wf_studio;
        let vp = s.viewport.get();
        match compute_reveal_node_outcome(
            gx,
            gy,
            &s.positions.get(),
            vp.pan_x,
            vp.pan_y,
            vp.zoom,
            s.viewport_w.get(),
            s.viewport_h.get(),
        ) {
            RevealOutcome::FitCanvas => self.studio_fit_canvas(),
            RevealOutcome::Pan { pan_x, pan_y } => {
                self.studio_set_viewport_canonical(pan_x, pan_y, vp.zoom);
            }
            RevealOutcome::NoChange => {}
        }
    }

    pub fn studio_add_node_of_kind(&self, kind: &str) {
        let s = &self.wf_studio;
        self.push_studio_undo("");
        let selected = s.selected_node.get();
        let cur_nodes = s.nodes.get();
        let anchor_ids = if !selected.is_empty() && m::node_exists(&cur_nodes, &selected) {
            vec![selected.clone()]
        } else {
            m::leaf_ids(&cur_nodes)
        };
        let mut nodes = cur_nodes;
        let mut pos = s.positions.get();
        let at = self.studio_desired_pos_for_new(&anchor_ids);
        match m::add_palette_node(&mut nodes, &mut pos, kind, &anchor_ids, at) {
            Ok(new_id) => {
                let new_gxy = pos.get(&new_id).copied().unwrap_or(at);
                s.nodes.set(nodes);
                s.positions.set(pos);
                self.studio_mutate_ui(|c| {
                    c.selected_node = new_id.clone();
                    c.selected_edge = None;
                    if c.right_tab != "props" {
                        c.right_tab = "props".into();
                    }
                    c.connect_from.clear();
                });
                self.after_studio_doc_change(true);
                self.reveal_node_on_canvas(new_gxy.0, new_gxy.1);
                self.schedule_studio_layout_save();
                s.layout_dirty.set(true);
                self.sync_selected_form();
                self.set_notice(
                    format!("已添加{}节点 {}", m::node_kind_label_zh(kind), new_id),
                    "ok",
                );
            }
            Err(e) => {
                self.set_notice(e, "warn");
            }
        }
    }

    pub fn studio_drop_palette_on_canvas(&self, kind: &str, local_x: f64, local_y: f64) {
        let s = &self.wf_studio;
        self.push_studio_undo("");
        let vp = s.viewport.get();
        let pan_x = vp.pan_x;
        let pan_y = vp.pan_y;
        let z = vp.zoom.max(0.2);
        let gx = (local_x - pan_x) / z - m::NODE_W * 0.5;
        let gy = (local_y - pan_y) / z - m::NODE_H * 0.5;
        let selected = s.selected_node.get();
        let cur_nodes = s.nodes.get();
        let anchor_ids = if !selected.is_empty() && m::node_exists(&cur_nodes, &selected) {
            vec![selected]
        } else {
            Vec::new()
        };
        let mut nodes = cur_nodes;
        let mut pos = s.positions.get();
        match m::add_palette_node(&mut nodes, &mut pos, kind, &anchor_ids, (gx, gy)) {
            Ok(new_id) => {
                s.nodes.set(nodes);
                s.positions.set(pos);
                self.studio_mutate_ui(|c| {
                    c.selected_node = new_id;
                    c.selected_edge = None;
                    c.connect_from.clear();
                });
                self.after_studio_doc_change(true);
                s.layout_dirty.set(true);
                self.schedule_studio_layout_save();
                self.sync_selected_form();
            }
            Err(e) => {
                self.infra.studio.history.lock().unwrap().undo.pop();
                self.set_notice(e, "warn");
            }
        }
    }

    pub fn studio_insert_pattern(&self, pattern_id: &str) {
        let s = &self.wf_studio;
        self.push_studio_undo("");
        let selected = s.selected_node.get();
        let mut nodes = s.nodes.get();
        let mut pos = s.positions.get();
        let anchor_ids = if !selected.is_empty() && m::node_exists(&nodes, &selected) {
            vec![selected]
        } else {
            m::leaf_ids(&nodes)
        };
        match m::insert_pattern(&mut nodes, &mut pos, pattern_id, &anchor_ids) {
            Ok(added) => {
                s.nodes.set(nodes);
                s.positions.set(pos);
                self.studio_mutate_ui(|c| {
                    if let Some(last) = added.last() {
                        c.selected_node = last.clone();
                    }
                    c.selected_edge = None;
                    c.connect_from.clear();
                    c.right_tab = "props".into();
                });
                self.after_studio_doc_change(true);
                s.layout_dirty.set(true);
                self.schedule_studio_layout_save();
                self.sync_selected_form();
                self.set_notice(
                    format!(
                        "已插入编排积木（新增 {} 个节点，可继续微调后保存）",
                        added.len()
                    ),
                    "ok",
                );
            }
            Err(e) => {
                self.infra.studio.history.lock().unwrap().undo.pop();
                self.set_notice(e, "warn");
            }
        }
    }

    pub fn studio_node_press(&self, id: &str) {
        let s = &self.wf_studio;
        let from = s.connect_from.get();
        if !from.is_empty() {
            if from == id {
                self.studio_mutate_ui(|c| c.connect_from.clear());
                return;
            }
            self.studio_connect_nodes_action(&from, id);
            return;
        }
        self.flush_studio_local_validation_if_pending();
        self.studio_mutate_ui(|c| {
            c.selected_node = id.to_string();
            c.selected_edge = None;
            c.right_tab = "props".into();
        });
        self.sync_selected_form();
    }

    pub fn studio_select_node_silent(&self, id: &str) {
        self.flush_studio_local_validation_if_pending();
        self.studio_mutate_ui(|c| {
            c.selected_node = id.to_string();
            c.selected_edge = None;
            c.right_tab = "props".into();
        });
        self.sync_selected_form();
    }

    pub fn studio_port_out_press(&self, id: &str) {
        let s = &self.wf_studio;
        if s.connect_from.get() == id {
            self.studio_mutate_ui(|c| c.connect_from.clear());
            return;
        }
        self.studio_mutate_ui(|c| {
            c.connect_from = id.to_string();
            c.selected_edge = None;
        });
        self.set_notice(
            format!(
                "连线起点：「{}」→ 请点击目标节点或其左侧圆点完成连线（Esc 取消）",
                id
            ),
            "info",
        );
    }

    pub fn studio_port_in_press(&self, id: &str) {
        let s = &self.wf_studio;
        if s.connect_from.get().is_empty() {
            self.flush_studio_local_validation_if_pending();
            self.studio_mutate_ui(|c| {
                c.selected_node = id.to_string();
                c.selected_edge = None;
            });
            self.sync_selected_form();
            return;
        }
        let from = s.connect_from.get();
        self.studio_connect_nodes_action(&from, id);
    }

    pub fn studio_connect_nodes_action(&self, from: &str, to: &str) {
        let s = &self.wf_studio;
        let mut nodes = s.nodes.get();
        match m::connect_nodes(&mut nodes, from, to) {
            Ok(()) => {
                self.push_studio_undo("");
                s.nodes.set(nodes);
                self.studio_mutate_ui(|c| {
                    c.connect_from.clear();
                    c.selected_node = to.to_string();
                    c.selected_edge = None;
                    c.right_tab = "props".into();
                });
                self.after_studio_doc_change(true);
                self.sync_selected_form();
                self.set_notice(
                    format!("已连线 {} → {}（{}）", from, to, "保存/发布后生效"),
                    "ok",
                );
            }
            Err(msg) => {
                self.studio_mutate_ui(|c| c.connect_from = from.to_string());
                self.set_notice(msg, "warn");
            }
        }
    }

    pub fn studio_remove_edge(&self, from: &str, to: &str) {
        let s = &self.wf_studio;
        let mut nodes = s.nodes.get();
        if m::disconnect_nodes(&mut nodes, from, to) {
            self.push_studio_undo("");
            s.nodes.set(nodes);
            if s.selected_edge.get().as_ref() == Some(&(from.to_string(), to.to_string())) {
                self.studio_mutate_ui(|c| c.selected_edge = None);
            }
            self.after_studio_doc_change(true);
        }
    }

    pub fn studio_delete_selected_edge(&self) {
        if let Some((f, t)) = self.wf_studio.selected_edge.get() {
            self.studio_remove_edge(&f, &t);
            self.set_notice(format!("已删除连线 {} → {}", f, t), "ok");
        }
    }

    pub fn studio_canvas_press(&self, local_x: f64, local_y: f64) {
        let s = &self.wf_studio;
        if !s.connect_from.get().is_empty() {
            self.studio_mutate_ui(|c| c.connect_from.clear());
            return;
        }
        let vp = s.viewport.get();
        let pan_x = vp.pan_x;
        let pan_y = vp.pan_y;
        let z = vp.zoom.max(0.2);
        let gx = (local_x - pan_x) / z;
        let gy = (local_y - pan_y) / z;
        let hit = m::hit_test_edge(&s.positions.get(), &s.nodes.get(), gx, gy, 9.0 / z);
        if let Some((f, t)) = hit {
            self.studio_mutate_ui(|c| {
                c.selected_edge = Some((f, t));
                c.selected_node.clear();
                c.right_tab = "props".into();
            });
        } else {
            self.studio_mutate_ui(|c| {
                c.selected_edge = None;
                c.selected_node.clear();
            });
        }
    }

    pub fn studio_escape_action(&self) -> bool {
        self.studio_escape_action_in_window("main")
    }

    pub fn studio_has_blocking_modal(&self) -> bool {
        self.studio_has_blocking_modal_in_window(&self.studio_window_hint())
    }

    pub fn studio_shortcut_delete(&self) {
        self.studio_shortcut_delete_in_window("main");
    }

    pub fn studio_request_remove_node(&self, id: &str) {
        let s = &self.wf_studio;
        let nodes = s.nodes.get();
        if !m::node_exists(&nodes, id) {
            self.set_notice("该节点已不在画布中", "warn");
            return;
        }
        s.remove_node_id.set(id.to_string());
        s.remove_node_preview
            .set(m::remove_node_preview_text(&nodes, id));
        self.studio_open_modal_core(ModalKind::RemoveNode);
    }

    pub fn studio_confirm_remove_node(&self) {
        let s = &self.wf_studio;
        let id = s.remove_node_id.get();
        let mut nodes = s.nodes.get();
        let mut pos = s.positions.get();
        self.push_studio_undo("");
        match m::remove_node_bypass(&mut nodes, &mut pos, &id, true) {
            Ok(_) => {
                s.nodes.set(nodes);
                s.positions.set(pos);
                let cleared_node = s.selected_node.get() == id;
                self.studio_mutate_ui(|c| {
                    if c.selected_node == id {
                        c.selected_node.clear();
                    }
                    if let Some((f, t)) = &c.selected_edge
                        && (f == &id || t == &id)
                    {
                        c.selected_edge = None;
                    }
                    if c.connect_from == id {
                        c.connect_from.clear();
                    }
                });
                if cleared_node {
                    self.sync_selected_form();
                }
                self.studio_close_modal_core(ModalKind::RemoveNode);
                self.after_studio_doc_change(true);
                s.layout_dirty.set(true);
                self.schedule_studio_layout_save();
                self.set_notice(
                    format!("已从画布移除节点 {}（应用/发布后线上生效）", id),
                    "ok",
                );
            }
            Err(e) => {
                self.infra.studio.history.lock().unwrap().undo.pop();
                self.studio_close_modal_core(ModalKind::RemoveNode);
                self.set_notice(e, "warn");
            }
        }
    }

    pub fn studio_auto_layout_nodes(&self) {
        self.push_studio_undo("");
        let s = &self.wf_studio;
        let new_pos = m::auto_layout(&s.nodes.get());
        s.positions.set(new_pos);
        self.recompute_studio_dirty();
        self.studio_on_local_doc_edited(true);
        if s.mode.get() == "template"
            && !s.current_tpl_builtin.get()
            && !s.current_tpl_id.get().is_empty()
        {
            self.infra
                .studio
                .autosave_due_ms
                .store(now_ms() + 1200, Ordering::SeqCst);
        }
        s.layout_dirty.set(true);
        self.schedule_studio_layout_save();
        self.studio_fit_canvas();
        self.set_notice("已按依赖层级自动排版（连线拓扑不变）", "ok");
    }
}
