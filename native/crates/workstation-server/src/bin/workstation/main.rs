use clap::{CommandFactory, Parser};
use serde_json::{Value, json};
use std::path::PathBuf;
use workstation_server::cli_output::{CliError, format_error, format_success};
use workstation_server::rpc_pipe::RpcPipe;

mod cli;
mod request_builder;

use cli::{Cli, Command, GateSubcommand};
use request_builder::{build_rpc_request, non_empty_trimmed};

fn resolve_socket(cli: &Cli) -> PathBuf {
    cli.socket
        .clone()
        .or_else(|| {
            std::env::var("WORKSTATION_CORE_SOCKET")
                .ok()
                .map(PathBuf::from)
        })
        .unwrap_or_else(|| {
            let h = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
            PathBuf::from(h).join(".workstation/workstation.sock")
        })
}

fn emit_error_and_exit(err: &CliError, json_mode: bool) -> ! {
    eprintln!("{}", format_error(err, json_mode));
    std::process::exit(err.exit_code);
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();

    let Some(cmd) = &cli.command else {
        let mut c = Cli::command();
        let _ = c.print_help();
        println!();
        return;
    };

    if matches!(cmd, Command::Schemas) {
        println!(
            "{}",
            serde_json::to_string_pretty(&workstation_server::types::export_json_schemas())
                .unwrap_or_default()
        );
        return;
    }

    let socket = resolve_socket(&cli);
    let pipe = match RpcPipe::connect(&socket).await {
        Ok(p) => p,
        Err(e) => {
            let err = CliError::bridge_unavailable(&socket, &e);
            emit_error_and_exit(&err, cli.json);
        }
    };

    let req: Value = match cmd {
        Command::Open {
            task,
            task_id,
            editor,
            finder,
            base,
        } => {
            let Some(tid) = task
                .clone()
                .or_else(|| task_id.clone())
                .filter(|s| !s.trim().is_empty())
            else {
                eprintln!("task_id required: workstation open <task_id>");
                std::process::exit(2);
            };
            let mission = match pipe
                .request("workstation.mission", json!({ "taskId": tid }), 15_000)
                .await
            {
                Ok(v) => v,
                Err(e) => {
                    println!(
                        "{}",
                        json!({ "error": { "code": e.code, "message": e.message, "reasonCode": e.reason_code } })
                    );
                    std::process::exit(3);
                }
            };
            let task_obj = mission.get("task").unwrap_or(&Value::Null);
            let target_path = if *base {
                task_obj.get("cwd").and_then(Value::as_str).unwrap_or("")
            } else {
                task_obj
                    .get("effectiveCwd")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| task_obj.get("cwd").and_then(Value::as_str))
                    .unwrap_or("")
            };
            if target_path.trim().is_empty() {
                println!(
                    "{}",
                    json!({ "error": { "code": "NOT_FOUND", "message": "task has no workspace directory" } })
                );
                std::process::exit(3);
            }
            if *finder {
                match workstation_server::editor::reveal_in_finder(target_path) {
                    Ok(p) => {
                        println!(
                            "{}",
                            json!({
                                "ok": true,
                                "taskId": tid,
                                "action": "reveal_in_finder",
                                "path": p.to_string_lossy(),
                            })
                        );
                        return;
                    }
                    Err(msg) => {
                        println!(
                            "{}",
                            json!({ "error": { "code": "OPEN_FAILED", "message": msg } })
                        );
                        std::process::exit(3);
                    }
                }
            }
            let chosen_editor = if let Some(ed) = editor.as_deref().filter(|s| !s.trim().is_empty())
            {
                ed.to_string()
            } else {
                let detected = workstation_server::editor::detect_installed_editors();
                if let Some(first) = detected.first() {
                    first.id.to_string()
                } else {
                    match workstation_server::editor::reveal_in_finder(target_path) {
                        Ok(p) => {
                            println!(
                                "{}",
                                json!({
                                    "ok": true,
                                    "taskId": tid,
                                    "action": "reveal_in_finder",
                                    "path": p.to_string_lossy(),
                                })
                            );
                            return;
                        }
                        Err(msg) => {
                            println!(
                                "{}",
                                json!({ "error": { "code": "OPEN_FAILED", "message": msg } })
                            );
                            std::process::exit(3);
                        }
                    }
                }
            };
            match workstation_server::editor::open_in_editor(&chosen_editor, target_path) {
                Ok(ed) => {
                    println!(
                        "{}",
                        json!({
                            "ok": true,
                            "taskId": tid,
                            "editor": ed.id,
                            "editorName": ed.name,
                            "path": target_path,
                        })
                    );
                    return;
                }
                Err(msg) => {
                    println!(
                        "{}",
                        json!({ "error": { "code": "OPEN_FAILED", "message": msg } })
                    );
                    std::process::exit(3);
                }
            }
        }
        Command::Gate {
            sub:
                Some(GateSubcommand::Resolve {
                    id,
                    gate_id,
                    choice,
                    note,
                    text,
                    digest,
                    rev,
                }),
            ..
        } => {
            let resolved_id = match non_empty_trimmed(id).or_else(|| non_empty_trimmed(gate_id)) {
                Some(v) => v,
                None => {
                    let err = CliError::validation(
                        "INVALID_ARGUMENT",
                        "Gate ID is required for `workstation gate resolve`.",
                        "Pass `<gate_id>` or `--id <gate_id>` (run `workstation gate` to list open gates).",
                    );
                    emit_error_and_exit(&err, cli.json);
                }
            };
            let resolved_choice = match choice.clone() {
                Some(c) => c,
                None => {
                    let listed = match pipe
                        .request(
                            "gate.list",
                            json!({ "status": "all", "limit": 500 }),
                            10_000,
                        )
                        .await
                    {
                        Ok(v) => v,
                        Err(e) => {
                            let err = CliError::rpc(&e);
                            emit_error_and_exit(&err, cli.json);
                        }
                    };
                    let found = listed
                        .get("gates")
                        .and_then(Value::as_array)
                        .and_then(|arr| {
                            arr.iter()
                                .find(|g| {
                                    g.get("id").and_then(Value::as_str)
                                        == Some(resolved_id.as_str())
                                })
                                .cloned()
                        });
                    match found {
                        Some(g) => {
                            let rec = g
                                .get("recommended")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .map(|s| s.to_string());
                            match rec {
                                Some(r) => r,
                                None => {
                                    let opts: Vec<&str> = g
                                        .get("choices")
                                        .and_then(Value::as_array)
                                        .map(|a| {
                                            a.iter()
                                                .filter_map(|c| c.get("id").and_then(Value::as_str))
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    let err = if opts.is_empty() {
                                        CliError::validation(
                                            "CHOICE_REQUIRED",
                                            format!(
                                                "No --choice was specified and gate '{}' has no recommended choice.",
                                                resolved_id
                                            ),
                                            "Inspect the gate with `workstation gate` and re-run with `--choice <id>`.",
                                        )
                                    } else {
                                        let list = opts.join(", ");
                                        CliError::validation(
                                            "CHOICE_REQUIRED",
                                            format!(
                                                "No --choice was specified and gate '{}' has no recommended choice. Valid choices: {}",
                                                resolved_id, list
                                            ),
                                            format!(
                                                "Re-run with `--choice <id>` using one of: {}.",
                                                list
                                            ),
                                        )
                                    };
                                    emit_error_and_exit(&err, cli.json);
                                }
                            }
                        }
                        None => {
                            let err = CliError::validation(
                                "CHOICE_REQUIRED",
                                format!(
                                    "Gate '{}' was not found and no --choice was specified.",
                                    resolved_id
                                ),
                                "Run `workstation gate` to list available gates, or pass `--choice <id>` explicitly.",
                            );
                            emit_error_and_exit(&err, cli.json);
                        }
                    }
                }
            };
            json!({
                "method": "gate.resolve",
                "params": {
                    "gateId": resolved_id,
                    "choice": resolved_choice,
                    "note": note.clone().or_else(|| text.clone()),
                    "actionDigest": digest,
                    "expectedRevision": rev,
                }
            })
        }
        other => match build_rpc_request(other) {
            Ok(v) => v,
            Err(err) => emit_error_and_exit(&err, cli.json),
        },
    };

    let method = req
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
    match pipe.request(&method, params, 120_000).await {
        Ok(v) => println!("{}", format_success(&method, &v, cli.json)),
        Err(e) => {
            let err = CliError::rpc(&e);
            emit_error_and_exit(&err, cli.json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::*;
    use clap::error::ErrorKind;

    #[test]
    fn help_and_version_work_offline_via_clap() {
        let help = Cli::try_parse_from(["workstation", "--help"]).unwrap_err();
        assert_eq!(help.kind(), ErrorKind::DisplayHelp);

        let ver = Cli::try_parse_from(["workstation", "--version"]).unwrap_err();
        assert_eq!(ver.kind(), ErrorKind::DisplayVersion);

        let schemas = Cli::try_parse_from(["workstation", "schemas"]).unwrap();
        assert!(matches!(schemas.command, Some(Command::Schemas)));
    }

    #[test]
    fn list_overview_and_launch_flags_bind_without_positional_leakage() {
        let list_cli = Cli::try_parse_from(["workstation", "list", "--status", "running"]).unwrap();
        let list_req = build_rpc_request(list_cli.command.as_ref().unwrap()).unwrap();
        assert_eq!(list_req["method"], "task.list");
        assert_eq!(list_req["params"]["status"], "running");
        assert_eq!(list_req["params"]["limit"], 50);

        let ov_cli = Cli::try_parse_from(["workstation", "overview", "--limit", "10"]).unwrap();
        let ov_req = build_rpc_request(ov_cli.command.as_ref().unwrap()).unwrap();
        assert_eq!(ov_req["method"], "workstation.overview");
        assert_eq!(ov_req["params"]["limit"], 10);

        let launch_cli = Cli::try_parse_from([
            "workstation",
            "launch",
            "--autonomy",
            "A3",
            "--protected",
            "verify.sh, guard.spec",
            "--verify",
            "cargo test",
            "--version",
            "2",
            "fix bug",
        ])
        .unwrap();
        let launch_req = build_rpc_request(launch_cli.command.as_ref().unwrap()).unwrap();
        assert_eq!(launch_req["method"], "workstation.launch");
        assert_eq!(launch_req["params"]["autonomyProfile"], "A3");
        assert_eq!(launch_req["params"]["goal"], "fix bug");
        assert_eq!(
            launch_req["params"]["protectedPaths"],
            json!(["verify.sh", "guard.spec"])
        );
        assert_eq!(
            launch_req["params"]["verifyCommands"],
            json!(["cargo test"])
        );
        assert_eq!(launch_req["params"]["templateVersion"], 2);
    }

    #[test]
    fn global_socket_works_before_or_after_subcommand() {
        let before =
            Cli::try_parse_from(["workstation", "--socket", "/tmp/a.sock", "doctor"]).unwrap();
        assert_eq!(before.socket, Some(PathBuf::from("/tmp/a.sock")));

        let after =
            Cli::try_parse_from(["workstation", "doctor", "--socket", "/tmp/b.sock"]).unwrap();
        assert_eq!(after.socket, Some(PathBuf::from("/tmp/b.sock")));
    }

    #[test]
    fn workflow_rollback_version_flag_parses_cleanly() {
        let cli = Cli::try_parse_from([
            "workstation",
            "workflow",
            "rollback",
            "--task",
            "t_1",
            "--version",
            "3",
        ])
        .unwrap();
        let req = build_rpc_request(cli.command.as_ref().unwrap()).unwrap();
        assert_eq!(req["method"], "workflow.rollback");
        assert_eq!(req["params"]["taskId"], "t_1");
        assert_eq!(req["params"]["targetGraphVersion"], 3);
    }

    #[test]
    fn apply_and_open_subcommands_parse_cleanly() {
        let apply_pos = Cli::try_parse_from(["workstation", "apply", "tsk_8f2a"]).unwrap();
        let req = build_rpc_request(apply_pos.command.as_ref().unwrap()).unwrap();
        assert_eq!(req["method"], "repo.applyToBase");
        assert_eq!(req["params"]["taskId"], "tsk_8f2a");

        let apply_flag =
            Cli::try_parse_from(["workstation", "apply", "--task", "tsk_9b1c"]).unwrap();
        let req2 = build_rpc_request(apply_flag.command.as_ref().unwrap()).unwrap();
        assert_eq!(req2["method"], "repo.applyToBase");
        assert_eq!(req2["params"]["taskId"], "tsk_9b1c");

        let open_cli = Cli::try_parse_from([
            "workstation",
            "open",
            "tsk_8f2a",
            "--editor",
            "cursor",
            "--base",
        ])
        .unwrap();
        match open_cli.command {
            Some(Command::Open {
                task,
                task_id,
                editor,
                finder,
                base,
            }) => {
                assert_eq!(task, None);
                assert_eq!(task_id.as_deref(), Some("tsk_8f2a"));
                assert_eq!(editor.as_deref(), Some("cursor"));
                assert!(!finder);
                assert!(base);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn global_json_flag_works_before_or_after_subcommand() {
        let before = Cli::try_parse_from(["workstation", "--json", "list"]).unwrap();
        assert!(before.json);

        let after = Cli::try_parse_from(["workstation", "list", "--json"]).unwrap();
        assert!(after.json);

        let default = Cli::try_parse_from(["workstation", "list"]).unwrap();
        assert!(!default.json);
    }

    #[test]
    fn lifecycle_subcommands_parse_and_build_expected_rpc_requests() {
        let cases = [
            (["workstation", "pause", "t_1"], "task.pause", "t_1"),
            (["workstation", "resume", "t_2"], "task.resume", "t_2"),
            (["workstation", "retry", "t_3"], "task.retry", "t_3"),
            (["workstation", "interrupt", "t_4"], "turn.interrupt", "t_4"),
            (["workstation", "delete", "t_5"], "task.delete", "t_5"),
            (["workstation", "verify", "t_6"], "verify.run", "t_6"),
        ];
        for (argv, method, tid) in cases {
            let cli = Cli::try_parse_from(argv).unwrap();
            let req = build_rpc_request(cli.command.as_ref().unwrap()).unwrap();
            assert_eq!(req["method"], method);
            assert_eq!(req["params"]["taskId"], tid);
        }

        let flag_pause = Cli::try_parse_from(["workstation", "pause", "--task", "t_flag"]).unwrap();
        let req = build_rpc_request(flag_pause.command.as_ref().unwrap()).unwrap();
        assert_eq!(req["method"], "task.pause");
        assert_eq!(req["params"]["taskId"], "t_flag");

        let arch = Cli::try_parse_from(["workstation", "archive", "t_7"]).unwrap();
        let arch_req = build_rpc_request(arch.command.as_ref().unwrap()).unwrap();
        assert_eq!(arch_req["method"], "task.archive");
        assert_eq!(arch_req["params"]["taskId"], "t_7");
        assert_eq!(arch_req["params"]["archived"], true);

        let unarch =
            Cli::try_parse_from(["workstation", "archive", "--unarchive", "--task", "t_7"])
                .unwrap();
        let unarch_req = build_rpc_request(unarch.command.as_ref().unwrap()).unwrap();
        assert_eq!(unarch_req["method"], "task.archive");
        assert_eq!(unarch_req["params"]["taskId"], "t_7");
        assert_eq!(unarch_req["params"]["archived"], false);

        let missing = Cli::try_parse_from(["workstation", "pause"]).unwrap();
        let err = build_rpc_request(missing.command.as_ref().unwrap()).unwrap_err();
        assert_eq!(err.code, "INVALID_ARGUMENT");
        assert_eq!(err.exit_code, workstation_server::cli_output::EXIT_USAGE);
    }

    #[test]
    fn repo_subcommands_and_top_level_diff_alias_build_expected_rpc_requests() {
        let diff_alias = Cli::try_parse_from(["workstation", "diff", "--task", "t_1"]).unwrap();
        let diff_alias_req = build_rpc_request(diff_alias.command.as_ref().unwrap()).unwrap();
        assert_eq!(diff_alias_req["method"], "repo.diff");
        assert_eq!(diff_alias_req["params"]["taskId"], "t_1");

        let repo_diff =
            Cli::try_parse_from(["workstation", "repo", "diff", "--cwd", "/tmp/repo"]).unwrap();
        let repo_diff_req = build_rpc_request(repo_diff.command.as_ref().unwrap()).unwrap();
        assert_eq!(repo_diff_req["method"], "repo.diff");
        assert_eq!(repo_diff_req["params"]["cwd"], "/tmp/repo");

        let stage = Cli::try_parse_from([
            "workstation",
            "repo",
            "stage",
            "--task",
            "t_1",
            "src/main.rs",
        ])
        .unwrap();
        let stage_req = build_rpc_request(stage.command.as_ref().unwrap()).unwrap();
        assert_eq!(stage_req["method"], "repo.stage");
        assert_eq!(stage_req["params"]["taskId"], "t_1");
        assert_eq!(stage_req["params"]["path"], "src/main.rs");

        let unstage = Cli::try_parse_from([
            "workstation",
            "repo",
            "unstage",
            "--cwd",
            "/tmp/repo",
            "--path",
            "README.md",
        ])
        .unwrap();
        let unstage_req = build_rpc_request(unstage.command.as_ref().unwrap()).unwrap();
        assert_eq!(unstage_req["method"], "repo.unstage");
        assert_eq!(unstage_req["params"]["cwd"], "/tmp/repo");
        assert_eq!(unstage_req["params"]["path"], "README.md");

        let discard = Cli::try_parse_from([
            "workstation",
            "repo",
            "discard",
            "--task",
            "t_2",
            "src/lib.rs",
        ])
        .unwrap();
        let discard_req = build_rpc_request(discard.command.as_ref().unwrap()).unwrap();
        assert_eq!(discard_req["method"], "repo.discard");
        assert_eq!(discard_req["params"]["taskId"], "t_2");
        assert_eq!(discard_req["params"]["path"], "src/lib.rs");

        let commit = Cli::try_parse_from([
            "workstation",
            "repo",
            "commit",
            "--task",
            "t_3",
            "--message",
            "feat: add cli commands",
            "--branch",
            "feat/cli",
            "--path",
            "a.rs",
            "--path",
            "b.rs",
            "--all",
        ])
        .unwrap();
        let commit_req = build_rpc_request(commit.command.as_ref().unwrap()).unwrap();
        assert_eq!(commit_req["method"], "repo.commit");
        assert_eq!(commit_req["params"]["taskId"], "t_3");
        assert_eq!(commit_req["params"]["message"], "feat: add cli commands");
        assert_eq!(commit_req["params"]["branch"], "feat/cli");
        assert_eq!(commit_req["params"]["paths"], json!(["a.rs", "b.rs"]));
        assert_eq!(commit_req["params"]["stageAll"], true);

        let push = Cli::try_parse_from([
            "workstation",
            "repo",
            "push",
            "--task",
            "t_3",
            "--remote",
            "origin",
            "--branch",
            "feat/cli",
            "--force-with-lease",
        ])
        .unwrap();
        let push_req = build_rpc_request(push.command.as_ref().unwrap()).unwrap();
        assert_eq!(push_req["method"], "repo.push");
        assert_eq!(push_req["params"]["taskId"], "t_3");
        assert_eq!(push_req["params"]["remote"], "origin");
        assert_eq!(push_req["params"]["branch"], "feat/cli");
        assert_eq!(push_req["params"]["forceWithLease"], true);
        assert!(push_req["params"]["force"].is_null());

        let draft_pr = Cli::try_parse_from([
            "workstation",
            "repo",
            "draft-pr",
            "--task",
            "t_3",
            "--source-branch",
            "feat/cli",
            "--target-branch",
            "main",
            "--title",
            "Add CLI lifecycle commands",
            "--body",
            "Summary of changes",
        ])
        .unwrap();
        let pr_req = build_rpc_request(draft_pr.command.as_ref().unwrap()).unwrap();
        assert_eq!(pr_req["method"], "github.createDraftPr");
        assert_eq!(pr_req["params"]["taskId"], "t_3");
        assert_eq!(pr_req["params"]["sourceBranch"], "feat/cli");
        assert_eq!(pr_req["params"]["targetBranch"], "main");
        assert_eq!(pr_req["params"]["title"], "Add CLI lifecycle commands");
        assert_eq!(pr_req["params"]["body"], "Summary of changes");
        assert_eq!(pr_req["params"]["draft"], true);
    }

    #[test]
    fn gate_resolve_accepts_positional_or_flag_id() {
        let pos = Cli::try_parse_from(["workstation", "gate", "resolve", "g_1"]).unwrap();
        match pos.command {
            Some(Command::Gate {
                sub: Some(GateSubcommand::Resolve { id, gate_id, .. }),
                ..
            }) => {
                assert_eq!(id, None);
                assert_eq!(gate_id.as_deref(), Some("g_1"));
            }
            other => panic!("unexpected command: {:?}", other),
        }

        let flag = Cli::try_parse_from([
            "workstation",
            "gate",
            "resolve",
            "--id",
            "g_2",
            "--choice",
            "approve",
        ])
        .unwrap();
        match flag.command {
            Some(Command::Gate {
                sub:
                    Some(GateSubcommand::Resolve {
                        id,
                        gate_id,
                        choice,
                        ..
                    }),
                ..
            }) => {
                assert_eq!(id.as_deref(), Some("g_2"));
                assert_eq!(gate_id, None);
                assert_eq!(choice.as_deref(), Some("approve"));
            }
            other => panic!("unexpected command: {:?}", other),
        }
    }
}
