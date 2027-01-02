mod repo;
mod workflow;

use crate::cli::{Command, GateSubcommand, PoolSubcommand};
use serde_json::{Value, json};
use workstation_server::cli_output::CliError;

pub(super) fn split_csv(opt: Option<&str>) -> Vec<String> {
    opt.map(|s| {
        s.split(',')
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect()
    })
    .unwrap_or_default()
}

pub(super) fn load_spec_json(
    file: Option<&str>,
    workflow_spec: Option<&str>,
) -> Result<Value, CliError> {
    let raw = file.or(workflow_spec).ok_or_else(|| {
        CliError::validation(
            "INVALID_ARGUMENT",
            "A workflow spec is required.",
            "Pass `--file <spec.json>` or `--workflow-spec <json-or-path>`.",
        )
    })?;
    let txt = if raw.trim_start().starts_with('{') {
        raw.to_string()
    } else {
        std::fs::read_to_string(raw).map_err(|e| {
            CliError::validation(
                "INVALID_SPEC_FILE",
                format!("Unable to read spec file '{}': {}", raw, e),
                "Verify the file path exists and is readable.",
            )
        })?
    };
    serde_json::from_str::<Value>(&txt).map_err(|e| {
        CliError::validation(
            "INVALID_SPEC_JSON",
            format!("Invalid workflow spec JSON: {}", e),
            "Ensure the spec is valid JSON.",
        )
    })
}

