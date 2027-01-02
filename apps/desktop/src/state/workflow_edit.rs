use super::*;
use std::collections::HashSet;

pub fn parse_dep_list(list: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in list.split(',') {
        let t = part.trim();
        if !t.is_empty() && !out.iter().any(|x| x == t) {
            out.push(t.to_string());
        }
    }
    out
}

pub fn toggle_dep_in_list(list: &str, id: &str) -> String {
    let target = id.trim();
    if target.is_empty() {
        return parse_dep_list(list).join(",");
    }
    let mut deps = parse_dep_list(list);
    if let Some(pos) = deps.iter().position(|x| x == target) {
        deps.remove(pos);
    } else {
        deps.push(target.to_string());
    }
    deps.join(",")
}

fn deps_eq_unordered(a: &[String], b: &[String]) -> bool {
    let sa: HashSet<&str> = a.iter().map(|s| s.as_str()).collect();
    let sb: HashSet<&str> = b.iter().map(|s| s.as_str()).collect();
    sa == sb
}

pub fn node_status_zh(status: &str) -> String {
    match status {
        "pending" => "待执行".to_string(),
        "waiting_gate" => "待门禁裁决".to_string(),
        "skipped" => "已跳过".to_string(),
        "removed" => "已移除".to_string(),
        other => status_label_zh(other),
    }
}

pub fn remove_bypass_preview(nodes: &[NodeViewDto], remove_id: &str) -> String {
    let Some(target) = nodes
        .iter()
        .find(|n| n.node_id == remove_id || n.id == remove_id)
    else {
        return "目标节点已不在当前图中，关闭后刷新即可。".to_string();
    };
    let mut lines = Vec::new();
    lines.push(format!("• 移除「{}」（{}）", target.title, target.node_id));
    let ups: Vec<String> = target
        .depends_on
        .iter()
        .filter(|u| {
            nodes
                .iter()
                .any(|n| &n.node_id == *u && n.node_id != remove_id)
        })
        .cloned()
        .collect();
    let mut affected = 0usize;
    for n in nodes {
        if n.node_id == remove_id {
            continue;
        }
        if !n.depends_on.iter().any(|d| d == remove_id) {
            continue;
        }
        affected += 1;
        let mut nd: Vec<String> = Vec::new();
        for d in &n.depends_on {
            if d == remove_id {
                for u in &ups {
                    if !nd.contains(u) && u != &n.node_id {
                        nd.push(u.clone());
                    }
                }
            } else if !nd.contains(d) {
                nd.push(d.clone());
            }
        }
        let dep_txt = if nd.is_empty() {
            "无（转为并行起点）".to_string()
        } else {
            nd.join("、")
        };
        lines.push(format!("• {} 的新依赖将变为：{}", n.title, dep_txt));
    }
    if affected == 0 {
        lines.push("• 当前没有其他节点依赖它，移除后不影响下游接线。".to_string());
    }
    lines.push("• 采用 bypass 自动接线；历史子任务与运行记录保留可追溯（软删除）。".to_string());
    lines.join("\n")
}

mod store;

#[cfg(test)]
mod tests {
    use super::*;

    fn n(id: &str, deps: &[&str]) -> NodeViewDto {
        NodeViewDto {
            node_id: id.to_string(),
            id: id.to_string(),
            title: format!("节点{}", id),
            depends_on: deps.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn toggle_dep_adds_removes_and_dedups() {
        assert_eq!(toggle_dep_in_list("", "a"), "a");
        assert_eq!(toggle_dep_in_list("a", "b"), "a,b");
        assert_eq!(toggle_dep_in_list("a,b", "a"), "b");
        assert_eq!(toggle_dep_in_list(" a, a , b ", "c"), "a,b,c");
    }

    #[test]
    fn bypass_preview_describes_rewire_for_dependents() {
        let nodes = vec![n("root", &[]), n("mid", &["root"]), n("tail", &["mid"])];
        let p = remove_bypass_preview(&nodes, "mid");
        assert!(p.contains("节点mid"));
        assert!(
            p.contains("节点tail 的新依赖将变为：root"),
            "preview text: {}",
            p
        );
        assert!(p.contains("bypass"));

        let p_root = remove_bypass_preview(&nodes, "root");
        assert!(
            p_root.contains("节点mid 的新依赖将变为：无（转为并行起点）"),
            "root bypass text: {}",
            p_root
        );
    }

    #[test]
    fn node_status_labels_cn() {
        assert_eq!(node_status_zh("pending"), "待执行");
        assert_eq!(node_status_zh("waiting_gate"), "待门禁裁决");
        assert_eq!(node_status_zh("skipped"), "已跳过");
        assert_eq!(node_status_zh("done"), "已完成");
    }
}
