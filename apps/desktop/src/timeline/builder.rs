use super::{summarize_args, value_text};
use crate::types::TimelineItem;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::Arc;

trait TimelineSink {
    fn len(&self) -> usize;
    fn push_item(&mut self, item: TimelineItem);
    fn mutate_item(&mut self, idx: usize, f: impl FnOnce(&mut TimelineItem));
    fn drain_prefix(&mut self, count: usize);
}

impl TimelineSink for Vec<TimelineItem> {
    fn len(&self) -> usize {
        self.len()
    }

    fn push_item(&mut self, item: TimelineItem) {
        self.push(item);
    }

    fn mutate_item(&mut self, idx: usize, f: impl FnOnce(&mut TimelineItem)) {
        if let Some(item) = self.get_mut(idx) {
            f(item);
        }
    }

    fn drain_prefix(&mut self, count: usize) {
        self.drain(0..count);
    }
}

impl TimelineSink for Vec<Arc<TimelineItem>> {
    fn len(&self) -> usize {
        self.len()
    }

    fn push_item(&mut self, item: TimelineItem) {
        self.push(Arc::new(item));
    }

    fn mutate_item(&mut self, idx: usize, f: impl FnOnce(&mut TimelineItem)) {
        if let Some(item_arc) = self.get_mut(idx) {
            f(Arc::make_mut(item_arc));
        }
    }

    fn drain_prefix(&mut self, count: usize) {
        self.drain(0..count);
    }
}

const TOOL_OUTPUT_MAX_CHARS: usize = 4000;

fn first_non_empty(vals: &[&str]) -> String {
    for v in vals {
        if !v.trim().is_empty() {
            return (*v).to_string();
        }
    }
    String::new()
}

pub fn build_timeline(events: &[Value]) -> Vec<TimelineItem> {
    build_timeline_with_open_tools(events).0
}

pub fn build_timeline_with_open_tools(
    events: &[Value],
) -> (Vec<TimelineItem>, HashMap<String, usize>) {
    let mut items: Vec<TimelineItem> = Vec::new();
    let mut tool_pos: HashMap<String, usize> = HashMap::new();
    append_timeline_events(&mut items, &mut tool_pos, events, None);
    (items, tool_pos)
}

pub fn build_timeline_arc_with_open_tools<'a, I>(
    events: I,
) -> (Vec<Arc<TimelineItem>>, HashMap<String, usize>, i64)
where
    I: IntoIterator<Item = &'a Value>,
{
    let mut items: Vec<Arc<TimelineItem>> = Vec::new();
    let mut tool_pos: HashMap<String, usize> = HashMap::new();
    let mut fallback_seq: i64 = 0;
    append_timeline_events_arc(&mut items, &mut tool_pos, &mut fallback_seq, events, None);
    (items, tool_pos, fallback_seq)
}

pub fn append_timeline_events(
    items: &mut Vec<TimelineItem>,
    tool_pos: &mut HashMap<String, usize>,
    events: &[Value],
    max_items: Option<usize>,
) -> usize {
    let mut fallback_seq: i64 = items
        .iter()
        .map(|it| it.seq)
        .filter(|&s| s < 0)
        .min()
        .unwrap_or(0);
    append_timeline_events_into(items, tool_pos, &mut fallback_seq, events.iter(), max_items)
}

pub fn append_timeline_events_arc<'a, I>(
    items: &mut Vec<Arc<TimelineItem>>,
    tool_pos: &mut HashMap<String, usize>,
    fallback_seq: &mut i64,
    events: I,
    max_items: Option<usize>,
) -> usize
where
    I: IntoIterator<Item = &'a Value>,
{
    append_timeline_events_into(items, tool_pos, fallback_seq, events, max_items)
}

