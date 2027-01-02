use super::*;
use serde_json::json;
use std::collections::HashMap;
use workstation_domain::{WorkflowNodeSpec, WorkflowSpec};

fn sample_node(id: &str, kind: &str) -> WorkflowNodeSpec {
    WorkflowNodeSpec {
        id: id.into(),
        title: format!("Node {}", id),
        kind: kind.into(),
        goal: None,
        cwd: None,
        driver_kind: None,
        isolation_mode: None,
        verify_commands: Vec::new(),
        command: None,
        mobile: None,
        depends_on: Vec::new(),
        optional: None,
        timeout_sec: None,
        autonomy_profile: None,
        protected_paths: Vec::new(),
        locked: None,
        origin: None,
        notes: None,
        auto_retry: None,
        on_failure: None,
    }
}

#[test]
fn failure_policy_handles_auto_retry_skip_fail_and_gate() {
    let mut n = sample_node("n1", "command");
    n.auto_retry = Some(2);
    assert!(matches!(
        decide_node_failure_policy(&n, 1, "flaky", false),
        NodeFailureDecision::AutoRetry {
            max_auto_retry: 2,
            ..
        }
    ));
    assert!(matches!(
        decide_node_failure_policy(&n, 3, "still failing", false),
        NodeFailureDecision::OpenFailureGate {
            risk_class: "high",
            ..
        }
    ));

    n.auto_retry = None;
    n.optional = Some(true);
    assert!(matches!(
        decide_node_failure_policy(&n, 1, "opt fail", false),
        NodeFailureDecision::SkipByPolicy { optional: true, .. }
    ));

    n.on_failure = Some("fail".into());
    assert!(matches!(
        decide_node_failure_policy(&n, 1, "fatal", false),
        NodeFailureDecision::TerminateWorkflow { .. }
    ));

    n.on_failure = Some("gate".into());
    assert!(matches!(
        decide_node_failure_policy(&n, 1, "busy", true),
        NodeFailureDecision::OpenFailureGate {
            risk_class: "medium",
            ..
        }
    ));
}

#[test]
fn gate_resolution_decisions_cover_approval_failure_and_budget() {
    assert_eq!(
        decide_workflow_gate_resolution("workflow_approval", "approve", "A", "", 0.0),
        WorkflowGateAction::ApproveNode
    );
    assert_eq!(
        decide_workflow_gate_resolution("workflow_approval", "skip_node", "A", "", 0.0),
        WorkflowGateAction::SkipApprovalNode
    );
    assert!(matches!(
        decide_workflow_gate_resolution("workflow_approval", "reject", "A", "prev", 0.0),
        WorkflowGateAction::RejectApprovalNode { .. }
    ));
    assert_eq!(
        decide_workflow_gate_resolution("workflow_node_failed", "retry_node", "A", "", 0.0),
        WorkflowGateAction::RetryFailedNode
    );
    assert_eq!(
        decide_workflow_gate_resolution("workflow_node_failed", "abort", "A", "", 0.0),
        WorkflowGateAction::AbortWorkflow {
            record_consumed_event: true
        }
    );
    assert_eq!(
        decide_workflow_gate_resolution("budget", "continue_more", "", "", 10.0),
        WorkflowGateAction::IncreaseBudget {
            next_budget_usd: 20.0
        }
    );
    assert_eq!(
        decide_workflow_gate_resolution("budget", "continue_more", "", "", 0.0),
        WorkflowGateAction::IncreaseBudget {
            next_budget_usd: 5.0
        }
    );
}

#[test]
fn scheduling_readiness_and_completion_check_work() {
    let a = sample_node("a", "command");
    let mut b = sample_node("b", "command");
    b.depends_on = vec!["a".into()];
    let spec = WorkflowSpec {
        name: Some("s".into()),
        max_parallel: Some(2),
        nodes: vec![a.clone(), b.clone()],
        graph_version: 1,
    };

    let mut status_map = HashMap::new();
    status_map.insert("a".into(), ("pending".into(), 0));
    status_map.insert("b".into(), ("pending".into(), 0));
    assert!(is_node_ready_to_schedule(&a, false, &status_map));
    assert!(!is_node_ready_to_schedule(&a, true, &status_map));
    assert!(!is_node_ready_to_schedule(&b, false, &status_map));

    status_map.insert("a".into(), ("done".into(), 1));
    assert!(is_node_ready_to_schedule(&b, false, &status_map));

    let rows_done = vec![
        json!({ "nodeId": "a", "status": "done" }),
        json!({ "nodeId": "b", "status": "skipped" }),
    ];
    assert!(should_mark_workflow_done(&spec, &rows_done, 0, false));
    assert!(!should_mark_workflow_done(&spec, &rows_done, 1, false));
    assert!(!should_mark_workflow_done(&spec, &rows_done, 0, true));
}

#[test]
fn parent_workflow_status_transitions() {
    assert_eq!(
        compute_parent_workflow_status("running", true),
        Some("waiting_gate")
    );
    assert_eq!(compute_parent_workflow_status("done", true), None);
    assert_eq!(
        compute_parent_workflow_status("waiting_gate", false),
        Some("running")
    );
    assert_eq!(
        compute_parent_workflow_status("ready", false),
        Some("running")
    );
    assert_eq!(compute_parent_workflow_status("running", false), None);
}

#[test]
fn build_agent_node_goal_includes_sections_and_interpolation() {
    let mut n = sample_node("n1", "agent");
    n.goal = Some("Implement {{node.id}} in {{task.cwd}}".into());
    n.notes = Some("Verify {{node.title}}".into());
    let out = build_agent_node_goal(&n, "Ship v2", "/repo", 2, "prev err", "- up: ok", "be fast");
    assert!(out.contains("Implement n1 in /repo"));
    assert!(out.contains("Ship v2"));
    assert!(out.contains("Verify Node n1"));
    assert!(out.contains("prev err"));
    assert!(out.contains("- up: ok"));
    assert!(out.contains("be fast"));
}
