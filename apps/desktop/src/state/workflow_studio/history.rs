use super::StudioSnapshot;
use crate::state::*;
use crate::studio_model as m;
use workstation_desktop_core::{ModalKind, filter_selection_after_snapshot, is_studio_doc_dirty};

impl Store {
    pub(super) fn snapshot_studio_doc(&self) -> StudioSnapshot {
        let s = &self.wf_studio;
        StudioSnapshot {
            nodes: s.nodes.get(),
            positions: s.positions.get(),
            name: s.graph_name.get(),
            max_parallel: s.max_parallel.get(),
        }
    }

    pub(super) fn clear_studio_history(&self) {
        self.infra.studio.history.lock().unwrap().clear();
        self.wf_studio.undo_epoch.update(|n| *n += 1);
    }

    pub(crate) fn push_studio_undo(&self, tag: &str) {
        let now = now_ms();
        let snap = self.snapshot_studio_doc();
        let pushed = self
            .infra
            .studio
            .history
            .lock()
            .unwrap()
            .push(tag, now, snap);
        if pushed {
            self.wf_studio.undo_epoch.update(|n| *n += 1);
        }
    }

    pub fn studio_can_undo(&self) -> bool {
        self.infra.studio.history.lock().unwrap().can_undo()
    }

    pub fn studio_can_redo(&self) -> bool {
        self.infra.studio.history.lock().unwrap().can_redo()
    }

    pub fn studio_undo(&self) {
        let cur = self.snapshot_studio_doc();
        let prev = self.infra.studio.history.lock().unwrap().undo(cur);
        if let Some(p) = prev {
            self.apply_studio_snapshot(p);
            self.wf_studio.undo_epoch.update(|n| *n += 1);
        }
    }

    pub fn studio_redo(&self) {
        let cur = self.snapshot_studio_doc();
        let next = self.infra.studio.history.lock().unwrap().redo(cur);
        if let Some(n) = next {
            self.apply_studio_snapshot(n);
            self.wf_studio.undo_epoch.update(|n| *n += 1);
        }
    }

    pub(super) fn apply_studio_snapshot(&self, snap: StudioSnapshot) {
        let s = &self.wf_studio;
        let (next_node, next_edge) = filter_selection_after_snapshot(
            &snap.nodes,
            &s.selected_node.get(),
            s.selected_edge.get().as_ref(),
        );
        s.nodes.set(snap.nodes);
        s.positions.set(snap.positions);
        s.graph_name.set(snap.name);
        s.max_parallel.set(snap.max_parallel);
        if s.selected_node.get() != next_node || s.selected_edge.get() != next_edge {
            self.studio_mutate_ui(|c| {
                c.selected_node = next_node;
                c.selected_edge = next_edge;
            });
        }
        self.sync_selected_form();
        self.after_studio_doc_change(false);
    }

    pub(super) fn recompute_studio_dirty(&self) {
        let s = &self.wf_studio;
        let dirty = is_studio_doc_dirty(
            &s.nodes.get(),
            &s.baseline_nodes.get(),
            &s.graph_name.get(),
            &s.baseline_name.get(),
            &s.max_parallel.get(),
            &s.baseline_max_parallel.get(),
        );
        s.graph_dirty.set(dirty);
    }

    pub(crate) fn bump_studio_topology_and_cards(&self) {
        self.wf_studio
            .topology_epoch
            .update(|e| *e = e.wrapping_add(1));
        self.wf_studio
            .card_render_epoch
            .update(|e| *e = e.wrapping_add(1));
    }

    pub(crate) fn bump_studio_cards_only(&self) {
        self.wf_studio
            .card_render_epoch
            .update(|e| *e = e.wrapping_add(1));
    }

