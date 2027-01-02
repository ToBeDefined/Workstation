mod command;
mod context;

use command::extract_command;
use context::WalkBudget;
pub(crate) use context::WalkerCtx;

use crate::parser::{node_slice, token_text, with_parser};
use serde::Serialize;
use tree_sitter::Node;

pub const ALGORITHM_VERSION: &str = "rust-cmd-guard-1";
pub const MAX_DEPTH: usize = 64;
pub const MAX_NODES: usize = 50_000;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ShellInvocation {
    pub program: String,
    pub argv: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subcommand: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ShellAnalysis {
    pub parse_ok: bool,
    pub invocations: Vec<ShellInvocation>,
    pub redirect_targets: Vec<String>,
    pub network_urls: Vec<String>,
    pub flags: Vec<String>,
    pub risk_signals: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_operators: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub algorithm_version: String,
}

enum WorkItem<'a> {
    Node(Node<'a>, usize, usize),
    SubSource(String, usize),
}

fn walk_into<'a>(
    tree: &'a tree_sitter::Tree,
    source: &'a str,
    ctx: &mut WalkerCtx,
    budget: &mut WalkBudget,
    base_sub_depth: usize,
) {
    let mut stack: Vec<WorkItem<'_>> = vec![WorkItem::Node(tree.root_node(), 0, base_sub_depth)];

    while let Some(item) = stack.pop() {
        match item {
            WorkItem::SubSource(code, sub_depth) => {
                if sub_depth > 16
                    || budget.subscripts_used >= 256
                    || budget.total_sub_bytes + code.len() > 1_000_000
                {
                    ctx.budget_exceeded = true;
                    continue;
                }
                let trimmed = code.trim();
                if trimmed.is_empty() {
                    continue;
                }
                budget.subscripts_used += 1;
                budget.total_sub_bytes += code.len();
                if let Some(sub_tree) = with_parser(|p| p.parse(trimmed, None)).flatten() {
                    let next_depth = sub_depth;
                    walk_into(&sub_tree, trimmed, ctx, budget, next_depth);
                }
            }
            WorkItem::Node(node, ast_depth, sub_depth) => {
                if ast_depth > MAX_DEPTH || sub_depth > 16 {
                    ctx.budget_exceeded = true;
                    continue;
                }
                if ctx.visited_nodes >= MAX_NODES {
                    ctx.budget_exceeded = true;
                    continue;
                }
                ctx.visited_nodes += 1;

                let kind = node.kind();
                let mut ac = node.walk();
                for ch in node.children(&mut ac) {
                    if !ch.is_named() {
                        let k = ch.kind();
                        if matches!(k, ";" | "&&" | "||" | "|" | "&")
                            && ctx.operators.len() < 16_384
                        {
                            ctx.operators.push(k.to_string());
                        }
                    }
                }

                match kind {
                    "command" => {
                        let mut subs: Vec<String> = Vec::new();
                        extract_command(node, source, ctx, &mut subs);
                        for s in subs {
                            stack.push(WorkItem::SubSource(s, sub_depth + 1));
                        }
                    }
                    "file_redirect" => {
                        let dest = node.child_by_field_name("destination").or_else(|| {
                            let mut c = node.walk();
                            node.named_children(&mut c).last()
                        });
                        if let Some(dnode) = dest {
                            let (txt, _) = token_text(dnode, source, 0);
                            if !txt.is_empty()
                                && ctx.redirect_targets.len() < 4_096
                                && !ctx.redirect_targets.contains(&txt)
                            {
                                ctx.redirect_targets.push(txt);
                            }
                        }
                        let raw = node_slice(node, source);
                        if raw.contains('>') {
                            ctx.add_signal("write_redirect");
                        }
                    }
                    "heredoc_redirect" => {
                        ctx.fail_reason("here-document syntax not analyzed by TS fallback");
                    }
                    "command_substitution" => {
                        ctx.fail_reason(
                            "command substitution ($() or backticks) requires deeper analysis",
                        );
                        ctx.add_signal("command_substitution");
                        let raw = node_slice(node, source);
                        let inner: Option<&str> =
                            if raw.starts_with("$(") && raw.ends_with(')') && raw.len() >= 3 {
                                Some(&raw[2..raw.len() - 1])
                            } else if raw.starts_with('`') && raw.ends_with('`') && raw.len() >= 2 {
                                Some(&raw[1..raw.len() - 1])
                            } else {
                                None // Unclosed/malformed substitution: never re-parse raw '$(...' as itself.
                            };
                        if let Some(body) = inner {
                            if body.trim().is_empty() || body == raw {
                                // nothing further to extract
                            } else {
                                stack.push(WorkItem::SubSource(body.to_string(), sub_depth + 1));
                            }
                        }
                        continue;
                    }
                    "process_substitution" => {
                        ctx.fail_reason("process substitution detected");
                        ctx.add_signal("process_substitution");
                        let raw = node_slice(node, source);
                        if raw.len() >= 3
                            && (raw.starts_with("<(") || raw.starts_with(">("))
                            && raw.ends_with(')')
                        {
                            let inner = &raw[2..raw.len() - 1];
                            if !inner.trim().is_empty() && inner != raw {
                                stack.push(WorkItem::SubSource(inner.to_string(), sub_depth + 1));
                            }
                        }
                        continue;
                    }
                    "simple_expansion" | "expansion" => {
                        ctx.fail_reason("variable expansion detected");
                        ctx.add_signal("variable_expansion");
                    }
                    _ => {}
                }

                let mut cursor = node.walk();
                let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
                for ch in children.into_iter().rev() {
                    stack.push(WorkItem::Node(ch, ast_depth + 1, sub_depth));
                }
            }
        }
    }
}

