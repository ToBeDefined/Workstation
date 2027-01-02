use super::{load_spec_json, split_csv};
use crate::cli::WorkflowSubcommand;
use serde_json::{Value, json};
use workstation_server::cli_output::CliError;

pub(super) fn build_workflow_request(
    task: &Option<String>,
    sub: &Option<WorkflowSubcommand>,
) -> Result<Value, CliError> {
    Ok(match sub {
        None => json!({ "method": "workflow.getGraph", "params": { "taskId": task } }),
        Some(WorkflowSubcommand::Show { task: t, task_id }) => json!({
            "method": "workflow.getGraph",
            "params": { "taskId": t.clone().or_else(|| task.clone()).or_else(|| task_id.clone()) }
        }),
        Some(WorkflowSubcommand::Add {
            task: t,
            node,
            title,
            kind,
            goal,
            command,
            deps,
            after,
            before,
            ver,
            idem,
            reason,
        }) => {
            let node_id = node.clone().unwrap_or_default();
            let node_title = title
                .clone()
                .or_else(|| node.clone())
                .unwrap_or_else(|| "New node".into());
            let ops = vec![json!({
                "op": "addNode",
                "node": {
                    "id": node_id,
                    "title": node_title,
                    "kind": kind,
                    "goal": goal,
                    "command": command,
                    "verifyCommands": [],
                    "dependsOn": split_csv(deps.as_deref()),
                },
                "insertAfter": split_csv(after.as_deref()),
                "before": split_csv(before.as_deref()),
            })];
            json!({
                "method": "workflow.mutate",
                "params": {
                    "taskId": t.clone().or_else(|| task.clone()),
                    "ops": ops,
                    "expectedGraphVersion": ver,
                    "idempotencyKey": idem,
                    "reason": reason.clone().unwrap_or_else(|| "workstation workflow add".into()),
                    "actor": "workstation-cli",
                }
            })
        }
        Some(WorkflowSubcommand::Remove {
            task: t,
            node,
            id,
            rewire,
            force,
            ver,
            idem,
            reason,
        }) => {
            let ops = vec![json!({
                "op": "removeNode",
                "nodeId": node.clone().or_else(|| id.clone()),
                "rewire": rewire,
                "force": force,
            })];
            json!({
                "method": "workflow.mutate",
                "params": {
                    "taskId": t.clone().or_else(|| task.clone()),
                    "ops": ops,
                    "expectedGraphVersion": ver,
                    "idempotencyKey": idem,
                    "reason": reason.clone().unwrap_or_else(|| "workstation workflow remove".into()),
                    "actor": "workstation-cli",
                }
            })
        }
        Some(WorkflowSubcommand::Retry {
            task: t,
            node,
            id,
            downstream,
            ver,
            idem,
            reason,
        }) => {
            let ops = vec![json!({
                "op": "retryNode",
                "nodeId": node.clone().or_else(|| id.clone()),
                "includeDownstream": downstream,
            })];
            json!({
                "method": "workflow.mutate",
                "params": {
                    "taskId": t.clone().or_else(|| task.clone()),
                    "ops": ops,
                    "expectedGraphVersion": ver,
                    "idempotencyKey": idem,
                    "reason": reason.clone().unwrap_or_else(|| "workstation workflow retry".into()),
                    "actor": "workstation-cli",
                }
            })
        }
        Some(WorkflowSubcommand::Parallel {
            task: t,
            max,
            ver,
            idem,
            reason,
        }) => {
            let ops = vec![json!({
                "op": "setMaxParallel",
                "maxParallel": max,
            })];
            json!({
                "method": "workflow.mutate",
                "params": {
                    "taskId": t.clone().or_else(|| task.clone()),
                    "ops": ops,
                    "expectedGraphVersion": ver,
                    "idempotencyKey": idem,
                    "reason": reason.clone().unwrap_or_else(|| "workstation workflow parallel".into()),
                    "actor": "workstation-cli",
                }
            })
        }
        Some(WorkflowSubcommand::Templates {
            category,
            query,
            limit,
        }) => json!({
            "method": "workflow.listTemplates",
            "params": {
                "category": category,
                "query": query,
                "limit": limit,
            }
        }),
        Some(WorkflowSubcommand::TemplateGet {
            id,
            tpl,
            template_id,
        }) => json!({
            "method": "workflow.getTemplate",
            "params": {
                "id": id.clone().or_else(|| tpl.clone()).or_else(|| template_id.clone()).unwrap_or_default()
            }
        }),
        Some(WorkflowSubcommand::TemplateCreate {
            file,
            workflow_spec,
            id,
            tpl,
            name,
            title,
            category,
            note,
        }) => {
            let spec = load_spec_json(file.as_deref(), workflow_spec.as_deref())?;
            json!({
                "method": "workflow.createTemplate",
                "params": {
                    "id": id.clone().or_else(|| tpl.clone()),
                    "name": name.clone().or_else(|| title.clone()).unwrap_or_else(|| "Custom workflow template".into()),
                    "category": category,
                    "note": note,
                    "spec": spec,
                    "publish": true,
                }
            })
        }
        Some(WorkflowSubcommand::TemplatePublish {
            file,
            workflow_spec,
            id,
            tpl,
            note,
            ver,
        }) => {
            let spec = load_spec_json(file.as_deref(), workflow_spec.as_deref())?;
            json!({
                "method": "workflow.publishTemplate",
                "params": {
                    "id": id.clone().or_else(|| tpl.clone()).unwrap_or_default(),
                    "note": note,
                    "spec": spec,
                    "expectedHeadVersion": ver,
                }
            })
        }
        Some(WorkflowSubcommand::Apply {
            task: t,
            file,
            workflow_spec,
            no_start,
            ver,
            reason,
        }) => {
            let spec = load_spec_json(file.as_deref(), workflow_spec.as_deref())?;
            json!({
                "method": "workflow.applySpec",
                "params": {
                    "taskId": t.clone().or_else(|| task.clone()),
                    "spec": spec,
                    "start": !no_start,
                    "expectedGraphVersion": ver,
                    "actor": "workstation-cli",
                    "reason": reason.clone().unwrap_or_else(|| "workstation workflow apply".into()),
                }
            })
        }
        Some(WorkflowSubcommand::Validate {
            file,
            workflow_spec,
            cwd,
            template,
        }) => {
            let spec = load_spec_json(file.as_deref(), workflow_spec.as_deref())?;
            json!({
                "method": "workflow.validate",
                "params": {
                    "spec": spec,
                    "cwd": cwd,
                    "mode": if *template { "template" } else { "instance" },
                }
            })
        }
        Some(WorkflowSubcommand::History { task: t, limit }) => json!({
            "method": "workflow.history",
            "params": {
                "taskId": t.clone().or_else(|| task.clone()),
                "limit": limit,
            }
        }),
        Some(WorkflowSubcommand::Rollback {
            task: t,
            target_version,
            ver,
        }) => json!({
            "method": "workflow.rollback",
            "params": {
                "taskId": t.clone().or_else(|| task.clone()),
                "targetGraphVersion": target_version.or(*ver),
                "expectedGraphVersion": ver,
            }
        }),
    })
}
