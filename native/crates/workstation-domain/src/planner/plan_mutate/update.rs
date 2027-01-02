use super::super::{NodeRowWrite, NodeRuntimeInfo, invalid, pos_of, status_of};
use super::NodePatch;
use crate::{DomainError, WorkflowSpec, downstream_closure};
use std::collections::HashMap;

pub(super) struct UpdateNodeArgs<'a, F>
where
    F: Fn(&mut HashMap<String, NodeRowWrite>, &mut Vec<String>, NodeRowWrite),
{
    pub(super) next_spec: &'a mut WorkflowSpec,
    pub(super) states: &'a mut HashMap<String, NodeRuntimeInfo>,
    pub(super) node_id: &'a String,
    pub(super) patch: &'a serde_json::Value,
    pub(super) reset_to_pending: &'a Option<bool>,
    pub(super) writes: &'a mut HashMap<String, NodeRowWrite>,
    pub(super) write_order: &'a mut Vec<String>,
    pub(super) record_write: &'a F,
    pub(super) warnings: &'a mut Vec<String>,
    pub(super) parent_should_run: &'a mut bool,
}

pub(super) fn apply_update_node<F>(args: UpdateNodeArgs<'_, F>) -> Result<(), DomainError>
where
    F: Fn(&mut HashMap<String, NodeRowWrite>, &mut Vec<String>, NodeRowWrite),
{
    let UpdateNodeArgs {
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
    } = args;
    let pos = pos_of(next_spec, node_id)
        .ok_or_else(|| invalid(format!("节点不存在或已移除: {}", node_id)))?;
    let st = status_of(states, node_id);
    if st == "running" {
        return Err(invalid(format!(
            "节点 {} 正在运行，不能修改参数或依赖；请通过插话调整或先取消该节点",
            node_id
        )));
    }
    if st == "waiting_gate" {
        return Err(invalid(format!(
            "节点 {} 正在等待门禁裁决，请先裁决或重跑该节点",
            node_id
        )));
    }
    if patch.get("dependsOn").is_some() {
        return Err(invalid(format!(
            "修改节点 {} 依赖请使用 setDependencies 操作",
            node_id
        )));
    }
    let p: NodePatch = serde_json::from_value(patch.clone())
        .map_err(|e| invalid(format!("updateNode.patch 格式错误: {}", e)))?;
    let has_mobile_change = p
        .mobile
        .as_ref()
        .map(|fp| fp.is_mutation())
        .unwrap_or(false);
    let has_timeout_change = p
        .timeout_sec
        .as_ref()
        .map(|fp| fp.is_mutation())
        .unwrap_or(false);
    let has_param_change = p.title.is_some()
        || p.kind.is_some()
        || p.goal.is_some()
        || p.cwd.is_some()
        || p.driver_kind.is_some()
        || p.isolation_mode.is_some()
        || p.verify_commands.is_some()
        || p.command.is_some()
        || p.optional.is_some()
        || has_timeout_change
        || p.autonomy_profile.is_some()
        || p.protected_paths.is_some()
        || p.notes.is_some()
        || p.auto_retry.is_some()
        || p.on_failure.is_some()
        || has_mobile_change;

    let is_done_like = matches!(st.as_str(), "done" | "skipped");
    if is_done_like && has_param_change && !reset_to_pending.unwrap_or(false) {
        return Err(invalid(format!(
            "节点 {} 已完成（{}），修改参数需显式传 resetToPending=true 或改用 retryNode",
            node_id, st
        )));
    }

    let n = &mut next_spec.nodes[pos];
    if let Some(v) = p.title {
        n.title = v;
    }
    if let Some(v) = p.kind {
        if !crate::graph::valid_node_kind(&v) {
            return Err(invalid(format!(
                "kind 必须是 {}/gate，收到 {}",
                crate::graph::EXECUTABLE_NODE_KINDS.join("/"),
                v
            )));
        }
        n.kind = v;
    }
    if let Some(v) = p.goal {
        n.goal = if v.trim().is_empty() { None } else { Some(v) };
    }
    if let Some(v) = p.cwd {
        n.cwd = if v.trim().is_empty() { None } else { Some(v) };
    }
    if let Some(v) = p.driver_kind {
        n.driver_kind = if v.trim().is_empty() { None } else { Some(v) };
    }
    if let Some(v) = p.isolation_mode {
        n.isolation_mode = if v.trim().is_empty() { None } else { Some(v) };
    }
    if let Some(v) = p.verify_commands {
        n.verify_commands = v;
    }
    if let Some(v) = p.command {
        n.command = if v.trim().is_empty() { None } else { Some(v) };
    }
    if let Some(v) = p.optional {
        n.optional = Some(v);
    }
    if let Some(fp) = p.timeout_sec {
        fp.apply_to(&mut n.timeout_sec);
        if let Some(t) = n.timeout_sec {
            n.timeout_sec = Some(t.clamp(10, 4 * 60 * 60));
        }
    }
    if let Some(v) = p.autonomy_profile {
        n.autonomy_profile = if v.trim().is_empty() { None } else { Some(v) };
    }
    if let Some(v) = p.protected_paths {
        n.protected_paths = v;
    }
    if let Some(v) = p.locked {
        n.locked = Some(v);
    }
    if let Some(v) = p.notes {
        n.notes = if v.trim().is_empty() { None } else { Some(v) };
    }
    if let Some(v) = p.auto_retry {
        n.auto_retry = Some(v.min(5));
    }
    if let Some(v) = p.on_failure {
        n.on_failure = if v.trim().is_empty() {
            None
        } else {
            if !matches!(v.as_str(), "gate" | "skip" | "fail") {
                return Err(invalid(format!(
                    "onFailure 必须是 gate/skip/fail，收到 {}",
                    v
                )));
            }
            Some(v)
        };
    }
    if let Some(fp) = p.mobile {
        fp.apply_to(&mut n.mobile);
    }

    if (is_done_like && reset_to_pending.unwrap_or(false))
        || (has_param_change
            && matches!(st.as_str(), "failed" | "cancelled")
            && reset_to_pending.unwrap_or(false))
    {
        if let Some(s) = states.get_mut(node_id) {
            s.status = "pending".into();
        }
        record_write(
            writes,
            write_order,
            NodeRowWrite {
                node_id: node_id.clone(),
                title: n.title.clone(),
                kind: n.kind.clone(),
                status: "pending".into(),
                summary: "参数已更新，等待重新执行".into(),
                attempt: None,
                mark_removed: false,
            },
        );
        let downs = downstream_closure(next_spec, node_id);
        for d in downs {
            if status_of(states, &d) == "done" {
                warnings.push(format!("下游节点 {} 已完成，本次不会自动重跑；如需连带重跑请追加 retryNode(includeDownstream=true)", d));
            }
        }
        *parent_should_run = true;
    }

    Ok(())
}