    pub(crate) fn set_studio_validation(&self, v: WorkflowValidation) {
        let mut err_ids: Vec<String> = v.errors.iter().filter_map(|e| e.node_id.clone()).collect();
        err_ids.sort();
        err_ids.dedup();
        let mut warn_ids: Vec<String> = v
            .warnings
            .iter()
            .filter_map(|w| w.node_id.clone())
            .collect();
        warn_ids.sort();
        warn_ids.dedup();
        let next_badges = (err_ids, warn_ids);
        if self.wf_studio.validation_badges.get_untracked() != next_badges {
            self.wf_studio.validation_badges.set(next_badges);
        }
        if self.wf_studio.validation.get_untracked() != v {
            self.wf_studio.validation.set(v);
        }
    }

    pub fn flush_studio_local_validation_if_pending(&self) {
        if self.infra.studio.local_val_due_ms.swap(0, Ordering::SeqCst) > 0 {
            self.studio_recompute_local_validation();
        }
    }

    pub fn studio_recompute_local_validation(&self) {
        self.infra
            .studio
            .local_val_due_ms
            .store(0, Ordering::SeqCst);
        let s = &self.wf_studio;
        let mp = s.max_parallel.get().trim().parse::<usize>().unwrap_or(3);
        let mode_str = if s.mode.get() == "instance" {
            "instance"
        } else {
            "template"
        };
        let base_cwd = if s.mode.get() == "instance" {
            s.instance_cwd.get()
        } else {
            s.launch_cwd.get()
        };
        let parent_verify = if s.mode.get() == "instance" {
            s.instance_verify.get()
        } else {
            Vec::new()
        };
        let parent_has_mobile = s.mode.get() == "instance" && s.instance_has_mobile.get();
        let v = m::local_validate(
            &s.nodes.get(),
            mp,
            &base_cwd,
            &parent_verify,
            &s.detected_commands.get(),
            parent_has_mobile,
            mode_str,
        );
        self.set_studio_validation(v);
    }

    pub(super) fn after_studio_field_edit(
        &self,
        mark_draft_dirty: bool,
        affects_canvas_card: bool,
    ) {
        if affects_canvas_card {
            self.bump_studio_cards_only();
        }
        self.studio_on_local_doc_edited(mark_draft_dirty);
        let now = now_ms();
        self.infra.studio.schedule_validation(now);
        if mark_draft_dirty {
            let s = &self.wf_studio;
            if s.mode.get() == "template"
                && !s.current_tpl_builtin.get()
                && !s.current_tpl_id.get().is_empty()
            {
                self.infra
                    .studio
                    .autosave_due_ms
                    .store(now + 1200, Ordering::SeqCst);
                s.autosave_status.set("正在编辑…将自动保存草稿".into());
            }
        }
    }

    pub(super) fn after_studio_doc_change(&self, mark_draft_dirty: bool) {
        self.bump_studio_topology_and_cards();
        self.studio_on_local_doc_edited(mark_draft_dirty);
        self.studio_recompute_local_validation();
        let now = now_ms();
        self.infra.studio.doc_epoch.fetch_add(1, Ordering::SeqCst);
        self.infra.studio.val_dirty.store(true, Ordering::SeqCst);
        self.infra
            .studio
            .last_val_edit_ms
            .store(now, Ordering::SeqCst);
        if mark_draft_dirty {
            let s = &self.wf_studio;
            if s.mode.get() == "template"
                && !s.current_tpl_builtin.get()
                && !s.current_tpl_id.get().is_empty()
            {
                self.infra
                    .studio
                    .autosave_due_ms
                    .store(now + 1200, Ordering::SeqCst);
                s.autosave_status.set("正在编辑…将自动保存草稿".into());
            }
        }
    }

    pub(super) fn schedule_studio_layout_save(&self) {
        self.infra
            .studio
            .layout_due_ms
            .store(now_ms() + 1400, Ordering::SeqCst);
        self.wf_studio.layout_dirty.set(true);
        self.studio_on_positions_changed_for_layout();
    }
}

mod canvas;
