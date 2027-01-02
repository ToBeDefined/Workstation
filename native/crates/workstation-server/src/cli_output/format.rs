use serde_json::Value;
use std::fmt::Write as _;

pub fn format_success(method: &str, value: &Value, json_mode: bool) -> String {
    if json_mode {
        return serde_json::to_string(value).unwrap_or_default();
    }

    match method {
        "doctor" => format_doctor(value),
        "workstation.overview" => format_overview(value),
        "task.list" => format_task_list(value),
        "workstation.mission" => format_mission(value),
        "workstation.launch" => format_launch(value),
        "task.pause" => format_task_action("Paused", value),
        "task.resume" => format_task_action("Resumed", value),
        "task.retry" => format_task_action("Retrying", value),
        "task.cancel" => format_task_action("Cancelled", value),
        "turn.interrupt" => format_task_action("Interrupted", value),
        "task.archive" => format_archive(value),
        "task.delete" => format_delete(value),
        "verify.run" => format_verify(value),
        "prompt.submit" => format_steer(value),
        "gate.list" => format_gate_list(value),
        "gate.resolve" => format_gate_resolve(value),
        "repo.diff" => format_repo_diff(value),
        "repo.stage" => format_repo_path_action("Staged", value),
        "repo.unstage" => format_repo_path_action("Unstaged", value),
        "repo.discard" => format_repo_path_action("Discarded", value),
        "repo.commit" => format_repo_commit(value),
        "repo.push" => format_repo_push(value),
        "github.createDraftPr" => format_draft_pr(value),
        "pool.list" => format_pool_list(value),
        "pool.import" => format_pool_import(value),
        "device.list" => format_device_list(value),
        m if m.starts_with("workflow.") => format_workflow(m, value),
        _ => serde_json::to_string_pretty(value).unwrap_or_default(),
    }
}

fn str_field<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(Value::as_str)
            && !s.is_empty()
        {
            return Some(s);
        }
    }
    None
}

fn format_doctor(v: &Value) -> String {
    let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(true);
    let mut lines = vec![format!(
        "Doctor: {}",
        if ok { "OK" } else { "ISSUES DETECTED" }
    )];
    if let Some(checks) = v.get("checks").and_then(Value::as_array) {
        for c in checks {
            let name = str_field(c, &["name", "id", "check"]).unwrap_or("check");
            let status = if let Some(s) = str_field(c, &["status"]) {
                s.to_string()
            } else if let Some(b) = c.get("ok").and_then(Value::as_bool) {
                if b { "ok" } else { "fail" }.to_string()
            } else {
                "unknown".to_string()
            };
            let detail = str_field(c, &["detail", "message", "path", "version"]);
            match detail {
                Some(d) => lines.push(format!("  - [{}] {}: {}", status, name, d)),
                None => lines.push(format!("  - [{}] {}", status, name)),
            }
        }
    }
    lines.join("\n")
}

fn format_overview(v: &Value) -> String {
    let missions = v
        .get("missions")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let gates = v
        .get("openGates")
        .or_else(|| v.get("gates"))
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let mut lines = vec![format!(
        "Overview: {} task(s), {} open gate(s)",
        missions.len(),
        gates
    )];
    for m in missions {
        let task = m.get("task").unwrap_or(m);
        let id = str_field(task, &["id", "taskId"]).unwrap_or("-");
        let status = str_field(task, &["status"]).unwrap_or("unknown");
        let title = str_field(task, &["title", "goal"]).unwrap_or("");
        if title.is_empty() {
            lines.push(format!("  {}  [{}]", id, status));
        } else {
            lines.push(format!("  {}  [{}]  {}", id, status, truncate(title, 72)));
        }
    }
    lines.join("\n")
}

fn format_task_list(v: &Value) -> String {
    let tasks = v
        .get("tasks")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if tasks.is_empty() {
        return "No tasks found.".to_string();
    }
    let mut lines = vec![format!("Tasks ({}):", tasks.len())];
    for t in tasks {
        let id = str_field(t, &["id", "taskId"]).unwrap_or("-");
        let status = str_field(t, &["status"]).unwrap_or("unknown");
        let title = str_field(t, &["title", "goal"]).unwrap_or("");
        if title.is_empty() {
            lines.push(format!("  {}  [{}]", id, status));
        } else {
            lines.push(format!("  {}  [{}]  {}", id, status, truncate(title, 72)));
        }
    }
    lines.join("\n")
}

fn format_mission(v: &Value) -> String {
    let task = v.get("task").unwrap_or(v);
    let id = str_field(task, &["id", "taskId"]).unwrap_or("-");
    let status = str_field(task, &["status"]).unwrap_or("unknown");
    let mode = str_field(task, &["mode"]).unwrap_or("-");
    let title = str_field(task, &["title", "goal"]).unwrap_or("-");
    let cwd = str_field(task, &["effectiveCwd", "cwd"]).unwrap_or("-");
    let gates = v
        .get("gates")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    format!(
        "Task: {}\nStatus: {} (mode: {})\nTitle: {}\nWorkspace: {}\nGates: {}",
        id, status, mode, title, cwd, gates
    )
}

