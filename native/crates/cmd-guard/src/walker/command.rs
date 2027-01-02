use super::{MAX_DEPTH, MAX_NODES, ShellInvocation, WalkerCtx};
use crate::parser::{is_assignment_token, token_text};
use crate::rules::{
    DANGEROUS_PROGRAMS, extract_shell_dash_c, find_git_subcommand, has_inline_interpreter_flag,
    is_git_reset_hard, is_rm_recursive_force, normalize_program_name,
};
use crate::wrappers::{extract_find_exec_clauses, unwrap_prefix_wrapper};
use tree_sitter::Node;

pub(super) fn analyze_command_tokens(
    tokens: &[(String, bool)],
    in_pipeline: bool,
    wrap_depth: usize,
    ctx: &mut WalkerCtx,
    sub_scripts: &mut Vec<String>,
) {
    if wrap_depth > MAX_DEPTH || ctx.visited_nodes >= MAX_NODES {
        ctx.budget_exceeded = true;
        return;
    }
    if wrap_depth > 0 {
        ctx.visited_nodes += 1;
    }

    let mut start_idx = 0;
    while start_idx < tokens.len() && is_assignment_token(&tokens[start_idx].0) {
        start_idx += 1;
    }

    if start_idx > 0 {
        ctx.add_signal("env_assignment_prefix");
    }
    let effective = &tokens[start_idx..];
    if effective.is_empty() {
        return;
    }

    let raw_program = effective[0].0.as_str();
    let program = normalize_program_name(raw_program).to_string();
    if raw_program.contains('/') {
        ctx.add_signal("non_basename_program");
    }

    let argv: Vec<String> = effective.iter().map(|(s, _)| s.clone()).collect();
    for t in &argv {
        if t.starts_with('-') && t.len() > 1 && ctx.flags.len() < 4_096 && !ctx.flags.contains(t) {
            ctx.flags.push(t.clone());
        }
        ctx.scan_urls_in_text(t);
    }

    if effective[0].1 || raw_program.contains("$(") || raw_program.contains('`') {
        ctx.add_signal("command_substitution");
        ctx.add_signal("dynamic_program_name");
    }
    for (_, has_exp) in effective.iter().skip(1) {
        if *has_exp {
            ctx.add_signal("variable_expansion");
        }
    }

    let mut subcommand: Option<String> = None;
    if matches!(program.as_str(), "git" | "npm" | "pnpm" | "glab" | "gh") {
        let sub_with_idx = if program == "git" {
            find_git_subcommand(&argv)
        } else {
            argv.iter()
                .enumerate()
                .skip(1)
                .take_while(|(_, t)| t.as_str() != "--")
                .find(|(_, t)| !t.starts_with('-'))
                .map(|(idx, t)| (idx, t.clone()))
        };
        if let Some((sub_idx, sub)) = sub_with_idx {
            ctx.add_signal(format!("{program}:{sub}"));
            if program == "git" && sub == "push" {
                let force = argv[sub_idx + 1..].iter().any(|a| {
                    a == "--force"
                        || a == "-f"
                        || a.starts_with("--force-with-lease")
                        || a.starts_with('+')
                });
                if force {
                    ctx.add_signal("git_force_push");
                }
            }
            if program == "git" {
                if sub == "clean" {
                    ctx.add_signal("git_clean");
                }
                if sub == "reset" && is_git_reset_hard(&argv[sub_idx..]) {
                    ctx.add_signal("git_reset_hard");
                }
                if sub == "rebase" {
                    ctx.add_signal("git_rebase");
                }
            }
            subcommand = Some(sub);
        }
    }

    if program == "rm" || DANGEROUS_PROGRAMS.contains(&program.as_str()) {
        ctx.add_signal(format!("dangerous_program:{program}"));
    }
    if program == "rm" && is_rm_recursive_force(&argv) {
        ctx.add_signal("rm_rf");
    }

    if matches!(
        program.as_str(),
        "sh" | "bash" | "zsh" | "dash" | "ash" | "ksh"
    ) {
        let (has_dash_c, script) = extract_shell_dash_c(&argv);
        if has_dash_c {
            ctx.add_signal("shell_dash_c");
        }
        if in_pipeline {
            ctx.add_signal("pipe_to_shell");
        }
        if let Some(script) = script {
            ctx.add_signal("nested_shell_script");
            if sub_scripts.len() < 512 {
                sub_scripts.push(script);
            }
        }
    }

    if matches!(
        program.as_str(),
        "python" | "python3" | "node" | "perl" | "ruby" | "awk"
    ) && has_inline_interpreter_flag(&program, &argv)
    {
        ctx.add_signal("inline_script_execution");
    }

    if program == "eval" {
        ctx.add_signal("eval_usage");
        let joined = argv.iter().skip(1).cloned().collect::<Vec<_>>().join(" ");
        if !joined.trim().is_empty() && sub_scripts.len() < 512 {
            ctx.add_signal("nested_shell_script");
            sub_scripts.push(joined);
        }
    }

    if argv.iter().any(|a| a == "--no-verify") {
        ctx.add_signal("no_verify_flag");
    }

    let is_prefix_wrapper = matches!(
        program.as_str(),
        "env"
            | "command"
            | "exec"
            | "builtin"
            | "nohup"
            | "nice"
            | "time"
            | "timeout"
            | "stdbuf"
            | "sudo"
            | "doas"
            | "xargs"
    );
    let is_find = program == "find";
    let program_for_unwrap = program.clone();

    ctx.add_invocation(ShellInvocation {
        program,
        argv,
        subcommand,
    });

    if is_prefix_wrapper {
        ctx.add_signal(format!("wrapper_program:{program_for_unwrap}"));
        if let Some(next_idx) =
            unwrap_prefix_wrapper(&program_for_unwrap, effective, sub_scripts, ctx)
        {
            let inner_in_pipeline = in_pipeline && program_for_unwrap != "xargs";
            analyze_command_tokens(
                &effective[next_idx..],
                inner_in_pipeline,
                wrap_depth + 1,
                ctx,
                sub_scripts,
            );
        }
    } else if is_find {
        let (has_exec, clauses) = extract_find_exec_clauses(effective);
        if has_exec {
            ctx.add_signal("wrapper_program:find");
            for clause in clauses {
                analyze_command_tokens(clause, false, wrap_depth + 1, ctx, sub_scripts);
            }
        }
    }
}

