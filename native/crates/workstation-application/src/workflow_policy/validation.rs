use std::collections::{HashMap, HashSet, VecDeque};
use workstation_domain::{
    WorkflowSpec, resolve_cwd_lexical, topo_layers, valid_node_id, valid_node_kind,
};
use workstation_protocol::{ValidationIssue, WorkflowStats, WorkflowValidation};

#[derive(Debug, Clone)]
pub struct ValidateContext {
    pub mode: String,
    pub base_cwd: Option<String>,
    pub verify_commands: Vec<String>,
    pub detected_commands: Vec<String>,
    pub has_parent_mobile: bool,
}

impl Default for ValidateContext {
    fn default() -> Self {
        Self {
            mode: "instance".into(),
            base_cwd: None,
            verify_commands: Vec::new(),
            detected_commands: Vec::new(),
            has_parent_mobile: false,
        }
    }
}

fn val_issue(code: &str, node_id: Option<&str>, message: impl Into<String>) -> ValidationIssue {
    ValidationIssue {
        code: code.to_string(),
        node_id: node_id.map(|s| s.to_string()),
        message: message.into(),
    }
}

fn dedup_nonempty(list: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for x in list {
        let t = x.trim();
        if !t.is_empty() && !out.iter().any(|y| y == t) {
            out.push(t.to_string());
        }
    }
    out
}

fn uf_find(root: &mut [usize], mut i: usize) -> usize {
    while root[i] != i {
        root[i] = root[root[i]];
        i = root[i];
    }
    i
}

