use serde_json::{Value, json};
use std::collections::HashSet;
use workstation_protocol::GateChoice;

pub fn first_command_token(cmd: &str) -> String {
    let t = cmd.trim();
    if let Some(rest) = t.strip_prefix('"')
        && let Some(end) = rest.find('"')
    {
        return rest[..end].to_string();
    }
    if let Some(rest) = t.strip_prefix('\'')
        && let Some(end) = rest.find('\'')
    {
        return rest[..end].to_string();
    }
    t.split_whitespace().next().unwrap_or(t).to_string()
}

pub fn is_allow_choice(c: &str) -> bool {
    matches!(
        c.to_lowercase().as_str(),
        "allow_once" | "allow_session" | "allow_workspace" | "allow_always"
    )
}

pub fn risk_severity(r: &str) -> u8 {
    match r {
        "critical" => 4,
        "high" => 3,
        "medium" => 2,
        _ => 1,
    }
}

pub fn extract_command_candidates(explicit_cmd: &str, title: &str, summary: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |s: &str| {
        let t = s.trim();
        if !t.is_empty() && !out.iter().any(|x| x == t) {
            out.push(t.to_string());
        }
    };
    if !explicit_cmd.trim().is_empty() {
        push(explicit_cmd);
    }
    push(title);
    if !summary.trim().is_empty() {
        push(summary);
    }
    for src in [title, summary] {
        if let Some(pos) = src.find(": ") {
            let tail = src[pos + 2..].trim();
            if !tail.is_empty() {
                push(tail);
            }
        }
        let mut rest = src;
        while let Some(a) = rest.find('`') {
            let after = &rest[a + 1..];
            if let Some(b) = after.find('`') {
                push(&after[..b]);
                rest = &after[b + 1..];
            } else {
                break;
            }
        }
    }
    if out.is_empty() {
        out.push(title.to_string());
    }
    out
}

pub fn looks_allow(o: &str) -> bool {
    let l = o.to_lowercase();
    (l.contains("allow")
        || l.contains("approve")
        || l.contains("yes")
        || l.contains("允许")
        || l.contains("批准")
        || l == "y")
        && !looks_reject(o)
}

pub fn looks_reject(o: &str) -> bool {
    let l = o.to_lowercase();
    l.contains("reject")
        || l.contains("deny")
        || l == "no"
        || l.starts_with("no ")
        || l.contains("cancel")
        || l.contains("abort")
        || l.contains("拒绝")
        || l.contains("取消")
        || l.contains("never")
        || l.contains("不允许")
        || l.contains("不要")
}

pub fn classify_ui_dialog_is_permission(
    method: &str,
    approval_flag: Option<bool>,
    command: &str,
    options: &[String],
) -> bool {
    if approval_flag == Some(true) || method == "confirm" {
        true
    } else if approval_flag == Some(false) {
        false
    } else {
        method == "select"
            && (!command.is_empty() || options.iter().any(|o| looks_allow(o) || looks_reject(o)))
    }
}

pub fn build_omp_permission_choices(
    method: &str,
    risk_class: &str,
    allow_workspace_prefixes: &[String],
) -> Vec<GateChoice> {
    let can_allow_workspace = !allow_workspace_prefixes.is_empty();
    if matches!(risk_class, "high" | "critical") {
        return vec![
            GateChoice::new("allow_once", "仅批准本次"),
            GateChoice::new("reject_once", "拒绝"),
        ];
    }
    if method == "confirm" {
        let mut choices = vec![GateChoice::new("allow_once", "确认")];
        if can_allow_workspace {
            choices.push(
                GateChoice::new("allow_workspace", "当前工作区始终允许")
                    .with_rule_prefixes(allow_workspace_prefixes.to_vec()),
            );
        }
        choices.push(GateChoice::new("reject_once", "取消"));
        return choices;
    }
    let mut choices = vec![
        GateChoice::new("allow_once", "批准一次"),
        GateChoice::new("allow_session", "本任务内允许同类低风险操作"),
    ];
    if can_allow_workspace {
        choices.push(
            GateChoice::new("allow_workspace", "当前工作区始终允许")
                .with_rule_prefixes(allow_workspace_prefixes.to_vec()),
        );
    }
    choices.push(GateChoice::new("reject_once", "拒绝"));
    choices
}

