use serde_json::Value;
use std::collections::HashMap;
use workstation_domain::model::truncate_chars;
use workstation_domain::{
    NodeRunState, TaskStatus, WorkflowFacts, WorkflowNodeSpec, WorkflowSpec, derive_workflow_status,
};
use workstation_protocol::GateChoice;

use super::merge::row_is_terminal;

#[derive(Debug, Clone, PartialEq)]
pub enum NodeFailureDecision {
    AutoRetry {
        max_auto_retry: i64,
        message: String,
    },
    SkipByPolicy {
        optional: bool,
        message: String,
    },
    TerminateWorkflow {
        reason: String,
    },
    OpenFailureGate {
        title: String,
        risk_class: &'static str,
        choices: Vec<GateChoice>,
    },
}

pub fn decide_node_failure_policy(
    node: &WorkflowNodeSpec,
    attempt: i64,
    summary: &str,
    infra_busy: bool,
) -> NodeFailureDecision {
    let auto_retry = node.auto_retry.unwrap_or(0).min(5) as i64;
    if auto_retry > 0 && attempt <= auto_retry {
        let message = format!(
            "自动重试 {}/{}（上次未通过）：{}",
            attempt,
            auto_retry,
            truncate_chars(summary, 700)
        );
        return NodeFailureDecision::AutoRetry {
            max_auto_retry: auto_retry,
            message,
        };
    }

    let policy = node
        .on_failure
        .as_deref()
        .unwrap_or(if node.optional.unwrap_or(false) {
            "skip"
        } else {
            "gate"
        });
    match policy {
        "skip" => {
            let label = if node.optional.unwrap_or(false) && node.on_failure.is_none() {
                format!("可选节点未通过已跳过: {}", summary)
            } else {
                format!("按失败策略跳过未通过节点: {}", summary)
            };
            NodeFailureDecision::SkipByPolicy {
                optional: node.optional.unwrap_or(false),
                message: truncate_chars(&label, 1400),
            }
        }
        "fail" => NodeFailureDecision::TerminateWorkflow {
            reason: format!(
                "节点「{}」未通过（onFailure=fail）：{}",
                node.title,
                truncate_chars(summary, 800)
            ),
        },
        _ => {
            let title = if infra_busy {
                format!("节点「{}」因资源占用暂停", node.title)
            } else {
                format!("节点「{}」执行失败", node.title)
            };
            let choices = vec![
                GateChoice {
                    id: "retry_node".into(),
                    label: "重试此节点".into(),
                    rule_prefixes: Vec::new(),
                },
                GateChoice {
                    id: "skip_node".into(),
                    label: "人工跳过并继续下游".into(),
                    rule_prefixes: Vec::new(),
                },
                GateChoice {
                    id: "fail_workflow".into(),
                    label: "标记失败并终止工作流".into(),
                    rule_prefixes: Vec::new(),
                },
                GateChoice {
                    id: "abort".into(),
                    label: "取消整个工作流".into(),
                    rule_prefixes: Vec::new(),
                },
            ];
            NodeFailureDecision::OpenFailureGate {
                title,
                risk_class: if infra_busy { "medium" } else { "high" },
                choices,
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum WorkflowGateAction {
    ApproveNode,
    SkipApprovalNode,
    RejectApprovalNode {
        node_summary: String,
        workflow_reason: String,
    },
    RetryFailedNode,
    SkipFailedNode,
    FailWorkflowFromNode {
        workflow_reason: String,
    },
    AbortWorkflow {
        record_consumed_event: bool,
    },
    IncreaseBudget {
        next_budget_usd: f64,
    },
    Ignore,
}

pub fn decide_workflow_gate_resolution(
    gate_kind: &str,
    choice: &str,
    node_title: &str,
    prev_summary: &str,
    current_budget: f64,
) -> WorkflowGateAction {
    match gate_kind {
        "workflow_approval" => match choice {
            "approve" => WorkflowGateAction::ApproveNode,
            "skip_node" => WorkflowGateAction::SkipApprovalNode,
            "reject" => WorkflowGateAction::RejectApprovalNode {
                node_summary: format!(
                    "审批被驳回（原说明：{}）",
                    truncate_chars(prev_summary, 200)
                ),
                workflow_reason: format!("审批门禁「{}」被人工驳回", node_title),
            },
            _ => WorkflowGateAction::Ignore,
        },
        "workflow_node_failed" => match choice {
            "retry_node" => WorkflowGateAction::RetryFailedNode,
            "skip_node" => WorkflowGateAction::SkipFailedNode,
            "fail_workflow" => WorkflowGateAction::FailWorkflowFromNode {
                workflow_reason: format!(
                    "节点「{}」未通过，人工选择标记失败并终止工作流",
                    node_title
                ),
            },
            "abort" => WorkflowGateAction::AbortWorkflow {
                record_consumed_event: true,
            },
            _ => WorkflowGateAction::Ignore,
        },
        "budget" => match choice {
            "continue_more" => {
                let next_budget_usd = (current_budget
                    + if current_budget > 0.0 {
                        current_budget
                    } else {
                        5.0
                    })
                .max(1.0);
                WorkflowGateAction::IncreaseBudget { next_budget_usd }
            }
            "abort" => WorkflowGateAction::AbortWorkflow {
                record_consumed_event: false,
            },
            _ => WorkflowGateAction::Ignore,
        },
        _ => WorkflowGateAction::Ignore,
    }
}

pub fn compute_parent_workflow_status(
    current_status: &str,
    has_open_gates: bool,
) -> Option<&'static str> {
    compute_parent_workflow_task_status(current_status, has_open_gates).map(|st| st.as_str())
}

pub fn compute_parent_workflow_task_status(
    current_status: &str,
    has_open_gates: bool,
) -> Option<TaskStatus> {
    if has_open_gates
        && current_status != "waiting_gate"
        && !matches!(current_status, "cancelled" | "done" | "failed")
    {
        Some(TaskStatus::WaitingGate)
    } else if !has_open_gates && matches!(current_status, "waiting_gate" | "ready") {
        Some(TaskStatus::Running)
    } else {
        None
    }
}

pub fn is_node_ready_to_schedule(
    node: &WorkflowNodeSpec,
    is_running: bool,
    status_map: &HashMap<String, (String, i64)>,
) -> bool {
    if is_running {
        return false;
    }
    let cur_st = status_map
        .get(&node.id)
        .map(|x| x.0.as_str())
        .unwrap_or("pending");
    if cur_st != "pending" {
        return false;
    }
    node.depends_on.iter().all(|d| {
        matches!(
            status_map.get(d).map(|x| x.0.as_str()),
            Some("done") | Some("skipped")
        )
    })
}

pub fn build_workflow_facts(
    spec: &WorkflowSpec,
    rows: &[Value],
    running_count: usize,
    has_open_gate: bool,
) -> WorkflowFacts {
    let mut facts = WorkflowFacts {
        active_executing_nodes: running_count,
        open_gate_count: if has_open_gate { 1 } else { 0 },
        loop_running: true,
        ..Default::default()
    };
    for n in &spec.nodes {
        let st_str = rows
            .iter()
            .find(|r| r.get("nodeId").and_then(Value::as_str) == Some(n.id.as_str()))
            .and_then(|r| r.get("status").and_then(Value::as_str))
            .unwrap_or("pending");
        facts
            .node_states
            .insert(n.id.clone(), NodeRunState::from_status(st_str));
    }
    facts
}

pub fn should_mark_workflow_done(
    spec: &WorkflowSpec,
    rows: &[Value],
    running_count: usize,
    has_open_gate: bool,
) -> bool {
    let all_nodes_terminal =
        !spec.nodes.is_empty() && spec.nodes.iter().all(|n| row_is_terminal(rows, &n.id));
    if !all_nodes_terminal {
        return false;
    }
    let facts = build_workflow_facts(spec, rows, running_count, has_open_gate);
    derive_workflow_status(&facts) == TaskStatus::Done
}