fn append_timeline_events_into<'a, S, I>(
    items: &mut S,
    tool_pos: &mut HashMap<String, usize>,
    fallback_seq: &mut i64,
    events: I,
    max_items: Option<usize>,
) -> usize
where
    S: TimelineSink,
    I: IntoIterator<Item = &'a Value>,
{
    let mut applied = 0usize;

    for ev in events {
        applied += 1;
        let kind = ev
            .get("type")
            .or_else(|| ev.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let ts = ev.get("ts").and_then(Value::as_i64).unwrap_or(0);
        *fallback_seq -= 1;
        let seq_raw = ev.get("seq").and_then(Value::as_i64).unwrap_or(0);
        let seq = if seq_raw != 0 { seq_raw } else { *fallback_seq };
        let empty = Map::new();
        let pl = ev
            .get("payload")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let str_of = |k: &str| pl.get(k).and_then(Value::as_str).unwrap_or("");

        macro_rules! emit {
            ($kind_s:expr, $title:expr, $text:expr, $tone:expr, $icon:expr, $state:expr $(,)?) => {
                items.push_item(TimelineItem {
                    kind: $kind_s.to_string(),
                    title: $title,
                    text: $text,
                    output: String::new(),
                    tone: $tone.to_string(),
                    icon: $icon.to_string(),
                    ts,
                    seq,
                    state: $state.to_string(),
                    checkpoint_id: String::new(),
                    attempt: 0,
                    tree_hash: String::new(),
                })
            };
        }

        match kind {
            "prompt_submitted" => {
                let t = str_of("text");
                if !t.trim().is_empty() {
                    emit!(
                        "user",
                        "你发送的指令".into(),
                        t.to_string(),
                        "accent",
                        "message",
                        ""
                    );
                }
            }
            "prompt_sent" => {
                if pl.get("steered").and_then(Value::as_bool).unwrap_or(false) {
                    let t = first_non_empty(&[str_of("preview"), str_of("text")]);
                    if !t.is_empty() {
                        emit!("user", "插话已送达".into(), t, "accent", "send", "");
                    }
                }
            }
            "prompt_queued" => {
                let t = first_non_empty(&[str_of("preview"), str_of("text")]);
                if !t.is_empty() {
                    emit!(
                        "user",
                        format!("指令已排队（{}）", str_of("mode")),
                        t,
                        "muted",
                        "clock",
                        "",
                    );
                }
            }
            "agent_message" => {
                let t = str_of("text");
                if !t.trim().is_empty() {
                    emit!("agent", "Agent".into(), t.to_string(), "", "sparkles", "");
                }
            }
            "tool_started" => {
                let tn = if str_of("toolName").is_empty() {
                    "工具"
                } else {
                    str_of("toolName")
                };
                let id = {
                    let a = str_of("id");
                    if a.is_empty() {
                        str_of("toolCallId")
                    } else {
                        a
                    }
                };
                if !id.is_empty() {
                    tool_pos.insert(id.to_string(), items.len());
                }
                emit!(
                    "tool",
                    tn.to_string(),
                    summarize_args(pl.get("args").unwrap_or(&Value::Null), 180),
                    "muted",
                    "terminal",
                    "running"
                );
            }
            "tool_finished" => {
                let is_err = pl.get("isError").and_then(Value::as_bool).unwrap_or(false);
                let id = {
                    let a = str_of("id");
                    if a.is_empty() {
                        str_of("toolCallId")
                    } else {
                        a
                    }
                };
                let preview = value_text(
                    pl.get("preview")
                        .or_else(|| pl.get("result"))
                        .unwrap_or(&Value::Null),
                    TOOL_OUTPUT_MAX_CHARS,
                );
                if !id.is_empty()
                    && let Some(idx) = tool_pos.remove(id)
                {
                    items.mutate_item(idx, |item| {
                        item.state = if is_err {
                            "failed".into()
                        } else {
                            "done".into()
                        };
                        if !preview.is_empty() {
                            item.output = preview.clone();
                        }
                    });
                    continue;
                }
                if is_err {
                    let tn = if str_of("toolName").is_empty() {
                        "工具"
                    } else {
                        str_of("toolName")
                    };
                    items.push_item(TimelineItem {
                        kind: "tool_err".to_string(),
                        title: format!("{tn} 报错"),
                        text: String::new(),
                        output: preview,
                        tone: "bad".to_string(),
                        icon: "alert".to_string(),
                        ts,
                        seq,
                        state: "failed".to_string(),
                        checkpoint_id: String::new(),
                        attempt: 0,
                        tree_hash: String::new(),
                    });
                }
            }
            "verification_completed" => {
                let ver = pl.get("verification").and_then(Value::as_object);
                let summary = ver
                    .and_then(|v| v.get("summary"))
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| str_of("summary"));
                let mut vstatus = str_of("status");
                if vstatus.is_empty()
                    && let Some(v) = ver
                {
                    vstatus = v.get("status").and_then(Value::as_str).unwrap_or("");
                }
                let passed = vstatus == "passed" || vstatus == "succeeded";
                emit!(
                    "verify",
                    if passed {
                        "独立验收通过".into()
                    } else {
                        "独立验收未通过".into()
                    },
                    summary.to_string(),
                    if passed { "ok" } else { "bad" },
                    if passed { "check-circle" } else { "alert" },
                    if passed { "done" } else { "failed" },
                );
            }
            "workspace_failed" => {
                emit!(
                    "error",
                    "工作区准备失败".into(),
                    str_of("error").into(),
                    "bad",
                    "alert",
                    "failed"
                );
            }
            "mobile_verify_started" => {
                emit!(
                    "verify",
                    "开始移动端验证".into(),
                    format!("{} 构建安装与 UI 步骤", str_of("platform").to_uppercase()),
                    "accent",
                    "phone",
                    "running",
                );
            }
            "mobile_verify_completed" => {
                let passed = pl.get("passed").and_then(Value::as_bool).unwrap_or(false);
                emit!(
                    "verify",
                    "移动端验证结果".into(),
                    str_of("summary").into(),
                    if passed { "ok" } else { "bad" },
                    "phone",
                    if passed { "done" } else { "failed" },
                );
            }
            "task_done" => {
                emit!(
                    "done",
                    "任务通过独立验收".into(),
                    str_of("summary").into(),
                    "ok",
                    "check-circle",
                    "done"
                );
            }
            "gate_opened" => {
                let title = pl
                    .get("gate")
                    .and_then(|g| g.get("title"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(|t| format!("待审批：{t}"))
                    .unwrap_or_else(|| "需要人工审批".to_string());
                emit!(
                    "gate",
                    title,
                    "审批横幅已置顶，可直接在上方裁决".into(),
                    "warn",
                    "alert",
                    "open"
                );
            }
            "gate_resolved" => {
                let choice_label = pl
                    .get("choiceLabel")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                emit!(
                    "gate",
                    "门禁已裁决".into(),
                    crate::ui_copy::format_gate_resolved_timeline(str_of("choice"), choice_label),
                    "ok",
                    "check-circle",
                    "done",
                );
            }
            "checkpoint_created" => {
                let cp_id = str_of("id").to_string();
                let attempt = pl.get("attempt").and_then(Value::as_i64).unwrap_or(0);
                let th = str_of("treeHash").to_string();
                let short_th: String = th.chars().take(12).collect();
                items.push_item(TimelineItem {
                    kind: "checkpoint".to_string(),
                    title: format!("第 {} 轮快照检查点", attempt),
                    text: if short_th.is_empty() {
                        cp_id.clone()
                    } else {
                        format!("treeHash {} · {}", short_th, cp_id)
                    },
                    output: String::new(),
                    tone: "accent".to_string(),
                    icon: "history".to_string(),
                    ts,
                    seq,
                    state: "ready".to_string(),
                    checkpoint_id: cp_id,
                    attempt,
                    tree_hash: th,
                });
            }
            "workspace_rewound" => {
                let attempt = pl.get("attempt").and_then(Value::as_i64).unwrap_or(0);
                let th = first_non_empty(&[str_of("restoredTreeHash"), str_of("treeHash")]);
                let short_th: String = th.chars().take(12).collect();
                let removed_n = pl
                    .get("removedFiles")
                    .and_then(Value::as_array)
                    .map(|a| a.len())
                    .unwrap_or(0);
                let summary = if removed_n > 0 {
                    format!(
                        "已恢复至第 {} 轮前快照（treeHash {}，清理 {} 个新增文件）",
                        attempt, short_th, removed_n
                    )
                } else {
                    format!("已恢复至第 {} 轮前快照（treeHash {}）", attempt, short_th)
                };
                emit!(
                    "rewind",
                    format!("工作区已回退（第 {} 轮）", attempt),
                    summary,
                    "ok",
                    "history",
                    "done",
                );
            }
            "task_forked" => {
                let attempt = pl.get("attempt").and_then(Value::as_i64).unwrap_or(0);
                let src_task = str_of("forkedFromTaskId");
                let src_cp = str_of("forkedFromCheckpointId");
                let wt = str_of("worktreePath");
                let summary = if wt.is_empty() {
                    format!(
                        "从任务 {} 的第 {} 轮快照（{}）创建隔离分叉",
                        src_task, attempt, src_cp
                    )
                } else {
                    format!(
                        "从任务 {} 的第 {} 轮快照（{}）创建隔离分叉 · worktree {}",
                        src_task, attempt, src_cp, wt
                    )
                };
                emit!(
                    "rewind",
                    format!("已从第 {} 轮快照分叉", attempt),
                    summary,
                    "accent",
                    "history",
                    "done",
                );
            }
            _ => {}
        }
    }

    if let Some(cap) = max_items
        && items.len() > cap
    {
        let excess = items.len() - cap;
        items.drain_prefix(excess);
        tool_pos.retain(|_, idx| {
            if *idx >= excess {
                *idx -= excess;
                true
            } else {
                false
            }
        });
    }

    applied
}
