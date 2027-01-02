use super::super::helpers::short6;
use super::super::{Supervisor, TaskRuntime};
use crate::AppState;
use crate::types::*;
use crate::workspace::{self, PreparedWorkspace};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use workstation_application::supervisor_policy;
use workstation_domain::TaskStatus;

impl Supervisor {
    /// Acquires (or reuses) a prepared workspace for `task_id`, handling lease queueing,
    /// pool exhaustion gates, and early pause/cancel requests.
    ///
    /// Returns `Ok(Some(ws))` when the workspace is ready to use, or `Ok(None)` when
    /// the loop should exit cleanly (cancelled, paused, pool exhausted, or workspace setup failed).
    pub(super) async fn acquire_workspace(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        rt: &Arc<TaskRuntime>,
        task: &mut TaskRecord,
    ) -> anyhow::Result<Option<PreparedWorkspace>> {
        if let Some(ws) = rt.workspace.lock().clone() {
            return Ok(Some(ws));
        }

        // Workspace acquisition with polite lease queueing for in-place mutual exclusion
        let deadline = self.clock.now_ms() + 10 * 60_000;
        let mut attempt_wait = 0;
        let prepared = loop {
            if rt.flags.cancel_requested.load(Ordering::SeqCst) {
                return Ok(None);
            }
            if rt.flags.pause_requested.load(Ordering::SeqCst) {
                let target_st = supervisor_policy::pause_target_task_status(&task.mode);
                state
                    .store
                    .transition_task_status_with_patch(
                        task_id,
                        target_st,
                        json!({ "activeRunId": Value::Null }),
                        None,
                    )
                    .await
                    .ok();
                rt.flags.pause_requested.store(false, Ordering::SeqCst);
                rt.flags.interrupt_requested.store(false, Ordering::SeqCst);
                rt.set_cancel(false);
                return Ok(None);
            }
            match workspace::prepare_workspace(&state.store, task, &self.home).await {
                Ok(p) => break p,
                Err(e) if e.code == "WORKSPACE_BUSY" && task.isolation_mode != "pool" => {
                    if self.clock.now_ms() > deadline {
                        return Err(anyhow::anyhow!("workspace lease wait timed out"));
                    }
                    attempt_wait += 1;
                    if attempt_wait == 1 {
                        state
                            .store
                            .transition_task_status(task_id, TaskStatus::QueuedLease, None)
                            .await
                            .ok();
                        state
                            .store
                            .record_task_event(
                                task_id,
                                None,
                                "workspace_lease_queued",
                                json!({ "reason": e.message }),
                            )
                            .await;
                    }
                    self.clock
                        .sleep(std::time::Duration::from_millis(1000))
                        .await;
                    *task = self.store_task(&state.store, task_id).await?;
                }
                Err(e) if e.code == "WORKSPACE_BUSY" => {
                    // pool mode also queues briefly then opens pool_exhausted gate if still unavailable
                    let now = self.clock.now_ms();
                    if now > deadline.min(now + 10_000) && attempt_wait > 0 {
                        state
                            .store
                            .transition_task_status(task_id, TaskStatus::Stagnated, None)
                            .await
                            .ok();
                        let (g, _) = state
                            .store
                            .create_gate(
                                Some(task_id.to_string()),
                                "pool_exhausted",
                                "目录池槽位已全部占用",
                                &e.message,
                                "medium",
                                &json!({ "kind": "pool_exhausted" }),
                                vec![
                                    GateChoice {
                                        id: "retry_pool".into(),
                                        label: "重试分配槽位".into(),
                                        rule_prefixes: Vec::new(),
                                    },
                                    GateChoice {
                                        id: "abort".into(),
                                        label: "终止任务".into(),
                                        rule_prefixes: Vec::new(),
                                    },
                                ],
                                Some("retry_pool".into()),
                                json!({}),
                                None,
                            )
                            .await?;
                        let _ = g;
                        state
                            .hub
                            .publish_push("overview", json!({ "reason": "pool_exhausted" }));
                        return Ok(None);
                    }
                    attempt_wait += 1;
                    self.clock
                        .sleep(std::time::Duration::from_millis(1000))
                        .await;
                }
                Err(e) => {
                    state
                        .store
                        .transition_task_status(task_id, TaskStatus::Failed, None)
                        .await
                        .ok();
                    state
                        .store
                        .record_task_event(
                            task_id,
                            None,
                            "workspace_failed",
                            json!({ "error": e.message }),
                        )
                        .await;
                    return Ok(None);
                }
            }
        };

        state
            .store
            .transition_task_status_with_patch(
                task_id,
                TaskStatus::Ready,
                json!({
                    "effectiveCwd": prepared.effective_cwd,
                    "workspaceMode": prepared.workspace_mode,
                    "worktreeRepoRoot": prepared.worktree_repo_root,
                    "worktreePath": prepared.worktree_path
                }),
                None,
            )
            .await
            .ok();
        state
            .store
            .record_task_event(
                task_id,
                None,
                "workspace_prepared",
                json!({
                    "mode": prepared.workspace_mode,
                    "effectiveCwd": prepared.effective_cwd,
                    "poolSlotId": prepared.pool_slot_id,
                    "worktreeRepoRoot": prepared.worktree_repo_root,
                    "worktreePath": prepared.worktree_path
                }),
            )
            .await;
        *rt.workspace.lock() = Some(prepared.clone());
        Ok(Some(prepared))
    }

