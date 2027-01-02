pub fn format_time_ago_cn(now_ms: i64, ts_ms: i64) -> String {
    let diff = (now_ms - ts_ms).max(0) / 1000;
    if diff < 60 {
        "刚刚".to_string()
    } else if diff < 3600 {
        format!("{} 分钟前", diff / 60)
    } else if diff < 86400 {
        format!("{} 小时前", diff / 3600)
    } else {
        format!("{} 天前", diff / 86400)
    }
}

pub fn mission_subtitle(
    phase_text: &str,
    objective: &str,
    status_label: &str,
    min_phase_chars: usize,
    max_chars: usize,
) -> String {
    let source = if !phase_text.is_empty()
        && phase_text != status_label
        && phase_text.chars().count() > min_phase_chars
    {
        phase_text
    } else {
        objective
    };
    crate::store_helpers::truncate_chars(source, max_chars)
}

pub fn task_mode_label_zh(mode: &str) -> &str {
    match mode {
        "autonomy" => "自主闭环",
        "workflow" => "工作流 DAG",
        "session" => "会话模式",
        other => other,
    }
}

pub fn format_model_reasoning_badge(
    model: Option<&str>,
    reasoning_effort: Option<&str>,
) -> Option<String> {
    let model = model
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"));
    let effort = reasoning_effort
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"));
    match (model, effort) {
        (Some(m), Some(e)) => Some(format!("{m} · {e}")),
        (Some(m), None) => Some(m.to_string()),
        (None, Some(e)) => Some(format!("thinking:{e}")),
        (None, None) => None,
    }
}

pub fn model_presets_for_driver(driver: &str) -> Vec<(String, String)> {
    let d = driver.trim();
    if d == "codex-acp" || d.contains("codex") {
        vec![
            ("".into(), "默认".into()),
            ("gpt-5.3-codex".into(), "gpt-5.3-codex".into()),
            ("o3".into(), "o3".into()),
            ("gpt-4.1".into(), "gpt-4.1".into()),
        ]
    } else if d == "claude-code-acp" || d.contains("claude") {
        vec![
            ("".into(), "默认".into()),
            ("sonnet".into(), "sonnet".into()),
            ("opus".into(), "opus".into()),
            ("haiku".into(), "haiku".into()),
        ]
    } else if d == "omp-rpc" || d.is_empty() || d.contains("omp") {
        vec![
            ("".into(), "默认".into()),
            (
                "anthropic/claude-sonnet-4-5".into(),
                "claude-sonnet-4-5".into(),
            ),
            ("anthropic/claude-opus-4-1".into(), "claude-opus-4-1".into()),
            ("openai/gpt-5.3-codex".into(), "gpt-5.3-codex".into()),
        ]
    } else {
        vec![
            ("".into(), "默认".into()),
            ("gpt-5.3-codex".into(), "gpt-5.3-codex".into()),
            ("claude-sonnet-4-5".into(), "claude-sonnet-4-5".into()),
            ("opus".into(), "opus".into()),
        ]
    }
}

pub fn format_task_header_meta(
    attempt: i64,
    max_attempts: i64,
    spent_usd: f64,
    budget_usd: Option<f64>,
    isolation_mode: &str,
    queued_count: i64,
) -> String {
    let budget = budget_usd
        .map(|b| format!(" / ${b:.2}"))
        .unwrap_or_default();
    format!(
        "尝试 {attempt}/{max_attempts} · ${spent_usd:.3}{budget} · 隔离 {isolation_mode} · 队列 {queued_count}"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextMeterDisplay {
    pub label: String,
    pub percent: u8,
    pub is_warning: bool,
}

fn format_compact_count(count: i64) -> String {
    let n = count.max(0);
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn format_tokens(tokens: i64) -> String {
    format!("{} tok", format_compact_count(tokens))
}

pub fn format_spend_workspace(spent_usd: f64, budget_usd: Option<f64>, cost_known: bool) -> String {
    let budget = budget_usd
        .map(|b| format!(" / ${b:.2}"))
        .unwrap_or_default();
    if cost_known || spent_usd > 0.0 {
        format!("${spent_usd:.3}{budget}")
    } else {
        format!("N/A{budget}")
    }
}

pub fn format_spend_compact(spent_usd: f64, cost_known: bool, decimals: usize) -> String {
    if cost_known || spent_usd > 0.0 {
        format!("${spent_usd:.decimals$}")
    } else {
        "—".to_string()
    }
}

pub fn format_context_meter(
    context_used: Option<i64>,
    context_size: Option<i64>,
) -> Option<ContextMeterDisplay> {
    let used = context_used?.max(0);
    let size = context_size?;
    if size <= 0 {
        return None;
    }
    let ratio = used as f64 / size as f64;
    let percent = (ratio * 100.0).round().clamp(0.0, 100.0) as u8;
    let is_warning = ratio >= 0.80;
    let label = format!(
        "上下文 {} / {} ({}%)",
        format_compact_count(used),
        format_compact_count(size),
        percent
    );
    Some(ContextMeterDisplay {
        label,
        percent,
        is_warning,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn format_task_header_usage_meta(
    attempt: i64,
    max_attempts: i64,
    spent_usd: f64,
    budget_usd: Option<f64>,
    cost_known: bool,
    total_tokens: i64,
    isolation_mode: &str,
    queued_count: i64,
) -> String {
    let spend = format_spend_workspace(spent_usd, budget_usd, cost_known);
    let tokens = format_tokens(total_tokens);
    format!(
        "尝试 {attempt}/{max_attempts} · {spend} · {tokens} · 隔离 {isolation_mode} · 队列 {queued_count}"
    )
}

pub fn format_steer_queue_status(turn_in_flight: bool, queued_count: i64) -> String {
    if turn_in_flight {
        format!("Turn 进行中 · 队列 {queued_count} 条")
    } else {
        "会话空闲 · 发送将开启新轮次".to_string()
    }
}

pub fn short_digest(d: &str) -> String {
    if d.is_empty() {
        return "无摘要".to_string();
    }
    d.chars().take(12).collect()
}
