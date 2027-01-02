use serde_json::{Value, json};
use workstation_cmd_guard::ShellAnalysis;
use workstation_protocol::GateChoice;

mod allowlist;
mod classification;
#[cfg(test)]
mod tests;

pub use allowlist::*;
pub use classification::*;

pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

pub fn canonical_json(v: &Value) -> String {
    fn canon(v: &Value) -> String {
        match v {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                let inner: Vec<String> = keys
                    .into_iter()
                    .map(|k| {
                        format!(
                            "{}:{}",
                            serde_json::to_string(k).unwrap_or_default(),
                            canon(&map[k])
                        )
                    })
                    .collect();
                format!("{{{}}}", inner.join(","))
            }
            Value::Array(arr) => {
                let items: Vec<String> = arr.iter().map(canon).collect();
                format!("[{}]", items.join(","))
            }
            other => serde_json::to_string(other).unwrap_or_default(),
        }
    }
    canon(v)
}

pub fn action_digest(action: &Value) -> String {
    format!("sha256:{}", sha256_hex(canonical_json(action).as_bytes()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorKind {
    LocalUser,
    Rollback,
    System,
    Agent,
    RemoteUser,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorContext {
    pub actor_id: String,
    pub kind: ActorKind,
    pub scopes: Vec<String>,
}

impl ActorContext {
    pub fn from_actor_id(actor: &str) -> Self {
        let a = actor.trim();
        let kind = match a {
            "local-user" | "desktop-nsh-studio" | "desktop" | "studio-test" => ActorKind::LocalUser,
            "rollback" => ActorKind::Rollback,
            "system" | "workflow_engine" => ActorKind::System,
            s if s.starts_with("agent") || s.starts_with("acp") || s.starts_with("omp") => {
                ActorKind::Agent
            }
            s if s.starts_with("remote") => ActorKind::RemoteUser,
            _ => ActorKind::LocalUser,
        };
        Self {
            actor_id: a.to_string(),
            kind,
            scopes: Vec::new(),
        }
    }

    pub fn from_transport(
        principal: impl Into<String>,
        is_local_full: bool,
        scopes: Vec<String>,
    ) -> Self {
        Self {
            actor_id: principal.into(),
            kind: if is_local_full {
                ActorKind::LocalUser
            } else {
                ActorKind::RemoteUser
            },
            scopes,
        }
    }

    pub fn with_requested_actor(&self, requested: Option<&str>) -> Self {
        if self.kind == ActorKind::RemoteUser {
            return self.clone();
        }
        match requested.map(str::trim).filter(|s| !s.is_empty()) {
            Some(req) => {
                let mut ctx = Self::from_actor_id(req);
                ctx.scopes = self.scopes.clone();
                ctx
            }
            None => self.clone(),
        }
    }

    pub fn is_remote(&self) -> bool {
        self.kind == ActorKind::RemoteUser
    }

    pub fn is_local_full(&self) -> bool {
        !self.is_remote()
    }

    pub fn has_scope(&self, required: &str) -> bool {
        if self.is_local_full() {
            return true;
        }
        self.has_explicit_scope(required)
    }

    pub fn has_explicit_scope(&self, required: &str) -> bool {
        self.scopes
            .iter()
            .any(|s| s == required || s == "local:all")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphMutationPolicy {
    pub allow_force_locked: bool,
    pub allow_force_unlocked_override: bool,
}

impl GraphMutationPolicy {
    pub fn for_actor(actor: &ActorContext) -> Self {
        match actor.kind {
            ActorKind::LocalUser | ActorKind::Rollback | ActorKind::System => Self {
                allow_force_locked: true,
                allow_force_unlocked_override: true,
            },
            ActorKind::Agent | ActorKind::RemoteUser => Self {
                allow_force_locked: false,
                allow_force_unlocked_override: false,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PolicyDecision {
    pub allowed_without_gate: bool,
    pub risk_class: String,
    pub reason: String,
    pub action_digest: String,
}

pub fn autonomy_rank(profile: &str) -> u8 {
    match profile {
        "A1" => 1,
        "A2" => 2,
        "A3" => 3,
        "A4" => 4,
        _ => 2,
    }
}

pub fn evaluate_shell_with_analysis(
    command: &str,
    cwd: &str,
    autonomy_profile: &str,
) -> (PolicyDecision, ShellAnalysis) {
    let analysis = workstation_cmd_guard::analyze(command);
    let action = json!({ "kind": "shell", "command": command, "cwd": cwd });
    let decision = classify_analysis(command, cwd, autonomy_profile, &analysis, action);
    (decision, analysis)
}

pub fn evaluate_shell(command: &str, cwd: &str, autonomy_profile: &str) -> PolicyDecision {
    evaluate_shell_with_analysis(command, cwd, autonomy_profile).0
}

pub fn risk_rank(risk: &str) -> u8 {
    match risk {
        "low" => 1,
        "medium" => 2,
        "high" => 3,
        "critical" => 4,
        _ => 3,
    }
}

pub fn gate_choices_for(risk_class: &str) -> Vec<GateChoice> {
    match risk_class {
        "critical" | "high" => vec![
            GateChoice {
                id: "allow_once".into(),
                label: "仅批准本次".into(),
                rule_prefixes: Vec::new(),
            },
            GateChoice {
                id: "reject_once".into(),
                label: "拒绝".into(),
                rule_prefixes: Vec::new(),
            },
        ],
        _ => vec![
            GateChoice {
                id: "allow_once".into(),
                label: "批准一次".into(),
                rule_prefixes: Vec::new(),
            },
            GateChoice {
                id: "allow_session".into(),
                label: "本任务内允许同类操作".into(),
                rule_prefixes: Vec::new(),
            },
            GateChoice {
                id: "allow_workspace".into(),
                label: "当前工作区始终允许".into(),
                rule_prefixes: Vec::new(),
            },
            GateChoice {
                id: "reject_once".into(),
                label: "拒绝".into(),
                rule_prefixes: Vec::new(),
            },
        ],
    }
}

fn is_safe_pool_reset_rm(argv: &[String]) -> bool {
    if argv.len() < 2 || workstation_cmd_guard::is_rm_recursive_force(argv) {
        return false;
    }
    let mut after_double_dash = false;
    let mut saw_target = false;
    for arg in &argv[1..] {
        if !after_double_dash && arg == "--" {
            after_double_dash = true;
            continue;
        }
        if !after_double_dash && arg.starts_with('-') {
            if arg == "--recursive" {
                return false;
            }
            if !arg.starts_with("--") && arg[1..].chars().any(|c| c == 'r' || c == 'R') {
                return false;
            }
            continue;
        }
        let path = std::path::Path::new(arg);
        if arg.trim().is_empty()
            || path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return false;
        }
        saw_target = true;
    }
    saw_target
}

/// Validates a pool slot `resetCmd` before storing or executing it.
/// Returns the shell policy profile (`"A2"` or `"A3"`) to pass to
/// `verify::run_shell_capture_with_policy`, or an error reason if rejected.
pub fn validate_pool_reset_command(cmd: &str, cwd: &str) -> Result<&'static str, String> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return Err("resetCmd must not be empty".into());
    }
    let (decision, analysis) = evaluate_shell_with_analysis(trimmed, cwd, "A2");
    if !analysis.parse_ok {
        return Err(format!(
            "resetCmd failed shell parsing: {}",
            analysis.reason.as_deref().unwrap_or("parse failed")
        ));
    }
    if analysis.invocations.is_empty() {
        return Err("resetCmd contains no executable command".into());
    }
    if !analysis.redirect_targets.is_empty() {
        return Err("resetCmd must not use shell file redirections".into());
    }
    if !analysis.network_urls.is_empty() {
        return Err("resetCmd must not reference network URLs".into());
    }
    if has_unsafe_allowlist_signal(&analysis.risk_signals)
        || analysis.risk_signals.iter().any(|s| {
            matches!(
                s.as_str(),
                "inline_script_execution" | "write_redirect" | "git_rebase"
            )
        })
    {
        return Err(format!(
            "resetCmd contains blocked shell risk signals: {}",
            analysis.risk_signals.join(", ")
        ));
    }
    for inv in &analysis.invocations {
        let prog = workstation_cmd_guard::normalize_program_name(&inv.program);
        if matches!(
            prog,
            "sh" | "bash"
                | "zsh"
                | "dash"
                | "ash"
                | "ksh"
                | "python"
                | "python3"
                | "node"
                | "perl"
                | "ruby"
                | "awk"
                | "php"
                | "lua"
                | "osascript"
                | "curl"
                | "wget"
                | "nc"
                | "ncat"
                | "ssh"
                | "scp"
                | "rsync"
                | "eval"
        ) {
            return Err(format!(
                "resetCmd program '{}' is not allowed in pool reset commands",
                prog
            ));
        }
    }
    if decision.allowed_without_gate {
        return Ok("A2");
    }
    if matches!(decision.risk_class.as_str(), "high" | "critical") {
        return Err(format!(
            "resetCmd blocked by shell policy (risk={}): {}",
            decision.risk_class, decision.reason
        ));
    }
    let only_safe_cleanup_signals = analysis.risk_signals.iter().all(|s| {
        matches!(
            s.as_str(),
            "dangerous_program:rm" | "git_clean" | "git:clean" | "git:checkout" | "git:restore"
        ) || is_safe_readonly_git_signal(s)
    });
    if !only_safe_cleanup_signals {
        return Err(format!(
            "resetCmd blocked by shell policy (risk={}): {}",
            decision.risk_class, decision.reason
        ));
    }
    for inv in &analysis.invocations {
        let prog = workstation_cmd_guard::normalize_program_name(&inv.program);
        let sub = inv.subcommand.as_deref().unwrap_or("");
        if prog == "rm" {
            if !is_safe_pool_reset_rm(&inv.argv) {
                return Err(
                    "resetCmd rm must be non-recursive and target relative paths inside the slot"
                        .into(),
                );
            }
        } else if matches!(prog, "unlink" | "shred" | "chmod" | "chown" | "gh" | "glab") {
            return Err(format!(
                "resetCmd program '{}' is not allowed in pool reset commands",
                prog
            ));
        } else if prog == "git" && matches!(sub, "push" | "reset" | "merge" | "rebase") {
            return Err(format!(
                "resetCmd git subcommand '{}' is not allowed in pool reset commands",
                sub
            ));
        }
    }
    Ok("A3")
}
