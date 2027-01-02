use crate::drivers::DriverHandle;
use crate::types::PromptAttachment;
use crate::workspace::PreparedWorkspace;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::{Mutex, watch};

pub struct RuntimeFlags {
    pub turn_in_flight: AtomicBool,
    pub loop_running: AtomicBool,
    pub cancel_requested: AtomicBool,
    pub interrupt_requested: AtomicBool,
    pub pause_requested: AtomicBool,
    pub rewind_requested: AtomicBool,
}

#[derive(Default)]
pub struct LoopLifecycle {
    pub running: bool,
    pub pending_restart: Option<(Option<String>, Vec<PromptAttachment>)>,
}

pub struct TaskRuntime {
    pub task_id: String,
    pub flags: Arc<RuntimeFlags>,
    pub loop_lifecycle: parking_lot::Mutex<LoopLifecycle>,
    pub driver: Mutex<Option<DriverHandle>>,
    pub active_driver_tx:
        parking_lot::Mutex<Option<tokio::sync::mpsc::UnboundedSender<crate::drivers::DriverCmd>>>,
    pub workspace: parking_lot::Mutex<Option<PreparedWorkspace>>,
    pub allowed_signatures: parking_lot::Mutex<HashSet<String>>,
    pub cancel_signal: Arc<AtomicBool>,
    pub cancel_tx: watch::Sender<bool>,
    pub status_tx: watch::Sender<String>,
    pub wf_notify: tokio::sync::Notify,
    pub node_cancels: parking_lot::Mutex<HashMap<String, watch::Sender<bool>>>,
}

impl TaskRuntime {
    pub(crate) fn set_cancel(&self, cancelled: bool) {
        self.cancel_signal.store(cancelled, Ordering::SeqCst);
        let _ = self.cancel_tx.send(cancelled);
    }

    pub(crate) fn clear_pending_restart(&self) {
        self.loop_lifecycle.lock().pending_restart = None;
    }

    pub(crate) fn has_pending_restart(&self) -> bool {
        self.loop_lifecycle.lock().pending_restart.is_some()
    }

    pub(crate) fn publish_status(&self, status: &str) {
        self.status_tx.send_if_modified(|cur| {
            if cur.as_str() != status {
                cur.clear();
                cur.push_str(status);
                true
            } else {
                false
            }
        });
    }
}

pub struct LoopGuard {
    pub rt: Arc<TaskRuntime>,
    pub disarmed: bool,
}
impl Drop for LoopGuard {
    fn drop(&mut self) {
        if self.disarmed {
            return;
        }
        {
            let mut lc = self.rt.loop_lifecycle.lock();
            lc.running = false;
            lc.pending_restart = None;
        }
        self.rt.flags.loop_running.store(false, Ordering::SeqCst);
        self.rt.status_tx.send_modify(|_| {});
    }
}
