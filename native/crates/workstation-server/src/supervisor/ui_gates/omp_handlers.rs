mod input_select;
use super::wait_gate_choice;
use crate::AppState;
use crate::drivers::UiResponder;
use crate::supervisor::helpers::{
    command_sig, is_allow_choice, pick_omp_option, worst_policy_decision_with_rules,
};
use crate::supervisor::{Supervisor, TaskRuntime};
use crate::types::*;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::broadcast;
use workstation_application::policy;
use workstation_application::supervisor_policy;
use workstation_domain::TaskStatus;

pub(super) struct OmpDialogContext<'a> {
    pub(super) id: &'a str,
    pub(super) method: &'a str,
    pub(super) params: &'a Value,
    pub(super) title: &'a str,
    pub(super) summary: &'a str,
    pub(super) command: &'a str,
    pub(super) options: &'a [String],
    pub(super) timeout_ms: u64,
    pub(super) task: Option<&'a TaskRecord>,
    pub(super) cwd: &'a str,
    pub(super) prof: &'a str,
}

impl Supervisor {
    /// Handles fire-and-forget omp UI notifications. Returns `true` if `method` was handled.
    pub(super) async fn try_handle_omp_notification(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        method: &str,
        params: &Value,
    ) -> bool {
        match method {
            "notify" => {
                state.hub.publish_push(
                    &format!("task_stream:{}", task_id),
                    json!({
                        "kind": "notice",
                        "message": params.get("message").and_then(Value::as_str).unwrap_or(""),
                        "notifyType": params.get("notifyType").cloned().unwrap_or(Value::Null)
                    }),
                );
                true
            }
            "setStatus" => {
                state.hub.publish_push(
                    &format!("task_stream:{}", task_id),
                    json!({
                        "kind": "status",
                        "statusKey": params.get("statusKey").cloned().unwrap_or(Value::Null),
                        "statusText": params.get("statusText").cloned().unwrap_or(Value::Null)
                    }),
                );
                true
            }
            "setWidget" => {
                state.hub.publish_push(
                    &format!("task_stream:{}", task_id),
                    json!({
                        "kind": "widget",
                        "widgetKey": params.get("widgetKey").cloned().unwrap_or(Value::Null),
                        "widgetLines": params.get("widgetLines").cloned().unwrap_or(Value::Null),
                        "widgetPlacement": params.get("widgetPlacement").cloned().unwrap_or(Value::Null)
                    }),
                );
                true
            }
            "setTitle" => {
                if let Some(t) = params
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                {
                    let short_t = truncate_chars(t, 120);
                    state
                        .store
                        .patch_task(task_id, json!({ "title": short_t }))
                        .await
                        .ok();
                    state.hub.publish_push(
                        "overview",
                        json!({ "reason": "title_changed", "taskId": task_id }),
                    );
                }
                true
            }
            "set_editor_text" => {
                state.hub.publish_push(
                    &format!("task_stream:{}", task_id),
                    json!({
                        "kind": "editor_text",
                        "text": params.get("text").and_then(Value::as_str).unwrap_or("")
                    }),
                );
                true
            }
            "open_url" => {
                let url = params.get("url").and_then(Value::as_str).unwrap_or("");
                state
                    .store
                    .record_task_event(task_id, None, "agent_open_url", json!({
                            "url": truncate_chars(url, 500),
                            "instructions": truncate_chars(params.get("instructions").and_then(Value::as_str).unwrap_or(""), 300)
                        }),).await;
                state.hub.publish_push(
                    &format!("task_stream:{}", task_id),
                    json!({ "kind": "open_url", "url": url }),
                );
                true
            }
            "cancel" => {
                // omp timed out or aborted a dialog and removed pendingRequests[targetId]: close our matching Gate and do not reply.
                if let Some(target_id) = params.get("targetId").and_then(Value::as_str) {
                    let open = state
                        .store
                        .list_gates(Some("open".into()), Some(task_id.to_string()), 100)
                        .await
                        .unwrap_or_default();
                    for g in open {
                        let ctx = state.store.get_gate_context(&g.id).await;
                        if ctx.ui_request_id.as_deref() == Some(target_id)
                            && let Ok(Some(cancelled)) =
                                state.store.cancel_gate_from_driver(&g.id).await
                        {
                            self.notify_gate_resolved(cancelled);
                            state.hub.publish_push(
                                "overview",
                                json!({ "reason": "gate_cancelled", "gateId": g.id, "taskId": task_id }),
                            );
                        }
                    }
                }
                true
            }
            _ => false,
        }
    }

