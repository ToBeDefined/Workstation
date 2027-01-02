use super::*;

pub fn normalize_transport(raw: &str) -> RpcResult<String> {
    let t = raw.trim().to_ascii_lowercase();
    match t.as_str() {
        "stdio" | "http" | "sse" => Ok(t),
        _ => Err(RpcError::invalid(format!(
            "unsupported MCP transport '{}' (expected stdio, http, or sse)",
            raw
        ))),
    }
}

fn validate_http_url(raw: &str) -> RpcResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(RpcError::invalid(
            "url is required for http/sse MCP servers",
        ));
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(RpcError::invalid(
            "MCP server url must not contain whitespace or control characters",
        ));
    }
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| RpcError::invalid("MCP server url must use http:// or https://"))?;
    let host_port = rest.split('/').next().unwrap_or("");
    let host = host_port
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(host_port);
    let host_only = if host.starts_with('[') {
        host.split(']').next().unwrap_or("").trim_start_matches('[')
    } else {
        host.split(':').next().unwrap_or("")
    };
    if host_only.is_empty() {
        return Err(RpcError::invalid("MCP server url must include a host"));
    }
    Ok(trimmed.to_string())
}

fn merge_secrets(
    incoming: &BTreeMap<String, String>,
    existing: Option<&BTreeMap<String, String>>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (k, v) in incoming {
        let key = k.trim();
        if key.is_empty() {
            continue;
        }
        if v == REDACTED_SECRET {
            if let Some(prev) = existing.and_then(|m| m.get(key)) {
                out.insert(key.to_string(), prev.clone());
            }
        } else {
            out.insert(key.to_string(), v.clone());
        }
    }
    out
}

pub fn validate_and_build_record(
    input: McpServerUpsertInput,
    existing: Option<&McpServerRecord>,
) -> RpcResult<McpServerRecord> {
    let name = input.name.trim().to_string();
    if name.is_empty() {
        return Err(RpcError::invalid("MCP server name must not be empty"));
    }
    let transport = normalize_transport(&input.transport)?;
    let workspace_root = input
        .workspace_root
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let (command, args, env, url, headers) = if transport == "stdio" {
        let cmd = input
            .command
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| RpcError::invalid("command is required for stdio MCP servers"))?
            .to_string();
        let args: Vec<String> = input
            .args
            .into_iter()
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty())
            .collect();
        let env = merge_secrets(&input.env, existing.map(|e| &e.env));
        (Some(cmd), args, env, None, BTreeMap::new())
    } else {
        let url = validate_http_url(input.url.as_deref().unwrap_or(""))?;
        let headers = merge_secrets(&input.headers, existing.map(|e| &e.headers));
        (None, Vec::new(), BTreeMap::new(), Some(url), headers)
    };

    let now = now_ms();
    let id = existing
        .map(|e| e.id.clone())
        .or_else(|| {
            input
                .id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| new_id("mcp"));
    let created_at = existing.map(|e| e.created_at).unwrap_or(now);

    Ok(McpServerRecord {
        id,
        name,
        transport,
        enabled: input.enabled,
        workspace_root,
        command,
        args,
        env,
        url,
        headers,
        created_at,
        updated_at: now,
    })
}
