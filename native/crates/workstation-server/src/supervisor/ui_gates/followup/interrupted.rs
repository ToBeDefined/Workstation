use crate::AppState;
use crate::supervisor::Supervisor;
use crate::types::*;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use workstation_domain::TaskStatus;

impl Supervisor {
    pub(super) async fn followup_interrupted(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        tid: &str,
        choice: &str,
    ) {
        if choice == "resume_interrupted" {
            let t = state.store.get_task(tid).await.ok().flatten();
            if let Some(t) = &t {
                if t.mode == "workflow" {
                    let kids = state.store.list_child_paused_tasks(tid).await;
                    for cid in kids {
                        let open_g = state
                            .store
                            .list_gates(Some("open".into()), Some(cid.clone()), 50)
                            .await
                            .unwrap_or_default();
                        for og in open_g.iter().filter(|g| g.kind == "interrupted") {
                            state.store.cancel_gate_from_driver(&og.id).await.ok();
                        }
                        state
                            .store
                            .transition_task_status(&cid, TaskStatus::Ready, None)
                            .await
                            .ok();
                        self.ensure_loop_running(state.clone(), &cid, None)
                            .await
                            .ok();
                    }
                    state
                        .store
                        .transition_task_status(tid, TaskStatus::Ready, None)
                        .await
                        .ok();
                    self.ensure_loop_running(state.clone(), tid, None)
                        .await
                        .ok();
                } else {
                    state
                        .store
                        .transition_task_status_with_patch(
                            tid,
                            TaskStatus::Ready,
                            json!({ "repeatFailCount": 0 }),
                            None,
                        )
                        .await
                        .ok();
                    self.ensure_loop_running(state.clone(), tid, None)
                        .await
                        .ok();
                }
            }
        } else if choice == "abort" {
            self.cancel_task(state, tid).await.ok();
        }
    }

    pub(super) async fn followup_workflow_node_failed(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        tid: &str,
        gate: &GateRecord,
        choice: &str,
        cur_status: &str,
    ) {
        let rt = self.get_or_create_rt(tid).await;
        rt.wf_notify.notify_waiters();
        if choice == "abort" {
            state
                .store
                .mark_gates_consumed(std::slice::from_ref(&gate.id))
                .await
                .ok();
            rt.flags.cancel_requested.store(true, Ordering::SeqCst);
            rt.set_cancel(true);
            rt.wf_notify.notify_waiters();
            if !rt.flags.loop_running.load(Ordering::SeqCst) {
                self.cancel_task(state, tid).await.ok();
            }
        } else if choice == "fail_workflow" {
            if !rt.flags.loop_running.load(Ordering::SeqCst) {
                state
                    .store
                    .transition_task_status(tid, TaskStatus::Ready, None)
                    .await
                    .ok();
                self.spawn_loop(state.clone(), tid, None).await.ok();
            }
        } else {
            if cur_status != "failed" {
                state
                    .store
                    .transition_task_status(tid, TaskStatus::Running, None)
                    .await
                    .ok();
            }
            if !rt.flags.loop_running.load(Ordering::SeqCst) {
                state
                    .store
                    .transition_task_status(tid, TaskStatus::Ready, None)
                    .await
                    .ok();
            }
            self.ensure_loop_running(state.clone(), tid, None)
                .await
                .ok();
        }
    }

    pub(super) async fn followup_workflow_approval(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        tid: &str,
        choice: &str,
        cur_status: &str,
    ) {
        let rt = self.get_or_create_rt(tid).await;
        rt.wf_notify.notify_waiters();
        if !matches!(cur_status, "done" | "cancelled" | "failed") {
            if choice == "reject" {
                if !rt.flags.loop_running.load(Ordering::SeqCst) {
                    state
                        .store
                        .transition_task_status(tid, TaskStatus::Ready, None)
                        .await
                        .ok();
                    self.spawn_loop(state.clone(), tid, None).await.ok();
                }
            } else {
                if !rt.flags.loop_running.load(Ordering::SeqCst) {
                    state
                        .store
                        .transition_task_status(tid, TaskStatus::Ready, None)
                        .await
                        .ok();
                }
                self.ensure_loop_running(state.clone(), tid, None)
                    .await
                    .ok();
            }
        }
    }

    pub(super) async fn followup_infra_retry(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        tid: &str,
        choice: &str,
    ) {
        if matches!(choice, "retry_launch" | "retry_pool") {
            state
                .store
                .transition_task_status_with_patch(
                    tid,
                    TaskStatus::Ready,
                    json!({ "repeatFailCount": 0 }),
                    None,
                )
                .await
                .ok();
            self.ensure_loop_running(state.clone(), tid, None)
                .await
                .ok();
        } else if choice == "abort" {
            self.cancel_task(state, tid).await.ok();
        }
    }
}
