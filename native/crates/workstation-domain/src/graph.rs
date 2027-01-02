use crate::error::{DomainError, DomainIssue};
use crate::model::{WorkflowNodeSpec, WorkflowSpec};
use std::collections::{HashMap, HashSet, VecDeque};

/// Read-only view of a DAG node for zero-copy traversal and analysis across domain and UI adapters.
pub trait DagNode {
    fn id(&self) -> &str;
    fn depends_on(&self) -> &[String];
    fn is_locked(&self) -> bool {
        false
    }
}

/// Mutable view of a DAG node for pure in-memory graph editing (connect, disconnect, rename, bypass-remove).
pub trait DagNodeMut: DagNode {
    fn id_mut(&mut self) -> &mut String;
    fn depends_on_mut(&mut self) -> &mut Vec<String>;
}

impl DagNode for WorkflowNodeSpec {
    fn id(&self) -> &str {
        &self.id
    }

    fn depends_on(&self) -> &[String] {
        &self.depends_on
    }

    fn is_locked(&self) -> bool {
        WorkflowNodeSpec::is_locked(self)
    }
}

impl DagNodeMut for WorkflowNodeSpec {
    fn id_mut(&mut self) -> &mut String {
        &mut self.id
    }

    fn depends_on_mut(&mut self) -> &mut Vec<String> {
        &mut self.depends_on
    }
}

pub fn valid_node_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
}

/// The scheduler handles gates separately from executable nodes.
pub const EXECUTABLE_NODE_KINDS: &[&str] = &["agent", "command", "mobile"];

pub fn valid_node_kind(kind: &str) -> bool {
    kind == "gate" || EXECUTABLE_NODE_KINDS.contains(&kind)
}

pub fn dedup_strings(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in list {
        let t = s.trim();
        if !t.is_empty() && !out.iter().any(|x| x == t) {
            out.push(t.to_string());
        }
    }
    out
}

