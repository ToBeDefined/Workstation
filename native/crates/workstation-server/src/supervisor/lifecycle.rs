use super::Supervisor;
use crate::AppState;
use crate::types::*;
use crate::verify;
use crate::workspace;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use workstation_application::supervisor_policy::{
    self, SupervisorLifecycleError, pause_target_task_status,
};
use workstation_domain::TaskStatus;

#[derive(Debug, Clone, Copy, Default)]
pub struct WorktreeCleanupOptions {
    pub force: bool,
    pub keep_worktree: bool,
}

impl WorktreeCleanupOptions {
    pub fn from_rpc_params(params: &Value) -> Self {
        Self {
            force: params
                .get("force")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            keep_worktree: params
                .get("keepWorktree")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }
    }
}

fn map_lifecycle_err(err: SupervisorLifecycleError) -> RpcError {
    match err {
        SupervisorLifecycleError::InvalidState { reason, message } => {
            RpcError::invalid(message).with_reason(reason)
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ForkTaskOptions {
    pub title: Option<String>,
    pub prompt: Option<String>,
    pub driver_kind: Option<String>,
    pub authorize_local: bool,
}

mod control;
mod fork;
mod turn;
mod worktree;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::clock::test_support::FakeClock;
    use crate::supervisor::test_support::{create_test_task, make_test_state_with};

    #[tokio::test]
    async fn pause_task_times_out_fast_with_fake_clock_and_marks_paused() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let clock = Arc::new(FakeClock::auto_advance(1_000));
        let supervisor =
            Arc::new(Supervisor::new(dir.path().to_path_buf(), None).with_clock(clock.clone()));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;
        rt.flags.loop_running.store(true, Ordering::SeqCst);
        rt.flags.turn_in_flight.store(true, Ordering::SeqCst);

        let updated = supervisor.pause_task(&state, &task.id).await.unwrap();
        assert_eq!(updated.status, "paused");
        assert!(!rt.flags.turn_in_flight.load(Ordering::SeqCst));
        assert!(!rt.flags.pause_requested.load(Ordering::SeqCst));
        assert!(!clock.recorded_sleeps().is_empty());
    }

    #[tokio::test]
    async fn rewind_workspace_returns_rewind_busy_fast_on_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();
        let init = tokio::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&ws_dir)
            .status()
            .await
            .unwrap();
        assert!(init.success());

        let clock = Arc::new(FakeClock::auto_advance(1_000));
        let supervisor =
            Arc::new(Supervisor::new(dir.path().to_path_buf(), None).with_clock(clock.clone()));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;

        let cp = CheckpointRecord {
            id: "cp_test_1".into(),
            task_id: task.id.clone(),
            run_id: "run_1".into(),
            attempt: 1,
            tree_oid: "4b825dc642cb6eb9a060e54bf8d69288fbee4904".into(),
            tree_hash: "hash1".into(),
            ref_name: "refs/workstation/test".into(),
            created_at: 1_000,
        };
        state.store.insert_checkpoint(&cp).await.unwrap();

        let rt = supervisor.get_or_create_rt(&task.id).await;
        rt.flags.turn_in_flight.store(true, Ordering::SeqCst);

        let err = supervisor
            .rewind_task(&state, &task.id, &cp.id)
            .await
            .unwrap_err();
        assert_eq!(err.code, "REWIND_BUSY");
        assert!(!rt.flags.rewind_requested.load(Ordering::SeqCst));
        assert!(!clock.recorded_sleeps().is_empty());
    }
}
