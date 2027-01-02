use crate::geometry::minimap_jump_pan;
use crate::model::*;
use serde_json::Value;
use std::collections::BTreeMap;
use workstation_domain::{
    Merge3SpecOutcome, MergeResolution, merge3_positions, merge3_specs_with_resolutions,
};

#[derive(Debug, Clone, PartialEq)]
pub struct StudioSessionState {
    pub session_id: String,
    pub mode: String,
    pub doc_key: String,
    pub doc_epoch: u64,

    pub base: DocSnapshot,
    pub local: DocSnapshot,
    pub remote: DocSnapshot,

    pub local_revision: u64,
    pub base_layout_rev: u64,
    pub next_request_id: u64,
    pub modal_seq: u64,

    pub draft_inflight: Vec<InFlightSave>,
    pub layout_inflight: Vec<InFlightSave>,
    pub apply_inflight: Vec<InFlightSave>,

    pub draft_conflict: Option<(i64, i64)>,
    pub apply_conflict_remote_version: Option<i64>,
    pub pending_merge: Option<PendingMerge>,

    pub banner: Option<BannerState>,
    pub modals: BTreeMap<ModalKind, ModalRecord>,

    pub right_tab: String,
    pub selected_node: String,
    pub selected_edge: Option<(String, String)>,
    pub connect_from: String,
    pub pan_x: f64,
    pub pan_y: f64,
    pub zoom: f64,
    pub viewport_w: f64,
    pub viewport_h: f64,
    pub minimap_open: bool,
    pub layout_save_requested: bool,
    pub autosave_status: String,

    pub undo_stack: Vec<DocSnapshot>,
    pub redo_stack: Vec<DocSnapshot>,
}

impl Default for StudioSessionState {
    fn default() -> Self {
        Self::new("default")
    }
}

impl StudioSessionState {
    pub fn new(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            mode: "template".into(),
            doc_key: String::new(),
            doc_epoch: 1,
            base: DocSnapshot::default(),
            local: DocSnapshot::default(),
            remote: DocSnapshot::default(),
            local_revision: 0,
            base_layout_rev: 0,
            next_request_id: 1,
            modal_seq: 1,
            draft_inflight: Vec::new(),
            layout_inflight: Vec::new(),
            apply_inflight: Vec::new(),
            draft_conflict: None,
            apply_conflict_remote_version: None,
            pending_merge: None,
            banner: None,
            modals: BTreeMap::new(),
            right_tab: "props".into(),
            selected_node: String::new(),
            selected_edge: None,
            connect_from: String::new(),
            pan_x: 24.0,
            pan_y: 24.0,
            zoom: 1.0,
            viewport_w: 840.0,
            viewport_h: 600.0,
            minimap_open: true,
            layout_save_requested: false,
            autosave_status: String::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn draft_dirty(&self) -> bool {
        if !self.local.spec_eq(&self.base) {
            return true;
        }
        if self.mode == "template" && self.local.positions != self.base.positions {
            return true;
        }
        false
    }

    pub fn graph_dirty(&self) -> bool {
        !self.local.spec_eq(&self.base)
    }

    pub fn layout_needs_save(&self) -> bool {
        self.layout_save_requested || self.local.positions != self.base.positions
    }

    pub fn draft_saving(&self) -> bool {
        !self.draft_inflight.is_empty()
    }
    pub fn apply_saving(&self) -> bool {
        !self.apply_inflight.is_empty()
    }
    pub fn layout_saving(&self) -> bool {
        !self.layout_inflight.is_empty()
    }

    pub fn can_autosave_draft(&self) -> bool {
        self.draft_dirty() && self.draft_conflict.is_none() && self.pending_merge.is_none()
    }

    pub fn is_modal_open_in_window(&self, kind: ModalKind, window_id: &str) -> bool {
        self.modals
            .get(&kind)
            .map(|r| r.owner_window_id == window_id)
            .unwrap_or(false)
    }

    pub fn has_blocking_modal_in_window(&self, window_id: &str) -> bool {
        self.modals.values().any(|r| r.owner_window_id == window_id)
    }

    pub fn has_any_modal(&self) -> bool {
        !self.modals.is_empty()
    }

    pub fn banner_kind_code(&self) -> &'static str {
        self.banner.as_ref().map(|b| b.kind.code()).unwrap_or("")
    }

