use super::PipeConnector;
use super::wire::{send_json, send_rpc_err, send_update};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

pub(super) fn acp_sid_clone(s: &str) -> String {
    s.to_string()
}

pub(super) async fn watch_prompt_stream<C: PipeConnector>(
    tid: String,
    acp_sid: String,
    req_id: Option<Value>,
    out: mpsc::UnboundedSender<String>,
    ready: tokio::sync::oneshot::Sender<()>,
    connector: Arc<C>,
) {
    let pipe = match connector.connect().await {
        Ok(p) => p,
        Err(_) => {
            let _ = ready.send(());
            if let Some(idv) = req_id {
                send_rpc_err(&out, idv, -32603, "watch socket unavailable");
            }
            return;
        }
    };
    let ch = format!("w_{}", uuid::Uuid::new_v4().simple());
    let ch_s = format!("s_{}", uuid::Uuid::new_v4().simple());
    pipe.subscribe_events(&ch, Some(&tid), 0).await.ok();
    let _ = pipe
        .request(
            "overview.subscribe",
            json!({ "channel": ch_s, "topic": format!("task_stream:{}", tid) }),
            5000,
        )
        .await
        .ok();

    // Drain initial catch-up pushes emitted during subscribe_events (seq baseline = max seq seen)
    let mut baseline_seq = 0i64;
    if let Ok(h) = pipe
        .request(
            "context.events",
            json!({ "taskId": tid, "limit": 500 }),
            10_000,
        )
        .await
        && let Some(arr) = h.get("events").and_then(Value::as_array)
    {
        for e in arr {
            if let Some(s) = e.get("seq").and_then(Value::as_i64)
                && s > baseline_seq
            {
                baseline_seq = s;
            }
        }
    }
    let _ = pipe
        .request("bridge.unsubscribe", json!({ "subscriptionId": ch }), 5000)
        .await
        .ok();
    // Small drain of already queued push notifications before clean re-subscribe
    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(20), pipe.next_push()).await
    {
    }
    pipe.subscribe_events(&ch, Some(&tid), baseline_seq)
        .await
        .ok();
    let _ = ready.send(());

    let deadline = tokio::time::Instant::now() + Duration::from_secs(30 * 60);
    let mut streamed_live = false;
    loop {
        let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remain.is_zero() {
            if let Some(idv) = req_id {
                send_json(
                    &out,
                    json!({ "jsonrpc": "2.0", "id": idv, "result": { "stopReason": "max_tokens" } }),
                );
            }
            return;
        }
        match tokio::time::timeout(Duration::from_secs(60), pipe.next_push()).await {
            Err(_) => continue,
            Ok(None) => break,
            Ok(Some(msg)) => {
                let channel = msg.get("channel").and_then(Value::as_str).unwrap_or("");
                let data = msg.get("data").cloned().unwrap_or(Value::Null);
                if channel == ch {
                    let seq = data.get("seq").and_then(Value::as_i64).unwrap_or(0);
                    if seq <= baseline_seq {
                        continue;
                    }
                    baseline_seq = seq;
                    let kind = data.get("type").and_then(Value::as_str).unwrap_or("");
                    match kind {
                        "agent_message" if !streamed_live => {
                            if let Some(t) = data
                                .get("payload")
                                .and_then(|p| p.get("text"))
                                .and_then(Value::as_str)
                            {
                                send_update(&out, &acp_sid, "agent_message_chunk", t);
                            }
                        }
                        "tool_started" => {
                            let tool = data.get("payload").cloned().unwrap_or(Value::Null);
                            send_json(
                                &out,
                                json!({ "jsonrpc": "2.0", "method": "session/update", "params": {
                                "sessionId": acp_sid, "update": {
                                    "sessionUpdate": "tool_call",
                                    "toolCallId": tool.get("id").cloned().unwrap_or(Value::Null),
                                    "title": tool.get("toolName").and_then(Value::as_str).unwrap_or("tool"),
                                    "kind": "other", "status": "in_progress"
                                }
                            } }),
                            );
                        }
                        "tool_finished" => {
                            let tool = data.get("payload").cloned().unwrap_or(Value::Null);
                            let failed = tool
                                .get("isError")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            send_json(
                                &out,
                                json!({ "jsonrpc": "2.0", "method": "session/update", "params": {
                                "sessionId": acp_sid, "update": {
                                    "sessionUpdate": "tool_call_update",
                                    "toolCallId": tool.get("id").cloned().unwrap_or(Value::Null),
                                    "status": if failed { "failed" } else { "completed" }
                                }
                            } }),
                            );
                        }
                        "turn_completed" => {
                            let status = data
                                .get("payload")
                                .and_then(|p| p.get("status"))
                                .and_then(Value::as_str)
                                .unwrap_or("completed");
                            let stop = if status == "cancelled" || status == "aborted" {
                                "cancelled"
                            } else {
                                "end_turn"
                            };
                            if let Some(idv) = req_id {
                                send_json(
                                    &out,
                                    json!({ "jsonrpc": "2.0", "id": idv, "result": { "stopReason": stop } }),
                                );
                            }
                            return;
                        }
                        "task_cancelled" => {
                            if let Some(idv) = req_id {
                                send_json(
                                    &out,
                                    json!({ "jsonrpc": "2.0", "id": idv, "result": { "stopReason": "cancelled" } }),
                                );
                            }
                            return;
                        }
                        _ => {}
                    }
                } else if channel == ch_s
                    && data.get("kind").and_then(Value::as_str) == Some("text_delta")
                    && let Some(txt) = data.get("text").and_then(Value::as_str)
                {
                    streamed_live = true;
                    send_update(&out, &acp_sid, "agent_message_chunk", txt);
                }
            }
        }
    }
    if let Some(idv) = req_id {
        send_json(
            &out,
            json!({ "jsonrpc": "2.0", "id": idv, "result": { "stopReason": "end_turn" } }),
        );
    }
}
