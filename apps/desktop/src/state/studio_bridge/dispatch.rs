use super::{StudioSyncPatch, StudioUiPatch, c_saving_any};
use crate::state::Store;
use crate::studio_model as m;
use std::sync::atomic::Ordering;
use workstation_desktop_core::{
    Effect, ModalKind, StudioEvent, StudioIntent, build_merge_rows, from_domain_node, to_view_model,
};

impl Store {
    pub fn studio_dispatch(&self, ev: StudioEvent, window_id: &str) {
        if let StudioEvent::LocalDocEdited { .. } = &ev {
            let (
                draft_dirty,
                graph_dirty,
                layout_dirty,
                draft_saving,
                banner_text,
                banner_kind_code,
                autosave_status,
            ) = {
                let mut c = self.lock_studio_core();
                let _ = workstation_desktop_core::reduce(&mut c, ev);
                (
                    c.draft_dirty(),
                    c.graph_dirty(),
                    c.layout_needs_save(),
                    c.draft_saving(),
                    c.banner_text(),
                    c.banner_kind_code(),
                    c.autosave_status.clone(),
                )
            };
            let s = &self.wf_studio;
            if s.draft_dirty.get_untracked() != draft_dirty {
                s.draft_dirty.set(draft_dirty);
            }
            if s.graph_dirty.get_untracked() != graph_dirty {
                s.graph_dirty.set(graph_dirty);
            }
            if s.layout_dirty.get_untracked() != layout_dirty {
                s.layout_dirty.set(layout_dirty);
            }
            if s.banner.get_untracked() != banner_text {
                s.banner.set(banner_text);
            }
            if s.banner_kind.get_untracked() != banner_kind_code {
                s.banner_kind.set(banner_kind_code.to_string());
            }
            if !autosave_status.is_empty() && s.autosave_status.get_untracked() != autosave_status {
                s.autosave_status.set(autosave_status);
            }
            if !draft_dirty
                && s.mode.get_untracked() == "template"
                && !draft_saving
                && self.infra.studio.autosave_due_ms.load(Ordering::SeqCst) != 0
            {
                self.infra.studio.autosave_due_ms.store(0, Ordering::SeqCst);
            }
            return;
        }
        let is_intent = matches!(ev, StudioEvent::Intent(_));
        let sync_canvas = matches!(
            &ev,
            StudioEvent::ApplyCompleted { result: Ok(_), .. }
                | StudioEvent::RemoteGraphFetched { .. }
                | StudioEvent::RemoteInstancePolled { .. }
                | StudioEvent::Intent(StudioIntent::ResolveMergeConflict { .. })
        );
        let is_save_or_apply_ack = matches!(
            ev,
            StudioEvent::DraftSaveAck { .. }
                | StudioEvent::ApplyCompleted { .. }
                | StudioEvent::LayoutSaveAck { .. }
        );
        let is_draft_or_apply_send_intent = matches!(
            ev,
            StudioEvent::Intent(StudioIntent::SaveDraft { .. })
                | StudioEvent::Intent(StudioIntent::Apply { .. })
        );
        let needs_local_snap = matches!(
            ev,
            StudioEvent::Intent(
                StudioIntent::MarkLayoutDirty
                    | StudioIntent::SaveDraft { .. }
                    | StudioIntent::SaveLayout
                    | StudioIntent::Apply { .. }
            )
        );
        let force_sync_base_remote = matches!(ev, StudioEvent::DocLoaded { .. });

        let local_snap_for_ui = if needs_local_snap {
            Some(self.studio_snapshot_from_signals())
        } else {
            None
        };

        let patch = {
            let mut c = self.lock_studio_core();
            if let Some(mut s) = local_snap_for_ui {
                s.graph_version = c.base.graph_version;
                if !c.local.content_eq(&s) {
                    c.local_revision += 1;
                    c.local = s;
                }
            }
            let prev_base_nodes = if force_sync_base_remote {
                None
            } else {
                Some(c.base.nodes.clone())
            };
            let prev_remote_nodes = if force_sync_base_remote {
                None
            } else {
                Some(c.remote.nodes.clone())
            };
            let prev_modals = c.modals.clone();
            let effects = workstation_desktop_core::reduce(&mut c, ev);
            let vm = to_view_model(&c);
            let conflict_rows = build_merge_rows(&c);
            let base_nodes = if force_sync_base_remote
                || prev_base_nodes
                    .as_ref()
                    .map(|p| *p != c.base.nodes)
                    .unwrap_or(true)
            {
                Some(c.base.nodes.clone())
            } else {
                None
            };
            let remote_nodes = if force_sync_base_remote
                || prev_remote_nodes
                    .as_ref()
                    .map(|p| *p != c.remote.nodes)
                    .unwrap_or(true)
            {
                Some(c.remote.nodes.clone())
            } else {
                None
            };
            let modals_changed = c.modals != prev_modals;
            let local_doc = if sync_canvas {
                Some(c.local.clone())
            } else {
                None
            };
            StudioSyncPatch {
                effects,
                vm,
                base_nodes,
                base_name: c.base.name.clone(),
                base_max_parallel: c.base.max_parallel,
                base_graph_version: c.base.graph_version,
                base_updated_at: c.base.updated_at,
                local_doc,
                remote_nodes,
                modals: c.modals.clone(),
                modals_changed,
                conflict_rows,
                ui: StudioUiPatch::from_core(&c),
                saving_any: c_saving_any(&c),
            }
        };

        let effects = self.apply_studio_sync_patch(
            patch,
            is_intent,
            is_save_or_apply_ack,
            is_draft_or_apply_send_intent,
        );
        self.studio_exec_effects(effects, window_id);
    }

