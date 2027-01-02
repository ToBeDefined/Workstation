mod mobile;
use super::super::helpers::short6;
use super::super::{Supervisor, TaskRuntime};
use super::turn_phase::{CompletedTurn, TurnContext};
use crate::AppState;
use crate::types::*;
use crate::verify;
use crate::workspace::{self, PreparedWorkspace};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use workstation_application::supervisor_policy;
use workstation_domain::TaskStatus;

pub(super) enum VerifyStepOutcome {
    /// Verification failed without stagnation; loop should continue with updated `ctx.repair_evidence`.
    ContinueRepair,
    /// Verification ended the loop (passed, none_configured, stagnated, device_busy, paused, rewind).
    ExitLoop,
    /// Task was cancelled during verification; workspace and driver already released.
    ExitCancelled,
}

impl Supervisor {
    pub(super) async fn execute_verify_step(
        &self,
        state: &Arc<AppState>,
        task: &TaskRecord,
        rt: &Arc<TaskRuntime>,
        ws_ref: &PreparedWorkspace,
        ctx: &mut TurnContext,
        turn: CompletedTurn,
    ) -> anyhow::Result<VerifyStepOutcome> {
        let task_id = &task.id;
        let CompletedTurn {
            run_id,
            attempt,
            eff_cwd,
            base_tree,
            prot_snap,
            handle,
            pump_res,
        } = turn;

        // Mark implementation WU done, verification WU running
        state
            .store
            .upsert_work_unit(
                task_id,
                &format!("wu_{}_1", short6(task_id)),
                "代码实现",
                "done",
            )
            .await
            .ok();
        state
            .store
            .upsert_work_unit(
                task_id,
                &format!("wu_{}_2", short6(task_id)),
                "独立验证与交付",
                "running",
            )
            .await
            .ok();
        state
            .store
            .transition_task_status(task_id, TaskStatus::Verifying, None)
            .await
            .ok();
        state.hub.publish_push(
            "overview",
            json!({ "reason": "verifying", "taskId": task_id }),
        );

        // Hypothesis proposed before verification verdict
        let hyp_id = new_id("hyp");
        state
            .store
            .upsert_hypothesis(
                task_id,
                &hyp_id,
                &format!("第 {} 轮实现方案可满足目标并通过独立验收", attempt),
                "proposed",
                &truncate_chars(&pump_res.last_text, 600),
            )
            .await
            .ok();

        let cmds = self
            .store_task(&state.store, task_id)
            .await
            .map(|t| t.verify_commands)
            .unwrap_or_else(|_| task.verify_commands.clone());
        let verify_profile = self.effective_verify_policy_profile(task_id, &task.autonomy_profile);

        let mut ver = verify::execute_verification_with_policy(
            &cmds,
            std::path::Path::new(&eff_cwd),
            &prot_snap,
            verify::VERIFY_TIMEOUT_MS,
            Some(rt.cancel_signal.clone()),
            verify_profile,
        )
        .await;
        if rt.flags.rewind_requested.load(Ordering::SeqCst) {
            state
                .store
                .finish_run(
                    &run_id,
                    "cancelled",
                    None,
                    "interrupted for workspace rewind",
                    &base_tree,
                    "",
                    Some("cancelled"),
                    pump_res.cost_usd,
                    pump_res.tokens,
                )
                .await
                .ok();
            *rt.driver.lock().await = Some(handle);
            return Ok(VerifyStepOutcome::ExitLoop);
        }
        if rt.flags.pause_requested.load(Ordering::SeqCst) {
            rt.flags.pause_requested.store(false, Ordering::SeqCst);
            rt.flags.interrupt_requested.store(false, Ordering::SeqCst);
            rt.set_cancel(false);
            state
                .store
                .finish_run(
                    &run_id,
                    "interrupted",
                    None,
                    "paused during verification",
                    &base_tree,
                    "",
                    Some("cancelled"),
                    pump_res.cost_usd,
                    pump_res.tokens,
                )
                .await
                .ok();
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
            *rt.driver.lock().await = Some(handle);
            return Ok(VerifyStepOutcome::ExitLoop);
        }
        if rt.flags.cancel_requested.load(Ordering::SeqCst) || ver.status == "cancelled" {
            handle.close();
            state
                .store
                .finish_run(
                    &run_id,
                    "cancelled",
                    None,
                    "cancelled during verification",
                    &base_tree,
                    "",
                    Some("cancelled"),
                    pump_res.cost_usd,
                    pump_res.tokens,
                )
                .await
                .ok();
            state
                .store
                .transition_task_status(task_id, TaskStatus::Cancelled, Some("task_cancelled"))
                .await
                .ok();
            self.cancel_task_open_gates(state, task_id).await;
            workspace::release_workspace(&state.store, ws_ref, task_id, false).await;
            *rt.workspace.lock() = None;
            *rt.driver.lock().await = None;
            return Ok(VerifyStepOutcome::ExitCancelled);
        }

        let artifact_name = format!("verify-attempt-{}.log", attempt);
        let log_path = verify::write_artifact_async(
            &state.store.artifacts_dir(),
            task_id,
            &artifact_name,
            &ver.full_log,
        )
        .await;

        let handle =
            match mobile::run_if_needed(state, task, rt, &eff_cwd, attempt, &mut ver, handle).await
            {
                Ok(h) => h,
                Err(outcome) => return Ok(outcome),
            };

        let ver_rec = VerificationRecord {
            id: new_id("ver"),
            task_id: task_id.clone(),
            run_id: Some(run_id.clone()),
            attempt,
            status: ver.status.clone(),
            commands: if cmds.is_empty() {
                verify::detect_verify_commands_async(std::path::Path::new(&eff_cwd)).await
            } else {
                cmds.clone()
            },
            tree_hash: ver.tree_hash.clone(),
            baseline_tree_hash: base_tree.clone(),
            protected_violations: ver.protected_violations.clone(),
            log_digest: ver.log_digest.clone(),
            log_artifact_id: log_path.clone(),
            created_at: now_ms(),
        };
        state.store.save_verification(&ver_rec).await.ok();
        let run_status = match ver.status.as_str() {
            "passed" => "passed",
            "none_configured" => "unverified",
            _ => "failed",
        };
        state
            .store
            .finish_run(
                &run_id,
                run_status,
                Some(if ver.status == "passed" { 0 } else { 1 }),
                &ver.summary,
                &ver.tree_hash,
                &ver.signature_hash,
                Some(&ver.status),
                pump_res.cost_usd,
                pump_res.tokens,
            )
            .await
            .ok();

        if ver.status == "none_configured" {
            state
                .store
                .upsert_work_unit(
                    task_id,
                    &format!("wu_{}_2", short6(task_id)),
                    "独立验证与交付",
                    "pending",
                )
                .await
                .ok();
            let _ = state
                .store
                .create_gate(
                    Some(task_id.clone()),
                    "verify_required",
                    "缺少独立验收命令，暂不标记完成",
                    &format!(
                        "未检测到可运行的验收命令（仓库无 Cargo/Package.swift/go.mod/package.json/verify.sh，且未手动指定 verifyCommands）。Agent 自报完成不可直接采信。\n可在备注中按行填写验收命令后选择「补充命令后重验」，或审阅代码后显式选择「接受未验证交付」。\nAgent 说明：{}",
                        truncate_chars(&pump_res.last_text, 600)
                    ),
                    "high",
                    &json!({ "kind": "verify_required", "attempt": attempt }),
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
                    json!({ "attempt": attempt }),
                    Some(format!("verify-required:{}:a{}", task_id, attempt)),
                )
                .await
                .ok();
            state.hub.publish_push(
                "overview",
                json!({ "reason": "verify_required", "taskId": task_id }),
            );
            *rt.driver.lock().await = Some(handle);
            return Ok(VerifyStepOutcome::ExitLoop);
        }

        if ver.status == "passed" {
            state
                .store
                .upsert_hypothesis(
                    task_id,
                    &hyp_id,
                    &format!("第 {} 轮实现方案可满足目标并通过独立验收", attempt),
                    "supported",
                    &ver.summary,
                )
                .await
                .ok();
            state
                .store
                .upsert_work_unit(
                    task_id,
                    &format!("wu_{}_2", short6(task_id)),
                    "独立验证与交付",
                    "done",
                )
                .await
                .ok();
            state
                .store
                .transition_task_status_with_patch(
                    task_id,
                    TaskStatus::Done,
                    json!({ "activeRunId": Value::Null, "failureSig": "", "repeatFailCount": 0 }),
                    None,
                )
                .await
                .ok();
            state
                .store
                .append_task_done(
                    task_id,
                    Some(run_id.clone()),
                    workstation_protocol::TaskDonePayload::new(ver.summary.clone())
                        .with_tree_hash(ver.tree_hash.clone()),
                )
                .await
                .ok();
            state.hub.publish_push(
                "overview",
                json!({ "reason": workstation_protocol::event::TASK_DONE_KIND, "taskId": task_id }),
            );
            // Release pool / in-place writer leases; keep worktree dir for review.
            workspace::release_workspace(&state.store, ws_ref, task_id, true).await;
            *rt.workspace.lock() = None;
            *rt.driver.lock().await = Some(handle);
            return Ok(VerifyStepOutcome::ExitLoop);
        }

        // Failed verification -> rejected hypothesis + evidence ledger
        let fail_sig = if !ver.signature_hash.is_empty() {
            ver.signature_hash.clone()
        } else {
            sha256_hex(ver.summary.as_bytes())
        };
        if fail_sig == ctx.last_failed_sig && !fail_sig.is_empty() {
            ctx.repeat_fail += 1;
        } else {
            ctx.repeat_fail = 1;
            ctx.last_failed_sig = fail_sig.clone();
        }
        state
            .store
            .upsert_hypothesis(
                task_id,
                &hyp_id,
                &format!("第 {} 轮方案可达成目标", attempt),
                "rejected",
                &ver.summary,
            )
            .await
            .ok();

        let tree_same = !ctx.prev_failed_tree.is_empty() && ctx.prev_failed_tree == ver.tree_hash;
        ctx.prev_failed_tree = ver.tree_hash.clone();
        state
            .store
            .patch_task(
                task_id,
                json!({ "failureSig": fail_sig, "repeatFailCount": ctx.repeat_fail }),
            )
            .await
            .ok();
        state
            .store
            .add_decision(
                task_id,
                &format!("第 {} 轮验收未过，转向下一轮修复", attempt),
                &truncate_chars(&ver.summary, 800),
            )
            .await
            .ok();

        if supervisor_policy::is_stagnated(ctx.repeat_fail, tree_same) {
            state
                .store
                .transition_task_status_with_patch(
                    task_id,
                    TaskStatus::Stagnated,
                    json!({ "activeRunId": Value::Null }),
                    None,
                )
                .await
                .ok();
            let rej = state
                .store
                .list_hypotheses(task_id)
                .await
                .unwrap_or_default();
            let dead_list: Vec<String> = rej
                .iter()
                .filter(|h| h.status == "rejected")
                .take(5)
                .map(|h| h.evidence.clone())
                .collect();
            state
                .store
                .create_gate(
                    Some(task_id.clone()),
                    "stagnation",
                    "自动修复陷入语义停滞",
                    &format!(
                        "连续多轮出现相同失败特征（{}），已暂停自动重试以免空耗 token。\n最近证伪原因：{}",
                        ctx.repeat_fail,
                        truncate_chars(&ver.summary, 600)
                    ),
                    "high",
                    &json!({ "kind": "stagnation", "failureSig": fail_sig, "attempts": attempt, "deadEnds": dead_list }),
                    vec![
                        GateChoice {
                            id: "retry_new_direction".into(),
                            label: "换方向继续自修复".into(),
                            rule_prefixes: Vec::new(),
                        },
                        GateChoice {
                            id: "abort".into(),
                            label: "终止任务".into(),
                            rule_prefixes: Vec::new(),
                        },
                    ],
                    Some("retry_new_direction".into()),
                    json!({}),
                    None,
                )
                .await
                .ok();
            state.hub.publish_push(
                "overview",
                json!({ "reason": "stagnation", "taskId": task_id }),
            );
            *rt.driver.lock().await = Some(handle);
            return Ok(VerifyStepOutcome::ExitLoop);
        }

        ctx.repair_evidence = Some(format!(
            "{}\n\n失败签名: {}\n日志摘要: {}",
            ver.summary,
            fail_sig,
            truncate_chars(
                ver.log_digest
                    .get("summary")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                1500
            )
        ));
        *rt.driver.lock().await = Some(handle);
        Ok(VerifyStepOutcome::ContinueRepair)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::DriverHandle;
    use crate::supervisor::engine::{PumpOutcome, PumpResult};
    use crate::supervisor::test_support::{create_test_task, make_test_state_with};
    use tokio::sync::mpsc;

    #[tokio::test]
    async fn execute_verify_step_opens_verify_required_gate_when_no_commands_configured() {
        let dir = tempfile::tempdir().unwrap();
        let ws_dir = dir.path().join("ws");
        std::fs::create_dir_all(&ws_dir).unwrap();

        let supervisor = Arc::new(Supervisor::new(dir.path().to_path_buf(), None));
        let state = make_test_state_with(dir.path(), supervisor.clone()).await;
        let task = create_test_task(&state, "task", &ws_dir, "omp-rpc").await;
        state
            .store
            .transition_task_status(&task.id, TaskStatus::Running, None)
            .await
            .unwrap();
        let rt = supervisor.get_or_create_rt(&task.id).await;
        let ws = PreparedWorkspace {
            workspace_mode: "in_place".into(),
            effective_cwd: ws_dir.to_string_lossy().into_owned(),
            pool_slot_id: None,
            worktree_repo_root: None,
            worktree_path: None,
            writer_scope: "in_place".into(),
            lease_holder: task.id.clone(),
            family_shared: false,
        };
        let (cmd_tx, _cmd_rx) = mpsc::unbounded_channel();
        let (_ev_tx, ev_rx) = mpsc::unbounded_channel();
        let handle = DriverHandle {
            tx: cmd_tx,
            events: ev_rx,
            pgid: 0,
            thread_id: "t1".into(),
            driver_kind: "omp-rpc".into(),
            closing: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        let mut ctx = TurnContext::from_task(&task, None, Vec::new());
        let turn = CompletedTurn {
            run_id: "run_test".into(),
            attempt: 1,
            eff_cwd: ws.effective_cwd.clone(),
            base_tree: String::new(),
            prot_snap: verify::snapshot_protected_async(&ws_dir, &[]).await,
            handle,
            pump_res: PumpResult {
                outcome: PumpOutcome::Settled {
                    status: "completed".into(),
                    error: None,
                },
                last_text: "implemented".into(),
                tokens: 0,
                input_tokens: 0,
                output_tokens: 0,
                reasoning_tokens: 0,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                cost_usd: 0.0,
                cost_known: false,
                context_used: None,
                context_size: None,
            },
        };

        let outcome = supervisor
            .execute_verify_step(&state, &task, &rt, &ws, &mut ctx, turn)
            .await
            .unwrap();
        assert!(matches!(outcome, VerifyStepOutcome::ExitLoop));
        let updated = state.store.get_task(&task.id).await.unwrap().unwrap();
        assert_eq!(updated.status, "waiting_gate");
        let gates = state
            .store
            .list_gates(Some("open".into()), Some(task.id.clone()), 10)
            .await
            .unwrap();
        assert!(gates.iter().any(|g| g.kind == "verify_required"));
    }
}