pub(super) fn extract_command(
    node: Node<'_>,
    source: &str,
    ctx: &mut WalkerCtx,
    sub_scripts: &mut Vec<String>,
) {
    let mut tokens: Vec<(String, bool)> = Vec::new();
    let mut env_prefix = false;
    let mut name_node_id: Option<usize> = node.child_by_field_name("name").map(|n| n.id());

    let mut cursor = node.walk();
    let children: Vec<Node<'_>> = node.named_children(&mut cursor).collect();
    if name_node_id.is_none()
        && let Some(first) = children.first()
        && matches!(
            first.kind(),
            "word"
                | "string"
                | "raw_string"
                | "concatenation"
                | "command_substitution"
                | "simple_expansion"
                | "expansion"
        )
    {
        name_node_id = Some(first.id());
    }

    for ch in children {
        match ch.kind() {
            "variable_assignment" => {
                env_prefix = true;
                continue;
            }
            "file_redirect" | "heredoc_redirect" => continue,
            _ => {}
        }
        let is_name = name_node_id.map(|id| id == ch.id()).unwrap_or(false);
        let (t, has_exp) = token_text(ch, source, 0);
        if is_name {
            tokens.insert(0, (t, has_exp));
        } else {
            tokens.push((t, has_exp));
        }
    }

    if env_prefix {
        ctx.add_signal("env_assignment_prefix");
    }
    let in_pipeline = node.parent().map(|p| p.kind()) == Some("pipeline");
    analyze_command_tokens(&tokens, in_pipeline, 0, ctx, sub_scripts);
}
