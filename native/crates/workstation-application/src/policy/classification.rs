use super::{PolicyDecision, action_digest, autonomy_rank};
use serde_json::Value;
use workstation_cmd_guard::{ShellAnalysis, ShellInvocation};

pub(super) fn is_safe_readonly_git_signal(sig: &str) -> bool {
    matches!(
        sig,
        "git:status"
            | "git:diff"
            | "git:log"
            | "git:show"
            | "git:rev-parse"
            | "git:ls-files"
            | "git:grep"
            | "git:blame"
            | "git:describe"
            | "git:shortlog"
            | "git:rev-list"
            | "git:cat-file"
            | "git:merge-base"
            | "git:symbolic-ref"
            | "git:for-each-ref"
            | "git:ls-tree"
            | "git:name-rev"
            | "git:version"
            | "git:help"
    )
}

fn is_readonly_plan_invocation(inv: &ShellInvocation) -> bool {
    let prog = workstation_cmd_guard::normalize_program_name(&inv.program).to_ascii_lowercase();
    let args: &[String] = if inv.argv.len() > 1 {
        &inv.argv[1..]
    } else {
        &[]
    };
    match prog.as_str() {
        "git" => {
            let sub = inv.subcommand.as_deref().map(str::trim).unwrap_or("");
            if sub == "branch" {
                return args.iter().skip_while(|a| *a != "branch").skip(1).all(|a| {
                    matches!(
                        a.as_str(),
                        "-a" | "--all"
                            | "-r"
                            | "--remotes"
                            | "-v"
                            | "-vv"
                            | "--verbose"
                            | "--list"
                            | "--show-current"
                            | "--merged"
                            | "--no-merged"
                    )
                });
            }
            let sig = format!("git:{}", sub);
            if !is_safe_readonly_git_signal(&sig) {
                return false;
            }
            !args.iter().any(|a| {
                a == "-o" || a == "--output" || a.starts_with("--output=") || a == "--ext-diff"
            })
        }
        "find" => !args.iter().any(|a| {
            matches!(
                a.as_str(),
                "-delete"
                    | "-exec"
                    | "-execdir"
                    | "-ok"
                    | "-okdir"
                    | "-fprint"
                    | "-fprint0"
                    | "-fprintf"
                    | "-fls"
            )
        }),
        "sed" => !args.iter().any(|a| {
            a == "-i" || a == "--in-place" || a.starts_with("-i") || a.starts_with("--in-place=")
        }),
        "sort" => !args
            .iter()
            .any(|a| a == "-o" || a == "--output" || a.starts_with("--output=")),
        "fd" | "fdfind" => !args.iter().any(|a| {
            matches!(a.as_str(), "-x" | "--exec" | "-X" | "--exec-batch")
                || a.starts_with("--exec=")
                || a.starts_with("--exec-batch=")
        }),
        "yq" => !args
            .iter()
            .any(|a| a == "-i" || a == "--inplace" || a.starts_with("--inplace=")),
        "ls" | "cat" | "head" | "tail" | "rg" | "ripgrep" | "grep" | "egrep" | "fgrep" | "wc"
        | "pwd" | "tree" | "file" | "stat" | "which" | "type" | "dirname" | "basename"
        | "realpath" | "readlink" | "du" | "df" | "uname" | "id" | "whoami" | "env"
        | "printenv" | "echo" | "printf" | "true" | "false" | "test" | "[" | "nl" | "cut"
        | "uniq" | "tr" | "diff" | "cmp" | "comm" | "xxd" | "hexdump" | "od" | "strings" | "jq"
        | "ag" | "ack" | "bat" => true,
        _ => false,
    }
}

/// Returns `true` iff `command` is a statically verifiable read-only inspection command
/// safe to run during supervisor-enforced read-only plan mode.
pub fn is_readonly_plan_shell_command(command: &str) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return false;
    }
    let analysis = workstation_cmd_guard::analyze(trimmed);
    if !analysis.parse_ok || analysis.invocations.is_empty() {
        return false;
    }
    if !analysis.redirect_targets.is_empty() || !analysis.network_urls.is_empty() {
        return false;
    }
    if analysis
        .risk_signals
        .iter()
        .any(|s| !is_safe_readonly_git_signal(s) && s != "git:branch")
    {
        return false;
    }
    analysis.invocations.iter().all(is_readonly_plan_invocation)
}