fn format_launch(v: &Value) -> String {
    let id = str_field(v, &["taskId", "id"])
        .or_else(|| v.get("task").and_then(|t| str_field(t, &["id"])))
        .unwrap_or("-");
    let mode = str_field(v, &["mode"])
        .or_else(|| v.get("task").and_then(|t| str_field(t, &["mode"])))
        .unwrap_or("autonomy");
    let status = str_field(v, &["status"])
        .or_else(|| v.get("task").and_then(|t| str_field(t, &["status"])))
        .unwrap_or("created");
    format!("Launched task {} (mode: {}, status: {})", id, mode, status)
}

fn format_task_action(verb: &str, v: &Value) -> String {
    let id = str_field(v, &["taskId", "id"])
        .or_else(|| v.get("task").and_then(|t| str_field(t, &["id"])))
        .unwrap_or("-");
    let status = str_field(v, &["status"])
        .or_else(|| v.get("task").and_then(|t| str_field(t, &["status"])))
        .unwrap_or("ok");
    format!("{} task {} (status: {})", verb, id, status)
}

fn format_archive(v: &Value) -> String {
    let id = str_field(v, &["taskId", "id"])
        .or_else(|| v.get("task").and_then(|t| str_field(t, &["id"])))
        .unwrap_or("-");
    let archived = v.get("archived").and_then(Value::as_bool).unwrap_or(true);
    let status = str_field(v, &["status"]).unwrap_or(if archived { "archived" } else { "active" });
    if archived {
        format!("Archived task {} (status: {})", id, status)
    } else {
        format!("Restored task {} (status: {})", id, status)
    }
}

fn format_delete(v: &Value) -> String {
    let id = str_field(v, &["taskId", "id"]).unwrap_or("-");
    format!("Deleted task {}", id)
}

fn format_verify(v: &Value) -> String {
    let status = str_field(v, &["status"]).unwrap_or("unknown");
    let summary = str_field(v, &["summary"]).unwrap_or("");
    let mut out = if summary.is_empty() {
        format!("Verification: {}", status)
    } else {
        format!("Verification [{}]: {}", status, summary)
    };
    if let Some(violations) = v.get("protectedViolations").and_then(Value::as_array)
        && !violations.is_empty()
    {
        let _ = write!(out, "\nProtected path violations: {}", violations.len());
    }
    out
}

fn format_steer(v: &Value) -> String {
    let id = str_field(v, &["taskId", "id"]).unwrap_or("-");
    let status = str_field(v, &["status", "delivery"]).unwrap_or("submitted");
    format!("Submitted prompt to task {} ({})", id, status)
}

fn format_gate_list(v: &Value) -> String {
    let gates = v
        .get("gates")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if gates.is_empty() {
        return "No approval gates found.".to_string();
    }
    let mut lines = vec![format!("Gates ({}):", gates.len())];
    for g in gates {
        let id = str_field(g, &["id"]).unwrap_or("-");
        let status = str_field(g, &["status"]).unwrap_or("unknown");
        let task_id = str_field(g, &["taskId"]).unwrap_or("-");
        let title = str_field(g, &["title", "kind", "reason"]).unwrap_or("");
        lines.push(format!(
            "  {}  [{}]  task={}  {}",
            id,
            status,
            task_id,
            truncate(title, 60)
        ));
    }
    lines.join("\n")
}

fn format_gate_resolve(v: &Value) -> String {
    let id = str_field(v, &["gateId", "id"])
        .or_else(|| v.get("gate").and_then(|g| str_field(g, &["id"])))
        .unwrap_or("-");
    let choice = str_field(v, &["choice"])
        .or_else(|| {
            v.get("gate")
                .and_then(|g| str_field(g, &["resolvedChoice"]))
        })
        .unwrap_or("resolved");
    format!("Resolved gate {} (choice: {})", id, choice)
}

fn format_repo_diff(v: &Value) -> String {
    let files = v
        .get("files")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let patch = str_field(v, &["patch", "diff"]).unwrap_or("");
    if files.is_empty() && patch.trim().is_empty() {
        return "Working tree clean.".to_string();
    }
    let mut lines = Vec::new();
    if !files.is_empty() {
        lines.push(format!("Changed files ({}):", files.len()));
        for f in files {
            let path = str_field(f, &["path", "file"]).unwrap_or("-");
            let status = str_field(f, &["status", "kind"]).unwrap_or("M");
            lines.push(format!("  {}  {}", status, path));
        }
    }
    if !patch.trim().is_empty() {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(patch.trim_end().to_string());
    }
    lines.join("\n")
}

fn format_repo_path_action(verb: &str, v: &Value) -> String {
    if let Some(path) = str_field(v, &["path"]) {
        format!("{} {}", verb, path)
    } else {
        format!("{} changes.", verb)
    }
}

