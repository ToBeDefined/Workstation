use serde_json::{Value, json};
use std::collections::HashMap;
use workstation_domain::model::truncate_chars;
use workstation_domain::{WorkflowNodeSpec, WorkflowSpec, topo_layers};
use workstation_protocol::{NodeViewDto, NodeViewRuntime, build_node_view_dto};

fn finite_num(val: Option<&Value>, fallback: f64, min: f64, max: f64) -> f64 {
    val.and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map(|n| n.clamp(min, max))
        .unwrap_or(fallback)
}

/// Build a complete layout JSON: keeps existing coordinates for surviving nodes, fills sensible
/// layer-based coordinates for nodes without saved positions, and drops stale node keys.
pub fn complete_layout(layout: Option<&Value>, spec: &WorkflowSpec) -> Value {
    let layers = topo_layers(spec);
    let mut nodes_obj = serde_json::Map::new();
    let empty_nodes = Value::Object(serde_json::Map::new());
    let saved_nodes = layout.and_then(|l| l.get("nodes")).unwrap_or(&empty_nodes);

    for (li, layer_ids) in layers.iter().enumerate() {
        for (ii, id) in layer_ids.iter().enumerate() {
            let default_x = 40.0 + (li as f64) * 276.0;
            let default_y = 48.0 + (ii as f64) * 150.0;
            let pos = saved_nodes.get(id);
            let x = finite_num(pos.and_then(|p| p.get("x")), default_x, -20000.0, 20000.0);
            let y = finite_num(pos.and_then(|p| p.get("y")), default_y, -20000.0, 20000.0);
            nodes_obj.insert(id.clone(), json!({ "x": x, "y": y }));
        }
    }

    let pan_x = finite_num(
        layout.and_then(|l| l.get("panX")),
        24.0,
        -1_000_000.0,
        1_000_000.0,
    );
    let pan_y = finite_num(
        layout.and_then(|l| l.get("panY")),
        24.0,
        -1_000_000.0,
        1_000_000.0,
    );
    let zoom = finite_num(layout.and_then(|l| l.get("zoom")), 1.0, 0.5, 2.0);
    json!({ "nodes": nodes_obj, "panX": pan_x, "panY": pan_y, "zoom": zoom })
}

pub fn node_kind_label(kind: &str) -> &'static str {
    match kind {
        "agent" => "智能体实现",
        "command" => "命令验证",
        "mobile" => "移动端验收",
        "gate" => "人工审批门禁",
        _ => "节点",
    }
}

pub fn interpolate_text(
    text: &str,
    goal: &str,
    cwd: &str,
    node_id: &str,
    node_title: &str,
) -> String {
    text.replace("{{goal}}", goal)
        .replace("{{task.goal}}", goal)
        .replace("{{task.cwd}}", cwd)
        .replace("{{node.id}}", node_id)
        .replace("{{node.title}}", node_title)
}

pub fn union_strings(a: &[String], b: &[String]) -> Vec<String> {
    let mut out = a.to_vec();
    for x in b {
        if !x.trim().is_empty() && !out.contains(x) {
            out.push(x.clone());
        }
    }
    out
}

pub fn merge_workflow_nodes(spec: &WorkflowSpec, runtime_rows: &[Value]) -> Vec<Value> {
    merge_workflow_nodes_with_children(spec, runtime_rows, &HashMap::new())
}

pub fn merge_workflow_nodes_dtos(
    spec: &WorkflowSpec,
    runtime_rows: &[Value],
    child_map: &HashMap<String, (String, i64)>,
) -> Vec<NodeViewDto> {
    spec.nodes
        .iter()
        .map(|n| {
            let row = runtime_rows
                .iter()
                .find(|r| r.get("nodeId").and_then(Value::as_str) == Some(n.id.as_str()));
            let status = row
                .and_then(|r| r.get("status").and_then(Value::as_str))
                .unwrap_or("pending")
                .to_string();
            let child_tid: Option<String> = row
                .and_then(|r| r.get("childTaskId").and_then(Value::as_str))
                .map(|s| s.to_string());
            let child_info = child_tid.as_deref().and_then(|cid| child_map.get(cid));
            let child_status = child_info.map(|c| c.0.clone());
            let child_open_gates = child_info.map(|c| c.1).unwrap_or(0);
            let blocked_by_child_gate = status == "running"
                && (child_status.as_deref() == Some("waiting_gate") || child_open_gates > 0);
            build_node_view_dto(
                n,
                node_kind_label(&n.kind),
                NodeViewRuntime {
                    status,
                    child_task_id: child_tid,
                    child_status,
                    child_open_gates,
                    blocked_by_child_gate,
                    attempt: row
                        .and_then(|r| r.get("attempt").and_then(Value::as_i64))
                        .unwrap_or(0),
                    summary: row
                        .and_then(|r| r.get("summary").and_then(Value::as_str))
                        .unwrap_or("")
                        .to_string(),
                    updated_at: row
                        .and_then(|r| r.get("updatedAt").and_then(Value::as_i64))
                        .unwrap_or(0),
                },
            )
        })
        .collect()
}

