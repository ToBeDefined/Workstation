mod builder;
#[cfg(test)]
mod tests;

use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

pub use builder::{
    append_timeline_events, append_timeline_events_arc, build_timeline,
    build_timeline_arc_with_open_tools, build_timeline_with_open_tools,
};

#[derive(Debug, Default, Clone)]
pub struct TimelineRawStore {
    sequenced: BTreeMap<i64, Value>,
    unsequenced: Vec<Value>,
}

impl TimelineRawStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.sequenced.clear();
        self.unsequenced.clear();
    }

    pub fn len(&self) -> usize {
        self.sequenced.len() + self.unsequenced.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sequenced.is_empty() && self.unsequenced.is_empty()
    }

    pub fn insert_batch<I>(&mut self, incoming: I)
    where
        I: IntoIterator<Item = Value>,
    {
        for ev in incoming {
            let seq = ev.get("seq").and_then(Value::as_i64).unwrap_or(0);
            if seq > 0 {
                self.sequenced.insert(seq, ev);
            } else {
                self.unsequenced.push(ev);
            }
        }
    }

    pub fn min_seq(&self) -> Option<i64> {
        self.sequenced.keys().next().copied()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Value> {
        self.sequenced.values().chain(self.unsequenced.iter())
    }
}

pub fn truncate_chars(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let mut out: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        out.push('…');
    }
    out
}

fn value_text(v: &Value, max: usize) -> String {
    if let Some(s) = v.as_str() {
        let t = s.trim();
        return truncate_chars(t, max);
    }
    if v.is_null() {
        return String::new();
    }
    truncate_chars(&serde_json::to_string(v).unwrap_or_default(), max)
}

pub fn summarize_args(v: &Value, max: usize) -> String {
    if let Some(m) = v.as_object() {
        for k in [
            "command",
            "path",
            "file_path",
            "filePath",
            "pattern",
            "query",
            "url",
        ] {
            if let Some(s) = m.get(k).and_then(Value::as_str)
                && !s.trim().is_empty()
            {
                return truncate_chars(s.trim(), max);
            }
        }
    }
    value_text(v, max)
}

pub fn merge_timeline_events(existing: &mut Vec<Value>, incoming: Vec<Value>) {
    if incoming.is_empty() {
        return;
    }
    let mut by_seq: HashMap<i64, Value> = HashMap::new();
    let mut unsequenced: Vec<Value> = Vec::new();
    for ev in existing.drain(..).chain(incoming) {
        let seq = ev.get("seq").and_then(Value::as_i64).unwrap_or(0);
        if seq > 0 {
            by_seq.insert(seq, ev);
        } else {
            unsequenced.push(ev);
        }
    }
    let mut sequenced: Vec<(i64, Value)> = by_seq.into_iter().collect();
    sequenced.sort_by_key(|(seq, _)| *seq);
    existing.extend(sequenced.into_iter().map(|(_, ev)| ev));
    existing.extend(unsequenced);
}

pub fn min_event_seq(events: &[Value]) -> Option<i64> {
    events
        .iter()
        .filter_map(|ev| ev.get("seq").and_then(Value::as_i64))
        .filter(|&seq| seq > 0)
        .min()
}

pub fn check_newer_stream_terminal_event(events: &[Value], prev_latest_seq: i64) -> (bool, i64) {
    let mut max_seq = prev_latest_seq;
    let mut should_clear = false;
    for ev in events {
        let seq = ev.get("seq").and_then(Value::as_i64).unwrap_or(0);
        if seq > max_seq {
            max_seq = seq;
        }
        if seq > prev_latest_seq {
            let kind = ev
                .get("type")
                .or_else(|| ev.get("kind"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if matches!(
                kind,
                "agent_message"
                    | "task_done"
                    | "task_failed"
                    | "task_cancelled"
                    | "task_canceled"
                    | "workspace_failed"
            ) {
                should_clear = true;
            }
        }
    }
    (should_clear, max_seq)
}

pub fn split_verify_commands(text: &str) -> Vec<String> {
    text.split(['\n', ';', '\r'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn split_protected_paths(text: &str) -> Vec<String> {
    text.split([',', ';', '\n', '\r'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn build_mobile_steps_from_text(assert_text: &str, steps_text: &str) -> Vec<Value> {
    let mut steps = Vec::new();
    for raw in steps_text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('{')
            && let Ok(v) = serde_json::from_str::<Value>(line)
        {
            steps.push(v);
            continue;
        }
        if let Some((verb, arg)) = line.split_once(':') {
            let verb = verb.trim();
            let arg = arg.trim();
            match verb {
                "assert_text" | "断言" | "断言文本" => {
                    steps.push(json!({"action": "assert_text", "text": arg, "timeoutMs": 8000}))
                }
                "assert_not_text" => steps.push(json!({"action": "assert_not_text", "text": arg})),
                "tap_text" | "点击" | "点按" => {
                    steps.push(json!({"action": "tap_text", "text": arg}))
                }
                "type_text" | "输入" => steps.push(json!({"action": "type_text", "text": arg})),
                "screenshot" | "截图" => {
                    steps.push(json!({"action": "screenshot", "label": arg}))
                }
                "wait" | "等待" => steps.push(json!({"action": "wait", "ms": 1000})),
                "launch" | "启动" => steps.push(json!({"action": "wait", "ms": 1200})),
                _ => {}
            }
        }
    }
    let at = assert_text.trim();
    if !at.is_empty() {
        steps.push(json!({"action": "assert_text", "text": at, "timeoutMs": 10000}));
        steps.push(json!({"action": "screenshot", "label": "verified_screen"}));
    }
    if steps.is_empty() {
        steps.push(json!({"action": "screenshot", "label": "screen"}));
    }
    steps
}

pub fn format_time_hms(ms: i64) -> String {
    if ms <= 0 {
        return "--:--:--".to_string();
    }
    let secs = ms / 1000;
    let s = secs % 60;
    let m = (secs / 60) % 60;
    let h = (secs / 3600) % 24;
    format!("{h:02}:{m:02}:{s:02}")
}

pub fn driver_label(driver: &str) -> String {
    if let Some(cmd) = driver.strip_prefix("acp:") {
        format!("ACP · {cmd}")
    } else {
        match driver {
            "omp-rpc" => "omp-rpc".to_string(),
            "acp" => "ACP".to_string(),
            "" => "默认 Harness".to_string(),
            other => other.to_string(),
        }
    }
}
