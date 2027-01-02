//! Per-session caches and async bookkeeping. Feature reducers live in desktop-core.
use super::{PendingGate, workflow_studio};
use crate::timeline::TimelineRawStore;
use nsh_core::prelude::Signal;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

#[derive(Default)]
pub struct TimelineRuntime {
    pub raw_events: Mutex<TimelineRawStore>,
    pub open_tools: Mutex<std::collections::HashMap<String, usize>>,
    pub latest_seq: AtomicI64,
    pub fallback_seq: AtomicI64,
}

#[derive(Default)]
pub struct DiffRuntime {
    pub loaded_task_id: Mutex<String>,
    pub loaded_paths: Mutex<std::collections::HashSet<String>>,
    pub patch_loaded: AtomicBool,
}

#[derive(Default)]
pub struct StudioRuntime {
    pub history: Mutex<workflow_studio::StudioUndoHistory>,
    pub drag: Mutex<Option<workflow_studio::StudioDragState>>,
    pub autosave_due_ms: AtomicU64,
    pub layout_due_ms: AtomicU64,
    pub local_val_due_ms: AtomicU64,
    pub last_poll_ms: AtomicU64,
    pub last_val_edit_ms: AtomicU64,
    pub last_val_req_ms: AtomicU64,
    pub val_inflight: AtomicBool,
    pub val_dirty: AtomicBool,
    pub doc_epoch: AtomicU64,
    pub tpl_seq: AtomicU64,
    pub rt_seq: AtomicU64,
    pub history_seq: AtomicU64,
}

#[derive(Default)]
pub struct OmniRuntime {
    pub search_due_ms: AtomicU64,
    pub last_sent_query: Mutex<String>,
}

#[derive(Default)]
pub struct ScreenshotsRuntime {
    pub last_request: Mutex<String>,
    pub last_all_request: Mutex<String>,
    pub paths: Mutex<std::collections::HashMap<String, std::path::PathBuf>>,
}

#[derive(Default)]
pub struct GatesRuntime {
    pub pending: Mutex<Option<PendingGate>>,
    pub notes: Mutex<std::collections::HashMap<String, Signal<String>>>,
}

impl TimelineRuntime {
    pub(super) fn reset(&self) {
        self.latest_seq.store(0, Ordering::SeqCst);
        self.fallback_seq.store(0, Ordering::SeqCst);
        self.raw_events.lock().unwrap().clear();
        self.open_tools.lock().unwrap().clear();
    }
}

impl DiffRuntime {
    pub(super) fn reset(&self) {
        self.loaded_task_id.lock().unwrap().clear();
        self.loaded_paths.lock().unwrap().clear();
        self.patch_loaded.store(false, Ordering::SeqCst);
    }
}

impl StudioRuntime {
    pub(super) fn schedule_validation(&self, now: u64) {
        self.local_val_due_ms.store(now + 250, Ordering::SeqCst);
        self.doc_epoch.fetch_add(1, Ordering::SeqCst);
        self.val_dirty.store(true, Ordering::SeqCst);
        self.last_val_edit_ms.store(now, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_reset_clears_both_cursors_and_only_its_own_session() {
        let first = TimelineRuntime::default();
        let second = TimelineRuntime::default();
        for timeline in [&first, &second] {
            timeline.latest_seq.store(30, Ordering::SeqCst);
            timeline.fallback_seq.store(9, Ordering::SeqCst);
            timeline
                .raw_events
                .lock()
                .unwrap()
                .insert_batch([serde_json::json!({"seq": 30})]);
            timeline.open_tools.lock().unwrap().insert("tool".into(), 0);
        }
        first.reset();
        assert_eq!(first.latest_seq.load(Ordering::SeqCst), 0);
        assert_eq!(first.fallback_seq.load(Ordering::SeqCst), 0);
        assert!(first.raw_events.lock().unwrap().is_empty());
        assert!(first.open_tools.lock().unwrap().is_empty());
        assert_eq!(second.latest_seq.load(Ordering::SeqCst), 30);
        assert_eq!(second.raw_events.lock().unwrap().len(), 1);
    }

    #[test]
    fn each_edit_advances_generation_and_reschedules_validation() {
        let runtime = StudioRuntime::default();
        runtime.schedule_validation(10);
        runtime.schedule_validation(20);
        assert_eq!(runtime.doc_epoch.load(Ordering::SeqCst), 2);
        assert_eq!(runtime.local_val_due_ms.load(Ordering::SeqCst), 270);
        assert_eq!(runtime.last_val_edit_ms.load(Ordering::SeqCst), 20);
        assert!(runtime.val_dirty.load(Ordering::SeqCst));
    }
}