pub(crate) fn non_empty_trimmed(opt: &Option<String>) -> Option<String> {
    opt.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn require_task_id(
    task: &Option<String>,
    task_id: &Option<String>,
    cmd_name: &str,
) -> Result<String, CliError> {
    non_empty_trimmed(task)
        .or_else(|| non_empty_trimmed(task_id))
        .ok_or_else(|| {
            CliError::validation(
                "INVALID_ARGUMENT",
                format!("Task ID is required for `workstation {}`.", cmd_name),
                "Pass `<task_id>` or `--task <task_id>` (run `workstation list` to see task IDs).",
            )
        })
}

pub(crate) fn build_rpc_request(cmd: &Command) -> Result<Value, CliError> {
    Ok(match cmd {
        Command::Doctor => json!({ "method": "doctor", "params": {} }),
        Command::Overview { limit } => {
            json!({ "method": "workstation.overview", "params": { "limit": limit } })
        }
        Command::List { status, limit } => {
            json!({ "method": "task.list", "params": { "limit": limit, "status": status } })
        }
        Command::Get { task, task_id } => json!({
            "method": "workstation.mission",
            "params": { "taskId": task.clone().or_else(|| task_id.clone()).unwrap_or_default() }
        }),
        Command::Launch {
            goal,
            mode,
            cwd,
            no_start,
            verify,
            autonomy,
            isolation,
            driver,
            driver_command,
            budget,
            max_attempts,
            protected,
            title,
            workflow_spec,
            tpl,
            template_version,
            goal_parts,
        } => {
            let goal_text = goal.clone().unwrap_or_else(|| goal_parts.join(" "));
            let protected_paths: Vec<String> = protected
                .iter()
                .flat_map(|s| s.split(','))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let wf_spec = match workflow_spec {
                Some(v) => {
                    let txt = if v.trim_start().starts_with('{') {
                        v.clone()
                    } else {
                        std::fs::read_to_string(v).map_err(|e| {
                            CliError::validation(
                                "INVALID_SPEC_FILE",
                                format!("Unable to read --workflow-spec '{}': {}", v, e),
                                "Verify the file path exists and is readable.",
                            )
                        })?
                    };
                    Some(serde_json::from_str::<Value>(&txt).map_err(|e| {
                        CliError::validation(
                            "INVALID_SPEC_JSON",
                            format!("Invalid --workflow-spec JSON: {}", e),
                            "Ensure the workflow spec is valid JSON.",
                        )
                    })?)
                }
                None => None,
            };
            json!({
                "method": "workstation.launch",
                "params": {
                    "goal": goal_text,
                    "mode": mode,
                    "cwd": cwd,
                    "autoStart": !no_start,
                    "verifyCommands": verify,
                    "autonomyProfile": autonomy,
                    "isolationMode": isolation,
                    "driverKind": driver,
                    "driverCommand": driver_command,
                    "budgetUsd": budget,
                    "maxAttempts": max_attempts,
                    "protectedPaths": protected_paths,
                    "title": title,
                    "workflowSpec": wf_spec,
                    "templateId": tpl,
                    "templateVersion": template_version,
                }
            })
        }
        Command::Workflow { task, sub } => workflow::build_workflow_request(task, sub)?,
        Command::Steer { task, text, mode } => json!({
            "method": "prompt.submit",
            "params": {
                "taskId": task,
                "text": text,
                "mode": mode,
            }
        }),
        Command::Cancel { task, task_id } => json!({
            "method": "task.cancel",
            "params": { "taskId": task.clone().or_else(|| task_id.clone()) }
        }),
        Command::Pause { task, task_id } => {
            let tid = require_task_id(task, task_id, "pause")?;
            json!({ "method": "task.pause", "params": { "taskId": tid } })
        }
        Command::Resume { task, task_id } => {
            let tid = require_task_id(task, task_id, "resume")?;
            json!({ "method": "task.resume", "params": { "taskId": tid } })
        }
        Command::Retry { task, task_id } => {
            let tid = require_task_id(task, task_id, "retry")?;
            json!({ "method": "task.retry", "params": { "taskId": tid } })
        }
        Command::Interrupt { task, task_id } => {
            let tid = require_task_id(task, task_id, "interrupt")?;
            json!({ "method": "turn.interrupt", "params": { "taskId": tid } })
        }
        Command::Archive {
            task,
            unarchive,
            task_id,
        } => {
            let tid = require_task_id(task, task_id, "archive")?;
            json!({
                "method": "task.archive",
                "params": { "taskId": tid, "archived": !*unarchive }
            })
        }
        Command::Delete { task, task_id } => {
            let tid = require_task_id(task, task_id, "delete")?;
            json!({ "method": "task.delete", "params": { "taskId": tid } })
        }
        Command::Verify { task, task_id } => {
            let tid = require_task_id(task, task_id, "verify")?;
            json!({ "method": "verify.run", "params": { "taskId": tid } })
        }
        Command::Repo { sub } => repo::build_repo_request(sub)?,
        Command::Gate { status, sub: None } => json!({
            "method": "gate.list",
            "params": { "status": status }
        }),
        Command::Gate {
            sub: Some(GateSubcommand::Resolve { .. }),
            ..
        } => {
            unreachable!(
                "gate resolve is handled asynchronously so missing --choice can query recommended choice"
            )
        }
        Command::Pool { sub } => match sub {
            Some(PoolSubcommand::Import { paths }) => {
                let filtered: Vec<String> =
                    paths.iter().filter(|s| !s.contains('=')).cloned().collect();
                json!({ "method": "pool.import", "params": { "paths": filtered } })
            }
            None => json!({ "method": "pool.list", "params": {} }),
        },
        Command::Devices => json!({ "method": "device.list", "params": {} }),
        Command::Diff { task, cwd } => {
            json!({ "method": "repo.diff", "params": { "taskId": task, "cwd": cwd } })
        }
        Command::Apply { task, task_id } => {
            let tid = require_task_id(task, task_id, "apply")?;
            json!({ "method": "repo.applyToBase", "params": { "taskId": tid } })
        }
        Command::Open { .. } => {
            unreachable!("open is handled asynchronously via workstation.mission + local launcher")
        }
        Command::Schemas => {
            unreachable!("schemas is handled offline before RpcPipe::connect")
        }
    })
}