fn format_repo_commit(v: &Value) -> String {
    let sha = str_field(v, &["shortSha", "commitSha"]).unwrap_or("-");
    let branch = str_field(v, &["branch"]).unwrap_or("-");
    let files = v.get("committedFiles").and_then(Value::as_u64).unwrap_or(0);
    let msg = str_field(v, &["message"]).unwrap_or("");
    format!(
        "Committed {} on {} ({} file(s)): {}",
        sha,
        branch,
        files,
        truncate(msg, 72)
    )
}

fn format_repo_push(v: &Value) -> String {
    let remote = str_field(v, &["remote"]).unwrap_or("origin");
    let branch = str_field(v, &["branch"]).unwrap_or("-");
    let upstream = str_field(v, &["upstream"]).unwrap_or("");
    if upstream.is_empty() {
        format!("Pushed {} to {}", branch, remote)
    } else {
        format!("Pushed {} to {} (upstream: {})", branch, remote, upstream)
    }
}

fn format_draft_pr(v: &Value) -> String {
    let url = str_field(v, &["url"]).unwrap_or("-");
    let title = str_field(v, &["title"]).unwrap_or("");
    let num = v.get("number").and_then(Value::as_i64);
    match num {
        Some(n) if !title.is_empty() => format!("Created draft PR #{}: {} ({})", n, title, url),
        Some(n) => format!("Created draft PR #{}: {}", n, url),
        None if !title.is_empty() => format!("Created draft PR: {} ({})", title, url),
        None => format!("Created draft PR: {}", url),
    }
}

fn format_pool_list(v: &Value) -> String {
    let slots = v
        .get("slots")
        .or_else(|| v.get("items"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if slots.is_empty() {
        return "No workspace pool slots configured.".to_string();
    }
    let mut lines = vec![format!("Workspace pool ({}):", slots.len())];
    for s in slots {
        let path = str_field(s, &["path", "dir"]).unwrap_or("-");
        let status = str_field(s, &["status", "state"]).unwrap_or("idle");
        lines.push(format!("  {}  [{}]", path, status));
    }
    lines.join("\n")
}

fn format_pool_import(v: &Value) -> String {
    let count = v
        .get("imported")
        .and_then(Value::as_array)
        .map(Vec::len)
        .or_else(|| v.get("count").and_then(Value::as_u64).map(|n| n as usize))
        .unwrap_or(0);
    format!("Imported {} workspace pool slot(s).", count)
}

fn format_device_list(v: &Value) -> String {
    let devices = v
        .get("devices")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if devices.is_empty() {
        return "No devices found.".to_string();
    }
    let mut lines = vec![format!("Devices ({}):", devices.len())];
    for d in devices {
        let id = str_field(d, &["id", "udid"]).unwrap_or("-");
        let name = str_field(d, &["name"]).unwrap_or("device");
        let state = str_field(d, &["state", "status"]).unwrap_or("unknown");
        lines.push(format!("  {}  {}  [{}]", id, name, state));
    }
    lines.join("\n")
}

fn format_workflow(method: &str, v: &Value) -> String {
    match method {
        "workflow.listTemplates" => {
            let tpls = v
                .get("templates")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            if tpls.is_empty() {
                return "No workflow templates found.".to_string();
            }
            let mut lines = vec![format!("Workflow templates ({}):", tpls.len())];
            for t in tpls {
                let id = str_field(t, &["id"]).unwrap_or("-");
                let name = str_field(t, &["name", "title"]).unwrap_or("-");
                lines.push(format!("  {}  {}", id, name));
            }
            lines.join("\n")
        }
        "workflow.getGraph" => {
            let ver = v.get("graphVersion").and_then(Value::as_i64).unwrap_or(0);
            let nodes = v
                .get("nodes")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let mut lines = vec![format!(
                "Workflow graph v{} ({} node(s)):",
                ver,
                nodes.len()
            )];
            for n in nodes {
                let id = str_field(n, &["id"]).unwrap_or("-");
                let status = str_field(n, &["status"]).unwrap_or("pending");
                let title = str_field(n, &["title"]).unwrap_or("");
                lines.push(format!("  {}  [{}]  {}", id, status, title));
            }
            lines.join("\n")
        }
        "workflow.validate" => {
            let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(true);
            let errors = v
                .get("errors")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            let warnings = v
                .get("warnings")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            format!(
                "Workflow validation: {} ({} error(s), {} warning(s))",
                if ok { "OK" } else { "FAILED" },
                errors,
                warnings
            )
        }
        _ => serde_json::to_string_pretty(v).unwrap_or_default(),
    }
}

pub(in crate::cli_output) fn truncate(s: &str, max_chars: usize) -> String {
    let single_line = s.replace(['\n', '\r'], " ");
    let mut chars = single_line.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}...", collected)
    } else {
        collected
    }
}