pub fn validate_workflow_spec_with_cwd<F>(
    spec: &WorkflowSpec,
    ctx: &ValidateContext,
    resolve_cwd: F,
) -> WorkflowValidation
where
    F: Fn(Option<&str>, &str) -> String,
{
    let mut errors: Vec<ValidationIssue> = Vec::new();
    let mut warnings: Vec<ValidationIssue> = Vec::new();
    let mut hints: Vec<ValidationIssue> = Vec::new();

    if spec.nodes.is_empty() {
        errors.push(val_issue(
            "empty_graph",
            None,
            "工作流至少需要一个节点（空图不可发布或启动）",
        ));
    }
    if spec.nodes.len() > 64 {
        errors.push(val_issue(
            "too_many_nodes",
            None,
            format!("单个工作流最多 64 个节点（当前 {} 个）", spec.nodes.len()),
        ));
    }

    let mp = spec.max_parallel.unwrap_or(3);
    if mp == 0 || mp > 16 {
        errors.push(val_issue(
            "invalid_max_parallel",
            None,
            format!("maxParallel 必须在 1..=16 之间（当前 {}）", mp),
        ));
    } else if mp > 8 {
        warnings.push(val_issue(
            "high_parallelism",
            None,
            format!(
                "maxParallel={} 较高，同时启动多个子 Agent 与构建任务可能争抢 CPU/内存/设备资源",
                mp
            ),
        ));
    }

    let mut seen_ids: HashSet<&str> = HashSet::new();
    for n in &spec.nodes {
        if !valid_node_id(&n.id) {
            errors.push(val_issue(
                "invalid_node_id",
                Some(&n.id),
                format!(
                    "节点 id 非法（仅允许 1..=64 位字母、数字与 _.-）：「{}」",
                    n.id
                ),
            ));
        }
        if !seen_ids.insert(n.id.as_str()) {
            errors.push(val_issue(
                "duplicate_node_id",
                Some(&n.id),
                format!("节点 id 重复: {}", n.id),
            ));
        }
        if !valid_node_kind(&n.kind) {
            errors.push(val_issue(
                "invalid_kind",
                Some(&n.id),
                format!(
                    "节点 {} kind 必须是 agent/command/mobile/gate，收到 {}",
                    n.id, n.kind
                ),
            ));
        }
        if n.title.chars().count() > 300 {
            errors.push(val_issue(
                "invalid_title",
                Some(&n.id),
                format!("节点 {} 标题超过 300 字符上限", n.id),
            ));
        }
        if let Some(t) = n.timeout_sec
            && !(10..=14_400).contains(&t)
        {
            errors.push(val_issue(
                "invalid_timeout",
                Some(&n.id),
                format!(
                    "节点 {} timeoutSec 必须在 10..=14400 秒之间（当前 {}）",
                    n.id, t
                ),
            ));
        }
        if let Some(r) = n.auto_retry
            && r > 5
        {
            errors.push(val_issue(
                "invalid_auto_retry",
                Some(&n.id),
                format!("节点 {} autoRetry 必须在 0..=5 之间（当前 {}）", n.id, r),
            ));
        }
        if let Some(of) = n.on_failure.as_deref()
            && !matches!(of, "gate" | "skip" | "fail")
        {
            errors.push(val_issue(
                "invalid_on_failure",
                Some(&n.id),
                format!(
                    "节点 {} onFailure 必须是 gate/skip/fail（当前 {}）",
                    n.id, of
                ),
            ));
        }
    }

    let known_ids: HashSet<&str> = spec.nodes.iter().map(|n| n.id.as_str()).collect();
    let mut edge_count = 0usize;
    for n in &spec.nodes {
        let mut local_seen: HashSet<&str> = HashSet::new();
        for d in &n.depends_on {
            if !local_seen.insert(d.as_str()) {
                hints.push(val_issue(
                    "duplicate_dependency",
                    Some(&n.id),
                    format!("节点 {} 重复声明了依赖 {}（已自动去重）", n.id, d),
                ));
                continue;
            }
            if d == &n.id {
                errors.push(val_issue(
                    "self_dependency",
                    Some(&n.id),
                    format!("节点 {} 不能依赖自身", n.id),
                ));
                continue;
            }
            if !known_ids.contains(d.as_str()) {
                errors.push(val_issue(
                    "dangling_dependency",
                    Some(&n.id),
                    format!("节点 {} 依赖了不存在的节点 {}", n.id, d),
                ));
                continue;
            }
            edge_count += 1;
        }
    }

    let mut indeg: HashMap<&str, usize> = HashMap::new();
    for n in &spec.nodes {
        if !seen_ids.contains(n.id.as_str()) {
            continue;
        }
        let uniq: HashSet<&str> = n
            .depends_on
            .iter()
            .map(|s| s.as_str())
            .filter(|d| known_ids.contains(d) && *d != n.id.as_str())
            .collect();
        indeg.entry(n.id.as_str()).or_insert(uniq.len());
    }
    let mut q: VecDeque<&str> = indeg
        .iter()
        .filter(|(_, d)| **d == 0)
        .map(|(k, _)| *k)
        .collect();
    let mut seen_topo = 0usize;
    while let Some(cur) = q.pop_front() {
        seen_topo += 1;
        for n in &spec.nodes {
            if n.depends_on.iter().any(|d| d == cur)
                && let Some(e) = indeg.get_mut(n.id.as_str())
            {
                if *e > 0 {
                    *e -= 1;
                }
                if *e == 0 {
                    q.push_back(n.id.as_str());
                }
            }
        }
    }
    let has_cycle = seen_topo < indeg.len();
    if has_cycle {
        let cyclic: Vec<&str> = indeg
            .iter()
            .filter(|(_, d)| **d > 0)
            .map(|(k, _)| *k)
            .collect();
        let first = cyclic.first().copied();
        errors.push(val_issue(
            "cycle_dependency",
            first,
            format!("工作流 DAG 存在循环依赖，涉及节点: {}", cyclic.join(", ")),
        ));
    }

    for n in &spec.nodes {
        match n.kind.as_str() {
            "command" => {
                let has_direct = n
                    .command
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false)
                    || !n.verify_commands.is_empty();
                let has_parent =
                    !ctx.verify_commands.is_empty() || !ctx.detected_commands.is_empty();
                if !has_direct && !has_parent {
                    if ctx.mode == "template" {
                        hints.push(val_issue("command_inherits_verify", Some(&n.id), format!("命令节点「{}」未配置固定命令：运行时将优先继承父任务验收命令，若父级未配置且目录无法探测命令则可能失败；如需开箱即用建议补充 command", n.title)));
                    } else {
                        errors.push(val_issue("command_missing_command", Some(&n.id), format!("命令节点「{}」未配置 command / verifyCommands，且父任务验收命令与目录自动探测均为空，执行时必然失败", n.title)));
                    }
                } else if !has_direct && has_parent {
                    hints.push(val_issue(
                        "command_inherits_verify",
                        Some(&n.id),
                        format!(
                            "命令节点「{}」未指定固定 command，将继承父级验收命令或目录探测命令",
                            n.title
                        ),
                    ));
                }
            }
            "agent" => {
                if n.goal.as_deref().unwrap_or("").trim().is_empty() {
                    hints.push(val_issue("agent_goal_default", Some(&n.id), format!("智能体节点「{}」未填写 goal，将使用节点标题生成默认目标；建议明确交付物与边界", n.title)));
                }
            }
            "mobile" => {
                if let Some(ms) = &n.mobile {
                    if ms.steps.is_empty() {
                        hints.push(val_issue("mobile_no_steps", Some(&n.id), format!("移动端验收节点「{}」未配置 steps 断言步骤，将只验证构建/安装/启动链路；如需 UI 回归请补充断言步骤", n.title)));
                    }
                } else if !ctx.has_parent_mobile {
                    hints.push(val_issue("mobile_default_platform", Some(&n.id), format!("移动端节点「{}」未单独配置 mobile 参数，默认使用 platform=ios 与父级默认配置", n.title)));
                }
            }
            "gate" if n.goal.as_deref().unwrap_or("").trim().is_empty() => {
                hints.push(val_issue(
                    "approval_no_notes",
                    Some(&n.id),
                    format!(
                        "人工审批节点「{}」未填写审批要点 goal，建议写明放行标准、风险与验收证据",
                        n.title
                    ),
                ));
            }
            _ => {}
        }
    }

    let verify_anchors = spec
        .nodes
        .iter()
        .filter(|n| matches!(n.kind.as_str(), "command" | "mobile") && !n.optional.unwrap_or(false))
        .count();
    if !spec.nodes.is_empty() && verify_anchors == 0 {
        warnings.push(val_issue("no_independent_verify", None, "图中没有非可选的 command/mobile 独立验收锚点节点，交付质量主要依赖 Agent 自报；建议至少保留一个独立命令或移动端复验节点"));
    }

    let uniq_nodes: Vec<&str> = {
        let mut v: Vec<&str> = Vec::new();
        let mut s: HashSet<&str> = HashSet::new();
        for n in &spec.nodes {
            if s.insert(n.id.as_str()) {
                v.push(n.id.as_str());
            }
        }
        v
    };
    let idx_of: HashMap<&str, usize> = uniq_nodes
        .iter()
        .enumerate()
        .map(|(i, id)| (*id, i))
        .collect();
    let mut parent_uf: Vec<usize> = (0..uniq_nodes.len()).collect();
    for n in &spec.nodes {
        if let Some(&ui) = idx_of.get(n.id.as_str()) {
            for d in dedup_nonempty(&n.depends_on) {
                if let Some(&di) = idx_of.get(d.as_str()) {
                    let (ra, rb) = (uf_find(&mut parent_uf, ui), uf_find(&mut parent_uf, di));
                    if ra != rb {
                        parent_uf[ra] = rb;
                    }
                }
            }
        }
    }
    let mut roots: HashSet<usize> = HashSet::new();
    for i in 0..uniq_nodes.len() {
        let r = uf_find(&mut parent_uf, i);
        roots.insert(r);
    }
    let components = roots.len().max(if spec.nodes.is_empty() { 0 } else { 1 });
    if components > 1 {
        warnings.push(val_issue("disconnected_graph", None, format!("当前 DAG 包含 {} 个互不相连的独立子图，请确认这是有意安排的完全独立并行组（若期望最终汇合请补充汇聚节点）", components)));
    }

    let mut estimated_timeout_sec = 0u64;
    let layers = topo_layers(spec);
    if !has_cycle {
        let mut weight: HashMap<&str, u64> = HashMap::new();
        for layer in &layers {
            for id in layer {
                let Some(n) = spec.nodes.iter().find(|x| x.id == *id) else {
                    continue;
                };
                let dur = n.timeout_sec.unwrap_or(45 * 60);
                let mut best_up = 0u64;
                for d in dedup_nonempty(&n.depends_on) {
                    if let Some(&w) = weight.get(d.as_str())
                        && w > best_up
                    {
                        best_up = w;
                    }
                }
                let w = best_up.saturating_add(dur);
                if w > estimated_timeout_sec {
                    estimated_timeout_sec = w;
                }
                weight.insert(n.id.as_str(), w);
            }
        }

        let mut desc: HashMap<&str, HashSet<&str>> = HashMap::new();
        for n in &spec.nodes {
            let mut set: HashSet<&str> = HashSet::new();
            let mut st = vec![n.id.as_str()];
            while let Some(cur) = st.pop() {
                for m in &spec.nodes {
                    if m.depends_on.iter().any(|d| d == cur) && set.insert(m.id.as_str()) {
                        st.push(m.id.as_str());
                    }
                }
            }
            desc.insert(n.id.as_str(), set);
        }
        let base_cwd_str = ctx.base_cwd.clone().unwrap_or_else(|| ".".into());
        let mut cwd_pairs = 0usize;
        for i in 0..spec.nodes.len() {
            for j in (i + 1)..spec.nodes.len() {
                if cwd_pairs >= 8 {
                    break;
                }
                let (a, b) = (&spec.nodes[i], &spec.nodes[j]);
                if a.id == b.id {
                    continue;
                }
                let independent = !desc
                    .get(a.id.as_str())
                    .map(|s| s.contains(b.id.as_str()))
                    .unwrap_or(false)
                    && !desc
                        .get(b.id.as_str())
                        .map(|s| s.contains(a.id.as_str()))
                        .unwrap_or(false);
                if independent
                    && resolve_cwd(a.cwd.as_deref(), &base_cwd_str)
                        == resolve_cwd(b.cwd.as_deref(), &base_cwd_str)
                {
                    cwd_pairs += 1;
                    warnings.push(val_issue("parallel_cwd_contention", Some(&b.id), format!("节点「{}」与「{}」无先后依赖但目标工作目录相同，运行时会按目录互斥串行执行以避免文件冲突（如需真正并行请分配不同 cwd）", a.title, b.title)));
                }
            }
        }
    }

    for n in &spec.nodes {
        if matches!(n.isolation_mode.as_deref(), Some("worktree") | Some("pool")) {
            warnings.push(val_issue("isolated_child_workspace", Some(&n.id), format!("节点「{}」配置了 {} 隔离模式，子任务代码改动不会自动回流父集成工作区；仅建议用于只读扫描或独立审查类节点", n.title, n.isolation_mode.as_deref().unwrap_or(""))));
        }
    }

    let layer_count = if has_cycle { 0 } else { layers.len() };
    WorkflowValidation {
        ok: errors.is_empty(),
        errors,
        warnings,
        hints,
        stats: WorkflowStats {
            node_count: spec.nodes.len(),
            edge_count,
            layer_count,
            critical_path_length: layer_count,
            components,
            max_parallel: mp.clamp(1, 16),
            estimated_timeout_sec,
        },
    }
}

pub fn preflight_template_errors(spec: &WorkflowSpec) -> Result<WorkflowValidation, String> {
    let v = validate_workflow_spec_with_cwd(
        spec,
        &ValidateContext {
            mode: "template".into(),
            base_cwd: None,
            verify_commands: Vec::new(),
            detected_commands: Vec::new(),
            has_parent_mobile: spec
                .nodes
                .iter()
                .any(|n| n.kind == "mobile" && n.mobile.is_some()),
        },
        resolve_cwd_lexical,
    );
    if !v.ok {
        let msgs: Vec<String> = v.errors.iter().take(4).map(|e| e.message.clone()).collect();
        return Err(format!(
            "模板预检存在 {} 个错误：{}",
            v.errors.len(),
            msgs.join("；")
        ));
    }
    Ok(v)
}