pub fn norm_opt(s: &Option<String>) -> Option<&str> {
    s.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

pub fn node_exists<N: DagNode>(nodes: &[N], id: &str) -> bool {
    nodes.iter().any(|n| n.id() == id)
}

pub fn pos_of_node<N: DagNode>(nodes: &[N], id: &str) -> Option<usize> {
    nodes.iter().position(|n| n.id() == id)
}

pub fn leaf_ids<N: DagNode>(nodes: &[N]) -> Vec<String> {
    let depended: HashSet<&str> = nodes
        .iter()
        .flat_map(|n| n.depends_on().iter().map(|s| s.as_str()))
        .filter(|d| !d.is_empty())
        .collect();
    nodes
        .iter()
        .filter(|n| !depended.contains(n.id()))
        .map(|n| n.id().to_string())
        .collect()
}

pub fn reachable_upstream_from<N: DagNode>(nodes: &[N], start: &str, target: &str) -> bool {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut q: VecDeque<&str> = VecDeque::new();
    if let Some(idx) = pos_of_node(nodes, start) {
        for d in nodes[idx].depends_on() {
            q.push_back(d.as_str());
        }
    }
    while let Some(cur) = q.pop_front() {
        if cur == target {
            return true;
        }
        if !seen.insert(cur) {
            continue;
        }
        if let Some(idx) = pos_of_node(nodes, cur) {
            for d in nodes[idx].depends_on() {
                if !seen.contains(d.as_str()) {
                    q.push_back(d.as_str());
                }
            }
        }
    }
    false
}

pub fn connect_nodes<N: DagNodeMut>(nodes: &mut [N], from: &str, to: &str) -> Result<(), String> {
    let from = from.trim();
    let to = to.trim();
    if from.is_empty() || to.is_empty() {
        return Err("连线两端节点不能为空".into());
    }
    if from == to {
        return Err("不能连接节点自身（禁止自环）".into());
    }
    if !node_exists(nodes, from) {
        return Err(format!("源节点不存在: {}", from));
    }
    let to_idx = pos_of_node(nodes, to).ok_or_else(|| format!("目标节点不存在: {}", to))?;
    if nodes[to_idx].depends_on().iter().any(|d| d == from) {
        return Err(format!("连线 {} → {} 已存在，无需重复连接", from, to));
    }
    if reachable_upstream_from(nodes, from, to) {
        return Err(format!(
            "该连线会形成循环依赖（{} 已在上游依赖链中可达 {}），已阻止成环",
            to, from
        ));
    }
    if nodes[to_idx].depends_on().len() >= 32 {
        return Err("单节点前置依赖过多（上限 32），建议通过汇聚节点整理".into());
    }
    nodes[to_idx].depends_on_mut().push(from.to_string());
    let deduped = dedup_strings(nodes[to_idx].depends_on());
    *nodes[to_idx].depends_on_mut() = deduped;
    Ok(())
}

pub fn disconnect_nodes<N: DagNodeMut>(nodes: &mut [N], from: &str, to: &str) -> bool {
    if let Some(idx) = pos_of_node(nodes, to) {
        let before = nodes[idx].depends_on().len();
        nodes[idx].depends_on_mut().retain(|d| d != from);
        return nodes[idx].depends_on().len() != before;
    }
    false
}

pub fn remove_node_and_bypass<N: DagNodeMut>(
    nodes: &mut Vec<N>,
    remove_id: &str,
    force_locked: bool,
) -> Result<Vec<String>, String> {
    let idx = pos_of_node(nodes, remove_id).ok_or_else(|| format!("节点不存在: {}", remove_id))?;
    if nodes.len() <= 1 {
        return Err("画布至少需要保留 1 个节点；如需清空请新建空白模板".into());
    }
    if nodes[idx].is_locked() && !force_locked {
        return Err(format!(
            "节点 {} 标记为关键锚点（locked），需确认后强制移除",
            remove_id
        ));
    }
    let removed = nodes.remove(idx);
    let removed_deps: Vec<String> = removed
        .depends_on()
        .iter()
        .filter(|d| node_exists(nodes, d) && d.as_str() != remove_id)
        .cloned()
        .collect();
    for n in nodes.iter_mut() {
        if !n.depends_on().iter().any(|d| d == remove_id) {
            continue;
        }
        let nid = n.id().to_string();
        let mut nd: Vec<String> = Vec::new();
        for d in n.depends_on() {
            if d == remove_id {
                for u in &removed_deps {
                    if !nd.contains(u) && u != &nid {
                        nd.push(u.clone());
                    }
                }
            } else if !nd.contains(d) && d != &nid {
                nd.push(d.clone());
            }
        }
        *n.depends_on_mut() = nd;
    }
    Ok(removed_deps)
}

pub fn rename_node<N: DagNodeMut>(
    nodes: &mut [N],
    old_id: &str,
    new_id: &str,
) -> Result<(), String> {
    let new_id = new_id.trim();
    if old_id == new_id {
        return Ok(());
    }
    if !valid_node_id(new_id) {
        return Err("新节点 ID 非法（仅允许 1..=64 位字母、数字与 _ . -）".into());
    }
    if node_exists(nodes, new_id) {
        return Err(format!("节点 ID 已被占用: {}", new_id));
    }
    let idx = pos_of_node(nodes, old_id).ok_or_else(|| format!("节点不存在: {}", old_id))?;
    *nodes[idx].id_mut() = new_id.to_string();
    for n in nodes.iter_mut() {
        for d in n.depends_on_mut().iter_mut() {
            if d == old_id {
                *d = new_id.to_string();
            }
        }
        let deduped = dedup_strings(n.depends_on());
        *n.depends_on_mut() = deduped;
    }
    Ok(())
}

pub fn connected_component_count<N: DagNode>(nodes: &[N]) -> usize {
    if nodes.is_empty() {
        return 0;
    }
    let mut uniq_ids: Vec<&str> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for n in nodes {
        if seen.insert(n.id()) {
            uniq_ids.push(n.id());
        }
    }
    let idx_of: HashMap<&str, usize> = uniq_ids.iter().enumerate().map(|(i, s)| (*s, i)).collect();
    let mut uf: Vec<usize> = (0..uniq_ids.len()).collect();
    fn find_root(uf: &mut [usize], mut i: usize) -> usize {
        while uf[i] != i {
            uf[i] = uf[uf[i]];
            i = uf[i];
        }
        i
    }
    for n in nodes {
        if let Some(&ui) = idx_of.get(n.id()) {
            for d in n.depends_on() {
                if let Some(&di) = idx_of.get(d.as_str()) {
                    let (a, b) = (find_root(&mut uf, ui), find_root(&mut uf, di));
                    if a != b {
                        uf[a] = b;
                    }
                }
            }
        }
    }
    let mut roots = HashSet::new();
    for i in 0..uniq_ids.len() {
        roots.insert(find_root(&mut uf, i));
    }
    roots.len().max(1)
}

pub fn validate_dag(spec: &WorkflowSpec) -> Result<(), String> {
    if spec.nodes.is_empty() {
        return Err("workflowSpec.nodes 不能为空".into());
    }
    if spec.nodes.len() > 64 {
        return Err("单个工作流最多 64 个节点".into());
    }
    if let Some(mp) = spec.max_parallel
        && !(1..=16).contains(&mp)
    {
        return Err(format!("maxParallel 必须在 1..=16 之间（当前 {}）", mp));
    }
    let mut ids = HashSet::new();
    for n in &spec.nodes {
        if !valid_node_id(&n.id) {
            return Err(format!(
                "节点 id 非法（仅允许 1..=64 位字母、数字与 _. - 且不含空格）: 「{}」",
                n.id
            ));
        }
        if !ids.insert(n.id.clone()) {
            return Err(format!("重复节点 id: {}", n.id));
        }
        if !valid_node_kind(&n.kind) {
            return Err(format!(
                "节点 {} kind 必须是 {}/gate",
                n.id,
                EXECUTABLE_NODE_KINDS.join("/")
            ));
        }
        if let Some(t) = n.timeout_sec
            && !(10..=14_400).contains(&t)
        {
            return Err(format!("节点 {} timeoutSec 必须在 10..=14400 秒之间", n.id));
        }
        if let Some(r) = n.auto_retry
            && r > 5
        {
            return Err(format!("节点 {} autoRetry 必须在 0..=5 之间", n.id));
        }
        if let Some(of) = n.on_failure.as_deref()
            && !matches!(of, "gate" | "skip" | "fail")
        {
            return Err(format!("节点 {} onFailure 必须是 gate/skip/fail", n.id));
        }
    }
    for n in &spec.nodes {
        for d in &n.depends_on {
            if !ids.contains(d) {
                return Err(format!("节点 {} 依赖了不存在的节点 {}", n.id, d));
            }
            if d == &n.id {
                return Err(format!("节点 {} 不能依赖自身", n.id));
            }
        }
    }
    let mut indeg: HashMap<&str, usize> = HashMap::new();
    for n in &spec.nodes {
        let uniq: HashSet<&str> = n.depends_on.iter().map(|s| s.as_str()).collect();
        indeg.insert(n.id.as_str(), uniq.len());
    }
    let mut q: VecDeque<&str> = indeg
        .iter()
        .filter(|(_, d)| **d == 0)
        .map(|(k, _)| *k)
        .collect();
    let mut seen = 0;
    while let Some(cur) = q.pop_front() {
        seen += 1;
        for n in &spec.nodes {
            if n.depends_on.iter().any(|d| d == cur)
                && let Some(e) = indeg.get_mut(n.id.as_str())
            {
                *e -= 1;
                if *e == 0 {
                    q.push_back(n.id.as_str());
                }
            }
        }
    }
    if seen != spec.nodes.len() {
        return Err("工作流 DAG 存在循环依赖，请调整 dependsOn".into());
    }
    Ok(())
}

pub fn validate_dag_domain(spec: &WorkflowSpec) -> Result<(), DomainError> {
    match validate_dag(spec) {
        Ok(()) => Ok(()),
        Err(msg) => Err(DomainError::ValidationFailed {
            issues: vec![DomainIssue {
                code: "dag_invalid".into(),
                message: msg,
                node_id: None,
                field: Some("nodes".into()),
            }],
        }),
    }
}

pub fn topo_layers_nodes<N: DagNode>(nodes: &[N]) -> Vec<Vec<String>> {
    let known: HashSet<&str> = nodes.iter().map(|n| n.id()).collect();
    let mut done: HashSet<String> = HashSet::new();
    let mut remaining: Vec<&N> = nodes.iter().collect();
    let mut layers = Vec::new();
    while !remaining.is_empty() {
        let (ready, next): (Vec<&N>, Vec<&N>) = remaining.into_iter().partition(|n| {
            n.depends_on()
                .iter()
                .filter(|d| known.contains(d.as_str()))
                .all(|d| done.contains(d.as_str()))
        });
        if ready.is_empty() {
            break;
        }
        let ids: Vec<String> = ready.iter().map(|n| n.id().to_string()).collect();
        for id in &ids {
            done.insert(id.clone());
        }
        layers.push(ids);
        remaining = next;
    }
    layers
}

pub fn topo_layers(spec: &WorkflowSpec) -> Vec<Vec<String>> {
    topo_layers_nodes(&spec.nodes)
}

pub fn downstream_closure_nodes<N: DagNode>(nodes: &[N], start: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut queue = VecDeque::new();
    queue.push_back(start.to_string());
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(start.to_string());
    while let Some(cur) = queue.pop_front() {
        for n in nodes {
            if n.depends_on().iter().any(|d| d == &cur) && seen.insert(n.id().to_string()) {
                out.push(n.id().to_string());
                queue.push_back(n.id().to_string());
            }
        }
    }
    out
}

pub fn downstream_closure(spec: &WorkflowSpec, start: &str) -> Vec<String> {
    downstream_closure_nodes(&spec.nodes, start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, kind: &str, depends_on: &[&str]) -> WorkflowNodeSpec {
        WorkflowNodeSpec {
            id: id.into(),
            title: format!("Node {id}"),
            kind: kind.into(),
            goal: None,
            cwd: None,
            driver_kind: None,
            isolation_mode: None,
            verify_commands: Vec::new(),
            command: None,
            mobile: None,
            depends_on: depends_on.iter().map(|s| (*s).to_string()).collect(),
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

    fn cmd_node(id: &str, deps: &[&str]) -> WorkflowNodeSpec {
        let mut n = node(id, "command", deps);
        n.title = id.into();
        n.command = Some(format!("echo {}", id));
        n.timeout_sec = Some(60);
        n
    }

    fn spec(nodes: Vec<WorkflowNodeSpec>) -> WorkflowSpec {
        WorkflowSpec {
            name: None,
            max_parallel: None,
            graph_version: 1,
            nodes,
        }
    }

    #[test]
    fn valid_node_id_accepts_valid_and_rejects_invalid_and_whitespace() {
        assert!(valid_node_id("a"));
        assert!(valid_node_id("node_1-2.3"));
        assert!(valid_node_id(&"a".repeat(64)));

        assert!(!valid_node_id(""));
        assert!(!valid_node_id("   "));
        assert!(!valid_node_id(" node"));
        assert!(!valid_node_id("node "));
        assert!(!valid_node_id(" node "));
        assert!(!valid_node_id("\tnode"));
        assert!(!valid_node_id("node\n"));
        assert!(!valid_node_id("has space"));
        assert!(!valid_node_id(&"a".repeat(65)));
        assert!(!valid_node_id("节点"));
        assert!(!valid_node_id("a/b"));
        assert!(!valid_node_id("a:b"));
    }

    #[test]
    fn valid_node_kind_matches_allowed_kinds_only() {
        for kind in ["agent", "command", "mobile", "gate"] {
            assert!(valid_node_kind(kind));
        }
        for kind in ["", "Agent", " agent", "agent ", "script", "unknown"] {
            assert!(!valid_node_kind(kind));
        }
    }

    #[test]
    fn validate_dag_enforces_node_count_and_max_parallel_limits() {
        let empty = spec(vec![]);
        assert!(validate_dag(&empty).unwrap_err().contains("不能为空"));

        let nodes_64: Vec<_> = (0..64)
            .map(|i| node(&format!("n{i}"), "agent", &[]))
            .collect();
        assert!(validate_dag(&spec(nodes_64)).is_ok());

        let nodes_65: Vec<_> = (0..65)
            .map(|i| node(&format!("n{i}"), "agent", &[]))
            .collect();
        assert!(validate_dag(&spec(nodes_65)).unwrap_err().contains("64"));

        for mp in [1, 16] {
            let mut s = spec(vec![node("a", "agent", &[])]);
            s.max_parallel = Some(mp);
            assert!(validate_dag(&s).is_ok());
        }
        for mp in [0, 17] {
            let mut s = spec(vec![node("a", "agent", &[])]);
            s.max_parallel = Some(mp);
            assert!(validate_dag(&s).unwrap_err().contains("maxParallel"));
        }
    }

    #[test]
    fn validate_dag_enforces_node_field_constraints() {
        for bad_id in ["", " a", "a ", "has space"] {
            let s = spec(vec![node(bad_id, "agent", &[])]);
            assert!(validate_dag(&s).unwrap_err().contains("节点 id 非法"));
        }

        let dup = spec(vec![node("a", "agent", &[]), node("a", "command", &[])]);
        assert!(validate_dag(&dup).unwrap_err().contains("重复节点 id"));

        let bad_kind = spec(vec![node("a", "shell", &[])]);
        assert!(validate_dag(&bad_kind).unwrap_err().contains("kind"));

        for t in [10, 14_400] {
            let mut n = node("a", "command", &[]);
            n.timeout_sec = Some(t);
            assert!(validate_dag(&spec(vec![n])).is_ok());
        }
        for t in [0, 9, 14_401] {
            let mut n = node("a", "command", &[]);
            n.timeout_sec = Some(t);
            assert!(
                validate_dag(&spec(vec![n]))
                    .unwrap_err()
                    .contains("timeoutSec")
            );
        }

        for r in [0, 5] {
            let mut n = node("a", "command", &[]);
            n.auto_retry = Some(r);
            assert!(validate_dag(&spec(vec![n])).is_ok());
        }
        let mut bad_retry = node("a", "command", &[]);
        bad_retry.auto_retry = Some(6);
        assert!(
            validate_dag(&spec(vec![bad_retry]))
                .unwrap_err()
                .contains("autoRetry")
        );

        for of in ["gate", "skip", "fail"] {
            let mut n = node("a", "command", &[]);
            n.on_failure = Some(of.into());
            assert!(validate_dag(&spec(vec![n])).is_ok());
        }
        let mut bad_of = node("a", "command", &[]);
        bad_of.on_failure = Some("abort".into());
        assert!(
            validate_dag(&spec(vec![bad_of]))
                .unwrap_err()
                .contains("onFailure")
        );
    }

    #[test]
    fn validate_dag_detects_missing_self_and_cyclic_dependencies() {
        let missing = spec(vec![node("a", "agent", &["ghost"])]);
        assert!(validate_dag(&missing).unwrap_err().contains("不存在的节点"));

        let self_dep = spec(vec![node("a", "agent", &["a"])]);
        assert!(
            validate_dag(&self_dep)
                .unwrap_err()
                .contains("不能依赖自身")
        );

        let cycle2 = spec(vec![
            node("a", "agent", &["b"]),
            node("b", "command", &["a"]),
        ]);
        assert!(validate_dag(&cycle2).unwrap_err().contains("循环依赖"));

        let cycle3 = spec(vec![
            node("root", "agent", &[]),
            node("a", "agent", &["c", "root"]),
            node("b", "command", &["a"]),
            node("c", "gate", &["b"]),
        ]);
        assert!(validate_dag(&cycle3).unwrap_err().contains("循环依赖"));

        let diamond = spec(vec![
            node("a", "agent", &[]),
            node("b", "command", &["a"]),
            node("c", "mobile", &["a"]),
            node("d", "gate", &["b", "c", "b"]),
        ]);
        assert!(validate_dag(&diamond).is_ok());
    }

    #[test]
    fn validate_dag_domain_wraps_errors_in_validation_failed() {
        let valid = spec(vec![node("a", "agent", &[])]);
        assert!(validate_dag_domain(&valid).is_ok());

        let invalid = spec(vec![]);
        let err = validate_dag_domain(&invalid).unwrap_err();
        assert_eq!(
            err,
            DomainError::ValidationFailed {
                issues: vec![DomainIssue {
                    code: "dag_invalid".into(),
                    message: "workflowSpec.nodes 不能为空".into(),
                    node_id: None,
                    field: Some("nodes".into()),
                }],
            }
        );
    }

    #[test]
    fn topo_layers_handles_diamond_unknown_dep_and_cycles_safely() {
        assert!(topo_layers(&spec(vec![])).is_empty());

        let diamond = spec(vec![
            node("a", "agent", &[]),
            node("b", "agent", &[]),
            node("c", "command", &["a", "b"]),
            node("d", "gate", &["c"]),
        ]);
        assert_eq!(
            topo_layers(&diamond),
            vec![
                vec!["a".to_string(), "b".to_string()],
                vec!["c".to_string()],
                vec!["d".to_string()],
            ]
        );

        let unknown_dep = spec(vec![
            node("a", "agent", &["missing"]),
            node("b", "command", &["a"]),
        ]);
        assert_eq!(
            topo_layers(&unknown_dep),
            vec![vec!["a".to_string()], vec!["b".to_string()]]
        );

        let pure_cycle = spec(vec![node("a", "agent", &["b"]), node("b", "agent", &["a"])]);
        assert!(topo_layers(&pure_cycle).is_empty());

        let partial_cycle = spec(vec![
            node("root", "agent", &[]),
            node("a", "agent", &["root", "b"]),
            node("b", "agent", &["a"]),
        ]);
        assert_eq!(topo_layers(&partial_cycle), vec![vec!["root".to_string()]]);
    }

    #[test]
    fn downstream_closure_traverses_dag_deduplicates_and_stops_on_cycles() {
        let diamond = spec(vec![
            node("a", "agent", &[]),
            node("b", "command", &["a"]),
            node("c", "command", &["a"]),
            node("d", "gate", &["b", "c"]),
            node("isolated", "agent", &[]),
        ]);
        assert_eq!(
            downstream_closure(&diamond, "a"),
            vec!["b".to_string(), "c".to_string(), "d".to_string()]
        );
        assert!(downstream_closure(&diamond, "d").is_empty());
        assert!(downstream_closure(&diamond, "unknown").is_empty());

        let cyclic = spec(vec![
            node("a", "agent", &["b"]),
            node("b", "command", &["a"]),
        ]);
        assert_eq!(downstream_closure(&cyclic, "a"), vec!["b".to_string()]);
    }

    #[test]
    fn connect_disconnect_rename_and_bypass_remove_work_on_domain_nodes() {
        let mut nodes = vec![
            cmd_node("a", &[]),
            cmd_node("b", &["a"]),
            cmd_node("c", &["b"]),
        ];
        assert!(connect_nodes(&mut nodes, "c", "a").is_err());
        assert!(connect_nodes(&mut nodes, "a", "a").is_err());
        assert!(connect_nodes(&mut nodes, "a", "b").is_err());
        assert!(connect_nodes(&mut nodes, "a", "c").is_ok());
        assert!(disconnect_nodes(&mut nodes, "a", "c"));
        assert!(!disconnect_nodes(&mut nodes, "a", "c"));

        rename_node(&mut nodes, "a", "root").unwrap();
        assert_eq!(nodes[1].depends_on, vec!["root".to_string()]);

        remove_node_and_bypass(&mut nodes, "b", false).unwrap();
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[1].depends_on, vec!["root".to_string()]);
        assert_eq!(leaf_ids(&nodes), vec!["c".to_string()]);
        assert!(reachable_upstream_from(&nodes, "c", "root"));
        assert_eq!(
            downstream_closure_nodes(&nodes, "root"),
            vec!["c".to_string()]
        );
        assert_eq!(connected_component_count(&nodes), 1);
    }
}
