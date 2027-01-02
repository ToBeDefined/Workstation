use super::events::finish_pending_merge;
use super::*;

pub(super) fn reduce_intent(state: &mut StudioSessionState, intent: StudioIntent) -> Vec<Effect> {
    match intent {
        StudioIntent::SwitchRightTab(t) => {
            state.right_tab = t;
            vec![]
        }
        StudioIntent::SelectNode { node_id } => {
            state.selected_node = node_id;
            state.selected_edge = None;
            state.right_tab = "props".into();
            vec![]
        }
        StudioIntent::SelectEdge { from, to } => {
            state.selected_edge = Some((from, to));
            state.selected_node.clear();
            state.right_tab = "props".into();
            vec![]
        }
        StudioIntent::Deselect => {
            state.selected_node.clear();
            state.selected_edge = None;
            vec![]
        }
        StudioIntent::DeselectEdge => {
            state.selected_edge = None;
            vec![]
        }
        StudioIntent::ClearSelectedNode => {
            state.selected_node.clear();
            vec![]
        }
        StudioIntent::BeginConnect { node_id } => {
            state.connect_from = node_id;
            vec![]
        }
        StudioIntent::CancelConnect => {
            state.connect_from.clear();
            vec![]
        }
        StudioIntent::ToggleMinimap => {
            state.minimap_open = !state.minimap_open;
            vec![]
        }
        StudioIntent::SetPanZoom { pan_x, pan_y, zoom } => {
            state.pan_x = pan_x;
            state.pan_y = pan_y;
            state.zoom = zoom;
            vec![]
        }
        StudioIntent::SetViewport { w, h } => {
            state.viewport_w = w;
            state.viewport_h = h;
            vec![]
        }
        StudioIntent::MinimapJump {
            gx,
            gy,
            node_w,
            node_h,
        } => {
            let (px, py) = minimap_jump_pan(
                &state.local.positions,
                (node_w, node_h),
                (gx, gy),
                (state.viewport_w, state.viewport_h),
                state.zoom,
            );
            state.pan_x = px;
            state.pan_y = py;
            vec![]
        }
        StudioIntent::OpenModal {
            kind,
            owner_window_id,
        } => {
            state.open_modal(kind, owner_window_id);
            vec![]
        }
        StudioIntent::CloseModal { kind } => {
            state.modals.remove(&kind);
            if kind == ModalKind::MergeConflict {
                state.pending_merge = None;
            }
            vec![]
        }
        StudioIntent::CloseModalsInWindow { window_id } => {
            state.close_modals_owned_by(&window_id, true);
            vec![]
        }
        StudioIntent::EscapeInWindow { window_id } => {
            let before = state.modals.len();
            state.close_modals_owned_by(&window_id, false);
            if state.modals.len() != before {
                return vec![];
            }
            if !state.connect_from.is_empty() {
                state.connect_from.clear();
                return vec![];
            }
            if state.selected_edge.is_some() {
                state.selected_edge = None;
                return vec![];
            }
            vec![]
        }
        StudioIntent::DismissBanner => {
            state.banner = None;
            vec![]
        }
        StudioIntent::MarkLayoutDirty => {
            state.layout_save_requested = true;
            vec![Effect::ScheduleLayoutSave { after_ms: 1400 }]
        }
        StudioIntent::SaveDraft { force, silent } => {
            if state.mode != "template" || state.doc_key.is_empty() {
                return vec![];
            }
            if state.draft_conflict.is_some() && !force {
                return vec![];
            }
            if state
                .draft_inflight
                .iter()
                .any(|r| r.sent.content_eq(&state.local))
            {
                return vec![];
            }
            if !force && !state.draft_dirty() && state.draft_inflight.is_empty() {
                return vec![];
            }
            let id = state.alloc_id();
            let sent = state.local.clone();
            let rev = state.local_revision;
            state.draft_inflight.push(InFlightSave {
                request_id: id,
                sent: sent.clone(),
                sent_local_rev: rev,
                silent,
                force,
                start: false,
                opts: None,
            });
            let expected_updated_at = state.base.updated_at;
            vec![Effect::SaveDraftRpc {
                request_id: id,
                sent_snapshot: sent,
                force,
                silent,
                expected_updated_at,
                doc_epoch: state.doc_epoch,
            }]
        }
        StudioIntent::SaveLayout => {
            if state.doc_key.is_empty() || state.mode != "instance" {
                return vec![];
            }
            if state
                .layout_inflight
                .last()
                .map(|r| r.sent.positions == state.local.positions)
                .unwrap_or(false)
            {
                return vec![];
            }
            let id = state.alloc_id();
            let sent = state.local.clone();
            let rev = state.local_revision;
            state.layout_inflight.push(InFlightSave {
                request_id: id,
                sent: sent.clone(),
                sent_local_rev: rev,
                silent: true,
                force: false,
                start: false,
                opts: None,
            });
            vec![Effect::LayoutSaveRpc {
                request_id: id,
                sent_snapshot: sent,
                doc_epoch: state.doc_epoch,
            }]
        }
        StudioIntent::Apply { start, opts } => {
            if state.mode != "instance" || state.doc_key.is_empty() || state.apply_saving() {
                return vec![];
            }
            let id = state.alloc_id();
            let sent = state.local.clone();
            let rev = state.local_revision;
            state.apply_inflight.push(InFlightSave {
                request_id: id,
                sent: sent.clone(),
                sent_local_rev: rev,
                silent: false,
                force: false,
                start,
                opts: Some(opts.clone()),
            });
            vec![Effect::ApplySpecRpc {
                request_id: id,
                task_id: state.doc_key.clone(),
                sent_snapshot: sent,
                start,
                opts,
                expected_graph_version: state.base.graph_version,
                doc_epoch: state.doc_epoch,
            }]
        }
        StudioIntent::RebaseAndMerge { owner_window_id } => {
            if state.doc_key.is_empty() {
                return vec![];
            }
            vec![Effect::FetchRemoteGraph {
                task_id: state.doc_key.clone(),
                owner_window_id,
                doc_epoch: state.doc_epoch,
            }]
        }
        StudioIntent::ResolveMergeConflict { key, resolution } => {
            let Some(mut pm) = state.pending_merge.take() else {
                return vec![];
            };
            pm.resolutions.insert(key, resolution);
            state.pending_merge = Some(pm);
            finish_pending_merge(state)
        }
        StudioIntent::Undo => {
            let Some(prev) = state.undo_stack.pop() else {
                return vec![];
            };
            state.redo_stack.push(state.local.clone());
            state.local = prev;
            state.local_revision += 1;
            vec![]
        }
        StudioIntent::Redo => {
            let Some(next) = state.redo_stack.pop() else {
                return vec![];
            };
            state.undo_stack.push(state.local.clone());
            state.local = next;
            state.local_revision += 1;
            vec![]
        }
    }
}
