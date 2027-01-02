use super::{PolicyDecision, evaluate_shell_with_analysis, risk_rank};
use workstation_cmd_guard::{ShellAnalysis, ShellInvocation};
use workstation_protocol::PolicyRuleRecord;

pub(super) fn has_unsafe_allowlist_signal(signals: &[String]) -> bool {
    signals.iter().any(|s| {
        matches!(
            s.as_str(),
            "pipe_to_shell"
                | "eval_usage"
                | "process_substitution"
                | "command_substitution"
                | "dynamic_program_name"
                | "complexity_limit_exceeded"
                | "shell_dash_c"
                | "nested_shell_script"
                | "inline_script_execution"
        ) || s.contains("rm_rf")
            || s.contains("recursive_force")
            || s.contains("sudo")
            || s.contains("doas")
            || s.contains("mkfs")
            || s.contains("diskutil")
            || s.contains("force_push")
            || s.contains("git_push_force")
            || s.contains("reset_hard")
    })
}

fn is_wildcard_restricted_interpreter(program: &str) -> bool {
    let norm = workstation_cmd_guard::normalize_program_name(program).to_ascii_lowercase();
    matches!(
        norm.as_str(),
        "python"
            | "python3"
            | "node"
            | "perl"
            | "ruby"
            | "awk"
            | "sh"
            | "bash"
            | "zsh"
            | "dash"
            | "ash"
            | "ksh"
            | "eval"
    )
}

