#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskLifecycleActions {
    pub is_active: bool,
    pub is_terminal: bool,
    pub is_retryable: bool,
    pub can_interrupt_and_pause: bool,
    pub can_resume: bool,
    pub can_retry: bool,
    pub can_verify: bool,
    pub can_archive: bool,
    pub can_restore: bool,
    pub can_cancel: bool,
}

pub fn is_active_lifecycle(status: &str, in_flight: bool) -> bool {
    in_flight
        || matches!(
            status,
            "running" | "repairing" | "verifying" | "queued_lease" | "waiting_gate"
        )
}

pub fn is_terminal_lifecycle(status: &str) -> bool {
    matches!(
        status,
        "done"
            | "succeeded"
            | "completed"
            | "failed"
            | "cancelled"
            | "canceled"
            | "stagnated"
            | "budget_exhausted"
    )
}

pub fn is_retryable_lifecycle(status: &str) -> bool {
    matches!(
        status,
        "failed" | "cancelled" | "canceled" | "stagnated" | "budget_exhausted"
    )
}

pub fn derive_task_lifecycle_actions(
    status: &str,
    archived: bool,
    turn_in_flight: bool,
) -> TaskLifecycleActions {
    let is_active = is_active_lifecycle(status, turn_in_flight);
    let is_terminal = is_terminal_lifecycle(status);
    let is_retryable = is_retryable_lifecycle(status);
    TaskLifecycleActions {
        is_active,
        is_terminal,
        is_retryable,
        can_interrupt_and_pause: is_active,
        can_resume: !is_active && status == "paused",
        can_retry: !is_active && is_retryable,
        can_verify: !is_active && (status == "paused" || status == "ready" || is_terminal),
        can_archive: !is_active && !archived && (is_terminal || status == "ready"),
        can_restore: !is_active && archived,
        can_cancel: is_active || status == "paused" || status == "ready",
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateInputFieldSpec {
    pub is_secret: bool,
    pub is_multiline: bool,
    pub use_prefill: bool,
    pub label: &'static str,
    pub placeholder: &'static str,
    pub height: f32,
}

pub fn derive_gate_input_spec(
    kind: &str,
    is_secret: Option<bool>,
    multiline: Option<bool>,
    prefill: Option<&str>,
) -> GateInputFieldSpec {
    let is_secret = kind == "input_request" && is_secret == Some(true);
    let is_multiline = if matches!(kind, "verify_required" | "plan_approval") {
        true
    } else if is_secret {
        false
    } else {
        multiline.unwrap_or(false)
    };
    let use_prefill = !is_secret;
    let has_prefill = use_prefill && prefill.is_some_and(|s| !s.is_empty());
    let label = if kind == "verify_required" {
        "补充验收命令"
    } else if kind == "plan_approval" {
        "修改计划意见（可选，点击「修改计划」时提交）"
    } else if is_secret {
        "敏感输入（已掩码，不落盘）"
    } else if is_multiline {
        "多行输入内容"
    } else {
        "门禁回复内容"
    };
    let placeholder = if kind == "verify_required" {
        "每行一条，如 cargo test 或 ./verify.sh"
    } else if kind == "plan_approval" {
        "输入需要调整的模块、边界条件或约束，Agent 将保持只读重新规划…"
    } else if is_secret {
        "输入敏感内容（不会保存到日志或数据库）"
    } else if has_prefill {
        "输入回复文本（留空则使用预填内容）"
    } else {
        "输入回复文本"
    };
    let height = if matches!(kind, "verify_required" | "plan_approval") {
        54.0
    } else if is_multiline {
        72.0
    } else {
        36.0
    };
    GateInputFieldSpec {
        is_secret,
        is_multiline,
        use_prefill,
        label,
        placeholder,
        height,
    }
}

pub fn timeline_event_glyph(kind: &str, tone: &str) -> &'static str {
    match kind {
        "done" => "✓",
        "rewind" => "↺",
        "verify" if tone == "ok" => "✓",
        "verify" => "✕",
        "error" => "!",
        "gate" => "◆",
        _ => "•",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolStatusBadge {
    pub is_running: bool,
    pub is_failed: bool,
    pub label: &'static str,
    pub tone: &'static str,
}

pub fn derive_tool_status_badge(state: &str, kind: &str) -> ToolStatusBadge {
    let is_running = state == "running";
    let is_failed = state == "failed" || kind == "tool_err";
    let (label, tone) = if is_failed {
        ("失败", "bad")
    } else if is_running {
        ("运行中", "accent")
    } else {
        ("完成", "ok")
    };
    ToolStatusBadge {
        is_running,
        is_failed,
        label,
        tone,
    }
}

pub fn should_auto_scroll_timeline(
    prev_tid: &str,
    prev_tail_seq: i64,
    prev_len: usize,
    cur_tid: &str,
    cur_tail_seq: i64,
    cur_len: usize,
) -> bool {
    let task_changed = prev_tid != cur_tid;
    let appended_at_tail = !task_changed
        && cur_len > 0
        && (prev_len == 0 || (cur_tail_seq != 0 && cur_tail_seq > prev_tail_seq));
    task_changed || appended_at_tail
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DagNodeActionsVm {
    pub can_steer_child: bool,
    pub can_edit: bool,
    pub can_retry: bool,
    pub can_remove: bool,
}

pub fn derive_dag_node_actions(
    status: &str,
    graph_editable: bool,
    has_child: bool,
) -> DagNodeActionsVm {
    let editable_status = matches!(
        status,
        "pending" | "failed" | "done" | "skipped" | "cancelled"
    );
    let retryable_status = matches!(
        status,
        "done" | "failed" | "skipped" | "waiting_gate" | "cancelled"
    );
    let removable_status = status != "running" && status != "removed";
    DagNodeActionsVm {
        can_steer_child: has_child && status == "running",
        can_edit: graph_editable && editable_status,
        can_retry: graph_editable && retryable_status,
        can_remove: graph_editable && removable_status,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationCardVm {
    pub passed: bool,
    pub title: String,
    pub summary: String,
    pub commands_joined: String,
}

pub fn derive_verification_card_vm(
    attempt: i64,
    status: &str,
    verification_status: &str,
    verification_summary: &str,
    commands: &[String],
) -> VerificationCardVm {
    let passed = status == "passed" || verification_status == "passed";
    let summary = if verification_summary.is_empty() {
        status.to_string()
    } else {
        verification_summary.to_string()
    };
    VerificationCardVm {
        passed,
        title: format!(
            "第 {attempt} 次验收 · {}",
            if passed { "通过" } else { "未通过" }
        ),
        summary,
        commands_joined: commands.join(" && "),
    }
}
