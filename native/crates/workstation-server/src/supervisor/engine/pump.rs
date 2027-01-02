use super::{PumpOutcome, PumpResult};
use crate::AppState;
use crate::drivers::{AgentEvent, DriverHandle};
use crate::supervisor::helpers::{char_prefix_bytes, short6, truncate_json};
use crate::supervisor::{Supervisor, TaskRuntime};
use crate::tail_buffer::TailBuffer;
use crate::types::*;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;

impl Supervisor {
    pub(super) async fn pump_turn(
        &self,
        state: &Arc<AppState>,
        task_id: &str,
        _run_id: &str,
        handle: &mut DriverHandle,
        rt: &Arc<TaskRuntime>,
    ) -> PumpResult {
        let mut out = PumpResult {
            outcome: PumpOutcome::Settled {
                status: "completed".into(),
                error: None,
            },
            last_text: String::new(),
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
        };
        let prior_spent_usd = state
            .store
            .get_task(task_id)
            .await
            .ok()
            .flatten()
            .map(|t| t.spent_usd)
            .unwrap_or(0.0);
        let prior_total_tokens = state.store.task_total_tokens(task_id).await;
        let mut fallback_msg_tokens: i64 = 0;
        let mut fallback_msg_cost: f64 = 0.0;
        let mut saw_usage_event = false;
        let mut text_tail = TailBuffer::new(32 * 1024);
        let responder = handle.ui_responder();
        let turn_deadline_ms = self.clock.monotonic_ms().saturating_add(30 * 60 * 1000);
        let mut interrupt_sent_at_ms: Option<u64> = None;

        // Active Gate-blocking dialog runs as a cancellable future so `pump_turn` stays responsive to:
        // omp `method:"cancel"`, stream events, driver exit, user cancel/interrupt and turn timeout.
        type DialogFut<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>>;
        let mut dialog_fut: Option<DialogFut<'_>> = None;
        let mut pending_ui: std::collections::VecDeque<(String, String, Value)> =
            std::collections::VecDeque::new();

        let emit_stream_end = |reason: &str| {
            state.hub.publish_push(
                &format!("task_stream:{}", task_id),
                json!({ "kind": "stream_end", "reason": reason }),
            );
        };

        loop {
            if rt.flags.cancel_requested.load(Ordering::SeqCst) {
                self.cancel_task_open_gates(state, task_id).await;
                emit_stream_end("cancelled");
                out.outcome = PumpOutcome::Cancelled;
                break;
            }
            if rt.flags.interrupt_requested.load(Ordering::SeqCst)
                || rt.flags.pause_requested.load(Ordering::SeqCst)
            {
                let timeout_ms = if rt.flags.pause_requested.load(Ordering::SeqCst) {
                    3_000
                } else {
                    8_000
                };
                if interrupt_sent_at_ms.is_none() {
                    self.cancel_task_open_gates(state, task_id).await;
                    handle.interrupt().await.ok();
                    interrupt_sent_at_ms = Some(self.clock.monotonic_ms());
                } else if interrupt_sent_at_ms
                    .map(|t| self.clock.monotonic_ms().saturating_sub(t) >= timeout_ms)
                    .unwrap_or(false)
                {
                    rt.flags.interrupt_requested.store(false, Ordering::SeqCst);
                    emit_stream_end("interrupted");
                    out.outcome = PumpOutcome::Interrupted;
                    break;
                }
            }

            if self.clock.monotonic_ms() >= turn_deadline_ms {
                emit_stream_end("timeout");
                out.outcome = PumpOutcome::DriverDied {
                    reason: "turn timed out after 30 minutes".into(),
                };
                handle.interrupt().await.ok();
                break;
            }

            if dialog_fut.is_none()
                && let Some((id, method, params)) = pending_ui.pop_front()
            {
                let st_c = state.clone();
                let rt_c = rt.clone();
                let resp_c = responder.clone();
                let tid_c = task_id.to_string();
                dialog_fut = Some(Box::pin(async move {
                    self.handle_ui_request(&st_c, &tid_c, &resp_c, &rt_c, id, &method, params)
                        .await;
                }));
            }

            tokio::select! {
                _ = self.clock.sleep(std::time::Duration::from_millis(200)) => {}
                _ = async { if let Some(f) = dialog_fut.as_mut() { f.as_mut().await; } }, if dialog_fut.is_some() => {
                    drop(dialog_fut.take());
                }
                maybe_ev = handle.events.recv() => {
                    let Some(ev) = maybe_ev else {
                        drop(dialog_fut.take());
                        emit_stream_end("driver_closed");
                        out.outcome = PumpOutcome::DriverDied { reason: "driver event stream closed".into() };
                        break;
                    };
                    match ev {
                        AgentEvent::TextDelta(d) => {
                            text_tail.push_str(&d);
                            state.hub.publish_push(&format!("task_stream:{}", task_id), json!({ "kind": "text_delta", "text": d }));
                        }
                        AgentEvent::ThoughtDelta(d) => {
                            state.hub.publish_push(&format!("task_stream:{}", task_id), json!({ "kind": "thought_delta", "text": d }));
                        }
                        AgentEvent::AssistantMessage { text, tokens, cost_usd } => {
                            let tail = text_tail.as_tail();
                            if tail.is_empty() || tail.ends_with(&text) || text.len() > tail.len() / 2 {
                                let pfx = char_prefix_bytes(&text, 80);
                                if pfx.is_empty() || !tail.contains(pfx) {
                                    text_tail.push_str(&text);
                                }
                            }
                            fallback_msg_tokens = fallback_msg_tokens.saturating_add(tokens.max(0));
                            if cost_usd.is_finite() && cost_usd > 0.0 {
                                fallback_msg_cost += cost_usd;
                            }
                            state.store.record_agent_message(task_id, &text).await;
                            emit_stream_end("assistant_message");
                        }
                        AgentEvent::Usage {
                            input_tokens,
                            output_tokens,
                            reasoning_tokens,
                            cache_read_tokens,
                            cache_write_tokens,
                            total_tokens,
                            cost_usd,
                            cost_known,
                            context_used,
                            context_size,
                        } => {
                            saw_usage_event = true;
                            out.input_tokens = out.input_tokens.saturating_add(input_tokens.max(0));
                            out.output_tokens = out.output_tokens.saturating_add(output_tokens.max(0));
                            out.reasoning_tokens = out.reasoning_tokens.saturating_add(reasoning_tokens.max(0));
                            out.cache_read_tokens = out.cache_read_tokens.saturating_add(cache_read_tokens.max(0));
                            out.cache_write_tokens = out.cache_write_tokens.saturating_add(cache_write_tokens.max(0));
                            out.tokens = out.tokens.saturating_add(total_tokens.max(0));
                            if cost_known {
                                if let Some(c) = cost_usd.filter(|v| v.is_finite() && *v >= 0.0) {
                                    out.cost_usd += c;
                                }
                                out.cost_known = true;
                            }
                            if context_used.is_some() {
                                out.context_used = context_used;
                            }
                            if context_size.is_some() {
                                out.context_size = context_size;
                            }
                            let cum_cost_known = out.cost_known || prior_spent_usd > 0.0;
                            let cum_spent = prior_spent_usd + out.cost_usd;
                            let cum_tokens = prior_total_tokens.saturating_add(out.tokens);
                            state.hub.publish_push(
                                &format!("task_stream:{}", task_id),
                                json!({
                                    "kind": "usage_update",
                                    "tokens": out.tokens,
                                    "totalTokens": cum_tokens,
                                    "inputTokens": out.input_tokens,
                                    "outputTokens": out.output_tokens,
                                    "reasoningTokens": out.reasoning_tokens,
                                    "cacheReadTokens": out.cache_read_tokens,
                                    "cacheWriteTokens": out.cache_write_tokens,
                                    "costUsd": if out.cost_known { Value::from(out.cost_usd) } else { Value::Null },
                                    "spentUsd": if cum_cost_known { Value::from(cum_spent) } else { Value::Null },
                                    "costKnown": cum_cost_known,
                                    "contextUsed": out.context_used,
                                    "contextSize": out.context_size,
                                }),
                            );
                        }
                        AgentEvent::ToolStart { id, name, args } => {
                            let short_args = truncate_json(&args, 800);
                            state.store.record_tool_started(task_id, &id, &name, short_args).await;
                        }
                        AgentEvent::ToolEnd { id, name, is_error, preview } => {
                            state.store.record_tool_finished(task_id, &id, &name, is_error, &preview).await;
                        }
                        AgentEvent::PlanUpdated { items } => {
                            if let Some(arr) = items.as_array() {
                                for (i, it) in arr.iter().take(20).enumerate() {
                                    let title = it.get("title").or_else(|| it.get("content")).and_then(Value::as_str).unwrap_or("步骤");
                                    let st_raw = it.get("status").and_then(Value::as_str).unwrap_or("pending");
                                    let st = if st_raw.contains("completed") || st_raw == "done" { "done" } else if st_raw.contains("progress") || st_raw == "running" { "running" } else { "pending" };
                                    state.store.upsert_work_unit(task_id, &format!("wu_{}_{}", short6(task_id), i), title, st).await.ok();
                                }
                            }
                            state.hub.publish_push(&format!("task_stream:{}", task_id), json!({ "kind": "plan", "items": items }));
                        }
                        AgentEvent::UiRequest { id, method, params } => {
                            match method.as_str() {
                                // Fast / non-blocking UI notifications & auto-cancelled dialogs are handled inline (never wait on a Gate).
                                "cancel" | "notify" | "setStatus" | "setWidget" | "setTitle" | "set_editor_text" | "open_url" | "form" | "ask" => {
                                    self.handle_ui_request(state, task_id, &responder, rt, id, &method, params).await;
                                }
                                // Gate-blocking dialogs are queued into the async dialog future slot so pump_turn never blocks on them.
                                _ => {
                                    pending_ui.push_back((id, method, params));
                                }
                            }
                        }
                        AgentEvent::TurnSettled { status, error, .. } => {
                            drop(dialog_fut.take());
                            if rt.flags.interrupt_requested.load(Ordering::SeqCst)
                                || rt.flags.pause_requested.load(Ordering::SeqCst)
                            {
                                emit_stream_end("interrupted");
                                out.outcome = PumpOutcome::Interrupted;
                                break;
                            }
                            emit_stream_end("turn_settled");
                            out.outcome = PumpOutcome::Settled { status, error };
                            break;
                        }
                        AgentEvent::SystemNotice { kind, message, metadata } => {
                            state
                                .store
                                .record_system_notice(task_id, &kind, &message, metadata)
                                .await;
                        }
                        AgentEvent::Exited { code, stderr_tail } => {
                            drop(dialog_fut.take());
                            emit_stream_end("driver_exited");
                            out.outcome = PumpOutcome::DriverDied { reason: format!("exit code {}, stderr: {}", code, truncate_chars(&stderr_tail, 1000)) };
                            break;
                        }
                    }
                }
            }
        }
        if !saw_usage_event {
            out.tokens = fallback_msg_tokens;
            out.cost_usd = fallback_msg_cost;
            out.cost_known = fallback_msg_cost > 0.0;
        } else if out.tokens == 0 && fallback_msg_tokens > 0 {
            out.tokens = fallback_msg_tokens;
        }
        out.last_text = text_tail.into_tail_string();
        out
    }
}
