use super::super::{NodeRowWrite, NodeRuntimeInfo, dedup, invalid, pos_of, status_of};
use crate::{DomainError, WorkflowSpec};
use std::collections::HashMap;

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_remove<F>(
    next_spec: &mut WorkflowSpec,
    states: &mut HashMap<String, NodeRuntimeInfo>,
    node_id: &str,
    rewire: &str,
    force: bool,
    writes: &mut HashMap<String, NodeRowWrite>,
    write_order: &mut Vec<String>,
    record_write: &F,
    cancel_gate_node_ids: &mut Vec<String>,
    rewired_edges: &mut Vec<String>,
) -> Result<(), DomainError>
where
    F: Fn(&mut HashMap<String, NodeRowWrite>, &mut Vec<String>, NodeRowWrite),
{
    let pos = pos_of(next_spec, node_id)
        .ok_or_else(|| invalid(format!("节点不存在或已移除: {}", node_id)))?;
    if !matches!(rewire, "bypass" | "detach" | "error") {
        return Err(invalid(format!(
            "rewire 必须是 bypass/detach/error，收到 {}",
            rewire
        )));
    }
    let removed_node = next_spec.nodes[pos].clone();
    if removed_node.locked.unwrap_or(false) && !force {
        return Err(invalid(format!(
            "节点 {} 标记为 locked（关键锚点），需 force=true 才能移除",
            node_id
        )));
    }
    let st = status_of(states, node_id);
    if st == "running" {
        return Err(invalid(format!(
            "节点 {} 正在运行，不能直接移除；请先使用 cancelNode 或 cancelNode(remove=true)",
            node_id
        )));
    }
    if st == "waiting_gate" && !cancel_gate_node_ids.contains(&node_id.to_string()) {
        cancel_gate_node_ids.push(node_id.to_string());
    }

    let dependents: Vec<String> = next_spec
        .nodes
        .iter()
        .filter(|n| n.id != node_id && n.depends_on.iter().any(|d| d == node_id))
        .map(|n| n.id.clone())
        .collect();
    if rewire == "error" && !dependents.is_empty() {
        return Err(invalid(format!(
            "节点 {} 仍有下游依赖 {:?}，rewire=error 拒绝移除",
            node_id, dependents
        )));
    }

    let removed_deps: Vec<String> = removed_node
        .depends_on
        .iter()
        .filter(|d| pos_of(next_spec, d).is_some() && d.as_str() != node_id)
        .cloned()
        .collect();
    for dep_id in &dependents {
        let dp = pos_of(next_spec, dep_id).unwrap();
        if rewire == "bypass" {
            let old = next_spec.nodes[dp].depends_on.clone();
            let mut nd: Vec<String> = Vec::new();
            for d in old {
                if d == node_id {
                    for u in &removed_deps {
                        if !nd.contains(u) && u != dep_id {
                            nd.push(u.clone());
                        }
                    }
                    if removed_deps.is_empty() {
                        rewired_edges.push(format!(
                            "{} 解除对 {} 的依赖（{} 无上游）",
                            dep_id, node_id, node_id
                        ));
                    } else {
                        for u in &removed_deps {
                            rewired_edges
                                .push(format!("{} → {}（绕过已移除的 {}）", u, dep_id, node_id));
                        }
                    }
                } else if !nd.contains(&d) {
                    nd.push(d);
                }
            }
            next_spec.nodes[dp].depends_on = dedup(nd);
        } else if rewire == "detach" {
            next_spec.nodes[dp].depends_on.retain(|d| d != node_id);
            rewired_edges.push(format!("{} 断开对已移除节点 {} 的依赖", dep_id, node_id));
        }
    }

    next_spec.nodes.remove(pos);
    states.remove(node_id);
    record_write(
        writes,
        write_order,
        NodeRowWrite {
            node_id: node_id.to_string(),
            title: removed_node.title,
            kind: removed_node.kind,
            status: "removed".into(),
            summary: "已人工从工作流移除（子任务与历史记录保留）".into(),
            attempt: None,
            mark_removed: true,
        },
    );

    if next_spec.nodes.is_empty() {
        return Err(invalid(
            "工作流至少需要保留 1 个节点；如需整体结束请取消任务",
        ));
    }
    Ok(())
}
