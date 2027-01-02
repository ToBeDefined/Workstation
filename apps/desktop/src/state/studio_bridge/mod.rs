use crate::state::Store;
use crate::state::workflow_studio::StudioViewport;
use std::sync::MutexGuard;
use workstation_desktop_core::{DocSnapshot, Effect, ModalKind, StudioSessionState};
pub use workstation_desktop_core::{
    MergeConflictKind, StudioMergeRowVm, from_domain_node, to_domain_node,
};
use workstation_domain::WorkflowNodeSpec;

mod actions;
mod dispatch;
mod effects;

pub(super) struct ApplyEffectArgs<'a> {
    request_id: u64,
    task_id: String,
    snap: DocSnapshot,
    start: bool,
    opts: workstation_domain::planner::ApplySpecOptions,
    expected_graph_version: i64,
    window_id: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudioTextInput {
    TplSearch,
    LeftTab,
    SelIdDraft,
    SaveAsCat,
    LaunchIso,
    LaunchAuto,
    LaunchDriver,
    LaunchTplChoice,
}

#[derive(Clone, Debug)]
pub struct StudioUiPatch {
    pub right_tab: String,
    pub selected_node: String,
    pub selected_edge: Option<(String, String)>,
    pub connect_from: String,
    pub viewport: StudioViewport,
    pub viewport_w: f64,
    pub viewport_h: f64,
    pub minimap_open: bool,
}

impl StudioUiPatch {
    fn from_core(c: &StudioSessionState) -> Self {
        Self {
            right_tab: c.right_tab.clone(),
            selected_node: c.selected_node.clone(),
            selected_edge: c.selected_edge.clone(),
            connect_from: c.connect_from.clone(),
            viewport: StudioViewport {
                pan_x: c.pan_x,
                pan_y: c.pan_y,
                zoom: c.zoom,
            },
            viewport_w: c.viewport_w,
            viewport_h: c.viewport_h,
            minimap_open: c.minimap_open,
        }
    }
}

pub struct StudioSyncPatch {
    pub effects: Vec<Effect>,
    pub vm: workstation_desktop_core::StudioViewModel,
    pub base_nodes: Option<Vec<WorkflowNodeSpec>>,
    pub base_name: String,
    pub base_max_parallel: Option<usize>,
    pub base_graph_version: i64,
    pub base_updated_at: i64,
    pub local_doc: Option<DocSnapshot>,
    pub remote_nodes: Option<Vec<WorkflowNodeSpec>>,
    pub modals: std::collections::BTreeMap<ModalKind, workstation_desktop_core::ModalRecord>,
    pub modals_changed: bool,
    pub conflict_rows: Vec<StudioMergeRowVm>,
    pub ui: StudioUiPatch,
    pub saving_any: bool,
}

impl Store {
    pub(super) fn lock_studio_core(&self) -> MutexGuard<'_, StudioSessionState> {
        match self.wf_studio.studio_core.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub(in super::super) fn studio_apply_ui_patch(&self, ui: &StudioUiPatch) -> bool {
        let s = &self.wf_studio;
        if s.right_tab.get() != ui.right_tab {
            s.right_tab.set(ui.right_tab.clone());
        }
        let mut sel_changed = false;
        if s.selected_node.get() != ui.selected_node {
            s.selected_node.set(ui.selected_node.clone());
            sel_changed = true;
        }
        if s.selected_edge.get() != ui.selected_edge {
            s.selected_edge.set(ui.selected_edge.clone());
            sel_changed = true;
        }
        if s.connect_from.get() != ui.connect_from {
            s.connect_from.set(ui.connect_from.clone());
        }
        let cur_vp = s.viewport.get();
        if (cur_vp.pan_x - ui.viewport.pan_x).abs() > 1e-6
            || (cur_vp.pan_y - ui.viewport.pan_y).abs() > 1e-6
            || (cur_vp.zoom - ui.viewport.zoom).abs() > 1e-6
        {
            s.viewport.set(ui.viewport);
        }
        if (s.viewport_w.get() - ui.viewport_w).abs() > 0.5 {
            s.viewport_w.set(ui.viewport_w);
        }
        if (s.viewport_h.get() - ui.viewport_h).abs() > 0.5 {
            s.viewport_h.set(ui.viewport_h);
        }
        if s.minimap_open.get() != ui.minimap_open {
            s.minimap_open.set(ui.minimap_open);
        }
        sel_changed
    }

    pub(in super::super) fn studio_mutate_ui(
        &self,
        f: impl FnOnce(&mut StudioSessionState),
    ) -> bool {
        let ui = {
            let mut c = self.lock_studio_core();
            f(&mut c);
            StudioUiPatch::from_core(&c)
        };
        self.studio_apply_ui_patch(&ui)
    }

    pub(in super::super) fn studio_set_viewport_canonical(
        &self,
        pan_x: f64,
        pan_y: f64,
        zoom: f64,
    ) {
        self.studio_mutate_ui(|c| {
            c.pan_x = pan_x;
            c.pan_y = pan_y;
            c.zoom = zoom;
        });
    }

    pub fn studio_snapshot_from_signals(&self) -> DocSnapshot {
        let s = &self.wf_studio;
        let nodes: Vec<WorkflowNodeSpec> = s.nodes.get().iter().map(to_domain_node).collect();
        let positions = s.positions.get();
        let mp = s
            .max_parallel
            .get()
            .trim()
            .parse::<usize>()
            .ok()
            .or(Some(3));
        let gv = s.base_graph_version.get().max(1);
        DocSnapshot {
            nodes,
            positions,
            name: s.graph_name.get(),
            max_parallel: mp,
            graph_version: gv,
            updated_at: s.current_tpl_updated_at.get(),
        }
    }

    pub fn studio_can_autosave_now(&self) -> bool {
        let c = self.lock_studio_core();
        c.can_autosave_draft() && c.draft_inflight.is_empty()
    }

    pub fn studio_window_hint(&self) -> String {
        let h = self.wf_studio.window_hint.get();
        if h.is_empty() { "main".to_string() } else { h }
    }

    pub fn studio_set_window_hint(&self, window_id: &str) {
        let w = if window_id.is_empty() {
            "main"
        } else {
            window_id
        };
        if self.wf_studio.window_hint.get() != w {
            self.wf_studio.window_hint.set(w.to_string());
        }
    }

    pub fn studio_is_modal_open_for(&self, kind: ModalKind, window_id: &str) -> bool {
        let _ = self.wf_studio.modal_owner_epoch.get();
        let c = self.lock_studio_core();
        c.is_modal_open_in_window(kind, window_id)
    }

    pub fn studio_has_blocking_modal_in_window(&self, window_id: &str) -> bool {
        let c = self.lock_studio_core();
        c.has_blocking_modal_in_window(window_id)
    }

    pub fn studio_modal_owner_for(&self, kind: ModalKind) -> Option<String> {
        let c = self.lock_studio_core();
        c.modals.get(&kind).map(|r| r.owner_window_id.clone())
    }

    pub fn studio_merge_conflict_rows(&self) -> Vec<StudioMergeRowVm> {
        self.wf_studio.merge_conflict_rows.get()
    }

    pub fn studio_banner_kind_is(&self, kind: &str) -> bool {
        self.wf_studio.banner_kind.get() == kind
    }
}

pub(super) fn c_saving_any(c: &StudioSessionState) -> bool {
    c.apply_saving() || c.draft_saving()
}
