use crate::AppState;
use crate::supervisor::Supervisor;
use crate::supervisor::helpers::short6;
use crate::types::*;
use crate::verify;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use workstation_application::supervisor_policy;
use workstation_domain::TaskStatus;

impl Supervisor {
    pub(super) async fn followup_budget(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        tid: &str,
        gate: &GateRecord,
        choice: &str,
    ) {
        let ctx = state.store.get_gate_context(&gate.id).await;
        if ctx.workflow_budget {
            let rt = self.get_or_create_rt(tid).await;
            rt.wf_notify.notify_waiters();
            if choice == "abort" {
                if !rt.flags.loop_running.load(Ordering::SeqCst) {
                    self.cancel_task(state, tid).await.ok();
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
            return;
        }
        if choice == "continue_more" {
            let cur = state
                .store
                .get_task(tid)
                .await
                .ok()
                .flatten()
                .map(|t| t.attempt)
                .unwrap_or(4);
            let next_max = supervisor_policy::compute_budget_continue_max_attempts(cur);
            state
                .store
                .transition_task_status_with_patch(
                    tid,
                    TaskStatus::Ready,
                    json!({ "maxAttempts": next_max, "repeatFailCount": 0 }),
                    None,
                )
                .await
                .ok();
            self.ensure_loop_running(
                state.clone(),
                tid,
                Some("人工已批准追加预算轮次，请继续修复剩余失败项并通过独立验收。".into()),
            )
            .await
            .ok();
        } else if choice == "abort" {
            self.cancel_task(state, tid).await.ok();
        }
    }

    pub(super) async fn followup_verify_required(
        self: &Arc<Self>,
        state: &Arc<AppState>,
        tid: &str,
        gate: &GateRecord,
        choice: &str,
    ) {
        if choice == "accept_unverified" {
            state
                .store
                .transition_task_status_with_patch(
                    tid,
                    TaskStatus::Done,
                    json!({ "activeRunId": Value::Null, "failureSig": "", "repeatFailCount": 0 }),
                    None,
                )
                .await
                .ok();
            state
                .store
                .upsert_work_unit(
                    tid,
                    &format!("wu_{}_2", short6(tid)),
                    "独立验证与交付（人工知情接受）",
                    "done",
                )
                .await
                .ok();
            state
                .store
                .append_task_done(
                    tid,
                    None,
                    workstation_protocol::TaskDonePayload::new(
                        "人工在 verify_required 门禁明确确认接受未验证交付（未执行命令级验收）",
                    )
                    .with_verification_kind("human_accepted_unverified"),
                )
                .await
                .ok();
            state.hub.publish_push(
                "overview",
                json!({ "reason": workstation_protocol::event::TASK_DONE_KIND, "taskId": tid }),
            );
        } else if choice == "provide_and_retry" {
            let note = state
                .store
                .get_gate_note(&gate.id)
                .await
                .unwrap_or_default();
            let cmds = supervisor_policy::parse_verify_commands_from_note(&note);
            if cmds.is_empty() {
                state
                    .store
                    .transition_task_status(tid, TaskStatus::Verifying, None)
                    .await
                    .ok();
                let _ = state
                    .store
                    .create_gate(
                        Some(tid.to_string()),
                        "verify_required",
                        "补充验收命令不能为空",
                        "上一次选择了「补充命令后重验」，但备注中没有可执行的命令。请在备注/输入框中按行写入验收命令（例如：cargo test 或 ./verify.sh）后再次提交。",
                        "high",
                        &json!({ "kind": "verify_required", "retryOf": gate.id }),
                        vec![
                            GateChoice {
                                id: "provide_and_retry".into(),
                                label: "补充命令后重验（备注填写命令）".into(),
                                rule_prefixes: Vec::new(),
                            },
                            GateChoice {
                                id: "accept_unverified".into(),
                                label: "接受未验证交付（明确知情确认）".into(),
                                rule_prefixes: Vec::new(),
                            },
                            GateChoice {
                                id: "abort".into(),
                                label: "终止任务".into(),
                                rule_prefixes: Vec::new(),
                            },
                        ],
                        Some("provide_and_retry".into()),
                        json!({}),
                        None,
                    )
                    .await
                    .ok();
                return;
            }
            let t = state.store.get_task(tid).await.ok().flatten();
            let cwd = t
                .as_ref()
                .map(|x| x.effective_cwd.clone())
                .unwrap_or_else(|| ".".into());
            let mut prot = t
                .as_ref()
                .map(|x| x.protected_paths.clone())
                .unwrap_or_default();
            for sp in verify::extract_script_protected_paths(&cmds, std::path::Path::new(&cwd)) {
                if !prot.contains(&sp) {
                    prot.push(sp);
                }
            }
            state
                .store
                .transition_task_status_with_patch(
                    tid,
                    TaskStatus::Ready,
                    json!({
                        "verifyCommands": cmds,
                        "protectedPaths": prot,
                        "activeRunId": Value::Null,
                        "repeatFailCount": 0,
                        "failureSig": ""
                    }),
                    None,
                )
                .await
                .ok();
            self.ensure_loop_running(
                state.clone(),
                tid,
                Some("人工已补充独立验收命令。请核对当前实现是否满足原始目标，确认后由 Core 运行新验收命令独立复验。".into()),
            )
            .await
            .ok();
        } else if choice == "abort" {
            self.cancel_task(state, tid).await.ok();
        }
    }
}
