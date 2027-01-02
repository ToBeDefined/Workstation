use super::wait_gate_choice;
use crate::AppState;
use crate::drivers::UiResponder;
use crate::supervisor::helpers::{build_choices_from_acp, command_sig, pick_acp_option};
use crate::supervisor::{Supervisor, TaskRuntime};
use crate::types::*;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::broadcast;
use workstation_application::policy;
use workstation_application::supervisor_policy;
use workstation_domain::TaskStatus;

impl Supervisor {
    pub(super) async fn handle_acp_fs_write(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        responder: &UiResponder,
        rt: &Arc<TaskRuntime>,
        gate_rx: &mut broadcast::Receiver<GateRecord>,
        params: &Value,
    ) {
        let raw_id = params.get("rawId").cloned().unwrap_or(Value::Null);
        let p = params.get("path").and_then(Value::as_str).unwrap_or("");
        let content = params.get("content").and_then(Value::as_str).unwrap_or("");
        let task_opt = state.store.get_task(task_id).await.ok().flatten();
        if let Some(t) = &task_opt
            && supervisor_policy::is_plan_write_blocked(t.plan_mode, t.plan_phase.as_deref())
        {
            self.emit_task_event(
                state,
                task_id,
                "plan_mode_write_blocked",
                json!({ "path": p, "planPhase": t.plan_phase }),
            )
            .await;
            responder.reply_acp_error(
                raw_id.clone(),
                -32001,
                "read-only plan mode: file writes are blocked until the plan is approved",
            );
            return;
        }
        let abs_p = if PathBuf::from(p).is_absolute() {
            PathBuf::from(p)
        } else {
            task_opt
                .as_ref()
                .map(|t| PathBuf::from(&t.effective_cwd).join(p))
                .unwrap_or_else(|| PathBuf::from(p))
        };
        let p_abs_str = abs_p.to_string_lossy().into_owned();
        enum AutoWriteOutcome {
            Written,
            WriteError(String),
            NeedsGate { is_prot_or_out: bool },
        }
        let auto_outcome = if let Some(task) = &task_opt {
            let eff_cwd = task.effective_cwd.clone();
            let protected_paths = task.protected_paths.clone();
            let p_abs_clone = p_abs_str.clone();
            let content_owned = content.to_string();
            tokio::task::spawn_blocking(move || {
                if let Ok(resolved) =
                    crate::drivers::resolve_write_path_in_workspace(&eff_cwd, &p_abs_clone)
                {
                    let base =
                        std::fs::canonicalize(&eff_cwd).unwrap_or_else(|_| PathBuf::from(&eff_cwd));
                    let rel_s = resolved
                        .strip_prefix(&base)
                        .unwrap_or(&resolved)
                        .to_string_lossy()
                        .replace('\\', "/");
                    let is_prot = protected_paths.iter().any(|rel| {
                        let r = rel.trim_start_matches("./").replace('\\', "/");
                        rel_s == r || rel_s.ends_with(&format!("/{}", r))
                    });
                    if !is_prot {
                        if let Some(parent) = resolved.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        return match std::fs::write(&resolved, &content_owned) {
                            Ok(()) => AutoWriteOutcome::Written,
                            Err(e) => AutoWriteOutcome::WriteError(e.to_string()),
                        };
                    }
                    AutoWriteOutcome::NeedsGate {
                        is_prot_or_out: false,
                    }
                } else {
                    AutoWriteOutcome::NeedsGate {
                        is_prot_or_out: true,
                    }
                }
            })
            .await
            .unwrap_or(AutoWriteOutcome::NeedsGate {
                is_prot_or_out: true,
            })
        } else {
            AutoWriteOutcome::NeedsGate {
                is_prot_or_out: true,
            }
        };
        let is_prot_or_out = match auto_outcome {
            AutoWriteOutcome::Written => {
                responder.reply_acp(raw_id.clone(), json!({}));
                return;
            }
            AutoWriteOutcome::WriteError(e) => {
                responder.reply_acp_error(raw_id.clone(), -32003, &format!("write failed: {}", e));
                return;
            }
            AutoWriteOutcome::NeedsGate { is_prot_or_out } => is_prot_or_out,
        };
        // Outside workspace / sensitive dir / protected verification file: require explicit human Gate approval.
        let summary_txt = if is_prot_or_out {
            format!(
                "目标位于工作区外或敏感目录：{}\n字节数：{}",
                p_abs_str,
                content.len()
            )
        } else {
            format!(
                "目标属于受保护文件（测试/验收脚本等）：{}\n字节数：{}",
                p_abs_str,
                content.len()
            )
        };
        let title_txt = if is_prot_or_out {
            "允许写入工作区外/敏感位置文件？"
        } else {
            "允许修改受保护文件？"
        };
        let (g, _) = match state
            .store
            .create_gate(
                Some(task_id.to_string()),
                "permission",
                title_txt,
                &summary_txt,
                "high",
                &json!({
                    "kind": "file_write",
                    "path": p_abs_str,
                    "bytes": content.len(),
                    "contentDigest": crate::types::action_digest(&json!(content))
                }),
                vec![
                    GateChoice {
                        id: "allow_once".into(),
                        label: "批准一次".into(),
                        rule_prefixes: Vec::new(),
                    },
                    GateChoice {
                        id: "reject_once".into(),
                        label: "拒绝".into(),
                        rule_prefixes: Vec::new(),
                    },
                ],
                Some("reject_once".into()),
                json!({ "path": p_abs_str, "content": content }),
                None,
            )
            .await
        {
            Ok(v) => v,
            Err(e) => {
                responder.reply_acp_error(
                    raw_id.clone(),
                    -32603,
                    &format!("cannot create approval gate: {}", e.message),
                );
                return;
            }
        };
        state.hub.publish_push(
            "overview",
            json!({ "reason": "gate_opened", "gateId": g.id }),
        );
        match wait_gate_choice(
            state,
            &g.id,
            gate_rx,
            rt,
            self.gate_timeout_ms,
            self.clock.as_ref(),
        )
        .await
        {
            Some(res)
                if matches!(
                    res.choice.as_deref(),
                    Some("allow_once") | Some("allow_session")
                ) =>
            {
                match tokio::fs::write(&abs_p, content).await {
                    Ok(()) => responder.reply_acp(raw_id.clone(), json!({})),
                    Err(e) => responder.reply_acp_error(
                        raw_id.clone(),
                        -32003,
                        &format!("write failed: {}", e),
                    ),
                }
            }
            Some(_) => responder.reply_acp_error(raw_id.clone(), -32001, "write denied by user"),
            None => responder.reply_acp_error(raw_id.clone(), -32004, "write approval timed out"),
        }
    }

