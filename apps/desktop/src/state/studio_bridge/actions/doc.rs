use crate::state::Store;
use crate::studio_model as m;
use workstation_desktop_core::{
    DocSnapshot, StudioEvent, StudioIntent, snapshot_from_parts, to_domain_node,
};
use workstation_domain::WorkflowNodeSpec;

impl Store {
    pub fn studio_on_local_doc_edited(&self, _mark_draft_dirty: bool) {
        let snap = self.studio_snapshot_from_signals();
        self.studio_dispatch(
            StudioEvent::LocalDocEdited {
                snapshot: snap,
                commit_undo: false,
            },
            "main",
        );
    }

    pub fn studio_reset_core_doc_from_signals(&self, preserve_autosave_status: bool) {
        self.bump_studio_topology_and_cards();
        let snap = self.studio_snapshot_from_signals();
        let doc_key = if self.wf_studio.mode.get() == "instance" {
            self.wf_studio.instance_task_id.get()
        } else {
            self.wf_studio.current_tpl_id.get()
        };
        let mode = self.wf_studio.mode.get();
        let win = self.studio_window_hint();
        self.studio_dispatch(
            StudioEvent::DocLoaded {
                snapshot: snap,
                doc_key,
                mode,
            },
            &win,
        );
        let mut c = self.lock_studio_core();
        let vp = self.wf_studio.viewport.get();
        c.pan_x = vp.pan_x;
        c.pan_y = vp.pan_y;
        c.zoom = vp.zoom;
        c.viewport_w = self.wf_studio.viewport_w.get();
        c.viewport_h = self.wf_studio.viewport_h.get();
        if preserve_autosave_status {
            c.autosave_status = self.wf_studio.autosave_status.get();
        }
    }

    pub fn studio_adopt_baseline_from_signals(&self) {
        let snap = self.studio_snapshot_from_signals();
        self.studio_dispatch(
            StudioEvent::DocLoaded {
                snapshot: snap,
                doc_key: self.lock_studio_core().doc_key.clone(),
                mode: self.wf_studio.mode.get(),
            },
            "main",
        );
        let mut c = self.lock_studio_core();
        let vp = self.wf_studio.viewport.get();
        c.pan_x = vp.pan_x;
        c.pan_y = vp.pan_y;
        c.zoom = vp.zoom;
    }

    pub fn studio_on_positions_changed_for_layout(&self) {
        let mut snap = self.studio_snapshot_from_signals();
        let prev_local = { self.lock_studio_core().local.clone() };
        if prev_local.positions == snap.positions {
            return;
        }
        snap.graph_version = prev_local.graph_version;
        self.studio_dispatch(
            StudioEvent::LocalDocEdited {
                snapshot: snap,
                commit_undo: false,
            },
            "main",
        );
        self.studio_dispatch(StudioEvent::Intent(StudioIntent::MarkLayoutDirty), "main");
    }

    pub fn studio_publish_diff_lines(&self) -> Vec<String> {
        let pub_n = self
            .wf_studio
            .published_spec
            .get()
            .map(|v| crate::state::workflow_studio::spec_nodes_from_value(&Some(v)))
            .unwrap_or_default();
        let base = snapshot_from_parts(
            &pub_n,
            &self.wf_studio.graph_name.get(),
            &self.wf_studio.positions.get(),
            &self.wf_studio.max_parallel.get(),
        );
        let local = self.studio_snapshot_from_signals();
        workstation_desktop_core::diff_summary_and_lines(&base, &local).1
    }

    pub fn studio_publish_diff_summary(&self) -> String {
        let pub_n = self
            .wf_studio
            .published_spec
            .get()
            .map(|v| crate::state::workflow_studio::spec_nodes_from_value(&Some(v)))
            .unwrap_or_default();
        let base = snapshot_from_parts(
            &pub_n,
            &self.wf_studio.graph_name.get(),
            &self.wf_studio.positions.get(),
            &self.wf_studio.max_parallel.get(),
        );
        let local = self.studio_snapshot_from_signals();
        workstation_desktop_core::diff_summary_and_lines(&base, &local).0
    }

