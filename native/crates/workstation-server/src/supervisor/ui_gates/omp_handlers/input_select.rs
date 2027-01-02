use super::super::wait_gate_choice;
use super::OmpDialogContext;
use crate::AppState;
use crate::drivers::UiResponder;
use crate::supervisor::{Supervisor, TaskRuntime};
use crate::types::*;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio::sync::broadcast;
use workstation_domain::TaskStatus;

impl Supervisor {
    pub(in crate::supervisor::ui_gates) async fn handle_omp_input_editor(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        responder: &UiResponder,
        rt: &Arc<TaskRuntime>,
        gate_rx: &mut broadcast::Receiver<GateRecord>,
        dlg: &OmpDialogContext<'_>,
    ) {
        let prefill = dlg
            .params
            .get("prefill")
            .and_then(Value::as_str)
            .unwrap_or("");
        let is_secret = dlg
            .params
            .get("secret")
            .or_else(|| dlg.params.get("isSecret"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let is_multiline = !is_secret
            && dlg
                .params
                .get("multiline")
                .and_then(Value::as_bool)
                .unwrap_or(dlg.method == "editor");
        let sum = if is_secret {
            format!("敏感输入请求（内容不回显在摘要）: {}", dlg.title)
        } else if !prefill.is_empty() {
            format!(
                "{}\n预填内容：{}\n（备注/输入框填写自定义内容后选「提交输入」，直接选提交则采用预填内容）",
                dlg.title,
                truncate_chars(prefill, 600)
            )
        } else {
            format!("{}\n（在备注/输入框填写文本并选择「提交输入」）", dlg.title)
        };
        let mut gctx = dlg.params.clone();
        if let Some(m) = gctx.as_object_mut() {
            m.insert("uiRequestId".into(), json!(dlg.id));
            m.insert("method".into(), json!(dlg.method));
            m.insert("isSecret".into(), json!(is_secret));
            m.insert("multiline".into(), json!(is_multiline));
            if is_secret {
                m.remove("prefill");
            }
            m.insert(
                "inputHint".into(),
                json!("在 gate.resolve 的 note 或 inputText 字段传入文本内容"),
            );
        }
        let choices = vec![
            GateChoice {
                id: "submit".into(),
                label: "提交输入".into(),
                rule_prefixes: Vec::new(),
            },
            GateChoice {
                id: "cancel".into(),
                label: "取消".into(),
                rule_prefixes: Vec::new(),
            },
        ];
        if let Ok((g, _)) = state
            .store
            .create_gate(
                Some(task_id.to_string()),
                "input_request",
                dlg.title,
                &sum,
                "medium",
                &json!({ "kind": "input_request", "method": dlg.method, "title": dlg.title }),
                choices,
                Some("submit".into()),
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
                Some(res) if res.status == "resolved" => {
                    let c = res.choice.as_deref().unwrap_or("cancel");
                    if c == "submit" || c == "allow_once" || c == "confirm" {
                        let note = if is_secret {
                            self.take_ephemeral_secret_input(&g.id).unwrap_or_default()
                        } else {
                            state.store.get_gate_note(&g.id).await.unwrap_or_default()
                        };
                        let val = if note.is_empty() && !is_secret {
                            prefill.to_string()
                        } else {
                            note
                        };
                        responder.reply_ui(dlg.id, json!({ "value": val }));
                    } else {
                        if is_secret {
                            let _ = self.take_ephemeral_secret_input(&g.id);
                        }
                        responder.reply_ui(dlg.id, json!({ "cancelled": true }));
                    }
                    if !rt.flags.cancel_requested.load(Ordering::SeqCst) {
                        state
                            .store
                            .transition_task_status(task_id, TaskStatus::Running, None)
                            .await
                            .ok();
                    }
                }
                Some(_) => {
                    if is_secret {
                        let _ = self.take_ephemeral_secret_input(&g.id);
                    }
                } // driver cancelled
                None => {
                    if is_secret {
                        let _ = self.take_ephemeral_secret_input(&g.id);
                    }
                    let _ = state.store.cancel_gate_from_driver(&g.id).await;
                    responder.reply_ui(dlg.id, json!({ "cancelled": true, "timedOut": true }));
                }
            }
            return;
        }
        responder.reply_ui(dlg.id, json!({ "cancelled": true }));
    }

    pub(in crate::supervisor::ui_gates) async fn handle_omp_select(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        responder: &UiResponder,
        rt: &Arc<TaskRuntime>,
        gate_rx: &mut broadcast::Receiver<GateRecord>,
        dlg: &OmpDialogContext<'_>,
    ) -> bool {
        let usable: Vec<String> = dlg
            .options
            .iter()
            .filter(|o| o.chars().count() <= 200)
            .take(50)
            .cloned()
            .collect();
        if usable.is_empty() {
            responder.reply_ui(dlg.id, json!({ "cancelled": true }));
            return true;
        }
        let init_idx = dlg
            .params
            .get("initialIndex")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let rec = usable.get(init_idx).or_else(|| usable.first()).cloned();
        let mut gctx = dlg.params.clone();
        if let Some(m) = gctx.as_object_mut() {
            m.insert("uiRequestId".into(), json!(dlg.id));
        }
        let choices: Vec<GateChoice> = usable
            .iter()
            .map(|o| GateChoice {
                id: o.clone(),
                label: o.clone(),
                rule_prefixes: Vec::new(),
            })
            .collect();
        if let Ok((g, _)) = state
            .store
            .create_gate(
                Some(task_id.to_string()),
                "select_request",
                dlg.title,
                &truncate_chars(dlg.summary, 600),
                "medium",
                &json!({ "kind": "select_request", "method": dlg.method, "title": dlg.title }),
                choices,
                rec,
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
                Some(res) if res.status == "resolved" => {
                    if let Some(c) = res.choice.filter(|c| usable.iter().any(|u| u == c)) {
                        responder.reply_ui(dlg.id, json!({ "value": c }));
                    } else {
                        responder.reply_ui(dlg.id, json!({ "cancelled": true }));
                    }
                    if !rt.flags.cancel_requested.load(Ordering::SeqCst) {
                        state
                            .store
                            .transition_task_status(task_id, TaskStatus::Running, None)
                            .await
                            .ok();
                    }
                }
                Some(_) => {}
                None => {
                    let _ = state.store.cancel_gate_from_driver(&g.id).await;
                    responder.reply_ui(dlg.id, json!({ "cancelled": true, "timedOut": true }));
                }
            }
            return true;
        }
        false
    }
}