    pub fn banner_text(&self) -> String {
        self.banner
            .as_ref()
            .map(|b| b.text.clone())
            .unwrap_or_default()
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_request_id;
        self.next_request_id += 1;
        id
    }

    fn push_undo(&mut self) {
        self.undo_stack.push(self.local.clone());
        if self.undo_stack.len() > 80 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn open_modal(&mut self, kind: ModalKind, owner_window_id: String) {
        let seq = self.modal_seq;
        self.modal_seq += 1;
        self.modals.insert(
            kind,
            ModalRecord {
                owner_window_id,
                seq,
            },
        );
    }

    fn close_modals_owned_by(&mut self, window_id: &str, all: bool) {
        if all {
            self.modals.retain(|_, r| r.owner_window_id != window_id);
            return;
        }
        let top = self
            .modals
            .iter()
            .filter(|(_, r)| r.owner_window_id == window_id)
            .max_by_key(|(_, r)| r.seq)
            .map(|(k, _)| *k);
        if let Some(k) = top {
            self.modals.remove(&k);
            if k == ModalKind::Discard {
                // bridge clears pending_action when Discard modal closes via signal sync
            }
        }
    }
}

pub fn reduce(state: &mut StudioSessionState, event: StudioEvent) -> Vec<Effect> {
    match event {
        StudioEvent::Intent(i) => reduce_intent(state, i),
        StudioEvent::DocLoaded {
            snapshot,
            doc_key,
            mode,
        } => {
            state.base = snapshot.clone();
            state.local = snapshot.clone();
            state.remote = snapshot;
            state.doc_key = doc_key;
            state.mode = mode;
            state.local_revision = 0;
            state.base_layout_rev = 0;
            state.doc_epoch += 1;
            state.draft_inflight.clear();
            state.layout_inflight.clear();
            state.apply_inflight.clear();
            state.draft_conflict = None;
            state.apply_conflict_remote_version = None;
            state.pending_merge = None;
            state.banner = None;
            state.modals.clear();
            state.selected_node.clear();
            state.selected_edge = None;
            state.connect_from.clear();
            state.layout_save_requested = false;
            state.autosave_status.clear();
            state.undo_stack.clear();
            state.redo_stack.clear();
            vec![]
        }
        StudioEvent::LocalDocEdited {
            snapshot,
            commit_undo,
        } => {
            if commit_undo && !state.local.content_eq(&snapshot) {
                state.push_undo();
            }
            let mut next = snapshot;
            next.graph_version = state.base.graph_version;
            state.local = next;
            state.local_revision += 1;
            vec![]
        }
        StudioEvent::DraftSaveAck { request_id, result } => on_draft_ack(state, request_id, result),
        StudioEvent::LayoutSaveAck { request_id, ok } => on_layout_ack(state, request_id, ok),
        StudioEvent::ApplyCompleted { request_id, result } => {
            on_apply_completed(state, request_id, result)
        }
        StudioEvent::RemoteGraphFetched {
            remote,
            owner_window_id,
        } => on_remote_fetched(state, remote, owner_window_id),
        StudioEvent::RemoteDraftSnapshot { mut snapshot } => {
            snapshot.graph_version = state.base.graph_version;
            if state.draft_inflight.is_empty() && !state.draft_dirty() {
                state.base = snapshot.clone();
                state.local = snapshot.clone();
                state.remote = snapshot;
                state.draft_conflict = None;
                if state.banner.as_ref().map(|b| b.kind.code()) == Some("draft_conflict") {
                    state.banner = None;
                }
            } else {
                state.remote = snapshot;
            }
            vec![]
        }
        StudioEvent::RemoteGraphFetchFailed { message } => {
            vec![Effect::ShowNotice {
                text: format!("读取线上最新图失败: {}", message),
                tone: "warn".into(),
            }]
        }
        StudioEvent::BannerRaised { kind, text } => {
            if text.trim().is_empty() {
                state.banner = None;
            } else {
                state.banner = Some(BannerState { kind, text });
            }
            vec![]
        }
        StudioEvent::RemoteInstancePolled { mut remote } => {
            let mut changed_local = false;
            if !state.graph_dirty() && !state.apply_saving() {
                remote.graph_version = remote.graph_version.max(1);
                state.local.nodes = remote.nodes.clone();
                state.local.name = remote.name.clone();
                state.local.max_parallel = remote.max_parallel;
                state.local.graph_version = remote.graph_version;
                changed_local = true;
                let mut b = remote.clone();
                b.positions = state.local.positions.clone();
                state.base = b;
                state.base.positions = state.local.positions.clone();
            }
            let base_gv = state.base.graph_version;
            let remote_gv = remote.graph_version;
            state.remote = remote;
            if remote_gv > base_gv && state.banner.is_none() {
                state.banner = Some(BannerState {
                    kind: BannerKind::InstanceRemoteAhead {
                        remote_version: remote_gv,
                    },
                    text: format!(
                        "线上图已更新到 v{}（你的画布基于 v{}）。本地未应用更改已完整保留，可点击「三方合并线上新版本」合并双方改动。",
                        remote_gv, base_gv
                    ),
                });
            }
            if changed_local {
                vec![Effect::RefreshInstanceRuntime]
            } else {
                vec![]
            }
        }
    }
}

mod events;
mod intent;

use events::{on_apply_completed, on_draft_ack, on_layout_ack, on_remote_fetched};
use intent::reduce_intent;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;
    use workstation_domain::WorkflowNodeSpec;

