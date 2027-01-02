use crate::state::*;

mod draft_delivery;
mod mr_feed;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum DraftStepStatus {
    #[default]
    Idle,
    InProgress(String),
    Succeeded(String),
    Failed(String),
}

impl DraftStepStatus {
    pub fn message(&self) -> &str {
        match self {
            Self::Idle => "",
            Self::InProgress(msg) | Self::Succeeded(msg) | Self::Failed(msg) => msg.as_str(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum DraftMrResult {
    #[default]
    Idle,
    Succeeded(String),
    Failed(String),
}

impl DraftMrResult {
    pub fn message(&self) -> &str {
        match self {
            Self::Idle => "",
            Self::Succeeded(msg) | Self::Failed(msg) => msg.as_str(),
        }
    }
}

pub(super) const MR_CHECKS_POLL_INTERVAL_MS: u64 = 30_000;

pub(super) fn format_gh_auth_recovery_message(err: &RpcError) -> Option<String> {
    if err.code == "GH_CLI_UNAVAILABLE" {
        return Some(
            "GitHub CLI (`gh`) is not installed or not in PATH. Install `gh` (e.g. `brew install gh`) and run `gh auth login`, then click Refresh."
                .to_string(),
        );
    }
    if err.code == "GH_AUTH_REQUIRED" {
        return Some(
            "GitHub CLI is not authenticated. Run `gh auth login` in your terminal, then click Refresh."
                .to_string(),
        );
    }
    None
}

pub fn format_ci_check_steer_prompt(pr: &MRItem, check: &PrCheckItem) -> String {
    let mut lines = vec![format!(
        "GitHub PR #{} ({}) has a failing CI check:",
        pr.iid, pr.title
    )];
    lines.push(format!("- Check: {}", check.name));
    if !check.workflow.trim().is_empty() {
        lines.push(format!("- Workflow: {}", check.workflow.trim()));
    }
    if !check.raw_state.trim().is_empty() {
        lines.push(format!("- State: {}", check.raw_state.trim()));
    }
    if !check.description.trim().is_empty() {
        lines.push(format!("- Summary: {}", check.description.trim()));
    }
    if !check.link.trim().is_empty() {
        lines.push(format!("- Link: {}", check.link.trim()));
    }
    lines.push(
        "Please investigate why this CI check failed, fix the root cause, and run the relevant local checks/tests to verify."
            .to_string(),
    );
    lines.join("\n")
}

pub fn format_pr_comment_steer_prompt(pr: &MRItem, comment: &PrCommentItem) -> String {
    let mut lines = vec![format!(
        "Address this reviewer feedback on GitHub PR #{} ({}):",
        pr.iid, pr.title
    )];
    lines.push(format!("- Reviewer: @{}", comment.author));
    if let Some(ref path) = comment.path {
        let loc = match comment.line {
            Some(l) if l > 0 => format!("{path}:{l}"),
            _ => path.clone(),
        };
        lines.push(format!("- Location: {loc}"));
    }
    lines.push(format!("- Comment:\n{}", comment.body.trim()));
    if !comment.url.trim().is_empty() {
        lines.push(format!("- Link: {}", comment.url.trim()));
    }
    lines.push(
        "Please apply the requested change cleanly and verify with the relevant tests.".to_string(),
    );
    lines.join("\n")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DraftDeliverySteps {
    pub commit_step: Option<u8>,
    pub push_step: Option<u8>,
    pub create_step: u8,
    pub total_steps: u8,
}

pub(crate) fn draft_delivery_steps(need_commit: bool, need_push: bool) -> DraftDeliverySteps {
    let mut step = 0_u8;
    let commit_step = if need_commit {
        step += 1;
        Some(step)
    } else {
        None
    };
    let push_step = if need_push {
        step += 1;
        Some(step)
    } else {
        None
    };
    step += 1;
    DraftDeliverySteps {
        commit_step,
        push_step,
        create_step: step,
        total_steps: step,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_ci_check_steer_prompt_includes_pr_and_check_context() {
        let pr = MRItem {
            iid: 142,
            title: "feat: implement auth middleware".to_string(),
            source_branch: "workstation/task-auth".to_string(),
            target_branch: "main".to_string(),
            ..Default::default()
        };
        let check = PrCheckItem {
            name: "cargo-test".to_string(),
            status: "fail".to_string(),
            raw_state: "FAILURE".to_string(),
            link: "https://github.com/org/repo/actions/runs/99".to_string(),
            workflow: "CI".to_string(),
            ..Default::default()
        };
        let prompt = format_ci_check_steer_prompt(&pr, &check);
        assert!(prompt.contains("#142"));
        assert!(prompt.contains("feat: implement auth middleware"));
        assert!(prompt.contains("cargo-test"));
        assert!(prompt.contains("FAILURE"));
        assert!(prompt.contains("https://github.com/org/repo/actions/runs/99"));
    }

    #[test]
    fn format_pr_comment_steer_prompt_includes_file_line_author_and_body() {
        let pr = MRItem {
            iid: 142,
            title: "feat: implement auth middleware".to_string(),
            ..Default::default()
        };
        let comment = PrCommentItem {
            id: "c1".to_string(),
            author: "sarah_dev".to_string(),
            body: "Can we cache the JWT public key?".to_string(),
            path: Some("src/auth/jwt.rs".to_string()),
            line: Some(42),
            url: "https://github.com/org/repo/pull/142#discussion_r1".to_string(),
            ..Default::default()
        };
        let prompt = format_pr_comment_steer_prompt(&pr, &comment);
        assert!(prompt.contains("#142"));
        assert!(prompt.contains("@sarah_dev"));
        assert!(prompt.contains("src/auth/jwt.rs:42"));
        assert!(prompt.contains("Can we cache the JWT public key?"));
        assert!(prompt.contains("https://github.com/org/repo/pull/142#discussion_r1"));
    }

    #[test]
    fn format_gh_auth_recovery_message_maps_cli_and_auth_error_codes() {
        let unavailable =
            format_gh_auth_recovery_message(&RpcError::new("GH_CLI_UNAVAILABLE", "gh not found"))
                .expect("should match unavailable");
        assert!(unavailable.contains("gh auth login"));
        let auth_req =
            format_gh_auth_recovery_message(&RpcError::new("GH_AUTH_REQUIRED", "token expired"))
                .expect("should match auth required");
        assert!(auth_req.contains("gh auth login"));
        assert!(format_gh_auth_recovery_message(&RpcError::new("INTERNAL", "unrelated")).is_none());
    }

    #[test]
    fn draft_delivery_steps_computes_dynamic_step_counts() {
        assert_eq!(
            draft_delivery_steps(false, false),
            DraftDeliverySteps {
                commit_step: None,
                push_step: None,
                create_step: 1,
                total_steps: 1,
            }
        );
        assert_eq!(
            draft_delivery_steps(false, true),
            DraftDeliverySteps {
                commit_step: None,
                push_step: Some(1),
                create_step: 2,
                total_steps: 2,
            }
        );
        assert_eq!(
            draft_delivery_steps(true, false),
            DraftDeliverySteps {
                commit_step: Some(1),
                push_step: None,
                create_step: 2,
                total_steps: 2,
            }
        );
        assert_eq!(
            draft_delivery_steps(true, true),
            DraftDeliverySteps {
                commit_step: Some(1),
                push_step: Some(2),
                create_step: 3,
                total_steps: 3,
            }
        );
    }
}
