use super::*;

pub(crate) fn find_acp_config_id_by_category(
    config_options: &[Value],
    category: &str,
) -> Option<String> {
    config_options.iter().find_map(|opt| {
        let cat = opt.get("category").and_then(Value::as_str)?;
        if cat == category {
            opt.get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        } else {
            None
        }
    })
}

pub(super) async fn apply_acp_initial_model_and_thinking<W: AsyncWrite + Unpin>(
    stdin_shared: &StdinShared<W>,
    pending: &PendingMap,
    session_id: &str,
    session_result: &Value,
    model: Option<&str>,
    thinking_level: Option<&str>,
) {
    let model = model
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"));
    let thinking = thinking_level
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"));
    if model.is_none() && thinking.is_none() {
        return;
    }

    let mut config_options = session_result
        .get("configOptions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    if !config_options.is_empty() {
        if let Some(m) = model
            && let Some(config_id) = find_acp_config_id_by_category(&config_options, "model")
        {
            let req = json!({
                "jsonrpc": "2.0",
                "method": "session/set_config_option",
                "params": {
                    "sessionId": session_id,
                    "configId": config_id,
                    "value": m,
                }
            });
            match call_rpc(stdin_shared, pending, req, 15_000).await {
                Ok(resp) if resp.get("error").is_none() => {
                    if let Some(updated) = resp
                        .get("result")
                        .and_then(|r| r.get("configOptions"))
                        .and_then(Value::as_array)
                    {
                        config_options = updated.clone();
                    }
                }
                Ok(resp) => {
                    eprintln!(
                        "[workstation-server] ACP session/set_config_option(model) returned error for session {} (model={}): {}",
                        session_id,
                        m,
                        resp.get("error").cloned().unwrap_or(Value::Null)
                    );
                }
                Err(e) => {
                    eprintln!(
                        "[workstation-server] ACP session/set_config_option(model) failed for session {} (model={}): {}",
                        session_id, m, e.message
                    );
                }
            }
        }
        if let Some(level) = thinking
            && let Some(config_id) =
                find_acp_config_id_by_category(&config_options, "thought_level")
        {
            let req = json!({
                "jsonrpc": "2.0",
                "method": "session/set_config_option",
                "params": {
                    "sessionId": session_id,
                    "configId": config_id,
                    "value": level,
                }
            });
            match call_rpc(stdin_shared, pending, req, 15_000).await {
                Ok(resp) if resp.get("error").is_none() => {}
                Ok(resp) => {
                    eprintln!(
                        "[workstation-server] ACP session/set_config_option(thought_level) returned error for session {} (level={}): {}",
                        session_id,
                        level,
                        resp.get("error").cloned().unwrap_or(Value::Null)
                    );
                }
                Err(e) => {
                    eprintln!(
                        "[workstation-server] ACP session/set_config_option(thought_level) failed for session {} (level={}): {}",
                        session_id, level, e.message
                    );
                }
            }
        }
    } else if session_result.get("models").is_some_and(Value::is_object)
        && let Some(m) = model
    {
        let req = json!({
            "jsonrpc": "2.0",
            "method": "session/set_model",
            "params": {
                "sessionId": session_id,
                "modelId": m,
            }
        });
        match call_rpc(stdin_shared, pending, req, 15_000).await {
            Ok(resp) if resp.get("error").is_none() => {}
            Ok(resp) => {
                eprintln!(
                    "[workstation-server] ACP legacy session/set_model returned error for session {} (model={}): {}",
                    session_id,
                    m,
                    resp.get("error").cloned().unwrap_or(Value::Null)
                );
            }
            Err(e) => {
                eprintln!(
                    "[workstation-server] ACP legacy session/set_model failed for session {} (model={}): {}",
                    session_id, m, e.message
                );
            }
        }
    }
}

pub fn build_acp_content_blocks(
    text: &str,
    attachments: &[ResolvedAttachment],
    caps: AcpPromptCapabilities,
) -> (Vec<Value>, Vec<String>) {
    let mut blocks = Vec::new();
    let mut downgrade_notes = Vec::new();
    if !text.is_empty() || attachments.is_empty() {
        blocks.push(json!({ "type": "text", "text": text }));
    }
    for att in attachments {
        match att {
            ResolvedAttachment::Image {
                name,
                mime_type,
                data,
                byte_size,
            } => {
                if caps.image {
                    blocks.push(json!({
                        "type": "image",
                        "data": data,
                        "mimeType": mime_type,
                    }));
                } else {
                    let note = format!(
                        "ACP agent does not support image attachments; downgraded '{}' ({}, {} bytes) to text summary",
                        name, mime_type, byte_size
                    );
                    blocks.push(json!({
                        "type": "text",
                        "text": format!("[Image attachment omitted: {} ({}, {} bytes) — agent lacks image capability]", name, mime_type, byte_size),
                    }));
                    downgrade_notes.push(note);
                }
            }
            ResolvedAttachment::File {
                path,
                name,
                uri,
                mime_type,
                content,
                ..
            } => {
                if caps.embedded_context {
                    blocks.push(json!({
                        "type": "resource",
                        "resource": {
                            "uri": uri,
                            "mimeType": mime_type,
                            "text": content,
                        }
                    }));
                } else {
                    let note = format!(
                        "ACP agent does not support embeddedContext; downgraded '{}' to resource_link",
                        path
                    );
                    blocks.push(json!({
                        "type": "resource_link",
                        "uri": uri,
                        "name": name,
                        "mimeType": mime_type,
                    }));
                    downgrade_notes.push(note);
                }
            }
            ResolvedAttachment::Diff {
                label, uri, patch, ..
            } => {
                if caps.embedded_context {
                    blocks.push(json!({
                        "type": "resource",
                        "resource": {
                            "uri": uri,
                            "mimeType": "text/x-diff",
                            "text": patch,
                        }
                    }));
                } else {
                    let note = format!(
                        "ACP agent does not support embeddedContext; downgraded diff '{}' to text summary",
                        label
                    );
                    let preview = crate::types::truncate_chars(patch, 2000);
                    blocks.push(json!({
                        "type": "text",
                        "text": format!("[Diff attachment summary: {}]\n{}", label, preview),
                    }));
                    downgrade_notes.push(note);
                }
            }
        }
    }
    (blocks, downgrade_notes)
}
