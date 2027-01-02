use super::non_empty_trimmed;
use crate::cli::RepoSubcommand;
use serde_json::{Value, json};
use workstation_server::cli_output::CliError;

fn require_repo_target(
    task: &Option<String>,
    cwd: &Option<String>,
    sub_name: &str,
) -> Result<(), CliError> {
    if non_empty_trimmed(task).is_none() && non_empty_trimmed(cwd).is_none() {
        return Err(CliError::validation(
            "INVALID_ARGUMENT",
            format!(
                "Either `--task <task_id>` or `--cwd <path>` is required for `workstation repo {}`.",
                sub_name
            ),
            format!(
                "Re-run `workstation repo {}` with `--task <task_id>` or `--cwd <path>`.",
                sub_name
            ),
        ));
    }
    Ok(())
}

fn require_repo_path(
    path: &Option<String>,
    path_arg: &Option<String>,
    sub_name: &str,
) -> Result<String, CliError> {
    non_empty_trimmed(path)
        .or_else(|| non_empty_trimmed(path_arg))
        .ok_or_else(|| {
            CliError::validation(
                "INVALID_ARGUMENT",
                format!(
                    "A file path is required for `workstation repo {}`.",
                    sub_name
                ),
                format!(
                    "Pass `<path>` or `--path <path>` to `workstation repo {}`.",
                    sub_name
                ),
            )
        })
}

pub(super) fn build_repo_request(sub: &RepoSubcommand) -> Result<Value, CliError> {
    Ok(match sub {
        RepoSubcommand::Diff { task, cwd } => json!({
            "method": "repo.diff",
            "params": { "taskId": task, "cwd": cwd }
        }),
        RepoSubcommand::Stage {
            task,
            cwd,
            path,
            path_arg,
        } => {
            require_repo_target(task, cwd, "stage")?;
            let p = require_repo_path(path, path_arg, "stage")?;
            json!({
                "method": "repo.stage",
                "params": { "taskId": task, "cwd": cwd, "path": p }
            })
        }
        RepoSubcommand::Unstage {
            task,
            cwd,
            path,
            path_arg,
        } => {
            require_repo_target(task, cwd, "unstage")?;
            let p = require_repo_path(path, path_arg, "unstage")?;
            json!({
                "method": "repo.unstage",
                "params": { "taskId": task, "cwd": cwd, "path": p }
            })
        }
        RepoSubcommand::Discard {
            task,
            cwd,
            path,
            path_arg,
        } => {
            require_repo_target(task, cwd, "discard")?;
            let p = require_repo_path(path, path_arg, "discard")?;
            json!({
                "method": "repo.discard",
                "params": { "taskId": task, "cwd": cwd, "path": p }
            })
        }
        RepoSubcommand::Commit {
            task,
            cwd,
            message,
            branch,
            paths,
            stage_all,
        } => {
            require_repo_target(task, cwd, "commit")?;
            if message.trim().is_empty() {
                return Err(CliError::validation(
                    "INVALID_ARGUMENT",
                    "Commit message cannot be empty.",
                    "Pass a non-empty commit message with `--message \"...\"`.",
                ));
            }
            json!({
                "method": "repo.commit",
                "params": {
                    "taskId": task,
                    "cwd": cwd,
                    "message": message,
                    "branch": branch,
                    "paths": paths,
                    "stageAll": if *stage_all { Some(true) } else { None::<bool> },
                }
            })
        }
        RepoSubcommand::Push {
            task,
            cwd,
            remote,
            branch,
            force,
            force_with_lease,
        } => {
            require_repo_target(task, cwd, "push")?;
            json!({
                "method": "repo.push",
                "params": {
                    "taskId": task,
                    "cwd": cwd,
                    "remote": remote,
                    "branch": branch,
                    "force": if *force { Some(true) } else { None::<bool> },
                    "forceWithLease": if *force_with_lease { Some(true) } else { None::<bool> },
                }
            })
        }
        RepoSubcommand::DraftPr {
            task,
            cwd,
            source_branch,
            target_branch,
            title,
            body,
        } => {
            require_repo_target(task, cwd, "draft-pr")?;
            if source_branch.trim().is_empty() {
                return Err(CliError::validation(
                    "INVALID_ARGUMENT",
                    "Source branch cannot be empty.",
                    "Pass `--source-branch <branch>`.",
                ));
            }
            if title.trim().is_empty() {
                return Err(CliError::validation(
                    "INVALID_ARGUMENT",
                    "Pull request title cannot be empty.",
                    "Pass `--title \"...\"`.",
                ));
            }
            json!({
                "method": "github.createDraftPr",
                "params": {
                    "taskId": task,
                    "cwd": cwd,
                    "sourceBranch": source_branch,
                    "targetBranch": target_branch,
                    "title": title,
                    "body": body,
                    "draft": true,
                }
            })
        }
    })
}
