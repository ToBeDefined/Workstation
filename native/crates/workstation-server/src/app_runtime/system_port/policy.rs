use crate::AppState;
use crate::app_runtime::app_err_from_rpc;
use std::sync::Arc;
use workstation_application::{AppError, BoxFuture};
use workstation_protocol::{
    AddPolicyRuleInput, AnalyzeCommandResponse, PolicyRuleListResponse, PolicyRuleResponse,
};

pub(super) fn analyze_command<'a>(
    state: &'a Arc<AppState>,
    command: &str,
    cwd: &str,
    autonomy_profile: &str,
) -> BoxFuture<'a, AnalyzeCommandResponse> {
    let cmd = command.to_string();
    let cwd = cwd.to_string();
    let prof = autonomy_profile.to_string();
    Box::pin(async move {
        let rules = state
            .store
            .list_active_policy_rules_for_workspace(&cwd)
            .await;
        let (dec, _, matched_rule) =
            workstation_application::policy::evaluate_shell_with_rules(&cmd, &cwd, &prof, &rules);
        Ok(AnalyzeCommandResponse {
            allowed_without_gate: dec.allowed_without_gate,
            risk_class: dec.risk_class,
            reason: dec.reason,
            action_digest: dec.action_digest,
            matched_rule,
        })
    })
}

pub(super) fn list_policy_rules<'a>(
    state: &'a Arc<AppState>,
    scope: Option<String>,
    workspace_root: Option<String>,
) -> BoxFuture<'a, PolicyRuleListResponse> {
    Box::pin(async move {
        let rules = state
            .store
            .list_policy_rules(scope, workspace_root)
            .await
            .map_err(app_err_from_rpc)?;
        Ok(PolicyRuleListResponse { rules })
    })
}

pub(super) fn add_policy_rule<'a>(
    state: &'a Arc<AppState>,
    input: AddPolicyRuleInput,
    created_by: &str,
) -> BoxFuture<'a, PolicyRuleResponse> {
    let created_by = created_by.to_string();
    Box::pin(async move {
        let workspace_root = input.workspace_root.as_deref();
        let scope = input
            .scope
            .as_deref()
            .unwrap_or(if workspace_root.is_some() {
                "workspace"
            } else {
                "global"
            });
        let max_risk_class = input.max_risk_class.as_deref().unwrap_or("medium");
        let (program, prefix_tokens) = if let Some(cmd_prefix) = input
            .command_prefix
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            workstation_application::policy::parse_command_prefix_rule_detailed(cmd_prefix)
                .map_err(|e| AppError::invalid_with_reason(e.message, e.reason_code))?
        } else {
            let prog = input
                .program
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    AppError::invalid_with_reason(
                        "commandPrefix or program is required",
                        "policy_prefix_empty",
                    )
                })?;
            let tokens: Vec<String> = input.prefix_tokens.clone();
            workstation_application::policy::validate_policy_rule_spec_detailed(prog, &tokens)
                .map_err(|e| AppError::invalid_with_reason(e.message, e.reason_code))?
        };
        let rule = state
            .store
            .add_policy_rule(
                scope,
                workspace_root,
                &program,
                prefix_tokens,
                max_risk_class,
                &created_by,
            )
            .await
            .map_err(app_err_from_rpc)?;
        Ok(PolicyRuleResponse { rule })
    })
}

pub(super) fn delete_policy_rule<'a>(state: &'a Arc<AppState>, id: &str) -> BoxFuture<'a, ()> {
    let id = id.to_string();
    Box::pin(async move {
        state
            .store
            .delete_policy_rule(&id)
            .await
            .map(|_| ())
            .map_err(app_err_from_rpc)
    })
}
