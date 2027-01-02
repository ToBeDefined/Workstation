mod decision;
mod merge;
mod validation;

#[cfg(test)]
mod tests;

pub use decision::{
    NodeFailureDecision, WorkflowGateAction, build_workflow_facts, compute_parent_workflow_status,
    compute_parent_workflow_task_status, decide_node_failure_policy,
    decide_workflow_gate_resolution, is_node_ready_to_schedule, should_mark_workflow_done,
};
pub use merge::{
    build_agent_node_goal, build_plan_work_units, complete_layout, interpolate_text,
    is_child_hold_status, merge_workflow_nodes, merge_workflow_nodes_dtos,
    merge_workflow_nodes_with_children, node_kind_label, row_is_terminal, union_strings,
};
pub use validation::{ValidateContext, preflight_template_errors, validate_workflow_spec_with_cwd};
