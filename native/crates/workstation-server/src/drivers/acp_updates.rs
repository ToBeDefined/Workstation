use super::*;

pub(super) fn extract_acp_content_block(block: &Value) -> Option<String> {
    if let Some(s) = block.as_str() {
        let t = s.trim();
        return (!t.is_empty()).then(|| t.to_string());
    }
    let obj = block.as_object()?;
    let kind = obj.get("type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "content" => {
            if let Some(inner) = obj.get("content") {
                return extract_acp_content_block(inner);
            }
        }
        "text" => {
            if let Some(t) = obj.get("text").and_then(Value::as_str) {
                let t = t.trim();
                if !t.is_empty() {
                    return Some(t.to_string());
                }
            }
        }
        "diff" => {
            let path = obj.get("path").and_then(Value::as_str).unwrap_or("");
            let old_text = obj.get("oldText").and_then(Value::as_str).unwrap_or("");
            let new_text = obj.get("newText").and_then(Value::as_str).unwrap_or("");
            let mut parts = Vec::new();
            if !path.is_empty() {
                parts.push(format!("diff: {path}"));
            }
            if !old_text.is_empty() && new_text.is_empty() {
                parts.push(format!("- {old_text}"));
            } else if !new_text.is_empty() {
                parts.push(new_text.to_string());
            }
            if !parts.is_empty() {
                return Some(parts.join("\n"));
            }
        }
        "terminal" => {
            if let Some(tid) = obj.get("terminalId").and_then(Value::as_str)
                && !tid.trim().is_empty()
            {
                return Some(format!("terminal: {}", tid.trim()));
            }
        }
        _ => {}
    }
    if let Some(t) = obj.get("text").and_then(Value::as_str)
        && !t.trim().is_empty()
    {
        return Some(t.trim().to_string());
    }
    if let Some(c) = obj.get("content").and_then(Value::as_str)
        && !c.trim().is_empty()
    {
        return Some(c.trim().to_string());
    }
    let raw = serde_json::to_string(block).unwrap_or_default();
    (!raw.is_empty() && raw != "{}" && raw != "null").then_some(raw)
}

pub(super) fn summarize_acp_raw_output(raw: &Value) -> String {
    if let Some(s) = raw.as_str() {
        return s.trim().to_string();
    }
    if let Some(obj) = raw.as_object() {
        for key in [
            "formatted_output",
            "formattedOutput",
            "output",
            "text",
            "summary",
            "message",
        ] {
            if let Some(s) = obj.get(key).and_then(Value::as_str)
                && !s.trim().is_empty()
            {
                return s.trim().to_string();
            }
        }
        let stdout = obj
            .get("stdout")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        let stderr = obj
            .get("stderr")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if !stdout.is_empty() || !stderr.is_empty() {
            return match (stdout.is_empty(), stderr.is_empty()) {
                (false, true) => stdout.to_string(),
                (true, false) => stderr.to_string(),
                (false, false) => format!("{stdout}\n{stderr}"),
                (true, true) => String::new(),
            };
        }
        if let Some(err) = obj.get("error").and_then(Value::as_str)
            && !err.trim().is_empty()
        {
            return err.trim().to_string();
        }
    }
    if raw.is_null() {
        return String::new();
    }
    let serialized = serde_json::to_string(raw).unwrap_or_default();
    if serialized == "{}" || serialized == "[]" {
        String::new()
    } else {
        serialized
    }
}

pub(crate) fn extract_acp_tool_preview(upd: &Value) -> String {
    let from_content = match upd.get("content") {
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(extract_acp_content_block)
            .collect::<Vec<_>>()
            .join("\n"),
        Some(v) if !v.is_null() => extract_acp_content_block(v).unwrap_or_default(),
        _ => String::new(),
    };
    let chosen = if !from_content.trim().is_empty() {
        from_content
    } else if let Some(raw) = upd.get("rawOutput") {
        summarize_acp_raw_output(raw)
    } else {
        String::new()
    };
    crate::types::truncate_chars(&chosen, TOOL_PREVIEW_MAX_CHARS)
}

#[derive(Debug, Default)]
pub(super) struct AcpUsageBaseline {
    cost_usd: f64,
    context_used: i64,
}

pub(super) fn parse_acp_usage_update(
    upd: &Value,
    baseline: &mut AcpUsageBaseline,
) -> Option<AgentEvent> {
    let context_used = upd.get("used").and_then(Value::as_i64).filter(|v| *v >= 0);
    let context_size = upd.get("size").and_then(Value::as_i64).filter(|v| *v > 0);

    let raw_cost = upd
        .get("cost")
        .and_then(|c| {
            if let Some(n) = c.as_f64() {
                return Some(n);
            }
            let currency_ok = c
                .get("currency")
                .and_then(Value::as_str)
                .map(|cur| cur.eq_ignore_ascii_case("USD"))
                .unwrap_or(true);
            if !currency_ok {
                return None;
            }
            c.get("amount").and_then(Value::as_f64)
        })
        .filter(|v| v.is_finite() && *v >= 0.0);

    let (cost_usd, cost_known) = match raw_cost {
        Some(cum_cost) => {
            let delta = (cum_cost - baseline.cost_usd).max(0.0);
            baseline.cost_usd = baseline.cost_usd.max(cum_cost);
            (Some(delta), true)
        }
        None => (None, false),
    };

    let tok_obj = upd.get("usage").or_else(|| upd.get("tokens"));
    let input_tokens = tok_obj
        .map(|t| json_i64_field(t, &["inputTokens", "input"]))
        .unwrap_or(0);
    let output_tokens = tok_obj
        .map(|t| json_i64_field(t, &["outputTokens", "output"]))
        .unwrap_or(0);
    let reasoning_tokens = tok_obj
        .map(|t| json_i64_field(t, &["reasoningTokens", "reasoning"]))
        .unwrap_or(0);
    let cache_read_tokens = tok_obj
        .map(|t| json_i64_field(t, &["cacheReadTokens", "cacheRead"]))
        .unwrap_or(0);
    let cache_write_tokens = tok_obj
        .map(|t| json_i64_field(t, &["cacheWriteTokens", "cacheWrite"]))
        .unwrap_or(0);
    let explicit_total = tok_obj
        .map(|t| json_i64_field(t, &["totalTokens", "total"]))
        .unwrap_or(0);
    let parts_sum = input_tokens
        .saturating_add(output_tokens)
        .saturating_add(reasoning_tokens)
        .saturating_add(cache_read_tokens)
        .saturating_add(cache_write_tokens);
    let mut total_tokens = explicit_total.max(parts_sum);
    if let Some(used) = context_used {
        let delta_used = (used - baseline.context_used).max(0);
        baseline.context_used = used;
        if total_tokens == 0 {
            total_tokens = delta_used;
        }
    }

    if total_tokens == 0 && !cost_known && context_used.is_none() && context_size.is_none() {
        return None;
    }

    Some(AgentEvent::Usage {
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
    })
}