    pub(super) async fn handle_omp_permission(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        responder: &UiResponder,
        rt: &Arc<TaskRuntime>,
        gate_rx: &mut broadcast::Receiver<GateRecord>,
        dlg: &OmpDialogContext<'_>,
    ) {
        let ws_root = dlg
            .task
            .map(|t| {
                if !t.cwd.trim().is_empty() {
                    t.cwd.clone()
                } else {
                    t.effective_cwd.clone()
                }
            })
            .unwrap_or_else(|| dlg.cwd.to_string());
        let active_rules = state
            .store
            .list_active_policy_rules_for_workspace(&ws_root)
            .await;
        let (dec, best_cmd, matched_rule) = worst_policy_decision_with_rules(
            dlg.command,
            dlg.title,
            dlg.summary,
            dlg.cwd,
            dlg.prof,
            &active_rules,
        );
        if let Some(t) = dlg.task
            && supervisor_policy::is_plan_write_blocked(t.plan_mode, t.plan_phase.as_deref())
        {
            if policy::is_readonly_plan_shell_command(&best_cmd) {
                self.reply_omp_allow(responder, dlg.id, dlg.method, dlg.options);
                self.emit_task_event(
                    state,
                    task_id,
                    "policy_auto_allowed",
                    json!({ "title": dlg.title, "policy": "plan_mode_readonly" }),
                )
                .await;
                return;
            }
            self.emit_task_event(
                state,
                task_id,
                "plan_mode_command_blocked",
                json!({ "title": dlg.title, "command": best_cmd, "planPhase": t.plan_phase }),
            )
            .await;
            self.reply_omp_reject(responder, dlg.id, dlg.method, dlg.options);
            return;
        }
        let sig = command_sig(&best_cmd, dlg.title);
        let session_ok = dec.risk_class != "critical"
            && dec.risk_class != "high"
            && sig
                .as_ref()
                .is_some_and(|s| rt.allowed_signatures.lock().contains(s));
        if dec.allowed_without_gate || session_ok {
            self.reply_omp_allow(responder, dlg.id, dlg.method, dlg.options);
            let policy_reason = if matched_rule {
                "persistent_allowlist_rule"
            } else if session_ok {
                "session_allowed_signature"
            } else {
                dec.reason.as_str()
            };
            state
                .store
                .record_task_event(
                    task_id,
                    None,
                    "policy_auto_allowed",
                    json!({ "title": dlg.title, "policy": policy_reason }),
                )
                .await;
            return;
        }

        let is_high_or_critical = matches!(dec.risk_class.as_str(), "high" | "critical");
        let allow_workspace_prefixes: Vec<String> =
            if !is_high_or_critical && !best_cmd.trim().is_empty() {
                policy::extract_rule_specs_from_command(&best_cmd)
                    .into_iter()
                    .map(|(prog, toks)| policy::format_rule_prefix(&prog, &toks))
                    .collect()
            } else {
                Vec::new()
            };
        let g_choices = supervisor_policy::build_omp_permission_choices(
            dlg.method,
            &dec.risk_class,
            &allow_workspace_prefixes,
        );
        let mut gctx = dlg.params.clone();
        if let Some(m) = gctx.as_object_mut() {
            m.insert("uiRequestId".into(), json!(dlg.id));
            m.insert("command".into(), json!(best_cmd));
        }
        let action = json!({
            "kind": "shell_permission",
            "command": best_cmd,
            "title": dlg.title,
            "method": dlg.method,
            "riskClass": dec.risk_class
        });
        if let Ok((g, _)) = state
            .store
            .create_gate(
                Some(task_id.to_string()),
                "permission",
                dlg.title,
                &format!(
                    "风险等级 {} · {} · 动作指纹 {}",
                    dec.risk_class,
                    dec.reason,
                    &dec.action_digest[..14.min(dec.action_digest.len())]
                ),
                &dec.risk_class,
                &action,
                g_choices,
                Some("allow_once".into()),
                gctx,
                None,
            )
            .await
        {
            state.hub.publish_push(
                "overview",
                json!({ "reason": "gate_opened", "gateId": g.id }),
            );
            match wait_gate_choice(
                state,
                &g.id,
                gate_rx,
                rt,
                dlg.timeout_ms,
                self.clock.as_ref(),
            )
            .await
            {
                Some(res) => {
                    if res.status == "resolved" {
                        let chosen = res.choice.as_deref().unwrap_or("");
                        if is_allow_choice(chosen) {
                            if !is_high_or_critical {
                                if chosen == "allow_workspace" {
                                    for (prog, prefix_tokens) in
                                        policy::extract_rule_specs_from_command(&best_cmd)
                                    {
                                        let _ = state
                                            .store
                                            .add_policy_rule(
                                                "workspace",
                                                Some(&ws_root),
                                                &prog,
                                                prefix_tokens,
                                                "medium",
                                                "gate_allow_workspace",
                                            )
                                            .await;
                                    }
                                    if let Some(ref s) = sig {
                                        rt.allowed_signatures.lock().insert(s.clone());
                                    }
                                } else if chosen == "allow_session"
                                    && let Some(ref s) = sig
                                {
                                    rt.allowed_signatures.lock().insert(s.clone());
                                }
                            }
                            self.reply_omp_allow(responder, dlg.id, dlg.method, dlg.options);
                        } else {
                            self.reply_omp_reject(responder, dlg.id, dlg.method, dlg.options);
                        }
                        state
                            .store
                            .transition_task_status(task_id, TaskStatus::Running, None)
                            .await
                            .ok();
                    }
                    // status != resolved means omp itself cancelled/expired the dialog: pendingRequests already cleaned, do not reply.
                }
                None => {
                    let _ = state.store.cancel_gate_from_driver(&g.id).await;
                    responder.reply_ui(dlg.id, json!({ "cancelled": true, "timedOut": true }));
                }
            }
            return;
        }
        responder.reply_ui(dlg.id, json!({ "cancelled": true }));
    }

    fn reply_omp_allow(&self, responder: &UiResponder, id: &str, method: &str, options: &[String]) {
        if method == "confirm" {
            responder.reply_ui(id, json!({ "confirmed": true }));
        } else {
            responder.reply_ui(id, json!({ "value": pick_omp_option(options, true) }));
        }
    }

    fn reply_omp_reject(
        &self,
        responder: &UiResponder,
        id: &str,
        method: &str,
        options: &[String],
    ) {
        if method == "confirm" {
            responder.reply_ui(id, json!({ "confirmed": false }));
        } else {
            responder.reply_ui(id, json!({ "value": pick_omp_option(options, false) }));
        }
    }
}