pub fn analyze(source: &str) -> ShellAnalysis {
    if source.trim().is_empty() {
        return ShellAnalysis {
            parse_ok: false,
            invocations: Vec::new(),
            redirect_targets: Vec::new(),
            network_urls: Vec::new(),
            flags: Vec::new(),
            risk_signals: Vec::new(),
            control_operators: Some(Vec::new()),
            reason: Some("empty command".to_string()),
            algorithm_version: ALGORITHM_VERSION.to_string(),
        };
    }

    let parsed = with_parser(|p| p.parse(source, None)).flatten();
    let mut ctx = WalkerCtx::new();
    let mut budget = WalkBudget {
        subscripts_used: 0,
        total_sub_bytes: source.len(),
    };

    match parsed {
        Some(tree) => {
            let root_has_error = tree.root_node().has_error();
            walk_into(&tree, source, &mut ctx, &mut budget, 0);
            if root_has_error {
                ctx.fail_reason("bash AST contains ERROR nodes (syntax error)");
            }
        }
        None => {
            ctx.fail_reason("failed to parse command with tree-sitter");
            ctx.budget_exceeded = true;
        }
    }

    ctx.scan_urls_in_text(source);

    let operators_non_pipe: Vec<String> = ctx
        .operators
        .iter()
        .filter(|op| op.as_str() != "|")
        .cloned()
        .collect();
    if ctx
        .operators
        .iter()
        .any(|o| matches!(o.as_str(), "&&" | "||" | ";"))
    {
        ctx.add_signal("compound_command");
    }
    if ctx.operators.iter().any(|o| o == "&") {
        ctx.add_signal("background_job");
    }

    if ctx.budget_exceeded {
        ctx.add_signal("complexity_limit_exceeded");
    }

    let parse_ok = ctx.parse_fail_reasons.is_empty() && !ctx.budget_exceeded;
    let reason = if !parse_ok {
        Some(
            ctx.parse_fail_reasons
                .first()
                .cloned()
                .unwrap_or_else(|| "AST complexity limit exceeded".to_string()),
        )
    } else {
        None
    };

    let mut network_urls = ctx.network_urls;
    network_urls.dedup();

    ShellAnalysis {
        parse_ok,
        invocations: ctx.invocations,
        redirect_targets: ctx.redirect_targets,
        network_urls,
        flags: ctx.flags,
        risk_signals: ctx.risk_signals,
        control_operators: Some(operators_non_pipe),
        reason,
        algorithm_version: ALGORITHM_VERSION.to_string(),
    }
}