    pub fn studio_instance_diff_summary(&self) -> String {
        let s = &self.wf_studio;
        let base = snapshot_from_parts(
            &s.server_nodes_snapshot.get(),
            &s.graph_name.get(),
            &s.positions.get(),
            &s.max_parallel.get(),
        );
        let local = self.studio_snapshot_from_signals();
        workstation_desktop_core::diff_summary_and_lines(&base, &local).0
    }

    pub fn studio_instance_diff_lines(&self) -> Vec<String> {
        let s = &self.wf_studio;
        let base = snapshot_from_parts(
            &s.server_nodes_snapshot.get(),
            &s.graph_name.get(),
            &s.positions.get(),
            &s.max_parallel.get(),
        );
        let local = self.studio_snapshot_from_signals();
        workstation_desktop_core::diff_summary_and_lines(&base, &local).1
    }

    pub fn studio_apply_polled_remote_graph(&self, g: &crate::types::GetGraphResp) {
        let s = &self.wf_studio;
        if s.mode.get() != "instance" || s.instance_task_id.get() != g.task_id {
            return;
        }
        let studio_nodes: Vec<m::StudioNodeSpec> = g
            .nodes
            .iter()
            .map(m::studio_node_from_workflow_node)
            .collect();
        let domain_nodes: Vec<WorkflowNodeSpec> = studio_nodes.iter().map(to_domain_node).collect();
        let vp = s.viewport.get();
        let merged_pos = m::positions_from_layout(
            &studio_nodes,
            &m::layout_value(
                &s.positions.get(),
                &studio_nodes,
                vp.pan_x,
                vp.pan_y,
                vp.zoom,
            ),
        );
        let mp = if g.max_parallel > 0 {
            g.max_parallel
        } else {
            3
        };
        let gname = if g.name.trim().is_empty() {
            s.graph_name.get()
        } else {
            g.name.clone()
        };
        let remote = DocSnapshot {
            nodes: domain_nodes,
            positions: merged_pos,
            name: gname,
            max_parallel: Some(mp),
            graph_version: g.graph_version.max(1),
            updated_at: s.current_tpl_updated_at.get(),
        };
        s.server_graph_version.set(g.graph_version);
        self.studio_dispatch(StudioEvent::RemoteInstancePolled { remote }, "main");
    }

    pub fn studio_note_published_baseline(&self) {
        self.studio_sync_core_base_from_signals();
        self.wf_studio.loaded_from_draft.set(false);
    }

    pub fn studio_sync_core_base_from_signals(&self) {
        let s = &self.wf_studio;
        let base_nodes: Vec<workstation_domain::WorkflowNodeSpec> =
            s.baseline_nodes.get().iter().map(to_domain_node).collect();
        let mp = s
            .baseline_max_parallel
            .get()
            .trim()
            .parse::<usize>()
            .ok()
            .or(Some(3));
        let snap = DocSnapshot {
            nodes: base_nodes,
            positions: s.positions.get(),
            name: s.baseline_name.get(),
            max_parallel: mp,
            graph_version: s.base_graph_version.get().max(1),
            updated_at: s.current_tpl_updated_at.get(),
        };
        let mut c = self.lock_studio_core();
        c.base.nodes = snap.nodes;
        c.base.name = snap.name;
        c.base.max_parallel = snap.max_parallel;
        c.base.positions = snap.positions.clone();
        c.base.updated_at = snap.updated_at;
        if s.mode.get() != "instance" {
            c.base.graph_version = snap.graph_version;
        }
        drop(c);
        let (dd, gd) = {
            let c = self.lock_studio_core();
            (c.draft_dirty(), c.graph_dirty())
        };
        self.wf_studio.draft_dirty.set(dd);
        self.wf_studio.graph_dirty.set(gd);
    }

    pub fn studio_mark_loaded_from_draft_after_save(&self) {
        self.wf_studio.loaded_from_draft.set(true);
    }
}