fn shell_quote_token(token: &str) -> String {
    format!("'{}'", token.replace('\'', "'\\''"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyRuleValidationError {
    pub reason_code: &'static str,
    pub message: String,
}

impl PolicyRuleValidationError {
    pub fn new(reason_code: &'static str, message: impl Into<String>) -> Self {
        Self {
            reason_code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for PolicyRuleValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Validate and normalize `(program, prefix_tokens)` for persistent policy allowlist rules.
/// Rejects empty/whitespace programs, empty-prefix wildcard rules for script interpreters or
/// shell wrappers, and any prefix that triggers unsafe allowlist signals in `cmd-guard`.
pub fn validate_policy_rule_spec_detailed(
    program: &str,
    prefix_tokens: &[String],
) -> Result<(String, Vec<String>), PolicyRuleValidationError> {
    let prog_trimmed = program.trim();
    if prog_trimmed.is_empty() {
        return Err(PolicyRuleValidationError::new(
            "policy_prefix_empty",
            "program must not be empty",
        ));
    }
    if prog_trimmed.chars().any(char::is_whitespace) {
        return Err(PolicyRuleValidationError::new(
            "policy_program_whitespace",
            "program must be a single executable name without whitespace",
        ));
    }
    let prog_norm = workstation_cmd_guard::normalize_program_name(prog_trimmed).to_string();
    if prog_norm.is_empty() {
        return Err(PolicyRuleValidationError::new(
            "policy_prefix_empty",
            "program must not be empty",
        ));
    }
    let tokens_clean: Vec<String> = prefix_tokens
        .iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    if is_wildcard_restricted_interpreter(&prog_norm) && tokens_clean.is_empty() {
        return Err(PolicyRuleValidationError::new(
            "policy_prefix_bare_program",
            format!(
                "interpreter or shell wrapper '{}' requires non-empty prefixTokens",
                prog_norm
            ),
        ));
    }

    let mut synthetic = prog_norm.clone();
    for tok in &tokens_clean {
        synthetic.push(' ');
        synthetic.push_str(&shell_quote_token(tok));
    }
    let analysis = workstation_cmd_guard::analyze(&synthetic);
    if !analysis.parse_ok || analysis.invocations.len() != 1 {
        return Err(PolicyRuleValidationError::new(
            "policy_prefix_compound",
            "policy rule must represent a single valid command prefix (no pipes or chains)",
        ));
    }
    if has_unsafe_allowlist_signal(&analysis.risk_signals) {
        return Err(PolicyRuleValidationError::new(
            "policy_prefix_unsafe_signal",
            "policy rule contains unsafe shell signals and cannot be allowlisted",
        ));
    }
    Ok((prog_norm, tokens_clean))
}

pub fn validate_policy_rule_spec(
    program: &str,
    prefix_tokens: &[String],
) -> Result<(String, Vec<String>), String> {
    validate_policy_rule_spec_detailed(program, prefix_tokens).map_err(|e| e.message)
}

pub fn invocation_matches_rule(
    inv: &ShellInvocation,
    rule: &PolicyRuleRecord,
    cmd_risk: &str,
) -> bool {
    if matches!(cmd_risk, "high" | "critical") {
        return false;
    }
    if matches!(rule.max_risk_class.as_str(), "high" | "critical") {
        return false;
    }
    if risk_rank(cmd_risk) > risk_rank(&rule.max_risk_class) {
        return false;
    }
    let inv_prog = workstation_cmd_guard::normalize_program_name(&inv.program);
    let rule_prog = workstation_cmd_guard::normalize_program_name(&rule.program);
    if inv_prog.is_empty() || inv_prog != rule_prog {
        return false;
    }
    if rule.prefix_tokens.is_empty() && is_wildcard_restricted_interpreter(rule_prog) {
        return false;
    }
    let args: &[String] = if inv.argv.len() > 1 {
        &inv.argv[1..]
    } else {
        &[]
    };
    if rule.prefix_tokens.is_empty() {
        return cmd_risk == "low" && args.is_empty();
    }
    if args.len() < rule.prefix_tokens.len() {
        return false;
    }
    rule.prefix_tokens
        .iter()
        .zip(args.iter())
        .all(|(expected, actual)| expected == actual)
}

pub fn matches_persistent_allowlist(
    analysis: &ShellAnalysis,
    decision: &PolicyDecision,
    rules: &[PolicyRuleRecord],
) -> bool {
    if rules.is_empty()
        || !analysis.parse_ok
        || analysis.invocations.is_empty()
        || matches!(decision.risk_class.as_str(), "high" | "critical")
        || has_unsafe_allowlist_signal(&analysis.risk_signals)
    {
        return false;
    }
    analysis.invocations.iter().all(|inv| {
        rules
            .iter()
            .any(|rule| invocation_matches_rule(inv, rule, &decision.risk_class))
    })
}

pub fn evaluate_shell_with_rules(
    command: &str,
    cwd: &str,
    autonomy_profile: &str,
    rules: &[PolicyRuleRecord],
) -> (PolicyDecision, ShellAnalysis, bool) {
    let (mut decision, analysis) = evaluate_shell_with_analysis(command, cwd, autonomy_profile);
    if !decision.allowed_without_gate && matches_persistent_allowlist(&analysis, &decision, rules) {
        decision.allowed_without_gate = true;
        decision.reason = "已匹配持久化工作区/全局允许规则".into();
        return (decision, analysis, true);
    }
    (decision, analysis, false)
}

/// Extract `(program, prefix_tokens)` rule specs from a command when the user approves it
/// with `allow_workspace`. Requires clean parsing and refuses unsafe shell constructs.
pub fn extract_rule_specs_from_command(command: &str) -> Vec<(String, Vec<String>)> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let analysis = workstation_cmd_guard::analyze(trimmed);
    if !analysis.parse_ok
        || analysis.invocations.is_empty()
        || has_unsafe_allowlist_signal(&analysis.risk_signals)
    {
        return Vec::new();
    }
    let mut specs = Vec::new();
    for inv in &analysis.invocations {
        let prog = workstation_cmd_guard::normalize_program_name(&inv.program).to_string();
        if prog.is_empty() {
            return Vec::new();
        }
        let prefix_tokens = if let Some(sub) = &inv.subcommand
            && !sub.trim().is_empty()
        {
            vec![sub.trim().to_string()]
        } else if inv.argv.len() >= 2
            && !inv.argv[1].trim().is_empty()
            && !inv.argv[1].starts_with('-')
        {
            vec![inv.argv[1].trim().to_string()]
        } else {
            return Vec::new();
        };
        if let Ok(entry) = validate_policy_rule_spec(&prog, &prefix_tokens)
            && !specs.contains(&entry)
        {
            specs.push(entry);
        }
    }
    specs
}

/// Parse a user-entered command prefix string (e.g. `cargo test` or `pnpm lint`) into
/// `(program, prefix_tokens)` for `policy.addRule`. Rejects compound/unparseable commands,
/// bare program names without a subcommand, and flag-only prefixes.
pub fn parse_command_prefix_rule_detailed(
    command_prefix: &str,
) -> Result<(String, Vec<String>), PolicyRuleValidationError> {
    let trimmed = command_prefix.trim();
    if trimmed.is_empty() {
        return Err(PolicyRuleValidationError::new(
            "policy_prefix_empty",
            "commandPrefix must not be empty",
        ));
    }
    let analysis = workstation_cmd_guard::analyze(trimmed);
    if !analysis.parse_ok || analysis.invocations.len() != 1 {
        return Err(PolicyRuleValidationError::new(
            "policy_prefix_compound",
            "commandPrefix must be a single valid command prefix (no pipes or chains)",
        ));
    }
    if has_unsafe_allowlist_signal(&analysis.risk_signals) {
        return Err(PolicyRuleValidationError::new(
            "policy_prefix_unsafe_signal",
            "commandPrefix contains unsafe shell signals and cannot be allowlisted",
        ));
    }
    let inv = &analysis.invocations[0];
    let prog = workstation_cmd_guard::normalize_program_name(&inv.program).to_string();
    if prog.is_empty() {
        return Err(PolicyRuleValidationError::new(
            "policy_prefix_empty",
            "commandPrefix program must not be empty",
        ));
    }
    let tokens: Vec<String> = if inv.argv.len() > 1 {
        inv.argv[1..]
            .iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect()
    } else {
        Vec::new()
    };
    if tokens.is_empty() {
        return Err(PolicyRuleValidationError::new(
            "policy_prefix_bare_program",
            format!(
                "commandPrefix '{}' must include a subcommand or argument prefix (for example 'cargo test')",
                prog
            ),
        ));
    }
    if !tokens.iter().any(|t| !t.starts_with('-')) {
        return Err(PolicyRuleValidationError::new(
            "policy_prefix_flag_only",
            "commandPrefix cannot contain only flags; include a subcommand (for example 'cargo test')",
        ));
    }
    validate_policy_rule_spec_detailed(&prog, &tokens)
}

pub fn parse_command_prefix_rule(command_prefix: &str) -> Result<(String, Vec<String>), String> {
    parse_command_prefix_rule_detailed(command_prefix).map_err(|e| e.message)
}

pub fn format_rule_prefix(program: &str, prefix_tokens: &[String]) -> String {
    if prefix_tokens.is_empty() {
        program.to_string()
    } else {
        format!("{program} {}", prefix_tokens.join(" "))
    }
}
