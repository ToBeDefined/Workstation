use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionEvent {
    Connecting,
    Connected { scopes: Vec<String> },
    Failed { error: String },
    Disconnected { reason: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushNotificationEvent {
    pub dedup_key: String,
    pub reason: String,
    pub gate_id: String,
    pub task_id: String,
    pub title: String,
    pub body: String,
    pub sound: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveUsageUpdate {
    pub total_tokens: Option<i64>,
    pub spent_usd: Option<f64>,
    pub cost_known: bool,
    pub context_used: Option<i64>,
    pub context_size: Option<i64>,
}

pub const STREAM_THOUGHT_MAX_BYTES: usize = 32 * 1024;

/// Appends `delta` to `buf` while keeping the total byte length bounded to `max_bytes`
/// (retaining the latest UTF-8-aligned suffix when truncated).
pub fn append_bounded_thought(buf: &mut String, delta: &str, max_bytes: usize) {
    if delta.is_empty() || max_bytes == 0 {
        if max_bytes == 0 {
            buf.clear();
        }
        return;
    }
    buf.push_str(delta);
    if buf.len() > max_bytes {
        let mut cut = buf.len() - max_bytes;
        while cut < buf.len() && !buf.is_char_boundary(cut) {
            cut += 1;
        }
        buf.drain(..cut);
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct PushBatchOutcome {
    pub text_delta: String,
    pub thought_delta: String,
    pub clear_stream: bool,
    pub live_usage: Option<LiveUsageUpdate>,
    pub dirty_overview: bool,
    pub dirty_mission: bool,
    pub dirty_timeline: bool,
    pub dirty_resources: bool,
    pub status_conn: Option<bool>,
    pub conn_state: Option<crate::ConnectionState>,
    pub conn_error: Option<String>,
    pub opened: bool,
    pub lifecycle_events: Vec<ConnectionEvent>,
    pub any_events: bool,
    pub notifications: Vec<PushNotificationEvent>,
}

pub(in crate::store_logic) fn is_resource_event(kind: &str) -> bool {
    matches!(
        kind,
        "pool_changed"
            | "pool_exhausted"
            | "device_busy"
            | "device_released"
            | "pool_imported"
            | "mobile_device_changed"
    )
}

pub(in crate::store_logic) fn is_overview_domain_event(kind: &str) -> bool {
    matches!(
        kind,
        "" | "task_created"
            | "task_started"
            | "task_status_changed"
            | "task_done"
            | "task_failed"
            | "task_cancelled"
            | "task_canceled"
            | "task_paused"
            | "task_resumed"
            | "task_updated"
            | "task_title_changed"
            | "title_changed"
            | "gate_opened"
            | "gate_resolved"
            | "budget"
            | "budget_updated"
            | "budget_exceeded"
            | "stagnation"
            | "stagnation_detected"
            | "workspace_failed"
            | "workspace_rewound"
            | "task_forked"
            | "verification_completed"
            | "agent_message"
            | "workflow_updated"
            | "workflow_node_done"
            | "workflow_node_failed"
            | "workflow_approval_requested"
            | "workflow_gate_consumed"
            | "infra_paused"
    )
}

pub(in crate::store_logic) fn parse_lifecycle_event(data: &Value) -> Option<ConnectionEvent> {
    let kind = data.get("kind").and_then(Value::as_str)?;
    match kind {
        "connecting" => Some(ConnectionEvent::Connecting),
        "connected" => {
            let scopes = data
                .get("scopes")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            Some(ConnectionEvent::Connected { scopes })
        }
        "failed" => {
            let error = data
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            Some(ConnectionEvent::Failed { error })
        }
        "disconnected" => {
            let reason = data
                .get("reason")
                .and_then(Value::as_str)
                .map(str::to_string);
            Some(ConnectionEvent::Disconnected { reason })
        }
        _ => None,
    }
}

pub(in crate::store_logic) fn non_empty_str(val: Option<&Value>) -> &str {
    val.and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("")
}
