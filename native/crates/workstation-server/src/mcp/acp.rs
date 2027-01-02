use super::*;

/// Returns true if an ACP v1 `mcpServers` JSON entry represents a stdio command server.
pub fn is_stdio_acp_entry(entry: &Value) -> bool {
    let explicit_type = entry
        .get("type")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase());
    if let Some(t) = explicit_type.as_deref() {
        if t == "stdio" {
            return true;
        }
        if matches!(t, "http" | "sse") {
            return entry
                .get("command")
                .and_then(Value::as_str)
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
        }
    }
    // In ACP v1, an entry without `type` (or with `command`) is a stdio server.
    true
}

/// Summarize an ACP v1 `mcpServers` entry without leaking secrets.
pub fn summarize_acp_entry(entry: &Value, index: usize, source: &str) -> McpServerSummary {
    let name = entry
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("session-mcp-{}", index + 1));
    let transport = if is_stdio_acp_entry(entry) {
        "stdio".to_string()
    } else {
        entry
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("http")
            .to_ascii_lowercase()
    };
    let target = if transport == "stdio" {
        let cmd = entry.get("command").and_then(Value::as_str).unwrap_or("");
        let args: Vec<&str> = entry
            .get("args")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if args.is_empty() {
            cmd.to_string()
        } else {
            format!("{} {}", cmd, args.join(" "))
        }
    } else {
        entry
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let env_count = entry
        .get("env")
        .and_then(Value::as_array)
        .map(Vec::len)
        .or_else(|| entry.get("env").and_then(Value::as_object).map(Map::len))
        .unwrap_or(0);
    let header_count = entry
        .get("headers")
        .and_then(Value::as_array)
        .map(Vec::len)
        .or_else(|| {
            entry
                .get("headers")
                .and_then(Value::as_object)
                .map(Map::len)
        })
        .unwrap_or(0);
    McpServerSummary {
        id: format!("task_mcp_{}", index),
        name,
        transport,
        enabled: true,
        workspace_root: None,
        target,
        secret_count: env_count + header_count,
        source: source.to_string(),
    }
}

/// Merge enabled registry servers matching `effective_cwd` with task-level ACP `mcpServers`.
pub fn resolve_acp_mcp_servers(
    registry: &[McpServerRecord],
    task_overrides: &[Value],
    effective_cwd: &str,
    allow_stdio_overrides: bool,
) -> Vec<Value> {
    let mut by_name: BTreeMap<String, Value> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();

    for rec in registry {
        if !rec.enabled || !rec.matches_workspace(effective_cwd) {
            continue;
        }
        if !by_name.contains_key(&rec.name) {
            order.push(rec.name.clone());
        }
        by_name.insert(rec.name.clone(), rec.to_acp_v1_wire());
    }

    for (idx, entry) in task_overrides.iter().enumerate() {
        if !allow_stdio_overrides && is_stdio_acp_entry(entry) {
            continue;
        }
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("__override_{}", idx));
        if !by_name.contains_key(&name) {
            order.push(name.clone());
        }
        by_name.insert(name, entry.clone());
    }

    order
        .into_iter()
        .filter_map(|k| by_name.remove(&k))
        .collect()
}