    /// Spawns a background lease-renewal heartbeat for `ws` until the returned flag is set.
    pub(super) fn spawn_lease_heartbeat(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        ws: &PreparedWorkspace,
    ) -> Arc<AtomicBool> {
        let hb_stop = Arc::new(AtomicBool::new(false));
        let hb_s = state.store.clone();
        let hb_ws = ws.clone();
        let hb_tid = task_id.to_string();
        let hb_flag = hb_stop.clone();
        let hb_clock = self.clock.clone();
        tokio::spawn(async move {
            while !hb_flag.load(Ordering::SeqCst) {
                workspace::renew_workspace_lease(&hb_s, &hb_ws, &hb_tid).await;
                for _ in 0..60 {
                    if hb_flag.load(Ordering::SeqCst) {
                        return;
                    }
                    hb_clock.sleep(std::time::Duration::from_millis(1000)).await;
                }
            }
        });
        hb_stop
    }

    /// Seeds initial plan work units from acceptance criteria (or default 3-step plan) if none exist.
    pub(super) async fn seed_initial_work_units(&self, state: &Arc<AppState>, task_id: &str) {
        let existing_wus = state
            .store
            .list_work_units(task_id)
            .await
            .unwrap_or_default();
        if !existing_wus.is_empty() {
            return;
        }
        let criteria = state.acceptance_criteria(task_id).await;
        if !criteria.is_empty() {
            for (i, c) in criteria.iter().take(10).enumerate() {
                state
                    .store
                    .upsert_work_unit(
                        task_id,
                        &format!("wu_{}_{}", short6(task_id), i),
                        c,
                        "pending",
                    )
                    .await
                    .ok();
            }
        } else {
            for (i, title) in ["理解与设计", "代码实现", "独立验证与交付"]
                .iter()
                .enumerate()
            {
                state
                    .store
                    .upsert_work_unit(
                        task_id,
                        &format!("wu_{}_{}", short6(task_id), i),
                        title,
                        if i == 0 { "running" } else { "pending" },
                    )
                    .await
                    .ok();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::test_support::{create_test_task, make_test_state_with};

    #[tokio::test]
    async fn acquire_workspace_honors_pause_requested_before_preparing() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let mut task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        let rt = supervisor.get_or_create_rt(&task.id).await;
        rt.flags.pause_requested.store(true, Ordering::SeqCst);

        let task_id = task.id.clone();
        let res = supervisor
            .acquire_workspace(&state, &task_id, &rt, &mut task)
            .await
            .unwrap();
        assert!(res.is_none());
        let updated = state.store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(updated.status, "paused");
    }

    #[tokio::test]
    async fn seed_initial_work_units_creates_default_three_phases() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;

        supervisor.seed_initial_work_units(&state, &task.id).await;
        let wus = state.store.list_work_units(&task.id).await.unwrap();
        assert_eq!(wus.len(), 3);
        let by_title = |title: &str| {
            wus.iter()
                .find(|w| w.title == title)
                .map(|w| w.status.as_str())
        };
        assert_eq!(by_title("理解与设计"), Some("running"));
        assert_eq!(by_title("代码实现"), Some("pending"));
        assert_eq!(by_title("独立验证与交付"), Some("pending"));
    }
}