    pub(super) async fn handle_acp_permission(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        responder: &UiResponder,
        rt: &Arc<TaskRuntime>,
        gate_rx: &mut broadcast::Receiver<GateRecord>,
        params: &Value,
    ) {
        let acp = params.get("acp").cloned().unwrap_or(Value::Null);
        let raw_id = params.get("rawId").cloned().unwrap_or(Value::Null);
        let tool = acp.get("toolCall").cloned().unwrap_or(Value::Null);
        let title = tool
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("工具执行请求");
        let command = tool
            .get("rawInput")
            .and_then(|r| r.get("command"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let task_rec = state.store.get_task(task_id).await.ok().flatten();
        let cwd = task_rec
            .as_ref()
            .map(|t| t.effective_cwd.clone())
            .unwrap_or_default();
        let ws_root = task_rec
            .as_ref()
            .map(|t| {
                if !t.cwd.trim().is_empty() {
                    t.cwd.clone()
                } else {
                    t.effective_cwd.clone()
                }
            })
            .unwrap_or_else(|| cwd.clone());
        let task_prof = task_rec
            .as_ref()
            .map(|t| t.autonomy_profile.clone())
            .unwrap_or_else(|| "A2".into());

        let options: Vec<Value> = acp
            .get("options")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let active_rules = state
            .store
            .list_active_policy_rules_for_workspace(&ws_root)
            .await;
        let eval_target = if command.is_empty() { title } else { command };
        if let Some(t) = &task_rec
            && supervisor_policy::is_plan_write_blocked(t.plan_mode, t.plan_phase.as_deref())
        {
            if policy::is_readonly_plan_shell_command(eval_target) {
                if let Some(opt_id) = pick_acp_option(&options, true) {
                    responder.reply_acp(
                        raw_id.clone(),
                        json!({ "outcome": { "outcome": "selected", "optionId": opt_id } }),
                    );
                    self.emit_task_event(
                        state,
                        task_id,
                        "policy_auto_allowed",
                        json!({ "title": title, "policy": "plan_mode_readonly" }),
                    )
                    .await;
                    return;
                }
            } else {
                self.emit_task_event(
                    state,
                    task_id,
                    "plan_mode_command_blocked",
                    json!({ "title": title, "command": eval_target, "planPhase": t.plan_phase }),
                )
                .await;
                if let Some(reject_id) = pick_acp_option(&options, false) {
                    responder.reply_acp(
                        raw_id.clone(),
                        json!({ "outcome": { "outcome": "selected", "optionId": reject_id } }),
                    );
                } else {
                    responder.reply_acp_error(
                        raw_id.clone(),
                        -32001,
                        "read-only plan mode: mutating shell commands are blocked until the plan is approved",
                    );
                }
                return;
            }
        }
        let (decide, _, matched_rule) =
            policy::evaluate_shell_with_rules(eval_target, &cwd, &task_prof, &active_rules);
        let sig = command_sig(command, title);

        let session_ok = decide.risk_class != "critical"
            && decide.risk_class != "high"
            && sig
                .as_ref()
                .is_some_and(|s| rt.allowed_signatures.lock().contains(s));
        if (decide.allowed_without_gate || session_ok)
            && let Some(opt_id) = pick_acp_option(&options, true)
        {
            responder.reply_acp(
                raw_id.clone(),
                json!({ "outcome": { "outcome": "selected", "optionId": opt_id } }),
            );
            let policy_reason = if matched_rule {
                "persistent_allowlist_rule"
            } else if session_ok {
                "session_allowed_signature"
            } else {
                decide.reason.as_str()
            };
            state
                .store
                .record_task_event(
                    task_id,
                    None,
                    "policy_auto_allowed",
                    json!({ "title": title, "policy": policy_reason }),
                )
                .await;
            return;
        }

        let (mut g_choices, mut choice_map) = build_choices_from_acp(&options);
        let allow_workspace_prefixes: Vec<String> = if decide.risk_class != "high"
            && decide.risk_class != "critical"
            && !command.is_empty()
        {
            policy::extract_rule_specs_from_command(command)
                .into_iter()
                .map(|(prog, toks)| policy::format_rule_prefix(&prog, &toks))
                .collect()
        } else {
            Vec::new()
        };
        if !allow_workspace_prefixes.is_empty()
            && let Some(allow_opt_id) = pick_acp_option(&options, true)
            && !g_choices.iter().any(|c| c.id == "allow_workspace")
        {
            let insert_pos = g_choices
                .iter()
                .position(|c| c.id.starts_with("reject"))
                .unwrap_or(g_choices.len());
            g_choices.insert(
                insert_pos,
                GateChoice::new("allow_workspace", "当前工作区始终允许")
                    .with_rule_prefixes(allow_workspace_prefixes),
            );
            if let Some(map) = choice_map.as_object_mut() {
                map.insert(
                    "allow_workspace".into(),
                    json!({ "optionId": allow_opt_id, "kind": "allow_workspace", "isAllow": true }),
                );
            }
        }
        let rec = g_choices
            .iter()
            .find(|c| {
                choice_map
                    .get(c.id.as_str())
                    .and_then(|v| v.get("isAllow"))
                    .and_then(Value::as_bool)
                    == Some(true)
            })
            .map(|c| c.id.clone());
        let action = json!({
            "kind": "acp_permission",
            "toolCallId": tool.get("toolCallId"),
            "command": command,
            "title": title,
            "riskClass": decide.risk_class
        });
        if let Ok((g, _)) = state
            .store
            .create_gate(
                Some(task_id.to_string()),
                "permission",
                title,
                &format!(
                    "风险等级 {} · {} · digest {}",
                    decide.risk_class,
                    decide.reason,
                    decide
                        .action_digest
                        .get(..14)
                        .unwrap_or(&decide.action_digest)
                ),
                &decide.risk_class,
                &action,
                g_choices,
                rec,
                json!({ "acpOptions": options, "choiceMap": choice_map }),
                None,
            )
            .await
        {
            state.hub.publish_push(
                "overview",
                json!({ "reason": "gate_opened", "gateId": g.id }),
            );
            if let Some(res) = wait_gate_choice(
                state,
                &g.id,
                gate_rx,
                rt,
                self.gate_timeout_ms,
                self.clock.as_ref(),
            )
            .await
            {
                let ctx = state.store.get_gate_context(&g.id).await;
                let choice_id = res.choice.as_deref().unwrap_or("");
                if let Some(ent) = ctx.choices.get(choice_id) {
                    let is_allow = ent.is_allow;
                    let kind_l = ent.kind.to_lowercase();
                    if is_allow && decide.risk_class != "high" && decide.risk_class != "critical" {
                        if choice_id == "allow_workspace" {
                            for (prog, prefix_tokens) in
                                policy::extract_rule_specs_from_command(command)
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
                        } else if (choice_id == "allow_session"
                            || kind_l.contains("always")
                            || kind_l.contains("session"))
                            && let Some(ref s) = sig
                        {
                            rt.allowed_signatures.lock().insert(s.clone());
                        }
                    }
                    if let Some(opt) = ent.option_id.as_deref() {
                        responder.reply_acp(
                            raw_id.clone(),
                            json!({ "outcome": { "outcome": "selected", "optionId": opt } }),
                        );
                    } else {
                        responder.reply_acp(
                            raw_id.clone(),
                            json!({ "outcome": { "outcome": "cancelled" } }),
                        );
                    }
                } else {
                    responder.reply_acp(
                        raw_id.clone(),
                        json!({ "outcome": { "outcome": "cancelled" } }),
                    );
                }
                state
                    .store
                    .transition_task_status(task_id, TaskStatus::Running, None)
                    .await
                    .ok();
                return;
            }
        }
        responder.reply_acp(
            raw_id.clone(),
            json!({ "outcome": { "outcome": "cancelled" } }),
        );
    }
}