pub fn pick_omp_option(options: &[String], allow: bool) -> String {
    if allow {
        if let Some(o) = options.iter().find(|o| {
            looks_allow(o)
                && !o.to_lowercase().contains("always")
                && !o.to_lowercase().contains("session")
        }) {
            return o.clone();
        }
        if let Some(o) = options.iter().find(|o| looks_allow(o)) {
            return o.clone();
        }
        options.first().cloned().unwrap_or_else(|| "yes".into())
    } else {
        if let Some(o) = options.iter().find(|o| looks_reject(o)) {
            return o.clone();
        }
        options.last().cloned().unwrap_or_else(|| "no".into())
    }
}

pub fn pick_acp_option(options: &[Value], allow: bool) -> Option<String> {
    let mut fallback = None;
    for o in options {
        let oid = o.get("optionId").and_then(Value::as_str)?;
        let kind = o
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let name = o.get("name").and_then(Value::as_str).unwrap_or("");
        let good = if allow {
            kind.contains("allow") || kind.contains("proceed") || looks_allow(name)
        } else {
            kind.contains("reject") || kind.contains("cancel") || looks_reject(name)
        };
        if good {
            if allow && kind.contains("always") {
                if fallback.is_none() {
                    fallback = Some(oid.to_string());
                }
                continue;
            }
            return Some(oid.to_string());
        }
    }
    fallback
}

pub fn build_choices_from_acp(options: &[Value]) -> (Vec<GateChoice>, Value) {
    if options.is_empty() {
        return (
            vec![
                GateChoice {
                    id: "allow_once".into(),
                    label: "批准".into(),
                    rule_prefixes: Vec::new(),
                },
                GateChoice {
                    id: "reject_once".into(),
                    label: "拒绝".into(),
                    rule_prefixes: Vec::new(),
                },
            ],
            json!({
                "allow_once": { "optionId": Value::Null, "kind": "allow_once", "isAllow": true },
                "reject_once": { "optionId": Value::Null, "kind": "reject_once", "isAllow": false },
            }),
        );
    }
    let mut out: Vec<GateChoice> = Vec::new();
    let mut map = serde_json::Map::new();
    let mut used: HashSet<String> = HashSet::new();
    for (i, o) in options.iter().enumerate() {
        let label = o
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("选项")
            .to_string();
        let kind = o
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let is_allow =
            !(kind.contains("reject") || kind.contains("cancel") || looks_reject(&label))
                && (kind.contains("allow") || kind.contains("proceed") || looks_allow(&label));
        let base = if !is_allow {
            if kind.contains("reject") || kind.contains("cancel") || looks_reject(&label) {
                "reject_once".to_string()
            } else {
                format!("opt_{}", i)
            }
        } else if kind.contains("always") || kind.contains("session") {
            "allow_session".to_string()
        } else {
            "allow_once".to_string()
        };
        let mut id = base.clone();
        if used.contains(&id) {
            id = format!("{}_{}", base, i);
        }
        used.insert(id.clone());
        let oid = o.get("optionId").cloned().unwrap_or(Value::Null);
        map.insert(
            id.clone(),
            json!({ "optionId": oid, "kind": kind, "isAllow": is_allow }),
        );
        out.push(GateChoice {
            id,
            label,
            rule_prefixes: Vec::new(),
        });
    }
    (out, Value::Object(map))
}

pub fn contains_shell_control_or_subshell(cmd: &str) -> bool {
    if cmd.contains('\n') || cmd.contains('\r') {
        return true;
    }
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = cmd.chars().peekable();
    while let Some(c) = chars.next() {
        if in_single {
            if c == '\'' {
                in_single = false;
            }
            continue;
        }
        if in_double {
            if c == '\\' {
                let _ = chars.next();
                continue;
            }
            if c == '"' {
                in_double = false;
            } else if c == '`' || (c == '$' && chars.peek() == Some(&'(')) {
                return true;
            }
            continue;
        }
        match c {
            '\'' => in_single = true,
            '"' => in_double = true,
            '\\' => {
                let _ = chars.next();
            }
            ';' | '|' | '&' | '(' | ')' | '{' | '}' | '<' | '>' | '`' => return true,
            '$' if chars.peek() == Some(&'(') => return true,
            _ => {}
        }
    }
    in_single || in_double
}