    pub(super) fn apply_studio_sync_patch(
        &self,
        patch: StudioSyncPatch,
        is_intent: bool,
        is_save_or_apply_ack: bool,
        is_draft_or_apply_send_intent: bool,
    ) -> Vec<Effect> {
        let s = &self.wf_studio;
        let push_undo = patch
            .effects
            .iter()
            .any(|e| matches!(e, Effect::PushUndoSnapshot));
        if push_undo {
            self.push_studio_undo("");
        }

        if s.draft_dirty.get() != patch.vm.draft_dirty {
            s.draft_dirty.set(patch.vm.draft_dirty);
        }
        if s.graph_dirty.get() != patch.vm.graph_dirty {
            s.graph_dirty.set(patch.vm.graph_dirty);
        }
        if s.layout_dirty.get() != patch.vm.layout_dirty {
            s.layout_dirty.set(patch.vm.layout_dirty);
        }
        if s.banner.get() != patch.vm.banner_text {
            s.banner.set(patch.vm.banner_text);
        }
        if s.banner_kind.get() != patch.vm.banner_kind_code {
            s.banner_kind.set(patch.vm.banner_kind_code.to_string());
        }
        if !patch.vm.autosave_status.is_empty()
            && s.autosave_status.get() != patch.vm.autosave_status
        {
            s.autosave_status.set(patch.vm.autosave_status);
        }
        if !patch.vm.draft_dirty
            && s.mode.get() == "template"
            && !patch.vm.draft_saving
            && self.infra.studio.autosave_due_ms.load(Ordering::SeqCst) != 0
        {
            // Keep any future user edit scheduling intact; clear stale pending autosave when clean.
            self.infra.studio.autosave_due_ms.store(0, Ordering::SeqCst);
        }

        if let Some(base_nodes) = patch.base_nodes {
            let next_base_nodes: Vec<m::StudioNodeSpec> =
                base_nodes.iter().map(from_domain_node).collect();
            if s.baseline_nodes.get() != next_base_nodes {
                s.baseline_nodes.set(next_base_nodes);
            }
        }
        if s.baseline_name.get() != patch.base_name {
            s.baseline_name.set(patch.base_name);
        }
        let base_mp = patch.base_max_parallel.unwrap_or(3).to_string();
        if s.baseline_max_parallel.get() != base_mp {
            s.baseline_max_parallel.set(base_mp);
        }
        if patch.base_graph_version > 0 && s.base_graph_version.get() != patch.base_graph_version {
            s.base_graph_version.set(patch.base_graph_version);
        }
        if patch.base_updated_at > 0 && s.current_tpl_updated_at.get() != patch.base_updated_at {
            s.current_tpl_updated_at.set(patch.base_updated_at);
        }
        if s.mode.get() == "instance"
            && let Some(remote_nodes) = patch.remote_nodes
        {
            let next_remote_studio: Vec<m::StudioNodeSpec> =
                remote_nodes.iter().map(from_domain_node).collect();
            if s.server_nodes_snapshot.get() != next_remote_studio {
                s.server_nodes_snapshot.set(next_remote_studio);
            }
        }

        if let Some(local) = patch.local_doc {
            let next_local_nodes: Vec<m::StudioNodeSpec> =
                local.nodes.iter().map(from_domain_node).collect();
            let mut nodes_changed = false;
            if s.nodes.get() != next_local_nodes {
                s.nodes.set(next_local_nodes);
                self.bump_studio_topology_and_cards();
                nodes_changed = true;
            }
            if s.positions.get() != local.positions {
                s.positions.set(local.positions.clone());
            }
            if s.graph_name.get() != local.name {
                s.graph_name.set(local.name.clone());
            }
            let local_mp = local.max_parallel.unwrap_or(3).to_string();
            if s.max_parallel.get() != local_mp {
                s.max_parallel.set(local_mp);
            }
            if nodes_changed {
                self.studio_recompute_local_validation();
            }
        }

        let set_modal_sig = |sig: &nsh_core::prelude::Signal<bool>, on: bool| {
            if sig.get() != on {
                sig.set(on);
            }
        };
        set_modal_sig(
            &s.save_as_open,
            patch.modals.contains_key(&ModalKind::SaveAs),
        );
        set_modal_sig(
            &s.publish_open,
            patch.modals.contains_key(&ModalKind::Publish),
        );
        set_modal_sig(
            &s.launch_open,
            patch.modals.contains_key(&ModalKind::Launch),
        );
        set_modal_sig(
            &s.apply_confirm_open,
            patch.modals.contains_key(&ModalKind::ApplyConfirm),
        );
        set_modal_sig(
            &s.remove_node_open,
            patch.modals.contains_key(&ModalKind::RemoveNode),
        );
        set_modal_sig(
            &s.cancel_node_open,
            patch.modals.contains_key(&ModalKind::CancelLiveNode),
        );
        set_modal_sig(
            &s.discard_confirm_open,
            patch.modals.contains_key(&ModalKind::Discard),
        );

        if patch.modals_changed {
            s.modal_owner_epoch.update(|n| *n = n.wrapping_add(1));
        }
        if s.merge_conflict_rows.get() != patch.conflict_rows {
            s.merge_conflict_rows.set(patch.conflict_rows);
        }

        if is_intent && self.studio_apply_ui_patch(&patch.ui) {
            self.sync_selected_form();
            self.studio_recompute_local_validation();
        }

        if is_save_or_apply_ack {
            s.busy.set(patch.saving_any);
        } else if is_draft_or_apply_send_intent {
            // Effect executor below sets busy when actually launching RPC.
        }

        patch.effects
    }
}