pub fn merge_workflow_nodes_with_children(
    spec: &WorkflowSpec,
    runtime_rows: &[Value],
    child_map: &HashMap<String, (String, i64)>,
) -> Vec<Value> {
    merge_workflow_nodes_dtos(spec, runtime_rows, child_map)
        .into_iter()
        .filter_map(|d| serde_json::to_value(d).ok())
        .collect()
}

pub fn is_child_hold_status(status: &str) -> bool {
    matches!(
        status,
        "waiting_gate" | "budget_exhausted" | "stagnated" | "paused"
    )
}

pub fn row_is_terminal(rows: &[Value], node_id: &str) -> bool {
    rows.iter()
        .find(|r| r.get("nodeId").and_then(Value::as_str) == Some(node_id))
        .and_then(|r| r.get("status").and_then(Value::as_str))
        .map(|s| matches!(s, "done" | "skipped"))
        .unwrap_or(false)
}

pub fn build_plan_work_units(spec: &WorkflowSpec, rows: &[Value]) -> Vec<(String, String, String)> {
    spec.nodes
        .iter()
        .map(|n| {
            let st = rows
                .iter()
                .find(|r| r.get("nodeId").and_then(Value::as_str) == Some(n.id.as_str()))
                .and_then(|r| r.get("status").and_then(Value::as_str))
                .unwrap_or("pending");
            let mapped = match st {
                "done" | "skipped" => "done",
                "running" | "waiting_gate" => "running",
                _ => "pending",
            };
            (
                format!("wfnode_{}", n.id),
                format!("{} [{}]", n.title, node_kind_label(&n.kind)),
                mapped.to_string(),
            )
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub fn build_agent_node_goal(
    node: &WorkflowNodeSpec,
    parent_objective: &str,
    base_cwd: &str,
    attempt: i64,
    prev_summary: &str,
    upstream_md: &str,
    directives_md: &str,
) -> String {
    let raw_goal = if node.goal.as_deref().unwrap_or("").trim().is_empty() {
        format!(
            "完成工作流节点「{}」\n\n请基于当前工作区最新代码状态推进实现并完成交付。",
            node.title
        )
    } else {
        node.goal.clone().unwrap()
    };
    let mut base_goal =
        interpolate_text(&raw_goal, parent_objective, base_cwd, &node.id, &node.title);
    if !parent_objective.trim().is_empty() && !base_goal.contains(parent_objective.trim()) {
        base_goal.push_str(&format!(
            "\n\n## 父工作流总目标（本节点是其组成部分，交付需服务于整体目标）\n{}",
            truncate_chars(parent_objective, 1500)
        ));
    }
    if let Some(notes) = node.notes.as_deref().filter(|s| !s.trim().is_empty()) {
        let interpolated_notes =
            interpolate_text(notes, parent_objective, base_cwd, &node.id, &node.title);
        base_goal.push_str(&format!(
            "\n\n## 本节点编排备注与验收要点\n{}",
            truncate_chars(&interpolated_notes, 2000)
        ));
    }
    if attempt > 1 && !prev_summary.trim().is_empty() {
        base_goal.push_str(&format!(
            "\n\n## 上一轮本节点尝试未通过原因（请务必分析并避免重蹈覆辙）\n{}",
            truncate_chars(prev_summary, 2500)
        ));
    }
    if !upstream_md.trim().is_empty() {
        base_goal.push_str(&format!(
            "\n\n## 上游节点交付摘要（已验证结论，避免重复摸索）\n{}",
            truncate_chars(upstream_md, 7000)
        ));
    }
    if !directives_md.trim().is_empty() {
        base_goal.push_str(&format!(
            "\n\n## 用户在编排过程中的补充指令（优先参考）\n{}",
            truncate_chars(directives_md, 3000)
        ));
    }
    base_goal.push_str(
        "\n\n(注：你是父工作流的子任务节点，与同一集成工作区的上下游节点共享代码成果；只负责本节点职责并通过独立验收。)",
    );
    base_goal
}
