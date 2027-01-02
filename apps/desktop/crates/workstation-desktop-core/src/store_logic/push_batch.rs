use super::*;
use serde_json::Value;

fn extract_notification(reason: &str, data: &Value) -> Option<PushNotificationEvent> {
    if !matches!(
        reason,
        "gate_opened" | "task_done" | "stagnation" | "budget"
    ) {
        return None;
    }
    let payload = data.get("payload").unwrap_or(data);
    let gate_obj = payload.get("gate").or_else(|| data.get("gate"));

    let gate_id = [
        non_empty_str(data.get("gateId")),
        non_empty_str(payload.get("gateId")),
        non_empty_str(gate_obj.and_then(|g| g.get("id"))),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or("")
    .to_string();

    let task_id = [
        non_empty_str(data.get("taskId")),
        non_empty_str(payload.get("taskId")),
        non_empty_str(gate_obj.and_then(|g| g.get("taskId"))),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or("")
    .to_string();

    let detail_title = [
        non_empty_str(gate_obj.and_then(|g| g.get("title"))),
        non_empty_str(payload.get("title")),
        non_empty_str(data.get("title")),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or("");

    let detail_summary = [
        non_empty_str(gate_obj.and_then(|g| g.get("summary"))),
        non_empty_str(payload.get("summary")),
        non_empty_str(data.get("summary")),
    ]
    .into_iter()
    .find(|s| !s.is_empty())
    .unwrap_or("");

    let dedup_key = match reason {
        "gate_opened" => {
            if !gate_id.is_empty() {
                format!("gate_opened:{gate_id}")
            } else if !task_id.is_empty() {
                format!("gate_opened:task:{task_id}")
            } else {
                "gate_opened".to_string()
            }
        }
        "task_done" => {
            if !task_id.is_empty() {
                format!("task_done:{task_id}")
            } else {
                "task_done".to_string()
            }
        }
        "stagnation" => {
            if !gate_id.is_empty() {
                format!("stagnation:{gate_id}")
            } else if !task_id.is_empty() {
                format!("stagnation:{task_id}")
            } else {
                "stagnation".to_string()
            }
        }
        "budget" => {
            if !gate_id.is_empty() {
                format!("budget:{gate_id}")
            } else if !task_id.is_empty() {
                format!("budget:{task_id}")
            } else {
                "budget".to_string()
            }
        }
        _ => return None,
    };

    let (title, default_body, sound) = match reason {
        "gate_opened" => (
            "Workstation · 待审批门禁".to_string(),
            if !detail_title.is_empty() {
                detail_title.to_string()
            } else if !detail_summary.is_empty() {
                detail_summary.to_string()
            } else {
                "有新的审批门禁等待你裁决".to_string()
            },
            Some("Glass".to_string()),
        ),
        "task_done" => (
            "Workstation · 任务已完成".to_string(),
            if !detail_summary.is_empty() {
                detail_summary.to_string()
            } else if !detail_title.is_empty() {
                detail_title.to_string()
            } else {
                "任务已通过独立验收".to_string()
            },
            Some("Hero".to_string()),
        ),
        "stagnation" => (
            "Workstation · 自动修复停滞".to_string(),
            if !detail_summary.is_empty() {
                detail_summary.to_string()
            } else if !detail_title.is_empty() {
                detail_title.to_string()
            } else {
                "连续出现相同失败特征，已暂停等待人工介入".to_string()
            },
            Some("Basso".to_string()),
        ),
        "budget" => (
            "Workstation · 预算或轮次达上限".to_string(),
            if !detail_summary.is_empty() {
                detail_summary.to_string()
            } else if !detail_title.is_empty() {
                detail_title.to_string()
            } else {
                "任务已达自动修复轮次或预算上限，等待决策".to_string()
            },
            Some("Basso".to_string()),
        ),
        _ => return None,
    };

    Some(PushNotificationEvent {
        dedup_key,
        reason: reason.to_string(),
        gate_id,
        task_id,
        title,
        body: default_body,
        sound,
    })
}

pub fn reduce_push_batch(
    events: Vec<(String, Value)>,
    selected_id: &str,
    last_seen_seq: &mut i64,
) -> PushBatchOutcome {
    let mut out = PushBatchOutcome {
        any_events: !events.is_empty(),
        ..Default::default()
    };
    for (channel, data) in events {
        match channel.as_str() {
            "workstation_nsh_lifecycle" => {
                if let Some(ev) = parse_lifecycle_event(&data) {
                    match &ev {
                        ConnectionEvent::Connecting => {
                            out.conn_state = Some(crate::ConnectionState::Connecting);
                        }
                        ConnectionEvent::Connected { .. } => {
                            out.status_conn = Some(true);
                            out.conn_state = Some(crate::ConnectionState::Connected);
                            out.opened = true;
                            out.conn_error = Some(String::new());
                            out.dirty_overview = true;
                            out.dirty_mission = true;
                            out.dirty_timeline = true;
                        }
                        ConnectionEvent::Failed { error } => {
                            out.conn_state = Some(crate::ConnectionState::Disconnected);
                            out.conn_error = Some(error.clone());
                        }
                        ConnectionEvent::Disconnected { .. } => {
                            out.status_conn = Some(false);
                            out.conn_state = Some(crate::ConnectionState::Disconnected);
                        }
                    }
                    out.lifecycle_events.push(ev);
                }
            }
            "workstation_nsh_status" => {
                if let Some(conn) = data.get("connected").and_then(Value::as_bool) {
                    out.status_conn = Some(conn);
                    out.conn_state = Some(if conn {
                        crate::ConnectionState::Connected
                    } else {
                        crate::ConnectionState::Disconnected
                    });
                }
            }
            "workstation_nsh_error" => {
                if let Some(err) = data.get("error").and_then(Value::as_str) {
                    out.conn_error = Some(err.to_string());
                }
            }
            "workstation_nsh_open" => {
                out.opened = true;
                out.conn_state = Some(crate::ConnectionState::Connected);
                out.conn_error = Some(String::new());
                out.dirty_overview = true;
                out.dirty_mission = true;
                out.dirty_timeline = true;
            }
            "workstation_domain_events" => {
                if let Some(seq) = data.get("seq").and_then(Value::as_i64)
                    && seq > *last_seen_seq
                {
                    *last_seen_seq = seq;
                }
                let kind = data
                    .get("type")
                    .and_then(Value::as_str)
                    .or_else(|| data.get("kind").and_then(Value::as_str))
                    .unwrap_or("");
                let tid = non_empty_str(
                    data.get("taskId")
                        .or_else(|| data.get("payload").and_then(|p| p.get("taskId"))),
                );
                let is_selected = !selected_id.is_empty() && !tid.is_empty() && tid == selected_id;

                if is_resource_event(kind) {
                    out.dirty_resources = true;
                }
                if is_overview_domain_event(kind) {
                    out.dirty_overview = true;
                }
                if is_selected {
                    if !matches!(kind, "text_delta" | "thought_delta") {
                        out.dirty_timeline = true;
                    }
                    if !matches!(kind, "text_delta" | "thought_delta" | "tool_started") {
                        out.dirty_mission = true;
                    }
                    if matches!(
                        kind,
                        "agent_message"
                            | "task_done"
                            | "task_failed"
                            | "task_cancelled"
                            | "task_canceled"
                            | "workspace_failed"
                    ) {
                        out.text_delta.clear();
                        out.thought_delta.clear();
                        out.clear_stream = true;
                    }
                }
                if let Some(ev) = extract_notification(kind, &data) {
                    out.notifications.push(ev);
                }
            }
            "workstation_hub_push" => {
                if let Some(topic) = data.get("_topic").and_then(Value::as_str)
                    && let Some(tid) = topic.strip_prefix("task_stream:")
                {
                    if tid == selected_id && !selected_id.is_empty() {
                        match data.get("kind").and_then(Value::as_str) {
                            Some("text_delta") => {
                                if let Some(txt) = data.get("text").and_then(Value::as_str) {
                                    out.text_delta.push_str(txt);
                                }
                            }
                            Some("thought_delta") => {
                                if let Some(txt) = data.get("text").and_then(Value::as_str) {
                                    out.thought_delta.push_str(txt);
                                }
                            }
                            Some(
                                "stream_end" | "turn_end" | "turn_settled" | "turn_completed"
                                | "turn_error",
                            ) => {
                                out.text_delta.clear();
                                out.thought_delta.clear();
                                out.clear_stream = true;
                            }
                            Some("usage_update") => {
                                out.live_usage = Some(LiveUsageUpdate {
                                    total_tokens: data
                                        .get("totalTokens")
                                        .or_else(|| data.get("tokens"))
                                        .and_then(Value::as_i64),
                                    spent_usd: data
                                        .get("spentUsd")
                                        .or_else(|| data.get("costUsd"))
                                        .and_then(Value::as_f64),
                                    cost_known: data
                                        .get("costKnown")
                                        .and_then(Value::as_bool)
                                        .unwrap_or(false),
                                    context_used: data.get("contextUsed").and_then(Value::as_i64),
                                    context_size: data.get("contextSize").and_then(Value::as_i64),
                                });
                            }
                            _ => {}
                        }
                    }
                    continue;
                }
                let reason = data.get("reason").and_then(Value::as_str).unwrap_or("");
                if let Some(ev) = extract_notification(reason, &data) {
                    out.notifications.push(ev);
                }
                if is_resource_event(reason) {
                    out.dirty_resources = true;
                    if reason == "pool_exhausted" {
                        out.dirty_overview = true;
                    }
                } else {
                    out.dirty_overview = true;
                }
            }
            ch if ch.starts_with("workstation_stream:") => {
                let ch_tid = ch.trim_start_matches("workstation_stream:");
                if ch_tid == selected_id && !selected_id.is_empty() {
                    match data.get("kind").and_then(Value::as_str) {
                        Some("text_delta") => {
                            if let Some(txt) = data.get("text").and_then(Value::as_str) {
                                out.text_delta.push_str(txt);
                            }
                        }
                        Some("thought_delta") => {
                            if let Some(txt) = data.get("text").and_then(Value::as_str) {
                                out.thought_delta.push_str(txt);
                            }
                        }
                        Some(
                            "stream_end" | "turn_end" | "turn_settled" | "turn_completed"
                            | "turn_error",
                        ) => {
                            out.text_delta.clear();
                            out.thought_delta.clear();
                            out.clear_stream = true;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}