pub fn classify_analysis(
    _command: &str,
    _cwd: &str,
    autonomy_profile: &str,
    analysis: &ShellAnalysis,
    action: Value,
) -> PolicyDecision {
    let mut risk = "low";
    let mut required_rank: u8 = 2;
    let mut reason = "常规本地命令".to_string();

    if !analysis.parse_ok {
        let hard_parse_err = analysis
            .reason
            .as_deref()
            .map(|r| {
                r.contains("syntax error")
                    || r.contains("failed to parse")
                    || r.contains("empty command")
                    || r.contains("complexity limit")
            })
            .unwrap_or(false);
        if hard_parse_err {
            risk = "high";
            required_rank = 4;
            reason = format!(
                "命令语法无法安全解析，默认拒绝执行: {}",
                analysis.reason.as_deref().unwrap_or("parse failed")
            );
        } else {
            risk = "medium";
            required_rank = 3;
            reason = "命令语法解析不完整，需人工确认".into();
        }
    }

    for sig in &analysis.risk_signals {
        let s = sig.as_str();
        if s.contains("rm_rf")
            || s.contains("recursive_force")
            || s.contains("sudo")
            || s.contains("doas")
            || s.contains("mkfs")
            || s.contains("diskutil")
        {
            risk = "critical";
            required_rank = 5;
            reason = format!("高危破坏性命令信号: {}", sig);
        } else if s.contains("force_push")
            || s.contains("git_push_force")
            || s.contains("reset_hard")
        {
            if risk != "critical" {
                risk = "high";
                reason = format!("高风险 git 操作信号: {}", sig);
            }
            required_rank = required_rank.max(4);
        } else if is_safe_readonly_git_signal(s) {
            continue;
        } else if matches!(
            s,
            "pipe_to_shell"
                | "eval_usage"
                | "process_substitution"
                | "dynamic_program_name"
                | "complexity_limit_exceeded"
        ) {
            if risk != "critical" {
                risk = "high";
                reason = format!("高风险 Shell 执行信号: {}", sig);
            }
            required_rank = required_rank.max(4);
        } else if risk != "critical" && risk != "high" {
            if required_rank < 3 {
                required_rank = 3;
                risk = "medium";
            }
            if reason == "常规本地命令" {
                reason = format!("命令风险信号: {}", sig);
            }
        }
    }

    for (idx, prog) in analysis.invocations.iter().enumerate() {
        let program = workstation_cmd_guard::normalize_program_name(&prog.program);
        let sub = prog.subcommand.as_deref().unwrap_or("");
        if program == "git" {
            if sub == "push" {
                let args = &prog.argv;
                let force = args
                    .iter()
                    .any(|a| a == "--force" || a == "-f" || a.starts_with("--force-with-lease"));
                if risk != "critical" {
                    risk = "high";
                    reason = if force {
                        "git force push 需要人工裁决".into()
                    } else {
                        "推送到远端仓库属于外部可见动作，需要人工裁决".into()
                    };
                }
                required_rank = required_rank.max(4);
            } else if sub == "reset" && workstation_cmd_guard::is_git_reset_hard(&prog.argv) {
                if risk != "critical" {
                    risk = "high";
                    reason = "git reset --hard 需要人工裁决".into();
                }
                required_rank = required_rank.max(4);
            } else if sub == "merge" || sub == "rebase" {
                if required_rank < 3 {
                    risk = "medium";
                }
                required_rank = required_rank.max(3);
            }
        } else if matches!(
            program,
            "curl"
                | "wget"
                | "gh"
                | "glab"
                | "npm"
                | "pnpm"
                | "yarn"
                | "brew"
                | "cargo"
                | "pip"
                | "pip3"
        ) {
            if program == "gh" || program == "glab" {
                if prog
                    .argv
                    .iter()
                    .any(|a| a == "merge" || a == "pr" && prog.argv.iter().any(|b| b == "merge"))
                {
                    risk = "critical";
                    required_rank = 5;
                    reason = "远端合并 MR 必须由人工执行，绝不自动合并".into();
                } else if required_rank < 3 {
                    required_rank = required_rank.max(3);
                    risk = "medium";
                }
            } else if !analysis.network_urls.is_empty() && required_rank < 3 {
                required_rank = required_rank.max(3);
                risk = "medium";
            }
            let _ = idx;
        } else if matches!(program, "sudo" | "doas" | "mkfs" | "diskutil") {
            risk = "critical";
            required_rank = 5;
            reason = format!("高危特权或破坏性命令: {} 需要人工裁决", program);
        } else if program == "rm" && workstation_cmd_guard::is_rm_recursive_force(&prog.argv) {
            risk = "critical";
            required_rank = 5;
            reason = "高危破坏性命令: rm -rf 需要人工裁决".into();
        } else if matches!(program, "rm" | "unlink" | "shred" | "chmod" | "chown")
            && required_rank < 3
        {
            risk = "medium";
            required_rank = required_rank.max(3);
        }
    }

    if !analysis.redirect_targets.is_empty() && risk == "low" {
        risk = "medium";
        required_rank = required_rank.max(2);
    }
    if !analysis.network_urls.is_empty() && required_rank < 3 {
        required_rank = 3;
        risk = "medium";
    }

    let profile_rank = autonomy_rank(autonomy_profile);
    let allowed = required_rank <= profile_rank && risk != "critical";
    PolicyDecision {
        allowed_without_gate: allowed,
        risk_class: risk.to_string(),
        reason,
        action_digest: action_digest(&action),
    }
}
