use super::super::{NodeRowWrite, NodeRuntimeInfo, dedup, invalid, pos_of, status_of};
use super::remove::apply_remove;
use super::update::{UpdateNodeArgs, apply_update_node};
use crate::{DomainError, GraphOp, WorkflowSpec, downstream_closure};
use std::collections::HashMap;

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_one_op<F>(
    next_spec: &mut WorkflowSpec,
    states: &mut HashMap<String, NodeRuntimeInfo>,
    op: &GraphOp,
    writes: &mut HashMap<String, NodeRowWrite>,
    write_order: &mut Vec<String>,
    record_write: &F,
    cancel_gate_node_ids: &mut Vec<String>,
    cancel_child_task_ids: &mut Vec<String>,
    cancel_running_node_ids: &mut Vec<String>,
    rewired_edges: &mut Vec<String>,
    warnings: &mut Vec<String>,
    parent_should_run: &mut bool,
) -> Result<(), DomainError>
where
    F: Fn(&mut HashMap<String, NodeRowWrite>, &mut Vec<String>, NodeRowWrite),
{
    match op {
        GraphOp::AddNode {
            node,
            insert_after,
            before,
        } => {
            let mut n = node.as_ref().clone();
            if n.id.trim().is_empty() {
                let mut k = next_spec.nodes.len() + 1;
                loop {
                    let cand = format!("node_{}", k);
                    if pos_of(next_spec, &cand).is_none() {
                        n.id = cand;
                        break;
                    }
                    k += 1;
                }
            }
            n.id = n.id.trim().to_string();
            if !n
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
                || n.id.len() > 64
            {
                return Err(invalid(format!("节点 id 含非法字符或过长: {}", n.id)));
            }
            if pos_of(next_spec, &n.id).is_some() {
                return Err(invalid(format!("节点 id 已存在: {}", n.id)));
            }
            if n.title.trim().is_empty() {
                n.title = n.id.clone();
            }
            if n.kind.trim().is_empty() {
                n.kind = "agent".into();
            }
            if n.origin.is_none() {
                n.origin = Some("human".into());
            }

            let ins_after: Vec<String> = dedup(insert_after.clone());
            let bef: Vec<String> = dedup(before.clone());
            for a in &ins_after {
                if pos_of(next_spec, a).is_none() {
                    return Err(invalid(format!("insertAfter 目标节点不存在: {}", a)));
                }
            }
            for b in &bef {
                if pos_of(next_spec, b).is_none() {
                    return Err(invalid(format!("before 目标节点不存在: {}", b)));
                }
                if b == &n.id {
                    return Err(invalid("before 不能指向新节点自身"));
                }
            }

            n.depends_on = dedup(n.depends_on.clone());
            if n.depends_on.is_empty() && !ins_after.is_empty() {
                n.depends_on = ins_after.clone();
            }
            for d in &n.depends_on {
                if pos_of(next_spec, d).is_none() {
                    return Err(invalid(format!("dependsOn 目标节点不存在: {}", d)));
                }
            }

            if !bef.is_empty() {
                for b_id in &bef {
                    let bpos = pos_of(next_spec, b_id).unwrap();
                    let cur_deps = next_spec.nodes[bpos].depends_on.clone();
                    let splice_sources: Vec<String> = if !ins_after.is_empty() {
                        cur_deps
                            .iter()
                            .filter(|d| ins_after.contains(d))
                            .cloned()
                            .collect()
                    } else {
                        n.depends_on
                            .iter()
                            .filter(|d| cur_deps.contains(d))
                            .cloned()
                            .collect()
                    };
                    let mut new_deps: Vec<String> = Vec::new();
                    if splice_sources.is_empty() {
                        new_deps = cur_deps.clone();
                        if !new_deps.contains(&n.id) {
                            new_deps.push(n.id.clone());
                        }
                    } else {
                        for d in &cur_deps {
                            if splice_sources.contains(d) {
                                if !new_deps.contains(&n.id) {
                                    new_deps.push(n.id.clone());
                                }
                            } else if !new_deps.contains(d) {
                                new_deps.push(d.clone());
                            }
                        }
                    }
                    // Ensure n depends on splice_sources (not on b) so chain is upstream -> n -> b.
                    for s in &splice_sources {
                        if !n.depends_on.contains(s) {
                            n.depends_on.push(s.clone());
                        }
                    }
                    next_spec.nodes[bpos].depends_on = dedup(new_deps);
                    for s in &splice_sources {
                        rewired_edges.push(format!(
                            "{} → {} → {}（替代原边 {} → {}）",
                            s, n.id, b_id, s, b_id
                        ));
                    }
                    if splice_sources.is_empty() {
                        rewired_edges.push(format!(
                            "{} 追加到 {} 之前（新增依赖 {} → {}）",
                            n.id, b_id, n.id, b_id
                        ));
                    }
                }
            }
            n.depends_on = dedup(n.depends_on);
            for d in &n.depends_on {
                if d == &n.id {
                    return Err(invalid(format!("节点 {} 不能依赖自身", n.id)));
                }
            }

            states.insert(
                n.id.clone(),
                NodeRuntimeInfo {
                    status: "pending".into(),
                    attempt: 0,
                    summary: String::new(),
                    child_task_id: None,
                },
            );
            record_write(
                writes,
                write_order,
                NodeRowWrite {
                    node_id: n.id.clone(),
                    title: n.title.clone(),
                    kind: n.kind.clone(),
                    status: "pending".into(),
                    summary: String::new(),
                    attempt: Some(0),
                    mark_removed: false,
                },
            );
            next_spec.nodes.push(n);
            *parent_should_run = true;
        }

        GraphOp::RemoveNode {
            node_id,
            rewire,
            force,
        } => {
            apply_remove(
                next_spec,
                states,
                node_id,
                rewire.as_deref().unwrap_or("bypass"),
                force.unwrap_or(false),
                writes,
                write_order,
                record_write,
                cancel_gate_node_ids,
                rewired_edges,
            )?;
        }

        GraphOp::CancelNode { node_id, remove } => {
            let pos = pos_of(next_spec, node_id)
                .ok_or_else(|| invalid(format!("节点不存在或已移除: {}", node_id)))?;
            let st = status_of(states, node_id);
            if st == "running" {
                if !cancel_running_node_ids.contains(node_id) {
                    cancel_running_node_ids.push(node_id.clone());
                }
                if let Some(cid) = states.get(node_id).and_then(|s| s.child_task_id.clone())
                    && !cancel_child_task_ids.contains(&cid)
                {
                    cancel_child_task_ids.push(cid);
                }
            }
            if st == "waiting_gate" && !cancel_gate_node_ids.contains(node_id) {
                cancel_gate_node_ids.push(node_id.clone());
            }
            if remove.unwrap_or(false) {
                if let Some(s) = states.get_mut(node_id) {
                    s.status = "cancelled".into();
                }
                apply_remove(
                    next_spec,
                    states,
                    node_id,
                    "bypass",
                    true,
                    writes,
                    write_order,
                    record_write,
                    cancel_gate_node_ids,
                    rewired_edges,
                )?;
            } else {
                if let Some(s) = states.get_mut(node_id) {
                    s.status = "cancelled".into();
                }
                record_write(
                    writes,
                    write_order,
                    NodeRowWrite {
                        node_id: node_id.clone(),
                        title: next_spec.nodes[pos].title.clone(),
                        kind: next_spec.nodes[pos].kind.clone(),
                        status: "cancelled".into(),
                        summary: "已人工取消该节点（可使用重跑恢复）".into(),
                        attempt: None,
                        mark_removed: false,
                    },
                );
            }
        }

        GraphOp::UpdateNode {
            node_id,
            patch,
            reset_to_pending,
        } => {
            apply_update_node(UpdateNodeArgs {
                next_spec,
                states,
                node_id,
                patch,
                reset_to_pending,
                writes,
                write_order,
                record_write,
                warnings,
                parent_should_run,
            })?;
        }

        GraphOp::SetDependencies {
            node_id,
            depends_on,
        } => {
            let pos = pos_of(next_spec, node_id)
                .ok_or_else(|| invalid(format!("节点不存在或已移除: {}", node_id)))?;
            let st = status_of(states, node_id);
            match st.as_str() {
                "running" => {
                    return Err(invalid(format!(
                        "节点 {} 正在运行，不能修改依赖关系",
                        node_id
                    )));
                }
                "waiting_gate" => {
                    return Err(invalid(format!(
                        "节点 {} 正在等待门禁裁决，请先裁决后再调整依赖",
                        node_id
                    )));
                }
                "done" | "skipped" => {
                    return Err(invalid(format!(
                        "节点 {} 已结束（{}），不能直接改依赖；请用 retryNode 重跑或 remove+add 重建",
                        node_id, st
                    )));
                }
                _ => {}
            }
            let deps = dedup(depends_on.clone());
            for d in &deps {
                if d == node_id {
                    return Err(invalid(format!("节点 {} 不能依赖自身", node_id)));
                }
                if pos_of(next_spec, d).is_none() {
                    return Err(invalid(format!("依赖节点不存在或已移除: {}", d)));
                }
            }
            next_spec.nodes[pos].depends_on = deps;
        }

        GraphOp::RetryNode {
            node_id,
            include_downstream,
        } => {
            if pos_of(next_spec, node_id).is_none() {
                return Err(invalid(format!("节点不存在或已移除: {}", node_id)));
            }
            let mut targets = vec![node_id.clone()];
            if include_downstream.unwrap_or(false) {
                targets.extend(downstream_closure(next_spec, node_id));
            }
            for tid in &targets {
                let st = status_of(states, tid);
                if st == "running" {
                    return Err(invalid(format!(
                        "节点 {} 正在运行，不能重跑；如需重启请先 cancelNode",
                        tid
                    )));
                }
            }
            for tid in &targets {
                let pos = pos_of(next_spec, tid).unwrap();
                let prev_st = status_of(states, tid);
                if prev_st == "waiting_gate" && !cancel_gate_node_ids.contains(tid) {
                    cancel_gate_node_ids.push(tid.clone());
                }
                if let Some(s) = states.get_mut(tid) {
                    s.status = "pending".into();
                }
                record_write(
                    writes,
                    write_order,
                    NodeRowWrite {
                        node_id: tid.clone(),
                        title: next_spec.nodes[pos].title.clone(),
                        kind: next_spec.nodes[pos].kind.clone(),
                        status: "pending".into(),
                        summary: if tid == node_id {
                            "已请求重跑".into()
                        } else {
                            "随上游一并重置重跑".into()
                        },
                        attempt: None,
                        mark_removed: false,
                    },
                );
            }
            *parent_should_run = true;
        }

        GraphOp::SetMaxParallel { max_parallel } => {
            if *max_parallel == 0 || *max_parallel > 16 {
                return Err(invalid("maxParallel 必须在 1..=16 之间"));
            }
            next_spec.max_parallel = Some(*max_parallel);
        }
    }
    Ok(())
}