    fn make_node(id: &str, cmd: &str) -> WorkflowNodeSpec {
        WorkflowNodeSpec {
            id: id.into(),
            title: id.into(),
            kind: "command".into(),
            goal: None,
            cwd: None,
            driver_kind: None,
            isolation_mode: None,
            verify_commands: vec![],
            command: Some(cmd.into()),
            mobile: None,
            depends_on: vec![],
            optional: None,
            timeout_sec: Some(60),
            autonomy_profile: None,
            protected_paths: vec![],
            locked: None,
            origin: None,
            notes: None,
            auto_retry: None,
            on_failure: None,
        }
    }

    fn loaded_state(mode: &str, doc_key: &str) -> StudioSessionState {
        let mut s = StudioSessionState::new("reducer-test");
        let snap = DocSnapshot {
            nodes: vec![make_node("a", "echo 1")],
            positions: HashMap::from([("a".into(), (10.0, 20.0))]),
            name: "demo".into(),
            max_parallel: Some(3),
            graph_version: 1,
            updated_at: 100,
        };
        reduce(
            &mut s,
            StudioEvent::DocLoaded {
                snapshot: snap,
                doc_key: doc_key.into(),
                mode: mode.into(),
            },
        );
        s
    }

    #[test]
    fn layout_save_deduplicates_inflight_and_reschedules_when_moved_again() {
        // Template mode ignores SaveLayout
        let mut tpl = loaded_state("template", "tpl_1");
        assert!(reduce(&mut tpl, StudioEvent::Intent(StudioIntent::SaveLayout)).is_empty());

        let mut s = loaded_state("instance", "task_1");
        let mark_fx = reduce(&mut s, StudioEvent::Intent(StudioIntent::MarkLayoutDirty));
        assert!(s.layout_save_requested);
        assert_eq!(mark_fx, vec![Effect::ScheduleLayoutSave { after_ms: 1400 }]);

        // Move node and save layout
        let mut snap1 = s.local.clone();
        snap1.positions.insert("a".into(), (120.0, 80.0));
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: snap1,
                commit_undo: false,
            },
        );
        let eff1 = reduce(&mut s, StudioEvent::Intent(StudioIntent::SaveLayout));
        assert_eq!(eff1.len(), 1);
        let Effect::LayoutSaveRpc {
            request_id: id1, ..
        } = eff1[0]
        else {
            panic!("expected LayoutSaveRpc");
        };

        // Duplicate SaveLayout with identical positions is deduplicated
        assert!(reduce(&mut s, StudioEvent::Intent(StudioIntent::SaveLayout)).is_empty());

        // Move node again while first save is in flight
        let mut snap2 = s.local.clone();
        snap2.positions.insert("a".into(), (240.0, 160.0));
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: snap2,
                commit_undo: false,
            },
        );

        // Stale request_id ack is ignored
        assert!(
            reduce(
                &mut s,
                StudioEvent::LayoutSaveAck {
                    request_id: 9999,
                    ok: true,
                }
            )
            .is_empty()
        );

        // First ack advances base.positions to (120, 80) and schedules immediate follow-up
        let ack1 = reduce(
            &mut s,
            StudioEvent::LayoutSaveAck {
                request_id: id1,
                ok: true,
            },
        );
        assert_eq!(s.base.positions.get("a"), Some(&(120.0, 80.0)));
        assert_eq!(ack1, vec![Effect::ScheduleLayoutSave { after_ms: 0 }]);

        // Follow-up save fails (ok: false) -> base does not advance
        let eff2 = reduce(&mut s, StudioEvent::Intent(StudioIntent::SaveLayout));
        let Effect::LayoutSaveRpc {
            request_id: id2, ..
        } = eff2[0]
        else {
            panic!("expected second LayoutSaveRpc");
        };
        let ack2 = reduce(
            &mut s,
            StudioEvent::LayoutSaveAck {
                request_id: id2,
                ok: false,
            },
        );
        assert!(ack2.is_empty());
        assert_eq!(s.base.positions.get("a"), Some(&(120.0, 80.0)));
        assert!(s.layout_needs_save());
    }

    #[test]
    fn undo_and_redo_transitions_restore_snapshots_and_clear_redo_on_new_edit() {
        let mut s = loaded_state("template", "tpl_undo");

        // Empty stacks are no-ops
        assert!(reduce(&mut s, StudioEvent::Intent(StudioIntent::Undo)).is_empty());
        assert!(reduce(&mut s, StudioEvent::Intent(StudioIntent::Redo)).is_empty());
        assert_eq!(s.local_revision, 0);

        let mut snap1 = s.local.clone();
        snap1.nodes[0].command = Some("echo 2".into());
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: snap1,
                commit_undo: true,
            },
        );
        let mut snap2 = s.local.clone();
        snap2.nodes[0].command = Some("echo 3".into());
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: snap2,
                commit_undo: true,
            },
        );
        assert_eq!(s.undo_stack.len(), 2);
        assert!(s.redo_stack.is_empty());

        // Undo twice
        reduce(&mut s, StudioEvent::Intent(StudioIntent::Undo));
        assert_eq!(s.local.nodes[0].command.as_deref(), Some("echo 2"));
        assert_eq!(s.redo_stack.len(), 1);

        reduce(&mut s, StudioEvent::Intent(StudioIntent::Undo));
        assert_eq!(s.local.nodes[0].command.as_deref(), Some("echo 1"));
        assert_eq!(s.redo_stack.len(), 2);

        // Redo once
        reduce(&mut s, StudioEvent::Intent(StudioIntent::Redo));
        assert_eq!(s.local.nodes[0].command.as_deref(), Some("echo 2"));
        assert_eq!(s.undo_stack.len(), 1);
        assert_eq!(s.redo_stack.len(), 1);

        // New edit with commit_undo clears redo stack
        let mut snap3 = s.local.clone();
        snap3.nodes[0].command = Some("echo branch".into());
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: snap3,
                commit_undo: true,
            },
        );
        assert!(s.redo_stack.is_empty());
        assert_eq!(s.local.nodes[0].command.as_deref(), Some("echo branch"));
    }

    #[test]
    fn draft_and_apply_error_and_conflict_recovery_paths() {
        // 1. Draft VERSION_CONFLICT sets conflict state, banner, and warn notice (non-silent)
        let mut s = loaded_state("template", "tpl_err");
        let mut edited = s.local.clone();
        edited.nodes[0].command = Some("echo local".into());
        reduce(
            &mut s,
            StudioEvent::LocalDocEdited {
                snapshot: edited,
                commit_undo: false,
            },
        );
        let eff = reduce(
            &mut s,
            StudioEvent::Intent(StudioIntent::SaveDraft {
                force: false,
                silent: false,
            }),
        );
        let Effect::SaveDraftRpc {
            request_id: rid1, ..
        } = eff[0]
        else {
            panic!("expected SaveDraftRpc");
        };
        let conflict_fx = reduce(
            &mut s,
            StudioEvent::DraftSaveAck {
                request_id: rid1,
                result: Err(WireFailure::new("VERSION_CONFLICT", "")
                    .with_details(Some(json!({ "expected": 100, "actual": 250 })))),
            },
        );
        assert_eq!(s.draft_conflict, Some((100, 250)));
        assert_eq!(s.banner_kind_code(), "draft_conflict");
        assert!(matches!(
            conflict_fx.as_slice(),
            [Effect::ShowNotice { tone, .. }] if tone == "warn"
        ));

        // Non-force save is blocked while conflict exists
        assert!(
            reduce(
                &mut s,
                StudioEvent::Intent(StudioIntent::SaveDraft {
                    force: false,
                    silent: false,
                })
            )
            .is_empty()
        );

        // Force save with non-conflict error emits bad notice
        let eff_force = reduce(
            &mut s,
            StudioEvent::Intent(StudioIntent::SaveDraft {
                force: true,
                silent: false,
            }),
        );
        let Effect::SaveDraftRpc {
            request_id: rid2, ..
        } = eff_force[0]
        else {
            panic!("expected forced SaveDraftRpc");
        };
        let err_fx = reduce(
            &mut s,
            StudioEvent::DraftSaveAck {
                request_id: rid2,
                result: Err(WireFailure::new("INTERNAL", "disk full")),
            },
        );
        assert_eq!(
            err_fx,
            vec![Effect::ShowNotice {
                text: "保存草稿失败: disk full".into(),
                tone: "bad".into(),
            }]
        );

        // 2. Apply VERSION_CONFLICT sets InstanceConflict banner; non-conflict emits bad notice
        let mut inst = loaded_state("instance", "task_err");
        let apply_eff = reduce(
            &mut inst,
            StudioEvent::Intent(StudioIntent::Apply {
                start: false,
                opts: Default::default(),
            }),
        );
        let Effect::ApplySpecRpc {
            request_id: arid1, ..
        } = apply_eff[0]
        else {
            panic!("expected ApplySpecRpc");
        };
        let apply_conflict_fx = reduce(
            &mut inst,
            StudioEvent::ApplyCompleted {
                request_id: arid1,
                result: Err(WireFailure::new("VERSION_CONFLICT", "stale")
                    .with_details(Some(json!({ "actual": 4 })))),
            },
        );
        assert_eq!(inst.apply_conflict_remote_version, Some(4));
        assert_eq!(inst.banner_kind_code(), "instance_conflict");
        assert!(matches!(
            apply_conflict_fx.as_slice(),
            [Effect::ShowNotice { tone, .. }] if tone == "warn"
        ));

        let apply_eff2 = reduce(
            &mut inst,
            StudioEvent::Intent(StudioIntent::Apply {
                start: false,
                opts: Default::default(),
            }),
        );
        let Effect::ApplySpecRpc {
            request_id: arid2, ..
        } = apply_eff2[0]
        else {
            panic!("expected second ApplySpecRpc");
        };
        let apply_err_fx = reduce(
            &mut inst,
            StudioEvent::ApplyCompleted {
                request_id: arid2,
                result: Err(WireFailure::new("BAD_SPEC", "cycle detected")),
            },
        );
        assert_eq!(
            apply_err_fx,
            vec![Effect::ShowNotice {
                text: "应用图变更失败: cycle detected".into(),
                tone: "bad".into(),
            }]
        );

        // 3. RemoteGraphFetchFailed emits warn notice
        let fetch_err = reduce(
            &mut inst,
            StudioEvent::RemoteGraphFetchFailed {
                message: "timeout".into(),
            },
        );
        assert_eq!(
            fetch_err,
            vec![Effect::ShowNotice {
                text: "读取线上最新图失败: timeout".into(),
                tone: "warn".into(),
            }]
        );
    }
}
