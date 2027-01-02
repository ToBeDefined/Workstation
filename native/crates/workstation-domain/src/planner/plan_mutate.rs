mod apply;
mod remove;
mod update;

use super::{NodeRowWrite, NodeRuntimeInfo, PlannedMutation, dedup, invalid};
use crate::patch::FieldPatch;
use crate::{DomainError, GraphOp, MobileVerifySpec, WorkflowSpec, validate_dag};
use apply::apply_one_op;
use serde::Deserialize;
use serde::de::{DeserializeOwned, Deserializer};
use std::collections::HashMap;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodePatch {
    pub title: Option<String>,
    pub kind: Option<String>,
    pub goal: Option<String>,
    pub cwd: Option<String>,
    pub driver_kind: Option<String>,
    pub isolation_mode: Option<String>,
    pub verify_commands: Option<Vec<String>>,
    pub command: Option<String>,
    pub optional: Option<bool>,
    #[serde(default, deserialize_with = "de_field_patch")]
    pub timeout_sec: Option<FieldPatch<u64>>,
    #[serde(default, deserialize_with = "de_field_patch")]
    pub mobile: Option<FieldPatch<MobileVerifySpec>>,
    pub autonomy_profile: Option<String>,
    pub protected_paths: Option<Vec<String>>,
    pub locked: Option<bool>,
    pub notes: Option<String>,
    pub auto_retry: Option<u32>,
    pub on_failure: Option<String>,
}

fn de_field_patch<'de, D, T>(d: D) -> std::result::Result<Option<FieldPatch<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    FieldPatch::<T>::deserialize(d).map(Some)
}

pub fn plan_graph_mutation(
    cur_spec: &WorkflowSpec,
    cur_rows: &HashMap<String, NodeRuntimeInfo>,
    ops: &[GraphOp],
) -> Result<PlannedMutation, DomainError> {
    if ops.is_empty() {
        return Err(invalid("ops 不能为空，至少提交一个图变更操作"));
    }
    let mut next_spec = cur_spec.clone();
    let mut states: HashMap<String, NodeRuntimeInfo> = HashMap::new();
    for n in &cur_spec.nodes {
        let base = cur_rows.get(&n.id).cloned().unwrap_or_default();
        states.insert(
            n.id.clone(),
            NodeRuntimeInfo {
                status: if base.status.is_empty() {
                    "pending".into()
                } else {
                    base.status
                },
                ..base
            },
        );
    }

    let mut writes: HashMap<String, NodeRowWrite> = HashMap::new();
    let mut write_order: Vec<String> = Vec::new();
    let mut cancel_gate_node_ids: Vec<String> = Vec::new();
    let mut cancel_child_task_ids: Vec<String> = Vec::new();
    let mut cancel_running_node_ids: Vec<String> = Vec::new();
    let mut rewired_edges: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut parent_should_run = false;

    let record_write =
        |writes: &mut HashMap<String, NodeRowWrite>, order: &mut Vec<String>, w: NodeRowWrite| {
            if !writes.contains_key(&w.node_id) {
                order.push(w.node_id.clone());
            }
            writes.insert(w.node_id.clone(), w);
        };

    for (idx, op) in ops.iter().enumerate() {
        let res = apply_one_op(
            &mut next_spec,
            &mut states,
            op,
            &mut writes,
            &mut write_order,
            &record_write,
            &mut cancel_gate_node_ids,
            &mut cancel_child_task_ids,
            &mut cancel_running_node_ids,
            &mut rewired_edges,
            &mut warnings,
            &mut parent_should_run,
        );
        if let Err(e) = res {
            let msg = e.to_string();
            let clean = msg.strip_prefix("INVALID_INPUT:").unwrap_or(&msg);
            return Err(invalid(format!("op #{}: {}", idx + 1, clean)));
        }
        let mut deduped = next_spec.clone();
        for n in &mut deduped.nodes {
            n.depends_on = dedup(n.depends_on.clone());
        }
        if let Err(e) = validate_dag(&deduped) {
            return Err(invalid(format!("op #{} 后拓扑非法: {}", idx + 1, e)));
        }
        next_spec = deduped;
    }

    next_spec.graph_version = cur_spec.graph_version.max(1) + 1;
    if next_spec.max_parallel.is_none() {
        next_spec.max_parallel = cur_spec.max_parallel;
    }

    let node_writes = write_order
        .into_iter()
        .filter_map(|id| writes.remove(&id))
        .collect();
    Ok(PlannedMutation {
        next_spec,
        node_writes,
        cancel_gate_node_ids,
        cancel_child_task_ids,
        cancel_running_node_ids,
        rewired_edges,
        warnings,
        parent_should_run,
    })
}
